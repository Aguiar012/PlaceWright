//! What is seen of the running game, as the screens are given it: its servers and machines by
//! the names the page shows, and what is wrong with them.

use placewright_roles::{HostedMachine, HostedServer, PlaceId, ServerState};
use serde_json::{json, Value};

use crate::ask::{Ask, Came, Picture};
use crate::panel::Shared;
use crate::refusal::Refusal;

/// A server that has said nothing for so long does not answer: it reports every 2 seconds.
const SILENT_MS: u64 = 10_000;
/// A server that has just started is given this long to report at its full pace.
const WARM_UP_MS: u64 = 15_000;
/// The steps a second a game runs at, and below how many it is slow for its players.
const SLOW_STEPS: f32 = 50.0;
/// The share of a machine's memory or disk in use from which it is running out.
const NEARLY_FULL: f64 = 0.9;
/// How long a crash is among what is wrong.
const CRASH_TOLD_MS: u64 = 60 * 60 * 1000;

/// The game as it is now, with what its places are called.
pub(crate) struct Seen {
    pub picture: Picture,
    /// The game's name.
    game: String,
}

/// Asks the coordinator's thread for the game as it is now.
pub(crate) async fn seen(panel: &Shared) -> Result<Seen, Refusal> {
    Ok(Seen {
        picture: panel.ask(Ask::Picture).await?,
        game: panel.front().name.clone(),
    })
}

impl Seen {
    /// What a place is called: a pack names none, so the only one goes by the game's name.
    pub fn place(&self, place: PlaceId) -> String {
        match self.picture.places[..] {
            [_] => self.game.clone(),
            _ => format!("Place {place}"),
        }
    }

    /// What a machine is called.
    pub fn machine(&self, agent: Option<u64>) -> String {
        let Some(number) = agent else {
            let here = self.picture.hosts_here;
            return if here { "This machine" } else { "Coordinator" }.to_owned();
        };
        let machines = self.picture.machines.iter();
        let host = { machines }.find(|machine| machine.agent == agent);
        host.and_then(|machine| machine.host.clone())
            .unwrap_or_else(|| format!("Agent {number}"))
    }

    /// What a machine is called within a sentence.
    pub fn on(&self, agent: Option<u64>) -> String {
        match (agent, self.picture.hosts_here) {
            (Some(_), _) => self.machine(agent),
            (None, true) => "this machine".to_owned(),
            (None, false) => "the coordinator's machine".to_owned(),
        }
    }

    /// The machines that run game servers.
    pub fn hosts(&self) -> impl Iterator<Item = &HostedMachine> {
        let machines = self.picture.machines.iter();
        machines.filter(|machine| machine.agent.is_some() || self.picture.hosts_here)
    }

    /// How many servers there is room for, if each machine has a limit.
    pub fn room(&self) -> Option<usize> {
        self.hosts().map(|machine| machine.most_servers).sum()
    }

    fn came(&self, agent: Option<u64>) -> Option<&Came> {
        self.picture.came.iter().find(|came| came.agent == agent)
    }

    /// How long ago a server was last heard from, or else started.
    fn silent_ms(&self, server: &HostedServer) -> u64 {
        let last = server.heard_ms.unwrap_or(server.started_ms);
        self.picture.now_ms.saturating_sub(last)
    }

    fn does_not_answer(&self, server: &HostedServer) -> bool {
        server.state == ServerState::Running && self.silent_ms(server) > SILENT_MS
    }

    /// A server's state, as the page shows it, and its mark.
    fn state(&self, server: &HostedServer) -> (&'static str, &'static str) {
        match server.state {
            ServerState::Starting => ("Starting", ""),
            ServerState::Stopping => ("Stopping", "warn"),
            _ if self.does_not_answer(server) => ("Not answering", "bad"),
            _ if server.record.draining => ("Draining", "warn"),
            _ => ("Running", "good"),
        }
    }

    pub fn servers(&self) -> Value {
        let now = self.picture.now_ms;
        let server = |server: &HostedServer| {
            let (state, mark) = self.state(server);
            let load = server.load.as_ref();
            let who = server
                .players
                .iter()
                .map(|player| json!({ "id": player.user.user.0, "name": player.user.name }));
            json!({
                "id": server.record.server.0,
                "place": self.place(server.record.place),
                "reserved": server.record.private_server.is_some(),
                "job": server.record.job,
                "machine": self.machine(server.agent),
                "port": server.port,
                "state": state,
                "mark": mark,
                "up": now.saturating_sub(server.started_ms) / 1000,
                "most": server.record.max_players,
                "steps": load.map(|load| load.steps_per_second.round()),
                "slowest": load.map(|load| (f64::from(load.slowest_step_ms) * 10.0).round() / 10.0),
                "memory": load.map(|load| load.memory).filter(|memory| *memory > 0),
                "players": who.collect::<Vec<_>>(),
            })
        };
        self.picture.servers.iter().map(server).collect()
    }

    /// The machines: those that run game servers, or with the coordinator's too.
    pub fn machines(&self, all: bool) -> Value {
        let machine = |machine: &HostedMachine| {
            let load = machine.load.map(|load| {
                json!({
                    "processor": load.processor,
                    "memory": [load.memory_used, load.memory_total],
                    "disk": [load.disk_used, load.disk_total],
                })
            });
            let came = self.came(machine.agent).map(|came| {
                json!({ "of": came.of, "websocket": came.by_websocket, "warns": came.warns })
            });
            json!({
                "name": self.machine(machine.agent),
                "servers": machine.servers,
                "most": machine.most_servers,
                "ports": machine.ports,
                "at": machine.seen_at,
                "heard": machine.unheard_ms.map(|ago| ago / 1000),
                "load": load,
                "came": came,
                "advice": self.came(machine.agent).filter(|came| came.warns).map(|_| advice(machine)),
            })
        };
        let of = |one: &&HostedMachine| all || one.agent.is_some() || self.picture.hosts_here;
        self.picture
            .machines
            .iter()
            .filter(of)
            .map(machine)
            .collect()
    }

    /// What is wrong, the worst first: each with a title, more words, its mark, and the screen
    /// that has more of it.
    pub fn wrong(&self) -> Vec<Value> {
        let mut bad = Vec::new();
        let mut warn = Vec::new();
        let wrong = |mark: &str, title: String, words: String, go: &str| json!({ "mark": mark, "title": title, "words": words, "go": go });
        let now = self.picture.now_ms;
        let recent = self.picture.crashes.iter().rev();
        let recent: Vec<_> = { recent }
            .filter(|crash| now.saturating_sub(crash.at_ms) < CRASH_TOLD_MS)
            .collect();
        if let Some(last) = recent.first() {
            let machine = self.on(last.agent);
            let title = match recent.len() {
                1 => format!("Game server {} crashed on {machine}.", last.server),
                n => format!("{n} game servers crashed in the last hour."),
            };
            let words = match recent.len() {
                1 => crate::tasks::sentence(&last.why),
                _ => format!("The last was {} on {machine}: {}", last.server, last.why),
            };
            bad.push(wrong("bad", title, words, "log"));
        }
        for server in &self.picture.servers {
            let id = server.record.server;
            let go = format!("servers/{id}");
            let machine = self.on(server.agent);
            if self.does_not_answer(server) {
                let silent = self.silent_ms(server) / 1000;
                let title = format!("Game server {id} does not answer.");
                let words = format!("Nothing was heard from it on {machine} for {silent} seconds.");
                bad.push(wrong("bad", title, words, &go));
                continue;
            }
            let warm = now.saturating_sub(server.started_ms) > WARM_UP_MS;
            if let Some(load) = server.load.as_ref().filter(|_| warm) {
                if server.state == ServerState::Running && load.steps_per_second < SLOW_STEPS {
                    let title = format!("Game server {id} is slow.");
                    let words = format!(
                        "It runs {:.0} steps a second of 60, and its slowest took {:.0} ms.",
                        load.steps_per_second, load.slowest_step_ms
                    );
                    warn.push(wrong("warn", title, words, &go));
                }
            }
        }
        for machine in &self.picture.machines {
            let name = self.machine(machine.agent);
            if let Some(load) = machine.load {
                for (what, used, total) in [
                    ("memory", load.memory_used, load.memory_total),
                    ("disk space", load.disk_used, load.disk_total),
                ] {
                    if total > 0 && used as f64 / total as f64 >= NEARLY_FULL {
                        let title = format!("{name} is running out of {what}.");
                        let (used, total) = (gigabytes(used), gigabytes(total));
                        let words = format!("{used} of {total} GB are in use.");
                        warn.push(wrong("warn", title, words, "performance"));
                    }
                }
            }
            if let Some(came) = self.came(machine.agent).filter(|came| came.warns) {
                let title = format!("QUIC is not getting through to {}.", self.on(machine.agent));
                let words = format!(
                    "{} of its last {} players came by WebSocket, so the game is less smooth for \
                     them. {}",
                    came.by_websocket,
                    came.of,
                    advice(machine)
                );
                warn.push(wrong("warn", title, words, "servers"));
            }
        }
        bad.append(&mut warn);
        bad
    }
}

/// What lets QUIC through to a machine.
fn advice(machine: &HostedMachine) -> String {
    match &machine.ports {
        Some(ports) => {
            format!("Open UDP ports {ports} on its firewall, and forward them to it on its router.")
        }
        None => {
            "Set server-ports in its server.toml, such as \"50001-50020\", then open those UDP \
                 ports on its firewall and forward them to it on its router."
                .to_owned()
        }
    }
}

/// Bytes as gigabytes, with a decimal where it tells something.
fn gigabytes(bytes: u64) -> String {
    let all = bytes as f64 / (1u64 << 30) as f64;
    match all < 10.0 {
        true => format!("{all:.1}"),
        false => format!("{all:.0}"),
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::{
        Crash, GameId, MachineLoad, ServerAddress, ServerId, ServerLoad, ServerRecord,
    };

    use super::*;

    const NOW: u64 = 10_000_000;

    fn server(id: u64, steps: f32, heard_ago: u64) -> HostedServer {
        HostedServer {
            record: ServerRecord {
                game: GameId(1),
                place: PlaceId(4),
                server: ServerId(id),
                job: String::new(),
                private_server: None,
                address: ServerAddress(String::new()),
                players: Vec::new(),
                max_players: 50,
                closing: false,
                draining: false,
            },
            agent: None,
            port: None,
            started_ms: NOW - 60_000,
            state: ServerState::Running,
            players: Vec::new(),
            load: Some(ServerLoad {
                steps_per_second: steps,
                ..ServerLoad::default()
            }),
            heard_ms: Some(NOW - heard_ago),
        }
    }

    fn of(picture: Picture) -> Seen {
        Seen {
            picture: Picture {
                now_ms: NOW,
                places: vec![PlaceId(4)],
                hosts_here: true,
                ..picture
            },
            game: "Cars".to_owned(),
        }
    }

    fn titles(seen: &Seen) -> Vec<String> {
        let wrong = seen.wrong();
        let titles = wrong.iter().map(|one| one["title"].as_str().unwrap());
        titles.map(str::to_owned).collect()
    }

    #[test]
    fn a_game_that_does_well_has_nothing_wrong() {
        let seen = of(Picture {
            servers: vec![server(1, 60.0, 2000)],
            machines: vec![HostedMachine {
                load: Some(MachineLoad {
                    memory_used: 1,
                    memory_total: 2,
                    ..MachineLoad::default()
                }),
                most_servers: Some(4),
                ..HostedMachine::default()
            }],
            ..Picture::default()
        });
        assert_eq!(seen.wrong(), Vec::<Value>::new());
        assert_eq!(seen.room(), Some(4));
        let shown = seen.servers();
        assert_eq!(shown[0]["state"], "Running");
        assert_eq!(shown[0]["place"], "Cars");
    }

    #[test]
    fn what_is_wrong_is_told_the_worst_first() {
        let crash = |server, ago| Crash {
            at_ms: NOW - ago,
            game: GameId(1),
            place: PlaceId(4),
            server: ServerId(server),
            agent: None,
            why: "it ended with code 3".to_owned(),
            players: 2,
        };
        let mut young = server(4, 1.0, 0);
        young.started_ms = NOW - 1000;
        let seen = of(Picture {
            servers: vec![server(1, 20.0, 0), server(2, 60.0, 11_000), young],
            machines: vec![HostedMachine {
                load: Some(MachineLoad {
                    memory_used: 15 << 30,
                    memory_total: 16 << 30,
                    disk_used: 99,
                    disk_total: 100,
                    ..MachineLoad::default()
                }),
                ports: Some("50001-50020".to_owned()),
                ..HostedMachine::default()
            }],
            came: vec![Came {
                agent: None,
                of: 12,
                by_websocket: 9,
                warns: true,
            }],
            crashes: vec![crash(8, CRASH_TOLD_MS), crash(9, 5)],
            ..Picture::default()
        });
        assert_eq!(
            titles(&seen),
            [
                "Game server 9 crashed on this machine.",
                "Game server 2 does not answer.",
                "Game server 1 is slow.",
                "This machine is running out of memory.",
                "This machine is running out of disk space.",
                "QUIC is not getting through to this machine.",
            ]
        );
        let last = seen.wrong().pop().unwrap();
        let words = last["words"].as_str().unwrap();
        assert!(words.contains("9 of its last 12"), "{words}");
        assert!(words.contains("UDP ports 50001-50020"), "{words}");
        assert_eq!(seen.room(), None);
    }

    #[test]
    fn a_machine_is_named_by_its_host_or_else_its_agent() {
        let agent = |agent, host: Option<&str>| HostedMachine {
            agent: Some(agent),
            host: host.map(str::to_owned),
            ..HostedMachine::default()
        };
        let mut seen = of(Picture {
            machines: vec![
                HostedMachine::default(),
                agent(1, Some("fra-1")),
                agent(2, None),
            ],
            ..Picture::default()
        });
        seen.picture.hosts_here = false;
        seen.picture.places.push(PlaceId(5));
        assert_eq!(seen.machine(None), "Coordinator");
        assert_eq!(seen.machine(Some(1)), "fra-1");
        assert_eq!(seen.machine(Some(2)), "Agent 2");
        assert_eq!(seen.place(PlaceId(5)), "Place 5");
        assert_eq!(seen.machines(false).as_array().unwrap().len(), 2);
        assert_eq!(seen.machines(true).as_array().unwrap().len(), 3);
    }
}
