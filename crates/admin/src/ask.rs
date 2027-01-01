//! What the panel asks of the thread that holds the coordinator.

use placewright_roles::{
    Crash, HostedMachine, HostedServer, PlaceId, ServerId, TaskOutcome, UserId, UserRecord,
};
use serde::Serialize;
use tokio::sync::oneshot;

use crate::config::Live;
use crate::samples::Now;

/// Where an answer goes. One that is dropped tells the page that the game is stopping.
pub type Reply<T> = oneshot::Sender<T>;

/// A question for the coordinator's thread, with where its answer goes.
#[non_exhaustive]
pub enum Ask {
    /// How the game is doing, for the heading of every screen.
    Game(Reply<Game>),
    /// How each machine, and each game server after the machine it is on, is doing.
    Performance(Reply<Vec<Now>>),
    /// All there is to see of the game now.
    Picture(Reply<Picture>),
    /// Does something to the game. The answer comes once it is known what became of it.
    Order {
        order: Order,
        reply: Reply<TaskOutcome>,
    },
    /// Takes up what of a changed config file needs no restart.
    TakeUp { live: Live, reply: Reply<()> },
    /// Starts the game again in so many seconds, in place of any restart that was coming.
    Restart {
        in_seconds: u64,
        reply: Reply<Restart>,
    },
    /// Calls off the restart that is coming. Answers whether one was.
    CallOffRestart(Reply<bool>),
    /// Which of these users play now, and on which game server.
    Playing {
        users: Vec<UserId>,
        reply: Reply<Vec<(UserId, ServerId)>>,
    },
}

/// How the game is doing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Game {
    /// In a word or two, such as `Running`.
    pub state: &'static str,
    /// The version of what is served, as the page shows it.
    pub version: String,
    /// How long the coordinator has run, in seconds.
    pub up_seconds: u64,
    pub players: usize,
    pub servers: usize,
    /// In how many seconds the game restarts, if it is to.
    pub restarts_in: Option<u64>,
}

/// A restart that is coming.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Restart {
    pub restarts_in: u64,
    /// How many players were playing and are told of it.
    pub told: usize,
}

/// Something the host has done to the game. The coordinator's own limits end each, done or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Disconnects a player, who reads the message.
    Kick { user: UserId, message: String },
    /// Shows words to everyone who plays.
    Announce { text: String },
    /// Lets nobody more into a server, and stops it once it is empty.
    Drain { server: ServerId },
    /// Stops a server, whose players read the message.
    Stop { server: ServerId, message: String },
    /// Starts a server of a place.
    Start { place: PlaceId },
}

/// The game as it is now.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    /// The clock that the times below are of, in milliseconds since 1970.
    pub now_ms: u64,
    pub places: Vec<PlaceId>,
    pub servers: Vec<HostedServer>,
    /// The coordinator's own first.
    pub machines: Vec<HostedMachine>,
    /// Whether the coordinator's own machine runs game servers.
    pub hosts_here: bool,
    /// How the last players came to each machine.
    pub came: Vec<Came>,
    /// The oldest first, as is what happened.
    pub crashes: Vec<Crash>,
    pub events: Vec<Event>,
}

/// How the last players to come to a machine did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Came {
    /// The machine's agent; `None` for the coordinator's own.
    pub agent: Option<u64>,
    /// How many players are counted, and how many of them came by WebSocket.
    pub of: usize,
    pub by_websocket: usize,
    /// Whether that is so many that QUIC does not get through, and the host is to be told.
    pub warns: bool,
}

/// Something that happened in the game, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub at_ms: u64,
    pub what: Happened,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    Joined {
        user: UserRecord,
        server: ServerId,
    },
    /// A server was started, on an agent's machine or on the coordinator's own.
    Started {
        server: ServerId,
        place: PlaceId,
        agent: Option<u64>,
    },
    Ended {
        server: ServerId,
        place: PlaceId,
    },
}
