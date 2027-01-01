//! Takes the admin panel's samples: looks at the game, its machines and its game servers
//! every second, on the coordinator's thread, and makes a sample of each minute.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use placewright_admin::samples::{Figures, Minute, Now, Source, MINUTE_MS};
use placewright_roles::{GameId, HostedMachine, HostedServer, InProcessCoordinator};

const LOOK_EVERY: Duration = Duration::from_secs(1);
/// After how many looks the first minute is given as far as it has come, so that a game
/// that has just started has something to show. The whole of it takes its place.
const FIRST_LOOKS: u32 = 5;

/// What was seen of one source in a minute.
#[derive(Default)]
struct Sum {
    /// The sums of what there is a mean of, and how many were added.
    processor: (f64, u32),
    memory: (f64, u32),
    received: (f64, u32),
    sent: (f64, u32),
    steps: (f64, u32),
    players: Option<f64>,
    slowest: Option<f64>,
}

impl Sum {
    fn add(&mut self, figures: &Figures) {
        for (sum, more) in [
            (&mut self.processor, figures.processor),
            (&mut self.memory, figures.memory),
            (&mut self.received, figures.received),
            (&mut self.sent, figures.sent),
            (&mut self.steps, figures.steps),
        ] {
            if let Some(more) = more {
                *sum = (sum.0 + more, sum.1 + 1);
            }
        }
        // None is less than any.
        let most = |now: Option<f64>, more: Option<f64>| match (now, more) {
            (Some(now), Some(more)) => Some(now.max(more)),
            (now, more) => now.or(more),
        };
        self.players = most(self.players, figures.players);
        self.slowest = most(self.slowest, figures.slowest);
    }

    fn figures(&self) -> Figures {
        let mean = |(sum, count): (f64, u32)| (count > 0).then(|| sum / f64::from(count));
        Figures {
            players: self.players,
            processor: mean(self.processor),
            memory: mean(self.memory),
            received: mean(self.received),
            sent: mean(self.sent),
            steps: mean(self.steps),
            slowest: self.slowest,
        }
    }
}

/// The minute that is under way.
pub struct Sampler {
    game: GameId,
    looked: Option<Instant>,
    /// When it began, in milliseconds since 1970.
    minute: i64,
    sums: HashMap<Source, Sum>,
    /// When each server's last report came, so that each is added once.
    heard: HashMap<Source, u64>,
    looks: u32,
}

impl Sampler {
    pub fn new(game: GameId) -> Sampler {
        Sampler {
            game,
            looked: None,
            minute: 0,
            sums: HashMap::new(),
            heard: HashMap::new(),
            looks: 0,
        }
    }

    /// Looks at the game if it is time to. Gives a minute that is over, or has come as far
    /// as the first must.
    pub fn look(
        &mut self,
        coordinator: &InProcessCoordinator,
        now: Instant,
        unix_ms: i64,
    ) -> Option<Minute> {
        let due = |at: Instant| now.saturating_duration_since(at) >= LOOK_EVERY;
        if !self.looked.is_none_or(due) {
            return None;
        }
        self.looked = Some(now);
        let servers = coordinator.hosted_servers(self.game);
        let machines = coordinator.machines();
        self.add(&servers, &machines, unix_ms)
    }

    fn add(
        &mut self,
        servers: &[HostedServer],
        machines: &[HostedMachine],
        unix_ms: i64,
    ) -> Option<Minute> {
        let minute = unix_ms.div_euclid(MINUTE_MS) * MINUTE_MS;
        let over = (minute != self.minute && !self.sums.is_empty()).then(|| self.minute());
        if minute != self.minute {
            self.minute = minute;
            self.sums.clear();
        }
        self.looks = self.looks.saturating_add(1);
        for now in machines_now(machines) {
            self.sums.entry(now.source).or_default().add(&now.figures);
        }
        let there: HashSet<Source> = servers.iter().map(source_of).collect();
        self.heard.retain(|source, _| there.contains(source));
        for server in servers {
            let source = source_of(server);
            let Some(heard) = server.heard_ms else {
                continue;
            };
            if self.heard.insert(source.clone(), heard) != Some(heard) {
                let sum = self.sums.entry(source).or_default();
                sum.add(&figures_of(server));
            }
        }
        let players = servers
            .iter()
            .map(|server| server.players.len())
            .sum::<usize>();
        let game = Figures {
            players: Some(players as f64),
            ..Figures::default()
        };
        self.sums.entry(Source::Game).or_default().add(&game);
        over.or_else(|| (self.looks == FIRST_LOOKS).then(|| self.minute()))
    }

    /// The minute so far. The game's steps are those of the server that did worst.
    fn minute(&self) -> Minute {
        let mut of: Vec<_> = self
            .sums
            .iter()
            .map(|(source, sum)| (source.clone(), sum.figures()))
            .collect();
        let servers = of
            .iter()
            .filter(|(source, _)| matches!(source, Source::Server { .. }));
        let servers: Vec<Figures> = servers.map(|(_, figures)| *figures).collect();
        let steps = servers.iter().filter_map(|f| f.steps).reduce(f64::min);
        let slowest = servers.iter().filter_map(|f| f.slowest).reduce(f64::max);
        for (source, figures) in &mut of {
            if *source == Source::Game {
                (figures.steps, figures.slowest) = (steps, slowest);
            }
        }
        Minute {
            ms: self.minute,
            of,
        }
    }
}

/// How each machine, and each game server after the machine it is on, is doing now.
pub fn now(coordinator: &InProcessCoordinator, game: GameId) -> Vec<Now> {
    let servers = coordinator.hosted_servers(game);
    let machines = coordinator.machines();
    let mut all = Vec::new();
    for (machine, now) in machines.iter().zip(machines_now(&machines)) {
        all.push(now);
        let on = servers
            .iter()
            .filter(|server| server.agent == machine.agent);
        all.extend(on.map(|server| Now {
            source: source_of(server),
            figures: figures_of(server),
            memory_total: None,
            disk_free: None,
        }));
    }
    all
}

fn source_of(server: &HostedServer) -> Source {
    Source::Server {
        number: server.record.server.0,
        started_ms: server.started_ms as i64,
    }
}

fn figures_of(server: &HostedServer) -> Figures {
    let Some(load) = &server.load else {
        return Figures::default();
    };
    Figures {
        players: Some(server.players.len() as f64),
        processor: Some(f64::from(load.processor)),
        memory: (load.memory > 0).then_some(load.memory as f64),
        received: Some(load.received_per_second as f64),
        sent: Some(load.sent_per_second as f64),
        steps: Some(f64::from(load.steps_per_second)),
        slowest: Some(f64::from(load.slowest_step_ms)),
    }
}

/// Each machine by its name: its host, or else the address its agent was seen at, which it
/// has after a restart too. Of two with the same name the later has its agent's number.
fn machines_now(machines: &[HostedMachine]) -> Vec<Now> {
    let mut names = HashSet::new();
    let machines = machines.iter().map(|machine| {
        let mut name = match machine.agent {
            None => String::new(),
            Some(number) => {
                let known = machine.host.clone().or_else(|| machine.seen_at.clone());
                known.unwrap_or_else(|| format!("Agent {number}"))
            }
        };
        if let (false, Some(number)) = (names.insert(name.clone()), machine.agent) {
            name = format!("{name} (agent {number})");
        }
        let figures = machine.load.map_or_else(Figures::default, |load| Figures {
            processor: Some(f64::from(load.processor)),
            memory: Some(load.memory_used as f64),
            received: Some(load.received_per_second as f64),
            sent: Some(load.sent_per_second as f64),
            ..Figures::default()
        });
        Now {
            source: Source::Machine(name),
            figures,
            memory_total: machine.load.map(|load| load.memory_total),
            disk_free: machine
                .load
                .map(|load| load.disk_total.saturating_sub(load.disk_used)),
        }
    });
    machines.collect()
}

#[cfg(test)]
mod tests {
    use placewright_roles::{
        MachineLoad, PlaceId, ServerAddress, ServerId, ServerLoad, ServerRecord, ServerState,
    };

    use super::*;

    fn server(number: u64, heard_ms: u64, steps: f32, slowest: f32) -> HostedServer {
        HostedServer {
            record: ServerRecord {
                game: GameId(1),
                place: PlaceId(1),
                server: ServerId(number),
                address: ServerAddress(String::new()),
                players: Vec::new(),
                max_players: 10,
                draining: false,
                closing: false,
                job: String::new(),
                private_server: None,
            },
            agent: None,
            port: None,
            started_ms: 7,
            state: ServerState::Running,
            players: Vec::new(),
            load: Some(ServerLoad {
                steps_per_second: steps,
                slowest_step_ms: slowest,
                processor: 0.5,
                ..ServerLoad::default()
            }),
            heard_ms: Some(heard_ms),
        }
    }

    fn of(minute: &Minute, source: &Source) -> Figures {
        minute
            .of
            .iter()
            .find(|(known, _)| known == source)
            .unwrap()
            .1
    }

    #[test]
    fn a_minute_is_the_mean_of_its_looks_and_the_slowest_of_its_steps() {
        let mut sampler = Sampler::new(GameId(1));
        let machine = |processor| {
            vec![HostedMachine {
                load: Some(MachineLoad {
                    processor,
                    ..MachineLoad::default()
                }),
                ..HostedMachine::default()
            }]
        };
        let start = 50 * MINUTE_MS;
        let both = |heard, slowest| vec![server(1, heard, 60.0, slowest), server(2, 1, 40.0, 3.0)];
        assert!(sampler.add(&both(1, 5.0), &machine(0.2), start).is_none());
        assert!(sampler
            .add(&both(2, 30.0), &machine(0.4), start + 1_000)
            .is_none());
        // A report that was seen before counts once.
        assert!(sampler
            .add(&both(2, 30.0), &machine(0.6), start + 2_000)
            .is_none());
        let minute = sampler.add(&[], &machine(0.9), start + MINUTE_MS).unwrap();
        assert_eq!(minute.ms, start);
        let own = of(&minute, &Source::Machine(String::new()));
        assert!((own.processor.unwrap() - 0.4).abs() < 1e-6);
        let first = Source::Server {
            number: 1,
            started_ms: 7,
        };
        assert_eq!(of(&minute, &first).slowest, Some(30.0));
        let game = of(&minute, &Source::Game);
        assert_eq!(game.players, Some(0.0));
        assert_eq!((game.steps, game.slowest), (Some(40.0), Some(30.0)));
        // The next has nothing of it, and is given once early, as it is the first.
        let early = sampler.add(&[], &machine(0.9), start + MINUTE_MS + 1_000);
        assert_eq!(early.unwrap().of.len(), 2);
        assert!(sampler
            .add(&[], &machine(0.9), start + MINUTE_MS + 2_000)
            .is_none());
    }

    #[test]
    fn machines_of_one_name_are_told_apart() {
        let machine = |agent: Option<u64>, host: Option<&str>| HostedMachine {
            agent,
            host: host.map(str::to_owned),
            seen_at: Some("10.0.0.5".to_owned()),
            ..HostedMachine::default()
        };
        let all = machines_now(&[
            machine(None, None),
            machine(Some(1), Some("fra-1")),
            machine(Some(2), None),
            machine(Some(3), None),
        ]);
        let names: Vec<_> = all.into_iter().map(|now| now.source).collect();
        let named = |name: &str| Source::Machine(name.to_owned());
        assert_eq!(
            names,
            [
                named(""),
                named("fra-1"),
                named("10.0.0.5"),
                named("10.0.0.5 (agent 3)")
            ]
        );
    }
}
