//! The messages between a client and its coordinator, as frames of bytes that any
//! carrier takes as they are: an HTTPS request's body and its answer's, or a call in
//! the same process. The coordinator's side is [`Desk`], from a request's bytes to the
//! answer's.
//!
//! Every request starts with the client's build id, so that a coordinator of any
//! build can read it and refuse another build with words the player understands.

use std::net::IpAddr;

use placewright_roles::{
    admit, build, AdmitError, Challenge, ClientJoin, Coordinator, EnterAs, GameId, GuestProof,
    GuestPublicKey, HostSettings, Identity, JoinAnswer, Login, LoginAsk, LoginError, LoginRefusal,
    LoginReply, Logins, PlaceId, RequestId, Secret, ServerAddress, ServerId, SessionToken, SignIn,
    SignedIn, Ticket, UserId, UserRecord, CHALLENGE_LEN,
};
use placewright_transport::{decode, encode, FrameError, Message, Reader, Writer};

use crate::GuestKey;

/// The path of the coordinator's HTTP API these frames are posted to.
pub const JOIN_PATH: &str = "/v1/join";

/// The codes of a [`FromCoordinator::Refused`].
pub mod refusal {
    /// The client is from another build, or sent what this build cannot read.
    pub const WRONG_BUILD: u32 = 1;
    /// The login proved nobody.
    pub const LOGIN: u32 = 2;
    /// The login was good but no server could be given.
    pub const JOIN: u32 = 3;
    /// The session the join was made with has ended: the player logs in again.
    pub const SESSION: u32 = 4;
    /// The user is banned. The message says why and for how long.
    pub const BARRED: u32 = 5;
}

/// From a client to its coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToCoordinator {
    /// Asks for a challenge to sign, to log in to `game`.
    Challenge { build: String, game: GameId },
    /// Asks to play a place, as the user the login proves: a guest's proof or a session.
    Join {
        build: String,
        game: GameId,
        place: PlaceId,
        login: Login,
    },
    /// Asks for a challenge to take to a provider's sign-in page.
    PageChallenge { build: String },
    /// Signs in at the login screen.
    SignIn {
        build: String,
        game: GameId,
        sign_in: SignIn,
    },
    /// Ends a session.
    SignOff { build: String, token: SessionToken },
    /// Asks which ways the game's players may log in.
    Ways { build: String },
    /// Asks to delete the user a login proves: a guest's proof made for that, or a session
    /// of a login made just before.
    Delete {
        build: String,
        game: GameId,
        login: Login,
    },
}

/// From a coordinator to a client: the answer to one [`ToCoordinator`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromCoordinator {
    Challenge(Challenge),
    /// The server to connect to with its ticket, and who the login proved.
    Joined {
        answer: JoinAnswer,
        user: UserRecord,
    },
    /// The session of a sign-in, and who it is of.
    SignedIn(SignedIn),
    SignedOff,
    /// The ways players may log in, with no secret, and what else the host has set.
    Ways(Logins, HostSettings),
    /// The user is deleted.
    Deleted,
    /// No. `message` is for the player, as it is.
    Refused {
        code: u32,
        message: String,
    },
}

const CHALLENGE: u8 = 1;
const JOIN: u8 = 2;
const PAGE_CHALLENGE: u8 = 3;
const SIGN_IN: u8 = 4;
const SIGN_OFF: u8 = 5;
const WAYS: u8 = 6;
const DELETE: u8 = 7;

const BY_GUEST: u8 = 1;
const BY_SESSION: u8 = 2;

const WITH_EMAIL: u8 = 1;
const REGISTER: u8 = 2;
const WITH_STEAM: u8 = 3;
const WITH_GOOGLE_CODE: u8 = 4;
const WITH_GOOGLE_TOKEN: u8 = 5;

/// What a host has set of what a game has, or that it has not.
const AS_BUILT: u8 = 0;
const OFF: u8 = 1;
const ON: u8 = 2;

/// The most fields of a provider's answer that are read.
const MOST_FIELDS: u32 = 32;

const ANSWER_CHALLENGE: u8 = 1;
const JOINED: u8 = 2;
const REFUSED: u8 = 3;
const SIGNED_IN: u8 = 4;
const SIGNED_OFF: u8 = 5;
const ANSWER_WAYS: u8 = 6;
const DELETED: u8 = 7;

fn write_fixed(out: &mut Writer, bytes: &[u8]) {
    for &byte in bytes {
        out.u8(byte);
    }
}

fn read_challenge_bytes(payload: &mut Reader<'_>) -> Result<Challenge, FrameError> {
    Ok(Challenge(payload.fixed::<CHALLENGE_LEN>()?))
}

fn read_secret(payload: &mut Reader<'_>) -> Result<Secret, FrameError> {
    Ok(Secret(payload.str()?.to_owned()))
}

fn write_user(out: &mut Writer, user: &UserRecord) {
    out.u64(user.user.0 as u64);
    out.str(&user.name);
    out.str(&user.display_name);
}

fn read_user(payload: &mut Reader<'_>) -> Result<UserRecord, FrameError> {
    Ok(UserRecord {
        user: UserId(payload.u64()? as i64),
        name: payload.str()?.to_owned(),
        display_name: payload.str()?.to_owned(),
    })
}

/// The ways, each a flag, and Google's client ids, each empty for none. A secret is never
/// written.
fn write_ways(out: &mut Writer, ways: &Logins) {
    let flags = [ways.guest, ways.steam, ways.google, ways.email];
    for flag in flags {
        out.u8(u8::from(flag));
    }
    for id in [&ways.google_client, &ways.google_web_client] {
        out.str(id.as_deref().unwrap_or_default());
    }
}

fn read_ways(payload: &mut Reader<'_>) -> Result<Logins, FrameError> {
    let [guest, steam, google, email] = payload.fixed::<4>()?.map(|flag| flag != 0);
    let mut id = || {
        let id = payload.str()?;
        Ok::<_, FrameError>((!id.is_empty()).then(|| id.to_owned()))
    };
    Ok(Logins {
        guest,
        steam,
        google,
        email,
        google_client: id()?,
        google_secret: None,
        google_web_client: id()?,
    })
}

fn write_login(out: &mut Writer, login: &Login) {
    match login {
        Login::Guest(proof) => {
            out.u8(BY_GUEST);
            out.u64(proof.game.0);
            write_fixed(out, &proof.key.0);
            write_fixed(out, &proof.challenge.0);
            write_fixed(out, &proof.signature);
        }
        Login::Session(token) => {
            out.u8(BY_SESSION);
            write_fixed(out, &token.0);
        }
        // No other login crosses: the other end refuses it.
        _ => out.u8(0),
    }
}

fn read_a_login(payload: &mut Reader<'_>) -> Result<Login, FrameError> {
    Ok(match payload.u8()? {
        BY_GUEST => Login::Guest(GuestProof {
            game: GameId(payload.u64()?),
            key: GuestPublicKey(payload.fixed()?),
            challenge: read_challenge_bytes(payload)?,
            signature: payload.fixed()?,
        }),
        BY_SESSION => Login::Session(SessionToken(payload.fixed()?)),
        other => return Err(FrameError::UnknownKind(other)),
    })
}

fn write_sign_in(out: &mut Writer, sign_in: &SignIn) {
    match sign_in {
        SignIn::Email { email, password } => {
            out.u8(WITH_EMAIL);
            out.str(email);
            out.str(&password.0);
        }
        SignIn::Register {
            email,
            name,
            password,
        } => {
            out.u8(REGISTER);
            out.str(email);
            out.str(name);
            out.str(&password.0);
        }
        SignIn::Steam { challenge, fields } => {
            out.u8(WITH_STEAM);
            write_fixed(out, &challenge.0);
            out.u32(fields.len() as u32);
            for (name, value) in fields {
                out.str(name);
                out.str(value);
            }
        }
        SignIn::GoogleCode {
            challenge,
            code,
            verifier,
            redirect,
        } => {
            out.u8(WITH_GOOGLE_CODE);
            write_fixed(out, &challenge.0);
            out.str(&code.0);
            out.str(&verifier.0);
            out.str(redirect);
        }
        SignIn::GoogleToken { challenge, token } => {
            out.u8(WITH_GOOGLE_TOKEN);
            write_fixed(out, &challenge.0);
            out.str(&token.0);
        }
        // A way added to the roles and not here reads as nothing, and is refused.
        _ => out.u8(0),
    }
}

fn read_sign_in(payload: &mut Reader<'_>) -> Result<SignIn, FrameError> {
    Ok(match payload.u8()? {
        WITH_EMAIL => SignIn::Email {
            email: payload.str()?.to_owned(),
            password: read_secret(payload)?,
        },
        REGISTER => SignIn::Register {
            email: payload.str()?.to_owned(),
            name: payload.str()?.to_owned(),
            password: read_secret(payload)?,
        },
        WITH_STEAM => {
            let challenge = read_challenge_bytes(payload)?;
            let count = payload.u32()?;
            if count > MOST_FIELDS {
                return Err(FrameError::Payload("too many fields".to_owned()));
            }
            let mut fields = Vec::new();
            for _ in 0..count {
                fields.push((payload.str()?.to_owned(), payload.str()?.to_owned()));
            }
            SignIn::Steam { challenge, fields }
        }
        WITH_GOOGLE_CODE => SignIn::GoogleCode {
            challenge: read_challenge_bytes(payload)?,
            code: read_secret(payload)?,
            verifier: read_secret(payload)?,
            redirect: payload.str()?.to_owned(),
        },
        WITH_GOOGLE_TOKEN => SignIn::GoogleToken {
            challenge: read_challenge_bytes(payload)?,
            token: read_secret(payload)?,
        },
        other => return Err(FrameError::UnknownKind(other)),
    })
}

impl Message for ToCoordinator {
    fn kind(&self) -> u8 {
        match self {
            ToCoordinator::Challenge { .. } => CHALLENGE,
            ToCoordinator::Join { .. } => JOIN,
            ToCoordinator::PageChallenge { .. } => PAGE_CHALLENGE,
            ToCoordinator::SignIn { .. } => SIGN_IN,
            ToCoordinator::SignOff { .. } => SIGN_OFF,
            ToCoordinator::Ways { .. } => WAYS,
            ToCoordinator::Delete { .. } => DELETE,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            ToCoordinator::Challenge { build, game } => {
                out.str(build);
                out.u64(game.0);
            }
            ToCoordinator::Join {
                build,
                game,
                place,
                login,
            } => {
                out.str(build);
                out.u64(game.0);
                out.u64(place.0);
                write_login(out, login);
            }
            ToCoordinator::Delete { build, game, login } => {
                out.str(build);
                out.u64(game.0);
                write_login(out, login);
            }
            ToCoordinator::PageChallenge { build } | ToCoordinator::Ways { build } => {
                out.str(build);
            }
            ToCoordinator::SignIn {
                build,
                game,
                sign_in,
            } => {
                out.str(build);
                out.u64(game.0);
                write_sign_in(out, sign_in);
            }
            ToCoordinator::SignOff { build, token } => {
                out.str(build);
                write_fixed(out, &token.0);
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        let build = payload.str()?.to_owned();
        Ok(match kind {
            CHALLENGE => ToCoordinator::Challenge {
                build,
                game: GameId(payload.u64()?),
            },
            JOIN => ToCoordinator::Join {
                build,
                game: GameId(payload.u64()?),
                place: PlaceId(payload.u64()?),
                login: read_a_login(payload)?,
            },
            DELETE => ToCoordinator::Delete {
                build,
                game: GameId(payload.u64()?),
                login: read_a_login(payload)?,
            },
            PAGE_CHALLENGE => ToCoordinator::PageChallenge { build },
            WAYS => ToCoordinator::Ways { build },
            SIGN_IN => ToCoordinator::SignIn {
                build,
                game: GameId(payload.u64()?),
                sign_in: read_sign_in(payload)?,
            },
            SIGN_OFF => ToCoordinator::SignOff {
                build,
                token: SessionToken(payload.fixed()?),
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}

impl Message for FromCoordinator {
    fn kind(&self) -> u8 {
        match self {
            FromCoordinator::Challenge(_) => ANSWER_CHALLENGE,
            FromCoordinator::Joined { .. } => JOINED,
            FromCoordinator::Refused { .. } => REFUSED,
            FromCoordinator::SignedIn(_) => SIGNED_IN,
            FromCoordinator::SignedOff => SIGNED_OFF,
            FromCoordinator::Ways(..) => ANSWER_WAYS,
            FromCoordinator::Deleted => DELETED,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            FromCoordinator::Challenge(challenge) => write_fixed(out, &challenge.0),
            FromCoordinator::Joined { answer, user } => {
                out.u64(answer.server.0);
                out.str(&answer.address.0);
                out.bytes(&answer.ticket.0);
                write_user(out, user);
            }
            FromCoordinator::SignedIn(SignedIn { token, user }) => {
                write_fixed(out, &token.0);
                write_user(out, user);
            }
            FromCoordinator::SignedOff | FromCoordinator::Deleted => {}
            FromCoordinator::Ways(ways, host) => {
                write_ways(out, ways);
                out.u8(match host.chat {
                    None => AS_BUILT,
                    Some(false) => OFF,
                    Some(true) => ON,
                });
            }
            FromCoordinator::Refused { code, message } => {
                out.u32(*code);
                out.str(message);
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            ANSWER_CHALLENGE => FromCoordinator::Challenge(read_challenge_bytes(payload)?),
            JOINED => FromCoordinator::Joined {
                answer: JoinAnswer {
                    server: ServerId(payload.u64()?),
                    address: ServerAddress(payload.str()?.to_owned()),
                    ticket: Ticket(payload.bytes()?.to_vec()),
                },
                user: read_user(payload)?,
            },
            SIGNED_IN => FromCoordinator::SignedIn(SignedIn {
                token: SessionToken(payload.fixed()?),
                user: read_user(payload)?,
            }),
            SIGNED_OFF => FromCoordinator::SignedOff,
            DELETED => FromCoordinator::Deleted,
            ANSWER_WAYS => {
                let ways = read_ways(payload)?;
                let chat = match payload.u8()? {
                    AS_BUILT => None,
                    chat => Some(chat == ON),
                };
                FromCoordinator::Ways(ways, HostSettings { chat })
            }
            REFUSED => FromCoordinator::Refused {
                code: payload.u32()?,
                message: payload.str()?.to_owned(),
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}

/// The frame of a message. Only a message over the frame's 16 MiB limit cannot be
/// made, and none of these comes near it.
fn frame(message: &impl Message) -> Vec<u8> {
    encode(message).unwrap_or_default()
}

fn wrong_build(client: &str) -> FromCoordinator {
    FromCoordinator::Refused {
        code: refusal::WRONG_BUILD,
        message: build::wrong_build(client, build::id()),
    }
}

fn refused(code: u32, message: impl ToString) -> FromCoordinator {
    FromCoordinator::Refused {
        code,
        message: message.to_string(),
    }
}

/// The coordinator's side: answers clients' requests, each kept with a `T` that says
/// where its answer goes. A sign-in is answered later than it is taken, since a
/// provider or a password's hash is waited for elsewhere; everything else at once.
pub struct Desk<T> {
    settings: HostSettings,
    waiting: Vec<(RequestId, T)>,
}

impl<T> Default for Desk<T> {
    fn default() -> Self {
        Desk {
            settings: HostSettings::default(),
            waiting: Vec::new(),
        }
    }
}

impl<T> Desk<T> {
    /// One that tells clients what the game's host has set.
    pub fn telling(settings: HostSettings) -> Self {
        Desk {
            settings,
            ..Desk::default()
        }
    }

    /// Takes the bytes of one request, from the network address `from` if there is one,
    /// and gives the bytes of its answer, or nothing for one that
    /// [`answered`](Desk::answered) gives later. A request of another build, or one this
    /// build cannot read, is refused with [`refusal::WRONG_BUILD`] before anything else
    /// is done.
    pub fn take(
        &mut self,
        identity: &mut dyn Identity,
        coordinator: &mut dyn Coordinator,
        request: &[u8],
        from: Option<IpAddr>,
        to: T,
    ) -> Option<(T, Vec<u8>)> {
        let answer = match decode::<ToCoordinator>(request) {
            Err(_) => refused(refusal::WRONG_BUILD, build::unreadable_build(build::id())),
            Ok(request) if request.build() != build::id() => wrong_build(request.build()),
            Ok(ToCoordinator::SignIn { sign_in, .. }) => match identity.sign_in(sign_in, from) {
                Ok(id) => {
                    self.waiting.push((id, to));
                    return None;
                }
                Err(error) => refused(refusal::LOGIN, error.sentence()),
            },
            Ok(ToCoordinator::Ways { .. }) => FromCoordinator::Ways(identity.ways(), self.settings),
            Ok(request) => answer(identity, coordinator, request, from),
        };
        Some((to, frame(&answer)))
    }

    /// The answers of the sign-ins that have been decided since the last call.
    pub fn answered(&mut self, identity: &mut dyn Identity) -> Vec<(T, Vec<u8>)> {
        let decided = identity.poll_sign_ins().into_iter();
        decided
            .filter_map(|(id, result)| {
                let at = self
                    .waiting
                    .iter()
                    .position(|(waiting, _)| *waiting == id)?;
                let answer = match result {
                    Ok(signed_in) => FromCoordinator::SignedIn(signed_in),
                    Err(error) => refused(refusal::LOGIN, error.sentence()),
                };
                Some((self.waiting.swap_remove(at).1, frame(&answer)))
            })
            .collect()
    }
}

impl ToCoordinator {
    fn build(&self) -> &str {
        match self {
            ToCoordinator::Challenge { build, .. }
            | ToCoordinator::Join { build, .. }
            | ToCoordinator::PageChallenge { build }
            | ToCoordinator::Ways { build }
            | ToCoordinator::SignIn { build, .. }
            | ToCoordinator::SignOff { build, .. }
            | ToCoordinator::Delete { build, .. } => build,
        }
    }
}

/// The answer to a request of this build that is answered at once.
fn answer(
    identity: &mut dyn Identity,
    coordinator: &mut dyn Coordinator,
    request: ToCoordinator,
    from: Option<IpAddr>,
) -> FromCoordinator {
    let challenge = |given: Result<Challenge, LoginError>| match given {
        Ok(challenge) => FromCoordinator::Challenge(challenge),
        Err(error) => refused(refusal::LOGIN, error),
    };
    match request {
        ToCoordinator::Challenge { game, .. } => challenge(identity.challenge(game)),
        ToCoordinator::PageChallenge { .. } => challenge(identity.page_challenge()),
        ToCoordinator::SignOff { token, .. } => match identity.sign_off(&token) {
            Ok(()) => FromCoordinator::SignedOff,
            Err(error) => refused(refusal::LOGIN, error),
        },
        ToCoordinator::Delete { login, .. } => match identity.delete(&login) {
            Ok(()) => FromCoordinator::Deleted,
            Err(error) => refused(refusal::LOGIN, error.sentence()),
        },
        // Both are answered at the desk.
        ToCoordinator::Ways { .. } | ToCoordinator::SignIn { .. } => {
            refused(refusal::LOGIN, LoginError::Unsupported)
        }
        ToCoordinator::Join {
            build,
            game,
            place,
            login,
        } => {
            let request = ClientJoin {
                build,
                game,
                place,
                login,
            };
            match admit(identity, coordinator, &request, from) {
                Ok((answer, user)) => FromCoordinator::Joined { answer, user },
                Err(error) => refused(
                    match error {
                        AdmitError::WrongBuild { .. } => refusal::WRONG_BUILD,
                        AdmitError::Login(LoginError::Refused(LoginRefusal::SessionEnded)) => {
                            refusal::SESSION
                        }
                        AdmitError::Login(_) => refusal::LOGIN,
                        AdmitError::Barred(_) => refusal::BARRED,
                        _ => refusal::JOIN,
                    },
                    error,
                ),
            }
        }
    }
}

/// A client's request for a challenge to log in to `game`.
pub fn challenge_request(game: GameId) -> Vec<u8> {
    frame(&ToCoordinator::Challenge {
        build: build::id().to_owned(),
        game,
    })
}

/// A client's request to play `place` of `game`, as the user `login` proves.
pub fn join_request(login: Login, game: GameId, place: PlaceId) -> Vec<u8> {
    frame(&ToCoordinator::Join {
        build: build::id().to_owned(),
        game,
        place,
        login,
    })
}

/// A login screen's request.
pub fn login_request(ask: LoginAsk) -> Vec<u8> {
    let build = build::id().to_owned();
    frame(&match ask {
        LoginAsk::Ways => ToCoordinator::Ways { build },
        LoginAsk::Challenge => ToCoordinator::PageChallenge { build },
        LoginAsk::SignIn(game, sign_in) => ToCoordinator::SignIn {
            build,
            game,
            sign_in,
        },
        LoginAsk::SignOff(token) => ToCoordinator::SignOff { build, token },
        LoginAsk::Delete(game, entry) => ToCoordinator::Delete {
            build,
            game,
            login: match entry {
                EnterAs::Session(token) => Login::Session(token),
                // A guest's needs a challenge first: see `ask_login`.
                EnterAs::Guest => Login::Local,
            },
        },
    })
}

/// A client's request to delete the user `login` proves.
pub fn delete_request(login: Login, game: GameId) -> Vec<u8> {
    frame(&ToCoordinator::Delete {
        build: build::id().to_owned(),
        game,
        login,
    })
}

/// Asks what a login screen asks and reads the answer, sending each request with `exchange`,
/// which waits for its answer. `key` is the client's own.
pub fn ask_login(
    mut exchange: impl FnMut(&[u8]) -> Result<Vec<u8>, String>,
    key: &GuestKey,
    ask: LoginAsk,
) -> Result<LoginReply, String> {
    let request = match ask {
        LoginAsk::Delete(game, EnterAs::Guest) => {
            let challenge = read_challenge(&exchange(&challenge_request(game))?)?;
            delete_request(key.delete(game, &challenge), game)
        }
        ask => login_request(ask),
    };
    read_login(&exchange(&request)?)
}

/// The coordinator's answer to a [`login_request`].
pub fn read_login(answer: &[u8]) -> Result<LoginReply, String> {
    match read_answer(answer)? {
        FromCoordinator::Challenge(challenge) => Ok(LoginReply::Challenge(challenge)),
        FromCoordinator::SignedIn(signed_in) => Ok(LoginReply::SignedIn(signed_in)),
        FromCoordinator::SignedOff => Ok(LoginReply::SignedOff),
        FromCoordinator::Deleted => Ok(LoginReply::Deleted),
        FromCoordinator::Ways(ways, host) => Ok(LoginReply::Ways(ways, host)),
        _ => Err("the coordinator answered a login with something else".to_owned()),
    }
}

/// Whether the coordinator's answer refuses a join because its session has ended.
pub fn is_session_ended(answer: &[u8]) -> bool {
    matches!(
        decode(answer),
        Ok(FromCoordinator::Refused {
            code: refusal::SESSION,
            ..
        })
    )
}

/// A join that was not made: words for the player, and whether it was refused because
/// the session has ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotJoined {
    pub why: String,
    pub session_ended: bool,
}

impl From<String> for NotJoined {
    fn from(why: String) -> NotJoined {
        NotJoined {
            why,
            session_ended: false,
        }
    }
}

/// Joins `place` of `game` as the guest `key` is or as a session's user, sending each
/// request with `exchange`, which waits for its answer.
pub fn join(
    mut exchange: impl FnMut(&[u8]) -> Result<Vec<u8>, String>,
    key: &GuestKey,
    entry: &EnterAs,
    game: GameId,
    place: PlaceId,
) -> Result<(JoinAnswer, UserRecord), NotJoined> {
    let login = match entry {
        EnterAs::Guest => {
            let answer = exchange(&challenge_request(game))?;
            key.login(game, &read_challenge(&answer)?)
        }
        EnterAs::Session(token) => Login::Session(token.clone()),
    };
    let answer = exchange(&join_request(login, game, place))?;
    read_joined(&answer).map_err(|why| NotJoined {
        why,
        session_ended: is_session_ended(&answer),
    })
}

/// Reads the coordinator's answer. A refusal is an error whose words are for the
/// player, and so is an answer this build cannot read.
pub fn read_answer(answer: &[u8]) -> Result<FromCoordinator, String> {
    match decode::<FromCoordinator>(answer) {
        Ok(FromCoordinator::Refused { message, .. }) => Err(message),
        Ok(answer) => Ok(answer),
        Err(_) => Err(
            "The server's answer could not be read: this copy of the game is probably a \
             different version from the server's. Get the current version of the game and \
             try again."
                .to_owned(),
        ),
    }
}

/// The challenge in the coordinator's answer to [`challenge_request`].
pub fn read_challenge(answer: &[u8]) -> Result<Challenge, String> {
    match read_answer(answer)? {
        FromCoordinator::Challenge(challenge) => Ok(challenge),
        _ => Err("the coordinator answered a challenge with something else".to_owned()),
    }
}

/// The server and ticket in the coordinator's answer to [`join_request`], and who
/// the login proved.
pub fn read_joined(answer: &[u8]) -> Result<(JoinAnswer, UserRecord), String> {
    match read_answer(answer)? {
        FromCoordinator::Joined { answer, user } => Ok((answer, user)),
        _ => Err("the coordinator answered a join with something else".to_owned()),
    }
}
