//! The welds of a tree, kept from step to step: what changed is read again, and not every
//! weld there is.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, Follower, InstanceId, TreeChange};

use crate::assembly::Weld;

/// The classes that hold one part to another as one.
const CLASSES: [&str; 10] = [
    "WeldConstraint",
    "Weld",
    "Snap",
    "ManualWeld",
    "Glue",
    "ManualGlue",
    "Motor",
    "Motor6D",
    "RigidConstraint",
    "AnimationConstraint",
];

/// The property of a `WeldConstraint`, of no concern to scripts, that says where it
/// holds its second part from its first. The side that simulates writes it, for one
/// that follows: there the parts of a character are not where they were when it took
/// hold.
pub(crate) const HELD_AT: &str = "CFrame0";

/// Reads the welds of a tree. A `WeldConstraint` holds its parts as they were when it
/// took hold, which is kept here for as long as it holds.
#[derive(Debug, Default)]
pub(crate) struct Welds {
    follower: Option<Follower>,
    all: BTreeMap<InstanceId, Weld>,
    /// Whether another side's simulation was followed when they were read.
    follows: bool,
    /// Whether any is between attachments, whose places it goes by.
    seated: bool,
    /// The parts they hold.
    parts: BTreeSet<InstanceId>,
    /// Each `WeldConstraint` that took hold since this was last emptied, with the
    /// offset it holds.
    pub(crate) took: Vec<(InstanceId, CFrame)>,
}

/// What became of the welds since they were last looked at.
#[derive(Debug, PartialEq)]
pub(crate) enum Changed {
    /// These hold the same parts elsewhere.
    Turned(Vec<Weld>),
    /// Some came, went or hold other parts.
    Anew,
}

fn two_parts(model: &DataModel, id: InstanceId) -> Option<[InstanceId; 2]> {
    let part = |name: &str| model.read(id).instance_of(name, "BasePart");
    let parts = [part("Part0")?, part("Part1")?];
    (parts[0] != parts[1]).then_some(parts)
}

fn cframe(model: &DataModel, id: InstanceId, name: &str) -> CFrame {
    model.read(id).cframe(name).unwrap_or(CFrame::IDENTITY)
}

fn is_weld(model: &DataModel, id: InstanceId) -> bool {
    model
        .class_name(id)
        .is_ok_and(|class| CLASSES.contains(&&*class))
}

fn is_seat(model: &DataModel, id: InstanceId) -> bool {
    let class = model.class_name(id);
    class.is_ok_and(|class| &*class == constraint::ATTACHMENT || &*class == "Bone")
}

impl Welds {
    /// The enabled welds under `Workspace`.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Weld> {
        self.all.values()
    }

    /// Whether a weld holds the part.
    pub(crate) fn holds(&self, part: InstanceId) -> bool {
        self.parts.contains(&part)
    }

    /// The parts welds hold.
    pub(crate) fn parts(&self) -> &BTreeSet<InstanceId> {
        &self.parts
    }

    /// Whether where the weld took hold has been written to the tree.
    fn told(&self, id: InstanceId) -> bool {
        self.took.iter().all(|(weld, _)| *weld != id)
    }

    /// Brings the welds up to date with the tree. One that `follows` another side's
    /// simulation holds a `WeldConstraint`'s parts where that side said. One that holds a
    /// part of `reseated`, which was moved in its body, takes hold anew.
    pub(crate) fn refresh(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        follows: bool,
        reseated: &BTreeSet<InstanceId>,
    ) -> Changed {
        let changes = match self.follower {
            Some(follower) if !model.has_changes_for(follower) => Some(Vec::new()),
            Some(follower) => model.changes_for(follower),
            None => {
                self.follower = Some(model.follow());
                None
            }
        };
        let same_side = std::mem::replace(&mut self.follows, follows) == follows;
        let dirty = changes
            .filter(|_| same_side)
            .and_then(|changes| self.dirty(model, changes));
        let Some(mut dirty) = dirty else {
            return self.read_all(model, workspace, reseated);
        };
        if !reseated.is_empty() {
            let moved = |weld: &Weld| weld.parts.iter().any(|part| reseated.contains(part));
            dirty.extend(self.all.iter().filter(|(_, w)| moved(w)).map(|(id, _)| *id));
        }
        let mut turned = Vec::new();
        let mut anew = false;
        for id in dirty {
            let inside = model.is_descendant_of(id, workspace) == Ok(true);
            let now = if inside {
                self.read(model, id, reseated)
            } else {
                None
            };
            let last = self.all.get(&id).copied();
            if last == now {
                continue;
            }
            match now {
                Some(now) => {
                    self.all.insert(id, now);
                    if last.is_some_and(|last| last.parts == now.parts) {
                        turned.push(now);
                    } else {
                        anew = true;
                    }
                }
                None => {
                    self.all.remove(&id);
                    anew = true;
                }
            }
        }
        if anew {
            self.note_parts(model);
            return Changed::Anew;
        }
        Changed::Turned(turned)
    }

    /// The welds that changes may be of, or none if all are to be read again.
    fn dirty(&self, model: &DataModel, changes: Vec<TreeChange>) -> Option<BTreeSet<InstanceId>> {
        let mut dirty = BTreeSet::new();
        for change in changes {
            match change {
                TreeChange::Property { id, .. } => {
                    if is_weld(model, id) {
                        dirty.insert(id);
                    } else if self.seated && is_seat(model, id) {
                        return None;
                    }
                }
                TreeChange::Parent { id, .. } => {
                    if self.seated || self.parts.contains(&id) && !model.contains(id) {
                        return None;
                    }
                    if self.all.contains_key(&id) || is_weld(model, id) {
                        dirty.insert(id);
                    }
                    let below = model.descendants(id).unwrap_or_default();
                    dirty.extend(below.into_iter().filter(|id| is_weld(model, *id)));
                }
            }
        }
        Some(dirty)
    }

    fn read_all(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        reseated: &BTreeSet<InstanceId>,
    ) -> Changed {
        let mut all = BTreeMap::new();
        for id in CLASSES
            .iter()
            .flat_map(|class| model.instances_of(class))
            .filter(|id| model.is_descendant_of(*id, workspace) == Ok(true))
        {
            if let Some(weld) = self.read(model, id, reseated) {
                all.insert(id, weld);
            }
        }
        self.all = all;
        self.note_parts(model);
        Changed::Anew
    }

    fn note_parts(&mut self, model: &DataModel) {
        self.parts = self.all.values().flat_map(|weld| weld.parts).collect();
        // One whose attachment is in no part yet is waited for too.
        self.seated = ["RigidConstraint", "AnimationConstraint"]
            .iter()
            .any(|class| model.instances_of(class).next().is_some());
    }

    /// What an instance under `Workspace` holds, if it is a weld that works.
    fn read(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        reseated: &BTreeSet<InstanceId>,
    ) -> Option<Weld> {
        let class = model.class_name(id).ok()?;
        let kind = &*class;
        if !model.read(id).flag("Enabled", true) {
            return None;
        }
        // What holds a character in a seat holds the character, not the seat.
        let named = |name: &str| model.name(id).is_ok_and(|own| *own == *name);
        if kind == "Weld" && named(placewright_core::humanoid::SEAT_WELD) {
            return None;
        }
        match kind {
            "WeldConstraint" => {
                let parts = two_parts(model, id)?;
                // What the tree says is followed on the simulating side too once it
                // holds the weld: scaling a model scales where its welds hold.
                let last = self.all.get(&id).filter(|weld| {
                    weld.parts == parts && !parts.iter().any(|part| reseated.contains(part))
                });
                let told = (self.follows || last.is_some() && self.told(id))
                    .then(|| model.read(id).cframe(HELD_AT))
                    .flatten();
                let offset = told.or(last.map(|last| last.offset)).unwrap_or_else(|| {
                    let offset = cframe(model, parts[0], "CFrame")
                        .inverse()
                        .times(&cframe(model, parts[1], "CFrame"));
                    if !self.follows {
                        self.took.push((id, offset));
                    }
                    offset
                });
                Some(Weld {
                    parts,
                    offset,
                    motor: false,
                })
            }
            "RigidConstraint" | "AnimationConstraint" => {
                let animated = kind == "AnimationConstraint";
                if animated && !model.read(id).flag("IsKinematic", false) {
                    return None;
                }
                let seats = constraint::attachments(model, id)
                    .map(|both| both.map(|one| constraint::seat(model, one)));
                let Some([Some((Some(one), first)), Some((Some(two), second))]) = seats else {
                    return None;
                };
                if one == two {
                    return None;
                }
                let first = if animated {
                    first.times(&cframe(model, id, "Transform"))
                } else {
                    first
                };
                Some(Weld {
                    parts: [one, two],
                    offset: first.times(&second.inverse()),
                    motor: false,
                })
            }
            _ => {
                let parts = two_parts(model, id)?;
                let turned = match kind {
                    "Motor6D" => cframe(model, id, "Transform"),
                    "Motor" => crate::movers::turned(model, id),
                    _ => CFrame::IDENTITY,
                };
                let first = cframe(model, id, "C0").times(&turned);
                Some(Weld {
                    parts,
                    offset: first.times(&cframe(model, id, "C1").inverse()),
                    motor: kind == "Motor6D",
                })
            }
        }
    }
}
