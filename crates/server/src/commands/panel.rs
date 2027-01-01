//! What the admin panel asks, answered on the thread that holds the coordinator. Each
//! [`Ask`] has an arm in [`Answering::answer`]; none may wait on anything, as players'
//! joins wait meanwhile.

use std::collections::HashMap;
use std::time::Instant;

use placewright_admin::{Ask, Game, Order, Panel, Reply};
use placewright_roles::build::{self, GAME_MARK};
use placewright_roles::{Coordinator, GameId, InProcessCoordinator, PlaceId, TaskId, TaskOutcome};
use placewright_server::hearing::Hearing;

use crate::commands::pack::Places;
use crate::commands::panel_seen::Seen;

/// The panel, if there is one, and what is known of the game since it started.
pub struct Answering {
    panel: Option<Panel>,
    game: GameId,
    places: Vec<PlaceId>,
    since: Instant,
    seen: Seen,
    /// Where the outcome of each task is told.
    tasks: HashMap<TaskId, Reply<TaskOutcome>>,
}

impl Answering {
    pub fn new(panel: Option<Panel>, places: &Places, seen: Seen) -> Answering {
        Answering {
            panel,
            game: places.game,
            places: places.all.iter().map(|(place, _)| *place).collect(),
            since: Instant::now(),
            seen,
            tasks: HashMap::new(),
        }
    }

    /// Answers what has been asked since the last turn, and tells what came of what was done.
    pub fn answer(&mut self, coordinator: &mut Hearing<InProcessCoordinator>) {
        let game = self.game;
        self.seen.look(coordinator.inner(), game);
        let Some(panel) = &self.panel else {
            return;
        };
        let (seen, tasks) = (&self.seen, &mut self.tasks);
        panel.answer(|ask| match ask {
            // One who has gone asks for no answer.
            Ask::Game(reply) => {
                let servers = coordinator.servers(game);
                let _ = reply.send(Game {
                    state: "Running",
                    version: version(),
                    up_seconds: self.since.elapsed().as_secs(),
                    players: servers.iter().map(|server| server.players.len()).sum(),
                    servers: servers.len(),
                });
            }
            Ask::Picture(reply) => {
                let picture = seen.picture(coordinator.inner(), game, self.places.clone());
                let _ = reply.send(picture);
            }
            Ask::Order { order, reply } => {
                tasks.insert(begin(coordinator.inner(), game, order), reply);
            }
            Ask::Playing { users, reply } => {
                let servers = coordinator.servers(game);
                let here = servers.iter().flat_map(|server| {
                    let players = server.players.iter().copied();
                    players.map(|user| (user, server.server))
                });
                let _ = reply.send(here.filter(|(user, _)| users.contains(user)).collect());
            }
            _ => eprintln!("warning: the admin panel asked what this server does not know"),
        });
        for outcome in coordinator.inner().outcomes() {
            if let Some(reply) = tasks.remove(&outcome.task) {
                let _ = reply.send(outcome);
            }
        }
    }
}

/// Has the coordinator begin what the host wants done.
fn begin(coordinator: &mut InProcessCoordinator, game: GameId, order: Order) -> TaskId {
    match order {
        Order::Kick { user, message } => coordinator.kick(game, user, &message),
        Order::Announce { text } => coordinator.announce(game, None, &text),
        Order::Drain { server } => coordinator.drain(game, server),
        Order::Stop { server, message } => coordinator.stop_server(game, server, &message),
        Order::Start { place } => coordinator.start_server_of(game, place),
    }
}

/// What is served: the build of a packaged game, or PlaceWright's own version.
fn version() -> String {
    match build::id().split_once(GAME_MARK) {
        Some((_, game)) => format!("Build {}", game.chars().take(8).collect::<String>()),
        None => format!("PlaceWright {}", env!("CARGO_PKG_VERSION")),
    }
}
