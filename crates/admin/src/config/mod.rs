//! The config file, `server.toml`, as the panel shows and changes it: what may be changed
//! from it, one field changed with the rest of the file left as it is, and the file written
//! where its folder may not be. Whether a file would do is asked of the program, which reads
//! it as it does at a start.

mod edit;
mod fields;
mod file;

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Map, Value};

pub(crate) use edit::{edited, given, read, says, waiting, Document};
pub(crate) use fields::{field, Field, Group, Kind, GROUPS};
pub(crate) use file::{cannot_write, replace, revision};
pub use file::{put_back, PutBack};

/// Reads a config file's text as a start does, and gives what of it is taken up at once.
pub type Check = Arc<dyn Fn(&str) -> Result<Live, String> + Send + Sync>;

/// The config the game runs with.
#[derive(Clone)]
pub struct Config {
    /// Its file; `None` if the program was started without one.
    pub file: Option<ConfigFile>,
    /// The fields that flags gave, which win over the file's.
    pub flags: Vec<String>,
    /// Whether this is the coordinator alone, whose game servers are on other machines.
    pub coordinator_alone: bool,
    /// What each field that may be changed is now, by its name.
    pub running: Map<String, Value>,
    /// What each of them is without a line of its own, where that is known.
    pub defaults: Map<String, Value>,
    /// What is changed on this machine alone.
    pub machine: Vec<OnMachine>,
    pub check: Check,
    /// How the start went, if the panel asked for it.
    pub restarted: Option<Restarted>,
}

/// The config file, and its text when the game was started.
#[derive(Clone)]
pub struct ConfigFile {
    pub path: PathBuf,
    pub text: String,
}

/// A setting that the panel shows and does not change.
#[derive(Clone, Debug, Serialize)]
pub struct OnMachine {
    pub name: &'static str,
    /// What it is in words, which never hold a secret.
    pub value: String,
    pub why: &'static str,
}

/// What of a config file a game that runs takes up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// The most players a game server started from now on takes, of every place.
    pub max_players: Option<usize>,
    pub no_quic_warning: bool,
}

/// How a restart went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Restarted {
    /// Why the game could not start with the file there was, so that it started with the one
    /// before; `None` if it did start with it.
    pub failed: Option<String>,
}
