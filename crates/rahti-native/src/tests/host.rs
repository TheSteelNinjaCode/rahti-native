//! The installation's own host name: that it is generated once, survives a
//! restart, and is the only name the server answers to.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::routing::get;
use tower::ServiceExt;

use super::TempDir;
use crate::gate::{LAUNCH_PARAM, LaunchToken};
use crate::host::*;
use crate::paths::AppPaths;

fn packaged(root: &std::path::Path) -> AppPaths {
    AppPaths::from_host(
        "com.example.myapp",
        root.join("data"),
        root.join("cache"),
        root.join("resources"),
    )
    .expect("packaged paths")
}

#[test]
fn a_first_launch_names_the_installation() {
    let temp = TempDir::new("host");
    let paths = packaged(temp.path());
    paths.prepare().expect("a first launch");

    let host = installation_host(&paths).expect("a name");

    // One label under `localhost`, which a WebView resolves to the loopback
    // address without asking a resolver.
    let label = host.strip_suffix(".localhost").expect("under localhost");
    assert!(!label.contains('.'), "{host}");
    let random = label.strip_prefix("app-").expect("a recognisable label");
    assert_eq!(random.len(), 32, "16 random bytes, as hex");
    assert!(random.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(!random.chars().all(|c| c == '0'));
    assert!(is_installation_host(&host));
}

#[test]
fn the_name_survives_a_restart() {
    // A cookie is kept under the host that set it. A name that changed per
    // launch would leave every session behind at every restart.
    let temp = TempDir::new("host");
    let paths = packaged(temp.path());
    paths.prepare().expect("a first launch");

    let first = installation_host(&paths).expect("a name");
    let second = installation_host(&paths).expect("the same name");
    assert_eq!(first, second);
    assert_eq!(
        std::fs::read_to_string(paths.data().join(HOST_FILE)).unwrap(),
        first
    );
}

#[test]
fn two_installations_do_not_share_a_name() {
    let (a, b) = (TempDir::new("host-a"), TempDir::new("host-b"));
    let (a, b) = (packaged(a.path()), packaged(b.path()));
    a.prepare().unwrap();
    b.prepare().unwrap();
    assert_ne!(
        installation_host(&a).unwrap(),
        installation_host(&b).unwrap()
    );
}

#[test]
fn a_stored_name_that_is_not_one_is_replaced() {
    // The file is beside the database, and what is read from it becomes the
    // origin the native bridge is granted to.
    for planted in [
        "evil.example",
        "localhost",
        "127.0.0.1",
        "app-0123456789abcdef0123456789abcdef.localhost.evil.example",
        "app-0123456789abcdef0123456789abcdef.localhost:80@evil.example",
        "app-0123456789ABCDEF0123456789ABCDEF.localhost",
        "app-short.localhost",
        "",
    ] {
        let temp = TempDir::new("host");
        let paths = packaged(temp.path());
        paths.prepare().expect("a first launch");
        std::fs::write(paths.data().join(HOST_FILE), planted).unwrap();

        let host = installation_host(&paths).expect("a name");
        assert_ne!(host, planted);
        assert!(is_installation_host(&host), "{planted:?} gave {host}");
    }
}

#[test]
fn only_this_shape_is_an_installation_host() {
    assert!(is_installation_host(
        "app-0123456789abcdef0123456789abcdef.localhost"
    ));
    for other in [
        "localhost",
        "app.localhost",
        "tauri.localhost",
        "ipc.localhost",
        "127.0.0.1",
        "app-0123456789abcdef0123456789abcdef.localhost.",
        "app-0123456789abcdef0123456789abcdef.localhost:3000",
        "x.app-0123456789abcdef0123456789abcdef.localhost",
        "app-0123456789abcdef0123456789abcdeg.localhost",
    ] {
        assert!(!is_installation_host(other), "{other}");
    }
}

// ------------------------------------------------------------ the layer

const HOST: &str = "app-0123456789abcdef0123456789abcdef.localhost";

fn app(loopback_token: bool) -> Router {
    let router = Router::new().route("/", get(|| async { "the page" }));
    crate::secure_at(router, loopback_token, &format!("http://{HOST}:4321"))
}

async fn status_for(host: Option<&str>) -> StatusCode {
    let mut request = Request::builder().uri("/");
    if let Some(host) = host {
        request = request.header(header::HOST, host);
    }
    app(false)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .expect("a response")
        .status()
}

#[tokio::test]
async fn a_request_that_names_this_installation_is_answered() {
    assert_eq!(
        status_for(Some(&format!("{HOST}:4321"))).await,
        StatusCode::OK
    );
    // A host is not case-sensitive.
    assert_eq!(
        status_for(Some(&format!("{}:4321", HOST.to_ascii_uppercase()))).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_request_that_names_anything_else_is_refused() {
    for other in [
        // The socket's own address: what every other program would try.
        "127.0.0.1:4321",
        "localhost:4321",
        "[::1]:4321",
        // Another name somebody pointed at the loopback address.
        "evil.example:4321",
        "app-ffffffffffffffffffffffffffffffff.localhost:4321",
        // The right name, on another port or on none.
        "app-0123456789abcdef0123456789abcdef.localhost:4322",
        "app-0123456789abcdef0123456789abcdef.localhost",
        "",
    ] {
        assert_eq!(
            status_for(Some(other)).await,
            StatusCode::FORBIDDEN,
            "{other}"
        );
    }
    assert_eq!(status_for(None).await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_gate_sets_no_cookie_for_another_host() {
    // The launch URL is the one request the gate answers with `Set-Cookie`.
    // Answered on `127.0.0.1`, that cookie would be `127.0.0.1`'s: sent to
    // every loopback port from then on.
    let launch = LaunchToken::launch_url("http://127.0.0.1:4321");
    let path = launch.split_once("4321").unwrap().1.to_string();

    let on = |host: &'static str| {
        let path = path.clone();
        async move {
            app(true)
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header(header::HOST, host)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .expect("a response")
        }
    };

    let refused = on("127.0.0.1:4321").await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(refused.headers().get(header::SET_COOKIE).is_none());

    let admitted = on("app-0123456789abcdef0123456789abcdef.localhost:4321").await;
    assert_eq!(admitted.status(), StatusCode::SEE_OTHER);
    let cookie = admitted.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with(&format!("{LAUNCH_PARAM}=")), "{cookie}");
    // Host-only: a `Domain` would share it with every name under it.
    assert!(!cookie.to_ascii_lowercase().contains("domain"), "{cookie}");
}
