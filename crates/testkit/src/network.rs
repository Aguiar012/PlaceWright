//! A UDP network between one client and its server, whose client can be moved to another
//! address and cut off, as a phone is between Wi-Fi and mobile data.

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

fn socket() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let often = Duration::from_millis(5);
    socket.set_read_timeout(Some(often)).unwrap();
    socket
}

/// What is between one client and the server, as a router is: the server sees an address of
/// this, and not the client's own.
pub struct Network {
    /// Where the client reaches the server.
    pub address: String,
    outside: Arc<Mutex<Arc<UdpSocket>>>,
    down: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Network {
    /// One to the server at a `quic://` address of this machine.
    pub fn to(server: &str) -> Network {
        let inside = Arc::new(socket());
        // What stands between the last colon of the host and the slash after it.
        let host = server
            .split("://")
            .nth(1)
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        let server_port = host.rsplit_once(':').unwrap().1;
        let to = format!("127.0.0.1:{server_port}");
        let port = inside.local_addr().unwrap().port();
        let address = server.replacen(&format!(":{server_port}/"), &format!(":{port}/"), 1);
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
    pub fn change(&self) {
        *self.outside.lock().unwrap() = Arc::new(socket());
    }

    /// Loses all that is sent either way from now on, or no more.
    pub fn set_down(&self, down: bool) {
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
