//! `rahti.native.json`: what it accepts, and what it refuses before a build
//! has cost anything.

use crate::config::*;

fn valid() -> NativeConfig {
    NativeConfig::new("My App", "com.example.myapp", "0.1.0", &["windows"])
}

#[test]
fn a_generated_configuration_is_valid() {
    assert!(valid().validate().is_ok());
}

#[test]
fn a_configuration_survives_a_round_trip() {
    let original = valid();
    let parsed = NativeConfig::parse(&original.to_json()).expect("the file it just wrote");
    assert_eq!(original, parsed);
}

#[test]
fn omitted_sections_take_their_defaults() {
    let parsed = NativeConfig::parse(
        r#"{
            "schema": 1,
            "productName": "Minimal",
            "identifier": "com.example.minimal",
            "version": "1.0.0",
            "targets": ["android"]
        }"#,
    )
    .expect("a file with only the required fields");

    assert_eq!(parsed.window.width, 1200);
    assert_eq!(parsed.android.min_sdk, MIN_ANDROID_SDK);
    assert_eq!(parsed.database.mode, DatabaseMode::SqliteLocal);
    assert!(parsed.security.loopback_token);
    assert!(!parsed.security.csp.is_empty());
}

#[test]
fn a_misspelled_field_is_refused_rather_than_ignored() {
    // The whole reason for validating before a build: a `prodcutName` that
    // parsed and defaulted would produce an installer with the wrong name and
    // no complaint anywhere.
    let error = NativeConfig::parse(
        r#"{
            "schema": 1,
            "prodcutName": "Typo",
            "productName": "My App",
            "identifier": "com.example.myapp",
            "version": "1.0.0",
            "targets": ["windows"]
        }"#,
    )
    .expect_err("an unknown field");
    assert!(error.to_string().contains("prodcutName"), "{error}");
}

#[test]
fn a_future_schema_version_is_refused() {
    let error = NativeConfig::parse(
        r#"{
            "schema": 99,
            "productName": "My App",
            "identifier": "com.example.myapp",
            "version": "1.0.0",
            "targets": ["windows"]
        }"#,
    )
    .expect_err("a schema this build does not know");
    assert!(error.to_string().contains("schema"), "{error}");
}

#[test]
fn a_target_that_is_not_a_platform_is_refused() {
    let mut config = valid();
    config.targets = vec!["ios".to_string()];
    let error = config.validate().expect_err("an unsupported target");
    assert!(error.to_string().contains("ios"), "{error}");
}

#[test]
fn no_targets_is_refused() {
    let mut config = valid();
    config.targets.clear();
    assert!(config.validate().is_err());
}

#[test]
fn an_empty_csp_is_refused() {
    let mut config = valid();
    config.security.csp = "   ".to_string();
    let error = config.validate().expect_err("no policy at all");
    assert!(
        error.to_string().contains("Content-Security-Policy"),
        "{error}"
    );
}

#[test]
fn a_policy_that_lets_injected_markup_run_script_is_refused() {
    // Each is read the way a browser reads it, and the message names the
    // source that has to go.
    for (policy, source) in [
        (
            "default-src 'self'; script-src 'self' 'unsafe-inline'",
            "'unsafe-inline'",
        ),
        (
            "default-src 'self'; script-src 'self' 'unsafe-eval'",
            "'unsafe-eval'",
        ),
        // `default-src` governs script when no `script-src` is written.
        ("default-src 'self' 'unsafe-inline'", "'unsafe-inline'"),
        ("default-src *", "*"),
        // A narrower directive written first does not hide a wider one.
        (
            "script-src-attr 'none'; script-src 'self' 'unsafe-inline'",
            "'unsafe-inline'",
        ),
        (
            "script-src 'self'; script-src-elem 'self' 'unsafe-inline'",
            "'unsafe-inline'",
        ),
        (
            "script-src 'self'; script-src-attr 'unsafe-inline'",
            "'unsafe-inline'",
        ),
        // Names and keywords are case-insensitive.
        ("SCRIPT-SRC 'self' 'Unsafe-Inline'", "'Unsafe-Inline'"),
        (
            "Default-Src 'self'; Script-Src 'UNSAFE-EVAL'",
            "'UNSAFE-EVAL'",
        ),
        // Every host, a whole scheme, or a URL that is itself the script.
        ("script-src *", "*"),
        ("script-src 'self' https:", "https:"),
        ("script-src 'self' http:", "http:"),
        ("script-src 'self' https://*", "https://*"),
        ("script-src 'self' data:", "data:"),
    ] {
        let mut config = valid();
        config.security.csp = policy.to_string();
        let error = config.validate().expect_err(policy).to_string();
        assert!(error.contains(&format!("`{source}`")), "{policy}: {error}");
        assert!(error.contains("command bridge"), "{policy}: {error}");
    }
}

#[test]
fn a_policy_that_governs_no_script_is_refused() {
    let mut config = valid();
    config.security.csp = "img-src 'self'; style-src 'self'".to_string();
    let error = config.validate().expect_err("nothing limits script");
    assert!(error.to_string().contains("script-src 'self'"), "{error}");
}

#[test]
fn a_policy_no_wider_than_this_origin_passes() {
    for policy in [
        default_csp(),
        // What a page that compiles WebAssembly adds.
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'".to_string(),
        // `default-src` alone governs script, and narrowly.
        "default-src 'self'".to_string(),
        // A wide source that runs nothing: `default-src` is not the script
        // directive here, and a `style` attribute is not script.
        "default-src 'self' data:; script-src 'self'; style-src 'self' 'unsafe-inline'".to_string(),
        "script-src 'self' https://cdn.example.com".to_string(),
    ] {
        let mut config = valid();
        config.security.csp = policy.clone();
        assert!(config.validate().is_ok(), "{policy}");
    }
}

#[test]
fn the_default_policy_keeps_forms_and_sockets_on_this_machine() {
    let csp = default_csp();
    // `default-src` does not cover a form's target.
    assert!(csp.contains("form-action 'self'"), "{csp}");
    // A socket to the loopback origin, and to no other host.
    assert!(csp.contains("ws://*.localhost:*"), "{csp}");
    assert!(
        !csp.split_whitespace().any(|source| source == "ws:"),
        "{csp}"
    );
}

#[test]
fn a_min_sdk_below_tauris_floor_is_refused() {
    let mut config = valid();
    config.android.min_sdk = 21;
    assert!(config.validate().is_err());
}

#[test]
fn the_launch_screen_is_on_without_being_asked_for() {
    let config = valid();
    assert!(config.android.splash.enabled);
    assert_eq!(config.android.splash.background, "#ffffff");
    assert_eq!(config.android.splash.background_dark, "#121212");
    // And a configuration that never mentioned it does not grow a section.
    assert!(!config.to_json().contains("splash"));
}

#[test]
fn one_launch_colour_can_be_set_without_the_others() {
    let parsed = NativeConfig::parse(
        r##"{
            "schema": 1,
            "productName": "Minimal",
            "identifier": "com.example.minimal",
            "version": "1.0.0",
            "targets": ["android"],
            "android": { "minSdk": 24, "splash": { "background": "#0a2540" } }
        }"##,
    )
    .expect("a splash with one field");

    assert!(parsed.android.splash.enabled);
    assert_eq!(parsed.android.splash.background, "#0a2540");
    assert_eq!(parsed.android.splash.background_dark, "#121212");

    let again = NativeConfig::parse(&parsed.to_json()).unwrap();
    assert_eq!(parsed, again);
}

#[test]
fn the_android_package_can_open_the_hosted_application() {
    let mut config = valid();
    assert_eq!(config.android.remote, None);
    assert!(!config.to_json().contains("remote\""));

    for good in [
        "https://app.example.com",
        "https://app.example.com/",
        "https://app.example.com:8443/drive",
    ] {
        config.android.remote = Some(good.to_string());
        assert!(config.validate().is_ok(), "{good}");
    }
    assert_eq!(
        config.android.remote_origin(),
        Some("https://app.example.com:8443")
    );

    let again = NativeConfig::parse(&config.to_json()).unwrap();
    assert_eq!(config, again);
}

#[test]
fn each_package_opens_on_its_own_page() {
    let mut config = valid();
    // Nothing asked for: the home page, and no section in the file.
    assert_eq!(config.start_path("windows"), "/");
    assert_eq!(config.start_path("android"), "/");
    assert!(!config.to_json().contains("\"start\""));

    config.start.set("windows", "/desktop");
    config.start.set("android", "/android");
    assert!(config.validate().is_ok());
    assert_eq!(config.start_path("windows"), "/desktop");
    assert_eq!(config.start_path("android"), "/android");

    let again = NativeConfig::parse(&config.to_json()).unwrap();
    assert_eq!(config, again);
}

#[test]
fn a_hosted_application_opens_on_the_android_page_too() {
    let mut config = valid();
    assert_eq!(config.android_remote_url(), None);

    config.android.remote = Some("https://app.example.com".to_string());
    assert_eq!(
        config.android_remote_url().as_deref(),
        Some("https://app.example.com")
    );

    config.start.set("android", "/android");
    for remote in ["https://app.example.com", "https://app.example.com/"] {
        config.android.remote = Some(remote.to_string());
        assert_eq!(
            config.android_remote_url().as_deref(),
            Some("https://app.example.com/android")
        );
    }
    config.android.remote = Some("https://app.example.com/drive".to_string());
    assert_eq!(
        config.android_remote_url().as_deref(),
        Some("https://app.example.com/drive/android")
    );
}

#[test]
fn a_start_that_is_not_a_plain_path_is_refused() {
    // It is written into the URL the shell opens and into the start page.
    for bad in [
        "android",
        "//evil.example.com",
        "https://evil.example.com",
        "/android?x=1",
        "/android#x",
        "/an droid",
        "/android/../admin",
        "/\"><script>",
        "",
    ] {
        let mut config = valid();
        config.start.set("android", bad);
        let error = config.validate().expect_err(bad);
        assert!(error.to_string().contains("start.android"), "{error}");
    }
}

#[test]
fn a_hosted_address_that_is_not_plain_https_is_refused() {
    // Cleartext is a session anybody on the network can read, and the value
    // is written into a page and a policy.
    for bad in [
        "http://app.example.com",
        "app.example.com",
        "https://",
        "https://user:pass@app.example.com",
        "https://app.example.com/?token=1",
        "https://app.example.com/#x",
        "https://app.example.com/\"><script>",
        "https://app.example.com:port",
        "https://app example.com",
    ] {
        let mut config = valid();
        config.android.remote = Some(bad.to_string());
        let error = config.validate().expect_err(bad);
        assert!(error.to_string().contains("android.remote"), "{error}");
    }
}

#[test]
fn a_launch_colour_that_is_not_six_hex_digits_is_refused() {
    // It is written into an Android resource file: a colour name fails a
    // Gradle build minutes in, and markup would be markup.
    for bad in [
        "white",
        "#fff",
        "0a2540",
        "#0a25401f",
        "#gggggg",
        "#fff\"/>",
    ] {
        let mut config = valid();
        config.android.splash.background_dark = bad.to_string();
        let error = config.validate().expect_err(bad);
        assert!(error.to_string().contains("backgroundDark"), "{error}");
    }
}

// --------------------------------------------------------- identifiers

#[test]
fn a_reverse_dns_identifier_is_accepted() {
    for good in [
        "com.example.myapp",
        "io.github.ada.notes",
        "com.example.my_app",
        "com.example.app2",
    ] {
        assert!(check_identifier(good).is_ok(), "{good} was refused");
    }
}

#[test]
fn a_hyphen_is_refused_because_android_refuses_it() {
    // The mistake worth catching early: a perfectly good Windows bundle
    // identity that stops a Gradle build several minutes in.
    let error = check_identifier("com.example.my-app").expect_err("a hyphen");
    assert!(error.contains("hyphen"), "{error}");
}

#[test]
fn an_identifier_needs_more_than_one_segment() {
    assert!(check_identifier("myapp").is_err());
}

#[test]
fn a_segment_starting_with_a_digit_is_refused() {
    assert!(check_identifier("com.example.2fast").is_err());
    assert!(check_identifier("com.1example.app").is_err());
}

#[test]
fn an_empty_segment_is_refused() {
    assert!(check_identifier("com..app").is_err());
    assert!(check_identifier("com.example.").is_err());
    assert!(check_identifier(".com.example").is_err());
}

#[test]
fn a_java_keyword_segment_is_refused() {
    // `com.example.new` compiles to a Java package called `new`.
    let error = check_identifier("com.example.new").expect_err("a keyword");
    assert!(error.contains("keyword"), "{error}");
}

#[test]
fn tauris_placeholder_identifier_is_refused() {
    let error = check_identifier("com.tauri.dev").expect_err("the placeholder");
    assert!(error.contains("placeholder"), "{error}");
}

#[test]
fn surrounding_whitespace_is_refused_rather_than_trimmed() {
    assert!(check_identifier(" com.example.myapp").is_err());
    assert!(check_identifier("com.example.myapp\n").is_err());
}

// ------------------------------------------------------- product names

#[test]
fn a_product_name_that_is_not_a_filename_is_refused() {
    for bad in ["", "  ", "My/App", "My:App", "My\"App", "My App "] {
        assert!(check_product_name(bad).is_err(), "{bad:?} was accepted");
    }
    assert!(check_product_name("My App").is_ok());
    assert!(check_product_name("Ada's Notes").is_ok());
}

// ------------------------------------------------------------ versions

#[test]
fn a_version_is_three_numbers() {
    assert!(check_version("0.1.0").is_ok());
    assert!(check_version("12.4.199").is_ok());
}

#[test]
fn a_pre_release_version_is_refused() {
    for bad in ["1.0", "1.0.0-beta", "1.0.0.1", "v1.0.0", "1..0", ""] {
        assert!(check_version(bad).is_err(), "{bad:?} was accepted");
    }
}

#[test]
fn an_android_version_code_increases_with_the_version() {
    let code = |version: &str| {
        NativeConfig::new("A", "com.example.a", version, &["android"]).android_version_code()
    };
    assert!(code("1.0.0") < code("1.0.1"));
    assert!(code("1.0.99") < code("1.1.0"));
    assert!(code("1.99.99") < code("2.0.0"));
    assert_eq!(code("1.2.3"), 10203);
}

// ------------------------------------------------------------- cookies

#[test]
fn a_cookie_name_that_could_not_be_read_back_is_refused() {
    let mut config = valid();
    for bad in ["a=b", "a;b", "a b", ""] {
        config.auth.cookie_name = Some(bad.to_string());
        assert!(config.validate().is_err(), "{bad:?} was accepted");
    }
    config.auth.cookie_name = Some("rahti_session_9f2c".to_string());
    assert!(config.validate().is_ok());
}

#[test]
fn a_configuration_never_serializes_a_secret_field() {
    // The file is committed. Nothing that is a credential may reach it, and
    // the way that stays true is that there is no field to put one in.
    let json = valid().to_json().to_ascii_lowercase();
    for forbidden in ["secret", "password", "keystore", "auth_secret"] {
        assert!(
            !json.contains(forbidden),
            "rahti.native.json serialized `{forbidden}`"
        );
    }
}

#[test]
fn builds_answers_for_the_targets_that_were_asked_for() {
    let config = NativeConfig::new("A", "com.example.a", "1.0.0", &["windows"]);
    assert!(config.builds("windows"));
    assert!(!config.builds("android"));
}

fn remote() -> NativeConfig {
    let mut config = valid();
    config.database.mode = DatabaseMode::Remote;
    config
}

#[test]
fn a_remote_database_implies_its_url_in_a_development_build() {
    let mut config = remote();
    assert_eq!(config.development_env(), ["DATABASE_URL"]);

    // Listing it as well does not embed it twice.
    config.development.env = vec!["DATABASE_URL".into(), "STORAGE_API_KEY".into()];
    assert_eq!(
        config.development_env(),
        ["DATABASE_URL", "STORAGE_API_KEY"]
    );
    assert!(config.validate().is_ok());
}

#[test]
fn a_local_database_takes_nothing_from_env_unless_asked() {
    assert!(valid().development_env().is_empty());
}

#[test]
fn a_project_without_development_settings_has_a_file_without_the_field() {
    // Existing files stay byte-identical until a project opts in.
    assert!(!valid().to_json().contains("development"));
}

#[test]
fn development_settings_survive_a_round_trip() {
    let mut original = remote();
    original.development.env = vec!["APP_TIMEZONE".into()];
    let parsed = NativeConfig::parse(&original.to_json()).expect("the file it just wrote");
    assert_eq!(original, parsed);
}

#[test]
fn a_session_key_cannot_be_carried_onto_a_device() {
    let mut config = remote();
    config.development.env = vec!["AUTH_SECRET".into()];
    let error = config.validate().expect_err("the key is per installation");
    assert!(error.to_string().contains("AUTH_SECRET"), "{error}");
}

#[test]
fn a_variable_the_shell_sets_cannot_be_listed() {
    for name in [
        "RAHTI_DEV",
        "RAHTI_PUBLIC_DIR",
        "RAHTI_SPILL_DIR",
        "RAHTI_NATIVE_DATA_DIR",
        "AUTH_COOKIE_NAME",
    ] {
        let mut config = remote();
        config.development.env = vec![name.into()];
        assert!(config.validate().is_err(), "{name}");
    }
}

#[test]
fn development_env_holds_names_not_values() {
    for entry in ["DATABASE_URL=postgres://x", "1ABC", "", "A B"] {
        let mut config = remote();
        config.development.env = vec![entry.into()];
        assert!(config.validate().is_err(), "{entry}");
    }
}

#[test]
fn a_local_database_cannot_also_name_a_url() {
    let mut config = valid();
    config.development.env = vec!["DATABASE_URL".into()];
    let error = config.validate().expect_err("the shell sets it");
    assert!(error.to_string().contains("sqlite-local"), "{error}");
}
