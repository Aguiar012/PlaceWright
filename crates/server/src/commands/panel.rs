//! What the admin panel asks, answered on the thread that holds the coordinator. Each
//! [`Ask`] has an arm in [`Answering::answer`]; none may wait on anything, as players'
//! joins wait meanwhile.

use std::time::Instant;

use placewright_admin::{Ask, Game, Panel};
use placewright_roles::build::{self, GAME_MARK};
use placewright_roles::{Coordinator, GameId};

/// The panel, if there is one, and what is known of the game since it started.
pub struct Answering {
    panel: Option<Panel>,
    game: GameId,
    since: Instant,
}

impl Answering {
    pub fn new(panel: Option<Panel>, game: GameId) -> Answering {
        Answering {
            panel,
            game,
            since: Instant::now(),
        }
    }

    /// Answers what has been asked since the last turn.
    pub fn answer(&self, coordinator: &mut impl Coordinator) {
        let Some(panel) = &self.panel else {
            return;
        };
        panel.answer(|ask| match ask {
            Ask::Game(reply) => {
                let servers = coordinator.servers(self.game);
                // One who has gone asks for no answer.
                let _ = reply.send(Game {
                    state: "Running",
                    version: version(),
                    up_seconds: self.since.elapsed().as_secs(),
                    players: servers.iter().map(|server| server.players.len()).sum(),
                    servers: servers.len(),
                });
            }
            Ask::Playing { users, reply } => {
                let servers = coordinator.servers(self.game);
                let here = servers.iter().flat_map(|server| {
                    let players = server.players.iter().copied();
                    players.map(|user| (user, server.server))
                });
                let _ = reply.send(here.filter(|(user, _)| users.contains(user)).collect());
            }
            _ => eprintln!("warning: the admin panel asked what this server does not know"),
        });
    }
}

/// What is served: the build of a packaged game, or PlaceWright's own version.
fn version() -> String {
    match build::id().split_once(GAME_MARK) {
        Some((_, game)) => format!("Build {}", game.chars().take(8).collect::<String>()),
        None => format!("PlaceWright {}", env!("CARGO_PKG_VERSION")),
    }
}
