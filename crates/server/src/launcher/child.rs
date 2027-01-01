//! A game server in a child process, as a launcher holds it: this executable's
//! `place` command, started with `--launched`, which speaks the [`control`] lines.

use std::io::{BufRead, BufReader, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use placewright_admin::log::Writer;
use placewright_roles::{
    hex, GameId, LaunchError, Ready, RunningServer, ServerAddress, ServerId, ServerNotice,
    ServerOrder, ServerReply, ServerSpec,
};
use placewright_server::host::CLOSING_TIME;
use placewright_server::lock;

use crate::commands::log::{Reading, Tap};
use crate::launcher::control::{self, Said};
use crate::launcher::marked;
use crate::launcher::ports::{self, Attempt, OnPort, SharedPool};

/// How long a new server has to say where it listens: it loads its place first.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a server asked to stop is given before it is killed: what its scripts may
/// take at the close, and as long again as it needs to put its data away.
const STOP_TIMEOUT: Duration = CLOSING_TIME.saturating_add(Duration::from_secs(10));
/// How long the last words of a server that has ended are waited for.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// What every server a launcher starts shares.
#[derive(Clone)]
pub struct ChildSetup {
    /// The server executable.
    pub program: PathBuf,
    pub place: String,
    /// The game's save folder.
    pub save: PathBuf,
    /// The IP address a server listens on, as written before a port.
    pub bind: String,
    /// The host clients reach the servers by, if not the address bound.
    pub host: Option<String>,
    pub server_scripts: Vec<String>,
    /// The data store's URL, handed on in the environment, not the command line.
    pub data_url: Option<String>,
    /// The Redis server's URL, for the memory store and messaging, handed on the
    /// same way.
    pub redis_url: Option<String>,
    /// The file of how players pay, handed on the same way.
    pub payments: Option<String>,
    /// What the servers' scripts may reach outside the game, handed on the same way.
    pub outside: placewright_web::Settings,
    /// Keeps what the servers write to standard error. Without it that is this process's.
    pub tap: Option<Tap>,
}

/// [`start`] or [`begin`].
pub type Start =
    fn(&ChildSetup, &ServerSpec, u16, mpsc::Sender<ServerNotice>) -> Result<ChildServer, Attempt>;

/// How a launcher starts its servers with `start`, each on a port of the pool if there is
/// one, at `bind`.
pub fn starter(
    setup: ChildSetup,
    bind: IpAddr,
    pool: Option<SharedPool>,
    notices: mpsc::Sender<ServerNotice>,
    start: Start,
) -> impl FnMut(&ServerSpec) -> Result<Box<dyn RunningServer>, LaunchError> {
    move |spec| {
        let Some(pool) = &pool else {
            let server = start(&setup, spec, 0, notices.clone())
                .map_err(|attempt| LaunchError::Failed(attempt.why()))?;
            return Ok(Box::new(server));
        };
        let (server, lease) = ports::start_on_a_port(pool, Instant::now, |port| {
            ports::probe(bind, port)?;
            start(&setup, spec, port, notices.clone())
        })?;
        Ok(Box::new(OnPort::new(Box::new(server), lease)))
    }
}

/// A game server running as a child process.
pub struct ChildServer {
    server: ServerId,
    /// Where clients reach it now: the reader of its output changes it when the
    /// server says it has moved.
    address: Arc<Mutex<ServerAddress>>,
    child: Child,
    input: Option<ChildStdin>,
    /// Told when it first says where it listens, or that its port is taken.
    first: mpsc::Receiver<Result<(), String>>,
    started: Instant,
    /// How it ended, once it has been seen to.
    ended: Option<Result<(), String>>,
    /// The reader of its standard error, where that is kept.
    words: Option<Reading>,
}

/// Starts a game server as [`begin`] does, and waits until it says where it listens. A
/// server that finds the port held by another program is [`Attempt::Taken`].
pub fn start(
    setup: &ChildSetup,
    spec: &ServerSpec,
    port: u16,
    notices: mpsc::Sender<ServerNotice>,
) -> Result<ChildServer, Attempt> {
    let mut running = begin(setup, spec, port, notices)?;
    match running.wait(START_TIMEOUT) {
        Ready::Yes => Ok(running),
        Ready::NotYet => Err(Attempt::Failed(running.late())),
        Ready::Again(why) => Err(Attempt::Taken(why)),
        Ready::No(why) => Err(Attempt::Failed(why)),
    }
}

/// Starts a game server for `spec` on `port` of the setup's address, 0 for one the
/// system chooses, and waits for nothing: the server says when it can be reached. Its word
/// for the coordinator is put on `notices`.
pub fn begin(
    setup: &ChildSetup,
    spec: &ServerSpec,
    port: u16,
    notices: mpsc::Sender<ServerNotice>,
) -> Result<ChildServer, Attempt> {
    let listen = format!("{}:{port}", setup.bind);
    let mut command = Command::new(&setup.program);
    command
        .arg("place")
        .arg(&setup.place)
        .arg("--launched")
        .args(["--listen", &listen])
        .args(["--ticket-key", &hex::encode(&spec.ticket_key.0)])
        .args(["--game-id", &spec.game.to_string()])
        .args(["--place-id", &spec.place.to_string()])
        .args(["--server-id", &spec.server.to_string()])
        .args(["--max-players", &spec.max_players.to_string()])
        .args(["--job-id", &spec.job])
        .arg("--save")
        .arg(&setup.save);
    if let Some(id) = &spec.private_server {
        command.args(["--private-server-id", id]);
    }
    if let Some(url) = &setup.data_url {
        command.env(crate::commands::place::DATA_URL_VAR, url);
    }
    if let Some(url) = &setup.redis_url {
        command.env(crate::commands::place::REDIS_URL_VAR, url);
    }
    if let Some(file) = &setup.payments {
        command.env(crate::commands::place::PAYMENTS_VAR, file);
    }
    command.envs(setup.outside.variables());
    if let Some(host) = &setup.host {
        command.args(["--host", host]);
    }
    for script in &setup.server_scripts {
        command.args(["--server-script", script]);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if setup.tap.is_some() {
        command.arg(marked::FLAG).stderr(Stdio::piped());
    }
    // The server is stopped by its launcher alone: a Ctrl+C at the console is the
    // launcher's to hear, and it stops its servers in turn.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| {
        Attempt::Failed(format!(
            "cannot start `{}`: {error}",
            setup.program.display()
        ))
    })?;
    let input = child.stdin.take();
    let output = child
        .stdout
        .take()
        .ok_or_else(|| Attempt::Failed("the server has no output to read".to_owned()))?;
    let (said_address, address) = mpsc::channel();
    let server = spec.server;
    let current = Arc::new(Mutex::new(ServerAddress(String::new())));
    let heard = Heard {
        first: said_address,
        current: current.clone(),
        notices,
        game: spec.game,
        server,
    };
    std::thread::Builder::new()
        .name(format!("game server {server} output"))
        .spawn(move || read(output, heard))
        .map_err(|error| {
            Attempt::Failed(format!("cannot start a thread to read the server: {error}"))
        })?;
    let words = match (&setup.tap, child.stderr.take()) {
        (Some(tap), Some(from)) => {
            let reading = tap.read(Writer::Server(server.0), from);
            Some(reading.map_err(|error| {
                Attempt::Failed(format!("cannot start a thread to read the server: {error}"))
            })?)
        }
        _ => None,
    };

    Ok(ChildServer {
        server,
        address: current,
        child,
        input,
        first: address,
        started: Instant::now(),
        ended: None,
        words,
    })
}

impl ChildServer {
    /// Waits that long for the server to say where it listens.
    fn wait(&mut self, long: Duration) -> Ready {
        let taken = match self.first.recv_timeout(long) {
            Err(mpsc::RecvTimeoutError::Timeout) => return Ready::NotYet,
            Ok(Ok(())) | Err(mpsc::RecvTimeoutError::Disconnected) => None,
            Ok(Err(taken)) => Some(taken),
        };
        let server = self.server;
        if !self.address().0.is_empty() {
            eprintln!(
                "placewright-server: started game server {server} (process {}) at `{}`",
                self.child.id(),
                self.address()
            );
            return Ready::Yes;
        }
        // It could not listen, or its output ended: it has exited, or is about to.
        drop(self.input.take());
        let why = match self.child.wait() {
            Ok(status) => format!("it exited with {status}"),
            Err(error) => error.to_string(),
        };
        self.ended = Some(Err(why.clone()));
        match taken {
            Some(address) => Ready::Again(format!("game server {server} found `{address}` taken")),
            None => Ready::No(format!("game server {server} did not start: {why}")),
        }
    }

    /// The words for a server that did not say where it listens in time.
    fn late(&self) -> String {
        format!(
            "game server {} did not start: it said nothing in {} seconds",
            self.server,
            self.started.elapsed().as_secs()
        )
    }

    /// Writes the server a line, and says whether it could.
    fn write(&mut self, line: &str) -> bool {
        let Some(input) = &mut self.input else {
            return false;
        };
        writeln!(input, "{line}")
            .and_then(|()| input.flush())
            .is_ok()
    }
}

/// Where what a server says goes.
struct Heard {
    /// Told when it first says where it is, which `start` waits for, or that the
    /// address it was given is taken.
    first: mpsc::Sender<Result<(), String>>,
    /// Its address now, changed by each later one.
    current: Arc<Mutex<ServerAddress>>,
    notices: mpsc::Sender<ServerNotice>,
    game: GameId,
    server: ServerId,
}

/// Reads what a server says until its output ends.
fn read(output: std::process::ChildStdout, heard: Heard) {
    let (game, server) = (heard.game, heard.server);
    let mut addressed = false;
    for line in BufReader::new(output).lines() {
        let Ok(line) = line else {
            return;
        };
        match control::parse(&line) {
            Some(Said::Address(address)) if !addressed => {
                addressed = true;
                *lock(&heard.current) = ServerAddress(address);
                let _ = heard.first.send(Ok(()));
            }
            Some(Said::Address(address)) => {
                eprintln!("placewright-server: game server {server} is now at `{address}`");
                *lock(&heard.current) = ServerAddress(address);
            }
            Some(Said::Taken(address)) => {
                let _ = heard.first.send(Err(address));
            }
            Some(Said::Notice(notice)) => {
                // A coordinator that is gone has nobody left to tell.
                let _ = heard.notices.send(notice);
            }
            Some(Said::Done(number, done)) => {
                let _ = heard.notices.send(ServerNotice::Done {
                    game,
                    server,
                    number,
                    done,
                });
            }
            Some(Said::Report(load)) => {
                let _ = heard
                    .notices
                    .send(ServerNotice::Load { game, server, load });
            }
            None => eprintln!("warning: game server {server} said something unknown: {line:?}"),
        }
    }
}

impl RunningServer for ChildServer {
    fn address(&self) -> ServerAddress {
        lock(&self.address).clone()
    }

    fn ready(&mut self) -> Ready {
        match self.wait(Duration::ZERO) {
            Ready::NotYet if self.started.elapsed() > START_TIMEOUT => Ready::No(self.late()),
            ready => ready,
        }
    }

    fn stop(&mut self) {
        // One that has already gone cannot hear it, and is seen to have gone.
        self.write(control::STOP);
    }

    fn order(&mut self, number: u64, order: &ServerOrder) -> bool {
        self.write(&control::order_line(number, order))
    }

    fn tell(&mut self, number: u64, reply: &ServerReply) {
        self.write(&control::answer_line(number, reply));
    }

    fn exited(&mut self) -> Option<Result<(), String>> {
        if self.ended.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                let ended = if status.success() {
                    Ok(())
                } else {
                    Err(format!("the game server's process exited with {status}"))
                };
                match &ended {
                    Ok(()) => eprintln!("placewright-server: game server {} exited", self.server),
                    Err(why) => {
                        eprintln!(
                            "placewright-server: game server {} failed: {why}",
                            self.server
                        );
                    }
                }
                self.ended = Some(ended);
            }
        }
        self.ended.clone()
    }
}

impl ChildServer {
    /// Asks the server to stop and waits for it, so that what it was writing to the
    /// game's data is written; one that does not stop in time is killed.
    fn end(&mut self) {
        if self.exited().is_some() {
            return;
        }
        self.stop();
        // Its input ends too, which a server that missed the line also takes as stop.
        drop(self.input.take());
        let asked = Instant::now();
        while asked.elapsed() < STOP_TIMEOUT {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!(
            "warning: game server {} did not stop in {} seconds, and is killed",
            self.server,
            STOP_TIMEOUT.as_secs()
        );
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ChildServer {
    fn drop(&mut self) {
        self.end();
        if let Some(words) = &self.words {
            words.wait(LAST_WORDS);
        }
    }
}
