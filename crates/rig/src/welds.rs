//! Welds in a `WorldModel` outside `Workspace`, where no physics holds what is welded: a
//! part goes with what it is welded to, as a character's eyes do with the head that an
//! animation moves.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, InstanceId};

use crate::joints::{place, Joint};

/// The welds that hold their second part where their own properties say.
const BY_FRAMES: [&str; 6] = ["Weld", "Snap", "ManualWeld", "Glue", "ManualGlue", "Motor"];

/// The weld that holds its parts as they were when it took hold.
const AS_THEY_WERE: &str = "WeldConstraint";

const BY_ATTACHMENTS: [&str; 2] = ["RigidConstraint", "AnimationConstraint"];

/// Every weld that is `under` something.
pub(crate) fn welds_where(
    model: &DataModel,
    under: impl Fn(&InstanceId) -> bool,
) -> Vec<InstanceId> {
    let classes = BY_FRAMES.iter().chain(&BY_ATTACHMENTS);
    classes
        .chain([&AS_THEY_WERE])
        .flat_map(|class| model.instances_of(class))
        .filter(under)
        .collect()
}

/// Two parts held as one, and where the second is seen from the first.
type Weld = ([InstanceId; 2], CFrame);

/// Where each `WeldConstraint` holds its parts.
pub(crate) type Took = BTreeMap<InstanceId, Weld>;

/// What a weld holds, if it is on and between two parts.
fn weld(model: &DataModel, id: InstanceId, took: &mut Took) -> Option<Weld> {
    let read = model.read(id);
    if !read.flag("Enabled", true) {
        return None;
    }
    let frame = |name: &str| read.cframe(name).unwrap_or(CFrame::IDENTITY);
    if BY_ATTACHMENTS.iter().any(|class| read.is(class)) {
        let is_animated = read.is("AnimationConstraint");
        if is_animated && !read.flag("IsKinematic", false) {
            return None;
        }
        let seats = constraint::attachments(model, id)?.map(|one| constraint::seat(model, one));
        let [Some((Some(one), first)), Some((Some(two), second))] = seats else {
            return None;
        };
        let turned = if is_animated {
            first * frame("Transform")
        } else {
            first
        };
        return (one != two).then(|| ([one, two], turned * second.inverse()));
    }
    let part = |name: &str| read.instance_of(name, "BasePart");
    let parts = [part("Part0")?, part("Part1")?];
    if parts[0] == parts[1] {
        return None;
    }
    if !read.is(AS_THEY_WERE) {
        return Some((parts, frame("C0") * frame("C1").inverse()));
    }
    let held = took.get(&id).filter(|(of, _)| *of == parts).copied();
    let held = held.unwrap_or_else(|| {
        let [one, two] = parts.map(|part| place(model, part));
        (parts, one.kept_rigid().inverse() * two)
    });
    took.insert(id, held);
    Some(held)
}

/// Places the parts that `joints` and `welds` hold in one world, and returns how many it
/// moved. Parts welded together go as one: with the one of them a joint moves, else with an
/// anchored one, else with the first that something hangs from. A weld moves no anchored part.
pub(crate) fn place_welded(
    model: &mut DataModel,
    joints: &[Joint],
    welds: &[InstanceId],
    took: &mut Took,
) -> usize {
    let welds: Vec<Weld> = welds
        .iter()
        .filter_map(|id| weld(model, *id, took))
        .collect();
    let mut beside: BTreeMap<InstanceId, Vec<(InstanceId, CFrame)>> = BTreeMap::new();
    for ([one, two], offset) in &welds {
        beside.entry(*one).or_default().push((*two, *offset));
        let back = offset.kept_rigid().inverse();
        beside.entry(*two).or_default().push((*one, back));
    }
    let mut hanging: BTreeMap<InstanceId, Vec<(InstanceId, CFrame)>> = BTreeMap::new();
    for joint in joints {
        let offset = joint.c0 * joint.transform * joint.c1.inverse();
        let of = hanging.entry(joint.part0).or_default();
        of.push((joint.part1, offset));
    }

    let held: BTreeSet<InstanceId> = joints.iter().map(|joint| joint.part1).collect();
    let mut met: BTreeSet<InstanceId> = BTreeSet::new();
    let mut todo: Vec<(InstanceId, CFrame)> = Vec::new();
    let firsts = hanging.keys().copied();
    for first in firsts.chain(welds.iter().map(|(parts, _)| parts[0])) {
        if !met.insert(first) {
            continue;
        }
        let mut body = vec![first];
        let mut at = 0;
        while let Some(part) = body.get(at) {
            let next = beside.get(part).into_iter().flatten();
            let new: Vec<InstanceId> = next.map(|(part, _)| *part).collect();
            body.extend(new.into_iter().filter(|part| met.insert(*part)));
            at += 1;
        }
        if body.iter().any(|part| held.contains(part)) {
            continue;
        }
        let anchored = |part: &&InstanceId| model.read(**part).flag("Anchored", false);
        let root = *body.iter().find(anchored).unwrap_or(&first);
        todo.push((root, place(model, root)));
    }

    let mut placed: BTreeSet<InstanceId> = todo.iter().map(|(root, _)| *root).collect();
    let mut moved = 0;
    while let Some((parent, at)) = todo.pop() {
        let by_joint = hanging.get(&parent).into_iter().flatten();
        let by_weld = beside.get(&parent).into_iter().flatten();
        let all = by_joint
            .map(|held| (held, false))
            .chain(by_weld.map(|held| (held, true)));
        for ((part, offset), is_weld) in all {
            if !placed.insert(*part) {
                continue;
            }
            let now = place(model, *part);
            let stays = is_weld && model.read(*part).flag("Anchored", false);
            let to = if stays { now } else { at * *offset };
            if now != to {
                let set = model.place_quietly(*part, "CFrame", to);
                moved += usize::from(set.is_ok());
            }
            todo.push((*part, to));
        }
    }
    moved
}
