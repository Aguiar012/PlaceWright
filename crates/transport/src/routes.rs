//! Which way a client reaches a game server: over QUIC (WebTransport in a browser), or
//! over a WebSocket through the coordinator where QUIC does not get through.
//!
//! [`RoutedConnector`] tries both and gives one connection, on the first route to open.
//! QUIC is preferred, so it starts first, and the WebSocket when QUIC has failed or not
//! opened in [`HEAD_START`]. What is sent meanwhile waits, and goes on the route that
//! won alone: a join ticket is presented once. Once a connection is open it stays on its
//! route.
//!
//! Where the WebSocket won last time both start at once, so a player whose network has
//! no UDP does not wait again; QUIC still wins if it opens in [`FIRST_CLAIM`], so a
//! firewall put right is noticed at the next join.
//!
//! It opens no socket and reads no clock itself: both routes and the clock are handed
//! in, so the native client and the browser race with the same code.

use std::cell::RefCell;
use std::rc::Rc;

use crate::address::split_relay;
use crate::close::UNREACHABLE;
use crate::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, SendError, Side,
    NETWORK_MAX_DATAGRAM,
};

/// How long, in seconds, QUIC has to open before the WebSocket starts too.
pub const HEAD_START: f64 = 1.0;

/// How long, in seconds, after both started at once QUIC still wins though the WebSocket
/// is open.
pub const FIRST_CLAIM: f64 = 0.3;

/// A way to reach a game server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    /// QUIC, or WebTransport in a browser: straight to the game server over UDP.
    Quic,
    /// A WebSocket to the coordinator, which carries it to the game server.
    WebSocket,
}

impl Route {
    pub fn name(self) -> &'static str {
        match self {
            Route::Quic => "quic",
            Route::WebSocket => "websocket",
        }
    }

    /// The route a [`name`](Self::name) is of.
    pub fn named(name: &str) -> Option<Route> {
        [Route::Quic, Route::WebSocket]
            .into_iter()
            .find(|route| route.name() == name)
    }
}

/// Which routes a client may take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RouteChoice {
    /// The best that opens.
    #[default]
    Automatic,
    /// This one alone, to test it or to find what is wrong.
    Only(Route),
}

impl RouteChoice {
    /// The choice a setting's text names: `auto`, `quic` or `websocket`.
    pub fn parse(text: &str) -> Option<RouteChoice> {
        match text {
            "auto" => Some(RouteChoice::Automatic),
            name => Route::named(name).map(RouteChoice::Only),
        }
    }
}

/// What a client remembers of the routes to one coordinator's game servers.
pub trait RouteMemory {
    /// The route that won last, if one has.
    fn last(&self) -> Option<Route>;

    /// This route won.
    fn won(&mut self, route: Route);
}

/// Remembers for as long as it lives.
impl RouteMemory for Option<Route> {
    fn last(&self) -> Option<Route> {
        *self
    }

    fn won(&mut self, route: Route) {
        *self = Some(route);
    }
}

type Clock = Rc<dyn Fn() -> f64>;
type Memory = Rc<RefCell<dyn RouteMemory>>;
type SharedConnector = Rc<RefCell<Box<dyn Connector>>>;

/// A connector that takes whichever route opens first.
pub struct RoutedConnector {
    quic: SharedConnector,
    socket: SharedConnector,
    choice: RouteChoice,
    memory: Memory,
    clock: Clock,
}

impl RoutedConnector {
    /// `quic` connects to a game server's address, and `socket` to the relay the address
    /// carries. `clock` gives the time in seconds.
    pub fn new(
        quic: Box<dyn Connector>,
        socket: Box<dyn Connector>,
        choice: RouteChoice,
        memory: impl RouteMemory + 'static,
        clock: impl Fn() -> f64 + 'static,
    ) -> RoutedConnector {
        RoutedConnector {
            quic: Rc::new(RefCell::new(quic)),
            socket: Rc::new(RefCell::new(socket)),
            choice,
            memory: Rc::new(RefCell::new(memory)),
            clock: Rc::new(clock),
        }
    }
}

impl Connector for RoutedConnector {
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        let (direct, relay) = split_relay(address);
        let now = (self.clock)();
        let mut race = Race {
            address: address.to_owned(),
            quic: Entry::Out,
            socket: Entry::Out,
            socket_connector: self.socket.clone(),
            socket_starts: now,
            socket_may_win: now,
            memory: self.memory.clone(),
            waiting: Vec::new(),
        };
        let (quic, socket) = match self.choice {
            RouteChoice::Automatic => (true, relay.is_some()),
            RouteChoice::Only(Route::Quic) => (true, false),
            RouteChoice::Only(Route::WebSocket) if relay.is_none() => {
                return Err(ConnectError::Refused(format!(
                    "{direct}: the server offers no WebSocket"
                )));
            }
            RouteChoice::Only(Route::WebSocket) => (false, true),
        };
        if socket {
            race.socket = Entry::Waits;
        }
        if quic {
            match self.quic.borrow_mut().connect(address) {
                Ok(connection) => {
                    race.quic = Entry::Runs(connection);
                    if self.memory.borrow().last() == Some(Route::WebSocket) {
                        race.socket_may_win = now + FIRST_CLAIM;
                    } else {
                        race.socket_starts = now + HEAD_START;
                    }
                }
                Err(error) if !socket => return Err(error),
                Err(error) => race.quic = Entry::Failed(unreachable(error.to_string())),
            }
        }
        let connection = RoutedConnection {
            state: RefCell::new(State::Racing(race)),
            losers: RefCell::new(Vec::new()),
            clock: self.clock.clone(),
            remote: direct.to_owned(),
        };
        connection.look();
        Ok(Box::new(connection))
    }
}

fn unreachable(reason: String) -> CloseInfo {
    CloseInfo {
        by: Side::Local,
        code: UNREACHABLE,
        reason,
    }
}

/// One route in a race.
enum Entry {
    /// Not in this race.
    Out,
    /// To be started.
    Waits,
    Runs(Box<dyn Connection>),
    Failed(CloseInfo),
}

impl Entry {
    /// Turns a connection that has closed into its failure, and says whether it is open.
    fn look(&mut self) -> bool {
        let Entry::Runs(connection) = self else {
            return false;
        };
        match connection.state() {
            ConnectionState::Connecting => false,
            ConnectionState::Open => true,
            ConnectionState::Closed(why) => {
                *self = Entry::Failed(why);
                false
            }
        }
    }

    fn is_over(&self) -> bool {
        matches!(self, Entry::Out | Entry::Failed(_))
    }

    fn take(&mut self) -> Option<Box<dyn Connection>> {
        match std::mem::replace(self, Entry::Out) {
            Entry::Runs(connection) => Some(connection),
            _ => None,
        }
    }
}

struct Race {
    /// The address with its relay's pass.
    address: String,
    quic: Entry,
    socket: Entry,
    socket_connector: SharedConnector,
    /// When the WebSocket starts though QUIC has not failed.
    socket_starts: f64,
    /// When the WebSocket may win though QUIC has not failed.
    socket_may_win: f64,
    memory: Memory,
    waiting: Vec<(Channel, Vec<u8>)>,
}

/// How a look at a race ended it.
enum Outcome {
    Won(Route),
    Lost(CloseInfo),
}

impl Race {
    fn look(&mut self, now: f64) -> Option<Outcome> {
        if self.quic.look() {
            return Some(Outcome::Won(Route::Quic));
        }
        let quic_over = self.quic.is_over();
        if matches!(self.socket, Entry::Waits) && (quic_over || now >= self.socket_starts) {
            let started = self.socket_connector.borrow_mut().connect(&self.address);
            self.socket = match started {
                Ok(connection) => Entry::Runs(connection),
                Err(error) => Entry::Failed(unreachable(error.to_string())),
            };
        }
        if self.socket.look() && (quic_over || now >= self.socket_may_win) {
            return Some(Outcome::Won(Route::WebSocket));
        }
        if !(quic_over && self.socket.is_over()) {
            return None;
        }
        let gone = |entry: &mut Entry| match std::mem::replace(entry, Entry::Out) {
            Entry::Failed(why) => Some(why),
            _ => None,
        };
        Some(Outcome::Lost(
            match (gone(&mut self.quic), gone(&mut self.socket)) {
                (Some(quic), Some(socket)) => CloseInfo {
                    reason: format!("{}; and by WebSocket, {}", quic.reason, socket.reason),
                    ..quic
                },
                (Some(why), None) | (None, Some(why)) => why,
                (None, None) => unreachable("there was no way to try".to_owned()),
            },
        ))
    }
}

enum State {
    Racing(Race),
    Running(Box<dyn Connection>),
    Closed(CloseInfo),
}

/// A connection on the route that won, or on the way to one.
struct RoutedConnection {
    state: RefCell<State>,
    /// Kept closed until this is dropped, because letting go of one may wait a moment
    /// for its last packets, which a frame of the game must not.
    losers: RefCell<Vec<Box<dyn Connection>>>,
    clock: Clock,
    remote: String,
}

impl RoutedConnection {
    /// Takes a race one step on.
    fn look(&self) {
        let mut state = self.state.borrow_mut();
        let State::Racing(race) = &mut *state else {
            return;
        };
        let next = match race.look((self.clock)()) {
            None => return,
            Some(Outcome::Lost(why)) => State::Closed(why),
            Some(Outcome::Won(route)) => {
                let (winner, loser) = match route {
                    Route::Quic => (race.quic.take(), race.socket.take()),
                    Route::WebSocket => (race.socket.take(), race.quic.take()),
                };
                self.lose(loser);
                let mut winner = winner.expect("a route that is open runs");
                for (channel, bytes) in race.waiting.drain(..) {
                    // One that closed meanwhile says so itself.
                    let _ = winner.send(channel, &bytes);
                }
                race.memory.borrow_mut().won(route);
                State::Running(winner)
            }
        };
        *state = next;
    }

    fn lose(&self, connection: Option<Box<dyn Connection>>) {
        if let Some(mut connection) = connection {
            connection.close(0, "");
            self.losers.borrow_mut().push(connection);
        }
    }
}

impl Connection for RoutedConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        self.look();
        match self.state.get_mut() {
            State::Running(connection) => connection.send(channel, bytes),
            State::Closed(_) => Err(SendError::Closed),
            State::Racing(race) => {
                let max = match channel {
                    Channel::Reliable => crate::stream::MAX_MESSAGE,
                    Channel::Unreliable => NETWORK_MAX_DATAGRAM,
                };
                if bytes.len() > max {
                    let size = bytes.len();
                    return Err(SendError::TooLarge { size, max });
                }
                race.waiting.push((channel, bytes.to_vec()));
                Ok(())
            }
        }
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.look();
        match self.state.get_mut() {
            State::Running(connection) => connection.recv(channel),
            _ => None,
        }
    }

    fn state(&self) -> ConnectionState {
        self.look();
        match &*self.state.borrow() {
            State::Racing(_) => ConnectionState::Connecting,
            State::Running(connection) => connection.state(),
            State::Closed(why) => ConnectionState::Closed(why.clone()),
        }
    }

    fn close(&mut self, code: u32, reason: &str) {
        let closed = State::Closed(CloseInfo {
            by: Side::Local,
            code,
            reason: reason.to_owned(),
        });
        match self.state.get_mut() {
            State::Running(connection) => connection.close(code, reason),
            State::Closed(_) => {}
            State::Racing(race) => {
                let entries = [race.quic.take(), race.socket.take()];
                *self.state.get_mut() = closed;
                for entry in entries {
                    self.lose(entry);
                }
            }
        }
    }

    fn max_datagram_size(&self) -> usize {
        match &*self.state.borrow() {
            State::Running(connection) => connection.max_datagram_size(),
            _ => NETWORK_MAX_DATAGRAM,
        }
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }

    fn round_trip(&self) -> Option<f64> {
        match &*self.state.borrow() {
            State::Running(connection) => connection.round_trip(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A connection a test opens and closes by hand.
    #[derive(Clone)]
    struct Fake {
        state: Rc<RefCell<ConnectionState>>,
        sent: Rc<RefCell<Vec<Vec<u8>>>>,
    }

    impl Connection for Fake {
        fn send(&mut self, _: Channel, bytes: &[u8]) -> Result<(), SendError> {
            self.sent.borrow_mut().push(bytes.to_vec());
            Ok(())
        }
        fn recv(&mut self, _: Channel) -> Option<Vec<u8>> {
            None
        }
        fn state(&self) -> ConnectionState {
            self.state.borrow().clone()
        }
        fn close(&mut self, code: u32, reason: &str) {
            let mut state = self.state.borrow_mut();
            if !matches!(*state, ConnectionState::Closed(_)) {
                *state = ConnectionState::Closed(CloseInfo {
                    by: Side::Local,
                    code,
                    reason: reason.to_owned(),
                });
            }
        }
        fn max_datagram_size(&self) -> usize {
            NETWORK_MAX_DATAGRAM
        }
        fn remote_address(&self) -> &str {
            "fake"
        }
    }

    /// Hands out [`Fake`]s and keeps them for the test.
    #[derive(Clone, Default)]
    struct Fakes {
        made: Rc<RefCell<Vec<Fake>>>,
        refuses: bool,
    }

    impl Fakes {
        fn started(&self) -> usize {
            self.made.borrow().len()
        }
        fn set(&self, state: ConnectionState) {
            *self.made.borrow().last().unwrap().state.borrow_mut() = state;
        }
        fn open(&self) {
            self.set(ConnectionState::Open);
        }
        fn fail(&self, why: &str) {
            self.set(ConnectionState::Closed(unreachable(why.to_owned())));
        }
        fn sent(&self) -> Vec<Vec<u8>> {
            self.made.borrow().last().unwrap().sent.borrow().clone()
        }
        fn is_closed(&self) -> bool {
            self.made.borrow().last().unwrap().is_closed()
        }
    }

    impl Connector for Fakes {
        fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
            if self.refuses {
                return Err(ConnectError::Refused(address.to_owned()));
            }
            let fake = Fake {
                state: Rc::new(RefCell::new(ConnectionState::Connecting)),
                sent: Rc::default(),
            };
            self.made.borrow_mut().push(fake.clone());
            Ok(Box::new(fake))
        }
    }

    struct World {
        quic: Fakes,
        socket: Fakes,
        now: Rc<Cell<f64>>,
        connector: RoutedConnector,
    }

    fn world(choice: RouteChoice, last: Option<Route>, quic_refuses: bool) -> World {
        let quic = Fakes {
            refuses: quic_refuses,
            ..Fakes::default()
        };
        let socket = Fakes::default();
        let now = Rc::new(Cell::new(100.0));
        let clock = now.clone();
        World {
            connector: RoutedConnector::new(
                Box::new(quic.clone()),
                Box::new(socket.clone()),
                choice,
                last,
                move || clock.get(),
            ),
            quic,
            socket,
            now,
        }
    }

    const BOTH: &str = "quic://h:1/sha256:00?relay=ab";
    const TICKET: &[u8] = b"ticket";

    #[test]
    fn quic_that_opens_is_the_only_route_tried() {
        let mut w = world(RouteChoice::Automatic, None, false);
        let mut c = w.connector.connect(BOTH).unwrap();
        c.send(Channel::Reliable, TICKET).unwrap();
        w.now.set(100.9);
        assert_eq!(c.state(), ConnectionState::Connecting);
        w.quic.open();
        assert_eq!(c.state(), ConnectionState::Open);
        assert_eq!(
            (w.quic.sent(), w.socket.started()),
            (vec![TICKET.to_vec()], 0)
        );
        assert_eq!(c.remote_address(), "quic://h:1/sha256:00");
        assert_eq!(w.connector.memory.borrow().last(), Some(Route::Quic));
    }

    #[test]
    fn quic_that_goes_unanswered_starts_the_socket_after_its_head_start() {
        let mut w = world(RouteChoice::Automatic, None, false);
        let mut c = w.connector.connect(BOTH).unwrap();
        c.send(Channel::Reliable, TICKET).unwrap();
        w.now.set(100.0 + HEAD_START - 0.01);
        assert_eq!(
            (c.state(), w.socket.started()),
            (ConnectionState::Connecting, 0)
        );
        w.now.set(100.0 + HEAD_START);
        assert_eq!(
            (c.state(), w.socket.started()),
            (ConnectionState::Connecting, 1)
        );
        w.socket.open();
        assert_eq!(c.state(), ConnectionState::Open);
        // The ticket went by the winner alone, and the loser is closed.
        assert_eq!(w.socket.sent(), [TICKET.to_vec()]);
        assert_eq!(w.quic.sent(), Vec::<Vec<u8>>::new());
        assert!(w.quic.is_closed());
        assert_eq!(w.connector.memory.borrow().last(), Some(Route::WebSocket));
    }

    #[test]
    fn quic_wins_a_late_race_if_it_opens_first() {
        let mut w = world(RouteChoice::Automatic, None, false);
        let mut c = w.connector.connect(BOTH).unwrap();
        c.send(Channel::Reliable, TICKET).unwrap();
        w.now.set(102.0);
        c.state();
        w.quic.open();
        w.socket.open();
        assert_eq!(c.state(), ConnectionState::Open);
        assert_eq!(w.quic.sent(), [TICKET.to_vec()]);
        assert!(w.socket.is_closed() && w.socket.sent().is_empty());
    }

    #[test]
    fn quic_that_fails_starts_the_socket_at_once() {
        for refuses in [true, false] {
            let mut w = world(RouteChoice::Automatic, None, refuses);
            let c = w.connector.connect(BOTH).unwrap();
            if !refuses {
                w.quic.fail("no way");
            }
            c.state();
            assert_eq!(w.socket.started(), 1);
            w.socket.open();
            assert_eq!(c.state(), ConnectionState::Open);
        }
    }

    #[test]
    fn where_the_socket_won_last_both_start_at_once_and_quic_has_first_claim() {
        let mut w = world(RouteChoice::Automatic, Some(Route::WebSocket), false);
        let c = w.connector.connect(BOTH).unwrap();
        assert_eq!((w.quic.started(), w.socket.started()), (1, 1));
        w.socket.open();
        assert_eq!(c.state(), ConnectionState::Connecting);
        w.quic.open();
        assert_eq!(c.state(), ConnectionState::Open);
        assert!(w.socket.is_closed());
        assert_eq!(w.connector.memory.borrow().last(), Some(Route::Quic));

        let mut w = world(RouteChoice::Automatic, Some(Route::WebSocket), false);
        let c = w.connector.connect(BOTH).unwrap();
        w.socket.open();
        w.now.set(100.0 + FIRST_CLAIM);
        assert_eq!(c.state(), ConnectionState::Open);
        assert!(w.quic.is_closed());
    }

    #[test]
    fn both_failing_says_why_of_both() {
        let mut w = world(RouteChoice::Automatic, None, false);
        let mut c = w.connector.connect(BOTH).unwrap();
        w.quic.fail("nothing answered");
        c.state();
        w.socket.fail("it was refused");
        let ConnectionState::Closed(why) = c.state() else {
            panic!("closed");
        };
        assert_eq!(why.code, UNREACHABLE);
        assert_eq!(
            why.reason,
            "nothing answered; and by WebSocket, it was refused"
        );
        assert_eq!(c.send(Channel::Reliable, b"x"), Err(SendError::Closed));
        assert_eq!(w.connector.memory.borrow().last(), None);
    }

    #[test]
    fn one_route_alone_is_the_only_one_tried() {
        let mut w = world(RouteChoice::Only(Route::Quic), None, false);
        let c = w.connector.connect(BOTH).unwrap();
        w.now.set(110.0);
        c.state();
        assert_eq!((w.quic.started(), w.socket.started()), (1, 0));
        w.quic.fail("no");
        assert!(c.is_closed());

        let mut w = world(RouteChoice::Only(Route::WebSocket), None, false);
        w.connector.connect(BOTH).unwrap();
        assert_eq!((w.quic.started(), w.socket.started()), (0, 1));
        let error = w.connector.connect("quic://h:1/sha256:00").err().unwrap();
        assert!(error.to_string().contains("no WebSocket"), "{error}");

        // A server that offers no relay is reached over QUIC alone.
        let mut w = world(RouteChoice::Automatic, None, false);
        let c = w.connector.connect("quic://h:1/sha256:00").unwrap();
        w.now.set(110.0);
        c.state();
        assert_eq!((w.quic.started(), w.socket.started()), (1, 0));
    }

    #[test]
    fn closing_a_race_closes_every_entry() {
        let mut w = world(RouteChoice::Automatic, Some(Route::WebSocket), false);
        let mut c = w.connector.connect(BOTH).unwrap();
        c.close(3, "stop");
        assert!(w.quic.is_closed() && w.socket.is_closed());
        w.quic.made.borrow_mut().clear();
        let ConnectionState::Closed(why) = c.state() else {
            panic!("closed");
        };
        assert_eq!((why.code, why.reason.as_str()), (3, "stop"));
    }

    #[test]
    fn a_setting_names_a_choice() {
        assert_eq!(RouteChoice::parse("auto"), Some(RouteChoice::Automatic));
        for route in [Route::Quic, Route::WebSocket] {
            let choice = RouteChoice::parse(route.name());
            assert_eq!(choice, Some(RouteChoice::Only(route)));
        }
        assert_eq!(RouteChoice::parse("udp"), None);
    }
}
