//! The server admin panel: a page, behind a user name and a password, from which the
//! person who hosts a game watches it and runs it. `.claude/docs/design/admin-panel.md`
//! says what it is and how it is guarded.
//!
//! [`Panel`] serves it on a thread and a listener of its own, so nothing of it can be asked
//! for at the players' port. While the save folder holds no password nothing listens.
//!
//! # Adding to a screen
//!
//! Each screen is two files of its own, which are there already for all nine, so that
//! several may be built at once:
//!
//! - `src/screens/<name>.rs`, whose `routes` gives the screen's paths, under `/v1/admin/`.
//!   They are asked only by someone signed in from an address that is allowed: a handler
//!   takes `Admin` to know who. One that changes something is a `POST`, whose origin and
//!   kind have been checked before it runs.
//! - `web/screens/<name>.js`, which exports the screen: its `title`, the line `under` it,
//!   and `show(root, page)`. `web/lib.js` has what it is drawn with.
//!
//! A handler has these:
//!
//! - `Shared::ask` puts a question to the thread that holds the coordinator.
//! - `Shared::password_again` before what an unlocked computer must not be enough for.
//! - `Shared::record` writes down what was done. Every change does.
//! - `Query` is what was asked for after the path's `?`.
//! - `samples::players_over` is a chart of the players, and `store/samples.rs` what the other
//!   charts are made of. `web/chart.js` draws them.
//! - `Shared::desk` has the threads that ask the game's data store and its user records, and
//!   may wait for them. `screens::sales_since` adds up sales.
//! - `tasks::run` has the coordinator do something to the game, waits for what came of it and
//!   writes it down.
//! - `Shared::store` is the panel's own file. A table more is a step more in
//!   `store/mod.rs`, and what reads and writes it a file more beside it.
//! - `Refusal` is every answer but a good one: a status, and words the page shows.
//!
//! # Adding a question
//!
//! What only the coordinator knows or can do is an [`Ask`]: a variant with what it needs
//! and a [`Reply`] for its answer. `crates/server/src/commands/panel.rs` answers it, on
//! the coordinator's thread between two requests of players, so it must not wait on
//! anything. What waits keeps the [`Reply`] and answers on a later turn.

mod address;
mod ask;
mod attempts;
mod config;
mod guard;
mod json;
mod kept;
mod kick;
pub mod log;
mod own;
mod page;
mod panel;
mod password;
mod picture;
mod query;
mod refusal;
pub mod samples;
mod screens;
mod serve;
mod set;
mod sign_in;
mod store;
mod tasks;

pub use ask::{Ask, Came, Event, Game, Happened, Order, Picture, Reply, Restart};
pub use config::{put_back, Check, Config, ConfigFile, Live, OnMachine, PutBack, Restarted};
pub use kept::{Kept, Opens};
pub use own::own_origin;
pub use panel::{Front, Options, Panel};
pub use set::{allow_any_address, name_now, set_password};

/// The time now, in milliseconds since 1970.
fn wall_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}
