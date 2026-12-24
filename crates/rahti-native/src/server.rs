//! The embedded loopback server.
//!
//! A packaged Rahti application serves itself. The generated Axum router — the
//! same one a deployment runs, with the same auth guard, the same CSRF layer
//! and the same static fallback — binds a socket inside the installed process,
//! and the WebView is pointed at it.
//!
//! Serving HTTP to a WebView on the same machine looks like a detour, and the
//! alternative is worse. Rahti's RPCs are Axum requests: they carry cookies,
//! a CSRF header, multipart bodies and streaming responses, and its sockets
//! are real HTTP upgrades. A Tauri IPC transport would have to reimplement
//! every one of those, and would be a different protocol wearing the same
//! names. Keeping HTTP keeps the application identical on both sides.
//!
//! ## Three rules, all about the address
//!
//! **Loopback only.** [`EmbeddedServer::bind`] binds `127.0.0.1` and offers no
//! way to bind anything else. A packaged application that bound the configured
//! `0.0.0.0:3000` would be a web server on the user's network, serving their
//! signed-in session to it — which is what a deployment wants and is a
//! vulnerability in a program somebody installed.
//!
//! **The port of the last launch.** What a page keeps in `localStorage` or
//! IndexedDB belongs to its origin, and the port is part of an origin. The
//! operating system picks a free port at the first launch and the next ones
//! ask for it again. It is a preference and not a fixed port: when something
//! else holds it, the system picks another, so nothing on the machine can
//! keep the application from opening and two copies of it can run at once.
//!
//! **A name of its own.** The socket is `127.0.0.1`; the origin a page is on
//! is [`EmbeddedServer::origin`], this installation's host name on that port,
//! because a cookie belongs to a host and `127.0.0.1` is every program's. See
//! [`crate::installation_host`].
//!
//! ## Bind, then serve, then navigate
//!
//! The order is the whole of the startup race, and it is enforced by the
//! types: [`EmbeddedServer::bind`] is the only constructor, it is `async`, and
//! it returns a value that already holds a bound listener. There is no way to
//! obtain a URL from this module that nothing is listening on.
//!
//! That the socket is *bound* is the part that matters, not that
//! [`RunningServer`] has started polling it. A bound TCP listener queues
//! connections in the kernel from the moment it exists, so a WebView that
//! races ahead and connects is not refused — it waits, and is answered when
//! the accept loop reaches it. [`RunningServer::wait_until_ready`] is
//! available for a host that would rather prove it than reason about it.
//!
//! ## A page left before its answer
//!
//! A WebView drops the connection of a page that is left, or of a window that
//! is closed, and with it the application working on the answer: half of a
//! change is saved, or all of it and the job that should follow is not. So a
//! request that may change something is worked on to its end, as
//! `rahti::serve` does, and [`RunningServer::shutdown`] waits for it.

use std::convert::Infallible;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::error::NativeError;
use crate::paths::AppPaths;

/// The file the ports of earlier launches are kept in, inside the data
/// directory.
pub const PORTS_FILE: &str = "ports";

/// How many ports an installation remembers. One is enough until something
/// holds it; the others keep a second copy of the application, or a machine
/// where another program took the first, on one origin too.
const PORTS_KEPT: usize = 4;

/// How long [`RunningServer::wait_until_ready`] tries before giving up.
const READY_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the application works on a request whose page is gone.
const UNATTENDED: Duration = Duration::from_secs(300);

/// How long a shutdown waits for open connections before it stops waiting.
///
/// Bounded because a graceful shutdown waits for *every* open connection, and
/// a WebSocket that a page left open has no reason to close on its own. Rahti's
/// shutdown broadcast tells those to end, and this is the answer to the ones
/// that do not.
pub const DEFAULT_GRACE: Duration = Duration::from_secs(5);

/// A bound loopback listener, not yet serving anything.
pub struct EmbeddedServer {
    listener: TcpListener,
    addr: SocketAddr,
}

impl EmbeddedServer {
    /// Bind `127.0.0.1` on the port this installation had before, or on one
    /// the operating system chooses when that port is taken or there is none.
    ///
    /// The ports are tried oldest first, so the origin that holds what the
    /// user saved is the one a launch returns to once its port is free again.
    /// A second copy running at the same time does not take its place.
    ///
    /// There is deliberately no `bind_to(host, port)`. Every reason to want
    /// one — a fixed port for a bookmark, a LAN address for a second device —
    /// is a reason a packaged application should not have.
    pub async fn bind(paths: &AppPaths) -> Result<Self, NativeError> {
        let file = paths.data().join(PORTS_FILE);
        let mut ports = remembered(&file);

        for port in &ports {
            // Whatever the reason a port is refused, another one will do.
            if let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).await {
                return Self::bound(listener);
            }
        }

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|e| {
                NativeError::new(
                    "listener",
                    format!("cannot bind a loopback port for the embedded server: {e}"),
                )
            })?;
        let server = Self::bound(listener)?;

        ports.truncate(PORTS_KEPT - 1);
        ports.push(server.port());
        let lines: String = ports.iter().map(|port| format!("{port}\n")).collect();
        // Not a reason to refuse to open: the application works, on an origin
        // the next launch does not know.
        if let Err(e) = std::fs::write(&file, lines) {
            eprintln!(
                "rahti-native: cannot keep the port in {}, so what the pages store in the \
                 WebView is not found at the next launch: {e}",
                file.display()
            );
        }
        Ok(server)
    }

    fn bound(listener: TcpListener) -> Result<Self, NativeError> {
        let addr = listener.local_addr().map_err(|e| {
            NativeError::new("listener", format!("the listener has no address: {e}"))
        })?;
        Ok(EmbeddedServer { listener, addr })
    }

    /// The address that actually bound, port included.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The port that bound.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// The loopback address that bound, as a URL.
    ///
    /// The address of the socket, not where a page is served: a router behind
    /// [`crate::secure_at`] refuses a request that names it. See
    /// [`origin`](Self::origin).
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    /// The origin the WebView is pointed at: `host` on the port that bound.
    ///
    /// `host` is [`crate::installation_host`]. A WebView resolves a name under
    /// `localhost` to the loopback address itself, so this is the socket above
    /// and no resolver decides it; and the router behind
    /// [`crate::secure_at`] answers to this name and to no other, so it is
    /// the one origin a page, a cookie and a socket handshake can be on.
    pub fn origin(&self, host: &str) -> String {
        format!("http://{host}:{}", self.addr.port())
    }

    /// Start serving `router`, on a task.
    ///
    /// Returns immediately. The listener was bound by [`bind`](Self::bind), so
    /// the port in [`base_url`](Self::base_url) is already accepting.
    pub fn serve(self, router: Router) -> RunningServer {
        let addr = self.addr;
        let (stop, stopped) = oneshot::channel::<()>();
        let (working, mut finished) = mpsc::channel(1);
        let router = router.layer(axum::middleware::from_fn_with_state(working, to_its_end));

        let task = tokio::spawn(async move {
            let served = axum::serve(self.listener, router)
                .with_graceful_shutdown(async {
                    // A closed sender counts as a stop: it means the
                    // `RunningServer` was dropped without a shutdown, which is
                    // the host going away.
                    let _ = stopped.await;
                })
                .await;
            // Ends when the last request nobody waits for has.
            let _ = finished.recv().await;
            served
        });

        RunningServer {
            addr,
            stop: Some(stop),
            task: Some(task),
        }
    }
}

/// Work on a request that may change something until it is done, whether or
/// not its page is still there.
async fn to_its_end(
    State(working): State<mpsc::Sender<Infallible>>,
    request: Request,
    next: Next,
) -> Response {
    if request.method().is_safe() || request.method() == Method::CONNECT {
        return next.run(request).await;
    }
    Answer {
        answering: Some(Box::pin(next.run(request))),
        working,
    }
    .await
}

/// The application working on a request. Dropped before it is done, it goes
/// on without a page.
struct Answer {
    answering: Option<Pin<Box<dyn Future<Output = Response> + Send>>>,
    /// Held while there is work. Nothing is ever sent.
    working: mpsc::Sender<Infallible>,
}

impl Future for Answer {
    type Output = Response;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Response> {
        let answering = self
            .answering
            .as_mut()
            .expect("an answer is not asked for twice");
        let response = ready!(answering.as_mut().poll(cx));
        self.answering = None;
        Poll::Ready(response)
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if let Some(answering) = self.answering.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let working = self.working.clone();
            runtime.spawn(async move {
                let _ = tokio::time::timeout(UNATTENDED, answering).await;
                drop(working);
            });
        }
    }
}

/// The ports of earlier launches, oldest first. A line that is no port is
/// skipped, and a file that cannot be read is no ports.
fn remembered(file: &Path) -> Vec<u16> {
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .filter(|port| *port != 0)
        .take(PORTS_KEPT)
        .collect()
}

/// A server that is serving.
pub struct RunningServer {
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
}

impl RunningServer {
    /// The address it is serving on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The loopback address it is serving on, as a URL. See
    /// [`EmbeddedServer::base_url`].
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    /// Prove the port answers before anything is told to go there.
    ///
    /// Not strictly required — see the module note on binding before serving —
    /// but a host that would rather check than reason gets a check, and one
    /// that finds this failing has a real problem to report rather than a
    /// blank window.
    pub async fn wait_until_ready(&self) -> Result<(), NativeError> {
        let deadline = tokio::time::Instant::now() + READY_TIMEOUT;

        loop {
            if TcpStream::connect(self.addr).await.is_ok() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(NativeError::new(
                    "server",
                    format!(
                        "the embedded server did not answer on {} within {} seconds",
                        self.addr,
                        READY_TIMEOUT.as_secs()
                    ),
                ));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Stop accepting, let open work finish, and end.
    ///
    /// The host must first signal its application's framework shutdown
    /// broadcast, which closes long-lived responses such as the dev event
    /// stream and WebSockets. This method then tells Axum to stop accepting and
    /// waits for what is left. Keeping the framework signal in the host makes
    /// it use the application's Rahti version rather than a second copy linked
    /// by this platform-neutral crate.
    ///
    /// `grace` bounds that wait. Whatever is still open when it expires is
    /// abandoned, because a window the user closed must not leave a process
    /// behind.
    pub async fn shutdown(mut self, grace: Duration) -> Result<(), NativeError> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }

        let Some(task) = self.task.take() else {
            return Ok(());
        };

        match tokio::time::timeout(grace, task).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(e))) => Err(NativeError::new(
                "server",
                format!("the embedded server stopped with an error: {e}"),
            )),
            Ok(Err(e)) => Err(NativeError::new(
                "server",
                format!("the embedded server task did not finish: {e}"),
            )),
            Err(_) => Err(NativeError::new(
                "server",
                format!(
                    "the embedded server still had work open after {} seconds and was abandoned",
                    grace.as_secs()
                ),
            )),
        }
    }
}

impl Drop for RunningServer {
    /// A host that drops this without calling
    /// [`shutdown`](RunningServer::shutdown) still stops the server.
    ///
    /// Which is the Android case: the operating system can destroy the process
    /// without giving anything a chance to run a shutdown, and a serve task
    /// that outlived its handle would keep a socket open into the next launch.
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
