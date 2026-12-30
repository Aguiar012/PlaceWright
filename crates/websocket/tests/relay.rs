//! The relay over a path that is slow, stops or is cut, and what each end hears.

mod world;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use placewright_transport::close::{TIMED_OUT, UNREACHABLE};
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until, Pair};
use placewright_transport::{Channel, Connection, Connector, Listener, Side};

/// Sends the client 100 kB/s of datagrams, each saying when it was sent, for `seconds`,
/// and gives how old each was when the client took it.
fn play(
    server: &mut dyn Connection,
    client: &mut dyn Connection,
    began: Instant,
    seconds: f64,
) -> Vec<f64> {
    let mut ages = Vec::new();
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < until {
        let mut bytes = vec![0; 1000];
        bytes[..8].copy_from_slice(&began.elapsed().as_secs_f64().to_le_bytes());
        server.send(Channel::Unreliable, &bytes).unwrap();
        std::thread::sleep(Duration::from_millis(10));
        while let Some(bytes) = client.recv(Channel::Unreliable) {
            let sent = f64::from_le_bytes(bytes[..8].try_into().unwrap());
            ages.push(began.elapsed().as_secs_f64() - sent);
        }
        assert!(!client.is_closed() && !server.is_closed());
    }
    ages
}

/// Both ends of a connection whose client has sent its join.
fn joined() -> (Pair, world::World) {
    let (mut pair, world) = world::pair();
    pair.client.send(Channel::Reliable, b"join").unwrap();
    assert_eq!(recv_wait(&mut *pair.server, Channel::Reliable), b"join");
    (pair, world)
}

fn oldest(ages: &[f64]) -> f64 {
    ages.iter().copied().fold(0.0, f64::max)
}

#[test]
fn a_slow_path_drops_old_datagrams_and_its_delay_does_not_grow() {
    let (mut pair, world) = joined();
    let began = Instant::now();
    // A quarter of what the game sends.
    world.link.rate.store(25_000, Ordering::SeqCst);
    play(&mut *pair.server, &mut *pair.client, began, 3.0);
    let ages = play(&mut *pair.server, &mut *pair.client, began, 4.0);
    assert!(oldest(&ages) < 0.8, "{}", oldest(&ages));
    assert!(ages.len() > 50, "{} arrived", ages.len());
    // A reliable message still arrives, though datagrams never stop.
    pair.server.send(Channel::Reliable, &[9; 5000]).unwrap();
    play(&mut *pair.server, &mut *pair.client, began, 1.5);
    let arrived = pair.client.recv(Channel::Reliable);
    assert!(
        arrived == Some(vec![9; 5000]),
        "the reliable message arrived"
    );
    // Once the path is quick again nothing is late or lost.
    world.link.rate.store(0, Ordering::SeqCst);
    play(&mut *pair.server, &mut *pair.client, began, 1.5);
    let ages = play(&mut *pair.server, &mut *pair.client, began, 1.0);
    assert!(oldest(&ages) < 0.15, "{}", oldest(&ages));
    assert!(ages.len() > 50, "{} arrived", ages.len());
}

#[test]
fn a_path_that_stalls_for_a_while_brings_nothing_old_after() {
    let (mut pair, world) = joined();
    let began = Instant::now();
    play(&mut *pair.server, &mut *pair.client, began, 1.0);
    world.link.stalled.store(true, Ordering::SeqCst);
    let crossed = world.link.crossed.load(Ordering::SeqCst);
    let ages = play(&mut *pair.server, &mut *pair.client, began, 4.0);
    assert!(ages.len() < 10);
    world.link.stalled.store(false, Ordering::SeqCst);
    // What was under way when it stalled comes at once, and then only what is new.
    play(&mut *pair.server, &mut *pair.client, began, 0.5);
    let waited = world.link.crossed.load(Ordering::SeqCst) - crossed;
    assert!(waited < 200_000, "{waited} bytes of 400000 waited");
    let ages = play(&mut *pair.server, &mut *pair.client, began, 1.5);
    assert!(oldest(&ages) < 0.15, "{}", oldest(&ages));
    assert!(ages.len() > 80, "{} arrived", ages.len());
}

#[test]
fn a_path_that_goes_dead_closes_both_ends() {
    let (pair, world) = joined();
    world.link.stalled.store(true, Ordering::SeqCst);
    let began = Instant::now();
    let at_client = closed_wait(&*pair.client);
    assert_eq!((at_client.by, at_client.code), (Side::Local, TIMED_OUT));
    let at_server = closed_wait(&*pair.server);
    assert_eq!(at_server.code, TIMED_OUT);
    let took = began.elapsed().as_secs_f64();
    assert!((8.0..14.0).contains(&took), "{took}");
}

#[test]
fn an_idle_connection_lives() {
    let (mut pair, _world) = joined();
    std::thread::sleep(Duration::from_secs(13));
    assert!(!pair.client.is_closed() && !pair.server.is_closed());
    pair.client.send(Channel::Reliable, b"still here").unwrap();
    let heard = recv_wait(&mut *pair.server, Channel::Reliable);
    assert_eq!(heard, b"still here");
}

#[test]
fn the_round_trip_is_of_the_whole_way() {
    let (pair, _world) = joined();
    wait_until("both to measure it", || {
        pair.client.round_trip().is_some() && pair.server.round_trip().is_some()
    });
    assert!(pair.client.round_trip().unwrap() < 1.0);
}

#[test]
fn a_client_that_asks_for_nothing_is_let_go() {
    let mut world = world::world_with(Duration::from_millis(300));
    let client = world.connector.connect(&world.address).unwrap();
    let why = closed_wait(&*client);
    assert_eq!((why.by, why.code), (Side::Remote, UNREACHABLE));
    assert_eq!(world.joined.load(Ordering::SeqCst), 0);

    // One that sends its join is carried on.
    let mut client = world.connector.connect(&world.address).unwrap();
    client.send(Channel::Reliable, b"join").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert!(!client.is_closed());
    assert_eq!(world.joined.load(Ordering::SeqCst), 1);
}

#[test]
fn a_coordinator_that_is_not_there_or_is_no_relay_is_an_error_in_words() {
    let mut world = world::world();
    let without = world.listener.address().to_owned();
    assert!(world.connector.connect(&without).is_err());

    let port = {
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        gone.local_addr().unwrap().port()
    };
    let mut nowhere = placewright_websocket::WebSocketConnector::new("127.0.0.1", port, None);
    let client = nowhere.connect(&world.address).unwrap();
    let why = closed_wait(&*client);
    assert_eq!((why.by, why.code), (Side::Local, UNREACHABLE));
    assert!(why.reason.contains("cannot connect"), "{}", why.reason);
}
