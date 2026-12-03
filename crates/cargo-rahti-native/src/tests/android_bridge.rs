//! The Android bridge class, the notification icon, and the push wiring.

use super::*;

const ACTIVITY: &str = "package com.example.app

class MainActivity : TauriActivity() {
}
";

const ROOT_GRADLE: &str = "buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath(\"com.android.tools.build:gradle:9.5.2\")
        classpath(\"org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.10\")
    }
}
";

const APP_GRADLE: &str = "plugins {
    id(\"com.android.application\")
    id(\"org.jetbrains.kotlin.android\")
    id(\"rust\")
}

dependencies {
    implementation(\"androidx.webkit:webkit:1.14.0\")
}
";

const MANIFEST: &str = "<manifest>
    <application
        android:label=\"@string/app_name\">
        <activity android:name=\".MainActivity\" />
    </application>
</manifest>
";

/// A throwaway `native/` with a `gen/android` in it.
fn native(label: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    let root = std::env::temp_dir().join(format!(
        "rahti-native-bridge-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let generated = root.join("gen/android");
    let java = generated.join("app/src/main/java/com/example/app");
    std::fs::create_dir_all(&java).unwrap();
    std::fs::write(java.join("MainActivity.kt"), ACTIVITY).unwrap();
    std::fs::write(generated.join("build.gradle.kts"), ROOT_GRADLE).unwrap();
    std::fs::write(generated.join("app/build.gradle.kts"), APP_GRADLE).unwrap();
    std::fs::write(generated.join("app/src/main/AndroidManifest.xml"), MANIFEST).unwrap();
    root
}

fn read(root: &std::path::Path, path: &str) -> String {
    std::fs::read_to_string(root.join("gen/android").join(path))
        .unwrap_or_else(|e| panic!("{path}: {e}"))
}

const CLASS: &str = "app/src/main/java/com/example/app/RahtiBridge.kt";
const ICON: &str = "app/src/main/res/drawable/rahti_notification.xml";

#[test]
fn the_bridge_class_is_written_where_the_shell_looks_for_it() {
    let root = native("class");
    install(&root, &root.join("gen/android")).expect("the patch applies");

    let class = read(&root, CLASS);
    // The shell registers `<identifier>.RahtiBridge`, so the package and the
    // name are the contract.
    assert!(class.starts_with("package com.example.app\n"), "{class}");
    assert!(
        class.contains("\n@TauriPlugin\nclass RahtiBridge("),
        "{class}"
    );
    for command in ["fun toast(", "fun share(", "fun pushToken("] {
        assert!(
            class.contains(&format!("@Command\n  {command}")),
            "{command}"
        );
    }
    assert!(!class.contains("__"), "{class}");

    // Without Firebase configured the class must not name it, or it does not
    // compile.
    assert!(!class.contains("firebase"), "{class}");
    assert!(class.contains("google-services.json is missing"), "{class}");

    // The activity is left alone: the class is loaded by name.
    assert_eq!(
        read(&root, "app/src/main/java/com/example/app/MainActivity.kt"),
        ACTIVITY
    );
}

#[test]
fn a_notification_gets_a_silhouette_and_a_project_can_bring_its_own() {
    let root = native("icon");
    let generated = root.join("gen/android");
    install(&root, &generated).unwrap();
    let bell = read(&root, ICON);
    assert!(bell.contains("<vector"), "{bell}");

    // An icon the project supplied, copied in by the icon step, is kept.
    let drawable = generated.join("app/src/main/res/drawable");
    std::fs::remove_file(drawable.join("rahti_notification.xml")).unwrap();
    std::fs::write(drawable.join("rahti_notification.png"), b"png").unwrap();
    install(&root, &generated).unwrap();
    assert!(!drawable.join("rahti_notification.xml").exists());

    std::fs::remove_file(drawable.join("rahti_notification.png")).unwrap();
    std::fs::write(drawable.join("rahti_notification.xml"), "<vector mine />").unwrap();
    install(&root, &generated).unwrap();
    assert_eq!(read(&root, ICON), "<vector mine />");
}

#[test]
fn push_is_on_when_the_firebase_file_is_there_and_off_when_it_is_not() {
    let root = native("push");
    let generated = root.join("gen/android");

    install(&root, &generated).unwrap();
    assert_eq!(read(&root, "build.gradle.kts"), ROOT_GRADLE);
    assert_eq!(read(&root, "app/build.gradle.kts"), APP_GRADLE);

    std::fs::write(root.join("google-services.json"), "{\"project_info\":{}}").unwrap();
    assert!(push_configured(&root));
    install(&root, &generated).unwrap();

    let root_gradle = read(&root, "build.gradle.kts");
    assert!(
        root_gradle.contains("classpath(\"com.google.gms:google-services:"),
        "{root_gradle}"
    );
    let app_gradle = read(&root, "app/build.gradle.kts");
    assert!(
        app_gradle.contains(
            "    id(\"com.android.application\")\n    id(\"com.google.gms.google-services\")\n"
        ),
        "{app_gradle}"
    );
    assert!(
        app_gradle.contains(
            "dependencies {\n    implementation(\"com.google.firebase:firebase-messaging:"
        ),
        "{app_gradle}"
    );
    assert_eq!(
        read(&root, "app/google-services.json"),
        "{\"project_info\":{}}"
    );
    // A pushed message is drawn with the silhouette, not the launcher icon.
    let manifest = read(&root, "app/src/main/AndroidManifest.xml");
    assert!(
        manifest.contains(
            "default_notification_icon\" android:resource=\"@drawable/rahti_notification\" />\n    </application>"
        ),
        "{manifest}"
    );
    let class = read(&root, CLASS);
    assert!(
        class.contains("FirebaseMessaging.getInstance().token"),
        "{class}"
    );

    // Twice changes nothing.
    install(&root, &generated).unwrap();
    assert_eq!(read(&root, "build.gradle.kts"), root_gradle);
    assert_eq!(read(&root, "app/build.gradle.kts"), app_gradle);

    // And taking the file away takes all of it back out.
    std::fs::remove_file(root.join("google-services.json")).unwrap();
    install(&root, &generated).unwrap();
    assert_eq!(read(&root, "build.gradle.kts"), ROOT_GRADLE);
    assert_eq!(read(&root, "app/build.gradle.kts"), APP_GRADLE);
    assert_eq!(read(&root, "app/src/main/AndroidManifest.xml"), MANIFEST);
    assert!(!generated.join("app/google-services.json").exists());
    assert!(!read(&root, CLASS).contains("firebase"));
}

#[test]
fn a_gradle_file_it_does_not_recognise_is_refused_rather_than_guessed_at() {
    assert_eq!(push::with_classpath("buildscript {}\n", true), None);
    assert_eq!(push::with_messaging("plugins {}\n", true), None);
    // Nothing to take out of a file that never had it.
    assert_eq!(
        push::with_messaging("plugins {}\n", false).as_deref(),
        Some("plugins {}\n")
    );

    let root = native("refused");
    let generated = root.join("gen/android");
    std::fs::write(generated.join("build.gradle.kts"), "// rewritten\n").unwrap();
    std::fs::write(root.join("google-services.json"), "{}").unwrap();
    let error = install(&root, &generated).unwrap_err();
    assert!(error.to_string().contains("push was not"), "{error}");
}

#[test]
fn a_newer_library_version_replaces_the_one_an_older_release_wrote() {
    let older = APP_GRADLE.replace(
        "dependencies {\n",
        "dependencies {\n    implementation(\"com.google.firebase:firebase-messaging:24.1.0\")\n",
    );
    let patched = push::with_messaging(&older, true).unwrap();
    assert_eq!(
        patched.matches("firebase-messaging:").count(),
        1,
        "{patched}"
    );
    assert!(!patched.contains("24.1.0"), "{patched}");
    assert_eq!(push::with_messaging(&patched, false).unwrap(), APP_GRADLE);

    let older = ROOT_GRADLE.replace(
        "        classpath(\"com.android",
        "        classpath(\"com.google.gms:google-services:4.4.2\")\n        classpath(\"com.android",
    );
    let patched = push::with_classpath(&older, true).unwrap();
    assert_eq!(patched.matches("google-services:").count(), 1, "{patched}");
    assert!(!patched.contains("4.4.2"), "{patched}");
    // The Android Gradle plugin's own line, a Maven coordinate too, stays.
    assert!(patched.contains("com.android.tools.build:gradle:9.5.2"));
    assert_eq!(push::with_classpath(&older, false).unwrap(), ROOT_GRADLE);
}

#[test]
fn line_endings_survive_the_patch() {
    let crlf = APP_GRADLE.replace('\n', "\r\n");
    let patched = push::with_messaging(&crlf, true).unwrap();
    assert!(!patched.replace("\r\n", "").contains('\n'), "{patched:?}");
    assert_eq!(push::with_messaging(&patched, false).unwrap(), crlf);
}

#[test]
fn a_firebase_file_for_another_application_is_said_before_gradle_says_it() {
    let root = native("problem");
    // Not there: nothing to say.
    assert_eq!(push_problem(&root, "com.example.app"), None);

    let services = |package: &str| {
        format!(
            "{{\"client\":[{{\"client_info\":{{\"android_client_info\":\
             {{\"package_name\":\"{package}\"}}}}}}]}}"
        )
    };
    std::fs::write(
        root.join("google-services.json"),
        services("com.example.app"),
    )
    .unwrap();
    assert_eq!(push_problem(&root, "com.example.app"), None);

    let problem = push_problem(&root, "com.example.other").expect("a mismatch");
    assert!(problem.contains("`com.example.app`"), "{problem}");
    assert!(problem.contains("`com.example.other`"), "{problem}");

    std::fs::write(root.join("google-services.json"), "{}").unwrap();
    let problem = push_problem(&root, "com.example.app").unwrap();
    assert!(problem.contains("no Android application"), "{problem}");

    std::fs::write(root.join("google-services.json"), "not json").unwrap();
    assert!(
        push_problem(&root, "com.example.app")
            .unwrap()
            .contains("not JSON")
    );
}
