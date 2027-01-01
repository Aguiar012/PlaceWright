//! What a host does once its graphics device was lost: the drawing is made again with another
//! device while the game goes on, unless that is of no use.
//!
//! A driver that resets takes the device with it, and a browser may take a page's where memory
//! is short. Only the drawing stops: the client, its scripts and its connection know nothing
//! of it. The host makes a renderer anew, has the [`WorldView`] [give it](WorldView::renew) all
//! the last one had, and covers the picture until it is whole again. This says when.

use crate::WorldView;

/// How many times within [`WITHIN`] seconds a lost device is made again. One lost more often
/// is lost to what the game draws or to a driver that is broken, and would be for ever.
/// **Proposed.**
const MOST: usize = 3;
const WITHIN: f64 = 60.0;

/// How long making a device is tried for, in seconds, before the host gives up, and how long
/// it waits after a try that failed: there may be none for a moment, while a driver starts
/// again. **Proposed.**
const TRIED_FOR: f64 = 10.0;
const TRIED_EVERY: f64 = 0.5;

/// How often it is tried at the least: a page that is not looked at gets no frames, and a
/// computer may sleep, and that time is not one of trying. **Proposed.**
const TRIES: u32 = 3;

/// How long the picture is covered at the most for what it still lacks, in seconds from when it
/// can be drawn at all: images from a slow host fill in after that. **Proposed.**
const COVERED: f64 = 5.0;

/// How far the drawing is on its way back. All times are the host's clock's, in seconds.
#[derive(Clone, Debug, Default)]
pub struct Restoring {
    /// When a device was lost, those of the last [`WITHIN`] seconds.
    lost: Vec<f64>,
    now: State,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    /// It is there.
    #[default]
    Whole,
    /// The host let go of it and makes no other yet: nobody can see the picture.
    Away,
    /// A device is to be made, or is being made, the next try at this time. `since` is from
    /// when there is no picture, and `tried` from when this one is asked for.
    Making {
        since: f64,
        tried: f64,
        next: f64,
        failed: u32,
    },
    /// Another renderer is there, and is given what it lacks. `drawn` is from when it can draw
    /// a picture, and `whole` whether the last look found nothing missing.
    Filling {
        since: f64,
        drawn: Option<f64>,
        whole: bool,
    },
}

impl Restoring {
    /// The device was lost. Says whether another is to be made, or the host is to give up.
    pub fn lost(&mut self, now: f64) -> bool {
        self.lost.retain(|lost| now - lost < WITHIN);
        self.lost.push(now);
        // One lost while the picture comes back is of the same wait for whoever watches.
        let since = match self.now {
            State::Whole | State::Away => now,
            State::Making { since, .. } | State::Filling { since, .. } => since,
        };
        self.now = State::Making {
            since,
            tried: now,
            next: now,
            failed: 0,
        };
        self.lost.len() <= MOST
    }

    /// The host let go of its renderer as nobody can see the picture, until they are
    /// [`back`](Self::back). That is no loss, however often it is.
    pub fn away(&mut self) {
        self.now = State::Away;
    }

    /// The picture can be seen again: a device is to be made.
    pub fn back(&mut self, now: f64) {
        if self.now == State::Away {
            self.now = State::Making {
                since: now,
                tried: now,
                next: now,
                failed: 0,
            };
        }
    }

    /// Whether there is no renderer, and it is time to begin making one.
    pub fn is_due(&self, now: f64) -> bool {
        matches!(self.now, State::Making { next, .. } if now >= next)
    }

    /// Whether there is no renderer.
    pub fn is_making(&self) -> bool {
        matches!(self.now, State::Making { .. } | State::Away)
    }

    /// Whether the picture is not whole yet, for the host to cover.
    pub fn is_going_on(&self) -> bool {
        self.now != State::Whole
    }

    /// No device could be made. Says whether it is to be tried again, once that is
    /// [due](Self::is_due), or the host is to give up.
    pub fn failed(&mut self, now: f64) -> bool {
        let State::Making {
            tried,
            next,
            failed,
            ..
        } = &mut self.now
        else {
            return false;
        };
        *next = now + TRIED_EVERY;
        *failed += 1;
        now - *tried < TRIED_FOR || *failed < TRIES
    }

    /// Another renderer is there.
    pub fn made(&mut self) {
        if let State::Making { since, .. } = self.now {
            self.now = State::Filling {
                since,
                drawn: None,
                whole: false,
            };
        }
    }

    /// Looks after a frame whether the picture is whole again, of `world` or of no world at
    /// all. Says once how long it was not, in seconds.
    pub fn look(&mut self, world: Option<&WorldView>, now: f64) -> Option<f64> {
        let (draws, lacks) = world.map_or((true, 0), |world| {
            (world.draws(), world.images_left() + world.graphics_left())
        });
        self.step(draws, lacks, now)
    }

    fn step(&mut self, draws: bool, lacks: usize, now: f64) -> Option<f64> {
        let State::Filling {
            since,
            drawn,
            whole,
        } = &mut self.now
        else {
            return None;
        };
        let is_covered = |drawn: &mut Option<f64>| now - *drawn.get_or_insert(now) < COVERED;
        // Twice in turn, as a renderer that draws beside the host says what waited after the
        // frame before.
        let was_whole = std::mem::replace(whole, draws && lacks == 0);
        if !draws || (is_covered(drawn) && !(was_whole && *whole)) {
            return None;
        }
        let took = now - *since;
        self.now = State::Whole;
        Some(took)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_covered_until_it_is_whole() {
        let mut restoring = Restoring::default();
        assert!(!restoring.is_going_on() && !restoring.is_due(1.0));
        assert!(restoring.lost(1.0));
        assert!(restoring.is_due(1.0) && restoring.is_making());
        // No renderer, no picture.
        assert_eq!(restoring.step(true, 0, 1.1), None);
        restoring.made();
        assert!(!restoring.is_making() && restoring.is_going_on());
        assert_eq!(restoring.step(false, 0, 1.2), None);
        assert_eq!(restoring.step(true, 3, 1.3), None);
        assert_eq!(restoring.step(true, 0, 1.5), None);
        assert_eq!(restoring.step(true, 0, 2.0), Some(1.0));
        assert!(!restoring.is_going_on());
        assert_eq!(restoring.step(true, 0, 2.1), None);
        // An image that never comes does not cover it for ever.
        restoring.lost(100.0);
        restoring.made();
        assert_eq!(restoring.step(true, 1, 101.0), None);
        assert_eq!(restoring.step(true, 1, 105.0), None);
        assert_eq!(restoring.step(false, 1, 107.0), None);
        assert_eq!(restoring.step(true, 1, 107.0), Some(7.0));
    }

    #[test]
    fn a_device_lost_again_and_again_is_given_up() {
        let mut restoring = Restoring::default();
        for now in [0.0, 5.0, 10.0] {
            assert!(restoring.lost(now));
            restoring.made();
        }
        assert!(!restoring.lost(15.0));
        // Now and then is another thing.
        let mut restoring = Restoring::default();
        for now in 0..20 {
            assert!(restoring.lost(f64::from(now) * 25.0));
            restoring.made();
        }
    }

    #[test]
    fn leaving_again_and_again_gives_nothing_up() {
        let mut restoring = Restoring::default();
        for now in 0..20 {
            let now = f64::from(now);
            restoring.away();
            assert!(restoring.is_making() && !restoring.is_due(now));
            restoring.back(now + 0.5);
            assert!(restoring.is_due(now + 0.5));
            restoring.made();
            assert_eq!(restoring.step(true, 0, now + 0.6), None);
            let took = restoring.step(true, 0, now + 0.7).unwrap();
            assert!((took - 0.2).abs() < 1e-9);
            // Nobody was away.
            restoring.back(now);
            assert!(!restoring.is_going_on());
        }
        // A device that cannot be made is no more waited for than another.
        restoring.away();
        restoring.back(100.0);
        assert!(restoring.failed(100.1) && restoring.failed(109.0));
        assert!(!restoring.failed(110.1));
    }

    #[test]
    fn a_device_that_cannot_be_made_is_tried_for_a_while() {
        let mut restoring = Restoring::default();
        restoring.lost(0.0);
        assert!(restoring.failed(0.1));
        assert!(!restoring.is_due(0.2) && restoring.is_due(0.6));
        assert!(restoring.failed(9.0));
        assert!(!restoring.failed(10.1));
        // Time in which it was not tried does not count.
        restoring.lost(100.0);
        assert!(restoring.failed(900.0) && restoring.failed(900.5));
        assert!(!restoring.failed(901.0));
    }
}
