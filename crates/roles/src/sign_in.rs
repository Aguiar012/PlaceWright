//! Signing in at the login screen: what a player gives to say who they are, and the
//! session a login other than a guest's is given, which stands for it from then on.
//!
//! A guest proves its key at each join and has no session. Every other login costs the
//! player something, a password typed or a trip to a provider's page, so it is made
//! once and answered with a [`SessionToken`] the client keeps and shows at each join.

use std::fmt;

use crate::{Challenge, GameId, Logins, UserRecord};

/// The bytes of a [`SessionToken`].
pub const TOKEN_LEN: usize = 32;

/// A text that is never shown: a password, or what a provider gave for one use.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// Random bytes that stand for one login of a user until it is logged off or runs out.
/// Whoever holds it is that user, so the identity role keeps only its hash.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken(pub [u8; TOKEN_LEN]);

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(..)")
    }
}

/// What a player gives at the login screen, for every way but a guest's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignIn {
    /// An account registered with an email.
    Email { email: String, password: Secret },
    /// A new account.
    Register {
        email: String,
        name: String,
        password: Secret,
    },
    /// What Steam's sign-in page sent back: the fields named `openid.*`, as they came.
    Steam {
        challenge: Challenge,
        fields: Vec<(String, String)>,
    },
    /// The code Google's sign-in page sent back to a program on the player's machine,
    /// with what shows that the same program asked for it.
    GoogleCode {
        challenge: Challenge,
        code: Secret,
        verifier: Secret,
        redirect: String,
    },
    /// The ID token Google's sign-in page sent back to a page.
    GoogleToken { challenge: Challenge, token: Secret },
}

/// A login that was accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    pub token: SessionToken,
    pub user: UserRecord,
}

/// Whom a client's joins are as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EnterAs {
    /// The guest the client's key is.
    #[default]
    Guest,
    /// The user a session is of.
    Session(SessionToken),
}

/// What a login screen asks of a client's coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginAsk {
    /// The ways the game's players may log in, and what else its host has set.
    Ways,
    /// A challenge to send with the player to a provider's page.
    Challenge,
    SignIn(GameId, SignIn),
    /// Ends a session.
    SignOff(SessionToken),
    /// Deletes the user that the link's guest or a session proves, with all that is kept of
    /// them. The session is of a login made for it: see
    /// [`Identity::delete`](crate::Identity::delete).
    Delete(GameId, EnterAs),
}

/// What the host of a game has set for its players, which stands in place of what the game
/// was built with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostSettings {
    /// Whether the game has the engine's chat. `None` leaves it as it was built.
    pub chat: Option<bool>,
}

/// The answer to a [`LoginAsk`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginReply {
    /// The ways, with no secret, and what else the game's host has set.
    Ways(Logins, HostSettings),
    Challenge(Challenge),
    SignedIn(SignedIn),
    SignedOff,
    Deleted,
}
