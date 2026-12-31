//! Which of the lights near a point a shader is built with: the lamps in the world, and the
//! dimmer light under roofs. Few places have both, and a phone takes far longer over a shader
//! with them in it, though it never runs them. So what lights the world is built again for
//! what a frame has, and drawn with what is built with more until that is ready.

use crate::device::later::{Away, Later, Makeable, Work};
use crate::lighting::light::tells_indoors;
use crate::{Detail, Frame, Lighting};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NearLights {
    pub(crate) lamps: bool,
    pub(crate) roofs: bool,
}

impl NearLights {
    /// Neither, as in a viewport.
    pub(crate) const NONE: Self = Self {
        lamps: false,
        roofs: false,
    };
    pub(crate) const ALL: Self = Self {
        lamps: true,
        roofs: true,
    };
    pub(crate) const EACH: [Self; 4] = [
        Self::NONE,
        Self {
            lamps: true,
            roofs: false,
        },
        Self {
            lamps: false,
            roofs: true,
        },
        Self::ALL,
    ];

    /// What the world of a frame has.
    pub(crate) fn of(frame: &Frame, detail: &Detail) -> Self {
        let effects = frame.effects.as_ref();
        let lamps = effects.map_or(0, |effects| effects.lights.len());
        Self::told(lamps.min(detail.lights), &frame.lighting)
    }

    fn told(lamps: usize, lighting: &Lighting) -> Self {
        Self {
            lamps: lamps > 0,
            roofs: tells_indoors(lighting),
        }
    }

    /// Which of [`EACH`](Self::EACH) it is.
    pub(crate) fn number(self) -> usize {
        usize::from(self.lamps) + 2 * usize::from(self.roofs)
    }

    /// What tells the shader, as WGSL.
    pub(crate) fn constants(self) -> String {
        let Self { lamps, roofs } = self;
        format!("const LAMPS: bool = {lamps};\nconst ROOFS: bool = {roofs};\n")
    }
}

/// Pipelines made for each of the [`NearLights`], each once a frame has wanted it. Those made
/// with all draw any frame as it looks, so they are made too, last, to stand in for one that is
/// not ready when a lamp is first lit.
pub(crate) struct ByLights<T> {
    made: [Later<T>; 4],
    wanted: [bool; 4],
}

impl<T: Makeable> ByLights<T> {
    pub(crate) fn new(work: impl Fn(NearLights) -> Work<T>) -> Self {
        Self {
            made: NearLights::EACH.map(|lights| Later::new(work(lights))),
            wanted: [false; 4],
        }
    }

    /// Notes that a frame has these.
    pub(crate) fn want(&mut self, lights: NearLights) {
        self.wanted[lights.number()] = true;
    }

    /// What draws a frame with these lights, and whether it draws it as it looks.
    pub(crate) fn get(&self, lights: NearLights) -> Option<(&T, bool)> {
        let made = |lights: NearLights| self.made[lights.number()].get();
        let right = made(lights).or_else(|| made(NearLights::ALL));
        right.map(|made| (made, true)).or_else(|| {
            let any = self.made.iter().find_map(Later::get);
            any.map(|made| (made, false))
        })
    }

    /// Those that frames want of which none is ready nor has failed, nor what stands in for it.
    fn lacking(&self) -> impl Iterator<Item = usize> + '_ {
        let all = self.made[NearLights::ALL.number()].get().is_some();
        (0..4).filter(move |at| !all && self.wanted[*at] && self.made[*at].waits())
    }

    pub(crate) fn waits(&self) -> bool {
        self.lacking().next().is_some()
    }

    /// Gives `away` the making of those that frames want, if it has not started.
    pub(crate) fn start(&mut self, away: &Away) {
        for (made, wanted) in self.made.iter_mut().zip(self.wanted) {
            if wanted {
                made.start(away);
            }
        }
    }

    /// Gives `away` the making of what stands in for the others, once frames want any.
    pub(crate) fn start_all(&mut self, away: &Away) {
        self.start(away);
        if self.wanted.contains(&true) {
            self.made[NearLights::ALL.number()].start(away);
        }
    }

    /// Takes in those made elsewhere. Says whether there is what draws each frame that wanted any
    /// as it looks.
    pub(crate) fn poll(&mut self) -> bool {
        for made in &mut self.made {
            made.poll();
        }
        let all = self.made[NearLights::ALL.number()].get().is_some();
        let mut each = self.made.iter().zip(self.wanted);
        all || each.all(|(made, wanted)| !wanted || made.get().is_some())
    }

    /// Makes those that frames want here, or waits for the runner to.
    pub(crate) fn now(&mut self) {
        loop {
            let Some(at) = self.lacking().next() else {
                return;
            };
            self.made[at].now();
        }
    }

    pub(crate) fn failed(&self) -> Option<&str> {
        self.made.iter().find_map(Later::failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn numbers() -> ByLights<usize> {
        ByLights::new(|lights| Box::new(move || lights.number()))
    }

    #[test]
    fn each_is_numbered_as_it_stands_among_them() {
        for (at, lights) in NearLights::EACH.into_iter().enumerate() {
            assert_eq!(lights.number(), at);
        }
    }

    #[test]
    fn only_what_frames_want_is_made_and_draws_them() {
        let mut made = numbers();
        assert!(!made.waits() && made.poll() && made.get(NearLights::NONE).is_none());
        made.want(NearLights::NONE);
        assert!(made.waits() && !made.poll());
        made.now();
        assert!(!made.waits() && made.poll());
        assert_eq!(made.get(NearLights::NONE), Some((&0, true)));
        // Until there is what lights a lamp, what is drawn goes without its light.
        assert_eq!(made.get(NearLights::EACH[1]), Some((&0, false)));
        made.want(NearLights::EACH[1]);
        assert!(made.waits());
        made.now();
        assert_eq!(made.get(NearLights::EACH[1]), Some((&1, true)));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn what_has_all_stands_in_for_what_is_not_ready() {
        let away: Away = Box::new(|job| job());
        let mut made = numbers();
        made.want(NearLights::NONE);
        made.start_all(&away);
        assert!(made.poll());
        assert_eq!(made.get(NearLights::NONE), Some((&0, true)));
        made.want(NearLights::EACH[2]);
        assert!(!made.waits() && made.poll());
        assert_eq!(made.get(NearLights::EACH[2]), Some((&3, true)));
        made.start(&away);
        made.poll();
        assert_eq!(made.get(NearLights::EACH[2]), Some((&2, true)));
    }

    #[test]
    fn a_frame_is_told_apart_by_its_lamps_and_its_roofs() {
        let grey = |light| Color::new(light, light, light);
        let mut lighting = Lighting {
            global_shadows: true,
            ambient: grey(0.2),
            outdoor_ambient: grey(0.2),
            ..Lighting::default()
        };
        assert_eq!(NearLights::told(0, &lighting), NearLights::NONE);
        assert_eq!(NearLights::told(3, &lighting), NearLights::EACH[1]);
        lighting.outdoor_ambient = grey(0.5);
        assert_eq!(NearLights::told(0, &lighting), NearLights::EACH[2]);
        assert_eq!(NearLights::told(3, &lighting), NearLights::ALL);
        lighting.global_shadows = false;
        assert_eq!(NearLights::told(0, &lighting), NearLights::NONE);
    }
}
