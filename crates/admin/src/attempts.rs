//! How often a password may be tried: seldom enough that none is guessed, and by address,
//! so that nobody elsewhere can shut the admin out by trying the admin's name.

/// The most attempts of all addresses together in an hour, but for the admin's own.
pub(crate) const MOST_AN_HOUR: i64 = 60;
/// How long an address the admin signed in from is the admin's own, in milliseconds.
pub(crate) const OWN_FOR_MS: i64 = 30 * DAY_MS;
pub(crate) const HOUR_MS: i64 = 60 * 60 * 1000;
pub(crate) const DAY_MS: i64 = 24 * HOUR_MS;
/// The longest an address waits.
const LONGEST_WAIT_MS: i64 = DAY_MS;
/// How long after its last wrong password, and its wait, an address starts afresh.
const FORGOTTEN_AFTER_MS: i64 = 7 * DAY_MS;

/// What is held against an address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    /// Wrong passwords since it last had to wait.
    pub wrong: i64,
    /// How often it has had to wait.
    pub waits: i64,
    /// When it may try again.
    pub until: i64,
    /// When it last gave a wrong password.
    pub last: i64,
}

impl Held {
    /// How long it still has to wait.
    pub(crate) fn left(&self, now: i64) -> i64 {
        (self.until - now).max(0)
    }

    /// What is held against it after one more wrong password, of which it has `tries`
    /// before it waits `wait` milliseconds, twice as long each time.
    pub(crate) fn after_a_wrong_one(self, now: i64, tries: i64, wait: i64) -> Held {
        let since = now - self.last.max(self.until);
        let mut held = match since > FORGOTTEN_AFTER_MS {
            true => Held::default(),
            false => self,
        };
        held.last = now;
        held.wrong += 1;
        if held.wrong >= tries {
            let times = 1i64.checked_shl(held.waits.min(32) as u32).unwrap_or(1);
            held.until = now + wait.saturating_mul(times).min(LONGEST_WAIT_MS);
            held.wrong = 0;
            held.waits += 1;
        }
        held
    }
}

/// Whether the hour has room for one more attempt, after `tried` of them.
pub(crate) fn hour_has_room(tried: i64, own: bool) -> bool {
    own || tried < MOST_AN_HOUR
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: i64 = 15 * 60 * 1000;

    fn wrong(mut held: Held, now: i64, times: usize) -> Held {
        for _ in 0..times {
            held = held.after_a_wrong_one(now, 5, WAIT);
        }
        held
    }

    #[test]
    fn the_fifth_wrong_password_waits_and_each_wait_is_twice_as_long() {
        let mut now = 1000;
        let held = wrong(Held::default(), now, 4);
        assert_eq!(held.left(now), 0);
        let mut held = wrong(held, now, 1);
        assert_eq!(held.left(now), WAIT);
        assert_eq!(held.left(now + WAIT - 1), 1);
        for times in [2, 4, 8, 16, 32, 64] {
            now = held.until;
            assert_eq!(held.left(now), 0);
            held = wrong(held, now, 5);
            assert_eq!(held.left(now), WAIT * times);
        }
        for _ in 0..70 {
            now = held.until;
            held = wrong(held, now, 5);
            assert_eq!(held.left(now), DAY_MS);
        }
    }

    #[test]
    fn an_address_that_has_been_quiet_starts_afresh() {
        let held = wrong(Held::default(), 0, 5);
        let soon = held.until + FORGOTTEN_AFTER_MS;
        assert_eq!(wrong(held, soon, 5).left(soon), 2 * WAIT);
        assert_eq!(wrong(held, soon + 1, 5).left(soon + 1), WAIT);
    }

    #[test]
    fn the_hour_has_room_for_sixty_and_always_for_the_admins_own_address() {
        assert!(hour_has_room(59, false));
        assert!(!hour_has_room(60, false));
        assert!(hour_has_room(1000, true));
    }
}
