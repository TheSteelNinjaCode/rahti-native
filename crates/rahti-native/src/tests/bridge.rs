//! The `window.rahtiNative` bridge script.

use crate::bridge::*;

fn script() -> String {
    bridge_script("windows", "1.2.3")
}

#[test]
fn the_script_carries_the_allowlist_it_will_enforce() {
    let js = script();
    for command in crate::capabilities::commands_for("windows") {
        assert!(
            js.contains(&format!("\"{}\"", command.name)),
            "`{}` is missing from the bridge",
            command.name
        );
        assert!(
            js.contains(&format!("\"{}\"", command.capability)),
            "capability `{}` is missing from the bridge",
            command.capability
        );
    }
}

#[test]
fn the_script_reports_the_platform_and_version_it_was_built_for() {
    let js = script();
    assert!(js.contains("platform: \"windows\""), "{js}");
    assert!(js.contains("version: \"1.2.3\""), "{js}");
    assert!(js.contains("available: true"));
}

#[test]
fn a_value_cannot_close_the_script_it_is_written_into() {
    // The same rule `rahti::Json` follows: this text is inside a `<script>`,
    // and `</script>` in a value would end it.
    let js = bridge_script("</script><script>alert(1)</script>", "1.0.0");
    assert!(!js.contains("</script>"), "{js}");
    assert!(js.contains("\\u003c/script"), "{js}");
}

#[test]
fn the_script_does_not_reexport_the_tauri_surface() {
    let js = script();
    // A page must not be able to reach a plugin command the application never
    // meant to expose merely because the plugin was linked in.
    assert!(!js.contains("window.__TAURI__.core.invoke.bind"));
    assert!(js.contains("ALLOWED.indexOf(name) === -1"));
}

#[test]
fn the_bridge_is_one_global_and_leaves_pulsepoint_alone() {
    let js = script();
    assert!(js.contains("window.rahtiNative = api"), "{js}");
    // A reactive block's `pp` is an object PulsePoint supplies, so a property
    // on the global one is unreachable there. Nothing touches `pp`, traps its
    // assignment, or polls for it.
    assert!(!js.contains("pp.native"), "{js}");
    assert!(!js.contains("window.pp"), "{js}");
    assert!(!js.contains("setInterval"), "{js}");
}

#[test]
fn blank_links_work_without_a_second_webview() {
    let js = script();
    assert!(
        js.contains("String(anchor.target).toLowerCase() === \"_blank\""),
        "{js}"
    );
    assert!(js.contains("url.origin === window.location.origin"), "{js}");
    assert!(
        js.contains("api.invoke(\"open_external\", { url: url.href })"),
        "{js}"
    );
}

#[test]
fn only_pages_using_popovers_warn_about_an_old_webview() {
    let js = script();
    assert!(js.contains("HTMLElement.prototype.showPopover"), "{js}");
    assert!(js.contains("document.querySelector(\"[popover]\")"), "{js}");
    assert!(js.contains("rahti-webview-compatibility"), "{js}");
}

#[test]
fn a_hosted_page_is_offered_no_native_command() {
    // The hosted origin is granted none, so a bridge that said otherwise
    // would send a page down a path that is refused.
    let js = hosted_bridge_script("android", "1.2.3");
    assert!(js.contains("var ALLOWED = [];"), "{js}");
    assert!(js.contains("var CAPABILITIES = [];"), "{js}");
    // What needs no command still works there.
    assert!(js.contains("data-rahti-pull-to-refresh"));
    assert!(js.contains("platform: \"android\""));
}

#[test]
fn pull_to_refresh_is_for_the_pages_that_ask_for_it() {
    // Not on everywhere: a pull on a half-filled form would throw the form
    // away. So nothing happens until an element opts in.
    let js = script();
    assert!(
        js.contains("closest(\"[data-rahti-pull-to-refresh]\")"),
        "{js}"
    );
    assert!(js.contains("if (!host) return;"), "{js}");
    // And the listener that can block scrolling exists only while a finger
    // is down on such a page.
    let start = js.find("addEventListener(\"touchstart\"").unwrap();
    let block = js.find("{ passive: false }").unwrap();
    assert!(block > start, "touchmove is registered up front: {js}");
    assert_eq!(js.matches("{ passive: false }").count(), 1);
}

#[test]
fn a_page_can_refresh_its_own_data_instead_of_reloading() {
    let js = script();
    assert!(js.contains("new CustomEvent(\"rahti:refresh\""), "{js}");
    assert!(js.contains("cancelable: true"), "{js}");
    assert!(js.contains("waitUntil"), "{js}");
    // Reloading is what happens when nobody handled it.
    assert!(
        js.contains("if (host.dispatchEvent(event)) {\n        window.location.reload();"),
        "{js}"
    );
}

#[test]
fn the_pull_indicator_is_built_without_markup() {
    // The page requires Trusted Types, so an `innerHTML` here would throw and
    // take the rest of the bridge with it.
    let js = script();
    assert!(!js.contains("innerHTML"), "{js}");
    assert!(!js.contains("insertAdjacentHTML"), "{js}");
}

#[tokio::test]
async fn the_route_serves_it_as_javascript_and_never_from_a_cache() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let response = bridge_route("android", "0.4.0".to_string())
        .oneshot(
            Request::builder()
                .uri(BRIDGE_PATH)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("a response");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    // The allowlist is compiled in, so a cached copy would outlive an upgrade
    // that removed a command.
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");

    let body = response.into_body().collect().await.unwrap().to_bytes();
    let js = String::from_utf8_lossy(&body);
    assert!(js.contains("platform: \"android\""));
    assert!(js.contains("version: \"0.4.0\""));
}

#[test]
fn the_bridge_offers_a_platform_only_what_it_has() {
    let desktop = bridge_script("windows", "1.2.3");
    assert!(desktop.contains("\"notify\""), "{desktop}");
    assert!(desktop.contains("\"confirm\""));
    // `has("haptic")` is false on a desktop, so the page takes its fallback.
    assert!(!desktop.contains("\"haptic\""), "{desktop}");

    let phone = bridge_script("android", "1.2.3");
    assert!(phone.contains("\"haptic\""), "{phone}");
}

/// A package is an application, not a web page: the WebView's own answers to
/// a right-click, a dragged image and a browser key are turned off, and only
/// where the page has not answered first.
#[test]
fn the_browser_behaviour_of_the_webview_is_turned_off() {
    let js = script();
    assert!(js.contains("addEventListener(\"contextmenu\""), "{js}");
    assert!(js.contains("addEventListener(\"dragstart\""), "{js}");
    assert!(js.contains("addEventListener(\"keydown\""), "{js}");
    // Text fields keep their cut/copy/paste menu, and a page's own handler
    // wins over every default.
    assert!(
        js.contains("closest(\"input, textarea, [contenteditable]\")"),
        "{js}"
    );
    assert!(
        js.matches("if (event.defaultPrevented) return;").count() >= 3,
        "{js}"
    );
}

/// The keyboard rules are a desktop's: Android has no F5.
#[test]
fn browser_keys_are_turned_off_on_windows_only() {
    assert!(script().contains("if (\"windows\" === \"windows\")"));
    assert!(bridge_script("android", "1.0.0").contains("if (\"android\" === \"windows\")"));
}

/// A Ctrl-, Shift- or middle-click asks a browser for another window; a
/// package keeps an internal link in its own and hands an external one out.
#[test]
fn a_link_asking_for_another_window_stays_in_the_application() {
    let js = script();
    assert!(
        js.contains("addEventListener(\"auxclick\", follow, true)"),
        "{js}"
    );
    assert!(
        js.contains("event.ctrlKey || event.shiftKey || event.metaKey"),
        "{js}"
    );
}
