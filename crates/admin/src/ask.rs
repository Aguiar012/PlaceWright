//! What the panel asks of the thread that holds the coordinator.

use placewright_roles::{ServerId, UserId};
use serde::Serialize;
use tokio::sync::oneshot;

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
}
