//! What the admin panel asks, answered on the thread that holds the coordinator. Each
//! [`Ask`] has an arm in [`Answering::answer`]; none may wait on anything, as players'
//! joins wait meanwhile.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use placewright_admin::{Ask, Game, Live, Order, Panel, Reply, Restart};
use placewright_roles::build::{self, GAME_MARK};
use placewright_roles::{Coordinator, GameId, InProcessCoordinator, PlaceId, TaskId, TaskOutcome};
use placewright_server::hearing::Hearing;
use placewright_ticket::unix_ms;

use crate::commands::pack::Places;
use crate::commands::panel_seen::Seen;
use crate::commands::samples::{self, Sampler};

/// With how many seconds left players are told again that the game restarts.
const TOLD_AGAIN: [u64; 4] = [300, 60, 30, 10];

/// The panel, if there is one, and what is known of the game since it started.
pub struct Answering {
    panel: Option<Panel>,
    game: GameId,
    places: Vec<PlaceId>,
    since: Instant,
    sampler: Sampler,
    seen: Seen,
    /// Where the outcome of each task is told.
    tasks: HashMap<TaskId, Reply<TaskOutcome>>,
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
    pub fn new(panel: Option<Panel>, places: &Places, seen: Seen) -> Answering {
        Answering {
            panel,
            game: places.game,
            places: places.all.iter().map(|(place, _)| *place).collect(),
            since: Instant::now(),
            seen,
            tasks: HashMap::new(),
            restart: None,
            sampler: Sampler::new(places.game),
        }
    }

    /// Whether it is time to start the game again.
    pub fn restarts_now(&self) -> bool {
        let coming = self.restart.as_ref();
        coming.is_some_and(|coming| coming.at <= Instant::now())
    }

    /// Answers what has been asked since the last turn, takes the samples, tells what came of
    /// what was done, and tells players of a restart that is near. `take_up` takes up what of a
    /// changed config file needs no restart.
    pub fn answer(
        &mut self,
        coordinator: &mut Hearing<InProcessCoordinator>,
        take_up: impl Fn(&mut InProcessCoordinator, Live),
    ) {
        let game = self.game;
        self.seen.look(coordinator.inner(), game);
        let Some(panel) = &self.panel else {
            return;
        };
        let sampler = &mut self.sampler;
        if let Some(minute) = sampler.look(coordinator.inner(), Instant::now(), unix_ms() as i64) {
            panel.sample(minute);
        }
        let (seen, tasks) = (&self.seen, &mut self.tasks);
        let restart = &mut self.restart;
        // Nobody waits for what comes of it.
        let tell = |coordinator: &mut Hearing<InProcessCoordinator>, text: &str| {
            coordinator.inner().announce(game, None, text);
        };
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
                    restarts_in: restart.as_ref().map(Coming::seconds_left),
                });
            }
            Ask::Performance(reply) => {
                let _ = reply.send(samples::now(coordinator.inner(), game));
            }
            Ask::Picture(reply) => {
                let picture = seen.picture(coordinator.inner(), game, self.places.clone());
                let _ = reply.send(picture);
            }
            Ask::Order { order, reply } => {
                tasks.insert(begin(coordinator.inner(), game, order), reply);
            }
            Ask::TakeUp { live, reply } => {
                take_up(coordinator.inner(), live);
                let _ = reply.send(());
            }
            Ask::Restart { in_seconds, reply } => {
                *restart = Some(Coming {
                    at: Instant::now() + Duration::from_secs(in_seconds),
                    told: in_seconds,
                });
                let mut told = 0;
                if in_seconds > 0 {
                    let servers = coordinator.servers(game);
                    told = servers.iter().map(|server| server.players.len()).sum();
                    tell(coordinator, &restarts_in(in_seconds));
                }
                let _ = reply.send(Restart {
                    restarts_in: in_seconds,
                    told,
                });
            }
            Ask::CallOffRestart(reply) => {
                let was = restart.take().is_some();
                if was {
                    tell(coordinator, "The game does not restart after all.");
                }
                let _ = reply.send(was);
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
        if let Some(coming) = restart {
            let left = coming.seconds_left();
            let due = TOLD_AGAIN.iter().any(|at| left <= *at && *at < coming.told);
            if due {
                coming.told = left;
                tell(coordinator, &restarts_in(left));
            }
        }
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

/// What players are told of a restart that comes in so many seconds.
fn restarts_in(seconds: u64) -> String {
    let (count, unit) = match seconds {
        120.. => (seconds.div_ceil(60), "minute"),
        60 => (1, "minute"),
        _ => (seconds, "second"),
    };
    let many = if count == 1 { "" } else { "s" };
    format!("The game restarts in {count} {unit}{many}.")
}

/// What is served: the build of a packaged game, or PlaceWright's own version.
fn version() -> String {
    match build::id().split_once(GAME_MARK) {
        Some((_, game)) => format!("Build {}", game.chars().take(8).collect::<String>()),
        None => format!("PlaceWright {}", env!("CARGO_PKG_VERSION")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_are_told_in_minutes_and_then_in_seconds() {
        let told = [900, 299, 90, 60, 30, 1].map(restarts_in);
        let times = told.iter().map(|text| {
            let text = text.strip_prefix("The game restarts in ").unwrap();
            text.strip_suffix('.').unwrap()
        });
        let times: Vec<&str> = times.collect();
        let wanted = [
            "15 minutes",
            "5 minutes",
            "90 seconds",
            "1 minute",
            "30 seconds",
            "1 second",
        ];
        assert_eq!(times, wanted);
    }
}
