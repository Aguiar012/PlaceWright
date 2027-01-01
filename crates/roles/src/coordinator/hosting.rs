//! What whoever hosts a game sees of it and does to it: its servers, its machines, and
//! orders to them.
//!
//! Each thing done is a task: a call that returns at once, with the [`TaskId`] its
//! [`TaskOutcome`] comes under later, from [`InProcessCoordinator::outcomes`]. Every
//! task has one: a server that does not answer within a time limit, that stops first, or
//! whose machine is lost is told of as that. Nothing here waits.

use std::collections::{HashMap, VecDeque};

use super::orders::{MachineLoad, PlayerLoad, ServerLoad, ServerOrder, LONGEST_WORDS, MOST_SEATED};
use super::{Entry, InProcessCoordinator};
use crate::{
    Exit, GameId, JoinError, LaunchError, PlaceId, ServerAddress, ServerId, ServerRecord,
    ServerSpec, ServerState, UserId, UserRecord,
};

/// How long a server has to answer an order, in milliseconds.
pub const ORDER_LIMIT_MS: u64 = 15_000;
/// How long a start may take: a launcher gives up on a server sooner than this.
const START_LIMIT_MS: u64 = 90_000;
/// How long after a server began to drain a seat given before may still be taken up: a
/// ticket is good for 30 seconds.
const SEAT_LIMIT_MS: u64 = 45_000;
/// The crashes kept; the oldest is dropped for a new one.
const MOST_CRASHES: usize = 1_000;

/// The number a task's outcome comes under. No two tasks have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(pub u64);

/// What came of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskOutcome {
    pub task: TaskId,
    /// The servers that did it, one for each thing each was to do. For a start, the server
    /// that was started.
    pub done: Vec<ServerId>,
    /// What was not done, and why, in words; with no server if none could be asked.
    pub failed: Vec<(Option<ServerId>, String)>,
}

impl TaskOutcome {
    /// Whether nothing of it failed.
    pub fn is_done(&self) -> bool {
        self.failed.is_empty()
    }
}

/// A running game server, as its host sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct HostedServer {
    /// Its place, address, seats and whether it is draining. The address is empty while it
    /// starts.
    pub record: ServerRecord,
    /// The agent whose machine it runs on; `None` for the coordinator's own.
    pub agent: Option<u64>,
    /// The port in its address, if it has one.
    pub port: Option<u16>,
    /// When it was started, in milliseconds since the start of 1970.
    pub started_ms: u64,
    pub state: ServerState,
    /// Who has a seat in it.
    pub players: Vec<HostedPlayer>,
    /// Its last report, and when it came. None has come just after it starts.
    pub load: Option<ServerLoad>,
    pub heard_ms: Option<u64>,
}

/// A player with a seat in a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostedPlayer {
    pub user: UserRecord,
    /// What the server last said of the player. None while they are on their way in.
    pub load: Option<PlayerLoad>,
}

/// A machine that game servers run on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostedMachine {
    /// The agent on it; `None` for the coordinator's own machine.
    pub agent: Option<u64>,
    /// The host players reach its servers by, and the UDP ports they listen on, where the
    /// agent was given them.
    pub host: Option<String>,
    pub ports: Option<String>,
    /// Where the agent was seen to be.
    pub seen_at: Option<String>,
    /// How long ago the agent was last heard from, in milliseconds.
    pub unheard_ms: Option<u64>,
    /// The most servers it runs at once, if there is a limit.
    pub most_servers: Option<usize>,
    /// How many of the game's servers run on it.
    pub servers: usize,
    /// How busy it was when last looked at.
    pub load: Option<MachineLoad>,
}

/// A game server that ended badly or could not be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    /// In milliseconds since the start of 1970.
    pub at_ms: u64,
    pub game: GameId,
    pub place: PlaceId,
    pub server: ServerId,
    /// The agent it ran on; `None` for the coordinator's own machine.
    pub agent: Option<u64>,
    pub why: String,
    /// How many players had a seat in it.
    pub players: usize,
}

/// Gives how busy the coordinator's own machine was when last looked at. It must not
/// wait.
pub type MachineWatch = Box<dyn Fn() -> Option<MachineLoad>>;

/// A task some of whose servers have not answered yet.
struct Asked {
    outcome: TaskOutcome,
    waits: Vec<Wait>,
    until_ms: u64,
}

/// An answer that is waited for.
struct Wait {
    game: GameId,
    server: ServerId,
    number: u64,
    /// Whether the server's going does what it was asked.
    going_does: bool,
}

/// A server being started for a task.
struct Starting {
    task: TaskId,
    spec: ServerSpec,
    launcher: u64,
    agent: Option<u64>,
    since_ms: u64,
}

/// What the coordinator keeps for its host.
#[derive(Default)]
pub(super) struct Hosting {
    /// Who the players with a seat are.
    people: HashMap<UserId, UserRecord>,
    last_task: u64,
    last_number: u64,
    asked: Vec<Asked>,
    outcomes: Vec<TaskOutcome>,
    starting: Vec<Starting>,
    crashes: VecDeque<Crash>,
    watch: Option<MachineWatch>,
}

impl Hosting {
    fn task(&mut self) -> TaskOutcome {
        self.last_task += 1;
        TaskOutcome {
            task: TaskId(self.last_task),
            done: Vec::new(),
            failed: Vec::new(),
        }
    }

    /// Ends the waits that `over` has an answer to, and the tasks with none left.
    fn settle(&mut self, over: impl Fn(&Asked, &Wait) -> Option<Result<(), String>>) {
        for asked in &mut self.asked {
            let waits = std::mem::take(&mut asked.waits);
            for wait in waits {
                match over(asked, &wait) {
                    None => asked.waits.push(wait),
                    Some(Ok(())) => asked.outcome.done.push(wait.server),
                    Some(Err(why)) => asked.outcome.failed.push((Some(wait.server), why)),
                }
            }
        }
        let (over, waiting) = std::mem::take(&mut self.asked)
            .into_iter()
            .partition(|asked| asked.waits.is_empty());
        self.asked = waiting;
        let over: Vec<Asked> = over;
        self.outcomes
            .extend(over.into_iter().map(|asked| asked.outcome));
    }

    #[cfg(test)]
    pub(super) fn knows(&self, user: UserId) -> bool {
        self.people.contains_key(&user)
    }

    /// Keeps who a user with a seat is.
    pub(super) fn meet(&mut self, user: &UserRecord) {
        self.people.insert(user.user, user.clone());
    }
}

/// Words for players, if they are not too long to send.
fn bounded(words: &str) -> Result<String, String> {
    if words.chars().count() > LONGEST_WORDS {
        return Err(format!(
            "the words may have {LONGEST_WORDS} characters at most"
        ));
    }
    Ok(words.to_owned())
}

const NO_SERVER: &str = "no such server is running";

/// The port in an address such as `quic://<host>:<port>/<hash>`.
fn port_of(address: &ServerAddress) -> Option<u16> {
    let (_, rest) = address.0.split_once("://")?;
    let (_, port) = rest.split('/').next()?.rsplit_once(':')?;
    port.parse().ok()
}

impl InProcessCoordinator {
    /// Has `watch` say how busy the coordinator's own machine is from now on.
    pub fn watch_machine(&mut self, watch: MachineWatch) {
        self.hosting.watch = Some(watch);
    }

    /// Disconnects a user from wherever they play, as `Player:Kick` does, showing them
    /// `message`, or the engine's own words if it is empty.
    pub fn kick(&mut self, game: GameId, user: UserId, message: &str) -> TaskId {
        if !self.plays(game, user) {
            return self.refuse(None, format!("user {user} is not playing"));
        }
        self.kick_all(game, &[user], message)
    }

    /// Disconnects each of the users who is playing, as [`kick`](Self::kick) does. Those
    /// who are not are passed over.
    pub fn kick_all(&mut self, game: GameId, users: &[UserId], message: &str) -> TaskId {
        let message = match bounded(message) {
            Ok(message) => message,
            Err(why) => return self.refuse(None, why),
        };
        let mut orders = Vec::new();
        for record in self.records().filter(|record| record.game == game) {
            for &user in users {
                if record.players.contains(&user) {
                    let message = message.clone();
                    orders.push((record.server, ServerOrder::Kick { user, message }));
                }
            }
        }
        self.give(game, orders)
    }

    /// Shows an announcement to the players of one server, or of every server of the game.
    pub fn announce(&mut self, game: GameId, to: Option<ServerId>, text: &str) -> TaskId {
        let text = match bounded(text.trim()) {
            Ok(text) if text.is_empty() => {
                return self.refuse(to, "there is nothing to announce".to_owned());
            }
            Ok(text) => text,
            Err(why) => return self.refuse(to, why),
        };
        let told = |record: &&ServerRecord| {
            record.game == game && !record.closing && to.is_none_or(|to| record.server == to)
        };
        let servers: Vec<ServerId> = self.records().filter(told).map(|r| r.server).collect();
        if servers.is_empty() && to.is_some() {
            return self.refuse(to, NO_SERVER.to_owned());
        }
        let order = |server| (server, ServerOrder::Announce { text: text.clone() });
        self.give(game, servers.into_iter().map(order).collect())
    }

    /// Sends nobody more to a server, by any way, and stops it once it is empty: at once
    /// if it is.
    pub fn drain(&mut self, game: GameId, server: ServerId) -> TaskId {
        let Some(at) = self.find(game, server) else {
            return self.refuse(Some(server), NO_SERVER.to_owned());
        };
        let now = self.issuer.now_ms();
        let entry = &mut self.registry[at];
        let was = entry.record.draining || entry.record.closing;
        if !was {
            entry.record.draining = true;
            entry.drained_ms = now;
        }
        if was || entry.record.players.is_empty() {
            self.stop_if_drained(at);
            let mut outcome = self.hosting.task();
            outcome.done.push(server);
            return self.finish(outcome);
        }
        let mut seated = entry.record.players.clone();
        seated.truncate(MOST_SEATED);
        self.give(game, vec![(server, ServerOrder::Drain { seated })])
    }

    /// Stops a server now. Its players are told `message`, or the engine's own words if it
    /// is empty. The outcome comes once it has heard; it is listed as stopping until it
    /// has exited.
    pub fn stop_server(&mut self, game: GameId, server: ServerId, message: &str) -> TaskId {
        let Some(at) = self.find(game, server) else {
            return self.refuse(Some(server), NO_SERVER.to_owned());
        };
        let message = match bounded(message) {
            Ok(message) => message,
            Err(why) => return self.refuse(Some(server), why),
        };
        let task = self.give(game, vec![(server, ServerOrder::Close { message })]);
        self.stop_entry(at);
        task
    }

    /// Starts a server of a place with no players, on the machine that runs the fewest. The
    /// outcome names it once it takes players, or says why it could not be started.
    pub fn start_server_of(&mut self, game: GameId, place: PlaceId) -> TaskId {
        let Some(&max_players) = self.places.get(&(game, place)) else {
            return self.refuse(None, JoinError::UnknownPlace.to_string());
        };
        let mut why = JoinError::NoLauncher;
        for at in self.fewest_first() {
            let spec = self.next_spec(game, place, None, max_players);
            self.last_server = spec.server.0;
            let held = &mut self.launchers[at];
            match held.launcher.begin(&spec) {
                Ok(()) => {
                    let launcher = held.number;
                    let agent = held.launcher.machine().and_then(|machine| machine.agent);
                    let task = self.hosting.task().task;
                    let since_ms = self.issuer.now_ms();
                    self.hosting.starting.push(Starting {
                        task,
                        spec,
                        launcher,
                        agent,
                        since_ms,
                    });
                    return task;
                }
                Err(error @ (LaunchError::Full | LaunchError::Unreachable)) => {
                    why = JoinError::Launch(error);
                }
                Err(error) => {
                    why = JoinError::Launch(error);
                    break;
                }
            }
        }
        self.refuse(None, why.to_string())
    }

    /// The outcomes of tasks that have come since the last call.
    pub fn outcomes(&mut self) -> Vec<TaskOutcome> {
        std::mem::take(&mut self.hosting.outcomes)
    }

    /// The servers of a game as its host sees them, in the order they were started, those
    /// still starting last.
    pub fn hosted_servers(&self, game: GameId) -> Vec<HostedServer> {
        let running = self.registry.iter().filter(|e| e.record.game == game);
        let running = running.map(|entry| self.hosted(entry));
        let starting = self.hosting.starting.iter();
        let starting = starting.filter(|starting| starting.spec.game == game);
        let starting = starting.map(|starting| HostedServer {
            record: starting
                .spec
                .record(ServerAddress(String::new()), Vec::new()),
            agent: starting.agent,
            port: None,
            started_ms: starting.since_ms,
            state: ServerState::Starting,
            players: Vec::new(),
            load: None,
            heard_ms: None,
        });
        running.chain(starting).collect()
    }

    /// The machines: the coordinator's own first, then each agent's in the order they
    /// joined.
    pub fn machines(&self) -> Vec<HostedMachine> {
        let mut own = HostedMachine {
            load: self.hosting.watch.as_ref().and_then(|watch| watch()),
            ..HostedMachine::default()
        };
        let mut agents = Vec::new();
        for held in &self.launchers {
            let runs = |entry: &&Entry| entry.launcher == held.number;
            let servers = self.registry.iter().filter(runs).count();
            match held.launcher.machine() {
                Some(machine) => agents.push(HostedMachine { servers, ..machine }),
                None => own.servers += servers,
            }
        }
        let mut all = vec![own];
        all.append(&mut agents);
        all
    }

    /// The servers that ended badly or could not be started since the coordinator
    /// started, oldest first: the last 1,000 of them.
    pub fn crashes(&self) -> impl Iterator<Item = &Crash> {
        self.hosting.crashes.iter()
    }

    fn hosted(&self, entry: &Entry) -> HostedServer {
        let record = entry.record.clone();
        let load = entry.load.as_ref().map(|(_, load)| load);
        let player = |user: &UserId| {
            let said = load.and_then(|load| load.players.iter().find(|p| p.user == *user));
            let known = self.hosting.people.get(user).cloned();
            HostedPlayer {
                user: known.unwrap_or_else(|| UserRecord {
                    user: *user,
                    name: String::new(),
                    display_name: String::new(),
                }),
                load: said.cloned(),
            }
        };
        // One teleported to the server they are in has two seats.
        let mut users = record.players.clone();
        users.sort_unstable();
        users.dedup();
        HostedServer {
            agent: entry.agent,
            port: port_of(&record.address),
            started_ms: entry.started_ms,
            state: match record.closing {
                true => ServerState::Stopping,
                false => ServerState::Running,
            },
            players: users.iter().map(player).collect(),
            load: load.cloned(),
            heard_ms: entry.load.as_ref().map(|(at, _)| *at),
            record,
        }
    }

    fn plays(&self, game: GameId, user: UserId) -> bool {
        self.records()
            .any(|record| record.game == game && record.players.contains(&user))
    }

    /// A task that came to nothing.
    fn refuse(&mut self, server: Option<ServerId>, why: String) -> TaskId {
        let mut outcome = self.hosting.task();
        outcome.failed.push((server, why));
        self.finish(outcome)
    }

    fn finish(&mut self, outcome: TaskOutcome) -> TaskId {
        let task = outcome.task;
        self.hosting.outcomes.push(outcome);
        task
    }

    /// Hands servers what each is to do, as one task.
    fn give(&mut self, game: GameId, orders: Vec<(ServerId, ServerOrder)>) -> TaskId {
        let mut outcome = self.hosting.task();
        let mut waits = Vec::new();
        for (server, order) in orders {
            self.hosting.last_number += 1;
            let number = self.hosting.last_number;
            let launcher = self.find(game, server).map(|at| self.registry[at].launcher);
            let held = self.launchers.iter_mut();
            let held = held.into_iter().find(|h| Some(h.number) == launcher);
            let given = held.map_or(Err(NO_SERVER.to_owned()), |held| {
                held.launcher.order(game, server, number, &order)
            });
            match given {
                Ok(()) => waits.push(Wait {
                    game,
                    server,
                    number,
                    going_does: matches!(
                        order,
                        ServerOrder::Drain { .. } | ServerOrder::Close { .. }
                    ),
                }),
                Err(why) => outcome.failed.push((Some(server), why)),
            }
        }
        if waits.is_empty() {
            return self.finish(outcome);
        }
        let task = outcome.task;
        self.hosting.asked.push(Asked {
            outcome,
            waits,
            until_ms: self.issuer.now_ms().saturating_add(ORDER_LIMIT_MS),
        });
        task
    }

    /// Stops a server that drains once nobody has a seat in it, or nobody who was given one
    /// has come.
    pub(super) fn stop_if_drained(&mut self, at: usize) {
        let now = self.issuer.now_ms();
        let entry = &self.registry[at];
        if !entry.record.draining {
            return;
        }
        let late = entry.drained_ms.saturating_add(SEAT_LIMIT_MS);
        let is_empty = |(heard, load): &(u64, ServerLoad)| *heard > late && load.players.is_empty();
        let deserted = now > late && entry.load.as_ref().is_some_and(is_empty);
        if entry.record.players.is_empty() || deserted {
            self.stop_entry(at);
        }
    }

    /// A server answered an order.
    pub(super) fn hear_done(
        &mut self,
        game: GameId,
        server: ServerId,
        number: u64,
        done: &Result<(), String>,
    ) {
        self.hosting.settle(|_, wait| {
            let is = (wait.game, wait.server, wait.number) == (game, server, number);
            is.then(|| done.clone())
        });
    }

    /// A server said how it is doing.
    pub(super) fn hear_load(&mut self, game: GameId, server: ServerId, load: &ServerLoad) {
        let now = self.issuer.now_ms();
        if let Some(at) = self.find(game, server) {
            self.registry[at].load = Some((now, load.clone()));
        }
    }

    /// A server that was of the registry has gone: how, or `None` if its machine has.
    pub(super) fn gone(&mut self, entry: &Entry, exit: Option<&Exit>) {
        let record = &entry.record;
        let why = match exit {
            Some(Exit::Failed(why)) => Some(why.clone()),
            Some(_) => None,
            None => Some("its machine no longer answers".to_owned()),
        };
        if let Some(why) = why.clone() {
            let (place, players) = (record.place, record.players.len());
            self.crashed(record.game, place, record.server, entry.agent, why, players);
        }
        for user in &record.players {
            self.forget(*user);
        }
        self.hosting.settle(|_, wait| {
            if (wait.game, wait.server) != (record.game, record.server) {
                return None;
            }
            Some(match &why {
                None if wait.going_does => Ok(()),
                None => Err("the server stopped first".to_owned()),
                Some(why) => Err(format!("the server is gone: {why}")),
            })
        });
    }

    pub(super) fn crashed(
        &mut self,
        game: GameId,
        place: PlaceId,
        server: ServerId,
        agent: Option<u64>,
        why: String,
        players: usize,
    ) {
        let crashes = &mut self.hosting.crashes;
        if crashes.len() == MOST_CRASHES {
            crashes.pop_front();
        }
        crashes.push_back(Crash {
            at_ms: self.issuer.now_ms(),
            game,
            place,
            server,
            agent,
            why,
            players,
        });
    }

    /// Keeps nothing of a user who has no seat any more.
    pub(super) fn forget(&mut self, user: UserId) {
        if !self.records().any(|record| record.players.contains(&user)) {
            self.hosting.people.remove(&user);
        }
    }

    /// Takes in which servers have started, which have not, and what has taken too long.
    pub(super) fn look_after(&mut self, begun: Vec<super::launcher::Started>) {
        let now = self.issuer.now_ms();
        for (game, server, result) in begun {
            let starting = &mut self.hosting.starting;
            let is = |s: &Starting| (s.spec.game, s.spec.server) == (game, server);
            let Some(at) = starting.iter().position(is) else {
                // Given up: nobody is given it.
                let _ = self.stop_at_launcher(game, server);
                continue;
            };
            let started = starting.remove(at);
            let result = result.map_err(|error| error.to_string());
            if let Ok(address) = &result {
                let record = started.spec.record(address.clone(), Vec::new());
                let entry = self.entry(record, started.launcher);
                self.registry.push(entry);
            }
            self.answer_start(started, result.map(drop));
        }
        let lost = |starting: &Starting| {
            let held = self.launchers.iter();
            let held = held.into_iter().any(|h| h.number == starting.launcher);
            !held || now >= starting.since_ms.saturating_add(START_LIMIT_MS)
        };
        let (lost, starting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.hosting.starting)
            .into_iter()
            .partition(lost);
        self.hosting.starting = starting;
        for starting in lost {
            self.answer_start(starting, Err(LaunchError::Unreachable.to_string()));
        }
        for at in 0..self.registry.len() {
            self.stop_if_drained(at);
        }
        self.hosting.settle(|asked, _| {
            let late = now >= asked.until_ms;
            late.then(|| Err("the server did not answer in time".to_owned()))
        });
    }

    fn answer_start(&mut self, starting: Starting, result: Result<(), String>) {
        let mut outcome = TaskOutcome {
            task: starting.task,
            done: Vec::new(),
            failed: Vec::new(),
        };
        let spec = starting.spec;
        match result {
            Ok(()) => outcome.done.push(spec.server),
            Err(why) => {
                let agent = starting.agent;
                self.crashed(spec.game, spec.place, spec.server, agent, why.clone(), 0);
                outcome.failed.push((Some(spec.server), why));
            }
        }
        self.finish(outcome);
    }
}
