//! What a host does to a running game, from the coordinator to what players see: with game
//! servers of the coordinator's own machine, as `run` has, and with an agent's.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use placewright_http::agent::AgentSecret;
use placewright_native::machine;
use placewright_quic::QuicConnector;
use placewright_replication::{close, ToServer};
use placewright_roles::{
    Coordinator, GameId, HostedServer, InProcessCoordinator, InProcessLauncher, JoinRequest,
    PlaceId, ServerId, ServerState, TaskId, UserId, UserRecord, WhenEmpty, BUILD_ID,
};
use placewright_server::agents::Agents;
use placewright_server::face::{Face, Files};
use placewright_server::hearing::Hearing;
use placewright_testkit::process::{build_folder, folder, Process, PATIENCE};
use placewright_ticket::{wall_clock, TicketSigner};
use placewright_transport::{encode, Channel, CloseInfo, Connection, ConnectionState, Connector};

use super::child::{self, ChildSetup};

const GAME: GameId = GameId(0);
const PLACE: PlaceId = PlaceId(0);

const EMPTY: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

fn program() -> PathBuf {
    build_folder().join(format!(
        "placewright-server{}",
        std::env::consts::EXE_SUFFIX
    ))
}

/// A folder of the test's own with an empty place in it.
fn place(name: &str) -> (PathBuf, String) {
    let dir = folder(build_folder().join("server-tests"), "hosting", name);
    let place = dir.join("place.rbxlx");
    std::fs::write(&place, EMPTY).unwrap();
    (dir, place.to_str().unwrap().to_owned())
}

/// A coordinator with no launcher, as the commands make one.
fn coordinator(dir: &Path) -> InProcessCoordinator {
    let signer = TicketSigner::generate(wall_clock()).unwrap();
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    coordinator.add_place(GAME, PLACE, 10);
    // A server that drains stops all the same.
    coordinator.set_when_empty(GAME, PLACE, WhenEmpty::Keep);
    let watched = machine::watch(dir);
    coordinator.watch_machine(Box::new(move || watched.last()));
    coordinator
}

/// The coordinator, and what its thread does each turn besides polling it.
struct Game {
    coordinator: Hearing<InProcessCoordinator>,
    each_turn: Box<dyn FnMut(&mut InProcessCoordinator)>,
}

impl Game {
    /// Runs the coordinator's thread until `get` gives something.
    fn until<T>(&mut self, what: &str, mut get: impl FnMut(&mut Self) -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            (self.each_turn)(self.coordinator.inner());
            self.coordinator.poll();
            if let Some(got) = get(self) {
                return got;
            }
            assert!(started.elapsed() < PATIENCE, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits for what came of a task, which must have been done.
    fn done(&mut self, task: TaskId) -> ServerId {
        let mut came = self.until("an outcome", |game| {
            let outcomes = game.coordinator.inner().outcomes();
            outcomes.into_iter().find(|outcome| outcome.task == task)
        });
        assert!(came.is_done(), "{came:?}");
        came.done.remove(0)
    }

    fn server(&mut self, server: ServerId) -> Option<HostedServer> {
        let all = self.coordinator.inner().hosted_servers(GAME);
        all.into_iter()
            .find(|hosted| hosted.record.server == server)
    }

    fn join(&mut self, user: i64) -> (ServerId, Player) {
        let request = JoinRequest {
            game: GAME,
            place: PLACE,
            user: UserRecord {
                user: UserId(user),
                name: format!("User{user}"),
                display_name: format!("User {user}"),
            },
        };
        let answer = self.coordinator.join(&request).unwrap();
        let connection = QuicConnector::new().connect(&answer.address.0).unwrap();
        let mut player = Player(connection);
        let join = ToServer::Join {
            build_id: BUILD_ID.to_owned(),
            ticket: answer.ticket.0,
            data: Vec::new(),
            locale: "en-us".to_owned(),
            platform: 0,
        };
        self.until("connected", |_| {
            (player.0.state() == ConnectionState::Open).then_some(())
        });
        let join = encode(&join).unwrap();
        player.0.send(Channel::Reliable, &join).unwrap();
        self.until("let in", |_| player.0.recv(Channel::Reliable));
        (answer.server, player)
    }
}

struct Player(Box<dyn Connection>);

impl Player {
    /// Whether it has been sent those words, among what has come.
    fn is_told(&mut self, words: &str) -> Option<()> {
        let mut told = None;
        while let Some(message) = self.0.recv(Channel::Reliable) {
            let found = message
                .windows(words.len())
                .any(|at| at == words.as_bytes());
            told = told.or(found.then_some(()));
        }
        told
    }

    /// Why it was disconnected, once it has been: what the client shows its player.
    fn closed(&mut self) -> Option<CloseInfo> {
        while self.0.recv(Channel::Reliable).is_some() {}
        match self.0.state() {
            ConnectionState::Closed(why) => Some(why),
            _ => None,
        }
    }
}

/// Everything a host does, with what players see of it. The servers run on `agent`'s
/// machine.
fn host(game: &mut Game, agent: Option<u64>) {
    let (first, mut ada) = game.join(1);
    let (_, mut bob) = game.join(2);

    // How the server and the players are doing arrives by itself.
    let seen = game.until("a report with both players", |game| {
        let hosted = game.server(first)?;
        let all = hosted.players.iter().all(|player| player.load.is_some());
        (all && hosted.players.len() == 2).then_some(hosted)
    });
    let load = seen.load.unwrap();
    assert!(load.steps_per_second > 1.0, "{load:?}");
    assert!(load.memory > 1_000_000, "{load:?}");
    let ada_is = &seen.players[0];
    assert_eq!(ada_is.user.name, "User1");
    let player = ada_is.load.as_ref().unwrap();
    assert!(player.ping_ms.is_some() && !player.relayed, "{player:?}");
    assert_eq!((seen.agent, seen.state), (agent, ServerState::Running));
    assert!(seen.port.is_some() && seen.started_ms > 0);
    game.until("the machine was looked at", |game| {
        let machines = game.coordinator.inner().machines();
        let on = machines.iter().find(|machine| machine.agent == agent)?;
        assert_eq!(on.servers, 1);
        on.load.filter(|load| load.memory_total > 0)
    });

    let words = "Back at \"nine\"\nstop";
    let task = game.coordinator.inner().announce(GAME, None, words);
    game.done(task);
    for player in [&mut ada, &mut bob] {
        game.until("told the announcement", |_| player.is_told(words));
    }

    let task = game
        .coordinator
        .inner()
        .kick(GAME, UserId(1), "No\nrunning.");
    assert_eq!(game.done(task), first);
    let why = game.until("kicked", |_| ada.closed());
    assert_eq!((why.code, &*why.reason), (close::KICKED, "No\nrunning."));
    game.until("only Bob is left", |game| {
        let players = game.server(first)?.record.players;
        (players == [UserId(2)]).then_some(())
    });

    let task = game.coordinator.inner().drain(GAME, first);
    assert_eq!(game.done(task), first);
    let (second, mut cid) = game.join(3);
    assert_ne!(second, first);
    assert!(game.server(first).unwrap().record.draining);
    assert!(bob.closed().is_none(), "who is in plays on");
    bob.0.close(0, "bye");
    game.until("the drained server is gone", |game| {
        game.server(first).is_none().then_some(())
    });

    let coordinator = game.coordinator.inner();
    let task = coordinator.stop_server(GAME, second, "Repairs until noon");
    let why = game.until("stopped", |_| cid.closed());
    assert_eq!(
        (why.code, &*why.reason),
        (close::SHUT_DOWN, "Repairs until noon")
    );
    assert_eq!(game.done(task), second);
    game.until("the stopped server is gone", |game| {
        game.server(second).is_none().then_some(())
    });

    let begun = Instant::now();
    let task = game.coordinator.inner().start_server_of(GAME, PLACE);
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "it waits for none"
    );
    let third = game.done(task);
    assert_eq!(game.server(third).unwrap().state, ServerState::Running);
    let crashes: Vec<_> = game.coordinator.inner().crashes().collect();
    assert!(crashes.is_empty(), "{crashes:?}");
}

#[test]
fn a_host_runs_game_servers_of_the_coordinators_own_machine() {
    let (dir, place) = place("run");
    let (tell, notices) = mpsc::channel();
    let setup = ChildSetup {
        program: program(),
        place,
        save: dir.join("save"),
        bind: "127.0.0.1".to_owned(),
        host: None,
        server_scripts: Vec::new(),
        data_url: None,
        redis_url: None,
        payments: None,
        outside: placewright_web::Settings::default(),
        tap: None,
    };
    let bind = [127, 0, 0, 1].into();
    let starts = |start| child::starter(setup.clone(), bind, None, tell.clone(), start);
    let launcher = InProcessLauncher::new(starts(child::start)).with_begin(starts(child::begin));
    let mut coordinator = coordinator(&dir);
    coordinator.add_launcher(Box::new(launcher));
    let mut game = Game {
        coordinator: Hearing::new(coordinator, notices),
        each_turn: Box::new(|_| {}),
    };
    host(&mut game, None);
}

#[test]
fn a_host_runs_game_servers_of_an_agents_machine() {
    let (dir, place) = place("agent");
    let secret = dir.join("agent-secret");
    let (key, _) = AgentSecret::load_or_make(&secret).unwrap();
    let (tell, notices) = mpsc::channel();
    let agents = Agents::new(key, tell, Duration::from_secs(10));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (ask, _asks) = mpsc::channel();
    let on = Some(agents.clone());
    let mut face =
        Face::serve(listener, None, ask, Files::default(), Vec::new(), on, None).unwrap();
    let agent = Process::start(
        std::process::Command::new(program())
            .args(["agent", &place, "--coordinator", &url, "--agent-secret"])
            .arg(&secret)
            .arg("--save")
            .arg(dir.join("save")),
    );
    let mut game = Game {
        coordinator: Hearing::new(coordinator(&dir), notices),
        each_turn: Box::new(move |coordinator| {
            for launcher in agents.joined() {
                coordinator.add_launcher(launcher);
            }
        }),
    };
    game.until("an agent", |game| {
        (game.coordinator.inner().machines().len() == 2).then_some(())
    });
    host(&mut game, Some(1));
    agent.stop();
    face.stop();
}
