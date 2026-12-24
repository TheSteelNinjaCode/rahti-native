//! The embedded server: where it binds, that it is listening before anything
//! is told to go there, and that it stops.

use std::time::Duration;

use axum::Router;
use axum::routing::{any, get};

use super::TempDir;
use crate::paths::AppPaths;
use crate::server::{EmbeddedServer, PORTS_FILE};

/// An installation of its own, so that no test meets another's port.
fn installed(temp: &TempDir) -> AppPaths {
    let paths = AppPaths::from_host(
        "com.example.ports",
        temp.path().join("data"),
        temp.path().join("cache"),
        temp.path().join("resources"),
    )
    .expect("paths");
    paths.prepare().expect("the directories");
    paths
}

fn hello() -> Router {
    Router::new().route("/", get(|| async { "hello" }))
}

/// A tiny HTTP/1.1 request over a real socket.
///
/// A real socket rather than `tower::ServiceExt::oneshot`, because half of
/// what these tests assert is about the socket: which address it is on, that
/// it accepts, and that it stops accepting.
async fn fetch(addr: std::net::SocketAddr, path: &str) -> std::io::Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;

    let mut response = String::new();
    stream.read_to_string(&mut response).await?;
    Ok(response)
}

#[tokio::test]
async fn the_listener_is_loopback_only() {
    // The rule a packaged application must not break: a server on `0.0.0.0`
    // is a signed-in session offered to the user's network.
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a loopback listener");
    let addr = server.addr();

    assert!(addr.ip().is_loopback(), "bound {addr}");
    assert!(!addr.ip().is_unspecified(), "bound {addr}");
    assert_eq!(addr.ip().to_string(), "127.0.0.1");
}

#[tokio::test]
async fn an_installation_keeps_its_port() {
    let temp = TempDir::new("ports");
    let paths = installed(&temp);

    let first = EmbeddedServer::bind(&paths).await.expect("a listener");
    let port = first.port();
    assert_ne!(port, 0, "port 0 is a request, not an assignment");

    // Served, visited and closed, as a launch is.
    let running = first.serve(hello());
    running.wait_until_ready().await.expect("a ready server");
    fetch(running.addr(), "/").await.expect("an answer");
    running.shutdown(Duration::from_secs(1)).await.unwrap();

    let next = EmbeddedServer::bind(&paths).await.expect("a listener");
    assert_eq!(next.port(), port);
}

#[tokio::test]
async fn a_second_copy_runs_and_does_not_take_the_first_ones_port() {
    let temp = TempDir::new("ports");
    let paths = installed(&temp);

    let first = EmbeddedServer::bind(&paths).await.expect("a listener");
    let second = EmbeddedServer::bind(&paths).await.expect("a second one");
    let (one, two) = (first.port(), second.port());
    assert_ne!(one, two);
    drop((first, second));

    // Each comes back to its own origin, in the order they are opened.
    let first = EmbeddedServer::bind(&paths).await.expect("a listener");
    let second = EmbeddedServer::bind(&paths).await.expect("a second one");
    assert_eq!((first.port(), second.port()), (one, two));
}

#[tokio::test]
async fn a_port_another_program_holds_is_returned_to_when_it_is_free() {
    let temp = TempDir::new("ports");
    let paths = installed(&temp);
    let port = EmbeddedServer::bind(&paths).await.unwrap().port();

    let other = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("the port is free");
    let elsewhere = EmbeddedServer::bind(&paths).await.expect("another port");
    assert_ne!(elsewhere.port(), port);
    drop((other, elsewhere));

    assert_eq!(EmbeddedServer::bind(&paths).await.unwrap().port(), port);
}

#[tokio::test]
async fn a_ports_file_that_says_nothing_useful_is_written_over() {
    let temp = TempDir::new("ports");
    let paths = installed(&temp);
    let file = paths.data().join(PORTS_FILE);
    std::fs::write(&file, "0\n70000\nnot a port\n-1\n").unwrap();

    let port = EmbeddedServer::bind(&paths).await.unwrap().port();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{port}\n"));
}

#[tokio::test]
async fn the_ports_kept_do_not_grow_with_every_copy() {
    let temp = TempDir::new("ports");
    let paths = installed(&temp);

    let mut open = Vec::new();
    for _ in 0..7 {
        open.push(EmbeddedServer::bind(&paths).await.expect("a listener"));
    }
    let kept = std::fs::read_to_string(paths.data().join(PORTS_FILE)).unwrap();
    let kept: Vec<u16> = kept.lines().map(|line| line.parse().unwrap()).collect();
    assert_eq!(kept.len(), 4);
    assert_eq!(kept[0], open[0].port());
}

#[tokio::test]
async fn a_port_that_cannot_be_kept_does_not_stop_the_application() {
    let temp = TempDir::new("ports");
    let paths = installed(&temp);
    // A directory where the file goes, so it can be neither read nor written.
    std::fs::create_dir(paths.data().join(PORTS_FILE)).unwrap();

    EmbeddedServer::bind(&paths).await.expect("a listener");
}

#[tokio::test]
async fn the_base_url_names_the_port_that_actually_bound() {
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    assert_eq!(
        server.base_url(),
        format!("http://127.0.0.1:{}", server.addr().port())
    );
    // The socket's address, never the bare name `localhost`, which a system
    // resolver decides.
    assert!(!server.base_url().contains("localhost"));
}

#[tokio::test]
async fn the_origin_is_the_installations_host_on_the_port_that_bound() {
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    let host = "app-0123456789abcdef0123456789abcdef.localhost";
    assert_eq!(
        server.origin(host),
        format!("http://{host}:{}", server.addr().port())
    );
    // And it is one the bridge can be granted to.
    assert!(crate::page_capability("{}", &server.origin(host)).is_ok());
}

#[tokio::test]
async fn the_port_accepts_before_anything_is_told_to_go_there() {
    // The startup race, and why `bind` is the only constructor: a URL from
    // this module names a socket that is already queueing connections.
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    let addr = server.addr();

    assert!(
        tokio::net::TcpStream::connect(addr).await.is_ok(),
        "the bound port refused a connection before `serve` was called"
    );

    let running = server.serve(hello());
    running.wait_until_ready().await.expect("a ready server");

    let response = fetch(addr, "/").await.expect("a response");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("hello"), "{response}");

    running
        .shutdown(Duration::from_secs(2))
        .await
        .expect("a clean stop");
}

#[tokio::test]
async fn a_shutdown_stops_the_server_accepting() {
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    let addr = server.addr();
    let running = server.serve(hello());
    running.wait_until_ready().await.expect("a ready server");

    fetch(addr, "/").await.expect("a response while running");

    running
        .shutdown(Duration::from_secs(5))
        .await
        .expect("a clean stop");

    // The listener is closed, so either the connection is refused or it is
    // accepted by nothing and answers nothing. Both are "stopped"; a full
    // HTTP response is not.
    let after = fetch(addr, "/").await;
    let stopped = match after {
        Err(_) => true,
        Ok(body) => !body.starts_with("HTTP/1.1 200"),
    };
    assert!(stopped, "the server was still answering after shutdown");
}

/// A page left right after a click, or a window closed then, still has its
/// change made. A page that was only loading is let go.
#[tokio::test]
async fn a_change_is_finished_for_a_page_that_left() {
    use std::sync::{Arc, Mutex};
    use tokio::io::AsyncWriteExt;

    let saved = Arc::new(Mutex::new(Vec::new()));
    let store = saved.clone();
    let router = Router::new().route(
        "/",
        any(move |method: axum::http::Method| async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            store.lock().unwrap().push(method.to_string());
        }),
    );
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    let addr = server.addr();
    let running = server.serve(router);

    for method in ["GET", "POST"] {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request = format!("{method} / HTTP/1.1\r\nHost: test\r\nContent-Length: 0\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    running
        .shutdown(Duration::from_secs(5))
        .await
        .expect("a clean stop");
    assert_eq!(*saved.lock().unwrap(), ["POST"]);
}

#[tokio::test]
async fn dropping_the_handle_stops_the_server_too() {
    // Android can destroy the process without giving anything the chance to
    // run a shutdown. A serve task that outlived its handle would hold the
    // socket into the next launch.
    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    let addr = server.addr();

    {
        let running = server.serve(hello());
        running.wait_until_ready().await.expect("a ready server");
        fetch(addr, "/").await.expect("a response while running");
    }

    // The abort is asynchronous; give the runtime a moment to run it.
    tokio::time::sleep(Duration::from_millis(100)).await;

    let after = fetch(addr, "/").await;
    let stopped = match after {
        Err(_) => true,
        Ok(body) => !body.starts_with("HTTP/1.1 200"),
    };
    assert!(stopped, "the server outlived its handle");
}

#[tokio::test]
async fn a_bounded_shutdown_gives_up_rather_than_hanging() {
    // A graceful shutdown waits for every open connection. A WebSocket the
    // page left open has no reason to close, and a window the user closed must
    // not leave a process behind.
    let router = Router::new().route(
        "/forever",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(120)).await;
            "never"
        }),
    );

    let temp = TempDir::new("server");
    let server = EmbeddedServer::bind(&installed(&temp))
        .await
        .expect("a listener");
    let addr = server.addr();
    let running = server.serve(router);
    running.wait_until_ready().await.expect("a ready server");

    // Hold a request open, then stop with a grace period shorter than it.
    let held = tokio::spawn(async move { fetch(addr, "/forever").await });
    tokio::time::sleep(Duration::from_millis(150)).await;

    let started = std::time::Instant::now();
    let result = running.shutdown(Duration::from_millis(300)).await;
    let waited = started.elapsed();

    assert!(result.is_err(), "an abandoned connection is reported");
    assert!(
        waited < Duration::from_secs(5),
        "shutdown waited {waited:?} for a connection that was never going to end"
    );
    held.abort();
}
