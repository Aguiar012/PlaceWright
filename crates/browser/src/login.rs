//! Logging in from the page. The page draws the login screen (`page/login.js`) and says
//! what the player chose; the trip to a provider's page is a navigation, which unloads
//! this module, so the trip waits in the tab's `sessionStorage` and the next start of the
//! page takes it up. An account's login is kept as the guest key is.

use placewright_login::pages::{read_query, Provider, Trip};
use placewright_login::LoginStore;
use placewright_roles::{
    hex, Challenge, CoordinatorLink, EnterAs, GameId, HostSettings, LoginAsk, LoginReply, Logins,
    Secret, SignIn,
};
use placewright_view::join::AnswerWait;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::coordinator::{sleep, words, FetchCoordinator};
use crate::storage::{self, LocalLoginStore};

/// How often an answer is looked for.
const LOOK_MS: i32 = 20;

/// How long a page that was sent away waits before it takes itself for one that was not:
/// the browser may keep it as it is for the player to come back to.
const LEAVING_MS: i32 = 5_000;

/// What a page has to log its player in with.
pub(crate) struct Ways {
    logins: Logins,
    store: LocalLoginStore,
    /// The page's login screen: given the ways and a notice, it promises a choice.
    screen: js_sys::Function,
}

impl Ways {
    /// The ways the coordinator at `base` says it has, which its host may have changed since
    /// the page was built; `None` for those the page shows no login screen for. With them is
    /// what else the host has set. `clock` is in seconds. An error is words for the player.
    pub(crate) async fn asked(
        link: &mut FetchCoordinator,
        base: &str,
        screen: Option<js_sys::Function>,
        clock: &dyn Fn() -> f64,
    ) -> Result<(Option<Ways>, HostSettings), String> {
        link.ask_login(LoginAsk::Ways);
        let (wait, address) = (AnswerWait::from(clock()), link.address());
        let answer = loop {
            if let Some(answer) = link.poll_login() {
                break answer?;
            }
            wait.look(clock(), Some(&address))?;
            sleep(LOOK_MS).await;
        };
        let LoginReply::Ways(logins, host) = answer else {
            return Err("The server answered a login with something else.".to_owned());
        };
        let logins = logins.on_a_page();
        let screen = screen.filter(|_| logins.has_screen());
        let ways = screen.map(|screen| Ways {
            screen,
            logins,
            store: LocalLoginStore::new(base),
        });
        Ok((ways, host))
    }

    pub(crate) fn store(&self) -> LocalLoginStore {
        self.store.clone()
    }

    /// The login the page has already: that of the trip it comes back from with `back`, or
    /// the one it kept. An error is words for the login screen.
    pub(crate) async fn returned(
        &mut self,
        link: &mut FetchCoordinator,
        game: GameId,
        back: Option<String>,
    ) -> Result<Option<EnterAs>, String> {
        let trip = storage::take_trip().as_deref().and_then(read_trip);
        if let (Some(back), Some(trip)) = (back, trip) {
            let sign_in = trip.sign_in(&read_query(&back))?;
            return self.sign_in(link, game, sign_in).await.map(Some);
        }
        let kept = self.store.load();
        Ok(kept.filter(|kept| self.logins.guest || *kept != EnterAs::Guest))
    }

    /// Shows the login screen until the player has logged in.
    pub(crate) async fn log_in(
        &mut self,
        link: &mut FetchCoordinator,
        game: GameId,
        mut notice: String,
    ) -> Result<EnterAs, String> {
        loop {
            let ways = js_sys::Object::new();
            for way in self.logins.words() {
                let _ = js_sys::Reflect::set(&ways, &way.into(), &JsValue::TRUE);
            }
            let choice = self
                .screen
                .call2(&JsValue::NULL, &ways, &notice.into())
                .map_err(words)?;
            let choice = JsFuture::from(js_sys::Promise::resolve(&choice))
                .await
                .map_err(words)?;
            let field = |name: &str| {
                let value = js_sys::Reflect::get(&choice, &name.into()).ok();
                value
                    .and_then(|value| value.as_string())
                    .unwrap_or_default()
            };
            let password = Secret(field("password"));
            let result = match field("way").as_str() {
                "guest" => {
                    self.keep(&EnterAs::Guest);
                    Ok(EnterAs::Guest)
                }
                "steam" => self.leave(link, Provider::Steam).await,
                "google" => self.leave(link, Provider::GoogleToken).await,
                "register" => {
                    let register = SignIn::Register {
                        email: field("email"),
                        name: field("name").trim().to_owned(),
                        password,
                    };
                    self.sign_in(link, game, register).await
                }
                _ => {
                    let email = field("email");
                    self.sign_in(link, game, SignIn::Email { email, password })
                        .await
                }
            };
            match result {
                Ok(entry) => return Ok(entry),
                Err(why) => notice = why,
            }
        }
    }

    pub(crate) fn forget(&mut self) {
        self.store.forget();
    }

    fn keep(&mut self, entry: &EnterAs) {
        if let Err(error) = self.store.keep(entry) {
            web_sys::console::warn_1(&format!("placewright-browser: {error}").into());
        }
    }

    async fn sign_in(
        &mut self,
        link: &mut FetchCoordinator,
        game: GameId,
        sign_in: SignIn,
    ) -> Result<EnterAs, String> {
        match ask(link, LoginAsk::SignIn(game, sign_in)).await? {
            LoginReply::SignedIn(signed_in) => {
                let entry = EnterAs::Session(signed_in.token);
                self.keep(&entry);
                Ok(entry)
            }
            _ => Err("The server answered a login with something else.".to_owned()),
        }
    }

    /// Sends the page to a provider's. It does not come back from this but by the player's
    /// own Back, which is an error with nothing to say.
    async fn leave(
        &self,
        link: &mut FetchCoordinator,
        provider: Provider,
    ) -> Result<EnterAs, String> {
        let LoginReply::Challenge(challenge) = ask(link, LoginAsk::Challenge).await? else {
            return Err("The server answered a login with something else.".to_owned());
        };
        let window = web_sys::window().ok_or("the page has no window")?;
        let location = window.location();
        let origin = location.origin().map_err(words)?;
        let trip = Trip {
            provider,
            challenge,
            client: self.logins.google_web_client.clone().unwrap_or_default(),
            // For a code alone, which a page does not ask for.
            verifier: Secret(String::new()),
            back_to: format!("{origin}{}", location.pathname().map_err(words)?),
        };
        storage::keep_trip(&write_trip(&trip, &location.search().unwrap_or_default()))?;
        location.assign(&trip.address()).map_err(words)?;
        sleep(LEAVING_MS).await;
        Err(String::new())
    }
}

/// Asks something of signing in and waits for the answer.
pub(crate) async fn ask(link: &mut FetchCoordinator, ask: LoginAsk) -> Result<LoginReply, String> {
    link.ask_login(ask);
    loop {
        if let Some(answer) = link.poll_login() {
            return answer;
        }
        sleep(LOOK_MS).await;
    }
}

const STEAM: &str = "steam";
const GOOGLE: &str = "google";

/// A trip as the tab keeps it, a line each; the last is the query the page had, which it
/// is given back (see `page/index.html`).
fn write_trip(trip: &Trip, search: &str) -> String {
    let provider = match trip.provider {
        Provider::Steam => STEAM,
        _ => GOOGLE,
    };
    let challenge = hex::encode(&trip.challenge.0);
    format!("{provider}\n{challenge}\n{}\n{search}", trip.back_to)
}

fn read_trip(text: &str) -> Option<Trip> {
    let mut lines = text.split('\n');
    let provider = match lines.next()? {
        STEAM => Provider::Steam,
        GOOGLE => Provider::GoogleToken,
        _ => return None,
    };
    Some(Trip {
        provider,
        challenge: Challenge(hex::decode_array(lines.next()?)?),
        client: String::new(),
        verifier: Secret(String::new()),
        back_to: lines.next()?.to_owned(),
    })
}
