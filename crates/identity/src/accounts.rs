//! The identity role for a game whose players may log in as more than guests.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use placewright_pack::Logins;
use placewright_roles::{
    Barred, Challenge, Credential, GameId, Identity, Login, LoginError, LoginRefusal, RequestId,
    Secret, SessionToken, SignIn, SignedIn, UserAsk, UserId, UserRecord, UserRecords, UserReply,
    CHALLENGE_LEN,
};
use sha2::{Digest, Sha256};

use crate::attempts::Attempts;
use crate::crew::Crew;
use crate::outside::Outside;
use crate::password::{self, SALT_LEN};
use crate::{google, steam, Clock, GuestIdentity, FRESH_LOGIN_MS, MAX_WAITING};

/// How long a sign-in on a provider's page may take, from its challenge on, in
/// milliseconds. **Proposed.**
pub const PAGE_CHALLENGE_LIFETIME_MS: u64 = 10 * 60 * 1000;

/// How long a session lasts after it was last used, in milliseconds: thirty days.
/// **Proposed.**
pub const SESSION_LIFETIME_MS: u64 = 30 * 24 * 3_600_000;

/// The most characters taken of a name a provider gives.
const LONGEST_NAME: usize = 50;

/// How many passwords are hashed at once, each in some twenty megabytes, and how many
/// providers are asked; and how many of each wait.
const HASHERS: usize = 4;
const ASKERS: usize = 16;
const MOST_WAITING: usize = 256;

/// Who a provider's answer proved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Proved {
    pub credential: Credential,
    /// What the provider calls them, if it said.
    pub name: Option<String>,
}

/// A name as a provider gives it, made one line of no more than fits; `None` if nothing
/// is left.
pub(crate) fn name_of(text: &str) -> Option<String> {
    let plain = text.chars().filter(|c| !c.is_control());
    let name: String = plain
        .collect::<String>()
        .trim()
        .chars()
        .take(LONGEST_NAME)
        .collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

/// What a password's hash was worked out for.
enum Hashed {
    /// The email's user, if the password was theirs.
    Checked {
        email: String,
        user: Option<UserRecord>,
    },
    /// An account to make.
    Made {
        email: String,
        name: String,
        hash: Result<String, String>,
    },
}

/// The identity role for the ways to log in a game has. A guest is as
/// [`GuestIdentity`] has it. Every other login is a sign-in, answered with a session that
/// is good for joins until it is ended or not used for [`SESSION_LIFETIME_MS`]; only the
/// token's hash is kept.
pub struct AccountIdentity {
    guests: GuestIdentity,
    logins: Arc<Logins>,
    pages: Arc<Vec<String>>,
    outside: Arc<dyn Outside>,
    keys: Arc<google::Keys>,
    /// The challenges out with players at a provider's page, and when each runs out.
    on_pages: HashMap<[u8; CHALLENGE_LEN], u64>,
    attempts: Attempts,
    hashers: Crew<Hashed>,
    askers: Crew<Result<Proved, LoginError>>,
    last: u64,
}

impl AccountIdentity {
    /// An identity that takes `logins` and keeps its users in `records`. `pages` are the
    /// origins the game's page is served from, as a browser writes them.
    pub fn new(
        logins: Logins,
        pages: Vec<String>,
        records: Box<dyn UserRecords>,
        clock: Clock,
        outside: Arc<dyn Outside>,
    ) -> AccountIdentity {
        AccountIdentity {
            guests: GuestIdentity::new(records, clock),
            logins: Arc::new(logins),
            pages: Arc::new(pages),
            outside,
            keys: Arc::default(),
            on_pages: HashMap::new(),
            attempts: Attempts::default(),
            hashers: Crew::new("placewright-passwords", HASHERS, MOST_WAITING),
            askers: Crew::new("placewright-providers", ASKERS, MOST_WAITING),
            last: 0,
        }
    }

    fn now(&self) -> u64 {
        (self.guests.clock)()
    }

    /// Spends a challenge that is out with a player.
    fn spend(&mut self, challenge: &Challenge) -> Result<(), LoginError> {
        let refused = |why| Err(LoginError::Refused(why));
        match self.on_pages.remove(&challenge.0) {
            None => refused(LoginRefusal::UnknownChallenge),
            Some(until) if self.now() >= until => refused(LoginRefusal::ChallengeExpired),
            Some(_) => Ok(()),
        }
    }

    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, LoginError> {
        self.guests.records.ask(ask).map_err(LoginError::Failed)
    }

    /// Checks a login by email on a thread of its own.
    fn check_email(
        &mut self,
        id: RequestId,
        email: &str,
        password: Secret,
        from: Option<IpAddr>,
    ) -> Result<bool, LoginError> {
        let wrong = LoginError::Refused(LoginRefusal::WrongPassword);
        let email = password::email(email).map_err(|_| wrong)?;
        let now = self.now();
        if !self.attempts.login(&email, from, now) {
            return Err(LoginError::Refused(LoginRefusal::TooManyAttempts));
        }
        let asked = UserAsk::Password {
            email: email.clone(),
        };
        let kept = match self.ask(asked)? {
            UserReply::Password(user, hash) => Some((user, hash)),
            _ => None,
        };
        Ok(self.hashers.hand(id, move || {
            let hash = kept.as_ref().map(|(_, hash)| hash.as_str());
            let right = password::is_right(&password, hash);
            Hashed::Checked {
                email,
                user: kept.filter(|_| right).map(|(user, _)| user),
            }
        }))
    }

    /// Hashes a new account's password on a thread of its own.
    fn hash_new(
        &mut self,
        id: RequestId,
        email: &str,
        name: String,
        password: Secret,
        from: Option<IpAddr>,
    ) -> Result<bool, LoginError> {
        let email = password::email(email).map_err(LoginError::Refused)?;
        password::check_name(&name).map_err(LoginError::Refused)?;
        password::check(&password).map_err(LoginError::Refused)?;
        let now = self.now();
        if !self.attempts.register(from, now) {
            return Err(LoginError::Refused(LoginRefusal::TooManyAttempts));
        }
        let mut random = [0; CHALLENGE_LEN];
        (self.guests.random)(&mut random).map_err(LoginError::Failed)?;
        Ok(self.hashers.hand(id, move || {
            let mut salt = [0; SALT_LEN];
            salt.copy_from_slice(&random[..SALT_LEN]);
            Hashed::Made {
                email,
                name,
                hash: password::hash(&password, &salt),
            }
        }))
    }

    /// The user a password's hash decided on.
    fn decided(&mut self, hashed: Hashed) -> Result<UserRecord, LoginError> {
        match hashed {
            Hashed::Checked { email, user } => {
                let user = user.ok_or(LoginError::Refused(LoginRefusal::WrongPassword))?;
                self.attempts.succeeded(&email);
                Ok(user)
            }
            Hashed::Made { email, name, hash } => {
                let hash = hash.map_err(LoginError::Failed)?;
                match self.ask(UserAsk::Register { email, hash, name })? {
                    UserReply::User(Some(user)) => Ok(user),
                    _ => Err(LoginError::Refused(LoginRefusal::EmailTaken)),
                }
            }
        }
    }

    /// Begins a session of a user.
    fn begin(&mut self, user: UserRecord) -> Result<SignedIn, LoginError> {
        let mut token = [0; CHALLENGE_LEN];
        (self.guests.random)(&mut token).map_err(LoginError::Failed)?;
        let now_ms = self.now();
        self.ask(UserAsk::Keep {
            session: hash_of(&token),
            user: user.user,
            now_ms,
            expires_ms: now_ms.saturating_add(SESSION_LIFETIME_MS),
        })?;
        Ok(SignedIn {
            token: SessionToken(token),
            user,
        })
    }
}

/// What is kept of a session's token. The token is random bytes no one can go through,
/// so a plain hash hides it; and it is found by its hash, so no comparison tells how
/// much of a guess was right.
fn hash_of(token: &[u8]) -> [u8; 32] {
    Sha256::digest(token).into()
}

impl Identity for AccountIdentity {
    fn ways(&self) -> Logins {
        self.logins.told()
    }

    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError> {
        if !self.logins.guest {
            return Err(LoginError::Unsupported);
        }
        self.guests.challenge(game)
    }

    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError> {
        match login {
            Login::Guest(_) if self.logins.guest => self.guests.login(login),
            Login::Session(token) => {
                let now_ms = self.now();
                let renewed = self.ask(UserAsk::Renew {
                    session: hash_of(&token.0),
                    now_ms,
                    expires_ms: now_ms.saturating_add(SESSION_LIFETIME_MS),
                })?;
                match renewed {
                    UserReply::User(Some(user)) => Ok(user),
                    _ => Err(LoginError::Refused(LoginRefusal::SessionEnded)),
                }
            }
            _ => Err(LoginError::Unsupported),
        }
    }

    fn page_challenge(&mut self) -> Result<Challenge, LoginError> {
        if !self.logins.steam && !self.logins.google {
            return Err(LoginError::Unsupported);
        }
        let now = self.now();
        self.on_pages.retain(|_, until| now < *until);
        if self.on_pages.len() >= MAX_WAITING {
            return Err(LoginError::Refused(LoginRefusal::Busy));
        }
        let mut bytes = [0; CHALLENGE_LEN];
        (self.guests.random)(&mut bytes).map_err(LoginError::Failed)?;
        let until = now.saturating_add(PAGE_CHALLENGE_LIFETIME_MS);
        self.on_pages.insert(bytes, until);
        Ok(Challenge(bytes))
    }

    fn sign_in(&mut self, sign_in: SignIn, from: Option<IpAddr>) -> Result<RequestId, LoginError> {
        self.last += 1;
        let id = RequestId(self.last);
        let now_ms = self.now();
        let (logins, outside) = (Arc::clone(&self.logins), Arc::clone(&self.outside));
        let keys = Arc::clone(&self.keys);
        let taken = match sign_in {
            SignIn::Email { email, password } if logins.email => {
                self.check_email(id, &email, password, from)?
            }
            SignIn::Register {
                email,
                name,
                password,
            } if logins.email => self.hash_new(id, &email, name, password, from)?,
            SignIn::Steam { challenge, fields } if logins.steam => {
                self.spend(&challenge)?;
                let pages = Arc::clone(&self.pages);
                self.askers.hand(id, move || {
                    steam::verify(&fields, &challenge, &pages, &*outside)
                })
            }
            SignIn::GoogleCode {
                challenge,
                code,
                verifier,
                redirect,
            } if logins.google => {
                self.spend(&challenge)?;
                self.askers.hand(id, move || {
                    let token = google::trade(&logins, &code, &verifier, &redirect, &*outside)?;
                    let client = logins.google_client.as_deref();
                    google::verify(&token, client, &challenge, now_ms, &keys, &*outside)
                })
            }
            SignIn::GoogleToken { challenge, token } if logins.google => {
                self.spend(&challenge)?;
                self.askers.hand(id, move || {
                    let client = logins.google_web_client.as_deref();
                    google::verify(&token, client, &challenge, now_ms, &keys, &*outside)
                })
            }
            _ => return Err(LoginError::Unsupported),
        };
        if taken {
            Ok(id)
        } else {
            Err(LoginError::Refused(LoginRefusal::Busy))
        }
    }

    fn poll_sign_ins(&mut self) -> Vec<(RequestId, Result<SignedIn, LoginError>)> {
        let mut users = Vec::new();
        for (id, hashed) in self.hashers.done() {
            users.push((id, self.decided(hashed)));
        }
        for (id, proved) in self.askers.done() {
            let user = proved.and_then(|Proved { credential, name }| {
                self.guests
                    .records
                    .user_named(&credential, name.as_deref())
                    .map_err(LoginError::Failed)
            });
            users.push((id, user));
        }
        let begun = users.into_iter();
        begun
            .map(|(id, user)| (id, user.and_then(|user| self.begin(user))))
            .collect()
    }

    fn sign_off(&mut self, token: &SessionToken) -> Result<(), LoginError> {
        let session = hash_of(&token.0);
        self.ask(UserAsk::End { session }).map(|_| ())
    }

    fn delete(&mut self, login: &Login) -> Result<(), LoginError> {
        match login {
            Login::Guest(_) if self.logins.guest => self.guests.delete(login),
            Login::Session(token) => {
                let now_ms = self.now();
                let fresh = self.ask(UserAsk::Fresh {
                    session: hash_of(&token.0),
                    since_ms: now_ms.saturating_sub(FRESH_LOGIN_MS),
                    now_ms,
                })?;
                match fresh {
                    UserReply::User(Some(user)) => self.guests.delete_user(user.user),
                    _ => Err(LoginError::Refused(LoginRefusal::NotFresh)),
                }
            }
            _ => Err(LoginError::Unsupported),
        }
    }

    fn barred(&mut self, user: UserId, from: Option<IpAddr>) -> Result<Option<Barred>, LoginError> {
        self.guests.barred(user, from)
    }

    fn came(&mut self, user: UserId, from: Option<IpAddr>) {
        self.guests.came(user, from);
    }
}
