//! Reading the command line.
//!
//! Separated from the commands so that parsing can be tested without a project
//! on disk, and read by hand rather than with a parser crate — the same choice
//! `cargo-rahti` makes, for the same reason: the surface is a verb and a
//! handful of flags, and a dependency that read them would be larger than the
//! code that acts on them.
//!
//! ## How this binary is reached
//!
//! Three ways, and all three have to parse:
//!
//! | Typed | `args()` after the executable |
//! | --- | --- |
//! | `cargo rahti-native init` | `["rahti-native", "init"]` |
//! | `cargo rahti native init` | `["native", "init"]` — forwarded by `cargo-rahti` |
//! | `cargo-rahti-native init` | `["init"]` |
//!
//! Cargo turns `cargo <name> <args>` into `<name-binary> <name> <args>`, which
//! is where the first form's leading word comes from. The second is
//! `cargo-rahti` delegating. So the leading words are skipped, and what is
//! left is the same command in every case.

use rahti_native::Platform;

/// What was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Init(Init),
    Doctor(Doctor),
    Icon(Icon),
    Dev(Dev),
    Build(Build),
    Status(Status),
    Devices(Devices),
    Emulator(Emulator),
    Screenshot(Screenshot),
    Open(Open),
    Logs(Logs),
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Init {
    /// Reverse-DNS. Required on a first run, and taken from the existing file
    /// on a repeat.
    pub identifier: Option<String>,
    pub product_name: Option<String>,
    pub version: Option<String>,
    /// `--windows`, `--android`. Empty means "whatever the project already
    /// asked for", which on a first run is both.
    pub targets: Vec<&'static str>,
    /// Take back a generated file that was edited. Never implied.
    pub force: bool,
    /// Depend on a Rahti checkout by path. For working on the framework.
    pub local: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Doctor {
    /// Which target's prerequisites to check. `None` checks every target the
    /// project configured.
    pub target: Option<Platform>,
    /// Also check what only a release build needs — signing, most of all.
    pub release: bool,
    /// The findings as one JSON document on stdout, and nothing else there.
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    /// A square PNG or SVG, relative to the working directory.
    pub source: String,
    /// `#rgb` or `#rrggbb` behind the Android adaptive icon. White by default.
    pub background: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dev {
    pub target: Platform,
    /// Which device or emulator, on Android: a serial, an AVD or `emulator`.
    pub device: Option<String>,
    /// Leave the development server running, and the device or the window
    /// following it, and end, rather than stay and watch the source.
    pub detach: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub target: Platform,
    /// Android only.
    pub format: Option<AndroidFormat>,
    /// A debug build, which on Android is what installs without signing
    /// configured.
    pub debug: bool,
    /// Build one Android ABI rather than all four. A device takes only its
    /// own, and a debug package of all four can outgrow an emulator's storage.
    pub abi: Option<AndroidAbi>,
    /// Install on this `adb` serial and start the application. Implies an APK,
    /// and the device's own ABI unless `abi` names another.
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// Wait for a running build to end before answering.
    pub wait: bool,
    /// Stop waiting after this many seconds, and say it is still running.
    pub timeout: Option<u64>,
    /// The report as JSON on stdout, and nothing else there.
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Devices {
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Emulator {
    /// Which AVD. Without one: the running emulator, or the only AVD.
    pub avd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Screenshot {
    /// The device or the window. Without one: whichever `dev` has a session
    /// for.
    pub target: Option<Platform>,
    /// Which device. Without one: the one `dev` is using, or the only one
    /// attached.
    pub device: Option<String>,
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    /// A path inside the application, such as `_native/android/settings`. Without
    /// one: the page the package starts on.
    pub path: Option<String>,
    pub target: Option<Platform>,
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logs {
    pub target: Option<Platform>,
    pub device: Option<String>,
    /// How many of the last lines to print. The file has all of them.
    pub lines: usize,
}

/// One of the four ABIs an Android package can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidAbi {
    Arm64,
    Arm,
    X86,
    X86_64,
}

impl AndroidAbi {
    /// Android's name, which `ro.product.cpu.abi` reports, or Tauri's.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "arm64-v8a" | "aarch64" | "arm64" => Some(AndroidAbi::Arm64),
            "armeabi-v7a" | "armv7" | "arm" => Some(AndroidAbi::Arm),
            "x86" | "i686" => Some(AndroidAbi::X86),
            "x86_64" => Some(AndroidAbi::X86_64),
            _ => None,
        }
    }

    /// What `cargo tauri android build --target` takes.
    pub fn tauri_target(self) -> &'static str {
        match self {
            AndroidAbi::Arm64 => "aarch64",
            AndroidAbi::Arm => "armv7",
            AndroidAbi::X86 => "i686",
            AndroidAbi::X86_64 => "x86_64",
        }
    }

    /// The Gradle flavor, which names the directory the package lands in.
    pub fn flavor(self) -> &'static str {
        match self {
            AndroidAbi::Arm64 => "arm64",
            AndroidAbi::Arm => "arm",
            AndroidAbi::X86 => "x86",
            AndroidAbi::X86_64 => "x86_64",
        }
    }
}

/// What an Android build produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidFormat {
    /// Installs on a device directly. What testing uses.
    Apk,
    /// What Google Play takes. Not installable as it is — Play builds the
    /// per-device APKs from it.
    Aab,
}

impl AndroidFormat {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "apk" => Some(AndroidFormat::Apk),
            "aab" => Some(AndroidFormat::Aab),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AndroidFormat::Apk => "apk",
            AndroidFormat::Aab => "aab",
        }
    }
}

/// Drop the words cargo and `cargo-rahti` put in front of the real command.
pub fn strip_dispatch(args: &[String]) -> Vec<&str> {
    args.iter()
        .map(String::as_str)
        .skip_while(|a| matches!(*a, "rahti-native" | "rahti" | "native"))
        .collect()
}

/// Parse, or say what was wrong with it.
pub fn parse(args: &[&str]) -> Result<Command, String> {
    match args.first().copied() {
        Some("init") => parse_init(&args[1..]),
        Some("doctor") => parse_doctor(&args[1..]),
        Some("icon") => parse_icon(&args[1..]),
        Some("dev") => parse_dev(&args[1..]),
        Some("build") => parse_build(&args[1..]),
        Some("status") => parse_status(&args[1..]),
        Some("devices") => parse_devices(&args[1..]),
        Some("emulator") => parse_emulator(&args[1..]),
        Some("screenshot") => parse_screenshot(&args[1..]),
        Some("open") => parse_open(&args[1..]),
        Some("logs") => parse_logs(&args[1..]),
        Some("--version" | "-V") => Ok(Command::Version),
        Some("help" | "--help" | "-h") | None => Ok(Command::Help),
        Some(other) => Err(format!(
            "`{other}` is not a `cargo rahti native` command.\n  \
             Expected one of: init, doctor, icon, dev, build, status, devices, emulator, \
             screenshot, open, logs."
        )),
    }
}

fn parse_init(args: &[&str]) -> Result<Command, String> {
    let mut init = Init::default();
    let mut i = 0;

    while i < args.len() {
        match args[i] {
            "--identifier" => init.identifier = Some(value(args, &mut i, "--identifier")?),
            "--name" => init.product_name = Some(value(args, &mut i, "--name")?),
            "--app-version" => init.version = Some(value(args, &mut i, "--app-version")?),
            "--windows" => push_target(&mut init.targets, "windows"),
            "--android" => push_target(&mut init.targets, "android"),
            "--local" => init.local = Some(value(args, &mut i, "--local")?),
            "--force" | "-f" => init.force = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "init")),
        }
        i += 1;
    }

    Ok(Command::Init(init))
}

fn parse_doctor(args: &[&str]) -> Result<Command, String> {
    let mut doctor = Doctor::default();
    let mut i = 0;

    while i < args.len() {
        match args[i] {
            "--target" => doctor.target = Some(target(args, &mut i)?),
            "--release" => doctor.release = true,
            "--json" => doctor.json = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "doctor")),
        }
        i += 1;
    }

    Ok(Command::Doctor(doctor))
}

fn parse_icon(args: &[&str]) -> Result<Command, String> {
    let mut source = None;
    let mut background = None;
    let mut i = 0;

    while i < args.len() {
        match args[i] {
            "--background" => {
                let raw = value(args, &mut i, "--background")?;
                if !hex_colour(&raw) {
                    return Err(format!(
                        "`{raw}` is not a colour `--background` takes.\n  \
                         Expected `#rgb` or `#rrggbb`."
                    ));
                }
                background = Some(raw);
            }
            "--help" | "-h" => return Ok(Command::Help),
            flag if flag.starts_with('-') => return Err(unknown(flag, "icon")),
            path if source.is_none() => source = Some(path.to_string()),
            extra => {
                return Err(format!(
                    "`icon` takes one source image, and `{extra}` is a second."
                ));
            }
        }
        i += 1;
    }

    let source = source.ok_or_else(|| {
        "`icon` needs a square PNG or SVG.\n  \
         cargo rahti native icon public/images/logo.svg"
            .to_string()
    })?;
    Ok(Command::Icon(Icon { source, background }))
}

fn hex_colour(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 3 | 6) && digits.chars().all(|c| c.is_ascii_hexdigit())
    })
}

fn parse_dev(args: &[&str]) -> Result<Command, String> {
    let mut platform = None;
    let mut device = None;
    let mut detach = false;
    let mut i = 0;

    while i < args.len() {
        match args[i] {
            "--target" => platform = Some(target(args, &mut i)?),
            "--device" => device = Some(value(args, &mut i, "--device")?),
            "--detach" => detach = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "dev")),
        }
        i += 1;
    }

    let target = platform.ok_or_else(|| required_target("dev"))?;
    if device.is_some() && target != Platform::Android {
        return Err(
            "`--device` names an Android device or emulator, and only Android has \
                    one.\n  Drop it, or use `--target android`."
                .to_string(),
        );
    }

    Ok(Command::Dev(Dev {
        target,
        device,
        detach,
    }))
}

fn parse_build(args: &[&str]) -> Result<Command, String> {
    let mut platform = None;
    let mut format = None;
    let mut debug = false;
    let mut abi = None;
    let mut device = None;
    let mut i = 0;

    while i < args.len() {
        match args[i] {
            "--target" => platform = Some(target(args, &mut i)?),
            "--format" => {
                let raw = value(args, &mut i, "--format")?;
                format = Some(AndroidFormat::parse(&raw).ok_or_else(|| {
                    format!(
                        "`{raw}` is not an Android package format.\n  \
                         Expected `apk` — installs on a device — or `aab`, which is what \
                         Google Play takes."
                    )
                })?);
            }
            "--debug" => debug = true,
            "--abi" => {
                let raw = value(args, &mut i, "--abi")?;
                abi = Some(AndroidAbi::parse(&raw).ok_or_else(|| {
                    format!(
                        "`{raw}` is not an Android ABI.\n  \
                         Expected `arm64-v8a`, `armeabi-v7a`, `x86` or `x86_64`."
                    )
                })?);
            }
            "--device" => device = Some(value(args, &mut i, "--device")?),
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "build")),
        }
        i += 1;
    }

    let target = platform.ok_or_else(|| required_target("build"))?;

    // Refused rather than ignored: a Windows build that quietly accepted
    // `--format aab` would look like it had produced one.
    if format.is_some() && target != Platform::Android {
        return Err(format!(
            "`--format` chooses between an Android APK and an AAB, and `--target {target}` \
             builds neither.\n  \
             A Windows build produces an executable and an installer, and takes no format."
        ));
    }
    if (abi.is_some() || device.is_some()) && target != Platform::Android {
        return Err(
            "`--abi` and `--device` describe an Android package, and only Android has \
             either.\n  Drop them, or use `--target android`."
                .to_string(),
        );
    }
    // Refused for the same reason: nothing installs an AAB on a device.
    if device.is_some() && format == Some(AndroidFormat::Aab) {
        return Err(
            "`--device` installs the package, and an AAB does not install.\n  \
             Drop `--format aab`, which leaves an APK."
                .to_string(),
        );
    }

    Ok(Command::Build(Build {
        target,
        format,
        debug,
        abi,
        device,
    }))
}

fn parse_status(args: &[&str]) -> Result<Command, String> {
    let mut status = Status::default();
    let mut i = 0;

    while i < args.len() {
        match args[i] {
            "--wait" => status.wait = true,
            "--timeout" => {
                let raw = value(args, &mut i, "--timeout")?;
                status.timeout = Some(raw.parse().map_err(|_| {
                    format!("`--timeout` takes a number of seconds, and `{raw}` is not one.")
                })?);
                status.wait = true;
            }
            "--json" => status.json = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "status")),
        }
        i += 1;
    }

    Ok(Command::Status(status))
}

fn parse_devices(args: &[&str]) -> Result<Command, String> {
    let mut devices = Devices::default();
    for arg in args {
        match *arg {
            "--json" => devices.json = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "devices")),
        }
    }
    Ok(Command::Devices(devices))
}

fn parse_emulator(args: &[&str]) -> Result<Command, String> {
    let mut emulator = Emulator::default();
    for arg in args {
        match *arg {
            "--help" | "-h" => return Ok(Command::Help),
            flag if flag.starts_with('-') => return Err(unknown(flag, "emulator")),
            avd if emulator.avd.is_none() => emulator.avd = Some(avd.to_string()),
            extra => {
                return Err(format!(
                    "`emulator` takes one AVD name, and `{extra}` is a second."
                ));
            }
        }
    }
    Ok(Command::Emulator(emulator))
}

fn parse_screenshot(args: &[&str]) -> Result<Command, String> {
    let mut screenshot = Screenshot::default();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--target" => screenshot.target = Some(target(args, &mut i)?),
            "--device" => screenshot.device = Some(value(args, &mut i, "--device")?),
            "--json" => screenshot.json = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "screenshot")),
        }
        i += 1;
    }
    device_is_androids(screenshot.target, screenshot.device.as_deref())?;
    Ok(Command::Screenshot(screenshot))
}

fn parse_open(args: &[&str]) -> Result<Command, String> {
    let mut path = None;
    let mut device = None;
    let mut platform = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--target" => platform = Some(target(args, &mut i)?),
            "--device" => device = Some(value(args, &mut i, "--device")?),
            "--help" | "-h" => return Ok(Command::Help),
            flag if flag.starts_with('-') => return Err(unknown(flag, "open")),
            page if path.is_none() => path = Some(page.to_string()),
            extra => {
                return Err(format!("`open` takes one path, and `{extra}` is a second."));
            }
        }
        i += 1;
    }
    device_is_androids(platform, device.as_deref())?;
    Ok(Command::Open(Open {
        path,
        target: platform,
        device,
    }))
}

fn parse_logs(args: &[&str]) -> Result<Command, String> {
    let mut logs = Logs {
        target: None,
        device: None,
        lines: 60,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--target" => logs.target = Some(target(args, &mut i)?),
            "--device" => logs.device = Some(value(args, &mut i, "--device")?),
            "--lines" => {
                let raw = value(args, &mut i, "--lines")?;
                logs.lines = raw.parse().map_err(|_| {
                    format!("`--lines` takes a number of lines, and `{raw}` is not one.")
                })?;
            }
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(unknown(other, "logs")),
        }
        i += 1;
    }
    device_is_androids(logs.target, logs.device.as_deref())?;
    Ok(Command::Logs(logs))
}

/// `--device` with `--target windows` is two answers to one question.
fn device_is_androids(target: Option<Platform>, device: Option<&str>) -> Result<(), String> {
    if device.is_some() && target == Some(Platform::Windows) {
        return Err(
            "`--device` names an Android device, and `--target windows` is the window on \
             this machine.\n  Drop one of them."
                .to_string(),
        );
    }
    Ok(())
}

fn push_target(targets: &mut Vec<&'static str>, name: &'static str) {
    if !targets.contains(&name) {
        targets.push(name);
    }
}

fn target(args: &[&str], i: &mut usize) -> Result<Platform, String> {
    let raw = value(args, i, "--target")?;
    Platform::parse_target(&raw).ok_or_else(|| {
        format!(
            "`{raw}` is not a native target.\n  \
             Rahti packages `windows` and `android`."
        )
    })
}

fn value(args: &[&str], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    let Some(value) = args.get(*i) else {
        return Err(format!("`{flag}` needs a value."));
    };
    // A flag where a value should be is a missing value, not a value that
    // happens to start with a dash.
    if value.starts_with("--") {
        return Err(format!("`{flag}` needs a value, and `{value}` is a flag."));
    }
    Ok((*value).to_string())
}

fn required_target(command: &str) -> String {
    format!(
        "`{command}` needs to know which package to work on.\n  \
         cargo rahti native {command} --target windows\n  \
         cargo rahti native {command} --target android"
    )
}

fn unknown(flag: &str, command: &str) -> String {
    format!("`{flag}` is not an option of `{command}`. Run `cargo rahti native --help`.")
}
