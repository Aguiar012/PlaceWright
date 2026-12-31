//! How often a client is told of what moves: each turn of what is near it, and the farther
//! the less often. It draws what lies between two words, so that what is far off is seen to
//! move as evenly.

use placewright_core::value::vector::{length, sub};

use crate::server_end::foci::Focus;

/// Within how many studs of a client's foci a thing is told of once in how many turns.
/// **Proposed.**
const OFTEN: [(f32, u64); 3] = [(150.0, 1), (300.0, 2), (600.0, 3)];

/// And farther than any of those. Less often than this and a client, which draws things a
/// tenth of a second late, would have nothing to draw between. **Proposed.**
const AT_LEAST: u64 = 5;

/// How far something may go, in studs, before the client is told whatever the turn: it was
/// put elsewhere, or is so fast that the client, for which 20 studs between two words are
/// a leap, would not show it on its way. **Proposed.**
pub(super) const PUT_ELSEWHERE: f32 = 10.0;

/// Once in how many turns a client with these foci is told of something this large that
/// moves at a place.
pub(super) fn turns_between(foci: &[Focus], at: [f32; 3], size: f32) -> u64 {
    let away = foci.iter().map(|focus| length(sub(focus.at, at)));
    let Some(near) = away.reduce(f32::min) else {
        return 1;
    };
    // What is large shows as well from farther.
    let near = near - size;
    let often = OFTEN.iter().find(|(within, _)| near <= *within);
    often.map_or(AT_LEAST, |(_, turns)| *turns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_far_from_every_focus_is_told_of_less_often() {
        let focus = |x: f32| Focus {
            at: [x, 0.0, 0.0],
            scale: 1.0,
        };
        let foci = [focus(0.0), focus(5000.0)];
        let turns = |x: f32, size: f32| turns_between(&foci, [x, 0.0, 0.0], size);
        assert_eq!(
            [10.0, 200.0, 500.0, 2000.0].map(|x| turns(x, 0.0)),
            [1, 2, 3, 5]
        );
        assert_eq!((turns(5100.0, 0.0), turns(2000.0, 1900.0)), (1, 1));
        assert_eq!(turns_between(&[], [9e9, 0.0, 0.0], 0.0), 1);
    }
}
