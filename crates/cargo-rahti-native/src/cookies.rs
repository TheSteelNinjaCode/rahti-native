//! Cookies that outlive an Android application's process.
//!
//! ## The bug this exists for
//!
//! An Android WebView keeps a new cookie in memory and writes it to disk
//! about every thirty seconds. The process ends when a person leaves with
//! Back, and may end any time after they leave another way, so somebody who
//! signed in and left sooner than that was signed out at the next launch,
//! and somebody who signed out was signed in again.
//!
//! ## What is written
//!
//! `RahtiCookies.kt`, beside `MainActivity.kt`, and one line in its
//! `onCreate`. It writes the cookies whenever the activity is paused, which
//! Android calls before the application can be left.
//!
//! A process killed while its screen is shown, by a crash or a flat battery,
//! still loses what the last thirty seconds set.

use std::path::Path;

use rahti_native::NativeError;

use crate::launch_screen::{kotlin_package, with_on_create, write_if_changed};

/// Marks the line this tool adds to `MainActivity.kt`.
const MARKER: &str = "rahti-native: write cookies";

/// What goes into `onCreate`, after `super.onCreate`.
const CODE: &str = "    // rahti-native: write cookies to disk when the application is left.
    RahtiCookies.install(this)
";

/// Beside `MainActivity.kt`, in its package.
pub(crate) const CLASS_FILE: &str = "RahtiCookies.kt";

/// Make a session set just before the application is left last.
pub(crate) fn install(generated: &Path) -> Result<(), NativeError> {
    let refuse = |path: &Path, what: &str| {
        NativeError::at(
            "android",
            path,
            format!(
                "{what}, so cookies are not written when the application is left and a person \
                 who just signed in would be signed out.\n  \
                 Delete native/gen/android to generate it again."
            ),
        )
    };

    let Some(path) = crate::run::find_main_activity(&generated.join("app/src/main/java")) else {
        return Err(refuse(
            generated,
            "this Android project has no MainActivity.kt",
        ));
    };
    let source =
        std::fs::read_to_string(&path).map_err(|e| NativeError::io("android", &path, e))?;

    let patched = with_cookies(&source).ok_or_else(|| {
        refuse(
            &path,
            "this MainActivity is not one `cargo rahti native` recognises",
        )
    })?;
    let Some(package) = kotlin_package(&source) else {
        return Err(refuse(&path, "this MainActivity names no package"));
    };

    let mut changed = write_if_changed(&path.with_file_name(CLASS_FILE), &class(package))?;
    changed |= write_if_changed(&path, &patched)?;
    if changed {
        println!("  android: cookies are written to disk when the application is left");
    }
    Ok(())
}

/// `MainActivity.kt` with the cookies line in it, or `None` for a shape this
/// tool does not recognise. Idempotent.
pub(crate) fn with_cookies(source: &str) -> Option<String> {
    with_on_create(source, MARKER, CODE, true)
}

/// `RahtiCookies.kt`, in the application's package.
pub(crate) fn class(package: &str) -> String {
    format!("package {package}\n{CLASS_BODY}")
}

const CLASS_BODY: &str = r#"
// Written by `cargo rahti native` on every Android build. Do not edit.

import android.app.Activity
import android.app.Application
import android.os.Bundle
import android.webkit.CookieManager

/**
 * Writes the WebView's cookies to disk when the application is left.
 *
 * The WebView does it about every thirty seconds by itself, and a process
 * that ended sooner lost what was set since: a session just signed in to.
 */
internal class RahtiCookies private constructor() : Application.ActivityLifecycleCallbacks {
  override fun onActivityPaused(activity: Activity) {
    CookieManager.getInstance().flush()
  }

  override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
  override fun onActivityStarted(activity: Activity) {}
  override fun onActivityResumed(activity: Activity) {}
  override fun onActivityStopped(activity: Activity) {}
  override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
  override fun onActivityDestroyed(activity: Activity) {}

  companion object {
    private var installed = false

    /** Once a process: an activity is created again on its own. */
    fun install(activity: Activity) {
      if (installed) return
      installed = true
      activity.application.registerActivityLifecycleCallbacks(RahtiCookies())
    }
  }
}
"#;

#[cfg(test)]
#[path = "tests/cookies.rs"]
mod tests;
