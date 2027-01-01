//! What the admin panel asks, answered on the thread that holds the coordinator. Each
//! [`Ask`] has an arm in [`Answering::answer`]; none may wait on anything, as players'
//! joins wait meanwhile.

use std::time::{Duration, Instant};

use placewright_admin::{Ask, Game, Live, Panel, Restart};
use placewright_roles::build::{self, GAME_MARK};
use placewright_roles::{Coordinator, GameId};

/// With how many seconds left players are told again that the game restarts.
const TOLD_AGAIN: [u64; 4] = [300, 60, 30, 10];

/// The panel, if there is one, and what is known of the game since it started.
pub struct Answering {
    panel: Option<Panel>,
    game: GameId,
    since: Instant,
    restart: Option<Coming>,
}

/// A restart that is coming.
struct Coming {
    at: Instant,
    /// With how many seconds left players were last told.
    told: u64,
}

impl Coming {
    fn seconds_left(&self) -> u64 {
        let left = self.at.saturating_duration_since(Instant::now());
        left.as_millis().div_ceil(1000) as u64
    }
}

impl Answering {
    pub fn new(panel: Option<Panel>, game: GameId) -> Answering {
        Answering {
            panel,
            game,
            since: Instant::now(),
            restart: None,
        }
    }

    /// Whether it is time to start the game again.
    pub fn restarts_now(&self) -> bool {
        let coming = self.restart.as_ref();
        coming.is_some_and(|coming| coming.at <= Instant::now())
    }

    /// Answers what has been asked since the last turn, and tells players of a restart that
    /// is near. `take_up` takes up what of a changed config file needs no restart.
    pub fn answer<C: Coordinator>(&mut self, coordinator: &mut C, take_up: impl Fn(&mut C, Live)) {
        let Some(panel) = &self.panel else {
            return;
        };
        let restart = &mut self.restart;
        panel.answer(|ask| match ask {
            // One who has gone asks for no answer.
            Ask::Game(reply) => {
                let servers = coordinator.servers(self.game);
                let _ = reply.send(Game {
                    state: "Running",
                    version: version(),
                    up_seconds: self.since.elapsed().as_secs(),
                    players: servers.iter().map(|server| server.players.len()).sum(),
                    servers: servers.len(),
                    restarts_in: restart.as_ref().map(Coming::seconds_left),
                });
            }
            Ask::TakeUp { live, reply } => {
                take_up(coordinator, live);
                let _ = reply.send(());
            }
            Ask::Restart { in_seconds, reply } => {
                *restart = Some(Coming {
                    at: Instant::now() + Duration::from_secs(in_seconds),
                    told: in_seconds,
                });
                let warned = in_seconds > 0 && warn_players(coordinator, in_seconds);
                let _ = reply.send(Restart {
                    restarts_in: in_seconds,
                    warned,
                });
            }
            Ask::CallOffRestart(reply) => {
                let _ = reply.send(restart.take().is_some());
            }
            _ => eprintln!("warning: the admin panel asked what this server does not know"),
        });
        if let Some(coming) = restart {
            let left = coming.seconds_left();
            let due = TOLD_AGAIN.iter().any(|at| left <= *at && *at < coming.told);
            if due {
                coming.told = left;
                warn_players(coordinator, left);
            }
        }
    }
}

/// Tells everyone who is playing that the game restarts in so many seconds. Gives whether
/// they were told.
///
/// Not built: it waits for the control line that carries an announcement to a game server.
fn warn_players(_: &mut impl Coordinator, _seconds: u64) -> bool {
    false
}

/// What is served: the build of a packaged game, or PlaceWright's own version.
fn version() -> String {
    match build::id().split_once(GAME_MARK) {
        Some((_, game)) => format!("Build {}", game.chars().take(8).collect::<String>()),
        None => format!("PlaceWright {}", env!("CARGO_PKG_VERSION")),
    }
}
