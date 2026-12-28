//! The bones that parts lend each other. A creature made of several meshes has one skeleton,
//! in one of its parts, and every mesh joined to that part is bent by it: a bone of a mesh
//! file goes with the `Bone` of its name in the part itself, or else in another part of the
//! same `Model` that joints hold it to, straight or through others.
//!
//! Only the models with a `Bone` in a part are looked through, each when it first has one and
//! when what is in it or what its joints hold changes, which the tree's journal tells.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use placewright_core::{constraint, DataModel, Follower, InstanceId, TreeChange};

use super::models::Skeleton;

/// The constraints that hold two meshes to one skeleton, beside the welds and the motors.
const CONSTRAINTS: [&str; 4] = [
    "AnimationConstraint",
    "BallSocketConstraint",
    "HingeConstraint",
    "RigidConstraint",
];

/// The properties that say which parts a joint holds.
const READ: [&str; 4] = ["Attachment0", "Attachment1", "Part0", "Part1"];

/// Which parts of one model are bent by whose bones.
#[derive(Default, PartialEq)]
struct Loans {
    /// Whether any part of it has a bone.
    any: bool,
    /// The parts whose bones bend one, the nearest first.
    by: HashMap<InstanceId, Vec<InstanceId>>,
    /// The parts that the bones in one bend.
    to: HashMap<InstanceId, Vec<InstanceId>>,
}

#[derive(Default)]
struct State {
    follower: Option<Follower>,
    models: HashMap<InstanceId, Loans>,
    /// The model each part that lends or borrows is in.
    of: HashMap<InstanceId, InstanceId>,
}

/// The skeletons of one tree that several parts share.
#[derive(Default)]
pub(crate) struct Lent {
    state: RefCell<State>,
    /// Another number each time bones bend other parts.
    revision: Cell<u64>,
}

/// The nearest `Model` something is in. What lies loose in `Workspace` is in none.
fn model_of(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let mut next = model.parent(id).ok().flatten();
    while let Some(id) = next {
        let read = model.read(id);
        if read.is("Model") {
            return (!read.is("WorldRoot")).then_some(id);
        }
        next = model.parent(id).ok().flatten();
    }
    None
}

fn has_bone(model: &DataModel, part: InstanceId) -> bool {
    let children = model.children(part).unwrap_or_default();
    children.into_iter().any(|id| model.read(id).is("Bone"))
}

/// The two parts a joint holds.
fn held(model: &DataModel, joint: InstanceId) -> Option<[InstanceId; 2]> {
    let read = model.read(joint);
    if read.is("JointInstance") || read.is("WeldConstraint") {
        let part = |name: &str| read.instance_of(name, "BasePart");
        return Some([part("Part0")?, part("Part1")?]);
    }
    if !CONSTRAINTS.iter().any(|class| read.is(class)) {
        return None;
    }
    let [one, two] = constraint::attachments(model, joint)?;
    Some([
        constraint::seat(model, one)?.0?,
        constraint::seat(model, two)?.0?,
    ])
}

impl Loans {
    /// Looks through a model, but not the models in it.
    fn of(model: &DataModel, top: InstanceId) -> Loans {
        let (mut parts, mut lenders) = (HashSet::new(), Vec::new());
        let mut joints: HashMap<InstanceId, Vec<InstanceId>> = HashMap::new();
        let mut todo = vec![top];
        while let Some(id) = todo.pop() {
            for child in model.children(id).unwrap_or_default() {
                let read = model.read(child);
                if read.is("Model") {
                    continue;
                }
                if read.is("BasePart") {
                    parts.insert(child);
                    if has_bone(model, child) {
                        lenders.push(child);
                    }
                }
                if let Some([one, two]) = held(model, child) {
                    joints.entry(one).or_default().push(two);
                    joints.entry(two).or_default().push(one);
                }
                todo.push(child);
            }
        }
        let mut loans = Loans {
            any: !lenders.is_empty(),
            ..Loans::default()
        };
        let mut far: HashMap<InstanceId, Vec<(usize, InstanceId)>> = HashMap::new();
        for lender in lenders {
            let mut reached = HashSet::from([lender]);
            let mut edge = vec![lender];
            let mut steps = 0;
            while !edge.is_empty() {
                steps += 1;
                let near = edge.iter().filter_map(|part| joints.get(part)).flatten();
                let near: Vec<InstanceId> = near.copied().collect();
                edge.clear();
                for part in near {
                    if parts.contains(&part) && reached.insert(part) {
                        edge.push(part);
                        // Nothing else has a mesh that such bones bend.
                        if model.read(part).is("MeshPart") {
                            far.entry(part).or_default().push((steps, lender));
                            loans.to.entry(lender).or_default().push(part);
                        }
                    }
                }
            }
        }
        for (part, mut lenders) in far {
            lenders.sort_by_key(|(steps, _)| *steps);
            let lenders = lenders.into_iter().map(|(_, lender)| lender).collect();
            loans.by.insert(part, lenders);
        }
        loans
    }
}

impl State {
    /// The models that changes may have altered the loans of.
    fn sort(&self, model: &DataModel, changes: Vec<TreeChange>) -> HashSet<InstanceId> {
        let mut stale = HashSet::new();
        for change in changes {
            match change {
                TreeChange::Property { id, property } => {
                    if READ.contains(&&*property) {
                        let near = model_of(model, id);
                        stale.extend(near.filter(|near| self.models.contains_key(near)));
                    }
                }
                TreeChange::Parent { id, from } => {
                    let from = from.filter(|from| model.contains(*from));
                    // Of the models around it, only one already known can have lost by it.
                    for near in from.into_iter().chain([id]) {
                        let near = if model.read(near).is("Model") && near != id {
                            Some(near)
                        } else {
                            model_of(model, near)
                        };
                        stale.extend(near.filter(|near| self.models.contains_key(near)));
                    }
                    let below = model.descendants(id).unwrap_or_default();
                    for one in std::iter::once(id).chain(below) {
                        if self.models.contains_key(&one) {
                            stale.insert(one);
                        } else if model.read(one).is("Bone") {
                            stale.extend(model_of(model, one));
                        }
                    }
                }
            }
        }
        stale.extend(self.models.keys().filter(|id| !model.contains(**id)));
        stale
    }
}

impl Lent {
    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// The parts that the bones of others bend.
    pub fn parts(&self) -> Vec<InstanceId> {
        let state = self.state.borrow();
        let loans = state.models.values();
        loans.flat_map(|loans| loans.by.keys().copied()).collect()
    }

    /// The parts that the bones in one bend, beside itself.
    pub fn to(&self, part: InstanceId) -> Vec<InstanceId> {
        let state = self.state.borrow();
        let loans = state.of.get(&part).and_then(|of| state.models.get(of));
        let to = loans.and_then(|loans| loans.to.get(&part));
        to.cloned().unwrap_or_default()
    }

    /// The other parts whose bones bend one, the nearest first.
    pub fn by(&self, part: InstanceId) -> Vec<InstanceId> {
        let state = self.state.borrow();
        let loans = state.of.get(&part).and_then(|of| state.models.get(of));
        let by = loans.and_then(|loans| loans.by.get(&part));
        by.cloned().unwrap_or_default()
    }

    /// Reads what has changed since it was last called.
    pub fn refresh(&self, model: &DataModel) {
        let state = &mut *self.state.borrow_mut();
        let changes = state
            .follower
            .and_then(|follower| model.changes_for(follower));
        let stale = match changes {
            Some(changes) if changes.is_empty() => return,
            Some(changes) => state.sort(model, changes),
            None => {
                state.follower.get_or_insert_with(|| model.follow());
                let bones = model.instances_of("Bone");
                let models = bones.filter_map(|bone| model_of(model, bone));
                models.chain(state.models.keys().copied()).collect()
            }
        };
        let mut changed = false;
        for top in stale {
            let now = if model.contains(top) {
                Loans::of(model, top)
            } else {
                Loans::default()
            };
            let was = state.models.remove(&top).unwrap_or_default();
            changed |= was != now;
            for part in was.by.keys().chain(was.to.keys()) {
                state.of.remove(part);
            }
            if !now.any {
                continue;
            }
            for part in now.by.keys().chain(now.to.keys()) {
                state.of.insert(*part, top);
            }
            state.models.insert(top, now);
        }
        if changed {
            self.revision.set(self.revision.get() + 1);
        }
    }

    /// Adds to the pose of a part the bones that others lend it, in its own space. What is
    /// in the pose already counts before them. `skeleton` gives those of a part in that
    /// part's space.
    pub fn add(
        &self,
        model: &DataModel,
        part: InstanceId,
        pose: &mut super::models::Bones,
        mut skeleton: impl FnMut(InstanceId) -> std::rc::Rc<super::models::Bones>,
    ) {
        let lenders = self.by(part);
        if lenders.is_empty() {
            return;
        }
        let Some(back) = model.read(part).cframe("CFrame").map(|at| at.inverse()) else {
            return;
        };
        for lender in lenders {
            let Some(at) = model.read(lender).cframe("CFrame") else {
                continue;
            };
            let from_it = crate::placed(back * at);
            let bones = skeleton(lender);
            let seen = bones
                .iter()
                .map(|(name, bone)| (name.clone(), super::models::within(&from_it, bone)));
            pose.extend(seen);
        }
    }

    /// [`add`](Self::add), with each skeleton read from the tree.
    pub fn read(&self, model: &DataModel, part: InstanceId, pose: &mut super::models::Bones) {
        self.add(model, part, pose, |lender| {
            Skeleton::of(model, lender, None).pose(model).into()
        });
    }
}
