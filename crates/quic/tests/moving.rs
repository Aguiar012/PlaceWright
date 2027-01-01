//! A client whose network changes while it is connected, as a phone's does between Wi-Fi and
//! mobile data: the server hears it from another address from then on, or nothing passes for
//! a while.

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_quic::{
    QuicAddress, QuicConfig, QuicConnection, QuicConnector, QuicListener, ServerIdentity,
};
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

fn socket() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let often = Duration::from_millis(5);
    socket.set_read_timeout(Some(often)).unwrap();
    socket
}

/// What is between one client and the server, as a router is: the server sees an address of
/// this, and not the client's own.
struct Network {
    /// Where the client reaches the server.
    address: String,
    outside: Arc<Mutex<Arc<UdpSocket>>>,
    down: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Network {
    fn to(server: &str) -> Network {
        let inside = Arc::new(socket());
        let quic = QuicAddress::parse(server).unwrap();
        let to = format!("127.0.0.1:{}", quic.port);
        let port = inside.local_addr().unwrap().port();
        let address = server.replacen(&format!(":{}/", quic.port), &format!(":{port}/"), 1);
        let outside = Arc::new(Mutex::new(Arc::new(socket())));
        let (down, over) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
        let client = Arc::new(Mutex::new(None));
        let pass = |out: bool| {
            let (inside, outside) = (Arc::clone(&inside), Arc::clone(&outside));
            let (down, over) = (Arc::clone(&down), Arc::clone(&over));
            let (client, to) = (Arc::clone(&client), to.clone());
            std::thread::spawn(move || {
                let mut bytes = [0; 2048];
                while !over.load(Ordering::Relaxed) {
                    let now = Arc::clone(&outside.lock().unwrap());
                    let from = if out { &inside } else { &now };
                    let Ok((count, sender)) = from.recv_from(&mut bytes) else {
                        continue;
                    };
                    if down.load(Ordering::Relaxed) {
                        continue;
                    }
                    if out {
                        *client.lock().unwrap() = Some(sender);
                        let _ = now.send_to(&bytes[..count], &to);
                    } else if let Some(client) = *client.lock().unwrap() {
                        let _ = inside.send_to(&bytes[..count], client);
                    }
                }
            })
        };
        let threads = vec![pass(true), pass(false)];
        Network {
            address,
            outside,
            down,
            over,
            threads,
        }
    }

    /// The client is on another network from now on, and what was on its way to it is lost.
    fn change(&self) {
        *self.outside.lock().unwrap() = Arc::new(socket());
    }

    fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::Relaxed);
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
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
