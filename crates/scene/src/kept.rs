//! The blocks of a world, kept from picture to picture: only those of parts that changed,
//! or that something they are drawn by changed, are read again. The tree's journal says
//! which.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::humanoid::ROOT_VELOCITY;
use placewright_core::streaming::Distant;
use placewright_core::{material, DataModel, Follower, InstanceId, TreeChange};
use placewright_render::{Block, Blocks, Highlight};

use crate::parts::highlights::Highlights;
use crate::parts::jointed::Jointed;
use crate::parts::look::{self, Variants};
use crate::parts::worn::Worn;
use crate::parts::{clothing, constraints};
use crate::{block, force_field, stand_in};

/// What a simulation writes of a part that no picture shows.
const UNSEEN: [&str; 2] = [ROOT_VELOCITY, "AssemblyAngularVelocity"];

#[derive(Default)]
pub(crate) struct Kept {
    follower: Option<Follower>,
    workspace: Option<InstanceId>,
    /// A block for each of `ids`, then what the last picture had beside them.
    blocks: Blocks,
    ids: Vec<InstanceId>,
    at: BTreeMap<InstanceId, usize>,
    /// The pins of the parts that have any.
    pins: BTreeMap<InstanceId, Vec<Block>>,
    /// The `ForceField`s, and the constraints and attachments that are to be seen.
    fields: BTreeSet<InstanceId>,
    drawn: BTreeSet<InstanceId>,
    /// The parts drawn by where others are, which are read for every picture, and the
    /// revision of what is worn that they are of.
    fitted: BTreeSet<InstanceId>,
    fits: Option<u64>,
    /// The parts that others bend, and the revision of the joints they are of.
    jointed: BTreeSet<InstanceId>,
    joints: Option<u64>,
}

/// What is to be read again.
#[derive(Default)]
struct Dirty {
    parts: BTreeSet<InstanceId>,
    /// The characters whose limbs are.
    wearers: BTreeSet<InstanceId>,
    all: bool,
}

/// Whether how the limbs of a character look may go by the instance: what it wears and
/// its limbs themselves. One that is gone may have been one.
fn is_worn(model: &DataModel, id: InstanceId) -> bool {
    const WORN: [&str; 5] = [
        "Shirt",
        "Pants",
        "ShirtGraphic",
        "CharacterMesh",
        "Humanoid",
    ];
    let Ok(class) = model.class_name(id) else {
        return true;
    };
    WORN.contains(&&*class) || model.name(id).is_ok_and(|name| clothing::is_limb(&name))
}

/// The blocks and the highlights of the world as it now is, going on from the last time
/// this was asked of the tree. What is given is best let go of before that is asked again:
/// it is then changed where it is, and not copied.
pub fn kept_blocks(model: &DataModel) -> (Blocks, Vec<Highlight>) {
    let Some(kept) = model.attached::<RefCell<Kept>>(model.root()).ok() else {
        return Default::default();
    };
    let kept = &mut *kept.borrow_mut();
    let changes = match kept.follower {
        Some(follower) => model.changes_for(follower),
        None => {
            kept.follower = Some(model.follow());
            None
        }
    };
    kept.read(model, changes)
}

impl Kept {
    /// Reads what changed, or everything where that is not known.
    pub(crate) fn read(
        &mut self,
        model: &DataModel,
        changes: Option<Vec<TreeChange>>,
    ) -> (Blocks, Vec<Highlight>) {
        let workspace = model.service("Workspace");
        let worn = Worn::of(model);
        worn.refresh(model);
        let jointed = Jointed::of(model);
        jointed.refresh(model);
        let changes = changes.filter(|_| workspace == self.workspace);
        let known = changes.is_some();
        self.workspace = workspace;
        let mut blocks = std::mem::take(&mut self.blocks);
        let all = &mut blocks;
        let tail = all.split_off(self.ids.len());

        let mut dirty = Dirty::default();
        for change in changes.into_iter().flatten() {
            if let TreeChange::Property { id, property } = &change {
                // It bends those beside it.
                if &**property == "CFrame" {
                    dirty.parts.extend(jointed.beside(*id));
                }
            }
            self.sort(model, change, &mut dirty, all);
        }
        let mut parts: Vec<InstanceId> = Vec::new();
        if !known {
            *self = Kept {
                follower: self.follower,
                workspace,
                ..Kept::default()
            };
            all.clear();
            let below = workspace.map(|top| model.descendants(top).unwrap_or_default());
            for id in below.into_iter().flatten() {
                self.note(model, id);
                if model.is_a(id, "BasePart") == Ok(true) {
                    parts.push(id);
                }
            }
        } else if dirty.all {
            parts.extend(&self.ids);
        }
        for wearer in dirty.wearers {
            let limbs = model.children(wearer).unwrap_or_default().into_iter();
            dirty.parts.extend(limbs.filter(|limb| {
                let name = model.name(*limb).unwrap_or_default();
                clothing::is_limb(&name)
            }));
        }
        if self.fits != Some(worn.revision()) {
            self.fits = Some(worn.revision());
            dirty.parts.append(&mut self.fitted);
            self.fitted = worn.fitted(model);
        }
        dirty.parts.extend(&self.fitted);
        if self.joints != Some(jointed.revision()) {
            self.joints = Some(jointed.revision());
            dirty.parts.append(&mut self.jointed);
            self.jointed = jointed.parts().into_iter().collect();
            dirty.parts.extend(&self.jointed);
        }
        parts.extend(dirty.parts);

        let variants = Variants::default();
        for id in parts {
            let inside = workspace.is_some_and(|top| model.is_descendant_of(id, top) == Ok(true));
            let made = if inside {
                block(model, id, &variants, &worn, &jointed)
            } else {
                None
            };
            let Some(made) = made else {
                self.remove(id, all);
                continue;
            };
            let mut pins = Vec::new();
            look::pins(model, id, &made, &mut pins);
            if pins.is_empty() {
                self.pins.remove(&id);
            } else {
                self.pins.insert(id, pins);
            }
            match self.at.get(&id) {
                Some(at) => all.set(*at, made),
                None => {
                    self.at.insert(id, all.len());
                    self.ids.push(id);
                    all.push(made);
                }
            }
        }

        let highlights = Highlights::read(model).marking(model, &self.at);
        let mut more: Vec<Block> = self.pins.values().flatten().cloned().collect();
        for id in &self.fitted {
            if let Some(at) = self.at.get(id) {
                let laid = look::laid(model, *id, &all[*at], &worn);
                more.extend(laid);
            }
        }
        more.extend(self.fields.iter().filter_map(|id| force_field(model, *id)));
        if let Some(Ok(distant)) = workspace.map(|top| model.attached::<Distant>(top)) {
            more.extend(distant.0.borrow().iter().map(stand_in));
        }
        for id in &self.drawn {
            constraints::draw(model, *id, &mut more);
        }
        all.extend_as(&tail, more);
        self.blocks = blocks.clone();
        (blocks, highlights)
    }

    /// Finds what one change is to have read again.
    fn sort(&mut self, model: &DataModel, change: TreeChange, dirty: &mut Dirty, all: &mut Blocks) {
        match change {
            TreeChange::Property { id, property } => {
                if UNSEEN.contains(&&*property) {
                    return;
                }
                if self.at.contains_key(&id) {
                    dirty.parts.insert(id);
                    // How its image is cut goes by the limb's other parts.
                    if matches!(&*property, "Size" | "Name") {
                        dirty.wearers.extend(model.parent(id).ok().flatten());
                    }
                    return;
                }
                let inside = |top| model.is_descendant_of(id, top) == Ok(true);
                if &*property == "Visible" && self.workspace.is_some_and(inside) {
                    self.note(model, id);
                }
                self.owner(model, Some(id), is_worn(model, id), dirty);
            }
            TreeChange::Parent { id, from } => {
                let worn = is_worn(model, id);
                self.owner(model, from, worn, dirty);
                if !model.contains(id) {
                    self.forget(id, all);
                    return;
                }
                let inside = (self.workspace)
                    .is_some_and(|workspace| model.is_descendant_of(id, workspace) == Ok(true));
                let below = model.descendants(id).unwrap_or_default();
                for one in std::iter::once(id).chain(below) {
                    if !inside {
                        self.forget(one, all);
                    } else if model.is_a(one, "BasePart") == Ok(true) {
                        dirty.parts.insert(one);
                    } else {
                        self.note(model, one);
                    }
                }
                self.owner(model, Some(id), worn, dirty);
                let decides = |class: Rc<str>| &*class == "MaterialVariant";
                dirty.all |= model.class_name(id).is_ok_and(decides);
            }
        }
    }

    /// Has what an instance is drawn by read again: the part it is in, or the limbs of the
    /// character it is on, if what changed is `worn`.
    fn owner(&self, model: &DataModel, id: Option<InstanceId>, worn: bool, dirty: &mut Dirty) {
        let mut next = id;
        while let Some(id) = next {
            if Some(id) == self.workspace {
                return;
            }
            let Ok(class) = model.class_name(id) else {
                return;
            };
            if self.at.contains_key(&id) || model.is_a(id, "BasePart") == Ok(true) {
                dirty.parts.insert(id);
                if worn {
                    dirty.wearers.extend(model.parent(id).ok().flatten());
                }
                return;
            }
            match &*class {
                "MaterialVariant" => {
                    dirty.all = true;
                    return;
                }
                class if class == material::SERVICE => {
                    dirty.all = true;
                    return;
                }
                "Model" | "Tool" | "Actor" => {
                    if worn {
                        dirty.wearers.insert(id);
                    }
                    return;
                }
                _ => {}
            }
            next = model.parent(id).ok().flatten();
        }
    }

    /// Takes in an instance of the world that is no part.
    fn note(&mut self, model: &DataModel, id: InstanceId) {
        if model.is_a(id, "ForceField") == Ok(true) {
            self.fields.insert(id);
        }
        if constraints::shows(model, id) {
            self.drawn.insert(id);
        } else {
            self.drawn.remove(&id);
        }
    }

    fn forget(&mut self, id: InstanceId, all: &mut Blocks) {
        self.fields.remove(&id);
        self.drawn.remove(&id);
        self.remove(id, all);
    }

    fn remove(&mut self, id: InstanceId, all: &mut Blocks) {
        let Some(at) = self.at.remove(&id) else {
            return;
        };
        self.pins.remove(&id);
        all.swap_remove(at);
        self.ids.swap_remove(at);
        if let Some(moved) = self.ids.get(at) {
            self.at.insert(*moved, at);
        }
    }
}
