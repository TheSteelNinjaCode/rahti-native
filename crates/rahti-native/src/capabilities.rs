//! What the WebView is allowed to ask the operating system for.
//!
//! ## Why this list is short
//!
//! In a browser, an XSS is a stolen session. In a native shell, an XSS is a
//! stolen session *and* whatever the page can reach through the native bridge
//! — so the size of that bridge is the size of the damage. A shell exposing
//! `execute_process` or an unrestricted filesystem API has turned every markup
//! bug in the application into remote code execution on the user's machine.
//!
//! So the bridge is an allowlist of narrow, named operations, and it starts as
//! small as it can while still being useful. `choose_file` opens the platform
//! picker and returns what the *user* selected; there is no command that reads
//! a path the page names. That difference is the entire security model: the
//! human, not the JavaScript, decides which file the application sees.
//!
//! ## Adding one
//!
//! A command has to be in [`commands`] before the generated shell will route
//! it, and the shell's Tauri capability file has to list it too. Both, on
//! purpose: the Rust allowlist is what this crate can test, and the capability
//! file is what Tauri enforces. Neither alone.
//!
//! Every command must be safe to hand to a page that has been compromised.
//! "The application only calls it with good values" is not an argument — the
//! attacker calls it with the others.

/// What a command lets the page do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// Read-only facts about the host. No side effects.
    Inspect,
    /// Hands something to another program, or to the user.
    Handoff,
    /// Shows the user something in the operating system's own way: a dialog,
    /// a notification, a tap in the hand. The page learns at most which
    /// button a person pressed.
    Present,
}

/// One entry in the bridge allowlist.
#[derive(Debug, Clone, Copy)]
pub struct NativeCommand {
    /// What `window.rahtiNative.invoke` names: underscores.
    pub name: &'static str,
    /// The capability string `window.rahtiNative.has(...)` answers for: hyphens.
    pub capability: &'static str,
    pub kind: Capability,
    /// The one platform that has it, or `None` for every platform. A package
    /// on another platform does not offer it: `has` answers `false` there and
    /// the page takes its fallback.
    pub only: Option<&'static str>,
    /// One line, used by the generated shell's documentation.
    pub summary: &'static str,
}

/// The whole allowlist.
///
/// Each is a fact about the host, an action the user completes themselves, or
/// something shown to the user that they can dismiss. The last group is what
/// a page should not have to draw for itself, because a WebView's own
/// `alert` and a notification drawn in HTML are not the platform's: they are
/// on without being asked for, and need no key and no account.
pub fn commands() -> &'static [NativeCommand] {
    &[
        NativeCommand {
            name: "platform",
            capability: "platform",
            kind: Capability::Inspect,
            only: None,
            summary: "Which operating system the package is running on.",
        },
        NativeCommand {
            name: "app_version",
            capability: "app-version",
            kind: Capability::Inspect,
            only: None,
            summary: "The installed application's version.",
        },
        NativeCommand {
            name: "app_data_dir",
            capability: "app-data-dir",
            kind: Capability::Inspect,
            only: None,
            summary: "Where this installation keeps its data, for showing the user.",
        },
        NativeCommand {
            name: "open_external",
            capability: "open-external",
            kind: Capability::Handoff,
            only: None,
            summary: "Open an http, https or mailto URL in the user's own browser or mail client.",
        },
        NativeCommand {
            name: "choose_file",
            capability: "choose-file",
            kind: Capability::Handoff,
            only: None,
            summary: "Open the platform file picker and return what the user chose.",
        },
        NativeCommand {
            name: "alert",
            capability: "alert",
            kind: Capability::Present,
            only: None,
            summary: "Show a message in the operating system's own dialog.",
        },
        NativeCommand {
            name: "confirm",
            capability: "confirm",
            kind: Capability::Present,
            only: None,
            summary: "Ask OK or Cancel in the operating system's own dialog.",
        },
        NativeCommand {
            name: "notification_permission",
            capability: "notification-permission",
            kind: Capability::Present,
            only: None,
            summary: "Whether notifications are allowed, asking the user when told to.",
        },
        NativeCommand {
            name: "notify",
            capability: "notify",
            kind: Capability::Present,
            only: None,
            summary: "Post a notification, asking for permission the first time.",
        },
        NativeCommand {
            name: "haptic",
            capability: "haptic",
            kind: Capability::Present,
            only: Some("android"),
            summary: "A short vibration that answers a touch.",
        },
        NativeCommand {
            name: "toast",
            capability: "toast",
            kind: Capability::Present,
            only: Some("android"),
            summary: "A line of text that appears over the application and goes away.",
        },
        NativeCommand {
            name: "share",
            capability: "share",
            kind: Capability::Handoff,
            only: Some("android"),
            summary: "Open the system share sheet with text or a link; the user picks where it goes.",
        },
        NativeCommand {
            name: "push_token",
            capability: "push-token",
            kind: Capability::Inspect,
            only: Some("android"),
            summary: "This installation's push token, for the application's server to send to.",
        },
    ]
}

/// The commands a package on `platform` offers.
///
/// `platform` is [`crate::Platform::name`]. A name that is no platform gets
/// the commands every platform has.
pub fn commands_for(platform: &str) -> Vec<&'static NativeCommand> {
    commands()
        .iter()
        .filter(|command| command.only.is_none_or(|only| only == platform))
        .collect()
}

/// Whether the shell should route `name` at all.
///
/// The check the generated shell makes before dispatching, so a command that
/// was removed from the allowlist stops working even if a route for it was
/// left behind.
pub fn is_allowed(name: &str) -> bool {
    commands().iter().any(|command| command.name == name)
}

/// The capability strings, for the bridge script's `window.rahtiNative.has(...)`.
pub fn capability_names() -> Vec<&'static str> {
    commands().iter().map(|c| c.capability).collect()
}

/// The longest message a dialog is asked to show, in characters.
pub const DIALOG_TEXT_MAX: usize = 2000;
/// The longest title of a dialog or a notification.
pub const TITLE_TEXT_MAX: usize = 80;
/// The longest body of a notification.
pub const NOTIFICATION_TEXT_MAX: usize = 300;

/// A dialog's message as it will be shown.
///
/// The page supplies it, so it is held to what a dialog is for: text of a
/// readable length. Control characters go, apart from the line break, and
/// what is past [`DIALOG_TEXT_MAX`] is cut with an ellipsis. A compromised
/// page can still write a misleading sentence here, which is why nothing in
/// the allowlist acts on what a dialog said: the answer is a boolean.
pub fn dialog_text(text: &str) -> String {
    presentable(text, DIALOG_TEXT_MAX, true)
}

/// A title: one line, at most [`TITLE_TEXT_MAX`] characters.
pub fn title_text(text: &str) -> String {
    presentable(text, TITLE_TEXT_MAX, false)
}

/// A notification's body: at most [`NOTIFICATION_TEXT_MAX`] characters.
pub fn notification_text(text: &str) -> String {
    presentable(text, NOTIFICATION_TEXT_MAX, true)
}

/// What the share sheet is handed: the text, then the link on a line of its
/// own. `None` when there is nothing to share or the link is not one this
/// application will hand on.
///
/// The link is held to [`is_external_url`], so a share cannot carry a
/// `file:` or `javascript:` URL to whatever the user picks.
pub fn share_text(text: Option<&str>, url: Option<&str>) -> Option<String> {
    let text = text.map(dialog_text).filter(|text| !text.is_empty());
    let url = url.map(str::trim).filter(|url| !url.is_empty());
    if url.is_some_and(|url| !is_external_url(url)) {
        return None;
    }
    match (text, url) {
        (Some(text), Some(url)) => Some(format!("{text}\n{url}")),
        (Some(text), None) => Some(text),
        (None, Some(url)) => Some(url.to_string()),
        (None, None) => None,
    }
}

fn presentable(text: &str, max: usize, lines: bool) -> String {
    let mut clean: String = text
        .trim()
        .chars()
        .map(|c| if c == '\n' && !lines { ' ' } else { c })
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    if clean.chars().count() > max {
        clean = clean.chars().take(max.saturating_sub(1)).collect();
        clean.push('…');
    }
    clean
}

/// Whether a URL may be handed to the operating system.
///
/// The check that keeps `open_external` from being a way to run things. A
/// `file:` URL opens whatever the shell associates with the extension, and on
/// Windows that includes executables and script hosts; `javascript:` and
/// `data:` are ways back into a privileged context. Only the three schemes
/// that mean "somewhere else, in another program" are allowed.
///
/// Scheme comparison is ASCII-case-insensitive because URL schemes are, and
/// `JavaScript:` is the form that gets past a check that forgot.
pub fn is_external_url(url: &str) -> bool {
    let url = url.trim();

    // A control character can split a URL across a line in whatever parses it
    // next, which is how a check on the first line stops describing the whole
    // value.
    if url.is_empty() || url.chars().any(|c| c.is_control()) {
        return false;
    }

    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }

    match scheme.to_ascii_lowercase().as_str() {
        // A host is required, so `http:///etc` and `https:/x` are not URLs
        // that go anywhere.
        "http" | "https" => rest.starts_with("//") && rest.len() > 2 && !rest.starts_with("///"),
        "mailto" => true,
        _ => false,
    }
}

/// The Tauri capability that gives one origin what `file` lists.
///
/// `file` is the shell's `capabilities/default.json`: the permissions a page
/// may use, which is the application's to edit. `origin` is where this
/// launch's pages are served — the installation's own host
/// ([`crate::installation_host`]) with the port the operating system assigned
/// a moment ago, or `http://127.0.0.1:<port>` for a development server — and
/// the result is what the shell hands to Tauri once that port is known.
///
/// A file cannot say it. The port is new on every launch, so a file can only
/// say "every loopback port", and every loopback port is every program on the
/// machine that listens on one: a page any of them serves would hold the
/// whole bridge. So the file names no remote origin at all, and this one does.
///
/// Anything that is not exactly one loopback origin is refused, a wildcard
/// port included.
pub fn page_capability(file: &str, origin: &str) -> Result<String, crate::NativeError> {
    let fail = |message: String| crate::NativeError::new("capability", message);

    if !is_loopback_origin(origin) {
        return Err(fail(format!(
            "`{origin}` is not one loopback origin (this installation's host or \
             `http://127.0.0.1`, with a port), so the native bridge is not granted to it."
        )));
    }

    let mut capability: serde_json::Value = serde_json::from_str(file)
        .map_err(|e| fail(format!("capabilities/default.json is not JSON: {e}")))?;
    let Some(fields) = capability.as_object_mut() else {
        return Err(fail(
            "capabilities/default.json is not one capability object.".to_string(),
        ));
    };
    // Tauri keeps capabilities by identifier, and the file's own is taken.
    fields.insert("identifier".to_string(), "pages".into());
    fields.insert("local".to_string(), false.into());
    fields.insert(
        "remote".to_string(),
        serde_json::json!({ "urls": [origin] }),
    );
    fields.remove("$schema");
    Ok(capability.to_string())
}

/// `http://<host>:<port>` and nothing after it, where the host is
/// `127.0.0.1` or one [`crate::installation_host`] writes.
///
/// No other name under `localhost` and not `localhost` itself: each is a
/// different host, with a different program's pages on it.
fn is_loopback_origin(origin: &str) -> bool {
    origin
        .strip_prefix("http://")
        .and_then(|authority| authority.rsplit_once(':'))
        .is_some_and(|(host, port)| {
            (host == "127.0.0.1" || crate::host::is_installation_host(host))
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|port| port != 0)
        })
}
