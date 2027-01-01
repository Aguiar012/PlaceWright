//! What is kept of a game's players beside what they log in with: when they were here, the
//! network they last came from, and who is banned.
//!
//! [`UserRecords`] keeps it, and a store of them does what is asked with a [`UserAsk`]. The
//! design is in `.claude/docs/design/identity.md`.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;

use crate::{ServerId, UserAsk, UserId, UserRecord, UserRecords};

/// The most characters of what a banned player is told, and of the admin's note: as many as
/// Roblox takes for the two reasons of `Players:BanAsync`.
pub const LONGEST_TOLD: usize = 400;
pub const LONGEST_NOTE: usize = 1000;

/// How long a ban holds for an address at most, in milliseconds: 30 days. Addresses pass from
/// one household to another.
pub const ADDRESS_BAN_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Where a player comes from, as far as it tells them from others: an IPv4 address, or the
/// /64 of an IPv6 one, which a provider gives one customer whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Network(IpAddr);

impl Network {
    pub fn of(address: IpAddr) -> Network {
        Network(match address.to_canonical() {
            IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) >> 64 << 64).into()),
            v4 => v4,
        })
    }

    /// Reads one as it is written.
    pub fn parse(text: &str) -> Option<Network> {
        let address = text.strip_suffix("/64").unwrap_or(text);
        address.parse().ok().map(Network::of)
    }
}

/// `192.0.2.1`, or `2001:db8::/64`.
impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            IpAddr::V4(v4) => v4.fmt(f),
            IpAddr::V6(v6) => write!(f, "{v6}/64"),
        }
    }
}

/// A ban to make. It takes the place of any the user has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewBan {
    pub user: UserId,
    /// When it ends, in milliseconds since the Unix epoch; `None` for never.
    pub until_ms: Option<u64>,
    /// What the player is told.
    pub told: String,
    /// What the admin wrote down for themselves.
    pub note: String,
    /// Whether it also holds for everyone at the network the user last came from, for
    /// [`ADDRESS_BAN_MS`] at most.
    pub address: bool,
    pub now_ms: u64,
}

impl NewBan {
    /// Why it cannot be made, in words for the admin.
    pub fn check(&self) -> Result<(), String> {
        for (what, text, most) in [
            ("what the player is told", &self.told, LONGEST_TOLD),
            ("the note", &self.note, LONGEST_NOTE),
        ] {
            if text.chars().count() > most {
                return Err(format!("{what} may have {most} characters at most"));
            }
            if text.contains('\0') {
                return Err(format!("{what} has a character that is no text"));
            }
        }
        match self.until_ms {
            Some(until) if until <= self.now_ms => Err("the ban would be over already".to_owned()),
            _ => Ok(()),
        }
    }

    /// The ban it makes, of a user who last came from `address`.
    pub fn made(self, address: Option<Network>) -> Ban {
        Ban {
            user: self.user,
            until_ms: self.until_ms,
            told: self.told,
            note: self.note,
            made_ms: self.now_ms,
            address: address.filter(|_| self.address),
        }
    }
}

/// A ban that was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ban {
    pub user: UserId,
    pub until_ms: Option<u64>,
    pub told: String,
    pub note: String,
    pub made_ms: u64,
    /// The network it also holds for. None if that was not asked for, or if it is not known
    /// where the user last came from.
    pub address: Option<Network>,
}

impl Ban {
    /// When it stops to hold for its network, if it has one.
    pub fn address_until_ms(&self) -> Option<u64> {
        self.address?;
        let most = self.made_ms.saturating_add(ADDRESS_BAN_MS);
        Some(self.until_ms.map_or(most, |until| until.min(most)))
    }

    /// Whether it holds for its user.
    pub fn holds(&self, now_ms: u64) -> bool {
        self.until_ms.is_none_or(|until| until > now_ms)
    }

    /// Whether it holds for everyone at a network.
    pub fn holds_at(&self, network: Network, now_ms: u64) -> bool {
        self.address == Some(network) && self.address_until_ms().is_some_and(|until| until > now_ms)
    }

    /// What it says to `user`, whom it keeps out, or who comes from its network.
    pub fn barred(&self, user: UserId, now_ms: u64) -> Barred {
        let until = match self.user == user {
            true => self.until_ms,
            false => self.address_until_ms(),
        };
        Barred {
            told: self.told.clone(),
            left_ms: until.map(|until| until.saturating_sub(now_ms)),
        }
    }
}

/// What a player who may not come in is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Barred {
    /// The admin's words.
    pub told: String,
    /// How long it goes on; `None` for ever.
    pub left_ms: Option<u64>,
}

/// As the player reads it: `You are banned from this game. Be kind. The ban ends in 3 days.`
impl fmt::Display for Barred {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("You are banned from this game.")?;
        let told = self.told.trim();
        if !told.is_empty() {
            let ends = told.ends_with(|last: char| last.is_ascii_punctuation());
            write!(f, " {told}{}", if ends { "" } else { "." })?;
        }
        match self.left_ms {
            Some(left) => write!(f, " The ban ends in {}.", in_words(left)),
            None => f.write_str(" The ban has no end."),
        }
    }
}

/// A time in words, never less than it is: in minutes up to 2 hours, in hours up to 2 days,
/// and in days from there.
fn in_words(ms: u64) -> String {
    const MINUTE: u64 = 60_000;
    let (each, unit) = match ms {
        0..=7_200_000 => (MINUTE, "minute"),
        7_200_001..=172_800_000 => (60 * MINUTE, "hour"),
        _ => (24 * 60 * MINUTE, "day"),
    };
    let count = ms.div_ceil(each).max(1);
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// Which bans to list: those that hold, the newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListBans {
    /// Only what follows the ban made at this time of this user.
    pub after: Option<(u64, UserId)>,
    pub limit: u32,
    pub now_ms: u64,
}

/// A user as the admin sees them. What they log in with is not told, only the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub user: UserRecord,
    /// When they were first and last given a game server or left one; `None` for one who has
    /// not been since this is kept.
    pub first_ms: Option<u64>,
    pub last_ms: Option<u64>,
    /// The network they last came from.
    pub address: Option<Network>,
    /// The ways they can log in, each by its [`Credential::kind`](crate::Credential::kind).
    pub ways: Vec<String>,
    /// How long they have played, all told, without what they play now.
    pub played_ms: u64,
}

impl Person {
    /// Where they stand in the list, for [`FindPeople::after`].
    pub fn place(&self) -> (u64, UserId) {
        (self.last_ms.unwrap_or(0), self.user.user)
    }
}

/// Which users to list, those seen last first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindPeople {
    /// A part of their name or display name, in capitals or not, or their whole id; empty for
    /// every user.
    pub text: String,
    /// Only who follows this [`place`](Person::place).
    pub after: Option<(u64, UserId)>,
    pub limit: u32,
}

impl FindPeople {
    /// The id the text may be.
    pub fn id(&self) -> Option<i64> {
        self.text.trim().parse().ok()
    }
}

/// How many users there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub all: u64,
    /// Those who were last given a game server, or left one, since the time asked after.
    pub here: u64,
    /// Those of them who came for the first time since then.
    pub new: u64,
}

/// Who is in a coordinator's game servers and since when, to add up how long each user has
/// played. It notes that in records of its own, so that no login waits for it.
pub struct Attendance {
    records: Box<dyn UserRecords>,
    here: HashMap<UserId, Here>,
}

#[derive(Default)]
struct Here {
    /// The servers the user is in, and since when. They are in two for a moment as they
    /// teleport.
    servers: HashMap<ServerId, u64>,
    /// Up to when their time is noted.
    noted_ms: u64,
}

impl Attendance {
    pub fn new(records: Box<dyn UserRecords>) -> Attendance {
        Attendance {
            records,
            here: HashMap::new(),
        }
    }

    /// A game server has let a user in.
    pub fn joined(&mut self, server: ServerId, user: UserId, now_ms: u64) {
        let here = self.here.entry(user).or_default();
        here.servers.entry(server).or_insert(now_ms);
    }

    /// A user has left a game server.
    pub fn left(&mut self, server: ServerId, user: UserId, now_ms: u64) {
        let Some(here) = self.here.get_mut(&user) else {
            return;
        };
        if let Some(since) = here.servers.remove(&server) {
            let played_ms = now_ms.saturating_sub(since.max(here.noted_ms));
            here.noted_ms = here.noted_ms.max(now_ms);
            self.records.note(UserAsk::Played {
                user,
                now_ms,
                played_ms,
            });
        }
        if here.servers.is_empty() {
            self.here.remove(&user);
        }
    }

    /// A game server has ended, and with it everyone's stay there.
    pub fn ended(&mut self, server: ServerId, now_ms: u64) {
        let was_there = |here: &Here| here.servers.contains_key(&server);
        let users = self.here.iter().filter(|(_, here)| was_there(here));
        for user in users.map(|(user, _)| *user).collect::<Vec<_>>() {
            self.left(server, user, now_ms);
        }
    }

    /// Every game server ends, as when the coordinator stops.
    pub fn all_ended(&mut self, now_ms: u64) {
        let servers = self.here.values().flat_map(|here| here.servers.keys());
        for server in servers.copied().collect::<Vec<_>>() {
            self.ended(server, now_ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Credential, GuestPublicKey, MemoryUserRecords, UserReply};

    #[test]
    fn a_network_is_an_address_or_a_64() {
        let of = |text: &str| Network::of(text.parse().unwrap()).to_string();
        assert_eq!(of("192.0.2.1"), "192.0.2.1");
        assert_eq!(of("::ffff:192.0.2.1"), "192.0.2.1");
        assert_eq!(of("2001:db8:0:1:2:3:4:5"), "2001:db8:0:1::/64");
        for text in ["192.0.2.1", "2001:db8:0:1::/64"] {
            assert_eq!(Network::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(Network::parse("nowhere"), None);
    }

    #[test]
    fn a_player_is_told_why_and_for_how_long() {
        let said = |told: &str, left_ms| {
            let told = told.to_owned();
            Barred { told, left_ms }.to_string()
        };
        let hour = 3_600_000;
        assert_eq!(
            said("Be kind", Some(72 * hour)),
            "You are banned from this game. Be kind. The ban ends in 3 days."
        );
        assert_eq!(
            said(" No! ", None),
            "You are banned from this game. No! The ban has no end."
        );
        assert_eq!(
            said("", Some(1)),
            "You are banned from this game. The ban ends in 1 minute."
        );
        for (ms, words) in [
            (hour, "60 minutes"),
            (2 * hour + 1, "3 hours"),
            (48 * hour, "48 hours"),
            (48 * hour + 1, "3 days"),
        ] {
            assert_eq!(in_words(ms), words);
        }
    }

    #[test]
    fn a_ban_that_cannot_be_is_refused() {
        let ban = NewBan {
            user: UserId(1),
            until_ms: Some(6),
            told: "x".repeat(LONGEST_TOLD),
            note: String::new(),
            address: false,
            now_ms: 5,
        };
        assert_eq!(ban.check(), Ok(()));
        let over = NewBan {
            until_ms: Some(5),
            ..ban.clone()
        };
        assert!(over.check().is_err());
        let long = NewBan {
            told: "x".repeat(LONGEST_TOLD + 1),
            ..ban
        };
        assert!(long.check().unwrap_err().contains("400"));
    }

    /// Records the test can look into while the attendance has them.
    #[derive(Clone, Default)]
    struct Kept(std::rc::Rc<std::cell::RefCell<MemoryUserRecords>>);

    impl UserRecords for Kept {
        fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String> {
            self.0.borrow_mut().ask(ask)
        }
    }

    #[test]
    fn time_played_is_counted_once_whatever_servers_it_was_in() {
        let mut kept = Kept::default();
        let credential = |byte| Credential::GuestKey(GuestPublicKey([byte; 32]));
        let ada = kept.user_for(&credential(1)).unwrap().user;
        let bob = kept.user_for(&credential(2)).unwrap().user;
        let mut attendance = Attendance::new(Box::new(kept.clone()));
        let mut played = |user| kept.person(user).unwrap().unwrap().played_ms;
        let (first, second) = (ServerId(1), ServerId(2));
        attendance.joined(first, ada, 100);
        assert_eq!(played(ada), 0);
        // Teleported: in the second before the first has seen them go.
        attendance.joined(second, ada, 200);
        attendance.left(first, ada, 210);
        assert_eq!(played(ada), 110);
        attendance.left(second, ada, 300);
        assert_eq!(played(ada), 200);
        // Left twice, or never come.
        attendance.left(second, ada, 400);
        attendance.left(second, bob, 400);
        assert_eq!((played(ada), played(bob)), (200, 0));
        // A server that stopped without a word, and a coordinator that stops.
        attendance.joined(first, ada, 500);
        attendance.joined(second, bob, 500);
        attendance.ended(first, 600);
        assert_eq!((played(ada), played(bob)), (300, 0));
        attendance.all_ended(700);
        assert_eq!((played(ada), played(bob)), (300, 200));
        assert!(attendance.here.is_empty());
    }
}
