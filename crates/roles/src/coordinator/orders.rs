//! What whoever hosts a game has a game server do, and what game servers and machines
//! tell of how they are doing.

use crate::UserId;

/// The most characters of the words an order shows players. Even in the longest UTF-8 they
/// fit in the reason a connection is closed with.
pub const LONGEST_WORDS: usize = 250;

/// The most users a server is told still hold a seat as it starts to drain: more than any
/// server takes.
pub const MOST_SEATED: usize = 10_000;

/// Something the coordinator has a game server do for whoever hosts the game. The server
/// answers under the order's number: [`ServerNotice::Done`](crate::ServerNotice).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerOrder {
    /// Disconnect a user, as `Player:Kick` does, with a message for the player. An empty
    /// one is the engine's own words.
    Kick { user: UserId, message: String },
    /// Show every player an announcement.
    Announce { text: String },
    /// Let in nobody more but those who hold a seat already and are on their way.
    Drain { seated: Vec<UserId> },
    /// The server is about to be asked to stop: what its players are told then.
    Close { message: String },
}

/// How a game server is doing, as it says every two seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerLoad {
    /// Simulation steps a second since the last report.
    pub steps_per_second: f32,
    /// How long the slowest of them took, in milliseconds.
    pub slowest_step_ms: f32,
    /// The bytes of memory its process holds; 0 where that cannot be told.
    pub memory: u64,
    /// The share of all its machine's processors that its process uses, from 0 to 1.
    pub processor: f32,
    /// Bytes a second to and from its players, over the network.
    pub received_per_second: u64,
    pub sent_per_second: u64,
    pub players: Vec<PlayerLoad>,
}

/// A player in a server's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerLoad {
    pub user: UserId,
    /// How long a message takes to the player and back, once that is measured.
    pub ping_ms: Option<u32>,
    /// How long ago the player was let in.
    pub seconds_in: u64,
    /// Whether the player comes by WebSocket, carried by the coordinator, and not over
    /// QUIC.
    pub relayed: bool,
}

/// How busy a machine is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MachineLoad {
    /// The share of all its processors that is in use, from 0 to 1.
    pub processor: f32,
    /// Bytes of memory.
    pub memory_used: u64,
    pub memory_total: u64,
    /// Bytes a second over its network, the loopback left out.
    pub received_per_second: u64,
    pub sent_per_second: u64,
    /// Bytes of the disk that the game's save folder is on.
    pub disk_used: u64,
    pub disk_total: u64,
}
