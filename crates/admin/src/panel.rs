//! The panel: started, held by the coordinator's thread and stopped; and what its routes
//! share.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::{oneshot, Mutex};

use crate::ask::{Ask, Reply};
use crate::config::Config;
use crate::guard::Admin;
use crate::kept::{Desk, Kept};
use crate::log::{Level, Line, Log, Writer};
use crate::own::Own;
use crate::refusal::Refusal;
use crate::samples::Minute;
use crate::store::{Store, FILE_NAME};
use crate::{serve, wall_clock};

/// How often a panel with no password looks whether it has been given one.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// The most minutes of samples that wait to be written.
const MOST_MINUTES: usize = 10;
/// How long a port is waited for at a restart, and how often it is tried.
const LET_GO: Duration = Duration::from_secs(3);
const TRY_EVERY: Duration = Duration::from_millis(50);

/// How the panel is started.
pub struct Options {
    /// The save folder, which holds its file.
    pub folder: PathBuf,
    pub listen: SocketAddr,
    /// Whether the host chose `listen`, so that one that cannot be had is an error and not
    /// a warning.
    pub listen_given: bool,
    /// The origin its page is opened at, as [`own_origin`](crate::own_origin) gives it, if
    /// that is not its listener's.
    pub origin: Option<String>,
    /// What it serves HTTPS with. It is used on any address but this machine's own, where
    /// there must be one.
    pub tls: Option<Arc<rustls::ServerConfig>>,
    pub front: Front,
    /// Whether who starts it says where it is, or that it has no password, and not it.
    pub quiet: bool,
    /// The log that it shows and writes what the admin did to.
    pub log: Option<Log>,
    /// What the game was started with.
    pub config: Config,
    /// The game's own records.
    pub kept: Kept,
}

/// What the page shows before anyone signs in, which players know too.
#[derive(Clone, Debug, Default)]
pub struct Front {
    /// The game's name.
    pub name: String,
    /// Where players find it.
    pub address: String,
    /// The game's icon, a PNG.
    pub icon: Option<Vec<u8>>,
}

/// The panel, served on a thread of its own until this is dropped. It is held by the thread
/// that holds the coordinator, which answers what it asks.
pub struct Panel {
    /// Gone before the thread is waited for, so that nothing waits for an answer.
    asks: Option<mpsc::Receiver<Ask>>,
    /// Where it listens, and whether it does yet.
    listen: SocketAddr,
    is_open: bool,
    samples: tokio::sync::mpsc::Sender<Minute>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Panel {
    /// Starts it. With no password nothing listens, and it goes on looking for one.
    /// `None` if the address that it has by default is taken, which is warned of: another
    /// game on this machine has its panel there.
    pub fn start(options: Options) -> Result<Option<Panel>, String> {
        let listen = options.listen;
        let again = options.config.restarted.is_some();
        if serve::needs_https(listen.ip()) && options.tls.is_none() {
            return Err(format!(
                "the admin panel is served over HTTPS alone on `{listen}`, and there is no \
                 certificate"
            ));
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("cannot start the admin panel's runtime: {error}"))?;
        let taken = move |error: std::io::Error| {
            format!("the admin panel cannot listen on {listen} (`admin-listen`): {error}")
        };
        let ready = match runtime.block_on(with_password(&options.folder)) {
            Some(store) => match runtime.block_on(bind(listen, again)) {
                Ok(listener) => Some((store, listener)),
                Err(error) if options.listen_given => return Err(taken(error)),
                Err(error) => {
                    eprintln!(
                        "warning: no admin panel: {}. Give this game an `admin-listen` of its own",
                        taken(error)
                    );
                    return Ok(None);
                }
            },
            None => {
                if options.listen_given {
                    runtime.block_on(could_listen(listen)).map_err(taken)?;
                }
                if !options.quiet {
                    eprintln!(
                        "placewright-server: no admin panel, as it has no password. Set one with \
                         `placewright-server admin set-password`"
                    );
                }
                None
            }
        };
        let is_open = ready.is_some();
        let listen = match &ready {
            Some((_, listener)) => listener.local_addr().unwrap_or(listen),
            None => listen,
        };
        let (ask, asks) = mpsc::channel();
        let (samples, minutes) = tokio::sync::mpsc::channel(MOST_MINUTES);
        let (stop, mut stopped) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("admin panel".to_owned())
            .spawn(move || {
                runtime.block_on(async move {
                    let ready = match ready {
                        Some(ready) => Some(ready),
                        None => tokio::select! {
                            store = password_set(&options.folder) => {
                                match TcpListener::bind(listen).await {
                                    Ok(listener) => Some((store, listener)),
                                    Err(error) => {
                                        eprintln!("warning: {}", taken(error));
                                        None
                                    }
                                }
                            }
                            _ = &mut stopped => None,
                        },
                    };
                    // One opened later is always told of.
                    let options = Options {
                        quiet: options.quiet && is_open,
                        ..options
                    };
                    if let Some((store, listener)) = ready {
                        serve::serve(options, store, listener, ask, minutes, stopped).await;
                    }
                });
            })
            .map_err(|error| format!("cannot start the admin panel's thread: {error}"))?;
        Ok(Some(Panel {
            asks: Some(asks),
            listen,
            is_open,
            samples,
            stop: Some(stop),
            thread: Some(thread),
        }))
    }

    /// Where it listens, or is to once it has a password.
    pub fn listen(&self) -> SocketAddr {
        self.listen
    }

    /// Whether it had a password when it was started, and so listens.
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Has a minute of samples written. It waits for nothing: while there is no password there
    /// is no file to write, and the first minutes wait for it.
    pub fn sample(&self, minute: Minute) {
        let _ = self.samples.try_send(minute);
    }

    /// Has `answer` answer each question there is now. It waits for none.
    pub fn answer(&self, mut answer: impl FnMut(Ask)) {
        while let Some(Ok(ask)) = self.asks.as_ref().map(mpsc::Receiver::try_recv) {
            answer(ask);
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.asks = None;
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Listens there. The one before a restart may not have let go of its port yet, so then it is
/// tried for a while.
async fn bind(listen: SocketAddr, again: bool) -> std::io::Result<TcpListener> {
    let until = Instant::now() + LET_GO;
    loop {
        match TcpListener::bind(listen).await {
            Err(_) if again && Instant::now() < until => tokio::time::sleep(TRY_EVERY).await,
            bound => return bound,
        }
    }
}

/// Whether `listen` can be had, found by taking it for a moment without listening.
async fn could_listen(listen: SocketAddr) -> std::io::Result<()> {
    let socket = match listen {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    // As the listener does: a port whose connections have just closed can be had.
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind(listen)
}

/// The panel's file, if it holds a password. One that is not there is not made.
async fn with_password(folder: &Path) -> Option<Store> {
    if !folder.join(FILE_NAME).is_file() {
        return None;
    }
    let found = async {
        let store = Store::open(folder).await?;
        let login = store.login().await.map_err(|error| error.to_string())?;
        Ok::<_, String>(login.is_some().then_some(store))
    };
    // A file that is being made now is there at the next look.
    found.await.unwrap_or_else(|why| {
        eprintln!("warning: the admin panel: {why}");
        None
    })
}

async fn password_set(folder: &Path) -> Store {
    loop {
        tokio::time::sleep(LOOK_EVERY).await;
        if let Some(store) = with_password(folder).await {
            return store;
        }
    }
}

/// What every route is given.
#[derive(Clone)]
pub(crate) struct Shared(Arc<Inner>);

struct Inner {
    store: Store,
    asks: mpsc::Sender<Ask>,
    own: Own,
    listen: SocketAddr,
    front: Front,
    desk: Desk,
    door: Mutex<()>,
    log: Option<Log>,
    folder: PathBuf,
    config: Config,
    saving: Mutex<()>,
    started_ms: i64,
}

impl Shared {
    pub(crate) fn new(
        options: &Options,
        listen: SocketAddr,
        store: Store,
        asks: mpsc::Sender<Ask>,
    ) -> Shared {
        let https = serve::needs_https(listen.ip());
        Shared(Arc::new(Inner {
            store,
            asks,
            own: Own::new(listen.ip(), https, options.origin.clone()),
            listen,
            front: options.front.clone(),
            desk: Desk::new(options.kept.clone()),
            door: Mutex::new(()),
            log: options.log.clone(),
            folder: options.folder.clone(),
            config: options.config.clone(),
            saving: Mutex::new(()),
            started_ms: wall_clock(),
        }))
    }

    /// The panel's own file.
    pub(crate) fn store(&self) -> &Store {
        &self.0.store
    }

    pub(crate) fn own(&self) -> &Own {
        &self.0.own
    }

    pub(crate) fn front(&self) -> &Front {
        &self.0.front
    }

    /// The log, if one is kept.
    pub(crate) fn log(&self) -> Option<&Log> {
        self.0.log.as_ref()
    }

    /// The threads that ask the game's own records.
    pub(crate) fn desk(&self) -> &Desk {
        &self.0.desk
    }

    /// Where the panel listens.
    pub(crate) fn listen(&self) -> SocketAddr {
        self.0.listen
    }

    /// The save folder.
    pub(crate) fn folder(&self) -> &Path {
        &self.0.folder
    }

    pub(crate) fn config(&self) -> &Config {
        &self.0.config
    }

    /// Held while the config file is changed.
    pub(crate) fn saving(&self) -> &Mutex<()> {
        &self.0.saving
    }

    /// When the panel was started, which is when the game was.
    pub(crate) fn started_ms(&self) -> i64 {
        self.0.started_ms
    }

    /// Held while a password is looked at, so that attempts made at once are counted one
    /// after the other, and while who the admin is changes.
    pub(crate) fn door(&self) -> &Mutex<()> {
        &self.0.door
    }

    /// Asks the coordinator's thread, and waits for its answer: `ask(Ask::Game)`, or
    /// `ask(|reply| Ask::Other { with, reply })`.
    pub(crate) async fn ask<T>(&self, ask: impl FnOnce(Reply<T>) -> Ask) -> Result<T, Refusal> {
        let (reply, answered) = oneshot::channel();
        let sent = self.0.asks.send(ask(reply));
        sent.map_err(|_| Refusal::stopping())?;
        answered.await.map_err(|_| Refusal::stopping())
    }

    /// Writes down what the admin did, in words that Admin access shows, such as
    /// `Kicked brakelate: "Blocking the track"`.
    pub(crate) async fn record(
        &self,
        admin: &Admin,
        action: impl AsRef<str>,
    ) -> Result<(), Refusal> {
        let address = admin.address.to_string();
        let (action, now) = (action.as_ref(), wall_clock());
        self.store().add_action(&address, action, now).await?;
        if let Some(log) = self.log() {
            log.push(Line::new(now, Level::Info, Writer::Admin, None, action));
        }
        Ok(())
    }
}
