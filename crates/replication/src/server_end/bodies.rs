//! What a client is told of where the loose bodies are that the server moves, or another
//! client does.
//!
//! Parts welded into one body move as one, and the client takes them along with the root
//! part: it is told where that is, and of another only once it is of the body, once it is
//! held elsewhere in it, and as the body comes to rest. A body that only trembles, as a
//! car on its springs does, is told of once it is somewhere else, or at rest.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::mechanism;
use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use crate::messages::rotation::rounded;
use crate::server_end::often::{turns_between, PUT_ELSEWHERE};
use crate::server_end::ownership::MOVED;
use crate::server_end::server::Replicator;
use crate::server_end::view::ClientView;

/// Gives the root part of the body a part is of, as the host's physics has it.
pub type RootOf = Rc<dyn Fn(InstanceId) -> Option<InstanceId>>;

/// How far a body may be from where a client was told it is, in studs, before the client
/// is told again; how far each number of its rotation; and how far each of its velocities,
/// in studs or radians per second. **Proposed:** the least that shows.
const PLACE_WITHIN: f32 = 0.01;
const TURN_WITHIN: f32 = 0.001;
const SPEED_WITHIN: f32 = 0.1;

type Set = (InstanceId, Rc<str>);

/// The bodies of the place.
#[derive(Default)]
pub(super) struct Bodies {
    root_of: Option<RootOf>,
    /// The parts of the assembly each part is of, where they go with its root part.
    welded: RefCell<HashMap<InstanceId, Option<Rc<[InstanceId]>>>>,
    /// The mechanisms' revision `welded` is of.
    revision: RefCell<Option<u64>>,
}

impl std::fmt::Debug for Bodies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bodies").finish_non_exhaustive()
    }
}

fn near(a: &[f32; 3], b: &[f32; 3], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// Whether two places are as good as one.
fn same_place(a: &CFrame, b: &CFrame, place: f32, turn: f32) -> bool {
    let rows = a.rotation.iter().zip(&b.rotation);
    near(&a.position, &b.position, place) && rows.into_iter().all(|(a, b)| near(a, b, turn))
}

/// Whether what is at `at` and goes at `speed` has not moved enough, since a client was told
/// it was at `was` and went at `went`, for the client to be told again.
pub(super) fn has_hardly_moved(
    at: &CFrame,
    was: &CFrame,
    speed: &[f32; 3],
    went: &[f32; 3],
) -> bool {
    same_place(at, was, PLACE_WITHIN, TURN_WITHIN) && near(speed, went, SPEED_WITHIN)
}

/// Where a body is and how it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Motion {
    cframe: CFrame,
    velocities: [[f32; 3]; 2],
}

impl Motion {
    fn of(model: &DataModel, root: InstanceId) -> Option<Motion> {
        let read = model.read(root);
        Some(Motion {
            cframe: read.cframe(MOVED[0])?,
            velocities: [MOVED[1], MOVED[2]].map(|name| read.vector(name).unwrap_or_default()),
        })
    }

    fn is_near(&self, other: &Motion) -> bool {
        let [linear, angular] = &self.velocities;
        has_hardly_moved(&self.cframe, &other.cframe, linear, &other.velocities[0])
            && near(angular, &other.velocities[1], SPEED_WITHIN)
    }

    /// Whether it is so far away by then that the client is to be told.
    fn is_elsewhere(&self, then: &Motion) -> bool {
        length(sub(then.cframe.position, self.cframe.position)) > PUT_ELSEWHERE
    }

    fn is_still(&self) -> bool {
        self.velocities == [[0.0; 3]; 2]
    }

    /// What the client is told as the body moves on: the properties that differ enough to
    /// matter, or at all once it is at rest; and what it then has.
    fn told_since(&self, told: &Motion) -> (Vec<&'static str>, Motion) {
        let mut next = *told;
        if self.is_still() || !same_place(&self.cframe, &told.cframe, PLACE_WITHIN, TURN_WITHIN) {
            next.cframe = match self.is_still() {
                true => self.cframe,
                false => rounded(&self.cframe),
            };
        }
        for (next, now) in next.velocities.iter_mut().zip(&self.velocities) {
            if self.is_still() || !near(now, next, SPEED_WITHIN) {
                *next = *now;
            }
        }
        (next.since(told), next)
    }

    /// The properties that differ from what was told before.
    fn since(&self, told: &Motion) -> Vec<&'static str> {
        let changed = [
            self.cframe != told.cframe,
            self.velocities[0] != told.velocities[0],
            self.velocities[1] != told.velocities[1],
        ];
        let named = MOVED.into_iter().zip(changed);
        named.filter_map(|(name, is)| is.then_some(name)).collect()
    }
}

/// How many turns nothing is said of where a body is before the client is told exactly. A
/// turn may have had no step, and an owner may be slow to say where its bodies are.
/// **Proposed.**
const LET_BE: u32 = 15;

/// What a client was last told of the bodies' motion.
#[derive(Debug, Default)]
pub(super) struct Motions {
    /// What it was told of each, and at which turn.
    told: HashMap<InstanceId, (Motion, u64)>,
    /// How many turns there have been.
    turn: u64,
    /// Those that are not quite where it was told, and for how many turns nothing was said
    /// of each.
    owed: HashMap<InstanceId, u32>,
    /// Those told of this turn as they move on, whose rotations are rounded.
    moving: HashSet<InstanceId>,
    /// The parts that go with a root part: which, and where from it they were last told
    /// to be.
    along: HashMap<InstanceId, (InstanceId, CFrame)>,
}

impl Motions {
    /// Whether the client is told of a part this turn as it moves on: it is told where that
    /// is with a [rounded](crate::rounded) rotation.
    pub(super) fn is_moving(&self, part: InstanceId) -> bool {
        self.moving.contains(&part)
    }

    /// The client has a part no longer, or is told of it otherwise.
    pub(super) fn forget(&mut self, part: InstanceId) {
        self.told.remove(&part);
        self.owed.remove(&part);
        self.along.remove(&part);
    }

    /// Whether the client is to be told where a part that goes with a root part is. It then
    /// has been.
    fn is_moved_in_its_body(
        &mut self,
        model: &DataModel,
        root: InstanceId,
        part: InstanceId,
    ) -> bool {
        let place = |id| model.read(id).cframe(MOVED[0]);
        let (Some(at), Some(is)) = (place(root), place(part)) else {
            return true;
        };
        let now = at.inverse().times(&is);
        // Far from the middle of the world a place is rounded to more.
        let far = at.position.iter().fold(0.0, |far: f32, n| far.max(n.abs()));
        let within = PLACE_WITHIN / 2.0 + far * f32::EPSILON * 4.0;
        let same = self.along.get(&part).is_some_and(|(of, was)| {
            *of == root && same_place(was, &now, within, TURN_WITHIN / 2.0)
        });
        if !same {
            self.along.insert(part, (root, now));
        }
        !same
    }
}

impl Replicator {
    /// Says how the host's physics tells which part is the root of a part's body. Without
    /// it a client is told where every part is.
    pub fn set_bodies(&mut self, root_of: RootOf) {
        self.bodies.root_of = Some(root_of);
    }

    /// The root part of the loose body a part is of, if there is one.
    fn loose_root(&self, model: &DataModel, part: InstanceId) -> Option<InstanceId> {
        let root = self.bodies.root_of.as_ref()?(part)?;
        (!model.read(root).flag("Anchored", false)).then_some(root)
    }

    /// The parts of the body a part is of, if the client takes them along with the root
    /// part: it has all of them, and welds hold them.
    fn taken_along(
        &self,
        model: &DataModel,
        view: &ClientView,
        part: InstanceId,
    ) -> Option<Rc<[InstanceId]>> {
        let kept = mechanism::kept(model)?;
        let kept = kept.borrow();
        let mut welded = self.bodies.welded.borrow_mut();
        let revision = Some(kept.revision());
        if self.bodies.revision.replace(revision) != revision {
            welded.clear();
        }
        if !welded.contains_key(&part) {
            let parts = kept.welded(model, part).map(Rc::<[InstanceId]>::from);
            // One answer for all of them.
            for one in parts.iter().flat_map(|parts| parts.iter()) {
                welded.insert(*one, parts.clone());
            }
            welded.entry(part).or_insert(None);
        }
        let parts = welded.get(&part).cloned().flatten();
        parts.filter(|parts| view.knows_all(parts))
    }

    /// Leaves out of what was set what the client need not hear of the loose bodies, and
    /// adds what it is still owed.
    pub(super) fn leave_out_motion(
        &self,
        model: &DataModel,
        view: &mut ClientView,
        sets: Vec<Set>,
    ) -> Vec<Set> {
        if view.whole || self.bodies.root_of.is_none() {
            return sets;
        }
        view.motions.turn += 1;
        view.motions.moving.clear();
        let turn = view.motions.turn;
        // Where the client is, once it matters.
        let mut foci = None;
        let mut left = Vec::with_capacity(sets.len());
        // The bodies met, and whether what was set of each is told as it is.
        let mut met: HashMap<InstanceId, bool> = HashMap::new();
        // Those that have come to rest.
        let mut still = Vec::new();
        // Whether each part met goes with its root part.
        let mut along: HashMap<InstanceId, bool> = HashMap::new();
        for (id, property) in sets {
            if !MOVED.contains(&&*property) {
                left.push((id, property));
                continue;
            }
            if view.simulates(id) {
                view.motions.forget(id);
                left.push((id, property));
                continue;
            }
            let Some(root) = self.loose_root(model, id) else {
                left.push((id, property));
                continue;
            };
            if root != id {
                let goes = *along
                    .entry(id)
                    .or_insert_with(|| self.taken_along(model, view, id).is_some());
                let is_place = *property == *MOVED[0];
                if !goes || (is_place && view.motions.is_moved_in_its_body(model, root, id)) {
                    left.push((id, property));
                }
                continue;
            }
            if let Some(as_it_is) = met.get(&id) {
                if *as_it_is {
                    left.push((id, property));
                }
                continue;
            }
            let Some(now) = Motion::of(model, id) else {
                left.push((id, property));
                continue;
            };
            let told = view.motions.told.get(&id).copied();
            met.insert(id, told.is_none());
            let mut has = now;
            match told {
                None => left.push((id, property)),
                Some((told, _)) if now.is_near(&told) && !(now.is_still() && !told.is_still()) => {
                    view.motions.owed.insert(id, 0);
                    continue;
                }
                Some((told, at)) => {
                    let player = view.player;
                    let foci = foci.get_or_insert_with(|| view.foci.all(model, player));
                    if !now.is_still() && !told.is_elsewhere(&now) {
                        let size = model.read(id).vector("Size").unwrap_or_default();
                        let every = turns_between(foci, now.cframe.position, length(size));
                        if turn - at < every {
                            view.motions.owed.insert(id, 0);
                            continue;
                        }
                    }
                    let (named, next) = now.told_since(&told);
                    if !now.is_still() {
                        view.motions.moving.insert(id);
                    }
                    left.extend(named.into_iter().map(|p| (id, p.into())));
                    has = next;
                }
            }
            if has == now {
                view.motions.owed.remove(&id);
            } else {
                view.motions.owed.insert(id, 0);
            }
            view.motions.told.insert(id, (has, turn));
            if now.is_still() && told.is_some_and(|(told, _)| !told.is_still()) {
                still.push(id);
            }
        }
        // One that nothing was set of has come to rest, and is told of exactly.
        let mut rested = Vec::new();
        view.motions.owed.retain(|id, quiet| {
            *quiet += u32::from(!met.contains_key(id));
            let is_let_be = *quiet >= LET_BE;
            if is_let_be {
                rested.push(*id);
            }
            !is_let_be
        });
        rested.sort_unstable();
        for id in rested {
            let Some(now) = Motion::of(model, id) else {
                continue;
            };
            if let Some((told, _)) = view.motions.told.insert(id, (now, turn)) {
                left.extend(now.since(&told).into_iter().map(|p| (id, p.into())));
            }
            still.push(id);
        }
        // So is where each part is that went along, which rounding took off a little.
        let told: HashSet<InstanceId> = match still.is_empty() {
            true => HashSet::new(),
            false => left.iter().map(|(id, _)| *id).collect(),
        };
        for root in still {
            let parts = self.taken_along(model, view, root);
            for part in parts.iter().flat_map(|parts| parts.iter()) {
                let of_it = (view.motions.along.get(part)).is_some_and(|(of, _)| *of == root);
                if of_it && !told.contains(part) {
                    left.push((*part, MOVED[0].into()));
                }
            }
        }
        left
    }
}
