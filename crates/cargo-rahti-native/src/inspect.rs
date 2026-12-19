//! `screenshot`, `open` and `logs`: a device, for whoever cannot look at it.
//!
//! Under `dev` the page on a device reports to the development server, so
//! `cargo rahti status` already has its console errors. What that leaves out
//! is what only the device has: what the screen looks like, which page it is
//! on, and what Android said when the application itself went wrong. Each of
//! these is one command that ends, writes a file under `native/.rahti/` and
//! prints its path.
//!
//! None of them changes the application. `open` restarts it on another page,
//! and only a shell `dev` installed takes that: a package from `build` opens
//! where `rahti.native.json` says, and nothing outside it can say otherwise.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rahti_native::{NativeConfig, NativeError};

use crate::args::{Logs, Open, Screenshot};
use crate::devices;
use crate::doctor;
use crate::project::Project;

/// What the generated shell has to contain to be sent to a page.
const OPEN_MARKER: &str = "rahti-dev-open";

/// Which device a command means: the one named, the one `dev` is using, or
/// the only one attached.
fn device(project: &Project, named: Option<&str>) -> Result<String, NativeError> {
    let attached = devices::attached();
    let ready: Vec<&str> = attached
        .iter()
        .filter(|d| d.ready())
        .map(|d| d.serial.as_str())
        .collect();

    let wanted = named
        .map(str::to_string)
        .or_else(|| crate::dev::session_serial(project));
    if let Some(wanted) = wanted {
        // `emulator` is the running one here: these commands look at a
        // device, and do not start one to look at.
        if wanted == "emulator" {
            let emulators: Vec<&&str> = ready
                .iter()
                .filter(|s| s.starts_with("emulator-"))
                .collect();
            if let [only] = emulators.as_slice() {
                return Ok(only.to_string());
            }
        }
        if ready.contains(&wanted.as_str()) {
            return Ok(wanted);
        }
        return Err(not_attached(&wanted, &ready));
    }
    match ready.as_slice() {
        [only] => Ok(only.to_string()),
        _ => Err(not_attached("a device", &ready)),
    }
}

fn not_attached(wanted: &str, ready: &[&str]) -> NativeError {
    NativeError::new(
        "android",
        format!(
            "{wanted} is not attached and ready. `adb devices` lists: {}.\n  \
             Attach it and start the application with: cargo rahti native dev --target android \
             --detach",
            if ready.is_empty() {
                "nothing ready".to_string()
            } else {
                ready.join(", ")
            }
        ),
    )
}

fn adb(serial: &str, args: &[&str]) -> Result<std::process::Output, NativeError> {
    Command::new(doctor::adb())
        .args(["-s", serial])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| NativeError::new("android", format!("could not run adb: {e}")))
}

fn rahti_dir(project: &Project) -> Result<PathBuf, NativeError> {
    let dir = project.native_dir().join(".rahti");
    std::fs::create_dir_all(&dir).map_err(|e| NativeError::io("android", &dir, e))?;
    Ok(dir)
}

// ------------------------------------------------------------ screenshot

/// The width and height a PNG declares, or `None` if these bytes are not one.
pub(crate) fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(SIGNATURE) || bytes.get(12..16) != Some(b"IHDR") {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?))
}

/// `cargo rahti native screenshot`: what the device's screen shows, as a PNG.
pub fn screenshot(project: &Project, args: &Screenshot) -> Result<(), NativeError> {
    let serial = device(project, args.device.as_deref())?;
    let output = adb(&serial, &["exec-out", "screencap", "-p"])?;
    let Some((width, height)) = png_size(&output.stdout) else {
        return Err(NativeError::new(
            "android",
            format!(
                "{serial} did not answer with a picture of its screen:\n  {}{}",
                String::from_utf8_lossy(&output.stdout[..output.stdout.len().min(200)]).trim(),
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    };

    let dir = rahti_dir(project)?.join("screenshots");
    std::fs::create_dir_all(&dir).map_err(|e| NativeError::io("android", &dir, e))?;
    let path = dir.join(format!("{serial}-{}.png", crate::progress::now()));
    std::fs::write(&path, &output.stdout).map_err(|e| NativeError::io("android", &path, e))?;

    if args.json {
        let report = serde_json::json!({
            "path": path,
            "serial": serial,
            "width": width,
            "height": height,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!("  {serial}: {width}x{height}");
        println!("  {}", path.display());
    }
    Ok(())
}

// ------------------------------------------------------------------ open

/// A path a device can be sent to: inside the application, and made only of
/// characters that mean nothing to the shell that carries it there.
///
/// `android/settings` is taken as `/android/settings`. Git Bash on Windows
/// rewrites an argument that begins with `/` into a Windows path before this
/// tool sees it, so the form without the slash is the one that survives every
/// shell.
pub(crate) fn open_path(given: &str) -> Result<String, String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "/-_.~%?=&+,@".contains(c);
    let first = given.split('/').next().unwrap_or_default();
    if given.is_empty() || given.starts_with("//") || first.contains(':') {
        let rewritten = first.len() == 2 && first.ends_with(':');
        return Err(format!(
            "`{given}` is not a page of this application. `open` takes a path, for example \
             `android/settings`.{}",
            if rewritten {
                "\n  It looks like a path this shell rewrote: Git Bash turns a leading `/` into \
                 a Windows path. Write it without the leading slash."
            } else {
                ""
            }
        ));
    }
    if let Some(odd) = given.chars().find(|c| !allowed(*c)) {
        return Err(format!(
            "`{given}` has `{odd}` in it, which `open` does not carry to a device. \
             Percent-encode it."
        ));
    }
    Ok(format!("/{}", given.trim_start_matches('/')))
}

/// `cargo rahti native open <path>`: restart the application under `dev` on
/// that page.
///
/// The shell reads the path from a file in its own storage as it starts, once,
/// and `run-as` is what writes there: it works for a debuggable package and
/// for no other, which is the same line `dev` draws.
pub fn open(project: &Project, config: &NativeConfig, args: &Open) -> Result<(), NativeError> {
    let path = open_path(&args.path).map_err(|why| NativeError::new("open", why))?;
    let path = path.as_str();
    let serial = device(project, args.device.as_deref())?;

    let Some(session) = crate::dev::status(project).filter(|s| s["serial"] == serial.as_str())
    else {
        return Err(NativeError::new(
            "open",
            format!(
                "{serial} is not running this application under `dev`, and only that shell can \
                 be sent to a page: a package opens where rahti.native.json says.\n  \
                 Start it with: cargo rahti native dev --target android --detach"
            ),
        ));
    };
    let shell = project.native_dir().join("src/lib.rs");
    if !std::fs::read_to_string(&shell).is_ok_and(|source| source.contains(OPEN_MARKER)) {
        return Err(NativeError::at(
            "open",
            &shell,
            "this shell cannot be sent to a page: it was generated by an older \
             cargo-rahti-native, or edited.\n  \
             Regenerate it with `cargo rahti native init`, then run `cargo rahti native dev \
             --target android --detach` again.",
        ));
    }

    let identifier = config.identifier.as_str();
    let write = format!("run-as {identifier} sh -c 'printf %s \"{path}\" > {OPEN_MARKER}'");
    let written = adb(&serial, &["shell", &write])?;
    if !written.status.success() {
        return Err(NativeError::new(
            "open",
            format!(
                "could not leave the page for the application on {serial}:\n  {}{}",
                String::from_utf8_lossy(&written.stdout).trim(),
                String::from_utf8_lossy(&written.stderr).trim()
            ),
        ));
    }
    crate::run::adb_on(&serial, "stop", &["shell", "am", "force-stop", identifier])?;
    let activity = format!("{identifier}/.MainActivity");
    crate::run::adb_on(&serial, "start", &["shell", "am", "start", "-n", &activity])?;

    println!(
        "  {serial} opens {}{path}",
        session["deviceUrl"].as_str().unwrap_or_default()
    );
    if session["ready"] != true {
        println!(
            "  The session does not hold, so the page may not load: {}",
            session["next"].as_str().unwrap_or_default()
        );
    }
    println!("  Look at it with: cargo rahti native screenshot");
    Ok(())
}

// ------------------------------------------------------------------ logs

/// Where the device's log for this application is written.
pub(crate) fn log_path(project: &Project) -> PathBuf {
    project.native_dir().join(".rahti").join("device.log")
}

/// The crashes in a crash-buffer dump that are `identifier`'s.
///
/// The buffer holds every application's. A crash is a block of lines — a
/// line that begins one, then the process and its stack — so the dump is cut
/// at those beginnings and a block is kept when it names this application.
pub(crate) fn crashes_of<'a>(dump: &'a str, identifier: &str) -> Vec<&'a str> {
    let begins = |line: &str| {
        line.contains("FATAL EXCEPTION")
            || line.contains("Fatal signal")
            || line.contains("*** *** ***")
    };
    let mut kept = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let mut flush = |block: &mut Vec<&'a str>| {
        if block.iter().any(|line| line.contains(identifier)) {
            kept.append(block);
        }
        block.clear();
    };
    for line in dump.lines() {
        if begins(line) {
            flush(&mut block);
        }
        block.push(line);
    }
    flush(&mut block);
    kept
}

/// `cargo rahti native logs`: what Android logged for the application.
pub fn logs(project: &Project, config: &NativeConfig, args: &Logs) -> Result<(), NativeError> {
    let serial = device(project, args.device.as_deref())?;
    let identifier = config.identifier.as_str();
    let text = |output: std::process::Output| String::from_utf8_lossy(&output.stdout).to_string();

    let pid = text(adb(&serial, &["shell", "pidof", identifier])?)
        .split_whitespace()
        .next()
        .map(str::to_string);

    let mut log = String::new();
    match &pid {
        Some(pid) => {
            let dump = adb(
                &serial,
                &["logcat", "-d", "-v", "time", &format!("--pid={pid}")],
            )?;
            log.push_str(&text(dump));
        }
        None => log.push_str(&format!(
            "(the application is not running on {serial}, so there is no log of a running \
             process. A crash is below, if there was one.)\n"
        )),
    }
    // A process that died is gone from `--pid`, and its last words are what
    // was wanted.
    let crash = text(adb(
        &serial,
        &["logcat", "-d", "-v", "time", "-b", "crash"],
    )?);
    let crashes = crashes_of(&crash, identifier);
    if !crashes.is_empty() {
        log.push_str("\n--- crashes ---\n");
        for line in &crashes {
            log.push_str(line);
            log.push('\n');
        }
    }

    rahti_dir(project)?;
    let path = log_path(project);
    std::fs::write(&path, &log).map_err(|e| NativeError::io("android", &path, e))?;

    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let shown = &lines[lines.len().saturating_sub(args.lines)..];
    for line in shown {
        println!("{line}");
    }
    println!();
    println!(
        "  {serial}: {} ({} lines, the last {} above{})",
        describe_state(pid.as_deref(), crashes.len()),
        lines.len(),
        shown.len(),
        if crashes.is_empty() {
            ""
        } else {
            ", crashes last"
        },
    );
    println!("  {}", display(&path));
    Ok(())
}

fn describe_state(pid: Option<&str>, crash_lines: usize) -> String {
    match (pid, crash_lines) {
        (Some(pid), 0) => format!("running as process {pid}, no crash recorded"),
        (Some(pid), _) => format!("running as process {pid}, and it has crashed before"),
        (None, 0) => "not running, no crash recorded".to_string(),
        (None, _) => "not running: it crashed".to_string(),
    }
}

fn display(path: &Path) -> String {
    path.display().to_string()
}
