//! What the admin panel asks, answered on the thread that holds the coordinator. Each
//! [`Ask`] has an arm in [`Answering::answer`]; none may wait on anything, as players'
//! joins wait meanwhile.

use std::time::Instant;

use placewright_admin::{Ask, Game, Panel};
use placewright_roles::build::{self, GAME_MARK};
use placewright_roles::{Coordinator, GameId, InProcessCoordinator};
use placewright_server::hearing::Hearing;
use placewright_ticket::unix_ms;

use crate::commands::samples::{self, Sampler};

/// The panel, if there is one, and what is known of the game since it started.
pub struct Answering {
    panel: Option<Panel>,
    game: GameId,
    since: Instant,
    sampler: Sampler,
}

impl Answering {
    pub fn new(panel: Option<Panel>, game: GameId) -> Answering {
        Answering {
            panel,
            game,
            since: Instant::now(),
            sampler: Sampler::new(game),
        }
    }

    /// Answers what has been asked since the last turn, and takes the samples.
    pub fn answer(&mut self, coordinator: &mut Hearing<InProcessCoordinator>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let sampler = &mut self.sampler;
        if let Some(minute) = sampler.look(coordinator.inner(), Instant::now(), unix_ms() as i64) {
            panel.sample(minute);
        }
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
            Ask::Performance(reply) => {
                let _ = reply.send(samples::now(coordinator.inner(), self.game));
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
