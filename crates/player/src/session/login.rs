//! The player logging in: what the login screen asks of the coordinator, the trip to a
//! provider's page in the player's browser, and the login that comes of it. Nothing here
//! waits: each frame takes it a turn on.

use placewright_login::pages::{Provider, Trip};
use placewright_login::LoginStore;
use placewright_roles::{
    hex, Challenge, CoordinatorLink, EnterAs, GameId, LoginAsk, LoginReply, Logins, Secret, SignIn,
};

use crate::machine::pages::Pages;
use crate::screens::login::{Choice, Form, Shown};

/// How long the player has to come back from a provider's page, in seconds. **Proposed.**
const AWAY_LIMIT: f64 = 300.0;

/// What the player logs in with.
pub struct Ways {
    /// The ways the coordinator said there are; guests alone until it has.
    pub logins: Logins,
    /// The login kept from an earlier run.
    pub store: Box<dyn LoginStore>,
    pub pages: Box<dyn Pages>,
    /// The login of this run, once there is one.
    pub entry: Option<EnterAs>,
}

impl Ways {
    pub fn new(store: Box<dyn LoginStore>, pages: Box<dyn Pages>) -> Ways {
        Ways {
            logins: Logins::default(),
            store,
            pages,
            entry: None,
        }
    }

    /// The login there is, of this run or kept from one before; `None` if the player must
    /// log in. A guest is let in only while the game has guests.
    pub fn entry(&mut self) -> Option<EnterAs> {
        if self.entry.is_none() {
            self.entry = self.store.load();
        }
        let entry = self.entry.clone();
        entry.filter(|entry| self.logins.guest || *entry != EnterAs::Guest)
    }

    /// Keeps a login for this run and the next.
    pub fn keep(&mut self, entry: EnterAs) {
        if let Err(error) = self.store.keep(&entry) {
            eprintln!("placewright-player: {error}");
        }
        self.entry = Some(entry);
    }

    /// Forgets the login, and gives what it was.
    pub fn forget(&mut self) -> Option<EnterAs> {
        self.store.forget();
        self.entry.take()
    }
}

/// Where a login is.
enum Stage {
    /// The player is choosing.
    Choosing,
    /// A challenge is awaited, to go to a provider's page with.
    Leaving(Provider),
    /// The player is at a provider's page, since this moment.
    Away(Box<Trip>, f64),
    /// The identity role is deciding.
    Proving,
}

/// The login screen's state.
pub struct LogIn {
    stage: Stage,
    pub form: Form,
    notice: String,
}

impl LogIn {
    /// With words that say why the player must log in, if there is anything to say.
    pub fn new(notice: impl Into<String>) -> LogIn {
        LogIn {
            stage: Stage::Choosing,
            form: Form::default(),
            notice: notice.into(),
        }
    }

    /// What the screen shows, and the form it is typed in.
    pub fn shown(&mut self) -> (Shown<'_>, &mut Form) {
        let shown = match &self.stage {
            Stage::Choosing => Shown::Choosing(&self.notice),
            Stage::Away(trip, _) if trip.provider == Provider::Steam => Shown::Away("Steam"),
            Stage::Away(..) => Shown::Away("Google"),
            Stage::Leaving(_) | Stage::Proving => Shown::Busy,
        };
        (shown, &mut self.form)
    }

    /// Whether it is the player who is waited for.
    pub fn waits_for_player(&self) -> bool {
        matches!(self.stage, Stage::Choosing | Stage::Away(..))
    }

    fn back(&mut self, notice: impl Into<String>) {
        self.stage = Stage::Choosing;
        self.notice = notice.into();
    }

    /// Acts on what the player chose. Returns the login, if that was all it took.
    pub fn chosen(
        &mut self,
        choice: Choice,
        ways: &mut Ways,
        link: &mut dyn CoordinatorLink,
        game: GameId,
    ) -> Option<EnterAs> {
        let mut sign_in = |sign_in| {
            link.ask_login(LoginAsk::SignIn(game, sign_in));
            Stage::Proving
        };
        let form = &self.form;
        let password = Secret(form.password.clone());
        self.stage = match choice {
            Choice::Guest => return Some(EnterAs::Guest),
            Choice::Cancel => {
                ways.pages.stop();
                Stage::Choosing
            }
            Choice::Email if form.email.trim().is_empty() || form.password.is_empty() => {
                self.back("Enter your email and your password.");
                return None;
            }
            Choice::Email if form.registering => sign_in(SignIn::Register {
                email: form.email.clone(),
                name: form.name.trim().to_owned(),
                password,
            }),
            Choice::Email => sign_in(SignIn::Email {
                email: form.email.clone(),
                password,
            }),
            Choice::Steam | Choice::Google => {
                link.ask_login(LoginAsk::Challenge);
                Stage::Leaving(match choice {
                    Choice::Steam => Provider::Steam,
                    _ => Provider::GoogleCode,
                })
            }
        };
        self.notice.clear();
        None
    }

    /// Takes the login a turn on at `now` seconds. Returns the login once there is one.
    pub fn turn(
        &mut self,
        ways: &mut Ways,
        link: &mut dyn CoordinatorLink,
        game: GameId,
        now: f64,
    ) -> Option<EnterAs> {
        if let Stage::Away(trip, since) = &self.stage {
            // Anything on this machine can ask for the address: only the answer that
            // brings the challenge back is the page's.
            let answer = std::iter::from_fn(|| ways.pages.poll()).find(|came| trip.is_of(came));
            let result = match answer {
                Some(fields) => trip.sign_in(&fields),
                None if now > since + AWAY_LIMIT => Err("The sign-in was not finished.".to_owned()),
                None => return None,
            };
            ways.pages.stop();
            match result {
                Ok(sign_in) => {
                    link.ask_login(LoginAsk::SignIn(game, sign_in));
                    self.stage = Stage::Proving;
                }
                Err(why) => self.back(why),
            }
        }
        match (link.poll_login()?, &self.stage) {
            (Err(why), Stage::Leaving(_) | Stage::Proving) => self.back(why),
            (Ok(LoginReply::Challenge(challenge)), Stage::Leaving(provider)) => {
                match leave(*provider, challenge, ways) {
                    Ok(trip) => self.stage = Stage::Away(Box::new(trip), now),
                    Err(why) => self.back(why),
                }
            }
            (Ok(LoginReply::SignedIn(signed_in)), Stage::Proving) => {
                return Some(EnterAs::Session(signed_in.token));
            }
            // An answer to something given up since.
            _ => {}
        }
        None
    }
}

/// Opens a provider's page with a challenge.
fn leave(provider: Provider, challenge: Challenge, ways: &mut Ways) -> Result<Trip, String> {
    let mut verifier = [0; 32];
    getrandom::fill(&mut verifier).map_err(|error| error.to_string())?;
    let trip = Trip {
        provider,
        challenge,
        client: ways.logins.google_client.clone().unwrap_or_default(),
        verifier: Secret(hex::encode(&verifier)),
        back_to: ways.pages.listen()?,
    };
    let opened = ways.pages.open(&trip.address());
    if opened.is_err() {
        ways.pages.stop();
    }
    opened.map(|()| trip)
}
