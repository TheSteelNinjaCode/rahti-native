//! The name the embedded server is reached by.
//!
//! ## The threat
//!
//! A cookie belongs to a host, not to a port. A page served from
//! `http://127.0.0.1:<this port>` that follows a link to
//! `http://127.0.0.1:<another port>` sends the session cookie and the launch
//! token there with the request, and the program on that port is not this
//! application: it is whatever else on the machine is listening. The window
//! refuses the navigation, and on Windows the WebView has put the request on
//! the wire before it is asked.
//!
//! ## The answer
//!
//! The pages are served from a host that is this installation's alone:
//! `app-<32 hex digits>.localhost`. A WebView resolves every name under
//! `localhost` to the loopback address without asking a resolver, so the
//! socket is the one [`crate::EmbeddedServer`] already bound and nothing
//! leaves the machine. What changes is the cookie's owner. A request to
//! `127.0.0.1` or to `localhost`, on any port, is a request to a different
//! host and carries none of them.
//!
//! ## Per installation, not per launch
//!
//! The name is generated on the device at first launch and kept beside the
//! session key. A name that changed per launch would leave every cookie
//! behind at every restart, which is the same sign-out the session key exists
//! to prevent.
//!
//! ## What it is not
//!
//! It is not authentication: [`crate::gate`] still decides whether a request
//! came from this launch. And it is only as private as the pages keep it. A
//! page knows its own address, so [`crate::security_headers`] sends
//! `Referrer-Policy: no-referrer` and a request to another site does not
//! carry it.

use std::path::Path;
use std::sync::Arc;

use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::NativeError;
use crate::paths::AppPaths;

/// The file the name is kept in, inside the data directory.
pub const HOST_FILE: &str = "host";

const LABEL_PREFIX: &str = "app-";
const LABEL_BYTES: usize = 16;
const SUFFIX: &str = ".localhost";

/// This installation's host name, generated on first use.
///
/// A stored name that is not one this function writes is replaced, not
/// trusted: the file is beside the database, and a name read from it becomes
/// the origin the bridge is granted to.
pub fn installation_host(paths: &AppPaths) -> Result<String, NativeError> {
    let file = paths.data().join(HOST_FILE);

    match std::fs::read_to_string(&file) {
        Ok(stored) if is_installation_host(stored.trim()) => return Ok(stored.trim().to_string()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(NativeError::io("host", &file, e)),
    }

    let host = generate()?;
    std::fs::write(&file, &host).map_err(|e| NativeError::io("host", &file, e))?;
    restrict(&file)?;
    Ok(host)
}

/// Whether `host` is a name [`installation_host`] writes.
pub fn is_installation_host(host: &str) -> bool {
    host.strip_suffix(SUFFIX)
        .and_then(|label| label.strip_prefix(LABEL_PREFIX))
        .is_some_and(|random| {
            random.len() == LABEL_BYTES * 2
                && random
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

fn generate() -> Result<String, NativeError> {
    let mut bytes = [0u8; LABEL_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| {
        NativeError::new(
            "host",
            format!("the operating system would not provide randomness for a host name: {e}"),
        )
    })?;
    let random: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{LABEL_PREFIX}{random}{SUFFIX}"))
}

/// Another account on the device has no reason to read the name.
#[cfg(unix)]
fn restrict(file: &Path) -> Result<(), NativeError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| NativeError::io("host", file, e))
}

/// Windows has no mode bits; `%LOCALAPPDATA%` is per-user.
#[cfg(not(unix))]
fn restrict(_file: &Path) -> Result<(), NativeError> {
    Ok(())
}

/// The `host:port` a request has to name, from the origin the window opens.
pub(crate) fn authority(origin: &str) -> Arc<str> {
    Arc::from(
        origin
            .strip_prefix("http://")
            .unwrap_or(origin)
            .trim_end_matches('/'),
    )
}

/// Refuse a request that names any host but this installation's.
///
/// A page is only ever served from the one origin, so a cookie is only ever
/// set for the one host: a request that reached the port as `127.0.0.1` gets
/// 403 before the gate could answer it with a `Set-Cookie`. It is also what a
/// name somebody else's DNS pointed at the loopback address gets.
pub(crate) async fn only_host(authority: Arc<str>, request: Request, next: Next) -> Response {
    let named = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());

    match named {
        Some(named) if named.eq_ignore_ascii_case(&authority) => next.run(request).await,
        // 403 and nothing informative, as the gate answers.
        _ => StatusCode::FORBIDDEN.into_response(),
    }
}
