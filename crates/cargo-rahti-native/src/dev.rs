//! `dev` for Android: the application runs on this machine, and the device
//! shows it.
//!
//! A package carries the whole application, so putting an edit on a device
//! used to mean compiling it for Android, running Gradle and reinstalling —
//! for one changed line of markup. The framework already has the fast loop,
//! for a browser tab: `cargo rahti dev` patches a template into the running
//! server, swaps a stylesheet, replaces the server when Rust changes and shows
//! a compile error over the page. A WebView is a browser tab.
//!
//! So `dev` builds a debug shell that runs no application of its own and opens
//! `http://127.0.0.1:<port>`, and `adb reverse` makes that address on the
//! device this machine's development server. The shell is installed once and
//! rebuilt only when `native/` or `rahti.native.json` changes. Everything else
//! is the web loop, on the device, with the real bridge: the shell grants its
//! commands to the one `http://127.0.0.1:<port>` origin its window opens on,
//! which here is this address.
//!
//! What it is not is the package. The application's origin is stable here and
//! new on every launch of a package, its database is this machine's, and
//! nothing was compiled for Android. `build --device` remains the proof.
//!
//! ## For whoever is not watching
//!
//! `--detach` starts the server with `cargo rahti restart`, which leaves it
//! running, puts the shell on the device and ends. After that an edit is
//! `cargo rahti restart` and nothing here. `native/.rahti/dev.json` records
//! the session, and `status` says whether each part of it still holds: the
//! server, the device, the forwarded port, the application.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use rahti_native::{NativeConfig, NativeError, Platform};

use crate::args::Dev;
use crate::devices;
use crate::project::Project;
use crate::run;

/// What the generated shell has to contain to open a development server.
pub(crate) const SHELL_MARKER: &str = "RAHTI_NATIVE_DEV_SERVER";

/// Where the session is recorded.
pub(crate) fn record_path(project: &Project) -> PathBuf {
    project.native_dir().join(".rahti/dev.json")
}

/// Where the output of starting the server goes.
fn start_log(project: &Project) -> PathBuf {
    project.native_dir().join(".rahti/dev-start.log")
}

/// The shell on the device is no longer `dev`'s: `build` installed a package.
pub(crate) fn forget(project: &Project) {
    let Some(mut record) = read_record(project) else {
        return;
    };
    if let Some(sessions) = record.as_object_mut() {
        sessions.remove("android");
    }
    let _ = save_record(project, &record);
}

/// One target's session, as it was recorded.
pub(crate) fn session(project: &Project, target: &str) -> Option<serde_json::Value> {
    let session = read_record(project)?.get(target)?.clone();
    session.is_object().then_some(session)
}

pub(crate) fn save_session(
    project: &Project,
    target: &str,
    session: serde_json::Value,
) -> Result<PathBuf, NativeError> {
    let mut record = read_record(project)
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    record[target] = session;
    save_record(project, &record)
}

fn save_record(project: &Project, record: &serde_json::Value) -> Result<PathBuf, NativeError> {
    let path = record_path(project);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| NativeError::io("dev", parent, e))?;
    }
    std::fs::write(
        &path,
        serde_json::to_string_pretty(record).unwrap_or_default(),
    )
    .map_err(|e| NativeError::io("dev", &path, e))?;
    Ok(path)
}

/// Which targets have a session recorded.
pub(crate) fn sessions(project: &Project) -> Vec<Platform> {
    [Platform::Android, Platform::Windows]
        .into_iter()
        .filter(|target| session(project, target.name()).is_some())
        .collect()
}

/// The device the recorded session is on.
pub(crate) fn session_serial(project: &Project) -> Option<String> {
    session(project, "android")?["serial"]
        .as_str()
        .map(str::to_string)
}

// ---------------------------------------------------------------- server

/// The project's development server, as it announced itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DevServer {
    /// Where a browser on this machine opens it.
    pub url: String,
    /// `host:port`, to connect to.
    pub address: String,
    pub port: u16,
    pub boot: String,
    pub pid: u64,
}

impl DevServer {
    /// The same server from a device whose port is forwarded here. The
    /// address the shell's capability file grants the bridge to.
    pub(crate) fn device_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

/// `.rahti/dev-server.json`, read. The token in it is not: nothing here needs
/// what it unlocks.
pub(crate) fn parse_server(text: &str) -> Option<DevServer> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let address = value["address"].as_str()?.to_string();
    let port = address.rsplit_once(':')?.1.parse().ok()?;
    Some(DevServer {
        url: value["url"].as_str()?.to_string(),
        address,
        port,
        boot: value["boot"].as_str()?.to_string(),
        pid: value["pid"].as_u64()?,
    })
}

/// The server the file names, if that boot is the one answering. A file left
/// by a crash, or another program on the port, is not.
pub(crate) fn running_server(project: &Project) -> Option<DevServer> {
    let text = std::fs::read_to_string(project.root.join(".rahti/dev-server.json")).ok()?;
    let server = parse_server(&text)?;
    (answering_boot(&server.address)? == server.boot).then_some(server)
}

/// What `/__rahti/dev/boot` answers: the id of the process serving.
fn answering_boot(address: &str) -> Option<String> {
    let address = address.to_socket_addrs().ok()?.next()?;
    let timeout = Duration::from_secs(2);
    let mut stream = TcpStream::connect_timeout(&address, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    stream
        .write_all(
            format!(
                "GET /__rahti/dev/boot HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .ok()?;
    let mut response = String::new();
    stream.take(64 * 1024).read_to_string(&mut response).ok()?;
    boot_in(&response)
}

/// The body of that response.
pub(crate) fn boot_in(response: &str) -> Option<String> {
    let (head, body) = response.split_once("\r\n\r\n")?;
    if !head.lines().next()?.contains(" 200") {
        return None;
    }
    let boot = body.trim();
    (!boot.is_empty() && !boot.contains(char::is_whitespace)).then(|| boot.to_string())
}

/// The process of a `cargo rahti dev` watching this project, when one is.
pub(crate) fn watcher(project: &Project) -> Option<u32> {
    let text = std::fs::read_to_string(project.root.join(".rahti/dev-watch.json")).ok()?;
    let record: serde_json::Value = serde_json::from_str(&text).ok()?;
    let pid = u32::try_from(record["pid"].as_u64()?).ok()?;
    (record["stop"] != true && crate::progress::process_alive(pid)).then_some(pid)
}

pub(crate) fn cargo_rahti(project: &Project, verb: &str) -> Command {
    let mut command = Command::new("cargo");
    command.args(["rahti", verb]).current_dir(&project.root);
    command
}

/// Have a development server running, and answer it.
///
/// One that is running is left as it is: making it current is `cargo rahti
/// restart`, which whoever edits runs anyway.
pub(crate) fn ensure_server(project: &Project) -> Result<DevServer, NativeError> {
    if let Some(server) = running_server(project) {
        println!("  server: {} is running (boot {})", server.url, server.boot);
        return Ok(server);
    }

    println!("  server: starting it with `cargo rahti restart`");
    println!();
    let log = start_log(project);
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent).map_err(|e| NativeError::io("dev", parent, e))?;
    }
    std::fs::write(&log, "").map_err(|e| NativeError::io("dev", &log, e))?;
    let status = crate::progress::run_logged(cargo_rahti(project, "restart"), &log, |_| {})
        .map_err(|e| {
            NativeError::new(
                "dev",
                format!(
                    "could not run `cargo rahti restart`: {e}\n  \
                     The development server is the framework's. Install its tool with: \
                     cargo install cargo-rahti"
                ),
            )
        })?;
    println!();

    // Its exit status is also about the scripts' types, which stop no server:
    // whether one answers is the question here.
    match running_server(project) {
        Some(server) => {
            if !status.success() {
                println!(
                    "  server: running, and `cargo rahti restart` reported a problem above \
                     ({}).",
                    log.display()
                );
            }
            Ok(server)
        }
        None => Err(NativeError::at(
            "dev",
            &log,
            "the development server did not start, so there is nothing for the device to \
             open. `cargo rahti restart` said why; its output is here.",
        )),
    }
}

// ---------------------------------------------------------------- device

/// Which device, when `--device` did not say: the only one attached, or the
/// emulator.
fn device_name(args: &Dev) -> String {
    if let Some(device) = &args.device {
        return device.clone();
    }
    let ready: Vec<devices::Attached> = devices::attached()
        .into_iter()
        .filter(devices::Attached::ready)
        .collect();
    match ready.as_slice() {
        [only] => only.serial.clone(),
        _ => "emulator".to_string(),
    }
}

fn adb_says(serial: &str, args: &[&str]) -> Option<String> {
    let mut all = vec!["-s", serial];
    all.extend_from_slice(args);
    devices::adb(&all)
}

fn installed(serial: &str, identifier: &str) -> bool {
    adb_says(serial, &["shell", "pm", "path", identifier])
        .is_some_and(|out| out.contains("package:"))
}

fn app_running(serial: &str, identifier: &str) -> bool {
    adb_says(serial, &["shell", "pidof", identifier]).is_some_and(|out| !out.trim().is_empty())
}

/// Wait for an application that was just started to have a process.
///
/// `am start` returns before there is one, and a `status` asked in that
/// moment says the application is not running.
pub(crate) fn wait_until_running(serial: &str, identifier: &str) -> bool {
    for _ in 0..20 {
        if app_running(serial, identifier) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

fn forwarded(serial: &str, port: u16) -> bool {
    adb_says(serial, &["reverse", "--list"]).is_some_and(|list| reverse_lists(&list, port))
}

/// Whether `adb reverse --list` carries the device's `port` to the same one
/// here.
pub(crate) fn reverse_lists(list: &str, port: u16) -> bool {
    let wanted = format!("tcp:{port}");
    list.lines().any(|line| {
        let mut columns = line.split_whitespace().rev();
        columns.next() == Some(wanted.as_str()) && columns.next() == Some(wanted.as_str())
    })
}

// ----------------------------------------------------------- fingerprint

/// What the shell on the device was built from.
///
/// The application is not in it: under `dev` its code runs on this machine.
/// What is, is everything that decides the shell — this tool, the address it
/// opens, the device's ABI, `rahti.native.json` and `native/` without what a
/// build writes there.
pub(crate) fn fingerprint(
    project: &Project,
    config: &NativeConfig,
    server: &str,
    abi: &str,
) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for part in [crate::VERSION, server, abi] {
        update(&mut hash, part.as_bytes());
        update(&mut hash, &[0]);
    }
    hash_file(&mut hash, &project.root, &project.native_config());

    let native = project.native_dir();
    let mut files = Vec::new();
    collect(&native, &native, &mut files);
    // The runtime the shell links, when it is a checkout rather than a
    // release: an edit there changes the shell too.
    if let Some(local) = &config.local {
        let runtime = project.root.join(local).join("crates/rahti-native/src");
        collect(&runtime, &runtime, &mut files);
    }
    files.sort();
    for file in files {
        hash_file(&mut hash, &project.root, &file);
    }
    format!("{hash:016x}")
}

/// Directories of `native/` a build writes, which say nothing about the shell.
const BUILD_OUTPUT: &[&str] = &["gen", "target", "packages", ".rahti"];

fn collect(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let top = dir == root;
            let name = entry.file_name();
            if !(top && BUILD_OUTPUT.iter().any(|skipped| name == *skipped)) {
                collect(root, &path, files);
            }
        } else {
            files.push(path);
        }
    }
}

fn hash_file(hash: &mut u64, root: &Path, path: &Path) {
    let name = path.strip_prefix(root).unwrap_or(path);
    update(hash, name.to_string_lossy().replace('\\', "/").as_bytes());
    update(hash, &[0]);
    if let Ok(bytes) = std::fs::read(path) {
        update(hash, &bytes);
    }
    update(hash, &[0xff]);
}

fn update(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x100000001b3);
    }
}

fn read_record(project: &Project) -> Option<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(record_path(project)).ok()?).ok()
}

// --------------------------------------------------------------- command

/// Refuse a shell that would run its own application whatever `dev` told it.
pub(crate) fn shell_opens_a_server(project: &Project) -> Result<(), NativeError> {
    let shell = project.native_dir().join("src/lib.rs");
    if std::fs::read_to_string(&shell).is_ok_and(|source| source.contains(SHELL_MARKER)) {
        return Ok(());
    }
    Err(NativeError::at(
        "dev",
        &shell,
        "this shell cannot open a development server: it was generated by an older \
         cargo-rahti-native, or edited.\n  \
         Regenerate it with: cargo rahti native init\n  \
         (`--force` takes back a file you edited, and keeps nothing of it.)",
    ))
}

/// `cargo rahti native dev --target android`.
pub fn android(project: &Project, config: &NativeConfig, args: &Dev) -> Result<(), NativeError> {
    shell_opens_a_server(project)?;

    // Before the server and the device: a missing NDK should cost a sentence.
    let warnings = run::prepare(project, config, args.target, false)?;
    if !warnings.is_empty() {
        crate::doctor::report(&warnings);
        println!();
    }

    let server = ensure_server(project)?;
    // The server is up by now, so a machine with no device is told how to
    // carry on without one as well as how to get one.
    let serial = devices::resolve(project, &device_name(args)).map_err(|error| {
        NativeError::new(
            "android",
            format!(
                "{error}\n\n{}",
                devices::browser_instead(&server.url, config.start_path("android"))
            ),
        )
    })?;
    let abi = run::device_abi(&serial)?;
    let device_url = server.device_url();

    let reverse = format!("tcp:{}", server.port);
    run::adb_on(&serial, "reverse", &["reverse", &reverse, &reverse])?;
    println!("  device: {serial} reaches the server at {device_url} (adb reverse {reverse})");

    let built_from = fingerprint(project, config, &device_url, abi.flavor());
    let current = session(project, "android").is_some_and(|record| {
        record["serial"] == serial.as_str() && record["fingerprint"] == built_from.as_str()
    }) && installed(&serial, &config.identifier);

    if current {
        println!("  shell: the one on {serial} is current, so nothing is built");
        if !app_running(&serial, &config.identifier) {
            let activity = format!("{}/.MainActivity", config.identifier);
            run::adb_on(&serial, "start", &["shell", "am", "start", "-n", &activity])?;
            println!("  started {activity} on {serial}");
        }
    } else {
        println!("  shell: building and installing it on {serial} (once, until native/ changes)");
        println!();
        run::build_dev_shell(project, config, &serial, &device_url)?;
    }
    // Read again after a build: the first one writes `native/Cargo.lock`,
    // which is the shell's as much as its source is.
    let built_from = fingerprint(project, config, &device_url, abi.flavor());

    let start = config.start_path("android");
    let record = serde_json::json!({
        "target": "android",
        "serial": serial,
        "identifier": config.identifier,
        "server": server.url,
        "deviceUrl": device_url,
        "port": server.port,
        "start": start,
        "fingerprint": built_from,
        "shell": if current { "current" } else { "built" },
        "updated": crate::progress::now(),
    });
    let path = save_session(project, "android", record)?;
    wait_until_running(&serial, &config.identifier);

    println!();
    println!("  {serial} shows {device_url}{start}, served from this machine.");
    println!(
        "  A browser here opens the same application at {}{start}.",
        server.url
    );
    println!("  Session: {}", path.display());

    if args.detach {
        println!();
        println!("  After an edit:   cargo rahti restart");
        println!(
            "  What went wrong: cargo rahti status          (the device's page reports there)"
        );
        println!("  Is it attached:  cargo rahti native status   (--json for the session)");
        println!("  Stop the server: cargo rahti stop");
        println!("  Ready: the device follows the development server.");
        return Ok(());
    }

    if let Some(pid) = watcher(project) {
        println!();
        println!(
            "  `cargo rahti dev` (process {pid}) is already watching this project and applies \
             each edit. Ready: the device follows it."
        );
        return Ok(());
    }

    println!();
    println!(
        "  running cargo rahti dev: each save is applied, and the device follows. Ctrl+C stops it."
    );
    println!();
    let status = cargo_rahti(project, "dev")
        .status()
        .map_err(|e| NativeError::new("dev", format!("could not run `cargo rahti dev`: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(NativeError::new(
            "dev",
            format!("`cargo rahti dev` ended ({status}). Its output is above."),
        ))
    }
}

// ---------------------------------------------------------------- status

/// The recorded sessions, by target, with whether each part of one holds
/// right now.
///
/// `None` when `dev` has no session: nothing was started, or `build` has
/// since replaced the shell on the device with a package.
pub(crate) fn status(project: &Project) -> Option<serde_json::Value> {
    let mut report = serde_json::Map::new();
    if let Some(android) = android_status(project) {
        report.insert("android".to_string(), android);
    }
    if let Some(windows) = crate::window::status(project) {
        report.insert("windows".to_string(), windows);
    }
    (!report.is_empty()).then(|| report.into())
}

fn android_status(project: &Project) -> Option<serde_json::Value> {
    let mut report = session(project, "android")?;
    let serial = report["serial"].as_str()?.to_string();
    let identifier = report["identifier"].as_str()?.to_string();
    let port = u16::try_from(report["port"].as_u64()?).ok()?;

    let server = running_server(project);
    let attached = devices::attached()
        .iter()
        .any(|device| device.serial == serial && device.ready());
    let port_forwarded = attached && forwarded(&serial, port);
    let running = attached && app_running(&serial, &identifier);
    // A server that came back on another port is one the shell does not open.
    let same_port = server.as_ref().is_some_and(|server| server.port == port);

    describe_server(&mut report, server.as_ref());
    report["deviceAttached"] = attached.into();
    report["portForwarded"] = port_forwarded.into();
    report["appRunning"] = running.into();
    let ready = same_port && port_forwarded && running;
    report["ready"] = ready.into();
    if !ready {
        report["next"] = next_step(server.is_some(), same_port, attached).into();
    }
    Some(report)
}

pub(crate) fn describe_server(report: &mut serde_json::Value, server: Option<&DevServer>) {
    report["serverRunning"] = server.is_some().into();
    if let Some(server) = server {
        report["serverBoot"] = server.boot.as_str().into();
        report["serverPid"] = server.pid.into();
    }
}

/// The one command that puts a session that does not hold back together.
pub(crate) fn next_step(server: bool, same_port: bool, attached: bool) -> &'static str {
    if !attached {
        "The device is not attached. `cargo rahti native dev --target android --detach` \
         attaches it again, and starts the emulator if that is what it was."
    } else if !server {
        "The development server is not running. `cargo rahti native dev --target android \
         --detach` starts it and forwards its port."
    } else if !same_port {
        "The development server is on another port than the shell opens. `cargo rahti native \
         dev --target android --detach` rebuilds the shell for it."
    } else {
        "`cargo rahti native dev --target android --detach` forwards the port and starts the \
         application again."
    }
}

pub(crate) fn print_status(report: &serde_json::Value) {
    let yes_no = |value: &serde_json::Value| if value == true { "yes" } else { "no" };
    if let Some(android) = report.get("android") {
        println!();
        println!(
            "  dev session: {} shows {}{}",
            android["serial"].as_str().unwrap_or("the device"),
            android["deviceUrl"].as_str().unwrap_or(""),
            android["start"].as_str().unwrap_or("")
        );
        println!(
            "    server running {}, device attached {}, port forwarded {}, application running {}",
            yes_no(&android["serverRunning"]),
            yes_no(&android["deviceAttached"]),
            yes_no(&android["portForwarded"]),
            yes_no(&android["appRunning"]),
        );
        print_next(android);
    }
    if let Some(windows) = report.get("windows") {
        println!();
        println!(
            "  dev session: the window shows {}{}",
            windows["deviceUrl"].as_str().unwrap_or(""),
            windows["start"].as_str().unwrap_or("")
        );
        println!(
            "    server running {}, window open {}",
            yes_no(&windows["serverRunning"]),
            yes_no(&windows["appRunning"]),
        );
        print_next(windows);
    }
}

fn print_next(session: &serde_json::Value) {
    match session["next"].as_str() {
        Some(next) => println!("    {next}"),
        None => println!("    ready: an edit is `cargo rahti restart`."),
    }
}
