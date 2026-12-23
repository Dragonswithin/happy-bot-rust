//! The socket for phones: accepting, the handshake, limits, and ending connections.
//!
//! Exists only while phone access is on and not paused. Each connection is its own
//! task that ends by itself when its phone is removed, the switch goes off or the
//! listener is dropped. A handshake that takes too long, or one too many, costs a
//! slot and nothing else: the loopback service has its own socket and tasks.
use super::{Admission, Hub, Peer, routes, tls};
use crate::session::{
    Session,
    api::{Fault, Result},
    unread,
};
use axum::{
    Extension, Router,
    extract::State,
    http::{Request, Version},
    middleware,
};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder,
    service::TowerToHyperService,
};
use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::Semaphore,
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

/// How long the answer to a phone's own goodbye may take to leave.
const LAST_WORDS: Duration = Duration::from_millis(250);
const HANDSHAKE: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 96;
/// Streams of one phone on one connection.
const MAX_STREAMS: u32 = 64;

pub(super) struct Listener {
    task: tokio::task::JoinHandle<()>,
    pub port: u16,
}
impl Drop for Listener {
    fn drop(&mut self) {
        // The connections live in this task's JoinSet and end with it.
        self.task.abort();
    }
}

async fn bind(port: u16) -> std::io::Result<TcpListener> {
    // One socket for IPv6 and IPv4. Without IPv6 the first bind fails.
    match TcpListener::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port))).await {
        Ok(listener) => Ok(listener),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => Err(e),
        Err(_) => TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))).await,
    }
}

/// The handshake of every path. It asks the hub about each key.
pub(super) fn acceptor(hub: &Arc<Hub>) -> Result<TlsAcceptor> {
    let asked = hub.clone();
    hub.identity()?
        .acceptor(Arc::new(move |pin| asked.admission(pin)))
}

pub(super) async fn start(session: Arc<Session>, port: u16) -> Result<Listener> {
    let hub = session.phones.clone();
    let acceptor = acceptor(&hub)?;
    let socket = bind(port).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            Fault::new(
                "unavailable",
                format!("Another program uses port {port}. Choose another port."),
            )
        } else {
            Fault::new("unavailable", format!("Port {port} could not be opened."))
        }
    })?;
    let port = socket.local_addr().map_or(port, |a| a.port());
    let task = tokio::spawn(async move {
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = socket.accept() => {
                    let Ok((stream, _)) = accepted else {
                        // Out of descriptors or a connection that is already gone.
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    let Ok(slot) = slots.clone().try_acquire_owned() else {
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    let (session, acceptor) = (session.clone(), acceptor.clone());
                    connections.spawn(async move {
                        let _slot = slot;
                        serve(session, acceptor, stream).await;
                    });
                }
                Some(_) = connections.join_next() => {}
            }
        }
    });
    Ok(Listener { task, port })
}

/// One phone's connection over any stream: a socket here, a pipe in `relay.rs`.
pub(super) async fn serve<S>(session: Arc<Session>, acceptor: TlsAcceptor, stream: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let stream = match timeout(HANDSHAKE, acceptor.accept(stream).into_fallible()).await {
        Ok(Ok(stream)) => stream,
        Ok(Err((_, refused))) => return hang_up(refused).await,
        Err(_) => return,
    };
    let Some(pin) = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(<[_]>::first)
        .and_then(|cert| tls::pin_of(cert).ok())
    else {
        return;
    };
    let hub = session.phones.clone();
    let _connected = Connected::new(hub.clone(), pin);
    let router = Router::new()
        .fallback(
            |State(session): State<Arc<Session>>,
             Extension(peer): Extension<Peer>,
             request: Request<axum::body::Body>| async move {
                routes::answer(session, peer, request).await
            },
        )
        .layer(Extension(Peer(pin)))
        // HTTP/2 can refuse one request and keep the connection. HTTP/1 has to read it all.
        .layer(middleware::from_fn(
            |request: Request<axum::body::Body>, next: middleware::Next| async move {
                if request.version() == Version::HTTP_2 {
                    next.run(request).await
                } else {
                    unread::finish(request, next).await
                }
            },
        ))
        .with_state(session);
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(20))
        .max_buf_size(64 * 1024);
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(MAX_STREAMS)
        .max_header_list_size(32 * 1024)
        .keep_alive_interval(Duration::from_secs(25))
        .keep_alive_timeout(Duration::from_secs(20));
    let connection =
        builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(router));
    tokio::pin!(connection);
    let mut changes = hub.changes();
    loop {
        tokio::select! {
            _ = &mut connection => return,
            changed = changes.changed() => {
                // Removed, or the pairing it came for is over: hang up at once. Only a
                // phone that said goodbye itself still gets the answer to that.
                if changed.is_err() || hub.admission(&pin) != Admission::Yes {
                    if *super::lock(&hub.leaving) == Some(pin) {
                        connection.as_mut().graceful_shutdown();
                        let _ = timeout(LAST_WORDS, &mut connection).await;
                    }
                    return;
                }
            }
        }
    }
}

/// Closes a refused connection so that the other side can read why. It has often sent
/// its first request already, and closing on unread data would destroy the alert.
async fn hang_up<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S) {
    let _ = timeout(Duration::from_secs(1), async {
        stream.shutdown().await?;
        let mut unread = stream.take(64 * 1024);
        tokio::io::copy(&mut unread, &mut tokio::io::sink()).await
    })
    .await;
}

/// Counts a phone as connected for as long as its connection lives.
struct Connected(Arc<Hub>, super::Pin);
impl Connected {
    fn new(hub: Arc<Hub>, pin: super::Pin) -> Self {
        hub.count(pin, 1);
        Self(hub, pin)
    }
}
impl Drop for Connected {
    fn drop(&mut self) {
        self.0.count(self.1, -1);
    }
}
