use std::path::PathBuf;

use rahti_native::NativeConfig;

use crate::dev;
use crate::project::Project;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("cargo-rahti-native-dev-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("native/src")).expect("a fixture directory");
        std::fs::write(root.join("rahti.native.json"), "{}").unwrap();
        std::fs::write(root.join("native/src/lib.rs"), "// the shell\n").unwrap();
        Fixture(root)
    }

    fn project(&self) -> Project {
        Project {
            root: self.0.clone(),
            package: "fixture".to_string(),
            lib: "fixture".to_string(),
            version: "0.1.0".to_string(),
        }
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config() -> NativeConfig {
    NativeConfig::new("My App", "com.example.myapp", "0.1.0", &["android"])
}

#[test]
fn the_announcement_gives_the_port_and_keeps_no_token() {
    let server = dev::parse_server(
        r#"{"pid":4242,"url":"http://localhost:3000","address":"127.0.0.1:3000",
            "boot":"18a-10ca","token":"secret","startedAtMs":1}"#,
    )
    .expect("a server");

    assert_eq!(server.port, 3000);
    assert_eq!(server.boot, "18a-10ca");
    assert_eq!(server.pid, 4242);
    // Not the announced URL: the shell's capability file grants the bridge to
    // `http://127.0.0.1:*`, and `localhost` is another origin.
    assert_eq!(server.device_url(), "http://127.0.0.1:3000");
    assert!(!format!("{server:?}").contains("secret"));

    assert_eq!(dev::parse_server("{}"), None);
    assert_eq!(dev::parse_server("not json"), None);
}

#[test]
fn only_a_server_that_answers_ok_has_a_boot() {
    let ok = "HTTP/1.1 200 OK\r\ncontent-length: 8\r\n\r\n18a-10ca";
    assert_eq!(dev::boot_in(ok).as_deref(), Some("18a-10ca"));

    // Another program on the port, or a release build with no dev routes.
    let missing = "HTTP/1.1 404 Not Found\r\ncontent-length: 9\r\n\r\nNot Found";
    assert_eq!(dev::boot_in(missing), None);
    let page = "HTTP/1.1 200 OK\r\n\r\n<html> a page </html>";
    assert_eq!(dev::boot_in(page), None);
    assert_eq!(dev::boot_in(""), None);
}

#[test]
fn a_forwarded_port_is_read_from_adbs_list() {
    let list = "UsbFfs tcp:3000 tcp:3000\nUsbFfs tcp:5432 tcp:5432\n";
    assert!(dev::reverse_lists(list, 3000));
    assert!(dev::reverse_lists(list, 5432));
    assert!(!dev::reverse_lists(list, 300));
    // The device's 3000 carried to another port here is not this server.
    assert!(!dev::reverse_lists("UsbFfs tcp:3000 tcp:8080\n", 3000));
    assert!(!dev::reverse_lists("", 3000));
}

#[test]
fn the_shell_is_rebuilt_for_what_decides_it_and_nothing_else() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let config = config();
    let print = |server: &str, abi: &str| dev::fingerprint(&project, &config, server, abi);
    let first = print("http://127.0.0.1:3000", "x86_64");

    assert_eq!(first, print("http://127.0.0.1:3000", "x86_64"));
    assert_ne!(first, print("http://127.0.0.1:8080", "x86_64"), "the port");
    assert_ne!(first, print("http://127.0.0.1:3000", "arm64"), "the device");

    // What a build writes into native/ is not the shell.
    fixture.write("native/gen/android/build.gradle.kts", "generated");
    fixture.write("native/target/debug/shell", "compiled");
    fixture.write("native/packages/android/debug/app.apk", "packaged");
    fixture.write("native/.rahti/build.json", "{}");
    assert_eq!(first, print("http://127.0.0.1:3000", "x86_64"));

    // The application is not either: under `dev` it runs on this machine.
    fixture.write("src/app/page.rs", "a page");
    fixture.write("public/css/app.css", "a stylesheet");
    assert_eq!(first, print("http://127.0.0.1:3000", "x86_64"));

    fixture.write("native/src/lib.rs", "// an edited shell\n");
    let edited = print("http://127.0.0.1:3000", "x86_64");
    assert_ne!(first, edited, "the shell's source");

    fixture.write("rahti.native.json", r#"{"productName":"Renamed"}"#);
    assert_ne!(
        edited,
        print("http://127.0.0.1:3000", "x86_64"),
        "the configuration"
    );

    // A directory called `gen` deeper in the shell's source is source.
    let before = print("http://127.0.0.1:3000", "x86_64");
    fixture.write("native/src/gen/extra.rs", "// more shell\n");
    assert_ne!(before, print("http://127.0.0.1:3000", "x86_64"));
}

#[test]
fn a_session_that_does_not_hold_names_the_command_that_restores_it() {
    for (server, same_port, attached, word) in [
        (true, true, false, "not attached"),
        (false, false, true, "not running"),
        (true, false, true, "another port"),
        (true, true, true, "forwards the port"),
    ] {
        let next = dev::next_step(server, same_port, attached);
        assert!(next.contains(word), "{next}");
        assert!(
            next.contains("cargo rahti native dev --target android --detach"),
            "{next}"
        );
    }
}

#[test]
fn a_package_from_build_ends_the_session() {
    let fixture = Fixture::new();
    let project = fixture.project();
    fixture.write("native/.rahti/dev.json", r#"{"serial":"emulator-5554"}"#);

    dev::forget(&project);
    assert!(!dev::record_path(&project).exists());
    assert_eq!(dev::status(&project), None);
    // And again, with nothing to forget.
    dev::forget(&project);
}

// ------------------------------------------------------- looking at a device

#[test]
fn a_picture_of_the_screen_is_recognised_by_its_header() {
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.extend_from_slice(&1080u32.to_be_bytes());
    png.extend_from_slice(&2400u32.to_be_bytes());
    assert_eq!(crate::inspect::png_size(&png), Some((1080, 2400)));

    // What adb prints when the device refuses is text, not a picture.
    assert_eq!(crate::inspect::png_size(b"error: device offline"), None);
    assert_eq!(crate::inspect::png_size(&png[..18]), None);
    assert_eq!(crate::inspect::png_size(b""), None);
}

#[test]
fn a_device_is_sent_to_a_page_of_the_application_and_nowhere_else() {
    for (given, path) in [
        ("/", "/"),
        ("/android/settings", "/android/settings"),
        // Without the slash, which is what survives Git Bash.
        ("android/settings", "/android/settings"),
        (
            "/orders/42?tab=open&sort=date",
            "/orders/42?tab=open&sort=date",
        ),
        ("/a%20b", "/a%20b"),
    ] {
        assert_eq!(crate::inspect::open_path(given).as_deref(), Ok(path));
    }

    // Another site, and nothing at all.
    for given in [
        "https://example.com",
        "//example.com/x",
        "javascript:alert(1)",
        "",
    ] {
        let error = crate::inspect::open_path(given).unwrap_err();
        assert!(error.contains("not a page"), "{error}");
        assert!(!error.contains("Git Bash"), "{error}");
    }
    // What Git Bash makes of `/about`, said as what it is.
    let error = crate::inspect::open_path("C:/Program Files/Git/about").unwrap_err();
    assert!(error.contains("Git Bash"), "{error}");

    // The path travels through a device's shell, so nothing that means
    // something to one is carried.
    for given in [
        "/a b", "/a\"b", "/a'b", "/a$(id)", "/a`id`", "/a;id", "/a\\b", "/a|b", "/a>b",
    ] {
        let error = crate::inspect::open_path(given).unwrap_err();
        assert!(error.contains("does not carry"), "{given}: {error}");
    }
}

#[test]
fn only_this_applications_crashes_are_kept() {
    let dump = "\
12-19 09:00:01.000 E/AndroidRuntime( 111): FATAL EXCEPTION: main
12-19 09:00:01.000 E/AndroidRuntime( 111): Process: com.other.app, PID: 111
12-19 09:00:01.000 E/AndroidRuntime( 111): java.lang.IllegalStateException: theirs
12-19 09:00:02.000 E/AndroidRuntime( 222): FATAL EXCEPTION: main
12-19 09:00:02.000 E/AndroidRuntime( 222): Process: com.example.myapp, PID: 222
12-19 09:00:02.000 E/AndroidRuntime( 222): java.lang.RuntimeException: ours
12-19 09:00:02.000 E/AndroidRuntime( 222): \tat com.example.myapp.MainActivity.onCreate
12-19 09:00:03.000 F/libc    ( 333): Fatal signal 11 (SIGSEGV) in tid 333 (com.other.app)
12-19 09:00:03.000 F/DEBUG   ( 334): backtrace: theirs again
";
    let kept = crate::inspect::crashes_of(dump, "com.example.myapp");
    assert_eq!(kept.len(), 4, "{kept:#?}");
    assert!(kept[0].contains("FATAL EXCEPTION"));
    assert!(kept.iter().any(|line| line.contains("ours")));
    assert!(!kept.iter().any(|line| line.contains("theirs")));

    assert!(crate::inspect::crashes_of("", "com.example.myapp").is_empty());
}
