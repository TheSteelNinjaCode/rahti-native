//! The response headers a packaged application serves.
//!
//! ## Why the policy is not in `tauri.conf.json`
//!
//! Tauri's `app.security.csp` applies to the documents Tauri itself serves
//! through its asset protocol. A packaged Rahti application does not use it:
//! every document comes from the embedded HTTP server, over `http`, and the
//! only Content-Security-Policy a browser will apply to those
//! is one that arrives in *their* response headers.
//!
//! So it is set here, by the server that serves them. The value in
//! `rahti.native.json` is the one that reaches the page; the value in the
//! generated `tauri.conf.json` covers the shell's own placeholder document and
//! is the same string so that neither can be mistaken for the other.
//!
//! ## Why it matters more here than on the web
//!
//! A cross-site scripting bug in a web page steals a session. The same bug in
//! a native shell reaches the native command bridge as well. The policy is the
//! layer that stops injected markup from loading an attacker's script at all,
//! and it is worth being strict about in exactly the place where being wrong
//! costs the most.

use std::sync::OnceLock;

use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

static POLICY: OnceLock<String> = OnceLock::new();

/// Install the policy the [`security_headers`] layer will send.
///
/// Called once by the native host, before the router is built. A second call
/// is ignored: the policy belongs to the launch, and a layer whose policy
/// could change mid-run is a layer whose behaviour cannot be reasoned about.
pub fn install_csp(policy: &str) {
    let _ = POLICY.set(policy.to_string());
}

/// The installed policy, if there is one.
pub fn csp() -> Option<&'static str> {
    POLICY.get().map(String::as_str)
}

/// Add the security headers to every response.
///
/// Wired by the native host, outside the application's own layers:
///
/// ```ignore
/// router.layer(axum::middleware::from_fn(rahti_native::security_headers))
/// ```
///
/// Existing values are left alone. A page that set its own policy meant it,
/// and a layer that overwrote it would be a layer that quietly widened
/// somebody's deliberate narrowing.
pub async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();

    if let Some(policy) = csp()
        && !headers.contains_key(header::CONTENT_SECURITY_POLICY)
        && let Ok(value) = HeaderValue::from_str(policy)
    {
        headers.insert(header::CONTENT_SECURITY_POLICY, value);
    }

    // A stylesheet that a browser decided was HTML is a stylesheet that can
    // carry a script. The server sends a type for everything it serves, so
    // sniffing can only ever disagree with it.
    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));

    // An origin outlives the package that served it: the port is kept from
    // launch to launch, and so is the WebView's cache. A file sent with no
    // word on caching is one an updated package would find the old copy of,
    // for as long as the WebView guesses it is fresh. Asking costs nothing on
    // the same machine, and a versioned asset already says it never changes.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache"));

    // A page's address is this installation's host name and port, and for
    // one request the launch token. None of it belongs in a `Referer` sent
    // anywhere else: the name is what keeps the cookies from another port.
    // Replaced, not left alone, because no value is narrower than this one.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );

    response
}

/// Put a Rahti router behind the native security layers.
///
/// One call rather than two `.layer(...)` lines in every generated shell, for
/// two reasons. The shell then needs no `axum` dependency of its own — it
/// never names a type from it — and the *order* of the two layers is decided
/// here, where it can be tested, rather than in generated code where getting
/// it backwards would be invisible.
///
/// The order: `axum` applies the last `.layer` outermost, so the gate is added
/// second and runs first. A request that did not come from this launch is
/// refused before it reaches the auth guard, the CSRF layer, a handler, or the
/// static file service.
///
/// `loopback_token` is `security.loopbackToken`. When it is off the layer is
/// not in the router at all, rather than present and deciding it does not
/// apply.
pub fn secure(router: axum::Router, loopback_token: bool) -> axum::Router {
    let router = router.layer(axum::middleware::from_fn(security_headers));
    if loopback_token {
        return router.layer(axum::middleware::from_fn(crate::gate::gate));
    }
    router
}

/// [`secure`], for a router that answers to one origin and to no other.
///
/// `origin` is [`crate::EmbeddedServer::origin`]: this installation's host on
/// the port that bound. The host check is added last and so runs first, ahead
/// of the gate: a request that names `127.0.0.1`, `localhost` or anything
/// else is refused before the gate could set a cookie for that host. Every
/// cookie the application sets is therefore this host's, and a request to
/// another loopback port carries none of them. See [`crate::installation_host`].
pub fn secure_at(router: axum::Router, loopback_token: bool, origin: &str) -> axum::Router {
    let authority = crate::host::authority(origin);
    secure(router, loopback_token).layer(axum::middleware::from_fn(move |request, next| {
        crate::host::only_host(authority.clone(), request, next)
    }))
}
