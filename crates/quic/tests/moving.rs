//! A client whose network changes while it is connected, as a phone's does between Wi-Fi and
//! mobile data: the server hears it from another address from then on, or nothing passes for
//! a while.

use std::time::{Duration, Instant};

use placewright_quic::{QuicConfig, QuicConnection, QuicConnector, QuicListener, ServerIdentity};
use placewright_testkit::network::Network;
use placewright_transport::close::TIMED_OUT;
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until};
use placewright_transport::{Channel, Connection, Listener};

/// Timings short enough for a test to see them run out, and long enough for a busy machine.
fn quick() -> QuicConfig {
    QuicConfig {
        idle_timeout: Duration::from_secs(3),
        keep_alive_interval: Duration::from_millis(150),
        close_linger: Duration::from_millis(300),
        ..QuicConfig::default()
    }
}

fn connected(config: QuicConfig) -> (QuicListener, Network, QuicConnection, QuicConnection) {
    let identity = ServerIdentity::generate().unwrap();
    let mut listener = QuicListener::bind("127.0.0.1:0", &identity, config).unwrap();
    let network = Network::to(listener.address());
    let client = QuicConnector::with_config(config)
        .connect_quic(&network.address)
        .unwrap();
    let mut server = None;
    wait_until("the server to accept", || {
        server = listener.accept_quic();
        server.is_some()
    });
    (listener, network, client, server.unwrap())
}

/// Sends from each end to the other on both channels, and hears it all.
fn talk(client: &mut QuicConnection, server: &mut QuicConnection, words: &str) {
    let words = words.as_bytes();
    client.send(Channel::Reliable, words).unwrap();
    server.send(Channel::Reliable, words).unwrap();
    assert_eq!(recv_wait(client, Channel::Reliable), words);
    assert_eq!(recv_wait(server, Channel::Reliable), words);
    // One may be lost as the path is made sure of, so each is sent until it is heard.
    for from_client in [true, false] {
        let started = Instant::now();
        let (from, to) = match from_client {
            true => (&mut *client, &mut *server),
            false => (&mut *server, &mut *client),
        };
        while to.recv(Channel::Unreliable).as_deref() != Some(words) {
            from.send(Channel::Unreliable, words).unwrap();
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn a_connection_goes_on_from_another_network() {
    let (_listener, network, mut client, mut server) = connected(quick());
    talk(&mut client, &mut server, "on the first");
    for time in 0..3 {
        network.change();
        talk(&mut client, &mut server, &format!("on another, {time}"));
    }
    assert!(!client.is_closed() && !server.is_closed());
}

#[test]
fn a_connection_goes_on_after_a_while_with_no_network_and_then_another() {
    let (_listener, network, mut client, mut server) = connected(quick());
    talk(&mut client, &mut server, "before");
    network.set_down(true);
    client.send(Channel::Reliable, b"said with none").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    network.change();
    network.set_down(false);
    let heard = recv_wait(&mut server, Channel::Reliable);
    assert_eq!(heard, b"said with none");
    talk(&mut client, &mut server, "after");
}

#[test]
fn a_connection_with_no_network_for_too_long_is_lost_at_both_ends() {
    let (_listener, network, client, server) = connected(quick());
    network.set_down(true);
    assert_eq!(closed_wait(&client).code, TIMED_OUT);
    assert_eq!(closed_wait(&server).code, TIMED_OUT);
}
