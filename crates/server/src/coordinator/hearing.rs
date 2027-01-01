//! A coordinator that hears its game servers' word on a channel.
//!
//! A game server tells the coordinator things through the `NoticeSink` in its door,
//! from wherever it runs: a thread, or a child process whose word a thread reads. The
//! wiring puts that word on a channel, and [`Hearing`] takes it in at the start of
//! every call that can change anything.

use std::sync::mpsc;

use placewright_roles::{
    Coordinator, GameId, JoinAnswer, JoinError, JoinRequest, ServerAsk, ServerId, ServerLoad,
    ServerNotice, ServerRecord, ServerReport, UserId,
};

/// A coordinator, and the channel its servers' word arrives on.
pub struct Hearing<C: Coordinator = Box<dyn Coordinator>> {
    coordinator: C,
    notices: mpsc::Receiver<ServerNotice>,
    on_joined: Option<OnPlayer>,
    on_left: Option<OnPlayer>,
}

/// What is told of each user a game server lets in, or of each who leaves one.
type OnPlayer = Box<dyn FnMut(GameId, ServerId, UserId)>;

impl<C: Coordinator> Hearing<C> {
    pub fn new(coordinator: C, notices: mpsc::Receiver<ServerNotice>) -> Self {
        Hearing {
            coordinator,
            notices,
            on_joined: None,
            on_left: None,
        }
    }

    /// Has `on_joined` told of each user a game server lets in from now on.
    pub fn on_joined(&mut self, on_joined: impl FnMut(GameId, ServerId, UserId) + 'static) {
        self.on_joined = Some(Box::new(on_joined));
    }

    /// Has `on_left` told of each user who leaves a game server from now on.
    pub fn on_left(&mut self, on_left: impl FnMut(GameId, ServerId, UserId) + 'static) {
        self.on_left = Some(Box::new(on_left));
    }

    /// The coordinator itself, as the wiring made it, such as to give it a launcher
    /// that has just come.
    pub fn inner(&mut self) -> &mut C {
        &mut self.coordinator
    }

    fn hear(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                ServerNotice::Joined { game, server, user } => {
                    if let Some(on_joined) = &mut self.on_joined {
                        on_joined(game, server, user);
                    }
                }
                ServerNotice::Left { game, server, user } => {
                    eprintln!(
                        "placewright-server: user {} left game server {server}",
                        user.0
                    );
                    if let Some(on_left) = &mut self.on_left {
                        on_left(game, server, user);
                    }
                    self.coordinator.leave(game, server, user);
                }
                ServerNotice::Asked {
                    game,
                    server,
                    number,
                    ask,
                } => self.coordinator.asked(game, server, number, &ask),
                ServerNotice::Done {
                    game,
                    server,
                    number,
                    done,
                } => self.coordinator.done(game, server, number, &done),
                ServerNotice::Load { game, server, load } => {
                    self.coordinator.load(game, server, &load);
                }
                other => eprintln!("warning: the coordinator does not know {other:?}"),
            }
        }
    }
}

impl<C: Coordinator> Coordinator for Hearing<C> {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        self.hear();
        let answer = self.coordinator.join(request);
        let user = &request.user;
        match &answer {
            Ok(given) => eprintln!(
                "placewright-server: user {} given a ticket to game server {}",
                user.user.0, given.server
            ),
            Err(why) => eprintln!(
                "placewright-server: user {} cannot join: {why}",
                user.user.0
            ),
        }
        answer
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        self.hear();
        self.coordinator.leave(game, server, user);
    }

    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk) {
        self.hear();
        self.coordinator.asked(game, server, number, ask);
    }

    fn done(&mut self, game: GameId, server: ServerId, number: u64, done: &Result<(), String>) {
        self.hear();
        self.coordinator.done(game, server, number, done);
    }

    fn load(&mut self, game: GameId, server: ServerId, load: &ServerLoad) {
        self.hear();
        self.coordinator.load(game, server, load);
    }

    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        self.coordinator.servers(game)
    }

    fn put_out(&mut self, game: GameId, user: UserId, message: &str) {
        self.hear();
        self.coordinator.put_out(game, user, message);
    }

    fn report(&mut self, report: &ServerReport) {
        self.hear();
        self.coordinator.report(report);
    }

    fn poll(&mut self) {
        self.hear();
        self.coordinator.poll();
    }
}
