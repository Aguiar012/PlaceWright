//! Every part under `Workspace` as a solid, where the tree has it at this moment, in
//! a tree of boxes that finds the ones near a place.
//!
//! The simulation's own world knows only what it simulates, as the last step left
//! it. A script's query is of the parts as they are now, the limbs of characters and
//! the parts that collide with nothing among them, on a client as on a server; so is
//! what touches what. Both ask here. What changes in the tree is followed by its
//! journal, so keeping up costs by what changed and not by how many parts there are.

pub(crate) mod boxes;
pub(crate) mod describe;
mod faces;
pub(crate) mod joints;
mod made;
pub(crate) mod query;
pub(crate) mod touch;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::collision::{self, CollisionGroups};
use placewright_core::value::CFrame;
use placewright_core::{material, DataModel, Follower, InstanceId, TreeChange};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::shape::SharedShape;
use rapier3d::prelude::MassProperties;
use rustc_hash::FxHashMap;

use crate::assembly::Part;
use crate::rapier::pose;
use crate::shape::{self, CutMesh, Fit, HullId, Hulls};
use crate::sync::{ANGULAR_VELOCITY, LINEAR_VELOCITY};
use crate::world::{Form, Motion};
use boxes::Boxes;
pub(crate) use describe::{of_variant, surface_of};
use joints::Joints;
pub(crate) use query::Sieve;

/// The class every part derives from.
pub(crate) const PART_CLASS: &str = "BasePart";

/// The voxel terrain: a part that is no solid here.
pub(crate) const TERRAIN_CLASS: &str = "Terrain";

/// What a simulation writes of a part at every step, other than where it is.
const VELOCITIES: [&str; 2] = [LINEAR_VELOCITY, ANGULAR_VELOCITY];

/// One part.
pub(crate) struct Solid {
    pub(crate) id: InstanceId,
    pub(crate) part: Part,
    pub(crate) shape: SharedShape,
    /// What a part made from a mesh weighs at a density of 1.
    pub(crate) bulk: Option<MassProperties>,
    /// How the shape is turned in the part.
    pub(crate) turned: Pose,
    /// Where the shape is.
    pub(crate) at: Pose,
}

impl Solid {
    fn new(id: InstanceId, part: Part, hulls: &Hulls) -> Solid {
        let desc = &part.desc;
        let made_of = desc.hulls.map(|id| (hulls, id));
        let (shape, turned) = shape::solid(desc.shape, desc.size, made_of);
        let bulk = hulls.mass(desc, 1.0);
        let at = pose(&part.desc.cframe) * turned;
        Solid {
            id,
            part,
            shape,
            bulk,
            turned,
            at,
        }
    }

    /// The solid, to ask a world about.
    pub(crate) fn form(&self) -> Form {
        Form {
            shape: self.shape.clone(),
            at: self.at,
        }
    }

    fn place(&mut self, cframe: CFrame) {
        self.part.desc.cframe = cframe;
        self.at = pose(&cframe) * self.turned;
    }

    fn bounds(&self) -> Option<Aabb> {
        let bounds = self.shape.compute_aabb(&self.at);
        (bounds.mins.is_finite() && bounds.maxs.is_finite()).then_some(bounds)
    }

    /// The box round the part, by its `Size`.
    pub(crate) fn box_half(&self) -> Vector {
        let [x, y, z] = self.part.desc.size.map(shape::half);
        Vector::new(x, y, z)
    }
}

/// What a part made from a mesh waits for or was given.
#[derive(Clone, Copy, Debug)]
enum Mesh {
    Wanted,
    Told(Option<HullId>),
}

/// The parts of one world of a tree: those under `Workspace` or a `WorldModel`, and not
/// under another `WorldModel` below it.
#[derive(Default)]
pub(crate) struct Solids {
    follower: Option<Follower>,
    /// The `WorldModel` whose parts these are; none for those of `Workspace`.
    own: Option<InstanceId>,
    /// What the parts are under, while it is there.
    workspace: Option<InstanceId>,
    slots: Vec<Option<Solid>>,
    free: Vec<u32>,
    by_id: FxHashMap<InstanceId, u32>,
    boxes: Boxes,
    hulls: Rc<Hulls>,
    meshes: BTreeMap<(Rc<str>, shape::Fit), Mesh>,
    /// The parts that were read while the mesh of a content name was wanted.
    waiting: BTreeMap<Rc<str>, BTreeSet<InstanceId>>,
    /// How many meshes were given so far.
    pub(crate) given: u64,
    /// How often the running game had let go of what it made, when this last looked.
    drops: u64,
    pub(crate) groups: CollisionGroups,
    joints: Joints,
    /// Whether all of the joints are to be read, and not those alone that changed.
    joints_unread: bool,
    /// How often what `MaterialService` says of materials may have changed.
    pub(crate) material_changes: u64,
    /// The older motors that may have further to turn.
    pub(crate) turning: BTreeSet<InstanceId>,
    /// The parts that moved, came or changed since this was last taken, if anyone
    /// asks.
    moved: Option<BTreeSet<InstanceId>>,
    /// The parts of `Workspace` something was written to, or that came or went, since the
    /// simulation last took them.
    fresh: Fresh,
}

/// How many joints may have changed before they are read with nothing asking.
const MOST_UNREAD: usize = 1024;

/// What the simulation has to look at again.
#[derive(Debug, Default)]
pub(crate) struct Fresh {
    pub(crate) parts: BTreeSet<InstanceId>,
    /// Those of them that came, went, or may now stand for another part of their assembly.
    pub(crate) remade: BTreeSet<InstanceId>,
}

impl std::fmt::Debug for Solids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Solids")
            .field("parts", &self.by_id.len())
            .finish_non_exhaustive()
    }
}

/// What changed of one instance.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Changed {
    Place,
    Settings,
    Parent,
}

impl Solids {
    /// Those of a `WorldModel`.
    pub(crate) fn of_model(model: InstanceId) -> Solids {
        Solids {
            own: Some(model),
            ..Solids::default()
        }
    }

    /// Lets go of its hold on the tree's changes.
    pub(crate) fn leave(&mut self, model: &DataModel) {
        if let Some(follower) = self.follower.take() {
            model.unfollow(follower);
        }
    }

    pub(crate) fn hulls(&self) -> &Rc<Hulls> {
        &self.hulls
    }

    pub(crate) fn get(&self, id: InstanceId) -> Option<&Solid> {
        let slot = *self.by_id.get(&id)?;
        self.slots.get(slot as usize)?.as_ref()
    }

    pub(crate) fn part(&self, id: InstanceId) -> Option<&Part> {
        self.get(id).map(|solid| &solid.part)
    }

    /// Brings the parts up to date with the tree.
    pub(crate) fn refresh(&mut self, model: &DataModel) {
        self.follow(model);
        self.drop_gone(model);
    }

    fn follow(&mut self, model: &DataModel) {
        let place = model.service("Workspace");
        let workspace = match self.own {
            Some(own) => model.contains(own).then_some(own),
            None => place,
        };
        let changes = match self.follower {
            Some(follower) if workspace == self.workspace => {
                if !model.has_changes_for(follower) {
                    return;
                }
                model.changes_for(follower)
            }
            Some(follower) => {
                model.changes_for(follower);
                None
            }
            None => {
                self.follower = Some(model.follow());
                None
            }
        };
        self.workspace = workspace;
        let Some(changes) = changes else {
            self.read_all(model);
            return;
        };
        let mut changed: Vec<(InstanceId, Changed)> = Vec::new();
        for change in changes {
            let (id, what) = match change {
                TreeChange::Parent { id, .. } => (id, Changed::Parent),
                TreeChange::Property { id, property } => {
                    // Most of what changes at a step is where something is, or how a joint
                    // or a bone is posed, which says nothing of a part.
                    match &*property {
                        "CFrame" if self.by_id.contains_key(&id) => {
                            changed.push((id, Changed::Place));
                            continue;
                        }
                        "CFrame" | "Transform" | "TimePosition" => continue,
                        _ => {}
                    }
                    let of_groups = [collision::PROPERTY, SHARES_GROUPS].contains(&&*property);
                    if of_groups && (Some(id) == place || Some(id) == workspace) {
                        self.regroup(model);
                        continue;
                    }
                    if VELOCITIES.contains(&&*property)
                        && self.part(id).is_none_or(|part| {
                            part.desc.motion == Motion::Dynamic && part.belt == [[0.0; 3]; 2]
                        })
                    {
                        self.wrote(id);
                        continue;
                    }
                    if ["DesiredAngle", "MaxVelocity"].contains(&&*property) {
                        self.may_turn(id);
                        continue;
                    }
                    self.joints.changed(model, id, Some(&property));
                    (id, Changed::Settings)
                }
            };
            changed.push((id, what));
        }
        // Of each, the change that asks for the most.
        changed.sort_unstable_by_key(|(id, what)| (*id, Reverse(*what)));
        changed.dedup_by_key(|(id, _)| *id);
        let mut materials = false;
        for (id, what) in changed {
            match what {
                Changed::Place => {
                    if let Some(slot) = self.by_id.get(&id).copied() {
                        // One put back where it was had been moved in between.
                        self.wrote(id);
                        if let Some(cframe) = model.read(id).cframe("CFrame") {
                            self.place(slot, cframe);
                        }
                    }
                }
                Changed::Settings => {
                    if self.by_id.contains_key(&id) {
                        self.read(model, id);
                    } else {
                        materials |= decides_materials(model, id);
                    }
                }
                Changed::Parent => {
                    materials |= decides_materials(model, id);
                    self.moved_in_tree(model, id);
                }
            }
        }
        if materials {
            self.material_changes += 1;
            self.read_again(model, |part| part.varied);
        }
        // Where nothing asks what is joined, what came and went is not noted for ever.
        if self.joints.unread() > MOST_UNREAD {
            self.joints(model);
        }
    }

    /// Has the simulation look at an older motor, which it does for those of `Workspace`.
    fn may_turn(&mut self, id: InstanceId) {
        if self.own.is_none() {
            self.turning.insert(id);
        }
    }

    fn moved_in_tree(&mut self, model: &DataModel, id: InstanceId) {
        if !model.contains(id) {
            self.remove(id);
            self.joints.changed(model, id, None);
            return;
        }
        let inside = self
            .workspace
            .is_some_and(|workspace| world_of(model, id) == Some(workspace));
        let below = if inside {
            in_world(model, id)
        } else {
            model.descendants(id).unwrap_or_default()
        };
        for each in std::iter::once(id).chain(below) {
            self.joints.changed(model, each, None);
            if model.is_a(each, "Motor") == Ok(true) {
                self.may_turn(each);
            }
            if inside {
                // What moved may have been set as well, which was dropped for this.
                if each == id || !self.by_id.contains_key(&each) {
                    self.read(model, each);
                }
            } else {
                self.remove(each);
            }
        }
    }

    fn read_all(&mut self, model: &DataModel) {
        for solid in std::mem::take(&mut self.slots).into_iter().flatten() {
            self.note(solid.id);
            self.fresh.remade.insert(solid.id);
        }
        self.free.clear();
        self.by_id.clear();
        self.boxes = Boxes::default();
        self.joints_unread = true;
        self.groups = self.groups_of(model);
        let Some(workspace) = self.workspace else {
            return;
        };
        for id in in_world(model, workspace) {
            self.read(model, id);
        }
        // Only those of `Workspace` are turned.
        for class in ["Motor", "Motor6D"]
            .into_iter()
            .filter(|_| self.own.is_none())
        {
            self.turning.extend(model.instances_of(class));
        }
    }

    /// The groups of the place changed: each part's number is found anew.
    fn regroup(&mut self, model: &DataModel) {
        self.groups = self.groups_of(model);
        self.read_again(model, |part| part.grouped);
    }

    /// The groups of the world: a `WorldModel` has its own unless it shares the place's.
    fn groups_of(&self, model: &DataModel) -> CollisionGroups {
        match self
            .own
            .filter(|own| !model.read(*own).flag(SHARES_GROUPS, false))
        {
            Some(own) => CollisionGroups::of(model, own),
            None => CollisionGroups::of_workspace(model),
        }
    }

    fn read_again(&mut self, model: &DataModel, which: impl Fn(&Part) -> bool) {
        let again: Vec<InstanceId> = self
            .slots
            .iter()
            .flatten()
            .filter(|solid| which(&solid.part))
            .map(|solid| solid.id)
            .collect();
        for id in again {
            self.read(model, id);
        }
    }

    /// A part that is not under `Workspace`, as it would be there.
    pub(crate) fn outside(&mut self, model: &DataModel, id: InstanceId) -> Option<Solid> {
        let part = self.describe(model, id)?;
        Some(Solid::new(id, part, &self.hulls))
    }

    /// Reads one part whole.
    fn read(&mut self, model: &DataModel, id: InstanceId) {
        let Some(part) = self.describe(model, id) else {
            self.remove(id);
            return;
        };
        if self.own.is_none() && self.part(id).is_none_or(|last| last.rank() != part.rank()) {
            self.fresh.remade.insert(id);
        }
        let solid = Solid::new(id, part, &self.hulls);
        let bounds = solid.bounds();
        let slot = match self.by_id.get(&id) {
            Some(slot) => *slot,
            None => {
                let slot = self.free.pop().unwrap_or(self.slots.len() as u32);
                if slot as usize == self.slots.len() {
                    self.slots.push(None);
                }
                self.by_id.insert(id, slot);
                slot
            }
        };
        self.slots[slot as usize] = Some(solid);
        self.bound(slot, bounds);
        self.note(id);
    }

    fn place(&mut self, slot: u32, cframe: CFrame) {
        let Some(Some(solid)) = self.slots.get_mut(slot as usize) else {
            return;
        };
        if solid.part.desc.cframe == cframe {
            return;
        }
        solid.place(cframe);
        let (id, bounds) = (solid.id, solid.bounds());
        self.bound(slot, bounds);
        self.note(id);
    }

    fn bound(&mut self, slot: u32, bounds: Option<Aabb>) {
        match bounds {
            Some(bounds) => self.boxes.put(slot, bounds),
            // Nowhere that can be found.
            None => self.boxes.remove(slot),
        }
    }

    fn wrote(&mut self, id: InstanceId) {
        if self.own.is_none() && self.by_id.contains_key(&id) {
            self.fresh.parts.insert(id);
        }
    }

    fn note(&mut self, id: InstanceId) {
        if self.own.is_none() {
            self.fresh.parts.insert(id);
        }
        if let Some(moved) = &mut self.moved {
            moved.insert(id);
        }
    }

    fn remove(&mut self, id: InstanceId) -> bool {
        let Some(slot) = self.by_id.remove(&id) else {
            return false;
        };
        self.boxes.remove(slot);
        for parts in self.waiting.values_mut() {
            parts.remove(&id);
        }
        self.slots[slot as usize] = None;
        self.free.push(slot);
        self.note(id);
        if self.own.is_none() {
            self.fresh.remade.insert(id);
        }
        true
    }

    /// The parts that moved, came, changed or went since this was last asked. The
    /// first time, all of them.
    pub(crate) fn take_moved(&mut self) -> BTreeSet<InstanceId> {
        let all = || self.by_id.keys().copied().collect();
        self.moved.replace(BTreeSet::new()).unwrap_or_else(all)
    }

    /// What the simulation has to look at again since it last asked.
    pub(crate) fn take_fresh(&mut self) -> Fresh {
        std::mem::take(&mut self.fresh)
    }

    /// Every part there is.
    pub(crate) fn ids(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.by_id.keys().copied()
    }

    /// Keeps no more of what moved, until it is asked for again.
    pub(crate) fn forget_moved(&mut self) {
        self.moved = None;
    }

    /// The joints between the parts, as they are now.
    pub(crate) fn joints(&mut self, model: &DataModel) -> &Joints {
        if std::mem::take(&mut self.joints_unread) {
            self.joints.read_all(model, self.workspace);
        } else {
            self.joints.read(model, self.workspace);
        }
        &self.joints
    }

    /// Has the trees of [`held`](Self::held) made anew.
    pub(crate) fn forget_trees(&mut self) {
        self.joints.forget_trees();
    }

    // ----- Meshes -----

    /// The meshes parts are to collide as that nobody has given yet.
    pub(crate) fn wanted_meshes(&self) -> BTreeSet<Rc<str>> {
        let wanted = self.meshes.iter();
        wanted
            .filter(|(_, mesh)| matches!(mesh, Mesh::Wanted))
            .map(|((content, _), _)| Rc::clone(content))
            .collect()
    }

    /// How closely parts are to collide as a mesh that nobody has given yet.
    pub(crate) fn wanted_fits(&self, content: &str) -> impl Iterator<Item = Fit> + '_ {
        let content = content.to_owned();
        let wanted = self.meshes.iter();
        wanted
            .filter(move |((name, _), mesh)| **name == *content && matches!(mesh, Mesh::Wanted))
            .map(|((_, fit), _)| *fit)
    }

    /// Gives the hulls of the mesh of a content name, or none for one that cannot be had:
    /// parts made from it are their boxes. A fit that is wanted and not among them goes on
    /// being wanted.
    pub(crate) fn give_hulls(
        &mut self,
        model: &DataModel,
        content: &str,
        cuts: Option<&[(Fit, CutMesh)]>,
    ) {
        self.given += 1;
        for ((name, fit), kept) in &mut self.meshes {
            if &**name != content || !matches!(kept, Mesh::Wanted) {
                continue;
            }
            let Some(cuts) = cuts else {
                *kept = Mesh::Told(None);
                continue;
            };
            if let Some((_, cut)) = cuts.iter().find(|(cut_as, _)| cut_as == fit) {
                *kept = Mesh::Told(self.hulls.keep(cut.clone()));
            }
        }
        self.refresh(model);
        // Not every part is looked at: a large world's meshes come by the hundred.
        for id in self.waiting.remove(content).unwrap_or_default() {
            let of_it = self.by_id.contains_key(&id)
                && describe::mesh_of(model, id).as_deref() == Some(content);
            if of_it {
                self.read(model, id);
            }
        }
    }
}

/// The property of a `WorldModel` that has it go by the place's groups.
const SHARES_GROUPS: &str = "UseWorkspaceCollisionGroups";

/// The class of a world beside `Workspace`.
const WORLD_CLASS: &str = "WorldModel";

/// What a part or a joint is under: the nearest `WorldModel` above it, or `Workspace`.
pub(crate) fn world_of(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let workspace = model.service("Workspace");
    let mut above = model.parent(id).ok()?;
    while let Some(one) = above {
        if Some(one) == workspace || model.is_a(one, WORLD_CLASS) == Ok(true) {
            return Some(one);
        }
        above = model.parent(one).ok()?;
    }
    None
}

/// Everything below an instance in the same world as what is right under it.
fn in_world(model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
    let mut found = Vec::new();
    let mut next = model.children(id).unwrap_or_default();
    while let Some(one) = next.pop() {
        found.push(one);
        if model.is_a(one, WORLD_CLASS) != Ok(true) {
            next.extend(model.children(one).unwrap_or_default());
        }
    }
    found
}

/// Whether the instance has a say in what the materials of parts are made of.
fn decides_materials(model: &DataModel, id: InstanceId) -> bool {
    model
        .class_name(id)
        .is_ok_and(|class| matches!(&*class, "MaterialVariant") || &*class == material::SERVICE)
}
