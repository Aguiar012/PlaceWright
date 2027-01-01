//! Checks of what a host sees of a game and does to it.

use super::*;
use crate::coordinator::ticket::fake::NOW;
use crate::{
    Destination, Exit, HostedMachine, MachineLoad, PlayerLoad, Ready, ServerLoad, ServerOrder,
    ServerState, TaskId, TaskOutcome, Teleport, ORDER_LIMIT_MS,
};

fn later(ms: u64) {
    NOW.set(NOW.get() + ms);
}

/// The one outcome that has come, which is the task's.
fn outcome(coordinator: &mut InProcessCoordinator, task: TaskId) -> TaskOutcome {
    let mut outcomes = coordinator.outcomes();
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    assert_eq!(outcomes[0].task, task);
    outcomes.remove(0)
}

fn why(outcome: &TaskOutcome) -> &str {
    assert!(outcome.done.is_empty() && !outcome.is_done(), "{outcome:?}");
    &outcome.failed[0].1
}

fn load(players: &[i64]) -> ServerLoad {
    let player = |&user| PlayerLoad {
        user: UserId(user),
        ping_ms: Some(20),
        seconds_in: 5,
        relayed: false,
    };
    ServerLoad {
        steps_per_second: 60.0,
        players: players.iter().map(player).collect(),
        ..ServerLoad::default()
    }
}

#[test]
fn a_kick_goes_to_the_server_the_user_plays_in_and_its_answer_comes_back() {
    let (mut coordinator, started) = coordinator(1);
    join(&mut coordinator, 1);
    let bob = join(&mut coordinator, 2).server;
    let task = coordinator.kick(GAME, UserId(2), "Enough");
    let ordered = started.ordered();
    let kick = ServerOrder::Kick {
        user: UserId(2),
        message: "Enough".to_owned(),
    };
    assert_eq!(ordered, [(bob, ordered[0].1, kick)]);
    coordinator.poll();
    assert!(coordinator.outcomes().is_empty());
    // Another server's answer, or to another number, is not this one's.
    coordinator.done(GAME, ServerId(1), ordered[0].1, &Ok(()));
    coordinator.done(GAME, bob, ordered[0].1 + 1, &Ok(()));
    assert!(coordinator.outcomes().is_empty());
    coordinator.done(GAME, bob, ordered[0].1, &Ok(()));
    let came = outcome(&mut coordinator, task);
    assert_eq!((came.is_done(), came.done), (true, vec![bob]));
    // Each outcome comes once.
    coordinator.done(GAME, bob, ordered[0].1, &Ok(()));
    assert!(coordinator.outcomes().is_empty());

    let task = coordinator.kick(GAME, UserId(9), "");
    assert!(why(&outcome(&mut coordinator, task)).contains("user 9 is not playing"));
    let long = "é".repeat(crate::LONGEST_WORDS + 1);
    let task = coordinator.kick(GAME, UserId(2), &long);
    assert!(why(&outcome(&mut coordinator, task)).contains("250 characters"));
    assert!(started.ordered().is_empty());
}

#[test]
fn everyone_of_a_list_is_kicked_and_those_who_do_not_play_are_passed_over() {
    let (mut coordinator, started) = coordinator(1);
    for user in 1..=3 {
        join(&mut coordinator, user);
    }
    let users = [UserId(1), UserId(3), UserId(8)];
    let task = coordinator.kick_all(GAME, &users, "Bye");
    let ordered = started.ordered();
    assert_eq!(ordered.len(), 2);
    coordinator.done(GAME, ordered[0].0, ordered[0].1, &Ok(()));
    assert!(coordinator.outcomes().is_empty());
    let no = Err("gone".to_owned());
    coordinator.done(GAME, ordered[1].0, ordered[1].1, &no);
    let came = outcome(&mut coordinator, task);
    assert_eq!(came.done, [ordered[0].0]);
    assert_eq!(came.failed, [(Some(ordered[1].0), "gone".to_owned())]);
    let task = coordinator.kick_all(GAME, &[UserId(8)], "Bye");
    assert!(outcome(&mut coordinator, task).is_done());
}

#[test]
fn an_announcement_goes_to_one_server_or_to_all() {
    let (mut coordinator, started) = coordinator(1);
    let ada = join(&mut coordinator, 1).server;
    let bob = join(&mut coordinator, 2).server;
    let to = |started: &Started| -> Vec<ServerId> {
        started.ordered().iter().map(|ordered| ordered.0).collect()
    };
    coordinator.announce(GAME, None, "Hello");
    assert_eq!(to(&started), [ada, bob]);
    coordinator.announce(GAME, Some(bob), "Hello");
    assert_eq!(to(&started), [bob]);
    assert!(coordinator.outcomes().is_empty());
    let task = coordinator.announce(GAME, Some(ServerId(9)), "Hello");
    assert!(why(&outcome(&mut coordinator, task)).contains("no such server"));
    let task = coordinator.announce(GAME, None, " \n");
    assert!(why(&outcome(&mut coordinator, task)).contains("nothing to announce"));
}

#[test]
fn a_task_is_answered_when_its_server_is_silent_stops_or_is_lost() {
    let (mut coordinator, started) = coordinator(1);
    let ada = join(&mut coordinator, 1).server;
    let bob = join(&mut coordinator, 2).server;
    let task = coordinator.kick(GAME, UserId(1), "");
    later(ORDER_LIMIT_MS - 1);
    coordinator.poll();
    assert!(coordinator.outcomes().is_empty());
    later(1);
    coordinator.poll();
    assert!(why(&outcome(&mut coordinator, task)).contains("in time"));

    let task = coordinator.kick(GAME, UserId(1), "");
    started.end(ada, Ok(()));
    coordinator.poll();
    assert!(why(&outcome(&mut coordinator, task)).contains("stopped first"));
    let task = coordinator.kick(GAME, UserId(2), "");
    started.end(bob, Err("it fell over".to_owned()));
    coordinator.poll();
    assert!(why(&outcome(&mut coordinator, task)).contains("it fell over"));
}

#[test]
fn a_draining_server_is_sent_nobody_by_any_way_and_stops_once_empty() {
    let (mut coordinator, started) = coordinator(5);
    // What keeps an empty server does not keep one that drains.
    coordinator.set_when_empty(GAME, PLACE, WhenEmpty::Keep);
    let first = join(&mut coordinator, 1).server;
    let other = coordinator.start_server_of(GAME, PLACE);
    coordinator.poll();
    let other = outcome(&mut coordinator, other).done[0];
    let task = coordinator.drain(GAME, first);
    let (server, number, order) = started.ordered().remove(0);
    let seated = vec![UserId(1)];
    assert_eq!((server, order), (first, ServerOrder::Drain { seated }));
    coordinator.done(GAME, first, number, &Ok(()));
    assert!(outcome(&mut coordinator, task).is_done());
    assert!(coordinator.servers(GAME)[0].draining);

    assert_eq!(join(&mut coordinator, 2).server, other);
    // Nor is one who was in it given it again.
    assert_eq!(join(&mut coordinator, 1).server, other);
    let job = coordinator.servers(GAME)[0].job.clone();
    let mut teleport = Teleport {
        place: PLACE,
        to: Destination::Server(job),
        players: vec![user(2)],
        spawn: String::new(),
        data: None,
        by_server: true,
    };
    assert!(coordinator.teleport(GAME, other, &teleport).is_err());
    teleport.to = Destination::Public;
    let went = coordinator.teleport(GAME, other, &teleport).unwrap();
    assert_ne!(went.seats[0].1.server, first);

    coordinator.leave(GAME, first, UserId(1));
    assert!(coordinator.servers(GAME)[0].closing);
    coordinator.poll();
    assert!(coordinator.servers(GAME).iter().all(|s| s.server != first));
    assert_eq!(coordinator.crashes().count(), 0);
}

#[test]
fn a_reserved_link_leads_past_a_draining_server() {
    let (mut coordinator, _started) = coordinator(5);
    let from = join(&mut coordinator, 1).server;
    join(&mut coordinator, 2);
    let mut teleport = Teleport {
        place: PLACE,
        to: Destination::NewReserved,
        players: vec![user(1)],
        spawn: String::new(),
        data: None,
        by_server: true,
    };
    let went = coordinator.teleport(GAME, from, &teleport).unwrap();
    let reserved = went.seats[0].1.server;
    coordinator.drain(GAME, reserved);
    teleport.to = Destination::Code(went.access_code);
    teleport.players = vec![user(2)];
    let went = coordinator.teleport(GAME, from, &teleport).unwrap();
    assert_ne!(went.seats[0].1.server, reserved);
}

#[test]
fn an_empty_server_that_drains_stops_at_once() {
    let (mut coordinator, started) = coordinator(5);
    coordinator.set_when_empty(GAME, PLACE, WhenEmpty::KeepOne);
    let ready = coordinator.start_ready(GAME, PLACE).unwrap().unwrap();
    let task = coordinator.drain(GAME, ready);
    assert!(outcome(&mut coordinator, task).is_done());
    assert!(started.ordered().is_empty());
    assert!(coordinator.servers(GAME)[0].closing);
}

#[test]
fn a_draining_server_does_not_wait_for_a_player_who_never_came() {
    let (mut coordinator, _started) = coordinator(5);
    let server = join(&mut coordinator, 1).server;
    coordinator.drain(GAME, server);
    coordinator.load(GAME, server, &load(&[]));
    coordinator.poll();
    assert!(!coordinator.servers(GAME)[0].closing, "on the way, maybe");
    later(60_000);
    coordinator.poll();
    assert!(!coordinator.servers(GAME)[0].closing, "the report is old");
    coordinator.load(GAME, server, &load(&[1]));
    coordinator.poll();
    assert!(!coordinator.servers(GAME)[0].closing, "the player is in");
    coordinator.load(GAME, server, &load(&[]));
    coordinator.poll();
    assert!(coordinator.servers(GAME)[0].closing);
}

#[test]
fn a_server_that_is_stopped_hears_what_to_tell_its_players_first() {
    let (mut coordinator, started) = coordinator(5);
    let server = join(&mut coordinator, 1).server;
    let task = coordinator.stop_server(GAME, server, "Back at nine");
    let message = "Back at nine".to_owned();
    let (_, _, order) = started.ordered().remove(0);
    assert_eq!(order, ServerOrder::Close { message });
    let hosted = &coordinator.hosted_servers(GAME)[0];
    assert_eq!(hosted.state, ServerState::Stopping);
    // It has gone before its answer came, as it was to.
    coordinator.poll();
    assert!(outcome(&mut coordinator, task).is_done());
    let task = coordinator.stop_server(GAME, server, "");
    assert!(why(&outcome(&mut coordinator, task)).contains("no such server"));
}

#[test]
fn a_server_is_started_for_a_place_without_waiting() {
    let (mut coordinator, started) = coordinator(5);
    started.set_ready(Ready::NotYet);
    let task = coordinator.start_server_of(GAME, PLACE);
    coordinator.poll();
    assert!(coordinator.outcomes().is_empty());
    let hosted = &coordinator.hosted_servers(GAME)[0];
    assert_eq!(hosted.state, ServerState::Starting);
    assert!(coordinator.servers(GAME).is_empty(), "nobody is sent to it");
    started.set_ready(Ready::Yes);
    coordinator.poll();
    let server = outcome(&mut coordinator, task).done[0];
    let hosted = &coordinator.hosted_servers(GAME)[0];
    assert_eq!(
        (hosted.record.server, hosted.state),
        (server, ServerState::Running)
    );
    assert_eq!(join(&mut coordinator, 1).server, server);

    // One that does not start is told of, and counted.
    started.set_ready(Ready::Again("its port is taken".to_owned()));
    let task = coordinator.start_server_of(GAME, PLACE);
    for _ in 0..3 {
        coordinator.poll();
    }
    assert!(why_one(&mut coordinator, task).contains("its port is taken"));
    assert_eq!(started.specs().len(), 4, "it was tried three times");
    assert_eq!(coordinator.crashes().count(), 1);
    let task = coordinator.start_server_of(GAME, PlaceId(99));
    assert!(why(&outcome(&mut coordinator, task)).contains("no such place"));
}

fn why_one(coordinator: &mut InProcessCoordinator, task: TaskId) -> String {
    why(&outcome(coordinator, task)).to_owned()
}

#[test]
fn a_host_sees_each_server_with_its_players_and_what_they_say() {
    let (mut coordinator, started) = coordinator(5);
    let server = join(&mut coordinator, 1).server;
    join(&mut coordinator, 2);
    started.move_to(server, "quic://play.example:50001/sha256:ab");
    coordinator.poll();
    later(10);
    coordinator.load(GAME, server, &load(&[1]));
    coordinator.load(GAME, ServerId(9), &load(&[]));
    let hosted = coordinator.hosted_servers(GAME);
    assert_eq!(hosted.len(), 1);
    let hosted = &hosted[0];
    assert_eq!((hosted.port, hosted.agent), (Some(50001), None));
    assert_eq!(hosted.heard_ms, Some(hosted.started_ms + 10));
    assert_eq!(hosted.load, Some(load(&[1])));
    let players: Vec<_> = hosted
        .players
        .iter()
        .map(|p| (p.user.name.as_str(), p.load.is_some()))
        .collect();
    assert_eq!(players, [("User1", true), ("User2", false)]);
    coordinator.leave(GAME, server, UserId(2));
    assert!(!coordinator.hosting.knows(UserId(2)));
    assert!(coordinator.hosting.knows(UserId(1)));
}

#[test]
fn servers_that_end_badly_are_kept_with_the_time_and_why() {
    let (mut coordinator, started) = coordinator(1);
    let ada = join(&mut coordinator, 1).server;
    let bob = join(&mut coordinator, 2).server;
    started.end(ada, Err("it fell over".to_owned()));
    started.end(bob, Ok(()));
    later(7);
    coordinator.poll();
    let crashes: Vec<_> = coordinator.crashes().cloned().collect();
    assert_eq!(crashes.len(), 1);
    let crash = &crashes[0];
    assert_eq!((crash.server, crash.players), (ada, 1));
    assert_eq!((crash.at_ms, &*crash.why), (NOW.get(), "it fell over"));
    // The same exit told again is not another.
    coordinator.report(&ServerReport {
        game: GAME,
        server: ada,
        exit: Exit::Failed("it fell over".to_owned()),
    });
    assert_eq!(coordinator.crashes().count(), 1);
}

/// An agent that takes everything and answers nothing, until it is lost.
struct Agent(std::rc::Rc<std::cell::Cell<bool>>);

impl Launcher for Agent {
    fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError> {
        Ok(ServerAddress(format!("agent:{}", spec.server)))
    }
    fn begin(&mut self, _: &ServerSpec) -> Result<(), LaunchError> {
        Ok(())
    }
    fn begun(&mut self) -> Vec<crate::Started> {
        Vec::new()
    }
    fn order(&mut self, _: GameId, _: ServerId, _: u64, _: &ServerOrder) -> Result<(), String> {
        Ok(())
    }
    fn machine(&self) -> Option<HostedMachine> {
        Some(HostedMachine {
            agent: Some(4),
            ..HostedMachine::default()
        })
    }
    fn stop(&mut self, _: GameId, _: ServerId) -> Result<(), LaunchError> {
        Ok(())
    }
    fn tell(&mut self, _: GameId, _: ServerId, _: u64, _: &ServerReply) {}
    fn servers(&self) -> Vec<crate::ServerStatus> {
        Vec::new()
    }
    fn report_to(&mut self, _: crate::ReportSink) {}
    fn watch(&mut self) {}
    fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
        match self.0.get() {
            true => Err(Unreachable),
            false => Ok(Vec::new()),
        }
    }
}

#[test]
fn what_an_agent_was_doing_when_it_was_lost_is_told() {
    let lost = std::rc::Rc::default();
    let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
    coordinator.add_place(GAME, PLACE, 5);
    coordinator.add_launcher(Box::new(Agent(std::rc::Rc::clone(&lost))));
    coordinator.watch_machine(Box::new(|| {
        Some(MachineLoad {
            processor: 0.5,
            ..MachineLoad::default()
        })
    }));
    let server = join(&mut coordinator, 1).server;
    assert_eq!(coordinator.hosted_servers(GAME)[0].agent, Some(4));
    let machines = coordinator.machines();
    assert_eq!(machines.len(), 2);
    assert_eq!(machines[0].load.unwrap().processor, 0.5);
    assert_eq!((machines[1].agent, machines[1].servers), (Some(4), 1));

    let kick = coordinator.kick(GAME, UserId(1), "");
    let start = coordinator.start_server_of(GAME, PLACE);
    coordinator.poll();
    assert!(coordinator.outcomes().is_empty());
    lost.set(true);
    coordinator.poll();
    let outcomes = coordinator.outcomes();
    assert_eq!(outcomes.len(), 2, "{outcomes:?}");
    for (task, says) in [(kick, "no longer answers"), (start, "does not answer")] {
        let came = outcomes.iter().find(|came| came.task == task).unwrap();
        assert!(why(came).contains(says), "{came:?}");
    }
    let crashes: Vec<_> = coordinator.crashes().collect();
    assert_eq!(crashes.len(), 2);
    assert_eq!((crashes[0].server, crashes[0].agent), (server, Some(4)));
    assert_eq!(coordinator.machines().len(), 1);
}
