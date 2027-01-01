//! The browser client's way to its coordinator: the coordinator's API asked through
//! the page's `fetch`, as the guest the page's key is or as an account's user.
//!
//! An ask returns at once and its answer is polled for, as the native client's is, so
//! no frame waits on the network. The two exchanges of a guest's join, the challenge and
//! then the join with its proof, and those of a login, are `POST`s of the login's wire
//! frames to `/v1/join`.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use placewright_login::wire::JOIN_PATH;
use placewright_login::{GuestKey, NotJoined};
use placewright_roles::{
    CoordinatorLink, EnterAs, GameId, JoinAnswer, Joined, Login, LoginAsk, LoginReply, PlaceId,
    ServerId, UserId, UserRecord,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// A coordinator reached through the page's `fetch`.
pub struct FetchCoordinator {
    /// The coordinator's address with no `/` at the end, or empty for the page's own
    /// origin.
    base: String,
    key: Rc<GuestKey>,
    entry: EnterAs,
    answers: Rc<RefCell<VecDeque<Joined>>>,
    logins: Rc<RefCell<VecDeque<Result<LoginReply, String>>>>,
    session_ended: Rc<Cell<bool>>,
    /// Whether the coordinator has answered the first exchange of the join under way.
    reached: Rc<Cell<bool>>,
}

impl FetchCoordinator {
    /// A link to the coordinator at `base`, `https://host:port`, or the empty string
    /// for the one that served the page.
    pub fn new(base: &str, key: GuestKey) -> FetchCoordinator {
        FetchCoordinator {
            base: base.trim_end_matches('/').to_owned(),
            key: Rc::new(key),
            entry: EnterAs::default(),
            answers: Rc::default(),
            logins: Rc::default(),
            session_ended: Rc::default(),
            reached: Rc::default(),
        }
    }

    /// Another link to the same coordinator as the same guest, with answers of its own.
    pub fn another(&self) -> FetchCoordinator {
        FetchCoordinator {
            base: self.base.clone(),
            key: Rc::clone(&self.key),
            entry: self.entry.clone(),
            answers: Rc::default(),
            logins: Rc::default(),
            session_ended: Rc::default(),
            reached: Rc::default(),
        }
    }

    /// Whether the player joins as a guest.
    pub fn is_guest(&self) -> bool {
        self.entry == EnterAs::Guest
    }

    /// Where its API is asked.
    fn url(&self) -> String {
        format!("{}{JOIN_PATH}", self.base)
    }

    /// Whether the coordinator has answered the join's first exchange, a guest's challenge:
    /// it can be reached, and what is left is its answer to the join itself.
    pub fn reached(&self) -> bool {
        self.reached.get()
    }

    /// The coordinator's address, or the page's own origin.
    pub fn address(&self) -> String {
        if self.base.is_empty() {
            web_sys::window()
                .and_then(|window| window.location().origin().ok())
                .unwrap_or_default()
        } else {
            self.base.clone()
        }
    }
}

impl CoordinatorLink for FetchCoordinator {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        let url = self.url();
        let (key, entry) = (Rc::clone(&self.key), self.entry.clone());
        let answers = Rc::clone(&self.answers);
        let ended = Rc::clone(&self.session_ended);
        let reached = Rc::clone(&self.reached);
        reached.set(false);
        wasm_bindgen_futures::spawn_local(async move {
            let joined = join(&url, &key, entry, game, place, &reached).await;
            ended.set(joined.as_ref().is_err_and(|no| no.session_ended));
            answers.borrow_mut().push_back(joined.map_err(|no| no.why));
        });
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.answers.borrow_mut().pop_front()
    }

    /// The game server tells the coordinator of the leave itself: a client has
    /// nothing to wait for.
    fn poll_left(&mut self, _: GameId, _: ServerId, _: UserId) -> bool {
        true
    }

    fn enter_as(&mut self, entry: EnterAs) {
        self.entry = entry;
    }

    fn session_ended(&self) -> bool {
        self.session_ended.get()
    }

    fn ask_login(&mut self, ask: LoginAsk) {
        let url = self.url();
        let logins = Rc::clone(&self.logins);
        let key = Rc::clone(&self.key);
        wasm_bindgen_futures::spawn_local(async move {
            let answer = ask_login(&url, &key, ask).await;
            logins.borrow_mut().push_back(answer);
        });
    }

    fn poll_login(&mut self) -> Option<Result<LoginReply, String>> {
        self.logins.borrow_mut().pop_front()
    }
}

/// Asks what a login screen asks. To delete a guest it asks for a challenge first.
async fn ask_login(url: &str, key: &GuestKey, ask: LoginAsk) -> Result<LoginReply, String> {
    let request = match ask {
        LoginAsk::Delete(game, EnterAs::Guest) => {
            let request = placewright_login::challenge_request(game);
            let answer = exchange(url, &request).await.map_err(unreachable)?;
            let challenge = placewright_login::read_challenge(&answer)?;
            placewright_login::delete_request(key.delete(game, &challenge), game)
        }
        ask => placewright_login::login_request(ask),
    };
    let answer = exchange(url, &request).await.map_err(unreachable)?;
    placewright_login::read_login(&answer)
}

fn unreachable(why: String) -> String {
    placewright_client::limits::cannot_reach(&why)
}

/// Asks to join: as a guest, with a challenge and then the join with its proof; as a
/// session's user, at once.
async fn join(
    url: &str,
    key: &GuestKey,
    entry: EnterAs,
    game: GameId,
    place: PlaceId,
    reached: &Cell<bool>,
) -> Result<(JoinAnswer, UserRecord), NotJoined> {
    let login = match entry {
        EnterAs::Guest => {
            let request = placewright_login::challenge_request(game);
            let answer = exchange(url, &request).await.map_err(unreachable)?;
            reached.set(true);
            key.login(game, &placewright_login::read_challenge(&answer)?)
        }
        EnterAs::Session(token) => Login::Session(token),
    };
    let request = placewright_login::join_request(login, game, place);
    let answer = exchange(url, &request).await.map_err(unreachable)?;
    reached.set(true);
    placewright_login::read_joined(&answer).map_err(|why| NotJoined {
        why,
        session_ended: placewright_login::wire::is_session_ended(&answer),
    })
}

/// Sends a frame to the coordinator and returns the frame it answers with.
async fn exchange(url: &str, request: &[u8]) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    let body = js_sys::Uint8Array::from(request);
    init.set_body(&body);
    let headers = web_sys::Headers::new().map_err(words)?;
    headers
        .set("Content-Type", "application/octet-stream")
        .map_err(words)?;
    init.set_headers(&headers);
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str_and_init(url, &init))
        .await
        .map_err(words)?
        .dyn_into()
        .map_err(words)?;
    let status = response.status();
    if status != 200 {
        return Err(format!(
            "the coordinator at {url} answered with status {status}"
        ));
    }
    let buffer = JsFuture::from(response.array_buffer().map_err(words)?)
        .await
        .map_err(words)?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// A JavaScript error's message.
pub(crate) fn words(error: JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => format!("{error:?}"),
    }
}

/// Waits `milliseconds` on the page's timer.
pub async fn sleep(milliseconds: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(promise).await;
}
