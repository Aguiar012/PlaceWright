//! Identity: a login becomes a stable user id.
//!
//! A user id is a record the identity role keeps. What a user proves themselves with
//! is a [`Credential`] attached to that record: a guest key, a Steam or Google account,
//! or an email with a password.
//! Saved data is keyed on the user id, never on a credential, so another credential
//! can be attached to the same user later without moving any data.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;

use crate::{GameId, Logins, RequestId, SessionToken, SignIn, SignedIn, UserId};

/// The bytes of a [`Challenge`].
pub const CHALLENGE_LEN: usize = 32;

/// Fresh random bytes the identity role hands out for a guest to sign. Each is good
/// for one login, for a short time.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Challenge(pub [u8; CHALLENGE_LEN]);

impl fmt::Debug for Challenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Challenge({:02x}{:02x}..)", self.0[0], self.0[1])
    }
}

/// The public half of a guest's key: an Ed25519 public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GuestPublicKey(pub [u8; 32]);

/// A guest's proof that it holds the key: its signature of a challenge, for one game.
/// `placewright-login` makes and checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestProof {
    /// The game the guest is logging in to. The signature covers it.
    pub game: GameId,
    pub key: GuestPublicKey,
    pub challenge: Challenge,
    /// Ed25519, of the message `placewright_login::proof_message` makes.
    pub signature: [u8; 64],
}

/// What a user shows to prove who they are.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Login {
    /// Whoever is at this machine, with nothing to prove.
    Local,
    /// A guest key, proved by signing a challenge.
    Guest(GuestProof),
    /// A session given at an earlier sign-in.
    Session(SessionToken),
}

/// Who a login turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub user: UserId,
    /// `Player.Name`.
    pub name: String,
    /// `Player.DisplayName`.
    pub display_name: String,
}

/// Something a user proves themselves with, attached to one user record.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Credential {
    /// A guest's key pair, made by the client on its first run.
    GuestKey(GuestPublicKey),
    /// A Steam account, by its SteamID64 in decimal digits.
    Steam(String),
    /// A Google account, by the `sub` of its ID token.
    Google(String),
    /// An email, as it is looked up, with a password kept beside it.
    Email(String),
}

impl Credential {
    /// The name of the credential's kind, as a store keeps it.
    pub fn kind(&self) -> &'static str {
        match self {
            Credential::GuestKey(_) => "guest-key",
            Credential::Steam(_) => "steam",
            Credential::Google(_) => "google",
            Credential::Email(_) => "email",
        }
    }

    /// What names the credential among those of its kind.
    pub fn id(&self) -> &[u8] {
        match self {
            Credential::GuestKey(key) => &key.0,
            Credential::Steam(id) | Credential::Google(id) | Credential::Email(id) => id.as_bytes(),
        }
    }

    /// `Name` and `DisplayName` of a new user first seen with this credential, whose
    /// provider calls it `given`, if it said. As on Roblox, `DisplayName` is the `Name`
    /// until the user sets one.
    pub fn new_user_names(&self, user: UserId, given: Option<&str>) -> (String, String) {
        let name = match (self, given) {
            (_, Some(given)) => given.to_owned(),
            (Credential::GuestKey(_), None) => format!("Guest{user}"),
            (_, None) => format!("Player{user}"),
        };
        (name.clone(), name)
    }
}

/// Why a login was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoginRefusal {
    /// The challenge was not given out here, or has already been used.
    UnknownChallenge,
    /// The challenge's time is up.
    ChallengeExpired,
    /// The proof is for another game than the challenge or the join.
    WrongGame,
    /// The public key is no Ed25519 public key that may sign.
    BadKey,
    /// The signature is not the key's signature of the challenge.
    BadSignature,
    /// Too many challenges are waiting to be answered; try again shortly.
    Busy,
    /// The email is not registered or the password is not its: never which.
    WrongPassword,
    /// Too many logins were tried for the email, or from the address.
    TooManyAttempts,
    /// An account with the email to register is there already.
    EmailTaken,
    /// What was given as an email is none.
    BadEmail,
    /// The password to register is too short.
    ShortPassword,
    /// The password to register is too long.
    LongPassword,
    /// The user name to register is not one.
    BadName,
    /// The provider's answer does not prove who signed in.
    Unproven,
    /// The session has run out or was logged off.
    SessionEnded,
}

impl fmt::Display for LoginRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LoginRefusal::UnknownChallenge => "the login's challenge is unknown or already used",
            LoginRefusal::ChallengeExpired => "the login's challenge has expired",
            LoginRefusal::WrongGame => "the login is for another game",
            LoginRefusal::BadKey => "the guest key is not a usable key",
            LoginRefusal::BadSignature => "the guest key's signature does not match",
            LoginRefusal::Busy => "the server is busy with other logins",
            LoginRefusal::WrongPassword => "the email or the password is wrong",
            LoginRefusal::TooManyAttempts => {
                "there were too many attempts; wait some minutes and try again"
            }
            LoginRefusal::EmailTaken => "an account with this email is registered already",
            LoginRefusal::BadEmail => "that is not an email address",
            LoginRefusal::ShortPassword => "a password needs at least 8 characters",
            LoginRefusal::LongPassword => "a password has at most 128 characters",
            LoginRefusal::BadName => "a user name is 3 to 20 letters, digits and underscores",
            LoginRefusal::Unproven => "the sign-in page's answer could not be verified",
            LoginRefusal::SessionEnded => "the login has ended",
        })
    }
}

/// A login was not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoginError {
    /// This provider does not take this kind of login.
    Unsupported,
    /// The provider could not answer.
    Failed(String),
    /// The login did not prove what it claimed.
    Refused(LoginRefusal),
}

impl fmt::Display for LoginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoginError::Unsupported => f.write_str("this kind of login is not accepted here"),
            LoginError::Failed(why) => write!(f, "the login failed: {why}"),
            LoginError::Refused(why) => write!(f, "the login was refused: {why}"),
        }
    }
}

impl std::error::Error for LoginError {}

impl LoginError {
    /// The error as a sentence for the login screen.
    pub fn sentence(&self) -> String {
        let words = match self {
            LoginError::Refused(why) => why.to_string(),
            other => other.to_string(),
        };
        let mut letters = words.chars();
        let first = letters.next().map(char::to_uppercase);
        let first = first.into_iter().flatten().collect::<String>();
        format!("{first}{}.", letters.as_str())
    }
}

/// Turns a login into a user. The same login always gives the same user id.
pub trait Identity {
    /// The ways it lets players log in, with no secret, for a client to offer them. By
    /// default guests alone, for whom a client shows no login screen.
    fn ways(&self) -> Logins {
        Logins::default()
    }

    /// A new challenge for a guest of the game to sign. A provider that takes no
    /// guest keys answers [`LoginError::Unsupported`].
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError> {
        let _ = game;
        Err(LoginError::Unsupported)
    }

    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;

    /// A new challenge to go with a player to a provider's sign-in page and come back
    /// with its answer. It is good for one sign-in, for long enough to make it.
    fn page_challenge(&mut self) -> Result<Challenge, LoginError> {
        Err(LoginError::Unsupported)
    }

    /// Begins a sign-in from the network address `from`, if there is one. Nothing here
    /// waits on a provider or on a password's hash: the answer comes from
    /// [`poll_sign_ins`](Identity::poll_sign_ins), unless it is refused at once.
    fn sign_in(&mut self, sign_in: SignIn, from: Option<IpAddr>) -> Result<RequestId, LoginError> {
        let _ = (sign_in, from);
        Err(LoginError::Unsupported)
    }

    /// The sign-ins answered since the last call.
    fn poll_sign_ins(&mut self) -> Vec<(RequestId, Result<SignedIn, LoginError>)> {
        Vec::new()
    }

    /// Ends a session. One that is not there is ended already.
    fn sign_off(&mut self, token: &SessionToken) -> Result<(), LoginError> {
        let _ = token;
        Err(LoginError::Unsupported)
    }
}

/// One fixed user, for a game played alone: every local login is that user.
#[derive(Clone, Debug)]
pub struct LocalIdentity {
    user: UserRecord,
}

impl LocalIdentity {
    pub fn new(user: UserRecord) -> Self {
        LocalIdentity { user }
    }
}

impl Default for LocalIdentity {
    /// The user named `Player`, with the id 1.
    fn default() -> Self {
        LocalIdentity::new(UserRecord {
            user: UserId(1),
            name: "Player".to_owned(),
            display_name: "Player".to_owned(),
        })
    }
}

impl Identity for LocalIdentity {
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError> {
        match login {
            Login::Local => Ok(self.user.clone()),
            _ => Err(LoginError::Unsupported),
        }
    }
}

/// The hash of a session's token, which is all a store keeps of it.
pub type SessionHash = [u8; 32];

/// One thing asked of [`UserRecords`].
#[derive(Clone, PartialEq, Eq)]
pub enum UserAsk {
    /// The user a credential is attached to, or a new one with it. A user already there
    /// takes the name `given`, if there is one: a provider's names change.
    Find {
        credential: Credential,
        given: Option<String>,
    },
    /// A new user with an email and its password's hash. Answered with no user if the
    /// email has one.
    Register {
        email: String,
        hash: String,
        name: String,
    },
    /// The user an email is attached to, with its password's hash.
    Password { email: String },
    /// Keeps a session until `expires_ms`, and drops those that have run out by `now_ms`.
    Keep {
        session: SessionHash,
        user: UserId,
        now_ms: u64,
        expires_ms: u64,
    },
    /// The user of a session that has not run out by `now_ms`, which then lasts until
    /// `expires_ms`.
    Renew {
        session: SessionHash,
        now_ms: u64,
        expires_ms: u64,
    },
    /// Forgets a session.
    End { session: SessionHash },
}

/// The answer to a [`UserAsk`].
#[derive(Clone, PartialEq, Eq)]
pub enum UserReply {
    /// A user, or none.
    User(Option<UserRecord>),
    /// A user and its password's hash.
    Password(UserRecord, String),
    Done,
}

/// The user records an identity provider keeps, each with its credentials, and the
/// sessions of those signed in. A store that crosses a thread or a network waits behind
/// this; it is asked only at login, never in a game's frame.
pub trait UserRecords {
    /// Does one thing asked, in one step: two logins with the same new credential at
    /// once still get one user, and two registrations of one email one account.
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String>;

    /// The user the credential is attached to. A credential seen for the first time
    /// gets a new user, with an id never given before.
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        self.user_named(credential, None)
    }

    /// As [`user_for`](UserRecords::user_for), the user taking the name `given`.
    fn user_named(
        &mut self,
        credential: &Credential,
        given: Option<&str>,
    ) -> Result<UserRecord, String> {
        let ask = UserAsk::Find {
            credential: credential.clone(),
            given: given.map(str::to_owned),
        };
        match self.ask(ask)? {
            UserReply::User(Some(user)) => Ok(user),
            _ => Err("the user records gave no user".to_owned()),
        }
    }
}

/// User records in a map, gone when it is dropped. Ids count up from 1.
#[derive(Debug, Default)]
pub struct MemoryUserRecords {
    users: Vec<UserRecord>,
    credentials: HashMap<Credential, UserId>,
    passwords: HashMap<String, String>,
    sessions: HashMap<SessionHash, (UserId, u64)>,
}

impl MemoryUserRecords {
    pub fn new() -> Self {
        MemoryUserRecords::default()
    }

    fn user(&mut self, user: UserId) -> &mut UserRecord {
        &mut self.users[(user.0 - 1) as usize]
    }

    fn add(&mut self, credential: Credential, given: Option<&str>) -> UserRecord {
        let user = UserId(self.users.len() as i64 + 1);
        let (name, display_name) = credential.new_user_names(user, given);
        let record = UserRecord {
            user,
            name,
            display_name,
        };
        self.users.push(record.clone());
        self.credentials.insert(credential, user);
        record
    }
}

impl UserRecords for MemoryUserRecords {
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String> {
        Ok(match ask {
            UserAsk::Find { credential, given } => {
                let found = self.credentials.get(&credential).copied();
                UserReply::User(Some(match found {
                    None => self.add(credential, given.as_deref()),
                    Some(user) => {
                        let record = self.user(user);
                        if let Some(given) = given {
                            record.name.clone_from(&given);
                            record.display_name = given;
                        }
                        record.clone()
                    }
                }))
            }
            UserAsk::Register { email, hash, name } => {
                let credential = Credential::Email(email.clone());
                if self.credentials.contains_key(&credential) {
                    return Ok(UserReply::User(None));
                }
                self.passwords.insert(email, hash);
                UserReply::User(Some(self.add(credential, Some(&name))))
            }
            UserAsk::Password { email } => {
                let user = self.credentials.get(&Credential::Email(email.clone()));
                match (user.copied(), self.passwords.get(&email).cloned()) {
                    (Some(user), Some(hash)) => UserReply::Password(self.user(user).clone(), hash),
                    _ => UserReply::User(None),
                }
            }
            UserAsk::Keep {
                session,
                user,
                now_ms,
                expires_ms,
            } => {
                self.sessions.retain(|_, (_, until)| *until > now_ms);
                self.sessions.insert(session, (user, expires_ms));
                UserReply::Done
            }
            UserAsk::Renew {
                session,
                now_ms,
                expires_ms,
            } => match self.sessions.get_mut(&session) {
                Some((user, until)) if *until > now_ms => {
                    *until = expires_ms;
                    let user = *user;
                    UserReply::User(Some(self.user(user).clone()))
                }
                _ => UserReply::User(None),
            },
            UserAsk::End { session } => {
                self.sessions.remove(&session);
                UserReply::Done
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_login_is_always_the_same_user() {
        let mut identity = LocalIdentity::default();
        let first = identity.login(&Login::Local).unwrap();
        let second = identity.login(&Login::Local).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.user, UserId(1));
        assert_eq!(first.name, "Player");
        assert_eq!(identity.challenge(GameId(1)), Err(LoginError::Unsupported));
    }

    #[test]
    fn records_give_one_user_a_credential_and_new_ones_new_ids() {
        let mut records = MemoryUserRecords::new();
        let key = |byte| Credential::GuestKey(GuestPublicKey([byte; 32]));
        let first = records.user_for(&key(1)).unwrap();
        assert_eq!(first.user, UserId(1));
        assert_eq!(
            (first.name.as_str(), first.display_name.as_str()),
            ("Guest1", "Guest1")
        );
        assert_eq!(records.user_for(&key(2)).unwrap().user, UserId(2));
        assert_eq!(records.user_for(&key(1)).unwrap(), first);
    }

    #[test]
    fn records_in_memory_pass_the_checks_of_every_store() {
        crate::conformance::user_records(&mut MemoryUserRecords::new());
    }
}
