//! `cargo rahti native` — optional Windows and Android packaging for a Rahti
//! application.
//!
//! A separate executable from `cargo-rahti`, and that is the whole reason
//! native support can be called optional. `cargo-rahti` is what every Rahti
//! project uses and it knows nothing about Tauri; this is installed by the
//! people who want a package:
//!
//! ```text
//! cargo install cargo-rahti-native
//! ```
//!
//! `cargo rahti native …` reaches it through a delegation in `cargo-rahti`,
//! which is a `Command` spawn and adds no dependency. `cargo rahti-native …`
//! reaches it directly, through cargo's own subcommand dispatch. Both arrive
//! here — see [`args::strip_dispatch`].
//!
//! ## What it does not do
//!
//! It does not install anything. No SDK, no toolchain, no Tauri CLI, and no
//! change to a global rustup configuration. `doctor` says what is missing and
//! prints the command to run; the person whose machine it is runs it.

mod android_bridge;
mod args;
mod cookies;
mod dev;
mod devices;
mod doctor;
mod downloads;
mod icons;
mod init;
mod inspect;
mod launch_screen;
mod progress;
mod project;
mod release_key;
mod run;
mod schema;
mod shell;
mod window;

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;

use std::process::ExitCode;

use rahti_native::{NativeConfig, NativeError, Platform};

use args::Command;
use project::Project;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    // Before anything is spawned: see `progress::run_logged`.
    progress::keep_inherited_handles();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let argv = args::strip_dispatch(&raw);

    let command = match args::parse(&argv) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    let result = match command {
        Command::Help => {
            print!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("cargo-rahti-native {VERSION}");
            return ExitCode::SUCCESS;
        }
        Command::Init(ref init_args) => in_project(|project| init::run(project, init_args)),
        Command::Doctor(ref doctor_args) => in_project(|project| {
            let config = load_config(project)?;
            let targets = match doctor_args.target {
                Some(target) => vec![target],
                // Nothing named: check what the project actually builds. A
                // report about a platform you are not shipping is a report
                // people learn to skip.
                None => config
                    .targets
                    .iter()
                    .filter_map(|t| Platform::parse_target(t))
                    .collect(),
            };

            if doctor_args.json {
                let findings = doctor::examine(project, &config, &targets, doctor_args.release);
                println!("{}", doctor::to_json(&findings));
                if doctor::blocked(&findings) {
                    return Err(NativeError::new(
                        "doctor",
                        "something a build needs is missing.",
                    ));
                }
                return Ok(());
            }

            println!();
            println!("  {} {}", config.product_name, config.identifier);
            println!(
                "  checking: {}",
                targets
                    .iter()
                    .map(|t| t.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            println!();

            let findings = doctor::examine(project, &config, &targets, doctor_args.release);
            doctor::report(&findings);
            println!();

            if doctor::blocked(&findings) {
                return Err(NativeError::new(
                    "doctor",
                    "something a build needs is missing. Each line above says what to run.",
                ));
            }
            println!("  Ready.");
            Ok(())
        }),
        Command::Icon(ref icon_args) => in_project(|project| icons::generate(project, icon_args)),
        Command::Dev(ref dev_args) => in_project(|project| {
            let config = load_config(project)?;
            run::dev(project, &config, dev_args)
        }),
        Command::Build(ref build_args) => in_project(|project| {
            let config = load_config(project)?;
            run::build(project, &config, build_args)
        }),
        Command::Status(ref status_args) => {
            in_project(|project| progress::status(project, status_args))
        }
        Command::Devices(ref devices_args) => devices::list(devices_args),
        Command::Emulator(ref emulator_args) => {
            in_project(|project| devices::emulator(project, emulator_args))
        }
        Command::Screenshot(ref screenshot_args) => {
            in_project(|project| inspect::screenshot(project, screenshot_args))
        }
        Command::Open(ref open_args) => in_project(|project| {
            let config = load_config(project)?;
            inspect::open(project, &config, open_args)
        }),
        Command::Logs(ref logs_args) => in_project(|project| {
            let config = load_config(project)?;
            inspect::logs(project, &config, logs_args)
        }),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!();
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Find the project, then do the thing.
fn in_project(work: impl FnOnce(&Project) -> Result<(), NativeError>) -> Result<(), NativeError> {
    let here = std::env::current_dir().map_err(|e| {
        NativeError::new("project", format!("cannot read the working directory: {e}"))
    })?;
    let project = Project::discover(&here)?;
    work(&project)
}

fn load_config(project: &Project) -> Result<NativeConfig, NativeError> {
    NativeConfig::load(&project.native_config())
}

fn usage() -> String {
    format!(
        "cargo-rahti-native {VERSION}
Package a Rahti application for Windows and Android.

The application is the one you already have. Its Rust backend is compiled for
the target platform and runs inside the installed program; the operating
system's WebView loads the same server-rendered pages, the same PulsePoint
runtime, the same rpcs and the same sockets. Nothing is converted, and the
controls on screen are a WebView's, not the platform's.

USAGE:
    cargo rahti native init [options]
    cargo rahti native doctor [--target <target>] [--release] [--json]
    cargo rahti native icon <image> [--background <colour>]
    cargo rahti native dev --target windows
    cargo rahti native dev --target android [--device <serial|avd|emulator>]
                           [--detach]
    cargo rahti native build --target <target> [--format apk|aab] [--debug]
                             [--abi <abi>] [--device <serial|avd|emulator>]
    cargo rahti native status [--wait] [--timeout <seconds>] [--json]
    cargo rahti native devices [--json]
    cargo rahti native emulator [<avd>]
    cargo rahti native screenshot [--target <t>] [--device <serial>] [--json]
    cargo rahti native open [<path>] [--target <t>] [--device <serial>]
    cargo rahti native logs [--target <t>] [--device <serial>] [--lines <n>]

    <target> is `windows` or `android`.

INIT:
    Writes native/ — the Tauri shell — and rahti.native.json beside it.
    Additive and idempotent: run it again after editing the configuration and
    the shell is brought back into agreement with it. A generated file you
    have edited is left alone and reported.

    Each package opens on its own route tree once the application has one:
    src/native/android/ at /_native/android, src/native/desktop/ at
    /_native/desktop, the website everywhere else. `init` records a tree that
    has a page as `start.<target>` in rahti.native.json, unless that entry is
    already set.

    --identifier <id>  Reverse-DNS, for example com.example.myapp. Required
                       the first time. It is the Android package name, so
                       every segment must be a legal Java identifier and a
                       hyphen is refused. Changing it later makes a different
                       application.
    --name <name>      What the installed application is called. Defaults to
                       the cargo package name, title-cased.
    --app-version <v>  major.minor.patch, all numeric. Defaults to the cargo
                       package version.
    --windows          Build a Windows package.
    --android          Build an Android package.
                       Naming neither, the first time, means both.
    --local <path>     Depend on a rahti-native checkout by path rather than
                       by version. For working on the framework itself.
                       Recorded in rahti.native.json, so a later run does not
                       need it.
                       It has to name the same Rahti checkout the project's
                       own `--local` did: two copies of one `rahti` version
                       in a dependency graph is a lockfile collision cargo
                       refuses, not something it resolves.
    -f, --force        Take back a generated file you have edited. What it
                       replaces is not kept anywhere.

DOCTOR:
    Checks only what the target needs, and never installs anything. Every
    failure says what is missing, why it is needed, and the command to run.
    Also says which page each package opens on, and warns when it is not
    there.

    --target <target>  Just this one. Without it, every target the project
                       configured.
    --release          Also check what only a release needs — signing, most
                       of all.
    --json             One JSON document on stdout: `ready`, and each
                       finding's `name`, `state` and `advice`. For agents and
                       scripts. Exits non-zero when `ready` is false.

ICON:
    Rewrites native/icons/ from one square PNG or SVG, at every size Windows
    and Android ask for, with the Android adaptive layer inside the safe zone
    launcher masks leave alone. Use this rather than `cargo tauri icon`, which
    draws that layer edge to edge, so launchers crop the logo.

    --background <c>   `#rgb` or `#rrggbb` behind the Android adaptive icon.
                       White by default.

DEV:
    Runs the application on this machine, under the development server, and
    shows it in a debug shell: on a device for Android, in the package's
    window for Windows. An edit never rebuilds a package. It starts the
    server (`cargo rahti restart`) unless one is running, builds a shell that
    opens it — once, and again only when native/ or rahti.native.json changes
    — then runs `cargo rahti dev`, which applies each save, and the device or
    the window follows: markup at once, a stylesheet in place, Rust when the
    new server is up, a compile error over the page. The bridge is the real
    one. It is not the package: `build` still proves that.

    Android forwards the server's port to the device with `adb reverse` and
    installs the shell there. With no device and no emulator on the machine
    it says how to get one, and how to go on in a browser at phone size; it
    installs nothing. Windows starts the window as a process of its own and
    stays until it is closed.

    --device <d>       Android: an `adb devices` serial, an AVD name, or
                       `emulator`. Without it: the only attached device, or
                       the emulator, which is started if it is not running.
    --detach           End once the device or the window shows the
                       application, and leave the server running. For
                       agents: after it, an edit is `cargo rahti restart`,
                       the page's errors are in `cargo rahti status`, and
                       `cargo rahti native status` says whether the session
                       still holds. Sessions are recorded in
                       native/.rahti/dev.json.

BUILD:
    Windows produces an NSIS .exe installer and an .msi. Android produces an
    APK, an AAB, or both. Every package is copied to
    native/packages/<windows|android>/<release|debug>/ as
    <product>-<version>-<variant>[-debug].<ext>, and those paths are printed
    at the end and recorded, with the warnings, in native/.rahti/build.json.

    --format apk       Installs on a device directly. What testing wants.
    --format aab       What Google Play takes. Not installable as it is.
    --debug            A debug build. On Android this is what installs
                       without signing configured. It carries the values
                       `development.env` names, so do not pass it on.
    --abi <abi>        One Android ABI: arm64-v8a, armeabi-v7a, x86 or x86_64.
                       Much smaller than all four, which a debug build can
                       make too large for an emulator.
    --device <d>       An `adb devices` serial, an AVD name, or `emulator` (the
                       running emulator, or the only AVD). An AVD that is not
                       running is booted first. Builds an APK for that
                       device's ABI, installs it and starts the application,
                       then exits. This is the package itself, application
                       included; `dev` is the fast loop.

    While it runs, native/.rahti/build.json says `state: running`, the phase
    and the process; at the end, how long each phase took. The full output is
    in native/.rahti/build.log, and a failure repeats its last lines at the
    end. A second build of the same project is refused while one runs.

STATUS:
    What the current or last build is doing or did, from build.json. Exits
    zero only for a build that succeeded. After a `dev`, also its sessions
    (`dev.android`, `dev.windows` in the JSON): whether the server runs, the
    device is attached with its port forwarded, the application or the
    window is running, and the command that restores whichever does not hold
    (`ready` and `next`).

    --wait             Wait for a running build to end first.
    --timeout <s>      Stop waiting after this many seconds (implies --wait).
    --json             The report as JSON, and nothing else on stdout.

DEVICES:
    Attached devices with their state, model and ABI, and the AVDs this
    machine can start. With neither, how to attach a phone or make an
    emulator on this machine (`advice` in the JSON). `--json` for agents.

EMULATOR:
    Have an emulator ready and print its serial: the AVD named, or without a
    name the running emulator or the only AVD. Starts it detached if it is not
    running, waits for it to finish booting, then exits.

SCREENSHOT, OPEN, LOGS:
    A device or the window, for whoever cannot look at it. Each ends at once.

    --target <t>       `android` or `windows`. Without it: whichever `dev`
                       has a session for, and it has to be said when there
                       are both.
    --device <d>       Android: which device. Without it: the one `dev` is
                       using, or the only one attached.

    screenshot         A PNG in native/.rahti/screenshots/, and its path: a
                       device's screen, or the window's page (also when
                       another window covers it; not when it is minimized).
                       `--json` gives `path`, `width`, `height`, and `serial`
                       or `pid`.
    open [<path>]      Restart the application under `dev` on that page, for
                       example `open _native/android/settings`; without a
                       path, on the page the package starts on. The leading slash is
                       optional, and Git Bash on Windows rewrites one, so
                       leave it off there. Only a shell `dev` started takes
                       it: a package opens where rahti.native.json says.
    logs               Android: what it logged for the application, and its
                       crashes, in native/.rahti/device.log, with what the
                       last crash died of. Windows: what the window's process
                       printed, in native/.rahti/window.log. The last lines
                       are printed; `--lines <n>` prints more or fewer (60).
                       What the page itself reported is in `cargo rahti
                       status`, not here.

    -h, --help         Print this message.
    -V, --version      Print the version.

PREREQUISITES:
    Packaging is delegated to Tauri's own CLI, which is a separate install:

        cargo install tauri-cli --version \"^2.8\" --locked

    `cargo rahti native doctor` checks for it, and for the Android SDK, NDK,
    JDK and Rust targets when Android is a target.
"
    )
}
