//! The Android cookies patch.

use super::*;

const ACTIVITY: &str = "package com.example.app

import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
";

const JAVA: &str = "app/src/main/java/com/example/app";

/// A throwaway `gen/android` with an activity in it.
fn generated(label: &str, activity: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!(
        "rahti-native-cookies-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(JAVA)).unwrap();
    std::fs::write(root.join(JAVA).join("MainActivity.kt"), activity).unwrap();
    root
}

#[test]
fn cookies_are_written_when_the_application_is_left() {
    let root = generated("install", ACTIVITY);
    install(&root).expect("the patch applies");
    install(&root).expect("and applies again");

    let activity = std::fs::read_to_string(root.join(JAVA).join("MainActivity.kt")).unwrap();
    let super_at = activity.find("super.onCreate(savedInstanceState)").unwrap();
    let install_at = activity.find("RahtiCookies.install(this)").unwrap();
    assert!(install_at > super_at, "{activity}");
    assert_eq!(activity.matches("RahtiCookies.install").count(), 1);

    let class = std::fs::read_to_string(root.join(JAVA).join(CLASS_FILE)).unwrap();
    assert!(class.starts_with("package com.example.app\n"), "{class}");
    let paused = class.split("fun onActivityPaused").nth(1).unwrap();
    assert!(
        paused[..paused.find('}').unwrap()].contains("CookieManager.getInstance().flush()"),
        "{class}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_activity_it_does_not_recognise_is_reported_not_edited() {
    let custom = "package com.example.app\n\nclass MainActivity : TauriActivity()\n";
    let root = generated("custom", custom);

    let error = install(&root).expect_err("unrecognised");
    assert!(error.to_string().contains("signed out"), "{error}");
    assert!(!root.join(JAVA).join(CLASS_FILE).exists());

    let _ = std::fs::remove_dir_all(&root);
}
