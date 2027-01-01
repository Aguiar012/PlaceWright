//! The game server's end of what whoever hosts the game sees and does: it carries out the
//! coordinator's orders, and says every two seconds how it is doing.

use std::sync::mpsc;

use placewright_replication::close;
use placewright_roles::{PlayerLoad, ServerLoad, ServerNotice, ServerOrder, UserId};
use placewright_script::ExitReason;

use super::server::{GameServer, KICKED_REASON};

/// How often a server says how it is doing, in seconds.
const REPORT_EVERY: f64 = 2.0;

/// What a host's server hears orders on and reports with. Each order has the number it is
/// answered under.
pub struct Hosted {
    pub orders: mpsc::Receiver<(u64, ServerOrder)>,
    /// The bytes of memory the server's process holds.
    pub memory: Box<dyn Fn() -> u64>,
    /// The share of its machine's processors that the process used since this was last
    /// asked, from 0 to 1.
    pub processor: Box<dyn FnMut() -> f32>,
}

/// What a server measures between two reports.
#[derive(Default)]
pub(super) struct Measured {
    /// When the last report was made, and how many steps had run.
    since: f64,
    steps: u64,
    /// How long the slowest step since took, in seconds.
    slowest: f64,
}

impl Measured {
    /// So many steps together took so long.
    pub(super) fn took(&mut self, seconds: f64, steps: u32) {
        self.slowest = self.slowest.max(seconds / f64::from(steps.max(1)));
    }
}

impl GameServer {
    /// Has the server take orders and report how it is doing, through its door, from now on.
    /// The host does it as it starts a server that a coordinator hears.
    pub fn set_hosted(&mut self, hosted: Hosted) {
        self.measured = Measured {
            since: (self.clock)(),
            steps: self.runtime.step_count(),
            slowest: 0.0,
        };
        self.hosted = Some(hosted);
    }

    /// Carries out the orders that have come, and reports if it is time to.
    pub(super) fn run_hosting(&mut self) {
        while let Some((number, order)) =
            (self.hosted.as_ref()).and_then(|hosted| hosted.orders.try_recv().ok())
        {
            let done = self.carry_out(order);
            let notice = ServerNotice::Done {
                game: self.door.gate.game(),
                server: self.door.gate.server(),
                number,
                done,
            };
            (self.door.notices)(&notice);
        }
        let now = (self.clock)();
        let passed = now - self.measured.since;
        if passed < REPORT_EVERY {
            return;
        }
        let Some(hosted) = self.hosted.as_mut() else {
            return;
        };
        let (memory, processor) = ((hosted.memory)(), (hosted.processor)());
        let (received, sent) = self.carried();
        let steps = self.runtime.step_count();
        let load = ServerLoad {
            steps_per_second: ((steps - self.measured.steps) as f64 / passed) as f32,
            slowest_step_ms: (self.measured.slowest * 1000.0) as f32,
            memory,
            processor,
            received_per_second: (received as f64 / passed) as u64,
            sent_per_second: (sent as f64 / passed) as u64,
            players: self.player_loads(now),
        };
        self.measured = Measured {
            since: now,
            steps,
            slowest: 0.0,
        };
        let notice = ServerNotice::Load {
            game: self.door.gate.game(),
            server: self.door.gate.server(),
            load,
        };
        (self.door.notices)(&notice);
    }

    /// The bytes that came and went over every connection since the last report.
    fn carried(&mut self) -> (u64, u64) {
        let (mut received, mut sent) = (0, 0);
        for client in &mut self.clients {
            let now = client.connection.carried().unwrap_or(client.carried);
            received += now.received.saturating_sub(client.carried.received);
            sent += now.sent.saturating_sub(client.carried.sent);
            client.carried = now;
        }
        (received, sent)
    }

    fn player_loads(&self, now: f64) -> Vec<PlayerLoad> {
        let here = self.clients.iter().filter(|client| client.here().is_some());
        here.filter_map(|client| {
            let ping = client.connection.round_trip();
            Some(PlayerLoad {
                user: client.user?,
                ping_ms: ping.map(|seconds| (seconds * 1000.0).round() as u32),
                seconds_in: (now - client.came).max(0.0) as u64,
                relayed: client.connection.relayed(),
            })
        })
        .collect()
    }

    fn carry_out(&mut self, order: ServerOrder) -> Result<(), String> {
        match order {
            ServerOrder::Kick { user, message } => self.kick_user(user, &message),
            ServerOrder::Announce { text } => {
                self.runtime.announce(&text);
                Ok(())
            }
            ServerOrder::Drain { seated } => {
                self.seated = Some(seated);
                Ok(())
            }
            ServerOrder::Close { message } => {
                if !message.is_empty() {
                    self.shut_down_reason = message;
                }
                Ok(())
            }
            other => Err(format!("this server does not know {other:?}")),
        }
    }

    fn kick_user(&mut self, user: UserId, message: &str) -> Result<(), String> {
        let is = |client: &super::server::Remote| client.user == Some(user);
        let here = |client| is(client) && client.here().is_some();
        let index = self.clients.iter().position(here);
        let index = index.ok_or_else(|| format!("user {user} is not in this server"))?;
        let message = match message {
            "" => KICKED_REASON,
            given => given,
        };
        self.disconnect(index, message);
        Ok(())
    }

    /// Closes a client's connection, its player having been kicked with those words.
    pub(super) fn disconnect(&mut self, index: usize, message: &str) {
        let connection = &mut self.clients[index].connection;
        connection.close(close::KICKED, message);
        self.leave(index, ExitReason::CreatorKick);
        // Given back now and not once the connection has closed: they may be back before that,
        // and it would be their new seat that is taken.
        if let Some(user) = self.clients[index].user.take() {
            self.give_back(self.door.gate.server(), user);
        }
    }

    /// Whether a user who holds a ticket is let in: everybody, until the server drains.
    pub(super) fn expects(&self, user: UserId) -> bool {
        (self.seated.as_ref()).is_none_or(|seated| seated.contains(&user))
    }
}
