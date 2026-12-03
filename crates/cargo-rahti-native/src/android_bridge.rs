//! What only Android's own code can do: a toast, the share sheet, a push
//! token, and the icon a notification wears in the status bar.
//!
//! ## Why this is Kotlin and not a plugin crate
//!
//! The commands a page calls are Rust, in the shell's `src/lib.rs`, and most
//! of them reach the operating system through an official Tauri plugin. A
//! toast and the share sheet have no official plugin, and they are a dozen
//! lines of Android each. So they are a Tauri Android plugin of this tool's
//! own, `RahtiBridge.kt`, written beside `MainActivity.kt` on every build and
//! registered by the shell under the application's own package. The activity
//! is not touched: the shell loads the class by name.
//!
//! The page never reaches it directly. A page calls the allowlisted Rust
//! command, the command cuts the text and checks the URL, and only then asks
//! this class to show something.
//!
//! ## The notification icon
//!
//! Android draws a notification's small icon as a silhouette, so the launcher
//! icon cannot be used: it comes out as a filled square. Without one the
//! notification plugin falls back to the system's "information" glyph. So a
//! bell is written as `drawable/rahti_notification.xml`, and a project
//! replaces it by putting its own `drawable/rahti_notification.xml` or `.png`
//! under `native/icons/android/`, which is copied in first and left alone.
//!
//! ## Push
//!
//! On when `native/google-services.json` is there, which is the file the
//! Firebase console gives an Android application. See [`push`].

use std::path::Path;

use rahti_native::NativeError;

use crate::launch_screen::{kotlin_package, write_if_changed};

/// Beside `MainActivity.kt`, in its package. The shell registers it by this
/// name.
pub(crate) const CLASS_FILE: &str = "RahtiBridge.kt";

/// The drawable a notification's small icon names.
pub(crate) const NOTIFICATION_ICON: &str = "rahti_notification";

/// The file the Firebase console gives an Android application, where a
/// project puts it.
pub(crate) const GOOGLE_SERVICES: &str = "google-services.json";

/// Whether this project has push configured: `native/google-services.json`.
pub(crate) fn push_configured(native: &Path) -> bool {
    native.join(GOOGLE_SERVICES).is_file()
}

/// What is wrong with `native/google-services.json` for the application
/// `identifier`, or `None` when it is fine or not there.
///
/// The Google services Gradle plugin fails the build when the file has no
/// client for the application's package, minutes in and without naming the
/// file. It is one read to say so first.
pub(crate) fn push_problem(native: &Path, identifier: &str) -> Option<String> {
    let path = native.join(GOOGLE_SERVICES);
    let text = std::fs::read_to_string(&path).ok()?;
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Some(
            "native/google-services.json is not JSON.\n   \
             Download it again from the Firebase console: Project settings, Your apps."
                .to_string(),
        );
    };

    let packages: Vec<&str> = json["client"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|client| client["client_info"]["android_client_info"]["package_name"].as_str())
        .collect();
    if packages.contains(&identifier) {
        return None;
    }

    let found = if packages.is_empty() {
        "no Android application".to_string()
    } else {
        format!("`{}`", packages.join("`, `"))
    };
    Some(format!(
        "native/google-services.json is for {found}, and this application is `{identifier}`.\n   \
         In the Firebase console, add an Android app with the package name `{identifier}`\n   \
         and download its google-services.json to native/."
    ))
}

/// Write the bridge class and the notification icon, and wire push in or out.
pub(crate) fn install(native: &Path, generated: &Path) -> Result<(), NativeError> {
    let refuse = |path: &Path, what: &str| {
        NativeError::at(
            "android",
            path,
            format!(
                "{what}, so the Android bridge was not written and the application would not \
                 start.\n  \
                 Delete native/gen/android to generate it again."
            ),
        )
    };

    let Some(activity) = crate::run::find_main_activity(&generated.join("app/src/main/java"))
    else {
        return Err(refuse(
            generated,
            "this Android project has no MainActivity.kt",
        ));
    };
    let source =
        std::fs::read_to_string(&activity).map_err(|e| NativeError::io("android", &activity, e))?;
    let Some(package) = kotlin_package(&source) else {
        return Err(refuse(&activity, "this MainActivity names no package"));
    };

    let push = push_configured(native);
    let mut changed =
        write_if_changed(&activity.with_file_name(CLASS_FILE), &class(package, push))?;
    changed |= install_notification_icon(generated)?;
    if changed {
        println!("  android: toasts, sharing and the notification icon are wired up");
    }

    push::install(native, generated, push)
}

/// The bell, unless the project brought an icon of its own.
fn install_notification_icon(generated: &Path) -> Result<bool, NativeError> {
    let drawable = generated.join("app/src/main/res/drawable");
    let ours = drawable.join(format!("{NOTIFICATION_ICON}.xml"));

    // `native/icons/android/drawable/rahti_notification.png` has been copied
    // in already, and two files with one resource name fail the build.
    let theirs = ["png", "webp"].iter().any(|extension| {
        drawable
            .join(format!("{NOTIFICATION_ICON}.{extension}"))
            .is_file()
    });
    if theirs || ours.is_file() {
        return Ok(false);
    }

    std::fs::create_dir_all(&drawable).map_err(|e| NativeError::io("android", &drawable, e))?;
    write_if_changed(&ours, NOTIFICATION_ICON_XML)
}

/// A bell, as the silhouette Android draws in the status bar.
const NOTIFICATION_ICON_XML: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<!-- Written by `cargo rahti native`. Replace it with your own silhouette:
     native/icons/android/drawable/rahti_notification.xml (or .png). -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp"
    android:height="24dp"
    android:viewportWidth="24"
    android:viewportHeight="24">
    <path
        android:fillColor="#FFFFFFFF"
        android:pathData="M12,22c1.1,0 2,-0.9 2,-2h-4c0,1.1 0.9,2 2,2zM18,16v-5c0,-3.07 -1.63,-5.64 -4.5,-6.32V4c0,-0.83 -0.67,-1.5 -1.5,-1.5s-1.5,0.67 -1.5,1.5v0.68C7.64,5.36 6,7.92 6,11v5l-2,2v1h16v-1l-2,-2z" />
</vector>
"##;

/// `RahtiBridge.kt`, in the application's package.
pub(crate) fn class(package: &str, push: bool) -> String {
    let (imports, token) = if push {
        (PUSH_IMPORTS, PUSH_TOKEN)
    } else {
        ("", NO_PUSH_TOKEN)
    };
    format!(
        "package {package}\n{}",
        CLASS_BODY
            .replace("__PUSH_IMPORTS__\n", imports)
            .replace("__PUSH_TOKEN__\n", token)
    )
}

const PUSH_IMPORTS: &str = "import com.google.firebase.messaging.FirebaseMessaging\n";

const PUSH_TOKEN: &str = r#"    FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
      val token = if (task.isSuccessful) task.result else null
      if (token == null) {
        invoke.reject(task.exception?.message ?: "Firebase gave no token")
      } else {
        val result = JSObject()
        result.put("token", token)
        invoke.resolve(result)
      }
    }
"#;

const NO_PUSH_TOKEN: &str = r#"    invoke.reject("push is not configured: native/google-services.json is missing")
"#;

const CLASS_BODY: &str = r#"
// Written by `cargo rahti native` on every Android build. Do not edit.

import android.app.Activity
import android.content.Intent
import android.widget.Toast
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
__PUSH_IMPORTS__

@InvokeArg
class RahtiToastArgs {
  var message: String = ""
  var long: Boolean = false
}

@InvokeArg
class RahtiShareArgs {
  var text: String = ""
  var title: String? = null
}

/**
 * What the shell's commands ask Android for directly.
 *
 * Registered by the shell's Rust, which is the only caller: a page reaches
 * none of this except through an allowlisted command that has already cut
 * the text and checked the URL.
 */
@TauriPlugin
class RahtiBridge(private val activity: Activity) : Plugin(activity) {
  @Command
  fun toast(invoke: Invoke) {
    val args = invoke.parseArgs(RahtiToastArgs::class.java)
    val length = if (args.long) Toast.LENGTH_LONG else Toast.LENGTH_SHORT
    activity.runOnUiThread { Toast.makeText(activity, args.message, length).show() }
    invoke.resolve()
  }

  /** The system share sheet: the person picks where the text goes. */
  @Command
  fun share(invoke: Invoke) {
    val args = invoke.parseArgs(RahtiShareArgs::class.java)
    val send = Intent(Intent.ACTION_SEND).apply {
      type = "text/plain"
      putExtra(Intent.EXTRA_TEXT, args.text)
      args.title?.let { putExtra(Intent.EXTRA_TITLE, it) }
    }
    activity.startActivity(Intent.createChooser(send, null))
    invoke.resolve()
  }

  /** This installation's push token, for the application's server to send to. */
  @Command
  fun pushToken(invoke: Invoke) {
__PUSH_TOKEN__
  }
}
"#;

/// Push through Firebase Cloud Messaging.
///
/// ## What turns it on
///
/// `native/google-services.json`, the file the Firebase console gives an
/// Android application. It holds identifiers, not a key that sends: sending
/// needs the service account, which stays on the server and is never read
/// here.
///
/// ## What is patched
///
/// The file is copied beside the app module, the Google services Gradle
/// plugin is applied, and the messaging library is added. Without the file
/// all three are taken back out, so a project that removes it builds as it
/// did before.
///
/// ## What it does and does not do
///
/// Android shows a message that carries a `notification` by itself while the
/// application is in the background or closed, which is when push matters. A
/// message that arrives while the application is open is not shown: the
/// application is on screen and has its own socket.
pub(crate) mod push {
    use std::path::Path;

    use rahti_native::NativeError;

    use super::GOOGLE_SERVICES;
    use crate::launch_screen::write_if_changed;

    const CLASSPATH: &str = "        classpath(\"com.google.gms:google-services:4.6.0\")\n";
    const PLUGIN: &str = "    id(\"com.google.gms.google-services\")\n";
    const LIBRARY: &str = "    implementation(\"com.google.firebase:firebase-messaging:26.0.2\")\n";

    const CLASSPATH_ANCHOR: &str = "        classpath(\"com.android.tools.build:gradle:";
    const PLUGIN_ANCHOR: &str = "    id(\"com.android.application\")\n";
    const LIBRARY_ANCHOR: &str = "dependencies {\n";

    /// What a pushed notification is drawn with while the application is
    /// closed. Without it Firebase uses the launcher icon, which Android
    /// fills in as a square.
    const ICON: &str = "        <meta-data android:name=\"com.google.firebase.messaging.default_notification_icon\" android:resource=\"@drawable/rahti_notification\" />\n";
    const ICON_ANCHOR: &str = "    </application>";

    pub(crate) fn install(
        native: &Path,
        generated: &Path,
        enabled: bool,
    ) -> Result<(), NativeError> {
        let refuse = |path: &Path| {
            NativeError::at(
                "android",
                path,
                "this file is not one `cargo rahti native` recognises, so push was not \
                 wired up.\n  \
                 Delete native/gen/android to generate it again.",
            )
        };

        let root = generated.join("build.gradle.kts");
        let app = generated.join("app/build.gradle.kts");
        let manifest = generated.join("app/src/main/AndroidManifest.xml");
        let mut changed = false;

        for (path, patch) in [
            (&root, with_classpath as fn(&str, bool) -> Option<String>),
            (&app, with_messaging),
            (&manifest, with_icon),
        ] {
            let source =
                std::fs::read_to_string(path).map_err(|e| NativeError::io("android", path, e))?;
            let patched = patch(&source, enabled).ok_or_else(|| refuse(path))?;
            changed |= write_if_changed(path, &patched)?;
        }

        let copy = generated.join("app").join(GOOGLE_SERVICES);
        if enabled {
            let source = native.join(GOOGLE_SERVICES);
            let json = std::fs::read_to_string(&source)
                .map_err(|e| NativeError::io("android", &source, e))?;
            changed |= write_if_changed(&copy, &json)?;
        } else if copy.is_file() {
            std::fs::remove_file(&copy).map_err(|e| NativeError::io("android", &copy, e))?;
            changed = true;
        }

        if changed {
            println!(
                "  android: push is {}",
                if enabled {
                    "on, from native/google-services.json"
                } else {
                    "off"
                }
            );
        }
        Ok(())
    }

    /// The root `build.gradle.kts` with the Google services plugin on its
    /// classpath, or without. `None` for a shape this tool does not
    /// recognise. Idempotent.
    pub(crate) fn with_classpath(gradle: &str, enabled: bool) -> Option<String> {
        with_line(
            gradle,
            CLASSPATH,
            CLASSPATH_ANCHOR,
            Place::BeforeLine,
            enabled,
        )
    }

    /// The app's `build.gradle.kts` with the plugin applied and the messaging
    /// library added, or without. Idempotent.
    pub(crate) fn with_messaging(gradle: &str, enabled: bool) -> Option<String> {
        let gradle = with_line(gradle, PLUGIN, PLUGIN_ANCHOR, Place::After, enabled)?;
        with_line(&gradle, LIBRARY, LIBRARY_ANCHOR, Place::After, enabled)
    }

    /// The manifest naming the notification icon Firebase draws a pushed
    /// message with, or without. Idempotent.
    pub(crate) fn with_icon(manifest: &str, enabled: bool) -> Option<String> {
        with_line(manifest, ICON, ICON_ANCHOR, Place::BeforeLine, enabled)
    }

    enum Place {
        /// Straight after the anchor, which ends its line.
        After,
        /// On the line before the one the anchor starts.
        BeforeLine,
    }

    fn with_line(
        source: &str,
        line: &str,
        anchor: &str,
        place: Place,
        enabled: bool,
    ) -> Option<String> {
        let crlf = source.contains("\r\n");

        // Taken out whatever version it names, so a project patched by an
        // older release of this tool is left with one line and not two.
        let name = versionless(line);
        let mut text: String = source
            .replace("\r\n", "\n")
            .split_inclusive('\n')
            .filter(|existing| !existing.contains(name))
            .collect();

        if enabled {
            let at = text.find(anchor)?;
            let at = match place {
                Place::After => at + anchor.len(),
                Place::BeforeLine => at,
            };
            text.insert_str(at, line);
        }

        Some(if crlf {
            text.replace('\n', "\r\n")
        } else {
            text
        })
    }

    /// A line up to the version it ends in, `group:artifact:` for a Maven
    /// coordinate, and all of a line that names no version.
    fn versionless(line: &str) -> &str {
        let line = line.trim();
        match line.rfind(':') {
            Some(colon)
                if line[colon + 1..].starts_with(|c: char| c.is_ascii_digit())
                    && line.matches(':').count() == 2 =>
            {
                &line[..=colon]
            }
            _ => line,
        }
    }
}

#[cfg(test)]
#[path = "tests/android_bridge.rs"]
mod tests;
