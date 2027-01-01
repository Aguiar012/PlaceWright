//! The panel's listener and its router.

use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{mpsc, Arc};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::connect_info::Connected;
use axum::extract::DefaultBodyLimit;
use axum::serve::IncomingStream;
use axum::{middleware, Router};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

use crate::address::of_this_machine;
use crate::ask::Ask;
use crate::panel::{Options, Shared};
use crate::samples::Minute;
use crate::store::Store;
use crate::{guard, page, screens, sign_in, wall_clock};

/// How long a browser has to finish its TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long requests under way have when the panel stops.
const FINISH: Duration = Duration::from_secs(2);
/// The most connections at once.
const MOST_CONNECTIONS: usize = 256;
/// The largest body a route takes, unless it says more.
const MOST_BODY: usize = 64 * 1024;
/// How often what has been kept long enough is let go of.
const TIDY_EVERY: Duration = Duration::from_secs(60);

/// Whether the panel speaks HTTPS alone at an address: at any but this machine's own.
pub(crate) fn needs_https(listen: IpAddr) -> bool {
    !of_this_machine(listen)
}

/// Every path of the panel.
fn router(panel: &Shared) -> Router {
    screens::routes()
        .route_layer(middleware::from_fn_with_state(
            panel.clone(),
            guard::signed_in,
        ))
        .merge(sign_in::routes())
        .merge(page::routes())
        .layer(DefaultBodyLimit::max(MOST_BODY))
        .layer(middleware::from_fn_with_state(
            panel.clone(),
            guard::every_request,
        ))
        .with_state(panel.clone())
}

/// Serves the panel until `stopped`.
pub(crate) async fn serve(
    options: Options,
    store: Store,
    listener: TcpListener,
    asks: mpsc::Sender<Ask>,
    mut minutes: tokio::sync::mpsc::Receiver<Minute>,
    stopped: oneshot::Receiver<()>,
) {
    let listen = listener.local_addr().unwrap_or(options.listen);
    let panel = Shared::new(&options, listen, store, asks);
    let tls = options.tls.filter(|_| needs_https(listen.ip()));
    let scheme = if tls.is_some() { "https" } else { "http" };
    let public = options.origin.map_or_else(String::new, |origin| {
        format!(", and opened at {origin}/admin/")
    });
    if !options.quiet {
        eprintln!("placewright-server: the admin panel is at {scheme}://{listen}{public}");
    }
    if let Some(why) = options.config.restarted.and_then(|how| how.failed) {
        let what = format!("Could not restart with the new settings: {why}");
        let noted = panel.store().add_action("the server", &what, wall_clock());
        if let Err(error) = noted.await {
            eprintln!("warning: the admin panel's file: {error}");
        }
    }
    let (tell, mut told) = tokio::sync::watch::channel(());
    let until_told = async move {
        // The other end going is the word to stop.
        let _ = told.changed().await;
    };
    let service = router(&panel).into_make_service_with_connect_info::<Peer>();
    let serving =
        axum::serve(Arrivals::start(listener, tls), service).with_graceful_shutdown(until_told);
    let stopping = async {
        let _ = stopped.await;
        drop(tell);
        tokio::time::sleep(FINISH).await;
    };
    let tidying = async {
        loop {
            tidy(&panel).await;
            tokio::time::sleep(TIDY_EVERY).await;
        }
    };
    let sampling = async {
        while let Some(minute) = minutes.recv().await {
            if let Err(error) = panel.store().add_minute(&minute).await {
                eprintln!("warning: the admin panel's file: {error}");
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        served = async { serving.await } => if let Err(error) = served {
            eprintln!("error: the admin panel stopped: {error}");
        },
        () = stopping => {}
        () = tidying => {}
        () = sampling => {}
    }
}

/// The most deleted users that are taken out of the panel's file at once.
const MOST_DELETED: u32 = 1000;

async fn tidy(panel: &Shared) {
    let now = wall_clock();
    let tidied = async {
        let limits = panel.store().limits().await?;
        panel.store().forget_ended(&limits, now).await?;
        panel.store().forget_old(now).await?;
        panel.store().forget_samples(now).await?;
        // Records that do not answer are asked again the next time.
        let game = panel.desk().game;
        let deleted = panel
            .desk()
            .people
            .ask(move |people| people.deleted(game, MOST_DELETED));
        let deleted = deleted.await.unwrap_or_default();
        let deleted: Vec<i64> = deleted.iter().map(|one| one.user.0).collect();
        panel.store().forget_users(&deleted).await
    };
    if let Err(error) = tidied.await {
        eprintln!("warning: the admin panel's file: {error}");
    }
}

/// The other end of a connection.
#[derive(Clone, Copy)]
pub(crate) struct Peer(pub SocketAddr);

impl Connected<IncomingStream<'_, Arrivals>> for Peer {
    fn connect_info(stream: IncomingStream<'_, Arrivals>) -> Peer {
        Peer(*stream.remote_addr())
    }
}

/// A connection, and its place among those there may be at once.
struct Arrived {
    stream: Stream,
    _place: OwnedSemaphorePermit,
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

/// Hands `axum` connections as they come, over TLS once their handshake is done. Each
/// handshake is a task of its own, so a slow one holds up nobody.
struct Arrivals {
    arrived: tokio::sync::mpsc::Receiver<(Arrived, SocketAddr)>,
    local: SocketAddr,
}

impl Arrivals {
    fn start(listener: TcpListener, tls: Option<Arc<rustls::ServerConfig>>) -> Arrivals {
        let local = listener.local_addr();
        let local = local.unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], 0)));
        let acceptor = tls.map(TlsAcceptor::from);
        let places = Arc::new(Semaphore::new(MOST_CONNECTIONS));
        let (arrive, arrived) = tokio::sync::mpsc::channel(64);
        tokio::spawn(async move {
            loop {
                let Ok(place) = Arc::clone(&places).acquire_owned().await else {
                    return;
                };
                let (stream, remote) = tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok(accepted) => accepted,
                        Err(_) => {
                            // Out of sockets or the like: wait a moment rather than spin.
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            continue;
                        }
                    },
                    // Nobody takes them any more, so the port is let go of.
                    () = arrive.closed() => return,
                };
                let _ = stream.set_nodelay(true);
                let (acceptor, arrive) = (acceptor.clone(), arrive.clone());
                tokio::spawn(async move {
                    let stream = match acceptor {
                        None => Stream::Plain(stream),
                        Some(acceptor) => {
                            let shaking = acceptor.accept(stream);
                            match tokio::time::timeout(HANDSHAKE_TIMEOUT, shaking).await {
                                Ok(Ok(stream)) => Stream::Tls(Box::new(stream)),
                                _ => return,
                            }
                        }
                    };
                    let arrived = Arrived {
                        stream,
                        _place: place,
                    };
                    let _ = arrive.send((arrived, remote)).await;
                });
            }
        });
        Arrivals { arrived, local }
    }
}

impl axum::serve::Listener for Arrivals {
    type Io = Arrived;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Arrived, SocketAddr) {
        match self.arrived.recv().await {
            Some(arrived) => arrived,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        Ok(self.local)
    }
}

impl AsyncRead for Arrived {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut self.stream {
            Stream::Plain(stream) => Pin::new(stream).poll_read(context, into),
            Stream::Tls(stream) => Pin::new(stream).poll_read(context, into),
        }
    }
}

impl AsyncWrite for Arrived {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut self.stream {
            Stream::Plain(stream) => Pin::new(stream).poll_write(context, bytes),
            Stream::Tls(stream) => Pin::new(stream).poll_write(context, bytes),
        }
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut self.stream {
            Stream::Plain(stream) => Pin::new(stream).poll_flush(context),
            Stream::Tls(stream) => Pin::new(stream).poll_flush(context),
        }
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut self.stream {
            Stream::Plain(stream) => Pin::new(stream).poll_shutdown(context),
            Stream::Tls(stream) => Pin::new(stream).poll_shutdown(context),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_address_but_this_machines_own_needs_https() {
        for (listen, needs) in [
            ("127.0.0.1", false),
            ("::1", false),
            ("0.0.0.0", true),
            ("::", true),
            ("192.168.1.5", true),
        ] {
            assert_eq!(needs_https(listen.parse().unwrap()), needs, "{listen}");
        }
    }
}
