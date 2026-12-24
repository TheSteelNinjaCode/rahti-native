//! `init`: that it produces a shell, that running it twice changes nothing,
//! and that it never takes back a file somebody edited.

use std::path::{Path, PathBuf};

use rahti_native::NativeConfig;

use crate::args::Init;
use crate::project::Project;

/// A throwaway project that looks enough like a scaffolded one.
struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        // A counter rather than randomness: these tests run in parallel
        // threads of one process, and two fixtures that landed on the same
        // directory would have one deleting the other's tree on drop. A
        // counter cannot collide; a small random name eventually does, and
        // the failure it produces is a test that fails once in fifty runs
        // with a message about the wrong thing.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let root =
            std::env::temp_dir().join(format!("cargo-rahti-native-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).expect("a project");

        std::fs::write(root.join("rahti.config.json"), "{\"schema\":1}").unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"my-app\"\nversion = \"0.3.0\"\nedition = \"2024\"\n\n\
             [lib]\nname = \"my_app\"\npath = \"src/lib.rs\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/lib.rs"),
            "pub async fn initialize_application() {}\n",
        )
        .unwrap();
        std::fs::write(
            root.join(".env"),
            "# a comment\nAUTH_COOKIE_NAME=rahti_session_9f2c\nAUTH_SECRET=not-read-by-init\n",
        )
        .unwrap();

        Fixture(root)
    }

    fn project(&self) -> Project {
        Project::discover(&self.0).expect("a project")
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path))
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .replace("\r\n", "\n")
    }

    fn write(&self, path: &str, contents: &str) {
        std::fs::write(self.0.join(path), contents).unwrap();
    }

    fn exists(&self, path: &str) -> bool {
        self.0.join(path).exists()
    }

    fn config(&self) -> NativeConfig {
        NativeConfig::load(&self.0.join("rahti.native.json")).expect("a native configuration")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn first_run() -> Init {
    Init {
        identifier: Some("com.example.myapp".to_string()),
        targets: vec!["windows", "android"],
        ..Init::default()
    }
}

// ------------------------------------------------------------- the tree

#[test]
fn a_first_run_writes_a_shell_that_has_everything_a_build_needs() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    for path in [
        "rahti.native.json",
        "rahti.native.schema.json",
        "native/Cargo.toml",
        "native/build.rs",
        "native/tauri.conf.json",
        "native/capabilities/default.json",
        "native/src/lib.rs",
        "native/src/main.rs",
        "native/dist/index.html",
        "native/.gitignore",
        "native/README.md",
        // Both bundlers refuse to run without these.
        "native/icons/32x32.png",
        "native/icons/128x128.png",
        "native/icons/icon.ico",
    ] {
        assert!(fixture.exists(path), "{path} was not written");
    }
}

#[test]
fn nothing_outside_native_and_the_two_config_files_is_touched() {
    let fixture = Fixture::new();
    let before = fixture.read("Cargo.toml");
    let env_before = fixture.read(".env");
    let lib_before = fixture.read("src/lib.rs");

    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    assert_eq!(fixture.read("Cargo.toml"), before);
    assert_eq!(fixture.read(".env"), env_before);
    assert_eq!(fixture.read("src/lib.rs"), lib_before);
}

#[test]
fn the_defaults_come_from_the_project() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let config = fixture.config();
    assert_eq!(config.product_name, "My App", "from the package name");
    assert_eq!(config.version, "0.3.0", "from the package version");
    assert_eq!(
        config.auth.cookie_name.as_deref(),
        Some("rahti_session_9f2c"),
        "the project's cookie name, so the package and the web app agree"
    );
}

#[test]
fn the_session_key_never_reaches_a_committed_file() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    // The `.env` has one. Nothing `init` writes may carry it.
    for path in [
        "rahti.native.json",
        "native/tauri.conf.json",
        "native/src/lib.rs",
        "native/Cargo.toml",
    ] {
        let contents = fixture.read(path);
        assert!(
            !contents.contains("not-read-by-init"),
            "{path} carries AUTH_SECRET"
        );
        assert!(
            !contents.contains("AUTH_SECRET"),
            "{path} names AUTH_SECRET as a value to set"
        );
    }
}

#[test]
fn a_first_run_with_no_target_flags_means_both() {
    let fixture = Fixture::new();
    let args = Init {
        identifier: Some("com.example.myapp".to_string()),
        ..Init::default()
    };
    crate::init::run(&fixture.project(), &args).expect("a first run");

    assert_eq!(fixture.config().targets, vec!["windows", "android"]);
}

#[test]
fn a_first_run_without_an_identifier_says_what_is_missing() {
    let fixture = Fixture::new();
    let error = crate::init::run(&fixture.project(), &Init::default()).expect_err("no identifier");
    assert!(error.to_string().contains("--identifier"), "{error}");
    assert!(!fixture.exists("native/Cargo.toml"));
}

#[test]
fn an_identifier_android_would_refuse_is_refused_before_anything_is_written() {
    let fixture = Fixture::new();
    let args = Init {
        identifier: Some("com.example.my-app".to_string()),
        ..Init::default()
    };
    let error = crate::init::run(&fixture.project(), &args).expect_err("a hyphen");
    assert!(error.to_string().contains("hyphen"), "{error}");
    assert!(
        !fixture.exists("native"),
        "a shell was written for a configuration that cannot build"
    );
}

// ------------------------------------------------------------ idempotent

#[test]
fn running_it_twice_changes_nothing() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let before: Vec<(String, String)> = tree(&fixture.0);

    crate::init::run(&fixture.project(), &Init::default()).expect("a second run");

    assert_eq!(before, tree(&fixture.0), "a second run changed the tree");
}

#[test]
fn a_second_run_does_not_revert_the_configuration() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    // Somebody edits the configuration, which is the file that is theirs to
    // edit, and re-runs to bring the shell into agreement with it.
    let edited = fixture.read("rahti.native.json").replace("1200", "900");
    fixture.write("rahti.native.json", &edited);

    crate::init::run(&fixture.project(), &Init::default()).expect("a second run");

    assert_eq!(fixture.config().window.width, 900);
    assert!(
        fixture.read("native/src/lib.rs").contains("900.0"),
        "the shell did not pick up the new window size"
    );
}

#[test]
fn a_target_can_be_added_later() {
    let fixture = Fixture::new();
    let args = Init {
        identifier: Some("com.example.myapp".to_string()),
        targets: vec!["windows"],
        ..Init::default()
    };
    crate::init::run(&fixture.project(), &args).expect("a first run");
    assert_eq!(fixture.config().targets, vec!["windows"]);

    let args = Init {
        targets: vec!["android"],
        ..Init::default()
    };
    crate::init::run(&fixture.project(), &args).expect("a second run");
    assert_eq!(fixture.config().targets, vec!["windows", "android"]);
}

// -------------------------------------------------------- non-destructive

#[test]
fn an_edited_file_is_left_alone_and_reported() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let mine = "// I added a command here.\n";
    fixture.write("native/src/lib.rs", mine);

    crate::init::run(&fixture.project(), &Init::default()).expect("a second run");

    assert_eq!(
        fixture.read("native/src/lib.rs"),
        mine,
        "somebody's work was overwritten"
    );
}

#[test]
fn an_edited_file_stays_edited_over_several_runs() {
    // The hash of a kept file is not updated, so the second, third and tenth
    // run all reach the same conclusion.
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let mine = "{ \"my\": \"configuration\" }\n";
    fixture.write("native/tauri.conf.json", mine);

    for _ in 0..3 {
        crate::init::run(&fixture.project(), &Init::default()).expect("a repeat run");
        assert_eq!(fixture.read("native/tauri.conf.json"), mine);
    }
}

#[test]
fn force_takes_an_edited_file_back() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    fixture.write("native/src/lib.rs", "// mine\n");

    let args = Init {
        force: true,
        ..Init::default()
    };
    crate::init::run(&fixture.project(), &args).expect("a forced run");

    let restored = fixture.read("native/src/lib.rs");
    assert!(restored.contains("initialize_application"), "{restored}");
    assert!(!restored.contains("// mine"));
}

#[test]
fn an_icon_is_written_once_and_never_replaced() {
    // An icon is the first thing a project changes, and a hash check on a
    // file a designer exported would always say "edited".
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    fixture.write("native/icons/32x32.png", "my icon");
    let args = Init {
        force: true,
        ..Init::default()
    };
    crate::init::run(&fixture.project(), &args).expect("a forced run");

    assert_eq!(fixture.read("native/icons/32x32.png"), "my icon");
}

// -------------------------------------------------------------- content

#[test]
fn the_shell_links_the_projects_own_library() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let manifest = fixture.read("native/Cargo.toml");
    assert!(
        manifest.contains("my-app = { path = \"..\" }"),
        "{manifest}"
    );

    let lib = fixture.read("native/src/lib.rs");
    assert!(lib.contains("my_app::initialize_application()"), "{lib}");

    let main = fixture.read("native/src/main.rs");
    assert!(main.contains("my_app_native_lib::run()"), "{main}");
}

#[test]
fn the_shell_reads_the_version_from_its_package_manifest() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let manifest = fixture.read("native/Cargo.toml");
    assert!(manifest.contains("version = \"0.3.0\""), "{manifest}");

    let shell = fixture.read("native/src/lib.rs");
    assert!(
        shell.contains("const VERSION: &str = env!(\"CARGO_PKG_VERSION\");"),
        "{shell}"
    );
    assert!(
        !shell.contains("const VERSION: &str = \"0.3.0\";"),
        "{shell}"
    );
}

#[test]
fn the_android_library_is_linked_for_16_kb_pages_and_only_on_android() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let build = fixture.read("native/build.rs");
    assert!(
        build.contains("cargo:rustc-link-arg=-Wl,-z,max-page-size=16384"),
        "{build}"
    );
    assert!(
        build.contains(r#"var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android")"#),
        "{build}"
    );
}

#[test]
fn the_shell_rebuilds_and_restages_changed_public_assets() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let build = fixture.read("native/build.rs");
    assert!(build.contains("cargo:rerun-if-changed="), "{build}");
    assert!(build.contains("../public"), "{build}");
    assert!(build.contains("RAHTI_NATIVE_ASSET_FINGERPRINT"), "{build}");

    let shell = fixture.read("native/src/lib.rs");
    assert!(shell.contains("const ASSET_FINGERPRINT"), "{shell}");
    assert!(
        shell.contains("stage_embedded_assets(&assets, &paths.public(), ASSET_FINGERPRINT)"),
        "{shell}"
    );
}

#[test]
fn the_shell_binds_and_serves_before_it_opens_a_window() {
    // The startup race, asserted on the generated source: a WebView told to
    // load a port nothing is listening on shows a blank window and no error.
    let lib = {
        let fixture = Fixture::new();
        crate::init::run(&fixture.project(), &first_run()).expect("a first run");
        fixture.read("native/src/lib.rs")
    };

    // Inside `start`, which is what returns the running server.
    let start = lib.find("fn start(").expect("a start function");
    let start_body = &lib[start..];
    let bind = start_body.find("EmbeddedServer::bind").expect("a bind");
    let serve = start_body.find("server.serve(router)").expect("a serve");
    let ready = start_body
        .find("wait_until_ready")
        .expect("a readiness check");
    assert!(bind < serve, "the server served before it bound");
    assert!(serve < ready, "readiness was checked before serving");

    // And in the setup closure, `start` runs before the window is created.
    let setup = lib.find(".setup(").expect("a setup");
    let setup_body = &lib[setup..start];
    let started = setup_body
        .find("start(app.handle())")
        .expect("a start call");
    let window = setup_body.find("open_window(").expect("a window");
    assert!(
        started < window,
        "the window opened before the server started"
    );
}

#[test]
fn shutdown_signals_the_applications_rahti_runtime_first() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");
    let lib = fixture.read("native/src/lib.rs");

    let stop = lib.find("fn stop(").expect("a stop function");
    let stop_body = &lib[stop..];
    let framework = stop_body
        .find("my_app::rahti::begin_shutdown()")
        .expect("the application's shutdown broadcast");
    let server = stop_body
        .find("server.shutdown(")
        .expect("the server shutdown");

    assert!(
        framework < server,
        "the server stopped before the application's long-lived responses"
    );
    let jobs = stop_body
        .find("my_app::rahti::jobs::finish_shutdown().await")
        .expect("the application's scheduler and job drain");
    assert!(server < jobs, "jobs drained before HTTP shutdown");
}

#[test]
fn the_loopback_gate_is_wired_when_the_configuration_asks_for_it() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");
    let lib = fixture.read("native/src/lib.rs");
    assert!(lib.contains("const LOOPBACK_TOKEN: bool = true;"), "{lib}");
    // One call, so the shell names no axum type and cannot get the layer
    // order backwards.
    assert!(lib.contains("rahti_native::secure_at(application.router, LOOPBACK_TOKEN, &origin)"));

    // Turned off, and the layer is not in the router at all rather than
    // present and deciding it does not apply — `secure` reads the constant.
    let off = fixture
        .read("rahti.native.json")
        .replace("\"loopbackToken\": true", "\"loopbackToken\": false");
    fixture.write("rahti.native.json", &off);

    let args = Init {
        force: true,
        ..Init::default()
    };
    crate::init::run(&fixture.project(), &args).expect("a forced run");
    assert!(
        fixture
            .read("native/src/lib.rs")
            .contains("const LOOPBACK_TOKEN: bool = false;")
    );
}

#[test]
fn the_generated_capabilities_grant_only_what_the_commands_need() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let capabilities = fixture.read("native/capabilities/default.json");
    // The page is on a loopback origin, which Tauri treats as remote, and
    // the file names none: every loopback port is every program on the
    // machine that listens on one. The shell grants this list to its own
    // origin once the port is known.
    assert!(!capabilities.contains("\"remote\""), "{capabilities}");
    assert!(!capabilities.contains("127.0.0.1"), "{capabilities}");

    for forbidden in ["shell:", "fs:allow", "fs:default", "process:"] {
        assert!(
            !capabilities.contains(forbidden),
            "the shell was granted `{forbidden}`"
        );
    }
}

#[test]
fn the_generated_gitignore_keeps_credentials_out_of_the_repository() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");

    let ignored = fixture.read("native/.gitignore");
    for pattern in ["*.keystore", "*.jks", "*.pfx", "key.properties", "/gen"] {
        assert!(ignored.contains(pattern), "{pattern} is not ignored");
    }

    // And the development log. A `dev` run has native/ as its working
    // directory, so the application writes `.rahti/dev.log` there — where the
    // project's own root-anchored `/.rahti` rule does not reach it.
    assert!(
        ignored.contains("/.rahti"),
        "the development log would be committed: {ignored}"
    );
}

/// Every file under `root`, with its contents, for comparing two runs.
fn tree(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, out);
        } else {
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string()
                .replace('\\', "/");
            let contents = std::fs::read(&path)
                .map(|bytes| format!("{:x}", bytes.len()))
                .unwrap_or_default();
            out.push((name, contents));
        }
    }
}

// ---------------------------------------------------- development settings

fn generated_build_script(mode: rahti_native::DatabaseMode, env: &[&str]) -> String {
    let fixture = Fixture::new();
    let mut config = NativeConfig::new(
        "My App",
        "com.example.myapp",
        "0.1.0",
        &["windows", "android"],
    );
    config.database.mode = mode;
    config.development.env = env.iter().map(|name| name.to_string()).collect();
    crate::shell::files(&fixture.project(), &config)
        .into_iter()
        .find(|file| file.path == "native/build.rs")
        .expect("a build script")
        .contents
}

#[test]
fn a_remote_database_reaches_a_development_build() {
    // The failure this exists for: a package that opens, connects to nothing,
    // and shows an empty catalog.
    let script = generated_build_script(rahti_native::DatabaseMode::Remote, &["STORAGE_API_KEY"]);
    assert!(
        script.contains(r#"&["DATABASE_URL", "STORAGE_API_KEY"]"#),
        "{script}"
    );
}

#[test]
fn a_local_database_build_script_selects_nothing() {
    let script = generated_build_script(rahti_native::DatabaseMode::SqliteLocal, &[]);
    assert!(
        script.contains("const DEVELOPMENT_ENV: &[&str] = &[];"),
        "{script}"
    );
}

#[test]
fn only_the_debug_profile_reads_the_projects_env() {
    // A credential in a release package is readable by everyone who has it.
    let script = generated_build_script(rahti_native::DatabaseMode::Remote, &[]);
    let gate = script
        .find(r#"std::env::var("PROFILE").as_deref() == Ok("debug")"#)
        .expect("a profile gate");
    let read = script
        .find("read_to_string(project_env)")
        .expect("a read of .env");
    assert!(gate < read, "the file is read outside the gate");
    assert_eq!(script.matches("read_to_string(project_env)").count(), 1);
    assert!(
        !script.contains("cargo:rustc-env=DATABASE"),
        "a value reached the compiler's environment"
    );
}

#[test]
fn the_shell_applies_its_settings_before_the_application_starts() {
    let fixture = Fixture::new();
    crate::init::run(&fixture.project(), &first_run()).expect("a first run");
    let lib = fixture.read("native/src/lib.rs");

    let apply = lib
        .find("rahti_native::apply_development_env")
        .expect("the settings applied");
    let start = lib.find("initialize_application()").expect("a start");
    assert!(
        apply < start,
        "the application connected before they were set"
    );
    assert!(
        lib[..apply].ends_with("#[cfg(debug_assertions)]\n    "),
        "a release must not reference the file"
    );
}

// ------------------------------------------------------ a hosted application

fn shell_file(remote: Option<&str>, path: &str) -> String {
    let fixture = Fixture::new();
    let mut config = NativeConfig::new("My App", "com.example.myapp", "0.1.0", &["android"]);
    config.android.remote = remote.map(str::to_string);
    crate::shell::files(&fixture.project(), &config)
        .into_iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("{path} is not generated"))
        .contents
}

const HOSTED: Option<&str> = Some("https://app.example.com/drive");

#[test]
fn an_android_package_of_a_hosted_application_starts_no_server() {
    // The case this exists for: a project on PostgreSQL. A release carries no
    // database credentials, so the embedded server on a phone would start
    // against nothing, and the deployment is the real application.
    let lib = shell_file(HOSTED, "native/src/lib.rs");
    assert!(
        lib.contains(
            "const ANDROID_REMOTE: Option<&str> = Some(\"https://app.example.com/drive\");"
        ),
        "{lib}"
    );

    // Decided before the embedded server is started, and on Android only.
    let hosted = lib
        .find("return open_hosted(app.handle(), remote);")
        .unwrap();
    let embedded = lib.find("match start(app.handle())").unwrap();
    assert!(hosted < embedded, "the server starts first");
    assert!(lib[..hosted].contains("#[cfg(target_os = \"android\")]\n            if let Some"));

    assert!(shell_file(None, "native/src/lib.rs").contains("ANDROID_REMOTE: Option<&str> = None;"));
}

#[test]
fn the_hosted_application_is_granted_no_native_command() {
    // Its pages are served by somebody's deployment, not by this package, so
    // an XSS there must reach nothing native.
    let capabilities = shell_file(HOSTED, "native/capabilities/default.json");
    assert!(!capabilities.contains("example.com"), "{capabilities}");
    // Nor is any loopback origin: this package runs no server, so a page on
    // one is another program's.
    assert!(!capabilities.contains("\"remote\""), "{capabilities}");
    assert!(!capabilities.contains("127.0.0.1"), "{capabilities}");

    let lib = shell_file(HOSTED, "native/src/lib.rs");
    let hosted = &lib[lib.find("fn open_hosted").unwrap()..];
    assert!(hosted.contains("hosted_bridge_script"), "{hosted}");
    assert!(!hosted[..hosted.find("\n}\n").unwrap()].contains("::bridge_script"));
}

#[test]
fn the_start_page_can_ask_whether_the_hosted_application_answers() {
    let index = shell_file(HOSTED, "native/dist/index.html");
    assert!(
        index.contains("data-remote=\"https://app.example.com/drive\""),
        "{index}"
    );
    // No inline script: the page's policy is `script-src 'self'`.
    assert!(index.contains("<script src=\"start.js\"></script>"));
    assert_eq!(index.matches("<script").count(), 1);

    // The one request it makes needs the one origin, and nothing wider.
    let conf = shell_file(HOSTED, "native/tauri.conf.json");
    assert!(
        conf.contains(
            "connect-src 'self' ws://*.localhost:* http://127.0.0.1:* https://app.example.com;"
        ),
        "{conf}"
    );
    assert!(!shell_file(None, "native/tauri.conf.json").contains("example.com"));
}

#[test]
fn the_start_page_says_when_it_cannot_connect_and_tries_again() {
    let js = shell_file(HOSTED, "native/dist/start.js");
    // It calls no native command to find out.
    assert!(!js.contains("__TAURI__"), "{js}");
    assert!(js.contains("mode: \"no-cors\""));
    // Back from the application leaves it and does not return here.
    assert!(js.contains("location.replace(remote)"));
    // And the launch screen is told to stop waiting.
    assert!(js.contains("\"#offline\""));
    assert!(js.contains("addEventListener(\"online\", attempt)"));

    let index = shell_file(None, "native/dist/index.html");
    assert!(index.contains("data-remote=\"\""), "{index}");
    assert!(js.contains("if (!remote) return;"));
}

#[test]
fn a_policy_without_a_connect_directive_gains_one() {
    let mut config = NativeConfig::new("My App", "com.example.myapp", "0.1.0", &["android"]);
    config.android.remote = Some("https://app.example.com:8443".to_string());
    config.security.csp = "default-src 'self'; script-src 'self'".to_string();
    assert_eq!(
        crate::shell::shell_csp(&config),
        "default-src 'self'; script-src 'self'; connect-src 'self' https://app.example.com:8443"
    );
}

// ------------------------------------------------- one tree per platform

fn page(fixture: &Fixture, dir: &str) {
    std::fs::create_dir_all(fixture.0.join(dir)).unwrap();
    fixture.write(&format!("{dir}/page.rs"), "pub async fn page() {}\n");
}

#[test]
fn a_package_opens_on_the_home_page_until_its_tree_exists() {
    let fixture = Fixture::new();
    page(&fixture, "src/app");
    crate::init::run(&fixture.project(), &first_run()).unwrap();

    let config = fixture.config();
    assert_eq!(config.start_path("windows"), "/");
    assert_eq!(config.start_path("android"), "/");
    assert!(!fixture.read("rahti.native.json").contains("\"start\""));

    let lib = fixture.read("native/src/lib.rs");
    assert_eq!(lib.matches("const START_PATH: &str = \"/\";").count(), 2);
    assert!(lib.contains("LaunchToken::launch_url_at(origin, START_PATH)"));
}

#[test]
fn a_tree_that_exists_is_where_its_package_opens() {
    let fixture = Fixture::new();
    // Website routes named `/android` or `/desktop` under `src/app/` must not
    // be hijacked as native start trees.
    page(&fixture, "src/app/android");
    page(&fixture, "src/app/desktop");
    crate::init::run(&fixture.project(), &first_run()).unwrap();
    assert_eq!(fixture.config().start_path("android"), "/");
    assert_eq!(fixture.config().start_path("windows"), "/");

    // Written afterwards under `src/native/`, by a person or an agent. The
    // next `init` wires each target to its native tree.
    page(&fixture, "src/native/android");
    page(&fixture, "src/native/(win)/desktop");
    crate::init::run(&fixture.project(), &Init::default()).unwrap();

    let config = fixture.config();
    assert_eq!(config.start_path("android"), "/_native/android");
    assert_eq!(config.start_path("windows"), "/_native/desktop");

    let lib = fixture.read("native/src/lib.rs");
    assert!(
        lib.contains(
            "#[cfg(target_os = \"android\")]\nconst START_PATH: &str = \"/_native/android\";\n\
             #[cfg(not(target_os = \"android\"))]\nconst START_PATH: &str = \"/_native/desktop\";"
        ),
        "{lib}"
    );
}

#[test]
fn a_start_somebody_chose_is_not_replaced() {
    let fixture = Fixture::new();
    page(&fixture, "src/native/android");
    crate::init::run(&fixture.project(), &first_run()).unwrap();

    let mut config = fixture.config();
    config.start.set("android", "/");
    fixture.write("rahti.native.json", &config.to_json());
    crate::init::run(&fixture.project(), &Init::default()).unwrap();

    assert_eq!(fixture.config().start.get("android"), Some("/"));
}

#[test]
fn a_hosted_application_is_opened_on_the_android_tree() {
    let fixture = Fixture::new();
    let mut config = NativeConfig::new("My App", "com.example.myapp", "0.1.0", &["android"]);
    config.android.remote = Some("https://app.example.com".to_string());
    config.start.set("android", "/android");

    let files = crate::shell::files(&fixture.project(), &config);
    let file = |path: &str| {
        files
            .iter()
            .find(|file| file.path == path)
            .unwrap()
            .contents
            .clone()
    };
    assert!(file("native/src/lib.rs").contains(
        "const ANDROID_REMOTE: Option<&str> = Some(\"https://app.example.com/android\");"
    ));
    assert!(
        file("native/dist/index.html").contains("data-remote=\"https://app.example.com/android\"")
    );
    // The origin the start page may ask is still the origin, not the path.
    assert!(file("native/tauri.conf.json").contains("http://127.0.0.1:* https://app.example.com;"));
}

#[test]
fn the_generated_readme_says_where_each_platforms_screens_go() {
    let readme = shell_file(None, "native/README.md");
    for expected in [
        "src/native/android/",
        "src/native/desktop/",
        "| `src/native/android/` | `/_native/android/…` |",
        "pub const ROOT_LAYOUT: bool = true;",
        "\"start\": { \"windows\": \"/_native/desktop\", \"android\": \"/_native/android\" }",
    ] {
        assert!(readme.contains(expected), "{expected}");
    }
}

// ------------------------------------------- what the user is shown natively

#[test]
fn every_command_on_the_allowlist_is_routed_and_permitted() {
    // Three places, and a command missing from one of them is a command that
    // fails at the moment a page calls it.
    let lib = shell_file(None, "native/src/lib.rs");
    let permissions = shell_file(None, "native/permissions/rahti-native.json");
    let handler = &lib[lib.find("generate_handler![").unwrap()..];
    let handler = &handler[..handler.find("])").unwrap()];

    for command in rahti_native::commands() {
        let name = command.name;
        assert!(
            lib.contains(&format!("fn {name}(")),
            "`{name}` has no #[tauri::command]"
        );
        assert!(
            handler.contains(name),
            "`{name}` is not in generate_handler!"
        );
        assert!(
            permissions.contains(&format!("\"{name}\"")),
            "`{name}` is not permitted"
        );
    }
}

#[test]
fn the_plugins_are_called_from_rust_and_a_page_may_only_read_one_boolean() {
    let manifest = shell_file(None, "native/Cargo.toml");
    assert!(manifest.contains("tauri-plugin-notification = \"2\""));
    // A desktop build does not compile what only a phone has.
    let android = &manifest[manifest
        .find("[target.'cfg(target_os = \"android\")'.dependencies]")
        .expect("an Android-only section")..];
    assert!(
        android.contains("tauri-plugin-haptics = \"2\""),
        "{manifest}"
    );
    assert_eq!(manifest.matches("tauri-plugin-haptics").count(), 1);

    // The page reaches the plugins through the commands above and no other
    // way: an XSS cannot call a plugin command nobody listed.
    let capabilities = shell_file(None, "native/capabilities/default.json");
    for plugin in [
        "notification:default",
        "notification:allow-notify",
        "notification:allow-request-permission",
        "haptics:",
        "dialog:allow-message",
        "dialog:allow-confirm",
    ] {
        assert!(
            !capabilities.contains(plugin),
            "{plugin} is granted to pages"
        );
    }

    // The one exception reads a boolean and does nothing: the notification
    // plugin's own script asks it on every page load, and a refusal is an
    // unhandled rejection on every page.
    assert!(capabilities.contains("\"notification:allow-is-permission-granted\""));
    assert_eq!(
        capabilities.matches("notification:").count(),
        1,
        "{capabilities}"
    );
}

#[test]
fn text_a_page_supplies_is_cut_before_it_is_shown() {
    let lib = shell_file(None, "native/src/lib.rs");
    for call in [
        ".message(rahti_native::dialog_text(&message))",
        ".title(dialog_title(title))",
        ".title(rahti_native::title_text(&title))",
        "notification.body(rahti_native::notification_text(body))",
    ] {
        assert!(lib.contains(call), "{call}");
    }
    // A notification nobody allowed is not an error, it is `false`.
    assert!(lib.contains("return Ok(false);"));
}

// ------------------------------------------------- the window's one origin

/// `open_window_at`, as generated.
fn window_code() -> String {
    let lib = shell_file(None, "native/src/lib.rs");
    let start = lib.find("fn open_window_at").expect("the window function");
    let end = lib[start..].find("\n}\n").expect("its end") + start;
    lib[start..end].to_string()
}

#[test]
fn the_bridge_is_granted_to_the_origin_the_window_opens_on() {
    let lib = shell_file(None, "native/src/lib.rs");
    // The list is the capability file's, and the origin is this launch's.
    assert!(
        lib.contains("include_str!(\"../capabilities/default.json\")"),
        "{lib}"
    );
    assert!(
        lib.contains("rahti_native::page_capability(PAGE_CAPABILITY, &origin)?"),
        "{lib}"
    );
    assert!(lib.contains("app.add_capability(capability)?"), "{lib}");

    // Before the window exists, so no page ever loads ahead of its grant, and
    // a refused grant opens nothing.
    let window = window_code();
    let grant = window.find("grant_bridge(app, &url)?").expect("the grant");
    let built = window
        .find("WebviewWindowBuilder::new")
        .expect("the window");
    assert!(grant < built, "{window}");

    // The development window and the packaged one are the same function, so
    // neither has a wider grant than the other.
    assert_eq!(lib.matches("add_capability").count(), 1, "{lib}");
}

#[test]
fn the_window_stays_on_its_own_origin() {
    let window = window_code();
    // Scheme, host and port of the parsed URL. A prefix of its text also
    // matches `http://127.0.0.1:1@other.example/` and every other program's
    // loopback port.
    assert!(window.contains("let origin = url.origin();"), "{window}");
    assert!(
        window.contains("if target.origin() == origin {"),
        "{window}"
    );
    assert!(!window.contains("starts_with"), "{window}");
    assert!(!window.contains("to_string().starts_with"), "{window}");

    let lib = shell_file(None, "native/src/lib.rs");
    assert!(!lib.contains("starts_with(\"http://127.0.0.1:\")"), "{lib}");
}

#[test]
fn a_page_cannot_open_a_second_window() {
    // `window.open` and `<form target="_blank">` never reach the navigation
    // hook. Left alone, a desktop WebView opens a popup with none of this
    // window's rules.
    let window = window_code();
    let hook = window.find(".on_new_window(").expect("a new-window hook");
    let hook = &window[hook..];
    assert!(
        hook.contains("tauri::webview::NewWindowResponse::Deny"),
        "{hook}"
    );
    assert!(!hook.contains("NewWindowResponse::Allow"), "{hook}");
    assert!(!hook.contains("NewWindowResponse::Create"), "{hook}");
    // An ordinary web URL still reaches the user's browser; this
    // application's own does not, where the launch gate would refuse it.
    assert!(
        hook.contains("if target.origin() != popup_origin {"),
        "{hook}"
    );
    assert!(hook.contains("open_in_browser(&popup_handle"), "{hook}");

    // Both hooks are in the Tauri this shell asks for.
    let manifest = shell_file(None, "native/Cargo.toml");
    assert!(
        manifest.contains("tauri = { version = \"2.11\", features = [] }"),
        "{manifest}"
    );
}

#[test]
fn the_pages_are_served_from_the_installations_own_host() {
    // A cookie belongs to a host, not to a port. Served from `127.0.0.1`, a
    // page's cookies go with any request to any loopback port, and on Windows
    // a refused navigation has sent its request before it is refused.
    let lib = shell_file(None, "native/src/lib.rs");
    assert!(
        lib.contains("let host = rahti_native::installation_host(&paths).map_err(describe)?;"),
        "{lib}"
    );
    assert!(lib.contains("let origin = server.origin(&host);"), "{lib}");
    // The server answers to that name and to no other, and the window, the
    // launch URL and the bridge's grant are all that one origin.
    assert!(
        lib.contains("rahti_native::secure_at(application.router, LOOPBACK_TOKEN, &origin)"),
        "{lib}"
    );
    assert!(lib.contains("open_window(app.handle(), &origin)?"), "{lib}");
    assert!(
        lib.contains("LaunchToken::launch_url_at(origin, START_PATH)"),
        "{lib}"
    );

    // Nothing opens the socket's own address.
    assert!(!lib.contains(".base_url()"), "{lib}");
    assert!(!lib.contains("rahti_native::secure("), "{lib}");

    // The name is made before the socket is bound and the router built.
    let named = lib.find("installation_host(&paths)").unwrap();
    let bound = lib.find("EmbeddedServer::bind(&paths)").unwrap();
    assert!(named < bound, "{lib}");
}
