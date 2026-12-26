//! A client's link to a coordinator and an identity role in its own process, for a game
//! whose player logs in as they would to a coordinator elsewhere: by the same frames.

use std::collections::VecDeque;

use placewright_roles::{
    Coordinator, CoordinatorLink, EnterAs, GameId, Identity, Joined, LoginAsk, LoginReply, PlaceId,
    ServerId, UserId,
};

use crate::wire::{self, Desk};
use crate::GuestKey;

/// The link. An ask is answered at once, but for a sign-in, which is once the identity
/// role has decided it.
pub struct DeskLink {
    coordinator: Box<dyn Coordinator>,
    identity: Box<dyn Identity>,
    key: GuestKey,
    entry: EnterAs,
    desk: Desk<()>,
    joins: VecDeque<Joined>,
    logins: VecDeque<Result<LoginReply, String>>,
    session_ended: bool,
}

impl DeskLink {
    pub fn new(
        coordinator: Box<dyn Coordinator>,
        identity: Box<dyn Identity>,
        key: GuestKey,
    ) -> DeskLink {
        DeskLink {
            coordinator,
            identity,
            key,
            entry: EnterAs::default(),
            desk: Desk::default(),
            joins: VecDeque::new(),
            logins: VecDeque::new(),
            session_ended: false,
        }
    }
}

impl CoordinatorLink for DeskLink {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        let DeskLink {
            coordinator,
            identity,
            desk,
            ..
        } = self;
        let exchange = |request: &[u8]| {
            let answer = desk.take(&mut **identity, &mut **coordinator, request, None, ());
            answer.map_or_else(
                || Err("a join was not answered".to_owned()),
                |(_, bytes)| Ok(bytes),
            )
        };
        let joined = wire::join(exchange, &self.key, &self.entry, game, place);
        self.session_ended = joined.as_ref().is_err_and(|no| no.session_ended);
        self.joins.push_back(joined.map_err(|no| no.why));
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.coordinator.poll();
        self.joins.pop_front()
    }

    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool {
        placewright_roles::has_left(&mut *self.coordinator, game, server, user)
    }

    fn enter_as(&mut self, entry: EnterAs) {
        self.entry = entry;
    }

    fn session_ended(&self) -> bool {
        self.session_ended
    }

    fn ask_login(&mut self, ask: LoginAsk) {
        let request = wire::login_request(ask);
        let (identity, coordinator) = (&mut *self.identity, &mut *self.coordinator);
        let answer = self.desk.take(identity, coordinator, &request, None, ());
        self.logins
            .extend(answer.map(|(_, bytes)| wire::read_login(&bytes)));
    }

    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        let decided = self.desk.answered(&mut *self.identity);
        self.logins
            .extend(decided.iter().map(|(_, bytes)| wire::read_login(bytes)));
        self.logins.pop_front()
    }
}
