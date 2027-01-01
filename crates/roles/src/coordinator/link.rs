//! A client's way to its coordinator: what a client asks of the coordinator, asked in
//! one call and answered by a later one, so a client never waits on a coordinator
//! that is far away.

use crate::{
    admit, ClientJoin, Coordinator, EnterAs, GameId, HostSettings, Identity, JoinAnswer, Login,
    LoginAsk, LoginError, LoginReply, PlaceId, ServerId, UserId, UserRecord,
};

/// What a join is answered with: the server and its ticket, and who the login proved;
/// or words for the player.
pub type Joined = Result<(JoinAnswer, UserRecord), String>;

/// What a client holds of its coordinator. Nothing here waits: an ask returns at
/// once, and its answer is collected by polling, as a data store's is.
pub trait CoordinatorLink {
    /// Asks to join a place of a game, logged in as the link's user, with this
    /// build's id. The answer arrives through
    /// [`poll_join`](CoordinatorLink::poll_join). An ask made before the last is
    /// answered is answered too, in order.
    fn ask_join(&mut self, game: GameId, place: PlaceId);

    /// The answer to the oldest join asked and not yet answered, once it has
    /// arrived.
    fn poll_join(&mut self) -> Option<Joined>;

    /// Whether the coordinator is done with the user's seat in `server`, as far as
    /// this side can see, once the client's connection to that server has closed.
    /// The game server tells the coordinator of the leave itself; this is only how
    /// long the client waits for that before it goes.
    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool;

    /// Whom the joins asked from now on are as. A link whose user is fixed takes no
    /// notice.
    fn enter_as(&mut self, entry: EnterAs) {
        let _ = entry;
    }

    /// Whether the last join answered was refused because its session has ended, so the
    /// player has to log in again.
    fn session_ended(&self) -> bool {
        false
    }

    /// Asks what a login screen needs. The answer arrives through
    /// [`poll_login`](CoordinatorLink::poll_login), in order.
    fn ask_login(&mut self, ask: LoginAsk) {
        let _ = ask;
    }

    /// The answer to the oldest [`LoginAsk`] not yet answered, once it has arrived; an
    /// error is words for the player.
    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        None
    }
}

/// Whether `coordinator` has heard that the user left and the server it was alone in,
/// if that was asked to stop, has stopped and been reported.
pub fn has_left(
    coordinator: &mut dyn Coordinator,
    game: GameId,
    server: ServerId,
    user: UserId,
) -> bool {
    coordinator.poll();
    let mut records = coordinator.servers(game).into_iter();
    match records.find(|record| record.server == server) {
        None => true,
        Some(record) => !record.players.contains(&user) && !record.closing,
    }
}

/// The link to a coordinator and an identity role in the client's own process,
/// which answers at once: an ask is [`admit`]ted when it is made, with `login`, and
/// its answer kept for the next poll.
pub struct InProcessLink {
    coordinator: Box<dyn Coordinator>,
    identity: Box<dyn Identity>,
    login: Login,
    answers: std::collections::VecDeque<Joined>,
    logins: std::collections::VecDeque<Result<LoginReply, String>>,
}

impl InProcessLink {
    pub fn new(
        coordinator: Box<dyn Coordinator>,
        identity: Box<dyn Identity>,
        login: Login,
    ) -> Self {
        InProcessLink {
            coordinator,
            identity,
            login,
            answers: std::collections::VecDeque::new(),
            logins: std::collections::VecDeque::new(),
        }
    }

    /// The coordinator behind the link.
    pub fn coordinator(&mut self) -> &mut dyn Coordinator {
        &mut *self.coordinator
    }
}

impl CoordinatorLink for InProcessLink {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        let request = ClientJoin {
            build: crate::build::id().to_owned(),
            game,
            place,
            login: self.login.clone(),
        };
        let answer = admit(&mut *self.identity, &mut *self.coordinator, &request, None);
        self.answers
            .push_back(answer.map_err(|error| error.to_string()));
    }

    fn poll_join(&mut self) -> Option<Joined> {
        // Nothing else gives the coordinator a turn while the player plays, and its
        // servers may have asked it something.
        self.coordinator.poll();
        self.answers.pop_front()
    }

    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool {
        has_left(&mut *self.coordinator, game, server, user)
    }

    /// Its user is fixed, so nobody signs in: it says only which ways there are.
    fn ask_login(&mut self, ask: LoginAsk) {
        self.logins.push_back(match ask {
            LoginAsk::Ways => Ok(LoginReply::Ways(
                self.identity.ways(),
                HostSettings::default(),
            )),
            _ => Err(LoginError::Unsupported.sentence()),
        });
    }

    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        self.logins.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::launcher::fake;
    use crate::coordinator::ticket::fake::Issuer;
    use crate::{HostSettings, InProcessCoordinator, LocalIdentity, Logins};

    #[test]
    fn an_in_process_link_answers_at_the_next_poll() {
        let (launcher, _started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GameId(1), PlaceId(2), 4);
        let identity = Box::new(LocalIdentity::default());
        let mut link = InProcessLink::new(Box::new(coordinator), identity, Login::Local);
        link.ask_login(LoginAsk::Ways);
        let ways = link.poll_login();
        assert_eq!(
            ways,
            Some(Ok(LoginReply::Ways(
                Logins::default(),
                HostSettings::default()
            )))
        );
        assert!(link.poll_join().is_none());
        link.ask_join(GameId(1), PlaceId(2));
        link.ask_join(GameId(1), PlaceId(9));
        let (first, user) = link.poll_join().unwrap().unwrap();
        assert_eq!(first.server, ServerId(1));
        assert_eq!(user.user, UserId(1));
        let unknown = link.poll_join().unwrap().unwrap_err();
        assert!(unknown.contains("no such place"), "{unknown}");
        assert!(link.poll_join().is_none());
        assert!(!link.poll_left(GameId(1), first.server, UserId(1)));
        link.coordinator().leave(GameId(1), first.server, UserId(1));
        // Asked to stop; the fake server stops when asked, and the poll hears it.
        assert!(link.poll_left(GameId(1), first.server, UserId(1)));
    }
}
