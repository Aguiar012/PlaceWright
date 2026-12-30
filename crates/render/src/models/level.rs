//! Which level of detail a mesh is drawn at.
//!
//! Levels that came with a mesh's file say nothing of how much they leave out, and go by
//! how far off the mesh is. Of those made here it is known how far each strays from the
//! full mesh, and the least is drawn that strays by less than the picture shows.

use placewright_mesh::MOST_LESSER;

use crate::{math, Camera, Fidelity};

/// How far away a mesh is drawn at its middle level of detail, and at its least, in
/// studs, as [the public
/// reference](https://create.roblox.com/docs/reference/engine/enums/RenderFidelity) has
/// it.
const MEDIUM_FROM: f32 = 250.0;
const LOWEST_FROM: f32 = 500.0;

/// How far the lesser levels of a mesh that lies close on another may stray, in studs. Our
/// hair is 0.09 thick, and as little as a third of that over the edge of the head; each of the
/// two may stray towards the other, and further at one spot than a level says it does.
const CLOSE: f32 = 0.01;

/// How far a point is from the nearest of a box.
pub(super) fn off(at: [f32; 3], low: [f32; 3], high: [f32; 3]) -> f32 {
    let nearest = [0, 1, 2].map(|i| at[i].max(low[i]).min(high[i]));
    math::away(nearest, at)
}

/// Where the eye is and how much of a mesh it can make out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sight {
    pub(crate) eye: [f32; 3],
    /// How far off a mesh has to be, in studs, for each stud a level strays.
    pub(crate) sharp: f32,
    /// How many pixels a stud takes on the picture where it is one stud off, or anywhere
    /// where nothing is smaller for being far.
    pub(crate) stud: f32,
    /// How many pixels across the least is that is drawn.
    pub(crate) least: f32,
    /// Whether nothing is smaller for being far.
    pub(crate) parallel: bool,
}

impl Sight {
    /// That of a camera whose picture is so many pixels, on which what `strays` that many
    /// pixels shows no more than it may, and what is under `least` pixels across is not drawn.
    pub(crate) fn new(camera: &Camera, pixels: [u32; 2], strays: f32, least: f32) -> Sight {
        let [wide, high] = pixels.map(|side| side.max(1) as f32);
        let half = camera.half_size(wide / high)[1];
        Sight {
            eye: camera.transform.position,
            sharp: high / (2.0 * half * strays.max(0.01)),
            stud: high / (2.0 * half),
            least,
            parallel: camera.parallel.is_some(),
        }
    }

    /// How far off a box is, and how many pixels across it is at the most.
    pub(super) fn of(&self, low: [f32; 3], high: [f32; 3]) -> (f32, f32) {
        let away = off(self.eye, low, high);
        let shrinks = if self.parallel { 1.0 } else { away.max(0.01) };
        (away, math::away(low, high) * self.stud / shrinks)
    }
}

/// From how far each lesser level is drawn, nearest first. Those not there are endlessly far.
#[derive(Clone, Copy, Debug)]
pub(super) struct Steps {
    from: [f32; MOST_LESSER],
    level: [u8; MOST_LESSER],
    /// Whether the distances are for each of [`Sight::sharp`].
    made: bool,
}

impl Steps {
    /// Those of a mesh with so many `levels`, drawn `scale` times as large as it is. None
    /// if it is always drawn in full.
    pub(super) fn new(
        fidelity: Fidelity,
        levels: usize,
        strays: &[f32],
        scale: f32,
    ) -> Option<Steps> {
        if levels < 2 || fidelity == Fidelity::Precise {
            return None;
        }
        let less = fidelity == Fidelity::Performance;
        let mut steps = Steps {
            from: [f32::INFINITY; MOST_LESSER],
            level: [0; MOST_LESSER],
            made: !strays.is_empty(),
        };
        if steps.made {
            let share = if less { 0.5 } else { 1.0 };
            let most = if fidelity == Fidelity::Close {
                CLOSE
            } else {
                f32::INFINITY
            };
            let near = strays.iter().take_while(|strays| **strays * scale <= most);
            for (at, strays) in near.take(MOST_LESSER).enumerate() {
                steps.from[at] = strays * scale * share;
                steps.level[at] = at as u8 + 1;
            }
        } else {
            let least = (levels - 1).min(usize::from(u8::MAX));
            steps.level[..2].copy_from_slice(&[(levels / 2).min(least) as u8, least as u8]);
            let from = if less {
                [0.0, MEDIUM_FROM]
            } else {
                [MEDIUM_FROM, LOWEST_FROM]
            };
            steps.from[..2].copy_from_slice(&from);
        }
        Some(steps)
    }

    /// The level seen in a box, and how far the eye may go before it can be another.
    pub(super) fn level(&self, sight: &Sight, low: [f32; 3], high: [f32; 3]) -> (usize, f32) {
        let (away, each) = match (self.made, sight.parallel) {
            (false, _) => (off(sight.eye, low, high), 1.0),
            (true, false) => (off(sight.eye, low, high), sight.sharp),
            (true, true) => (1.0, sight.sharp),
        };
        let (mut level, mut spare) = (0, f32::INFINITY);
        for (from, at) in self.from.iter().zip(self.level) {
            let from = from * each;
            if away >= from {
                level = usize::from(at);
            }
            spare = spare.min((away - from).abs());
        }
        (level, spare)
    }
}

/// How far the eye has gone in all, so that a mesh whose level is far from changing is not
/// looked at again each frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Going {
    seen: Option<Sight>,
    gone: f64,
}

impl Going {
    /// Moves on to a sight. Everything is to be looked at again when it is of another
    /// sharpness, which this says by going endlessly far.
    pub(super) fn on(&mut self, sight: Sight) -> f64 {
        let was = self.seen.replace(sight);
        match was {
            Some(was) if (was.sharp, was.parallel) == (sight.sharp, sight.parallel) => {
                self.gone += f64::from(math::away(was.eye, sight.eye));
                self.gone
            }
            _ => f64::INFINITY,
        }
    }

    /// The sight it last moved on to.
    pub(super) fn seen(&self) -> Option<Sight> {
        self.seen
    }

    /// How far it will have gone once it has gone `spare` more.
    pub(super) fn after(&self, spare: f32) -> f64 {
        self.gone + f64::from(spare)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box about the middle of the world, seen from `away` before it.
    fn seen(steps: Option<Steps>, away: f32, sharp: f32, parallel: bool) -> usize {
        let sight = Sight {
            eye: [0.0, 0.0, away],
            sharp,
            stud: 0.0,
            least: 0.0,
            parallel,
        };
        steps.map_or(0, |steps| steps.level(&sight, [0.0; 3], [0.0; 3]).0)
    }

    #[test]
    fn what_is_far_is_drawn_at_a_lesser_level() {
        let at = |fidelity, levels| {
            let steps = Steps::new(fidelity, levels, &[], 1.0);
            [0.0, 249.0, 250.0, 499.0, 500.0].map(|away| seen(steps, away, 9.0, false))
        };
        assert_eq!(at(Fidelity::Automatic, 5), [0, 0, 2, 2, 4]);
        assert_eq!(at(Fidelity::Performance, 5), [2, 2, 4, 4, 4]);
        assert_eq!(at(Fidelity::Precise, 5), [0; 5]);
        assert_eq!(at(Fidelity::Automatic, 2), [0, 0, 1, 1, 1]);
        for fidelity in [Fidelity::Automatic, Fidelity::Performance] {
            assert_eq!(at(fidelity, 1), [0; 5]);
        }
    }

    #[test]
    fn a_made_level_is_drawn_once_what_it_leaves_out_is_too_small_to_see() {
        let steps = |scale| Steps::new(Fidelity::Automatic, 3, &[0.01, 0.1], scale);
        let at =
            |scale, sharp| [9.0, 11.0, 99.0, 101.0].map(|a| seen(steps(scale), a, sharp, false));
        assert_eq!(at(1.0, 1000.0), [0, 1, 1, 2]);
        // Twice as large, or on a picture twice as fine, it has to be twice as far.
        assert_eq!(at(2.0, 1000.0), [0, 0, 1, 1]);
        assert_eq!(at(1.0, 2000.0), [0, 0, 1, 1]);
        // Seen as large however far it is.
        assert_eq!(seen(steps(1.0), 900.0, 20.0, true), 1);
        assert_eq!(seen(steps(1.0), 900.0, 200.0, true), 0);
    }

    #[test]
    fn what_lies_close_on_another_strays_no_further_than_is_between_them() {
        let steps = |scale| Steps::new(Fidelity::Close, 4, &[0.004, 0.008, 0.05], scale);
        let at =
            |scale| [1.0, 5.0, 9.0, 60.0, 9999.0].map(|a| seen(steps(scale), a, 1000.0, false));
        assert_eq!(at(1.0), [0, 1, 2, 2, 2]);
        assert_eq!(at(2.0), [0, 0, 1, 1, 1]);
        assert_eq!(at(3.0), [0; 5]);
    }

    #[test]
    fn an_eye_that_goes_less_far_than_it_may_sees_the_same_level() {
        let steps = Steps::new(Fidelity::Automatic, 3, &[0.01, 0.1], 1.0).unwrap();
        let sight = |away| Sight {
            eye: [0.0, 0.0, away],
            sharp: 1000.0,
            stud: 0.0,
            least: 0.0,
            parallel: false,
        };
        let mut going = Going::default();
        assert_eq!(going.on(sight(40.0)), f64::INFINITY);
        let (level, spare) = steps.level(&sight(40.0), [0.0; 3], [0.0; 3]);
        assert_eq!((level, spare), (1, 30.0));
        let until = going.after(spare);
        assert!(going.on(sight(60.0)) < until);
        // There and back is as far as on.
        assert!(going.on(sight(45.0)) >= until);
        let finer = Sight {
            sharp: 2000.0,
            ..sight(45.0)
        };
        assert_eq!(going.on(finer), f64::INFINITY);
    }
}
