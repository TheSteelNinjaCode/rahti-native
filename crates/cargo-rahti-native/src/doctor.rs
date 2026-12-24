//! `cargo rahti native doctor` — what is missing, and what to do about it.
//!
//! Native packaging fails at the end of a long build far more often than at
//! the start of a short one. A missing Android NDK is discovered after Gradle
//! has been downloaded; a missing Rust target after Tauri has compiled. So the
//! checks are here, they run before `dev` and `build`, and every failure says
//! four things: what is missing, why it is needed, how to get it, and which
//! command to run again.
//!
//! ## What it does not do
//!
//! It does not install anything. A tool that silently downloaded an Android
//! SDK, changed a global rustup configuration or fetched a JDK would be doing
//! something the person running it did not ask for, on a machine that is
//! theirs. Every failure prints the command *they* can run.
//!
//! ## Only what the target needs
//!
//! A Windows-only project is not told about the Android NDK. A check that
//! reports problems with something you are not building teaches people to
//! ignore it.

use std::path::{Path, PathBuf};
use std::process::Command;

use rahti_native::{DatabaseMode, NativeConfig, Platform};

use crate::project::Project;

/// One check and how it went.
pub struct Finding {
    pub name: String,
    pub state: State,
    /// Why it is needed, and how to supply it. Empty when it is fine.
    pub advice: String,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum State {
    /// Present, and the build will use it.
    Ok,
    /// Absent, and the build cannot proceed without it.
    Missing,
    /// Absent, and the build will work without it — release signing, an
    /// emulator.
    Warning,
}

impl Finding {
    fn ok(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Finding {
            name: name.into(),
            state: State::Ok,
            advice: detail.into(),
        }
    }

    fn missing(name: impl Into<String>, advice: impl Into<String>) -> Self {
        Finding {
            name: name.into(),
            state: State::Missing,
            advice: advice.into(),
        }
    }

    pub(crate) fn warning(name: impl Into<String>, advice: impl Into<String>) -> Self {
        Finding {
            name: name.into(),
            state: State::Warning,
            advice: advice.into(),
        }
    }

    pub(crate) fn to_json(&self) -> serde_json::Value {
        let state = match self.state {
            State::Ok => "ok",
            State::Missing => "missing",
            State::Warning => "warning",
        };
        // The line breaks are the terminal's. In JSON they are padding.
        let advice = self
            .advice
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ");
        serde_json::json!({ "name": self.name, "state": state, "advice": advice })
    }
}

/// `doctor --json`: one document, for a caller that decides from it.
pub fn to_json(findings: &[Finding]) -> serde_json::Value {
    serde_json::json!({
        "ready": !blocked(findings),
        "findings": findings.iter().map(Finding::to_json).collect::<Vec<_>>(),
    })
}

/// Every check that applies to `targets`.
pub fn examine(
    project: &Project,
    config: &NativeConfig,
    targets: &[Platform],
    release: bool,
) -> Vec<Finding> {
    let mut findings = vec![shared_startup(project), native_shell(project), tauri_cli()];
    findings.extend(shell_release(project));
    findings.extend(shell_agreement(project, config));
    findings.extend(launcher_icons(project));
    findings.extend(release_database(config, release));
    findings.extend(
        targets
            .iter()
            .filter_map(|t| start_page(project, config, t.name())),
    );

    for target in targets {
        match target {
            Platform::Windows => findings.extend(windows(release)),
            Platform::Android => {
                findings.extend(android(project, config, release));
                findings.push(push(project, config));
            }
            Platform::Other => {}
        }
    }
    findings
}

/// Whether every check that has to pass, passed.
pub fn blocked(findings: &[Finding]) -> bool {
    findings.iter().any(|f| f.state == State::Missing)
}

// --------------------------------------------------------------- shared

/// A release with a remote database starts with nothing to connect to.
///
/// A warning rather than a refusal because an application may deliberately
/// run without one, and it is said here because nothing else does: the
/// package builds, installs and opens, and its pages are simply empty.
pub(crate) fn release_database(config: &NativeConfig, release: bool) -> Option<Finding> {
    (release && config.database.mode == DatabaseMode::Remote).then(|| {
        Finding::warning(
            "release database",
            "`database.mode` is `remote`, and a release package has no DATABASE_URL.\n   \
             Development builds take it from `.env`. A release must not: anything in a\n   \
             package can be read back out of it, and a database password in a public\n   \
             installer is full access for everyone who downloads it.\n   \
             Host the backend on a public address and name it in `android.remote`, which\n   \
             the Android package then opens; or set `database.mode` to `sqlite-local` for\n   \
             data that belongs on the device.",
        )
    })
}

/// Where a package opens, and whether there is a page there.
///
/// A missing one is a warning and not a refusal: the check reads folder names,
/// and a route a build script or a dynamic segment supplies is one it cannot
/// see. What it catches is the common case, a `start` naming a tree nobody
/// has written yet, where the package builds, installs and opens on a 404.
pub(crate) fn start_page(
    project: &Project,
    config: &NativeConfig,
    target: &str,
) -> Option<Finding> {
    let tree = crate::project::start_tree(target)?;
    let path = config.start_path(target);
    let name = format!("{target} start page");

    if path == "/" {
        let page = crate::project::page_location(tree);
        return Some(Finding::ok(
            name,
            format!(
                "opens on /, the website's pages. For screens of its own: write \
                 {page} (or run `cargo rahti generate native-routes`) and run \
                 `cargo rahti native init` (native/README.md)"
            ),
        ));
    }
    if project.has_page(path) {
        return Some(Finding::ok(name, format!("opens on {path}")));
    }
    let page = crate::project::page_location(path);
    Some(Finding::warning(
        name,
        format!(
            "`start.{target}` is `{path}`, and {page} is not there, so the \
             package would open on a 404. \
             Fix: write {page} (with a layout.rs beside it), or remove \
             `start.{target}` from rahti.native.json to open on /."
        ),
    ))
}

/// Whether the Android package receives push, and what it would take.
pub(crate) fn push(project: &Project, config: &NativeConfig) -> Finding {
    let native = project.native_dir();
    if let Some(problem) = crate::android_bridge::push_problem(&native, &config.identifier) {
        return Finding::missing("android push", problem);
    }
    if crate::android_bridge::push_configured(&native) {
        return Finding::ok("android push", "on, from native/google-services.json");
    }
    Finding::ok(
        "android push",
        "off. To turn it on: in the Firebase console add an Android app with the package          name of this application, and put its google-services.json in native/",
    )
}

/// The framework's mark on an application that is not the framework.
fn launcher_icons(project: &Project) -> Option<Finding> {
    crate::icons::is_placeholder(project).then(|| {
        Finding::warning(
            "launcher icons",
            "native/icons/ is still the Rahti mark, so that is what users will see.\n   \
             Fix: cargo rahti native icon path/to/logo.svg",
        )
    })
}

/// Whether the shell's files still say what `rahti.native.json` says.
///
/// Whether the shell builds against the `rahti-native` this tool writes for.
///
/// `init` carries the version into `native/Cargo.toml` and leaves an edited
/// one alone, so a shell with one dependency of its own stays on the release
/// before. That release brings its own `rahti` beside the application's, and
/// the build ends in type errors that name neither.
pub(crate) fn shell_release(project: &Project) -> Option<Finding> {
    let wanted = crate::shell::NATIVE_VERSION;
    let manifest = std::fs::read_to_string(project.native_dir().join("Cargo.toml")).ok()?;
    let found = native_requirement(&manifest)?;
    // What Cargo treats as one release line: `0.4` of `0.4.2`.
    let line = |version: &str| -> Vec<String> {
        version
            .trim_start_matches(['^', '=', '~', ' '])
            .split('.')
            .take(2)
            .map(str::to_string)
            .collect()
    };
    if line(&found) == line(wanted) {
        return Some(Finding::ok("rahti-native release", found));
    }
    Some(Finding::missing(
        "rahti-native release",
        format!(
            "native/Cargo.toml asks for rahti-native {found}, and this tool writes a shell for {wanted}.\n   \
             Fix: set `rahti-native = {{ version = \"{wanted}\" }}` there, or run\n   \
             cargo rahti native init --force, which does not keep what it replaces."
        ),
    ))
}

/// The version `native/Cargo.toml` asks `rahti-native` for, or `None` when it
/// names a path and no version.
fn native_requirement(manifest: &str) -> Option<String> {
    let value = manifest.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == "rahti-native").then(|| value.trim())
    })?;
    let version = match value.strip_prefix('{') {
        Some(table) => table
            .split_once("version")?
            .1
            .trim_start()
            .strip_prefix('=')?,
        None => value,
    };
    Some(version.split('"').nth(1)?.to_string())
}

/// `init` carries these values into the shell, and rightly leaves a file you
/// edited alone. So after a rename an edited shell keeps the old name, and the
/// only trace is one line in the output of the `init` that kept it.
pub(crate) fn shell_agreement(project: &Project, config: &NativeConfig) -> Option<Finding> {
    let native = project.native_dir();
    let mut stale = Vec::new();

    if let Ok(source) = std::fs::read_to_string(native.join("src/lib.rs")) {
        for (constant, wanted) in [
            ("WINDOW_TITLE", &config.window.title),
            ("IDENTIFIER", &config.identifier),
        ] {
            if let Some(found) = shell_constant(&source, constant)
                && found != *wanted
            {
                stale.push(format!(
                    "native/src/lib.rs: {constant} is {found:?}, and rahti.native.json says {wanted:?}"
                ));
            }
        }
    }

    if let Some(conf) = std::fs::read_to_string(native.join("tauri.conf.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    {
        for (field, wanted) in [
            ("productName", &config.product_name),
            ("identifier", &config.identifier),
            ("version", &config.version),
        ] {
            if let Some(found) = conf[field].as_str()
                && found != wanted
            {
                stale.push(format!(
                    "native/tauri.conf.json: {field} is {found:?}, and rahti.native.json says {wanted:?}"
                ));
            }
        }
    }

    if stale.is_empty() {
        return native
            .join("src/lib.rs")
            .is_file()
            .then(|| Finding::ok("shell agrees with rahti.native.json", String::new()));
    }

    Some(Finding::warning(
        "shell agrees with rahti.native.json",
        format!(
            "{}\n   \
             Fix: change those values by hand if the file was edited on purpose, or run\n   \
             cargo rahti native init --force, which does not keep what it replaces.",
            stale.join("\n   ")
        ),
    ))
}

/// The value of a `const NAME: &str = "…";` line in the generated shell.
fn shell_constant(source: &str, name: &str) -> Option<String> {
    let prefix = format!("const {name}: &str = ");
    let line = source
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()))?;
    serde_json::from_str(line.trim().strip_suffix(';')?).ok()
}

fn shared_startup(project: &Project) -> Finding {
    if project.has_shared_startup() {
        return Finding::ok(
            "shared application startup",
            "src/lib.rs exposes initialize_application",
        );
    }
    Finding::missing(
        "shared application startup",
        format!(
            "The native shell starts the same application the web binary does, by calling\n     \
             `{}::initialize_application()`. This project's src/lib.rs does not define it.\n   \
             A project scaffolded before native support has its startup in src/main.rs, where a\n   \
             Tauri host cannot reach it — on Android the operating system calls into a library,\n   \
             not a `main`.\n   \
             Fix: cargo rahti upgrade --force src/main.rs src/lib.rs",
            project.lib
        ),
    )
}

fn native_shell(project: &Project) -> Finding {
    let manifest = project.native_dir().join("Cargo.toml");
    if manifest.is_file() {
        return Finding::ok(
            "native shell",
            format!("{}", project.native_dir().display()),
        );
    }
    Finding::missing(
        "native shell",
        "This project has no native/ directory yet.\n   \
         Fix: cargo rahti native init --identifier com.example.myapp --windows",
    )
}

/// Delegated to rather than embedded, and this is where that costs something.
///
/// The alternative — linking `tauri-cli` into this binary — would pin the CLI
/// to whatever Tauri version this tool was released against, while the shell's
/// `tauri` dependency is application-owned and upgraded on the application's
/// schedule. Two versions that have to match, released by two people, is worse
/// than one prerequisite that is checked and named.
fn tauri_cli() -> Finding {
    match run(&mut cargo_tauri(&["--version"])) {
        Some(version) if supported_tauri_cli(&version) => {
            Finding::ok("cargo tauri", version.trim().to_string())
        }
        Some(version) => Finding::missing(
            "cargo tauri",
            format!(
                "{} is installed, but Rahti native packaging needs Tauri CLI 2.8 or newer:\n   \
                 it is the oldest one these packages are built with.\n   \
                 Fix: cargo install tauri-cli --version \"^2.8\" --locked --force",
                version.trim()
            ),
        ),
        None => Finding::missing(
            "cargo tauri",
            "Rahti delegates packaging to Tauri's own CLI, which is not installed.\n   \
             It is a separate tool so that it can track the `tauri` version in native/Cargo.toml,\n   \
             which is yours to upgrade.\n   \
             Fix: cargo install tauri-cli --version \"^2.8\" --locked",
        ),
    }
}

fn supported_tauri_cli(output: &str) -> bool {
    let Some(version) = output
        .split_whitespace()
        .find(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit()))
    else {
        return false;
    };
    let mut numbers = version.split('.').filter_map(|part| {
        let digits: String = part
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        (!digits.is_empty())
            .then(|| digits.parse::<u64>().ok())
            .flatten()
    });
    let Some(major) = numbers.next() else {
        return false;
    };
    let Some(minor) = numbers.next() else {
        return false;
    };
    major == 2 && minor >= 8
}

#[cfg(test)]
#[path = "tests/doctor.rs"]
mod tests;

// -------------------------------------------------------------- windows

fn windows(release: bool) -> Vec<Finding> {
    let mut findings = vec![rust_target(
        "x86_64-pc-windows-msvc",
        "The Rust target a Windows package is compiled for.",
    )];

    findings.push(match run(Command::new("link").arg("/?")) {
        Some(_) => Finding::ok("MSVC toolchain", "link.exe is on PATH"),
        None => Finding::warning(
            "MSVC toolchain",
            "`link.exe` is not on PATH. The MSVC Rust target needs the Microsoft C++ build\n   \
             tools to link, and cargo usually finds them without PATH — so this is only a\n   \
             problem if the build fails to link.\n   \
             Fix: install \"Desktop development with C++\" from the Visual Studio Build Tools.",
        ),
    });

    findings.push(webview2());

    if release {
        findings.push(match std::env::var("RAHTI_NATIVE_WINDOWS_CERTIFICATE") {
            Ok(value) if !value.trim().is_empty() => {
                Finding::ok("code signing", "RAHTI_NATIVE_WINDOWS_CERTIFICATE is set")
            }
            _ => Finding::warning(
                "code signing",
                "No signing certificate is configured, so the installer will be unsigned and\n   \
                 SmartScreen will warn about it.\n   \
                 Set RAHTI_NATIVE_WINDOWS_CERTIFICATE (base64 PFX) and\n   \
                 RAHTI_NATIVE_WINDOWS_CERTIFICATE_PASSWORD in the environment of the build.\n   \
                 Never commit either.",
            ),
        });
    }

    findings
}

/// WebView2 is the renderer a Windows package draws in.
///
/// Present on Windows 11 and on any Windows 10 that has taken updates; the
/// check is here because when it is absent the failure is a window that opens
/// empty, which explains nothing.
fn webview2() -> Finding {
    const KEYS: &[&str] = &[
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        r"HKLM\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        r"HKCU\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ];

    if !cfg!(windows) {
        return Finding::warning(
            "WebView2 runtime",
            "Not checked: this is not Windows. A Windows package needs the WebView2 runtime\n   \
             on the machine it runs on.",
        );
    }

    for key in KEYS {
        if let Some(output) = run(Command::new("reg").args(["query", key, "/v", "pv"]))
            && let Some(version) = output.split_whitespace().last()
        {
            return Finding::ok("WebView2 runtime", version.to_string());
        }
    }

    Finding::warning(
        "WebView2 runtime",
        "Not installed on this machine. It is what a Windows package renders in, so a build\n   \
         will succeed and the window will open empty.\n   \
         Present by default on Windows 11 and on an updated Windows 10.\n   \
         Fix: install the Evergreen WebView2 Runtime from Microsoft.",
    )
}

// -------------------------------------------------------------- android

/// The oldest JDK the Android Gradle Plugin runs on.
const OLDEST_JAVA: u32 = 17;

fn android(project: &Project, config: &NativeConfig, release: bool) -> Vec<Finding> {
    let mut findings = Vec::new();

    let sdk = android_sdk();
    findings.push(match &sdk {
        Some(dir) => Finding::ok("Android SDK", dir.display().to_string()),
        None => Finding::missing(
            "Android SDK",
            "ANDROID_HOME is not set and no SDK was found in the usual place.\n   \
             The SDK supplies the platform the application is compiled against and the tools\n   \
             that package it.\n   \
             Fix: install it with Android Studio, then set ANDROID_HOME to the SDK directory\n   \
             (Windows: %LOCALAPPDATA%\\Android\\Sdk).",
        ),
    });

    findings.push(match android_ndk(sdk.as_deref()) {
        Some(dir) => Finding::ok("Android NDK", dir.display().to_string()),
        None => Finding::missing(
            "Android NDK",
            "NDK_HOME is not set and no NDK was found in the SDK.\n   \
             The NDK is the C toolchain that links the Rust library into the APK — an Android\n   \
             package is a Rust cdylib, and nothing links it without this.\n   \
             Fix: install \"NDK (Side by side)\" in Android Studio's SDK Manager, then set\n   \
             NDK_HOME to the versioned directory inside <sdk>/ndk.",
        ),
    });

    findings.push(java_finding(project));

    // Four, because an APK on Google Play covers four ABIs. A device build
    // needs only its own, but a release AAB needs all of them.
    for target in [
        "aarch64-linux-android",
        "armv7-linux-androideabi",
        "i686-linux-android",
        "x86_64-linux-android",
    ] {
        findings.push(rust_target(
            target,
            "One of the four Android ABIs a Play release covers.",
        ));
    }

    findings.push(match run(Command::new(adb()).arg("version")) {
        Some(version) => Finding::ok(
            "adb",
            version
                .lines()
                .next()
                .unwrap_or("present")
                .trim()
                .to_string(),
        ),
        None => Finding::warning(
            "adb",
            "Not on PATH. It is how a build installs onto a device and how `dev` reaches one;\n   \
             a build that only produces a file does not need it.\n   \
             Fix: add <sdk>/platform-tools to PATH.",
        ),
    });

    findings.push(android_device());

    findings.push(Finding::ok(
        "minimum API level",
        format!("android.minSdk = {}", config.android.min_sdk),
    ));

    if cfg!(windows) {
        findings.push(windows_symlinks());
    }

    if release {
        // The same check the build makes, so a key that cannot sign is found
        // here and not after every ABI has compiled.
        findings.push(match crate::run::signing_key() {
            Ok(Some(_)) => Finding::ok(
                "release signing",
                "RAHTI_NATIVE_ANDROID_KEYSTORE names a keystore, with its password and alias",
            ),
            Err(error) => Finding::missing("release signing", error.to_string()),
            Ok(None) => machine_signing(&config.identifier),
        });
    }

    findings
}

/// Whether there is anything to run the application on. Never a reason to
/// stop: a build that only produces a file needs no device, and a browser at
/// a phone's size shows the same pages.
fn android_device() -> Finding {
    let ready = crate::devices::attached()
        .iter()
        .filter(|device| device.ready())
        .count();
    let avds = crate::devices::avds();
    if ready == 0 && avds.is_empty() {
        return Finding::warning(
            "android device",
            format!(
                "Nothing is attached and this machine has no emulator, so `dev` and\n   \
                 `build --device` have nowhere to run. A build that only makes a file does not\n   \
                 need one, and `cargo rahti dev` with a browser at phone size shows the same pages\n   \
                 (`?rahti-native=android`).\n\n{}",
                crate::devices::how_to_get_a_device(&crate::devices::SdkTools::found())
            ),
        );
    }
    Finding::ok(
        "android device",
        format!(
            "{ready} attached{}",
            if avds.is_empty() {
                String::new()
            } else {
                format!("; emulators: {}", avds.join(", "))
            }
        ),
    )
}

/// No key configured: a release signs with this machine's key, made on the
/// first release build. See `release_key`.
fn machine_signing(identifier: &str) -> Finding {
    let Some(dir) = crate::release_key::key_dir(identifier) else {
        return Finding::missing(
            "release signing",
            "No keystore is configured, and this machine has no folder to keep one in\n   \
             (no APPDATA, HOME or RAHTI_NATIVE_KEY_DIR). Set RAHTI_NATIVE_KEY_DIR, or set\n   \
             RAHTI_NATIVE_ANDROID_KEYSTORE, RAHTI_NATIVE_ANDROID_KEYSTORE_PASSWORD and\n   \
             RAHTI_NATIVE_ANDROID_KEY_ALIAS.",
        );
    };
    match crate::release_key::load(&dir) {
        Err(error) => Finding::missing("release signing", error.to_string()),
        Ok(Some(_)) => Finding::ok(
            "release signing",
            format!(
                "this machine's release key, in {} — keep it backed up",
                dir.display()
            ),
        ),
        Ok(None) => Finding::ok(
            "release signing",
            format!(
                "no keystore is configured, so the first release build makes one in {} \
                 and signs with it. RAHTI_NATIVE_ANDROID_KEYSTORE takes precedence when set",
                dir.display()
            ),
        ),
    }
}

/// Whether this account may create a symbolic link.
///
/// A Windows-host-only check, and it is here because of exactly where it
/// fails without it: `cargo tauri android build` compiles every Rust target —
/// several minutes and a 20 MB shared library per ABI — and *then* links the
/// result into the Gradle project's `jniLibs` with a symlink. On Windows that
/// needs either Developer Mode or an elevated shell, and without one the build
/// stops after all the expensive work with a message about
/// `SeCreateSymbolicLinkPrivilege`.
///
/// Tested by trying it rather than by reading the registry, because the
/// privilege can come from Developer Mode, from elevation, or from group
/// policy, and only the attempt covers all three.
fn windows_symlinks() -> Finding {
    let dir = std::env::temp_dir();
    let link = dir.join(format!("rahti-native-symlink-{}", std::process::id()));
    let _ = std::fs::remove_file(&link);

    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_dir(&dir, &link).is_ok();
    #[cfg(not(windows))]
    let created = true;

    let _ = std::fs::remove_dir(&link);
    let _ = std::fs::remove_file(&link);

    if created {
        return Finding::ok("symbolic links", "this account may create them");
    }

    Finding::missing(
        "symbolic links",
        "This Windows account cannot create a symbolic link, and Tauri's Android build\n   \
         links the compiled Rust library into the Gradle project with one. Without it the\n   \
         build compiles every ABI and then fails at the last step.\n   \
         Fix: turn on Settings > System > For developers > Developer Mode, or run the build\n   \
         from an elevated terminal. Then: cargo rahti native doctor --target android",
    )
}

// ---------------------------------------------------------------- parts

fn rust_target(triple: &str, why: &str) -> Finding {
    match run(Command::new("rustup").args(["target", "list", "--installed"])) {
        Some(installed) if installed.lines().any(|line| line.trim() == triple) => {
            Finding::ok(format!("rust target {triple}"), String::new())
        }
        Some(_) => Finding::missing(
            format!("rust target {triple}"),
            format!("{why}\n   Fix: rustup target add {triple}"),
        ),
        None => Finding::warning(
            format!("rust target {triple}"),
            "rustup is not on PATH, so installed targets could not be listed.".to_string(),
        ),
    }
}

/// `ANDROID_HOME`, then the two names Google has used, then the default
/// install directory.
pub fn android_sdk() -> Option<PathBuf> {
    for name in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(dir) = existing_dir_from_env(name) {
            return Some(dir);
        }
    }

    let default = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Android/Sdk"))
    } else {
        std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join("Android/Sdk"))
    };
    default.filter(|dir| dir.is_dir())
}

/// `NDK_HOME`, or the newest version inside the SDK.
pub fn android_ndk(sdk: Option<&std::path::Path>) -> Option<PathBuf> {
    for name in ["NDK_HOME", "ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"] {
        if let Some(dir) = existing_dir_from_env(name) {
            return Some(dir);
        }
    }

    let versions = std::fs::read_dir(sdk?.join("ndk")).ok()?;
    let mut found: Vec<PathBuf> = versions
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    // Lexical, which orders the versions Google publishes correctly because
    // they are zero-padded.
    found.sort();
    found.pop()
}

/// The JDK a build runs on, and what is wrong with `JAVA_HOME` if it is not
/// that one.
pub struct Java {
    pub home: Option<PathBuf>,
    pub problem: Option<String>,
    /// Which versions this project can use, in words.
    pub wanted: String,
}

/// `JAVA_HOME` if it can run this project's Gradle, or else a JDK already on
/// this machine that can.
///
/// A working `JAVA_HOME` is never overridden, whatever else is installed. One
/// that cannot run the build is no choice worth keeping, and is only passed
/// over for the build's own process; the variable itself stays as it is.
pub fn java(project: &Project) -> Java {
    let newest = newest_java(project);
    let wanted = match newest {
        Some(newest) => format!("a JDK from {OLDEST_JAVA} to {newest}"),
        None => format!("a JDK {OLDEST_JAVA} or later"),
    };

    let configured = std::env::var("JAVA_HOME")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let problem = configured.as_deref().and_then(|home| {
        java_problem(home, newest)
            .map(|problem| format!("JAVA_HOME ({}) {problem}", home.display()))
    });

    let home = match (&configured, &problem) {
        (Some(home), None) => Some(home.clone()),
        _ => installed_jdks()
            .into_iter()
            .find(|home| java_problem(home, newest).is_none()),
    };

    Java {
        home,
        problem,
        wanted,
    }
}

fn java_finding(project: &Project) -> Finding {
    let Java {
        home,
        problem,
        wanted,
    } = java(project);

    match (home, problem) {
        (Some(home), None) => Finding::ok("Java", home.display().to_string()),
        (Some(home), Some(problem)) => Finding::warning(
            "Java",
            format!(
                "{problem}\n   \
                 Builds use {} instead, for the build only.\n   \
                 Fix: point JAVA_HOME at {wanted} to choose one yourself.",
                home.display()
            ),
        ),
        (None, problem) => Finding::missing(
            "Java",
            format!(
                "{}\n   \
                 Gradle runs on a JDK, and Gradle is what assembles an APK or an AAB.\n   \
                 Fix: install {wanted}, and set JAVA_HOME to it. The one Android Studio ships\n   \
                 in its `jbr` directory works when its version is in that range.",
                problem.unwrap_or_else(|| "No JDK was found.".to_string())
            ),
        ),
    }
}

/// What stops the JDK at `home` running the build, or `None` if nothing does.
///
/// Tested by starting it, because the launcher existing is not enough: an
/// Android Studio installation that was moved or partly removed leaves a `jbr`
/// with `java.exe` and no runtime, and Gradle then fails naming a missing
/// `jvm.cfg`.
fn java_problem(home: &Path, newest: Option<u32>) -> Option<String> {
    let Some(output) = run(Command::new(java_launcher(home)).arg("-version")) else {
        return Some("does not start, so it is not a complete JDK.".to_string());
    };

    // An unfamiliar version line says nothing against a JDK that started.
    let major = java_major(&output)?;
    if major < OLDEST_JAVA {
        return Some(format!(
            "is Java {major}, and the Android Gradle Plugin needs {OLDEST_JAVA} or later."
        ));
    }
    match newest {
        Some(newest) if major > newest => Some(format!(
            "is Java {major}, and this project's Gradle runs on Java {newest} at most."
        )),
        _ => None,
    }
}

fn java_launcher(home: &Path) -> PathBuf {
    home.join(if cfg!(windows) {
        "bin/java.exe"
    } else {
        "bin/java"
    })
}

/// The major version in `java -version` output: `25` from `"25.0.4"`, and `8`
/// from the older `"1.8.0_292"`.
fn java_major(output: &str) -> Option<u32> {
    let version = output.split_once("version \"")?.1;
    let mut parts = version.split(|c: char| !c.is_ascii_digit());
    match parts.next()?.parse().ok()? {
        1 => parts.next()?.parse().ok(),
        major => Some(major),
    }
}

/// The newest Java the generated project's Gradle can run on, or `None` when
/// that is not known yet: `gen/android` does not exist before the first build.
fn newest_java(project: &Project) -> Option<u32> {
    let wrapper = project
        .native_dir()
        .join("gen/android/gradle/wrapper/gradle-wrapper.properties");
    newest_java_on_gradle(gradle_version(&std::fs::read_to_string(wrapper).ok()?)?)
}

/// `(major, minor)` from a `gradle-wrapper.properties`.
fn gradle_version(properties: &str) -> Option<(u32, u32)> {
    let url = properties
        .lines()
        .find_map(|line| line.trim().strip_prefix("distributionUrl="))?;
    let mut parts = url.rsplit_once("gradle-")?.1.split(['.', '-']);
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// Gradle's compatibility matrix. Past the ceiling Gradle does not refuse
/// cleanly: 8.14 on Java 25 fails configuring `buildSrc` with the message
/// `> 25.0.4` and nothing else.
fn newest_java_on_gradle(gradle: (u32, u32)) -> Option<u32> {
    match gradle {
        (8, 14..) | (9, 0) => Some(24),
        (8, 10..) => Some(23),
        (8, 8..) => Some(22),
        (8, 5..) => Some(21),
        (8, _) => Some(20),
        _ => None,
    }
}

/// JDKs in the places they are installed, Android Studio's first.
///
/// Only ever looked at. Gradle's own `jdks` directory is included because a
/// toolchain it fetched earlier is an ordinary complete JDK.
fn installed_jdks() -> Vec<PathBuf> {
    let mut parents = Vec::new();

    if cfg!(windows) {
        if let Some(programs) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
            for vendor in ["Android", "Java", "Eclipse Adoptium", "Microsoft", "Zulu"] {
                parents.push(programs.join(vendor));
            }
        }
    } else {
        for parent in [
            "/Applications",
            "/opt",
            "/Library/Java/JavaVirtualMachines",
            "/usr/lib/jvm",
        ] {
            parents.push(PathBuf::from(parent));
        }
    }

    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    if let Some(home) = home.map(PathBuf::from) {
        parents.push(home.join(".gradle/jdks"));
        parents.push(home.join(".jdks"));
    }

    let mut found = Vec::new();
    for parent in parents {
        let Ok(entries) = std::fs::read_dir(parent) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        entries.sort();

        for entry in entries {
            let layouts = ["jbr", "Contents/jbr", "Contents/Home"].map(|path| entry.join(path));
            found.extend(
                std::iter::once(entry.clone())
                    .chain(layouts)
                    .filter(|home| java_launcher(home).is_file()),
            );
        }
    }
    found
}

pub(crate) fn adb() -> PathBuf {
    android_sdk()
        .map(|sdk| {
            sdk.join(if cfg!(windows) {
                "platform-tools/adb.exe"
            } else {
                "platform-tools/adb"
            })
        })
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("adb"))
}

fn existing_dir_from_env(name: &str) -> Option<PathBuf> {
    let value = std::env::var(name).ok()?;
    let value = value.trim();
    let path = PathBuf::from(value);
    (!value.is_empty() && path.is_dir()).then_some(path)
}

/// `cargo tauri <args>`.
pub fn cargo_tauri(args: &[&str]) -> Command {
    let mut command = Command::new("cargo");
    command.arg("tauri").args(args);
    command
}

/// Run something and take its output, or `None` if it is not there or failed.
fn run(command: &mut Command) -> Option<String> {
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&output.stderr).to_string();
    }
    Some(text)
}

/// Print the findings the way `doctor` does.
pub fn report(findings: &[Finding]) {
    for finding in findings {
        let mark = match finding.state {
            State::Ok => "ok  ",
            State::Missing => "MISS",
            State::Warning => "warn",
        };
        if finding.state == State::Ok {
            if finding.advice.is_empty() {
                println!("  {mark}  {}", finding.name);
            } else {
                println!("  {mark}  {} — {}", finding.name, finding.advice);
            }
        } else {
            println!("  {mark}  {}", finding.name);
            for line in finding.advice.lines() {
                println!("        {line}");
            }
        }
    }
}
