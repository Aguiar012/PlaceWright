//! `Motor6D` joints in the tree: placing the parts they hold, and posing them.
//!
//! A joint holds its `Part1` to its `Part0`:
//! `Part1.CFrame = Part0.CFrame * C0 * Transform * C1:Inverse()`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::value::{vector, CFrame};
use placewright_core::{DataModel, InstanceId, Value};

use crate::pose::JointPose;
use crate::welds::{place_welded, welds_where, Took};

/// The class of the joints this module places.
pub const JOINT_CLASS: &str = "Motor6D";

/// The class of the instance that holds a face's controls.
const FACE: &str = "FaceControls";

/// One enabled joint between two parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    /// The `Motor6D`.
    pub instance: InstanceId,
    /// The part it hangs from.
    pub part0: InstanceId,
    /// The part it moves.
    pub part1: InstanceId,
    /// Where the joint is, seen from `part0`.
    pub c0: CFrame,
    /// Where the joint is, seen from `part1`.
    pub c1: CFrame,
    /// The turn and move an animation gave it.
    pub transform: CFrame,
}

/// The instance as a joint, if it is an enabled `Motor6D` between two parts.
pub fn joint(model: &DataModel, id: InstanceId) -> Option<Joint> {
    joined(model, id).filter(|_| model.read(id).flag("Enabled", true))
}

/// The instance as a joint, if it is a `Motor6D` between two parts, enabled or not.
fn joined(model: &DataModel, id: InstanceId) -> Option<Joint> {
    let read = model.read(id);
    joined_parts(model, id).map(|(part0, part1)| Joint {
        instance: id,
        part0,
        part1,
        c0: read.cframe("C0").unwrap_or(CFrame::IDENTITY),
        c1: read.cframe("C1").unwrap_or(CFrame::IDENTITY),
        transform: read.cframe("Transform").unwrap_or(CFrame::IDENTITY),
    })
}

/// The part a `Motor6D` between two parts is on, and the one it moves.
fn joined_parts(model: &DataModel, id: InstanceId) -> Option<(InstanceId, InstanceId)> {
    let read = model.read(id);
    if !read.is(JOINT_CLASS) {
        return None;
    }
    let part0 = read.instance_of("Part0", "BasePart")?;
    let part1 = read.instance_of("Part1", "BasePart")?;
    (part0 != part1).then_some((part0, part1))
}

pub(crate) fn place(model: &DataModel, part: InstanceId) -> CFrame {
    model.place(part, "CFrame").unwrap_or(CFrame::IDENTITY)
}

/// Every joint under an instance, in tree order.
pub fn joints_under(model: &DataModel, ancestor: InstanceId) -> Vec<Joint> {
    let all = model.descendants(ancestor).unwrap_or_default();
    all.into_iter().filter_map(|id| joint(model, id)).collect()
}

/// Places every part that a joint under `ancestor` holds, and returns how many parts
/// it moved.
///
/// A part that joints hang from and that no joint holds is the root of its assembly:
/// it stays where it is and every part joined to it, directly or through others, is
/// placed from it. The moves queue no events, as a move by the simulation does not. A
/// ring of joints with no root is left alone.
pub fn assemble_under(model: &mut DataModel, ancestor: InstanceId) -> usize {
    let joints = joints_under(model, ancestor);
    place_joined(model, joints.iter())
}

fn place_joined<'a>(
    model: &mut DataModel,
    joints: impl Iterator<Item = &'a Joint> + Clone,
) -> usize {
    // Sorted lists and not maps, as this is done for every rig at every step.
    let mut held: Vec<InstanceId> = joints.clone().map(|joint| joint.part1).collect();
    held.sort_unstable();
    held.dedup();
    let mut hanging: Vec<&Joint> = joints.collect();
    hanging.sort_by_key(|joint| joint.part0);
    let mut todo: Vec<(InstanceId, CFrame)> = hanging
        .chunk_by(|a, b| a.part0 == b.part0)
        .map(|joints| joints[0].part0)
        .filter(|part| held.binary_search(part).is_err())
        .map(|root| (root, place(model, root)))
        .collect();
    let mut placed = vec![false; held.len()];
    let mut moved = 0;
    while let Some((parent, at)) = todo.pop() {
        let first = hanging.partition_point(|joint| joint.part0 < parent);
        let joints = hanging[first..].iter();
        for joint in joints.take_while(|joint| joint.part0 == parent) {
            // A part held by two joints goes where the first to reach it puts it.
            let reached = held.binary_search(&joint.part1);
            if reached.is_ok_and(|at| std::mem::replace(&mut placed[at], true)) {
                continue;
            }
            let child = at * joint.c0 * joint.transform * joint.c1.inverse();
            if place(model, joint.part1) != child {
                let set = model.place_quietly(joint.part1, "CFrame", child);
                moved += usize::from(set.is_ok());
            }
            todo.push((joint.part1, child));
        }
    }
    moved
}

/// A `Motor6D`: the instance, how many changes it had, and the joint it then was.
type Read = (InstanceId, u32, Option<Joint>);

/// The joints of the worlds of a tree, as they were last read. Which there are, and the
/// parts they name, stay so until something moves in the tree.
#[derive(Default)]
struct Kept {
    moves: Option<u64>,
    /// Of each world, its `Motor6D`s and its welds. The welds of `Workspace` are the
    /// simulation's, and are not here.
    worlds: Vec<(Vec<Read>, Vec<InstanceId>)>,
    took: Took,
}

impl Kept {
    fn refresh(&mut self, model: &DataModel) {
        if self.moves != Some(model.moves()) {
            self.moves = Some(model.moves());
            self.find(model);
            return;
        }
        for (id, edits, joint_then) in self.worlds.iter_mut().flat_map(|(joints, _)| joints) {
            let now = model.edits(*id).unwrap_or_default();
            if *edits != now {
                *edits = now;
                *joint_then = joint(model, *id);
            }
        }
    }

    fn find(&mut self, model: &DataModel) {
        let workspace = model.service("Workspace");
        let within = |id: &InstanceId| {
            workspace.is_some_and(|top| model.is_descendant_of(*id, top) == Ok(true))
        };
        let apart = model
            .instances_of("WorldModel")
            .filter(|id| !within(id) && model.is_descendant_of(*id, model.root()) == Ok(true));
        let worlds = workspace.into_iter().chain(apart).map(|world| {
            let under = |id: &InstanceId| model.is_descendant_of(*id, world) == Ok(true);
            let joints = model.instances_of(JOINT_CLASS).filter(under);
            let joints = joints
                .map(|id| (id, model.edits(id).unwrap_or_default(), joint(model, id)))
                .collect();
            let welds = if Some(world) == workspace {
                Vec::new()
            } else {
                welds_where(model, under)
            };
            (joints, welds)
        });
        self.worlds = worlds.collect();
        let held: BTreeSet<InstanceId> = self
            .worlds
            .iter()
            .flat_map(|(_, welds)| welds)
            .copied()
            .collect();
        self.took.retain(|weld, _| held.contains(weld));
    }
}

/// Places every jointed part under `Workspace`, and every jointed or welded one under each
/// `WorldModel` outside it, such as one a `ViewportFrame` shows; see [`assemble_under`]. The
/// host does this once a step, after the simulation has moved the root parts.
pub fn assemble(model: &mut DataModel) -> usize {
    // Fails only for a root that is gone, which a tree always has.
    let Ok(kept) = model.attached::<RefCell<Kept>>(model.root()) else {
        return 0;
    };
    let mut kept = kept.borrow_mut();
    kept.refresh(model);
    let Kept { worlds, took, .. } = &mut *kept;
    worlds
        .iter()
        .map(|(joints, welds)| {
            let joints = joints.iter().filter_map(|(_, _, one)| one.as_ref());
            if welds.is_empty() {
                return place_joined(model, joints);
            }
            let joints: Vec<Joint> = joints.copied().collect();
            place_welded(model, &joints, welds, took)
        })
        .sum()
}

/// Says a script moved a part and not what it is joined to: a `WeldConstraint` in a
/// `WorldModel` outside `Workspace` holds it where it now is.
pub fn reseat(model: &DataModel, part: InstanceId) {
    if let Ok(kept) = model.attached::<RefCell<Kept>>(model.root()) {
        let took = &mut kept.borrow_mut().took;
        took.retain(|_, (parts, _)| !parts.contains(&part));
    }
}

/// Lets the part of a joint go on as an animation was moving it: gives `Part1` the
/// speed and the turning speed it had over `Part0`, on top of `Part0`'s own, from the
/// poses of an animation at two times `span` seconds apart. For a joint that has just
/// been turned off, which need not be in the tree. Another instance is left alone.
pub fn set_free(
    model: &mut DataModel,
    id: InstanceId,
    now: &BTreeMap<Rc<str>, JointPose>,
    next: &BTreeMap<Rc<str>, JointPose>,
    span: f64,
) {
    let Some(joint) = joined(model, id) else {
        return;
    };
    let name = model.name(joint.part1).unwrap_or_default();
    let base = place(model, joint.part0);
    let at = |pose: &BTreeMap<Rc<str>, JointPose>| {
        let transform = pose.get(&name).map_or(CFrame::IDENTITY, |p| p.to_cframe());
        base * joint.c0 * transform * joint.c1.inverse()
    };
    let (from, to) = (at(now), at(next));
    let read = |name: &str| {
        model
            .read(joint.part0)
            .finite_vector(name)
            .unwrap_or([0.0; 3])
    };
    let (carried, turning) = (
        read("AssemblyLinearVelocity"),
        read("AssemblyAngularVelocity"),
    );

    // The turn from one pose to the other, as an axis whose length is the angle.
    let [x, y, z, w] = (to * from.inverse()).to_quaternion();
    let side = if w < 0.0 { -1.0 } else { 1.0 };
    let half = (x * x + y * y + z * z).sqrt();
    let rate = if half > 1e-9 {
        side * 2.0 * half.atan2(w.abs()) / half / span
    } else {
        0.0
    };
    let turned = vector::add(turning, [x, y, z].map(|n| (n * rate) as f32));
    let moved = vector::scale(vector::sub(to.position, from.position), (1.0 / span) as f32);
    let arm = vector::sub(from.position, base.position);
    let swung = vector::add(carried, vector::cross(turning, arm));
    for (name, velocity) in [
        ("AssemblyLinearVelocity", vector::add(swung, moved)),
        ("AssemblyAngularVelocity", turned),
    ] {
        // Fails only for a part already gone, which needs nothing more.
        let _ = model.set_quietly(joint.part1, name, Value::Vector3(velocity));
    }
}

/// What an animation has to move under one rig, and what the last step moved there.
#[derive(Clone, Debug, Default)]
pub struct Posed {
    /// In order, to be looked through.
    joints: Vec<InstanceId>,
    numbers: BTreeSet<Rc<str>>,
    /// What there is to pose, unless it is to be looked for anew each time.
    found: Option<Found>,
}

impl Posed {
    /// The joints the last step posed.
    pub fn joints(&self) -> &[InstanceId] {
        &self.joints
    }
}

/// What an animation can move under an instance, for as long as the instance's
/// [`below_revision`](DataModel::below_revision) stays the same.
#[derive(Clone, Debug)]
struct Found {
    under: InstanceId,
    below: u64,
    faces: Vec<InstanceId>,
    /// Each with the name an animation knows it by, in the order of the names, as those
    /// of a pose are.
    joints: Vec<(InstanceId, Rc<str>)>,
}

impl Found {
    /// Looks for it. The second is whether all of it is known by what is under the
    /// instance itself: one named by a part elsewhere may be renamed unseen.
    fn read(model: &DataModel, under: InstanceId, below: u64) -> (Found, bool) {
        let mut found = Found {
            under,
            below,
            faces: Vec::new(),
            joints: Vec::new(),
        };
        let mut whole = true;
        for id in model.descendants(under).unwrap_or_default() {
            if model.class_name(id).is_ok_and(|class| &*class == FACE) {
                found.faces.push(id);
            } else if let Some((moved, name)) = moved_by(model, id) {
                whole &= moved == under || model.is_descendant_of(moved, under) == Ok(true);
                found.joints.push((id, name));
            }
        }
        found.joints.sort_by(|a, b| a.1.cmp(&b.1));
        (found, whole)
    }
}

/// What an animation moves with an instance, and the name it knows it by, if it is one
/// that animations move: a joint goes by the part it moves, and a `Bone` by its own name.
fn moved_by(model: &DataModel, id: InstanceId) -> Option<(InstanceId, Rc<str>)> {
    let class = model.class_name(id).ok()?;
    let moved = match &*class {
        JOINT_CLASS => {
            let (_, moved) = joined_parts(model, id)?;
            model.read(id).flag("Enabled", true).then_some(moved)?
        }
        "Bone" => id,
        "AnimationConstraint" => {
            let seat = model.read(id).instance_of("Attachment1", "Attachment")?;
            model.parent(seat).ok()??
        }
        _ => return None,
    };
    Some((moved, model.name(moved).ok()?))
}

fn transform_of(model: &DataModel, id: InstanceId) -> CFrame {
    let transform = model.place(id, "Transform");
    transform.unwrap_or(CFrame::IDENTITY)
}

/// The name an animation knows an instance by, if it is one that animations move, with
/// its `Transform`.
pub(crate) fn posable(model: &DataModel, id: InstanceId) -> Option<(Rc<str>, CFrame)> {
    let (_, name) = moved_by(model, id)?;
    Some((name, transform_of(model, id)))
}

/// Gives each joint, `AnimationConstraint` and `Bone` under `ancestor` the pose an
/// animation has for it, as its `Transform`, and each `FaceControls` its numbers,
/// without events. A joint is matched by the `Name` of the part it moves, and a bone by
/// its own.
///
/// What the pose does not name is left as it is, for a script to pose, but for what the
/// last call posed: that is put back to rest.
pub fn apply_pose(
    model: &mut DataModel,
    ancestor: InstanceId,
    pose: &BTreeMap<Rc<str>, JointPose>,
    numbers: &BTreeMap<Rc<str>, f64>,
    last: &mut Posed,
) {
    if pose.is_empty() && numbers.is_empty() && last.joints.is_empty() && last.numbers.is_empty() {
        return;
    }
    let Ok(below) = model.below_revision(ancestor) else {
        return;
    };
    let kept = last.found.take();
    let kept = kept.filter(|found| found.under == ancestor && found.below == below);
    let (found, whole) = kept.map_or_else(
        || Found::read(model, ancestor, below),
        |found| (found, true),
    );
    for id in &found.faces {
        let gone = last
            .numbers
            .iter()
            .filter(|name| !numbers.contains_key(*name));
        let rest = gone.map(|name| (name, 0.0));
        for (name, number) in numbers.iter().map(|(name, n)| (name, *n)).chain(rest) {
            // Fails only for a control faces do not have, which moves nothing.
            let _ = model.set_quietly(*id, name, Value::Number(number));
        }
    }
    let mut joints = Vec::with_capacity(found.joints.len());
    // Both are in the order of the names, so one goes along with the other.
    let mut poses = pose.iter().peekable();
    for (id, name) in &found.joints {
        while poses.next_if(|(posed, _)| *posed < name).is_some() {}
        let posed = poses.peek().filter(|(posed, _)| *posed == name);
        let transform = match posed {
            Some((_, pose)) => {
                joints.push(*id);
                pose.to_cframe()
            }
            None if last.joints.binary_search(id).is_ok() => CFrame::IDENTITY,
            None => continue,
        };
        if transform != transform_of(model, *id) {
            // Fails only for a joint already gone, which needs nothing more.
            let _ = model.place_quietly(*id, "Transform", transform);
        }
    }
    joints.sort_unstable();
    *last = Posed {
        joints,
        numbers: numbers.keys().cloned().collect(),
        found: whole.then_some(found),
    };
}
