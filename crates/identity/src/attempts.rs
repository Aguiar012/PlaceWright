//! How often a password may be tried, and an account made: so often that a player who
//! mistypes is not kept out, and too seldom to guess a password by.

use std::collections::HashMap;
use std::net::IpAddr;

/// How long attempts are counted for, from the first, in milliseconds. **Proposed.**
pub const WINDOW_MS: u64 = 15 * 60 * 1000;
/// The most logins tried for one email in that time. A login that succeeds starts its
/// email's count again. **Proposed.**
pub const MOST_BY_EMAIL: u32 = 10;
/// The most logins tried from one address, which a household or a school shares.
/// **Proposed.**
pub const MOST_BY_ADDRESS: u32 = 100;
/// The most accounts made from one address. **Proposed.**
pub const MOST_REGISTERED_BY_ADDRESS: u32 = 20;

/// The most counts kept; past it, those whose time is up are dropped.
const MOST_KEPT: usize = 100_000;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Of {
    Email(String),
    Address(IpAddr),
    Registering(IpAddr),
}

/// The counts, each with when it began.
#[derive(Default)]
pub(crate) struct Attempts(HashMap<Of, (u32, u64)>);

impl Attempts {
    /// Counts a login for `email` from `from`. `false` if it may not be tried.
    pub(crate) fn login(&mut self, email: &str, from: Option<IpAddr>, now: u64) -> bool {
        // The address first, so that one that is out of attempts uses up no email's.
        from.is_none_or(|from| self.count(Of::Address(whole(from)), MOST_BY_ADDRESS, now))
            && self.count(Of::Email(email.to_owned()), MOST_BY_EMAIL, now)
    }

    /// Counts an account made from `from`. `false` if none may be.
    pub(crate) fn register(&mut self, from: Option<IpAddr>, now: u64) -> bool {
        let most = MOST_REGISTERED_BY_ADDRESS;
        from.is_none_or(|from| self.count(Of::Registering(whole(from)), most, now))
    }

    /// Starts an email's count again.
    pub(crate) fn succeeded(&mut self, email: &str) {
        self.0.remove(&Of::Email(email.to_owned()));
    }

    fn count(&mut self, of: Of, most: u32, now: u64) -> bool {
        let is_old = |began: u64| now >= began.saturating_add(WINDOW_MS);
        if self.0.len() >= MOST_KEPT {
            self.0.retain(|_, (_, began)| !is_old(*began));
            if self.0.len() >= MOST_KEPT {
                return false;
            }
        }
        let (count, began) = self.0.entry(of).or_insert((0, now));
        if is_old(*began) {
            (*count, *began) = (0, now);
        }
        *count += 1;
        *count <= most
    }
}

/// An address as it is counted: one customer of a provider has a whole /64 of IPv6.
fn whole(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) >> 64 << 64).into()),
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_email_and_an_address_run_out_and_come_back() {
        let mut attempts = Attempts::default();
        for _ in 0..MOST_BY_EMAIL {
            assert!(attempts.login("a", None, 0));
        }
        assert!(!attempts.login("a", None, WINDOW_MS - 1));
        assert!(attempts.login("b", None, 0));
        assert!(attempts.login("a", None, WINDOW_MS));
        for _ in 0..MOST_BY_EMAIL {
            assert!(attempts.login("c", None, 0));
            attempts.succeeded("c");
        }
        let address = |text: &str| Some(text.parse().unwrap());
        for n in 0..MOST_BY_ADDRESS {
            assert!(attempts.login(&format!("{n}"), address(&format!("2001:db8::{n}")), 0));
        }
        assert!(!attempts.login("d", address("2001:db8::ffff"), 0));
        assert!(attempts.login("d", address("2001:db8:0:1::1"), 0));
        for _ in 0..MOST_REGISTERED_BY_ADDRESS {
            assert!(attempts.register(address("192.0.2.1"), 0));
        }
        assert!(!attempts.register(address("::ffff:192.0.2.1"), 0));
    }
}
