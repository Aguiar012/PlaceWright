//! What becomes of a user who is deleted: the note that says every game's stores are still to
//! be erased of them, the ban that outlives their account, and which of a game's keys are
//! about a user.
//!
//! The design is in `.claude/docs/design/account-deletion.md`.

use crate::{Ban, DataKey, DataRequest, Forget, GameId, Network, UserId};

/// How long a deleted user's number is kept after they were deleted, with how far each game's
/// stores are erased of them: 35 days.
pub const DELETION_KEPT_MS: u64 = 35 * DAY_MS;

/// The most deleted users given at once by [`UserAsk::Due`](crate::UserAsk::Due).
pub const MOST_DUE: u32 = 20;

const HOUR_MS: u64 = 60 * 60 * 1000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// How long after each pass over the stores the next is made. A later pass finds what a
/// script wrote after the one before it: a save that was tried again, or one from a machine
/// that could not be reached.
const AGAIN_MS: [u64; 3] = [HOUR_MS, DAY_MS - HOUR_MS, 27 * DAY_MS];

/// How far one game is with erasing its stores of a deleted user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Erasure {
    pub user: UserId,
    /// When the user was deleted.
    pub asked_ms: u64,
    /// How many times the stores were gone through.
    pub passes: u32,
    /// When they are to be again; `None` once it is done.
    pub next_ms: Option<u64>,
    /// How many keys the last pass left whose text has the user's number in it, or that are
    /// about others too.
    pub left: u64,
}

impl Erasure {
    /// What to note once a pass has left `left` keys.
    pub fn done(&self, game: GameId, left: u64, now_ms: u64) -> Erased {
        let again = AGAIN_MS.get(self.passes as usize);
        Erased {
            game,
            user: self.user,
            passes: self.passes + 1,
            next_ms: again.map(|after| now_ms.saturating_add(*after)),
            left,
            now_ms,
        }
    }
}

/// A pass over a game's stores was made for a deleted user: see [`Erasure`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Erased {
    pub game: GameId,
    pub user: UserId,
    pub passes: u32,
    pub next_ms: Option<u64>,
    pub left: u64,
    pub now_ms: u64,
}

/// What is kept of the ban of a user who was deleted. The admin's note is not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptBan {
    pub until_ms: Option<u64>,
    pub told: String,
    pub made_ms: u64,
    pub address: Option<Network>,
}

impl KeptBan {
    pub fn of_ban(ban: &Ban) -> KeptBan {
        KeptBan {
            until_ms: ban.until_ms,
            told: ban.told.clone(),
            made_ms: ban.made_ms,
            address: ban.address,
        }
    }

    /// The ban again, of a user.
    pub fn of(self, user: UserId) -> Ban {
        Ban {
            user,
            until_ms: self.until_ms,
            told: self.told,
            note: NOTE.to_owned(),
            made_ms: self.made_ms,
            address: self.address,
        }
    }

    pub fn holds(&self, now_ms: u64) -> bool {
        self.until_ms.is_none_or(|until| until > now_ms)
    }

    /// Drops the network once the ban no longer holds for it.
    pub fn forget_address(&mut self, now_ms: u64) {
        let until = self.clone().of(UserId(0)).address_until_ms();
        self.address = self
            .address
            .filter(|_| until.is_some_and(|until| until > now_ms));
    }
}

/// The note of a ban that came back with a new account.
pub const NOTE: &str = "Banned before they deleted their account and came back.";

/// Stands for the user's number in a [`PlayerKeys`], as in the templates Roblox erases data
/// stores by.
pub const USER_ID: &str = "{UserId}";

/// The keys a game keeps about one user, as the developer or the packager wrote them down. Each
/// text may have [`USER_ID`] in it, and one of them has.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlayerKeys {
    /// The name of the store, standard or ordered.
    pub store: String,
    pub scope: String,
    /// The key, or nothing for every key of the store in the scope.
    pub key: Option<String>,
}

impl PlayerKeys {
    /// The keys `key` of a store's usual scope.
    pub fn new(store: &str, key: &str) -> PlayerKeys {
        PlayerKeys {
            store: store.to_owned(),
            scope: "global".to_owned(),
            key: Some(key.to_owned()),
        }
    }

    /// Why it cannot be used, in words for the developer.
    pub fn check(&self) -> Result<(), String> {
        let key = self.key.as_deref();
        if self.store.is_empty() || self.scope.is_empty() || key == Some("") {
            return Err("the store, the scope and the key may not be empty".to_owned());
        }
        let has = |text: &str| text.contains(USER_ID);
        if !has(&self.store) && !has(&self.scope) && !key.is_some_and(has) {
            return Err(format!("none of its texts has {USER_ID} in it"));
        }
        let mut texts = [&self.store, &self.scope].into_iter().chain(&self.key);
        if texts.any(|text| text.contains(char::is_control)) {
            return Err("it has a character that is no text".to_owned());
        }
        Ok(())
    }

    /// The requests that erase the keys of a user, from standard and ordered stores.
    pub fn requests(&self, game: GameId, user: UserId) -> [DataRequest; 2] {
        let of = |text: &str| text.replace(USER_ID, &user.0.to_string());
        [false, true].map(|ordered| {
            DataRequest::Forget(Forget {
                game,
                ordered,
                store: of(&self.store),
                scope: of(&self.scope),
                key: self.key.as_deref().map(of),
            })
        })
    }

    /// Whether a key is one of a user's.
    pub fn is_of(&self, key: &DataKey, user: UserId) -> bool {
        self.requests(key.game, user)
            .into_iter()
            .any(|request| match request {
                DataRequest::Forget(forget) => forget.takes(key),
                _ => false,
            })
    }

    /// The keys as one line of text, which [`read`](Self::read) reads.
    pub fn write(&self) -> String {
        let mut line = format!("{}\t{}", self.store, self.scope);
        if let Some(key) = &self.key {
            line.push('\t');
            line.push_str(key);
        }
        line
    }

    pub fn read(line: &str) -> Option<PlayerKeys> {
        let mut parts = line.splitn(3, '\t');
        let keys = PlayerKeys {
            store: parts.next()?.to_owned(),
            scope: parts.next()?.to_owned(),
            key: parts.next().map(str::to_owned),
        };
        keys.check().ok().map(|()| keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_about_a_user_are_told_from_others() {
        let keys = PlayerKeys::new("coins", "Player_{UserId}");
        let key = |text: &str| DataKey::new(GameId(1), "coins", "global", text);
        assert!(keys.is_of(&key("Player_12"), UserId(12)));
        assert!(keys.is_of(&key("Player_12").ordered(), UserId(12)));
        assert!(!keys.is_of(&key("Player_123"), UserId(12)));
        let whole = PlayerKeys {
            store: "slots-{UserId}".to_owned(),
            scope: "global".to_owned(),
            key: None,
        };
        let slot = DataKey::new(GameId(1), "slots-12", "global", "b");
        assert!(whole.is_of(&slot, UserId(12)) && !whole.is_of(&slot, UserId(1)));
        for keys in [keys, whole] {
            assert_eq!(PlayerKeys::read(&keys.write()), Some(keys));
        }
        assert!(PlayerKeys::new("coins", "everyone").check().is_err());
        assert!(PlayerKeys::new("", "{UserId}").check().is_err());
        assert_eq!(PlayerKeys::read("coins\tglobal"), None);
    }

    #[test]
    fn the_stores_are_gone_through_four_times() {
        let mut erasure = Erasure {
            user: UserId(1),
            asked_ms: 0,
            passes: 0,
            next_ms: Some(0),
            left: 0,
        };
        let mut now_ms = 0;
        for passes in 1..=4 {
            let done = erasure.done(GameId(1), 0, now_ms);
            assert_eq!((done.passes, done.next_ms.is_none()), (passes, passes == 4));
            (erasure.passes, now_ms) = (done.passes, done.next_ms.unwrap_or(now_ms));
        }
        assert_eq!(now_ms, 28 * DAY_MS);
    }
}
