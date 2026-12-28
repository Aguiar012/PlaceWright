//! Which other parts bend a part's mesh. The mesh of a limb is made with bones named as the
//! parts of its body are, and its skin near a joint goes with the part on the other side of
//! it, so an elbow stays closed as it bends. The bones such a part's own name no `Bone` are
//! where the parts of their names are.
//!
//! Which parts are joined is read from the tree once, and again when a joint changes, which
//! the tree's journal tells.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, Follower, InstanceId, TreeChange};
use placewright_render::Transform;

use super::lent::Lent;
use super::wearer::joined;
use crate::names::shared;
use crate::placed;

/// The joints an animation moves.
const JOINTS: [&str; 2] = ["Motor6D", "AnimationConstraint"];

/// The properties that say which parts a joint holds and where, or what a part is called.
const READ: [&str; 7] = [
    "Attachment0",
    "Attachment1",
    "C0",
    "C1",
    "Name",
    "Part0",
    "Part1",
];

/// How many joints away a part may be that bends another. Where a torso meets a thigh, two
/// are between them.
const FURTHEST: usize = 2;

/// How little a part has moved from its rest to count as at it.
const STILL: f32 = 1e-4;

/// A part that bends another.
#[derive(Clone, Debug)]
struct Limb {
    part: InstanceId,
    name: Arc<str>,
    /// Where the part it bends is seen from it, with no animation.
    rest: CFrame,
}

#[derive(Default)]
struct State {
    follower: Option<Follower>,
    moves: Option<u64>,
    /// Every joint there is, with the parts it holds if it holds two.
    joints: HashMap<InstanceId, Option<(InstanceId, InstanceId, CFrame)>>,
    /// The joints each part is held by.
    held: HashMap<InstanceId, Vec<InstanceId>>,
    /// The joints that each attachment is an end of.
    ends: HashMap<InstanceId, Vec<InstanceId>>,
    limbs: HashMap<InstanceId, Vec<Limb>>,
}

/// The parts of one tree that joints hold.
#[derive(Default)]
pub(crate) struct Jointed {
    state: RefCell<State>,
    /// The bones that parts so held lend each other.
    pub lent: Lent,
    /// Another number each time parts are held otherwise.
    revision: Cell<u64>,
}

impl Jointed {
    pub fn of(model: &DataModel) -> Rc<Jointed> {
        model.attached(model.root()).unwrap_or_default()
    }

    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// The parts that others bend.
    pub fn parts(&self) -> Vec<InstanceId> {
        self.state.borrow().limbs.keys().copied().collect()
    }

    /// The parts that one bends, and that bend it.
    pub fn beside(&self, part: InstanceId) -> Vec<InstanceId> {
        let state = self.state.borrow();
        let limbs = state.limbs.get(&part).into_iter().flatten();
        limbs.map(|limb| limb.part).collect()
    }

    /// Reads what has changed since it was last called.
    pub fn refresh(&self, model: &DataModel) {
        self.lent.refresh(model);
        let state = &mut *self.state.borrow_mut();
        let changes = state
            .follower
            .and_then(|follower| model.changes_for(follower));
        let mut stale: HashSet<InstanceId> = HashSet::new();
        match changes {
            Some(changes) => state.sort(&changes, &mut stale),
            None => {
                *state = State {
                    follower: state.follower.or_else(|| Some(model.follow())),
                    ..State::default()
                };
                self.revision.set(self.revision.get() + 1);
            }
        }
        if state.moves != Some(model.moves()) {
            state.moves = Some(model.moves());
            let now: HashSet<InstanceId> = JOINTS
                .iter()
                .flat_map(|class| model.instances_of(class))
                .collect();
            stale.extend(state.joints.keys().filter(|joint| !now.contains(joint)));
            // One that held nothing may by now.
            let held = |joint: &InstanceId| matches!(state.joints.get(joint), Some(Some(_)));
            stale.extend(now.iter().filter(|joint| !held(joint)));
        }
        if state.hold(model, &stale) {
            self.revision.set(self.revision.get() + 1);
        }
    }

    /// How each part that bends this one has moved from its rest, in this one's space, by
    /// the name of the bone it is. Nothing while all are at rest, unless `Bone`s bend it too:
    /// its limbs then hang from those in its file, and would go with them if none were named.
    pub fn moved(
        &self,
        model: &DataModel,
        part: InstanceId,
        has_bones: bool,
    ) -> Vec<(Arc<str>, Transform)> {
        let state = self.state.borrow();
        let Some(limbs) = state.limbs.get(&part) else {
            return Vec::new();
        };
        let Some(back) = model.read(part).cframe("CFrame").map(|at| at.inverse()) else {
            return Vec::new();
        };
        let mut moved = Vec::with_capacity(limbs.len() + 1);
        let mut still = true;
        for limb in limbs {
            let Some(at) = model.read(limb.part).cframe("CFrame") else {
                continue;
            };
            let step = back * at * limb.rest;
            still &= is_still(&step);
            moved.push((limb.name.clone(), placed(step)));
        }
        if still && !has_bones {
            return Vec::new();
        }
        // It goes with itself, whatever bone its own hangs from.
        moved.extend(
            model
                .name(part)
                .ok()
                .map(|name| (shared(name), Transform::IDENTITY)),
        );
        moved
    }
}

fn is_still(step: &CFrame) -> bool {
    let rest = CFrame::IDENTITY;
    let numbers = |of: &CFrame| {
        of.position
            .into_iter()
            .chain(of.rotation.into_iter().flatten())
    };
    numbers(step)
        .zip(numbers(&rest))
        .all(|(is, was)| (is - was).abs() < STILL)
}

impl State {
    /// Finds the joints that changes are of.
    fn sort(&self, changes: &[TreeChange], stale: &mut HashSet<InstanceId>) {
        let mut all_of = |id: &InstanceId| {
            for held in [&self.held, &self.ends] {
                stale.extend(held.get(id).into_iter().flatten());
            }
            if self.joints.contains_key(id) {
                stale.insert(*id);
            }
        };
        for change in changes {
            match change {
                TreeChange::Property { property, .. } if &**property == "Transform" => {}
                TreeChange::Property { id, property } => {
                    // The place of a part is written at every step, and is none of these.
                    if READ.contains(&&**property)
                        || &**property == "CFrame" && self.ends.contains_key(id)
                    {
                        all_of(id);
                    }
                }
                TreeChange::Parent { id, .. } => all_of(id),
            }
        }
    }

    /// Reads joints again, and what bends the parts near them. Says whether any part is
    /// held otherwise.
    fn hold(&mut self, model: &DataModel, stale: &HashSet<InstanceId>) -> bool {
        let mut near: HashSet<InstanceId> = HashSet::new();
        for joint in stale {
            // One that a script still holds after it is destroyed is in nothing.
            let is_joint = matches!(model.parent(*joint), Ok(Some(_)))
                && JOINTS
                    .iter()
                    .any(|class| model.is_a(*joint, class) == Ok(true));
            let now = is_joint.then(|| joined(model, *joint)).flatten();
            let was = self.joints.get(joint).copied().flatten();
            // The name of a part it holds may be what changed.
            if let Some((one, two, _)) = was {
                near.extend([one, two]);
                for part in [one, two] {
                    if let Some(held) = self.held.get_mut(&part) {
                        held.retain(|of| of != joint);
                    }
                }
            }
            self.ends.retain(|_, of| {
                of.retain(|of| of != joint);
                !of.is_empty()
            });
            if !is_joint {
                self.joints.remove(joint);
                continue;
            }
            for end in ["Attachment0", "Attachment1"] {
                if let Some(end) = model.read(*joint).instance_of(end, "Attachment") {
                    self.ends.entry(end).or_default().push(*joint);
                }
            }
            if let Some((one, two, _)) = now {
                near.extend([one, two]);
                self.held.entry(one).or_default().push(*joint);
                self.held.entry(two).or_default().push(*joint);
            }
            self.joints.insert(*joint, now);
        }
        if near.is_empty() {
            return false;
        }
        self.held.retain(|_, of| !of.is_empty());
        // What was near by the joints there were, and what is by those there are.
        let mut again = near.clone();
        for part in &near {
            again.extend(
                self.limbs
                    .get(part)
                    .into_iter()
                    .flatten()
                    .map(|limb| limb.part),
            );
            again.extend(self.around(*part).into_iter().map(|(part, _)| part));
        }
        for part in again {
            let limbs: Vec<Limb> = self
                .around(part)
                .into_iter()
                .filter_map(|(other, seen)| {
                    Some(Limb {
                        part: other,
                        name: shared(model.name(other).ok()?),
                        rest: seen.inverse(),
                    })
                })
                .collect();
            if limbs.is_empty() {
                self.limbs.remove(&part);
            } else {
                self.limbs.insert(part, limbs);
            }
        }
        true
    }

    /// The parts a few joints from one, and where each is seen from it at rest.
    fn around(&self, part: InstanceId) -> Vec<(InstanceId, CFrame)> {
        let mut found = vec![(part, CFrame::IDENTITY)];
        let mut from = 0;
        for _ in 0..FURTHEST {
            let to = found.len();
            for at in from..to {
                let (here, seen) = found[at];
                for joint in self.held.get(&here).into_iter().flatten() {
                    let Some(Some((one, two, between))) = self.joints.get(joint) else {
                        continue;
                    };
                    let (next, step) = if *one == here {
                        (*two, *between)
                    } else {
                        (*one, between.inverse())
                    };
                    if found.iter().all(|(held, _)| *held != next) {
                        found.push((next, seen * step));
                    }
                }
            }
            from = to;
        }
        found.remove(0);
        found
    }
}
