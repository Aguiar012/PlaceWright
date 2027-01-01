//! What happened in the game since the coordinator started, for the admin panel, and how long
//! each player played. It is told of it on the coordinator's thread and waits for nothing.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use placewright_admin::{Came, Event, Happened, Picture};
use placewright_roles::{
    Attendance, Coordinator, GameId, InProcessCoordinator, PlaceId, ServerId, ServerRecord, UserId,
    UserRecord, UserRecords,
};
use placewright_server::routes::{Host, RouteWatch};
use placewright_transport::routes::Route;

/// How many of the last things that happened are kept.
const MOST_EVENTS: usize = 100;
/// How often it is looked which game servers run.
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// The time now, in milliseconds since 1970.
fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// What is kept of it. Each of its copies is the same.
#[derive(Clone)]
pub struct Seen(Rc<RefCell<Kept>>);

struct Kept {
    attendance: Attendance,
    routes: RouteWatch,
    /// The servers that ran at the last look, and the place of each.
    running: BTreeMap<ServerId, PlaceId>,
    looked: Option<Instant>,
    /// Who joined since.
    joined: Vec<(u64, ServerId, UserId)>,
    events: VecDeque<Event>,
    here: Option<Here>,
}

/// What the coordinator's own machine has for game servers.
struct Here {
    ports: Option<String>,
    most_servers: Option<usize>,
}

impl Seen {
    /// Keeps how long each player played in `records`, which are to be its own: nothing waits
    /// for them. It warns of how players come if `warns`.
    pub fn new(records: Box<dyn UserRecords>, warns: bool) -> Seen {
        Seen(Rc::new(RefCell::new(Kept {
            attendance: Attendance::new(records),
            routes: RouteWatch::new(warns),
            running: BTreeMap::new(),
            looked: None,
            joined: Vec::new(),
            events: VecDeque::new(),
            here: None,
        })))
    }

    /// The coordinator's own machine runs game servers, on those UDP ports if they were given.
    pub fn hosts_here(&self, ports: Option<String>, most_servers: Option<usize>) {
        self.0.borrow_mut().here = Some(Here {
            ports,
            most_servers,
        });
    }

    /// A game server on `host` let a user in, who came by `route`. Gives the warning to show
    /// the host now, if there is one.
    pub fn joined(
        &self,
        server: ServerId,
        host: &Host,
        user: UserId,
        route: Route,
    ) -> Option<String> {
        let mut kept = self.0.borrow_mut();
        let now = now_ms();
        kept.attendance.joined(server, user, now);
        kept.joined.push((now, server, user));
        kept.routes.joined(host, user, route, Instant::now())
    }

    pub fn left(&self, server: ServerId, user: UserId) {
        let now = now_ms();
        self.0.borrow_mut().attendance.left(server, user, now);
    }

    /// Every game server ends with the coordinator.
    pub fn all_ended(&self) {
        self.0.borrow_mut().attendance.all_ended(now_ms());
    }

    /// Looks who joined, and which servers have started and ended.
    pub fn look(&self, coordinator: &InProcessCoordinator, game: GameId) {
        let mut kept = self.0.borrow_mut();
        let looked = kept.looked.is_some_and(|at| at.elapsed() < LOOK_EVERY);
        if looked && kept.joined.is_empty() {
            return;
        }
        kept.looked = Some(Instant::now());
        kept.look(coordinator, game);
    }

    /// The game as it is now.
    pub fn picture(
        &self,
        coordinator: &InProcessCoordinator,
        game: GameId,
        places: Vec<PlaceId>,
    ) -> Picture {
        let kept = self.0.borrow();
        let mut machines = coordinator.machines();
        if let (Some(here), Some(own)) = (&kept.here, machines.first_mut()) {
            own.ports.clone_from(&here.ports);
            own.most_servers = here.most_servers;
        }
        let came = kept.routes.last_came().into_iter().map(|came| Came {
            agent: came.agent,
            of: came.of,
            by_websocket: came.by_websocket,
            warns: came.warns,
        });
        Picture {
            now_ms: now_ms(),
            places,
            servers: coordinator.hosted_servers(game),
            machines,
            hosts_here: kept.here.is_some(),
            came: came.collect(),
            crashes: coordinator.crashes().cloned().collect(),
            events: kept.events.iter().cloned().collect(),
        }
    }
}

impl Kept {
    fn look(&mut self, coordinator: &InProcessCoordinator, game: GameId) {
        let now = now_ms();
        let joined = std::mem::take(&mut self.joined);
        let records = coordinator.servers(game);
        let is_new = |record: &ServerRecord| !self.running.contains_key(&record.server);
        // Looked at only when there is something to tell.
        let hosted = match joined.is_empty() && !records.iter().any(is_new) {
            true => Vec::new(),
            false => coordinator.hosted_servers(game),
        };
        let gone = self.running.iter().filter(|(server, _)| {
            let is = |record: &ServerRecord| record.server == **server;
            !records.iter().any(is)
        });
        let gone: Vec<_> = gone.map(|(server, place)| (*server, *place)).collect();
        for (server, place) in gone {
            self.running.remove(&server);
            self.attendance.ended(server, now);
            self.happened(now, Happened::Ended { server, place });
        }
        for record in &records {
            if self.running.contains_key(&record.server) {
                continue;
            }
            let (server, place) = (record.server, record.place);
            let on = hosted.iter().find(|hosted| hosted.record.server == server);
            let agent = on.and_then(|hosted| hosted.agent);
            self.running.insert(server, place);
            self.happened(
                now,
                Happened::Started {
                    server,
                    place,
                    agent,
                },
            );
        }
        for (at_ms, server, user) in joined {
            let players = hosted.iter().flat_map(|hosted| &hosted.players);
            let known = { players }.find(|player| player.user.user == user);
            let known = known.filter(|player| !player.user.name.is_empty());
            // One who has gone again is known by the id alone.
            let user = known.map_or_else(
                || UserRecord {
                    user,
                    name: format!("User {user}"),
                    display_name: String::new(),
                },
                |player| player.user.clone(),
            );
            self.happened(at_ms, Happened::Joined { user, server });
        }
    }

    fn happened(&mut self, at_ms: u64, what: Happened) {
        if self.events.len() == MOST_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(Event { at_ms, what });
    }
}
