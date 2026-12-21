//! The native command allowlist, and the URL check that keeps
//! `open_external` from being a way to run things.

use crate::capabilities::*;

#[test]
fn the_allowlist_is_exactly_what_it_says_it_is() {
    let names: Vec<&str> = commands().iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        vec![
            "platform",
            "app_version",
            "app_data_dir",
            "open_external",
            "choose_file",
            "alert",
            "confirm",
            "notification_permission",
            "notify",
            "haptic",
            "toast",
            "share",
            "push_token",
        ]
    );
}

#[test]
fn a_platform_is_offered_only_what_it_has() {
    let names =
        |platform: &str| -> Vec<&str> { commands_for(platform).iter().map(|c| c.name).collect() };

    // A desktop has nothing to vibrate.
    assert!(names("android").contains(&"haptic"));
    assert!(!names("windows").contains(&"haptic"));
    assert_eq!(names("android").len(), commands().len());

    // Everything else is on both, and a name that is no platform gets that.
    for shared in ["alert", "confirm", "notify", "notification_permission"] {
        assert!(names("windows").contains(&shared), "{shared}");
        assert!(names("other").contains(&shared), "{shared}");
    }
    assert_eq!(names("other"), names("windows"));
}

#[test]
fn what_is_shown_to_the_user_is_cut_to_a_readable_length() {
    // The text is the page's, and the page may be compromised.
    assert_eq!(
        dialog_text("  Delete it?\n\nThis cannot be undone.  "),
        "Delete it?\n\nThis cannot be undone."
    );
    assert_eq!(dialog_text("a\u{0}b\u{7}c\r\nd"), "abc\nd");

    let long = "x".repeat(DIALOG_TEXT_MAX + 500);
    let shown = dialog_text(&long);
    assert_eq!(shown.chars().count(), DIALOG_TEXT_MAX);
    assert!(shown.ends_with('…'));

    // A title is one line.
    assert_eq!(title_text("Order\nready"), "Order ready");
    assert_eq!(title_text(&"é".repeat(200)).chars().count(), TITLE_TEXT_MAX);

    assert_eq!(
        notification_text(&"y".repeat(1000)).chars().count(),
        NOTIFICATION_TEXT_MAX
    );
    assert_eq!(notification_text(""), "");
}

#[test]
fn nothing_in_the_allowlist_runs_a_program_or_reads_a_named_path() {
    // The rule, stated as a test so that adding one has to argue with it: an
    // XSS in a native shell reaches whatever the bridge reaches.
    for command in commands() {
        for forbidden in [
            "execute",
            "exec",
            "shell",
            "spawn",
            "process",
            "command",
            "eval",
            "read_file",
            "write_file",
            "fs",
            "remove",
        ] {
            assert!(
                !command.name.contains(forbidden),
                "`{}` is not a command to expose to a page",
                command.name
            );
        }
    }
}

#[test]
fn a_command_that_is_not_on_the_list_is_not_allowed() {
    assert!(is_allowed("platform"));
    assert!(is_allowed("choose_file"));

    for absent in [
        "",
        "Platform",
        "platform ",
        "execute_process",
        "read_file",
        "plugin:shell|execute",
        "app_data_dir\0",
    ] {
        assert!(!is_allowed(absent), "`{absent}` was allowed");
    }
}

#[test]
fn every_command_has_a_distinct_capability_name() {
    let mut seen = std::collections::HashSet::new();
    for command in commands() {
        assert!(
            seen.insert(command.capability),
            "`{}` is claimed twice",
            command.capability
        );
        assert!(!command.summary.is_empty());
    }
    assert_eq!(capability_names().len(), commands().len());
}

#[test]
fn only_the_three_schemes_that_mean_somewhere_else_open_externally() {
    for good in [
        "https://example.com",
        "http://example.com/docs?q=1",
        "HTTPS://Example.COM",
        "mailto:ada@example.test",
    ] {
        assert!(is_external_url(good), "{good} was refused");
    }
}

#[test]
fn a_file_url_never_opens_externally() {
    // On Windows the shell opens whatever the extension is associated with,
    // which includes executables and script hosts.
    for bad in [
        "file:///C:/Windows/System32/cmd.exe",
        "FILE:///etc/passwd",
        "file://server/share/setup.exe",
    ] {
        assert!(!is_external_url(bad), "{bad} was allowed");
    }
}

#[test]
fn a_scheme_that_reenters_a_privileged_context_is_refused() {
    for bad in [
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox",
        "ms-msdt:/id",
        "tauri://localhost",
        "intent://scan#Intent;scheme=zxing;end",
    ] {
        assert!(!is_external_url(bad), "{bad} was allowed");
    }
}

#[test]
fn a_url_that_is_not_a_url_is_refused() {
    for bad in [
        "",
        "   ",
        "example.com",
        "http:",
        "https:",
        "http://",
        "https:///etc",
        "mailto:",
        "https://example.com\r\nX-Injected: 1",
        "https://example.com\u{0}",
    ] {
        assert!(!is_external_url(bad), "{bad:?} was allowed");
    }
}

#[test]
fn a_share_carries_text_and_only_a_link_that_goes_somewhere_else() {
    assert_eq!(
        share_text(Some("Look at this"), Some("https://example.com/a")).as_deref(),
        Some("Look at this\nhttps://example.com/a")
    );
    assert_eq!(
        share_text(Some("  Just text "), None).as_deref(),
        Some("Just text")
    );
    assert_eq!(
        share_text(None, Some("https://example.com")).as_deref(),
        Some("https://example.com")
    );

    // Nothing to share is not a share.
    assert_eq!(share_text(None, None), None);
    assert_eq!(share_text(Some("   "), Some("")), None);

    // And the link is held to the same rule as `open_external`.
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,x",
    ] {
        assert_eq!(share_text(Some("see"), Some(bad)), None, "{bad}");
    }
}

/// The development server's simulated bridge (`?rahti-native=android`) keeps
/// a copy of this allowlist, because `rahti` cannot depend on this crate. Its
/// `has(...)` answers from that copy, so the two have to be the same list.
///
/// Read from the `rahti` checkout this workspace's `rahti` dev-dependency
/// already points at.
#[test]
fn the_development_simulator_offers_exactly_this_allowlist() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../rahti/crates/rahti/src/dev.rs");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} is the simulator's list: {error}", path.display()));
    let start = source
        .find("const NATIVE_COMMANDS")
        .expect("rahti's dev.rs declares NATIVE_COMMANDS");
    let block = &source[start..];
    let block = &block[..block.find("];").expect("the list ends")];

    let simulated: Vec<(String, String, Option<String>)> = block
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("(\""))
        .map(|line| {
            let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
            let only = line.contains("Some(").then(|| quoted[2].to_string());
            (quoted[0].to_string(), quoted[1].to_string(), only)
        })
        .collect();
    let real: Vec<(String, String, Option<String>)> = commands()
        .iter()
        .map(|c| (c.name.into(), c.capability.into(), c.only.map(Into::into)))
        .collect();
    assert_eq!(simulated, real);
}

/// What the generated shell writes, less the origin.
const PAGE_FILE: &str = r#"{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "What a page may ask for.",
  "windows": ["main"],
  "permissions": ["core:default", "allow-rahti-native-commands"]
}"#;

#[test]
fn the_bridge_is_granted_to_the_one_origin_this_launch_serves() {
    let capability = page_capability(PAGE_FILE, "http://127.0.0.1:49152").expect("an origin");
    let capability: serde_json::Value = serde_json::from_str(&capability).unwrap();

    // That origin and no other: not a wildcard port, and not the package's
    // own bundled page, which the file already covers.
    assert_eq!(
        capability["remote"]["urls"],
        serde_json::json!(["http://127.0.0.1:49152"])
    );
    assert_eq!(capability["local"], false);
    // The permissions are the file's, so an application that added one to it
    // has it here.
    assert_eq!(
        capability["permissions"],
        serde_json::json!(["core:default", "allow-rahti-native-commands"])
    );
    assert_eq!(capability["windows"], serde_json::json!(["main"]));
    // Beside the file's capability, not in place of it.
    assert_eq!(capability["identifier"], "pages");
    assert!(capability.get("$schema").is_none());
}

#[test]
fn nothing_but_one_loopback_origin_is_granted_the_bridge() {
    for origin in [
        // Every port is every program on the machine that listens on one.
        "http://127.0.0.1:*",
        "http://127.0.0.1",
        "http://127.0.0.1:",
        "http://127.0.0.1:0",
        "http://127.0.0.1:70000",
        "http://127.0.0.1:3000/",
        "http://127.0.0.1:3000/path",
        // Another host that starts the same way.
        "http://127.0.0.1:1@evil.example",
        "http://127.0.0.1.evil.example:3000",
        "http://localhost:3000",
        // Another name under `localhost` is another program's.
        "http://evil.localhost:3000",
        "http://tauri.localhost:3000",
        "http://app-0123456789abcdef0123456789abcdef.localhost",
        "http://app-0123456789abcdef0123456789abcdef.localhost:0",
        "http://app-0123456789abcdef0123456789abcdef.localhost:3000/",
        "http://app-0123456789abcdef0123456789abcdef.localhost.evil.example:3000",
        "http://x@app-0123456789abcdef0123456789abcdef.localhost:3000",
        "https://app-0123456789abcdef0123456789abcdef.localhost:3000",
        "https://127.0.0.1:3000",
        "https://app.example.com",
        "",
    ] {
        let error = page_capability(PAGE_FILE, origin).expect_err(origin);
        assert_eq!(error.step, "capability", "{origin}");
    }
}

#[test]
fn a_capability_file_that_is_not_one_is_an_error_not_a_panic() {
    assert!(page_capability("not json", "http://127.0.0.1:3000").is_err());
    assert!(page_capability("[]", "http://127.0.0.1:3000").is_err());
}

#[test]
fn the_bridge_is_granted_to_the_installations_own_host() {
    // Where a packaged application's pages are: `rahti_native::installation_host`
    // on the port that bound.
    let origin = "http://app-0123456789abcdef0123456789abcdef.localhost:54321";
    let capability: serde_json::Value =
        serde_json::from_str(&page_capability(PAGE_FILE, origin).expect("a capability")).unwrap();
    assert_eq!(capability["remote"]["urls"], serde_json::json!([origin]));
    assert_eq!(capability["local"], false);
}
