//! Which way players come to the game servers, and what the host is told of it: a line
//! for each player, and a warning when hardly any come over QUIC.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use placewright_roles::UserId;
use placewright_transport::routes::Route;

/// How many of the last players to come to a machine are looked at.
const LOOKED_AT: usize = 20;

/// How many of them must have come by WebSocket for a warning: fewer may be the same bad
/// network.
const FEWEST: usize = 3;

/// How seldom a warning of one machine is given.
const WARN_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// A machine that game servers run on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// The agent on it; `None` for the coordinator's own machine.
    pub agent: Option<u64>,
    /// The UDP ports its game servers listen on, if it was given a range.
    pub ports: Option<String>,
    /// The host players reach it by, if it was given one.
    pub name: Option<String>,
}

#[derive(Default)]
struct Seen {
    /// The last players to come, each once, and how they came last.
    last: VecDeque<(UserId, Route)>,
    warned: Option<Instant>,
}

impl Seen {
    /// How many of the last players came by WebSocket, and of how many.
    fn by_socket(&self) -> (usize, usize) {
        let by_socket = |(_, route): &&(UserId, Route)| *route == Route::WebSocket;
        (self.last.iter().filter(by_socket).count(), self.last.len())
    }
}

/// Whether that is most of them: three of every four.
fn is_most(sockets: usize, of: usize) -> bool {
    sockets >= FEWEST && sockets * 4 >= of * 3
}

/// How the last players to a machine came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastCame {
    /// The machine's agent; `None` for the coordinator's own.
    pub agent: Option<u64>,
    pub by_websocket: usize,
    pub of: usize,
    /// Whether the host is to be told that QUIC does not get through.
    pub warns: bool,
}

/// Watches the routes players take.
pub struct RouteWatch {
    machines: HashMap<Option<u64>, Seen>,
    warns: bool,
}

impl RouteWatch {
    /// A watch that warns if `warns`.
    pub fn new(warns: bool) -> RouteWatch {
        RouteWatch {
            machines: HashMap::new(),
            warns,
        }
    }

    /// How the last players came to each machine that any came to.
    pub fn last_came(&self) -> Vec<LastCame> {
        let machines = self.machines.iter().map(|(agent, seen)| {
            let (by_websocket, of) = seen.by_socket();
            LastCame {
                agent: *agent,
                by_websocket,
                of,
                warns: self.warns && is_most(by_websocket, of),
            }
        });
        machines.collect()
    }

    /// A player was let into a game server on `host`, having come by `route`. Gives the
    /// warning to show the host now, if there is one.
    pub fn joined(
        &mut self,
        host: &Host,
        user: UserId,
        route: Route,
        now: Instant,
    ) -> Option<String> {
        let seen = self.machines.entry(host.agent).or_default();
        seen.last.retain(|(known, _)| *known != user);
        seen.last.push_back((user, route));
        if seen.last.len() > LOOKED_AT {
            seen.last.pop_front();
        }
        let (sockets, of) = seen.by_socket();
        if !self.warns || !is_most(sockets, of) {
            return None;
        }
        if (seen.warned).is_some_and(|at| now.duration_since(at) < WARN_EVERY) {
            return None;
        }
        seen.warned = Some(now);
        Some(warning(host, sockets, of))
    }
}

/// What a host is told, and what to do about it.
fn warning(host: &Host, sockets: usize, of: usize) -> String {
    let machine = match (host.agent, &host.name) {
        (None, _) => "this machine".to_owned(),
        (Some(agent), None) => format!("agent {agent}'s machine"),
        (Some(agent), Some(name)) => format!("agent {agent}'s machine ({name})"),
    };
    let fix = match &host.ports {
        Some(ports) => format!(
            "To fix it, open UDP ports {ports} on the firewall of {machine}, and forward them to \
             it on its router"
        ),
        None => format!(
            "To fix it, set server-ports in the server.toml of {machine}, such as \
             \"50001-50020\", then open those UDP ports on its firewall and forward them to it \
             on its router"
        ),
    };
    format!(
        "QUIC is not getting through to the game servers on {machine}: {sockets} of the last \
         {of} players came by WebSocket instead. They can play, but the game is less smooth for \
         them. {fix}. Behind a proxy such as Cloudflare, which carries no UDP, this is \
         expected; no-quic-warning = true in server.toml turns this warning off"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Watched {
        watch: RouteWatch,
        host: Host,
        now: Instant,
    }

    fn watched() -> Watched {
        Watched {
            watch: RouteWatch::new(true),
            host: Host {
                ports: Some("50001-50020".to_owned()),
                ..Host::default()
            },
            now: Instant::now(),
        }
    }

    impl Watched {
        fn comes(&mut self, user: i64, route: Route) -> Option<String> {
            self.watch.joined(&self.host, UserId(user), route, self.now)
        }
    }

    #[test]
    fn one_player_on_a_bad_network_is_no_pattern() {
        let mut w = watched();
        for _ in 0..50 {
            assert_eq!(w.comes(1, Route::WebSocket), None);
        }
        for user in 2..10 {
            assert_eq!(w.comes(user, Route::Quic), None);
        }
        assert_eq!(w.comes(10, Route::WebSocket), None);
        assert_eq!(w.comes(11, Route::WebSocket), None);
        assert_eq!(w.comes(12, Route::WebSocket), None, "4 of 12");
    }

    #[test]
    fn most_players_by_websocket_warn_with_the_ports_to_open() {
        let mut w = watched();
        assert_eq!(w.comes(1, Route::Quic), None);
        assert_eq!(w.comes(2, Route::WebSocket), None);
        assert_eq!(w.comes(3, Route::WebSocket), None);
        let words = w.comes(4, Route::WebSocket).unwrap();
        for part in [
            "3 of the last 4",
            "UDP ports 50001-50020",
            "this machine",
            "Cloudflare",
            "less smooth",
            "no-quic-warning = true",
        ] {
            assert!(words.contains(part), "{part} in {words}");
        }
    }

    #[test]
    fn a_warning_is_not_repeated_until_much_later() {
        let mut w = watched();
        let warnings = |w: &mut Watched| {
            let came = (1..40).filter_map(|user| w.comes(user, Route::WebSocket));
            came.count()
        };
        assert_eq!(warnings(&mut w), 1);
        w.now += WARN_EVERY / 2;
        assert_eq!(warnings(&mut w), 0);
        w.now += WARN_EVERY;
        assert_eq!(warnings(&mut w), 1);
        // Once the firewall is put right nothing more is said.
        w.now += WARN_EVERY * 2;
        for user in 1..40 {
            w.comes(user, Route::Quic);
        }
        assert_eq!(w.comes(41, Route::WebSocket), None);
    }

    #[test]
    fn each_machine_is_told_of_with_its_own_ports() {
        let mut w = watched();
        w.host = Host {
            agent: Some(2),
            ports: None,
            name: Some("eu.example".to_owned()),
        };
        w.comes(1, Route::WebSocket);
        w.comes(2, Route::WebSocket);
        let here = Host::default();
        let now = w.now;
        let elsewhere = w.watch.joined(&here, UserId(3), Route::WebSocket, now);
        assert_eq!(elsewhere, None);
        let words = w.comes(3, Route::WebSocket).unwrap();
        assert!(words.contains("agent 2's machine (eu.example)"), "{words}");
        assert!(words.contains("set server-ports"), "{words}");
    }

    #[test]
    fn a_host_may_turn_it_off() {
        let mut w = watched();
        w.watch = RouteWatch::new(false);
        for user in 1..40 {
            assert_eq!(w.comes(user, Route::WebSocket), None);
        }
        // How they came is known all the same.
        let came = w.watch.last_came();
        assert_eq!((came[0].by_websocket, came[0].of), (20, 20));
        assert!(!came[0].warns);
    }
}
