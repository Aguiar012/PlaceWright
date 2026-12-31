//! Within how long the device is done with each frame, by the host's clock, for a device that
//! does not tell how long it [took](crate::frame::frame_timer).
//!
//! The word that a frame is done comes some time after it is, later still where the host is
//! busy when it does. So this is the most a frame can have taken, and what is not yet done is
//! how far behind the device is.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

/// The host's clock, in seconds: this crate keeps none.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[derive(Default)]
struct Watched {
    /// When each frame not yet done was handed to the device, the oldest first.
    sent: VecDeque<f64>,
    /// Within how long the last one known to be done was.
    within: Option<f64>,
}

impl Watched {
    fn sent(&mut self, now: f64) {
        self.sent.push_back(now);
    }

    fn done(&mut self, now: f64) {
        let Some(sent) = self.sent.pop_front() else {
            return;
        };
        self.within = Some((now - sent).max(0.0));
    }

    /// How many of those not known to be done the device can still be at at `now`, if each
    /// takes it `each` seconds and it does one after another.
    fn reckoned(&self, now: f64, each: f64) -> usize {
        let mut free = f64::NEG_INFINITY;
        let at_work = |sent: &&f64| {
            free = free.max(**sent) + each;
            free > now
        };
        self.sent.iter().filter(at_work).count()
    }
}

pub(crate) struct DoneWatch {
    clock: Clock,
    watched: Arc<Mutex<Watched>>,
}

impl DoneWatch {
    pub fn new(clock: Clock) -> DoneWatch {
        DoneWatch {
            clock,
            watched: Arc::default(),
        }
    }

    /// A frame has just been handed to the device.
    pub fn sent(&self, queue: &wgpu::Queue) {
        let lock = |watched: &Mutex<Watched>, tell: fn(&mut Watched, f64), now: f64| {
            tell(
                &mut watched.lock().unwrap_or_else(PoisonError::into_inner),
                now,
            );
        };
        lock(&self.watched, Watched::sent, (self.clock)());
        let (clock, watched) = (Arc::clone(&self.clock), Arc::clone(&self.watched));
        queue.on_submitted_work_done(move || lock(&watched, Watched::done, clock()));
    }

    /// Within how long the last frame known to be done was, in seconds, and how many are not.
    pub fn told(&self) -> (Option<f64>, usize) {
        let watched = self.watched.lock().unwrap_or_else(PoisonError::into_inner);
        (watched.within, watched.sent.len())
    }

    /// How many frames the device is still at, given that each `takes` it so many seconds. Word
    /// of one that is done may be on its way still, where the host was busy, so one that must
    /// be done by now is not counted.
    pub fn still_at(&self, takes: f64) -> usize {
        let watched = self.watched.lock().unwrap_or_else(PoisonError::into_inner);
        watched.reckoned((self.clock)(), takes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_done_in_the_order_they_were_handed_over() {
        let mut watched = Watched::default();
        watched.sent(1.0);
        watched.done(1.25);
        assert_eq!(watched.within, Some(0.25));
        watched.sent(2.0);
        watched.sent(2.125);
        assert_eq!(watched.sent.len(), 2);
        // Word of both comes at once where the host was busy: nothing says that the second took
        // no time.
        watched.done(2.5);
        watched.done(2.5);
        assert_eq!(watched.within, Some(0.375));
        // Word of one never handed over changes nothing.
        watched.done(9.0);
        assert_eq!(watched.within, Some(0.375));
    }

    #[test]
    fn a_frame_that_must_be_done_is_not_waited_for() {
        let mut watched = Watched::default();
        watched.sent(1.0);
        watched.sent(1.25);
        // A slow device does the second after the first.
        assert_eq!(watched.reckoned(1.25, 0.5), 2);
        assert_eq!(watched.reckoned(1.75, 0.5), 1);
        assert_eq!(watched.reckoned(2.0, 0.5), 0);
        // A quick one has done both, though no word of it has come to a busy host.
        assert_eq!(watched.reckoned(1.5, 0.125), 0);
        watched.done(1.75);
        assert_eq!(watched.reckoned(1.75, 0.5), 0);
        assert_eq!(watched.reckoned(1.5, 0.5), 1);
    }
}
