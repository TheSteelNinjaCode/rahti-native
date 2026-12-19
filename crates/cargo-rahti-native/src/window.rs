//! `dev` for Windows: the application runs under `cargo rahti dev`, and the
//! window shows it.
//!
//! The same arrangement as Android's (see [`crate::dev`]), without the device:
//! a debug shell that runs no application of its own and opens the
//! development server, which is on this machine already. So a save is applied
//! the way it is in a browser tab, and the window stays open through it —
//! where it used to be rebuilt and restarted for every edit to `src/`.
//!
//! The shell is an ordinary Cargo binary once Tauri's build script has run,
//! so it is built with `cargo build` and started as a process of its own. No
//! bundler runs: an installer is `build`'s.
//!
//! The window is this tool's process to look after, which is what the rest of
//! this module is: starting it so that it outlives the command, knowing
//! whether the process recorded is still it, replacing it when the shell
//! changed, and looking at it — a picture, another page, what it printed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rahti_native::{NativeConfig, NativeError, Platform};

use crate::args::Dev;
use crate::dev::{self, DevServer};
use crate::progress::Progress;
use crate::project::Project;
use crate::run;

const TARGET: &str = "windows";

/// What the window's process wrote: a panic, most of all.
pub(crate) fn log_path(project: &Project) -> PathBuf {
    project.native_dir().join(".rahti").join("window.log")
}

/// Where `open` leaves the page the next launch starts on. The debug shell
/// reads it from its own manifest directory, which is `native/`.
fn open_file(project: &Project) -> PathBuf {
    project.native_dir().join(".rahti").join("dev-open")
}

/// The debug shell's executable: the package `init` named, in Cargo's output
/// directory for `native/`.
pub(crate) fn executable(project: &Project) -> PathBuf {
    let native = project.native_dir();
    let target = run::target_directory(&native, std::env::var_os("CARGO_TARGET_DIR").as_deref());
    target
        .join("debug")
        .join(format!("{}-native.exe", project.package))
}

// --------------------------------------------------------------- process

/// Whether process `pid` is still the window: the id alone is not, because
/// Windows gives a finished process's id to the next one that starts.
fn alive(pid: u32, exe: &Path) -> bool {
    let Some(name) = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return false;
    };
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| is_listed(&String::from_utf8_lossy(&output.stdout), pid, &name))
}

/// Whether `tasklist`'s CSV row is that executable under that id.
pub(crate) fn is_listed(csv: &str, pid: u32, name: &str) -> bool {
    csv.lines().any(|line| {
        let mut columns = line.split(',').map(|c| c.trim().trim_matches('"'));
        let image = columns.next().unwrap_or_default().to_lowercase();
        // `tasklist` cuts a long image name at 25 characters.
        let same_image = !image.is_empty() && (image == name || name.starts_with(&image));
        same_image && columns.next() == Some(pid.to_string().as_str())
    })
}

fn stop(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    // The executable stays locked for a moment after its process is gone,
    // and the next thing done is usually to rebuild it.
    std::thread::sleep(Duration::from_millis(400));
}

/// The window of the recorded session, if its process is still that.
fn open_window(project: &Project) -> Option<(u32, PathBuf)> {
    let session = dev::session(project, TARGET)?;
    let pid = u32::try_from(session["pid"].as_u64()?).ok()?;
    let exe = PathBuf::from(session["executable"].as_str()?);
    alive(pid, &exe).then_some((pid, exe))
}

/// Start the window as a process that outlives this command, with what it
/// prints in `window.log`.
fn spawn(project: &Project, exe: &Path) -> Result<u32, NativeError> {
    let log_path = log_path(project);
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| NativeError::io("dev", parent, e))?;
    }
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| NativeError::io("dev", &log_path, e))?;
    let _ = writeln!(log, "--- window started at {} ---", crate::progress::now());
    let errors = log
        .try_clone()
        .map_err(|e| NativeError::io("dev", &log_path, e))?;

    let mut command = Command::new(exe);
    command
        .current_dir(project.native_dir())
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(errors);
    crate::devices::detach(&mut command);
    let child = command.spawn().map_err(|e| {
        NativeError::new(
            "dev",
            format!("could not start the window {}: {e}", exe.display()),
        )
    })?;
    Ok(child.id())
}

// ----------------------------------------------------------------- build

/// Compile the debug shell, told to open `server`.
fn build(project: &Project, server: &str) -> Result<PathBuf, NativeError> {
    let progress = Progress::start(project, "dev --target windows")?;
    let progress = Arc::new(Mutex::new(progress));
    let log = crate::progress::log_path(project);

    let result = (|| {
        run::set_dev_server(project, Some(server))?;
        if let Ok(mut progress) = progress.lock() {
            progress.phase("rust");
        }
        let mut command = Command::new("cargo");
        command.arg("build").current_dir(project.native_dir());
        println!("  running cargo build (in native/)");
        println!("  log: {}", log.display());
        println!();
        let status = crate::progress::run_logged(command, &log, |_| {})
            .map_err(|e| NativeError::new("dev", format!("could not run `cargo build`: {e}")))?;
        if !status.success() {
            return Err(NativeError::new(
                "dev",
                format!(
                    "the native shell did not compile ({status}). The compiler's output is \
                     above, and all of it is in {}.",
                    log.display()
                ),
            ));
        }
        let exe = executable(project);
        if !exe.is_file() {
            return Err(NativeError::at(
                "dev",
                &exe,
                "the build succeeded and left no executable here. Is `native/Cargo.toml` still \
                 the generated one? `cargo rahti native init` says.",
            ));
        }
        if let Ok(mut progress) = progress.lock() {
            progress.merge(serde_json::json!({
                "target": TARGET,
                "profile": "debug",
                "devServer": server,
                "executable": exe,
            }));
        }
        Ok(exe)
    })();

    let mut progress = progress.lock().unwrap_or_else(|e| e.into_inner());
    let summary = progress.finish(result.as_ref().err());
    if result.is_err() {
        let tail = crate::progress::tail(&log, 25);
        if !tail.is_empty() {
            println!();
            println!("  Last lines of {}:", log.display());
            for line in tail {
                println!("    {line}");
            }
        }
    }
    println!();
    println!("  {summary}");
    result
}

// --------------------------------------------------------------- command

/// `cargo rahti native dev --target windows`.
pub fn dev(project: &Project, config: &NativeConfig, args: &Dev) -> Result<(), NativeError> {
    dev::shell_opens_a_server(project)?;
    let warnings = run::prepare(project, config, Platform::Windows, false)?;
    if !warnings.is_empty() {
        crate::doctor::report(&warnings);
        println!();
    }

    let server = dev::ensure_server(project)?;
    let url = server.device_url();
    let built_from = dev::fingerprint(project, config, &url, TARGET);
    let recorded = dev::session(project, TARGET);
    let window = open_window(project);
    let current = recorded
        .as_ref()
        .is_some_and(|session| session["fingerprint"] == built_from.as_str());

    let built = executable(project);
    let (pid, exe, shell) = match window {
        Some((pid, exe)) if current => {
            println!("  window: open and current (process {pid}), so nothing is built");
            (pid, exe, "current")
        }
        // Closed, and the shell it was is still the one wanted.
        None if current && built.is_file() => {
            let pid = spawn(project, &built)?;
            println!("  window: opened again (process {pid}); the shell is current");
            (pid, built, "current")
        }
        other => {
            // Windows will not replace an executable that is running.
            if let Some((pid, _)) = other {
                println!("  window: closing the one that is open (process {pid}) to rebuild it");
                stop(pid);
            }
            println!("  window: building the shell (again only when native/ changes)");
            println!();
            let exe = build(project, &url)?;
            let pid = spawn(project, &exe)?;
            (pid, exe, "built")
        }
    };
    // After a build, which writes `native/Cargo.lock` the first time.
    let built_from = dev::fingerprint(project, config, &url, TARGET);

    let start = config.start_path(TARGET);
    let path = dev::save_session(
        project,
        TARGET,
        serde_json::json!({
            "target": TARGET,
            "pid": pid,
            "executable": exe,
            "identifier": config.identifier,
            "server": server.url,
            "deviceUrl": url,
            "port": server.port,
            "start": start,
            "fingerprint": built_from,
            "shell": shell,
            "updated": crate::progress::now(),
        }),
    )?;

    println!();
    println!("  The window (process {pid}) shows {url}{start}, served by the development server.");
    println!("  Session: {}", path.display());

    if args.detach {
        println!();
        println!("  After an edit:   cargo rahti restart");
        println!(
            "  What went wrong: cargo rahti status          (the window's page reports there)"
        );
        println!("  Look at it:      cargo rahti native screenshot --target windows");
        println!("  Is it open:      cargo rahti native status   (--json for the session)");
        println!("  Stop the server: cargo rahti stop            (and close the window)");
        println!("  Ready: the window follows the development server.");
        return Ok(());
    }

    stay(project, pid, &exe)
}

/// Without `--detach`: apply each save until the window is closed.
fn stay(project: &Project, pid: u32, exe: &Path) -> Result<(), NativeError> {
    println!();
    if let Some(watching) = dev::watcher(project) {
        println!(
            "  `cargo rahti dev` (process {watching}) is already watching this project and \
             applies each edit. Close the window to end."
        );
        while alive(pid, exe) {
            std::thread::sleep(Duration::from_secs(1));
        }
        return Ok(());
    }

    println!(
        "  running cargo rahti dev: each save is applied, and the window follows. Close the \
         window, or press Ctrl+C, to stop."
    );
    println!();
    let mut watcher = dev::cargo_rahti(project, "dev")
        .spawn()
        .map_err(|e| NativeError::new("dev", format!("could not run `cargo rahti dev`: {e}")))?;
    loop {
        if let Ok(Some(status)) = watcher.try_wait() {
            // The watch ended first: nothing keeps the window current now.
            if alive(pid, exe) {
                stop(pid);
            }
            return if status.success() {
                Ok(())
            } else {
                Err(NativeError::new(
                    "dev",
                    format!("`cargo rahti dev` ended ({status}). Its output is above."),
                ))
            };
        }
        if !alive(pid, exe) {
            // The window was closed: end the watch and the server it started,
            // the way the framework's own command asks it to.
            println!();
            println!("  The window was closed: stopping the watch.");
            let _ = dev::cargo_rahti(project, "stop")
                .stdin(Stdio::null())
                .status();
            let _ = watcher.wait();
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

// ---------------------------------------------------------------- status

/// The recorded session, with whether the server and the window are there.
pub(crate) fn status(project: &Project) -> Option<serde_json::Value> {
    let mut report = dev::session(project, TARGET)?;
    let port = u16::try_from(report["port"].as_u64()?).ok()?;
    let server = dev::running_server(project);
    let same_port = server.as_ref().is_some_and(|server| server.port == port);
    let open = open_window(project).is_some();

    dev::describe_server(&mut report, server.as_ref());
    report["appRunning"] = open.into();
    let ready = same_port && open;
    report["ready"] = ready.into();
    if !ready {
        report["next"] = next_step(server.as_ref(), same_port, open).into();
    }
    Some(report)
}

pub(crate) fn next_step(server: Option<&DevServer>, same_port: bool, open: bool) -> &'static str {
    if server.is_none() {
        "The development server is not running. `cargo rahti native dev --target windows \
         --detach` starts it."
    } else if !same_port {
        "The development server is on another port than the window opens. `cargo rahti native \
         dev --target windows --detach` rebuilds the shell for it."
    } else if !open {
        "The window is closed. `cargo rahti native dev --target windows --detach` opens it \
         again."
    } else {
        "`cargo rahti native dev --target windows --detach` puts the session back together."
    }
}

// ------------------------------------------------------------ looking at it

fn no_window() -> NativeError {
    NativeError::new(
        "windows",
        "no window of this application is open under `dev`.\n  \
         Open one with: cargo rahti native dev --target windows --detach",
    )
}

/// The window's client area, drawn by the window itself.
///
/// `PrintWindow` rather than a copy of the screen: it has the page when the
/// window is behind another one, which for a window an agent started is most
/// of the time. A minimized window draws nothing, and is said to be.
///
/// The window is found by walking the process's top-level windows for the
/// visible, unowned one with a title. .NET's `MainWindowHandle` is not it:
/// the shell also owns an invisible-looking event window, and that is the
/// one it returns once the real window has been minimized.
const CAPTURE: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class RahtiWindow {
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint which);
    [DllImport("user32.dll")] static extern int GetWindowTextLength(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out RECT area);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr context, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    public static IntPtr Of(uint wanted) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, data) => {
            uint pid;
            GetWindowThreadProcessId(window, out pid);
            // GW_OWNER = 4
            if (pid == wanted && IsWindowVisible(window) && GetWindow(window, 4) == IntPtr.Zero
                && GetWindowTextLength(window) > 0) {
                found = window;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@
[RahtiWindow]::SetProcessDPIAware() | Out-Null
$window = [RahtiWindow]::Of([uint32]$env:RAHTI_WINDOW_PID)
if ($window -eq [IntPtr]::Zero) { Write-Output 'no-window'; exit 2 }
if ([RahtiWindow]::IsIconic($window)) { Write-Output 'minimized'; exit 3 }
$area = New-Object 'RahtiWindow+RECT'
[RahtiWindow]::GetClientRect($window, [ref]$area) | Out-Null
$width = $area.Right - $area.Left
$height = $area.Bottom - $area.Top
if ($width -le 0 -or $height -le 0) { Write-Output 'no-window'; exit 2 }
$picture = New-Object System.Drawing.Bitmap $width, $height
$graphics = [System.Drawing.Graphics]::FromImage($picture)
$context = $graphics.GetHdc()
# PW_CLIENTONLY | PW_RENDERFULLCONTENT: the page, which a WebView composes itself.
[RahtiWindow]::PrintWindow($window, $context, 3) | Out-Null
$graphics.ReleaseHdc($context)
$picture.Save($env:RAHTI_WINDOW_PICTURE, [System.Drawing.Imaging.ImageFormat]::Png)
"#;

/// `cargo rahti native screenshot --target windows`.
pub fn screenshot(project: &Project, json: bool) -> Result<(), NativeError> {
    let (pid, _) = open_window(project).ok_or_else(no_window)?;
    let dir = project.native_dir().join(".rahti").join("screenshots");
    std::fs::create_dir_all(&dir).map_err(|e| NativeError::io("windows", &dir, e))?;
    let path = dir.join(format!("window-{}.png", crate::progress::now()));

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", CAPTURE])
        .env("RAHTI_WINDOW_PID", pid.to_string())
        .env("RAHTI_WINDOW_PICTURE", &path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| NativeError::new("windows", format!("could not run PowerShell: {e}")))?;
    let said = String::from_utf8_lossy(&output.stdout);
    if said.contains("minimized") {
        return Err(NativeError::new(
            "windows",
            "the window is minimized, and a minimized window draws nothing. Restore it, or \
             start it again with `cargo rahti native open --target windows`, then take the \
             picture again.",
        ));
    }
    let size = std::fs::read(&path)
        .ok()
        .and_then(|bytes| crate::inspect::png_size(&bytes));
    let Some((width, height)) = size else {
        return Err(NativeError::new(
            "windows",
            format!(
                "the window (process {pid}) gave no picture:\n  {}{}",
                said.trim(),
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    };

    if json {
        let report = serde_json::json!({
            "path": path,
            "target": TARGET,
            "pid": pid,
            "width": width,
            "height": height,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!("  window: {width}x{height}");
        println!("  {}", path.display());
    }
    Ok(())
}

/// `cargo rahti native open <path> --target windows`: the window, started
/// again on that page.
pub fn open(project: &Project, path: &str) -> Result<(), NativeError> {
    let (pid, exe) = open_window(project).ok_or_else(no_window)?;
    let shell = project.native_dir().join("src/lib.rs");
    if !std::fs::read_to_string(&shell).is_ok_and(|source| source.contains(".rahti/dev-open")) {
        return Err(NativeError::at(
            "open",
            &shell,
            "this shell cannot be sent to a page: it was generated by an older \
             cargo-rahti-native, or edited.\n  \
             Regenerate it with `cargo rahti native init`, then run `cargo rahti native dev \
             --target windows --detach` again.",
        ));
    }
    let file = open_file(project);
    std::fs::write(&file, path).map_err(|e| NativeError::io("open", &file, e))?;
    stop(pid);
    let pid = spawn(project, &exe)?;

    let mut session = dev::session(project, TARGET).unwrap_or_default();
    session["pid"] = pid.into();
    session["updated"] = crate::progress::now().into();
    let url = session["deviceUrl"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    dev::save_session(project, TARGET, session)?;

    println!("  the window (process {pid}) opens {url}{path}");
    println!("  Look at it with: cargo rahti native screenshot --target windows");
    Ok(())
}

/// `cargo rahti native logs --target windows`: what the window's process
/// printed.
pub fn logs(project: &Project, lines: usize) -> Result<(), NativeError> {
    let path = log_path(project);
    let log = std::fs::read_to_string(&path).map_err(|_| {
        NativeError::at(
            "windows",
            &path,
            "no window has been started under `dev`, so it has printed nothing.\n  \
             Open one with: cargo rahti native dev --target windows --detach",
        )
    })?;
    let all: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let shown = &all[all.len().saturating_sub(lines)..];
    for line in shown {
        println!("{line}");
    }
    println!();
    println!(
        "  window: {} ({} lines, the last {} above)",
        match open_window(project) {
            Some((pid, _)) => format!("open as process {pid}"),
            None => "not open".to_string(),
        },
        all.len(),
        shown.len()
    );
    println!("  {}", path.display());
    Ok(())
}
