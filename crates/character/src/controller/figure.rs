//! What of a character collides, and what it weighs.
//!
//! The capsule stands for the head, the torso and the root part, and collides while one
//! of them does. Whatever else of the character collides, such as what it holds, is a
//! solid of its own that the capsule carries. A `Humanoid` keeps the collisions of its
//! own body as documented: the head and the torso collide and the limbs do not.

use std::collections::BTreeMap;

use placewright_core::humanoid::{LIMBS, ROOT_PART_NAME, TRUNK};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, BoxDesc, LimbDesc, Physics, PhysicsWorld};

/// What stands for the body of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stand {
    /// The capsule, for its head and its trunk.
    Capsule,
    /// A box for the whole of it, limbs and all.
    Whole,
    /// Its own parts, as those of what it sits on.
    Parts,
}

/// What a character's body is to have besides its form.
pub(super) struct Figure {
    /// Whether the capsule collides.
    collides: bool,
    /// What the character weighs, all it carries included.
    pub(super) mass: f32,
    /// What else of it collides, and where it is.
    carried: Vec<(InstanceId, BoxDesc)>,
}

/// What was found under a character, which stays so for as long as its
/// [`below_revision`](DataModel::below_revision) does.
pub(super) struct Known {
    below: u64,
    /// Every part under it, in tree order, and sorted.
    pub(super) parts: Vec<InstanceId>,
    sorted: Vec<InstanceId>,
    /// Those of them that collide, sorted.
    colliding: Vec<InstanceId>,
    /// The head and the torso, the parts named as a root part is, and the limbs.
    trunk: Vec<InstanceId>,
    rooted: Vec<InstanceId>,
    limbs: Vec<InstanceId>,
    /// Whether [`keep_collisions`] has found all of it as it is to be.
    kept: bool,
}

/// What is known of each character.
#[derive(Default)]
pub(super) struct Knowledge(BTreeMap<InstanceId, Known>);

impl Knowledge {
    /// What is under a character now.
    pub(super) fn of(&mut self, model: &DataModel, character: InstanceId) -> &mut Known {
        let below = model.below_revision(character).unwrap_or_default();
        let known = self.0.entry(character);
        let known = known.or_insert_with(|| Known::read(model, character, below));
        if known.below != below {
            *known = Known::read(model, character, below);
        }
        known
    }

    /// Forgets all but some characters.
    pub(super) fn keep(&mut self, those: impl Fn(InstanceId) -> bool) {
        self.0.retain(|character, _| those(*character));
    }
}

fn collides(model: &DataModel, part: InstanceId) -> bool {
    model.read(part).flag("CanCollide", true)
}

impl Known {
    fn read(model: &DataModel, character: InstanceId, below: u64) -> Known {
        let is_part = |id: &InstanceId| model.is_a(*id, super::PART_CLASS).unwrap_or(false);
        let mut parts = model.descendants(character).unwrap_or_default();
        parts.retain(is_part);
        let mut sorted = parts.clone();
        sorted.sort_unstable();
        let mut colliding = sorted.clone();
        colliding.retain(|id| collides(model, *id));
        let mut own = model.children(character).unwrap_or_default();
        own.retain(is_part);
        let named = |names: &[&str]| -> Vec<InstanceId> {
            let goes_by = |id: &InstanceId| {
                let name = model.name(*id);
                name.is_ok_and(|name| names.contains(&name.as_ref()))
            };
            own.iter().copied().filter(goes_by).collect()
        };
        Known {
            below,
            trunk: named(&TRUNK),
            rooted: named(&[ROOT_PART_NAME]),
            limbs: named(&LIMBS),
            parts,
            sorted,
            colliding,
            kept: false,
        }
    }

    fn has(&self, part: InstanceId) -> bool {
        self.sorted.binary_search(&part).is_ok()
    }
}

/// Reads the figure of a character.
pub(super) fn figure_of<W: PhysicsWorld>(
    model: &DataModel,
    physics: &mut Physics<W>,
    known: &Known,
    root: InstanceId,
    stand: Stand,
) -> Figure {
    let mut parts = Vec::with_capacity(known.parts.len() + 1);
    parts.push(root);
    parts.extend(known.parts.iter().copied().filter(|id| *id != root));
    // What is welded to it goes with it, whatever it is under.
    let own = parts.len();
    for (leader, part, _) in physics.hanging() {
        let held = |id: &InstanceId| known.has(*id) || *id == root || parts[own..].contains(id);
        if held(leader) && !held(part) {
            parts.push(*part);
        }
    }
    let collides = |id: &InstanceId| {
        if known.has(*id) {
            known.colliding.binary_search(id).is_ok()
        } else {
            collides(model, *id)
        }
    };
    let trunk = known.trunk.iter().chain(&known.rooted).chain([&root]);
    let trunk = trunk.into_iter().any(collides);
    let is_body = |id: &InstanceId| {
        let of_trunk = *id == root || known.trunk.contains(id) || known.rooted.contains(id);
        match stand {
            Stand::Capsule => of_trunk,
            Stand::Whole => of_trunk || known.limbs.contains(id),
            Stand::Parts => false,
        }
    };
    let carried = parts
        .iter()
        .filter(|id| !is_body(id) && collides(id))
        .filter_map(|id| Some((*id, *physics.solid_of(*id)?)))
        .collect();
    Figure {
        collides: trunk || stand == Stand::Whole,
        mass: physics.weight_of(model, &parts),
        carried,
    }
}

impl Figure {
    /// Gives a character's body, whose centre is at `centre`, all of this.
    pub(super) fn dress<W: PhysicsWorld>(&self, world: &mut W, root: InstanceId, centre: &CFrame) {
        let id = BodyId::Instance(root);
        world.set_collides(id, self.collides);
        world.set_mass(id, self.mass);
        world.set_limbs(id, &self.solids(centre, false));
    }

    /// What of it collides on its own, seen from `centre`.
    pub(super) fn solids(&self, centre: &CFrame, grips: bool) -> Vec<LimbDesc> {
        let back = centre.inverse();
        self.carried
            .iter()
            .map(|(part, solid)| LimbDesc {
                id: BodyId::Instance(*part),
                solid: BoxDesc {
                    cframe: CFrame::IDENTITY,
                    ..*solid
                },
                offset: back.times(&solid.cframe),
                grips,
            })
            .collect()
    }
}

/// Has the head and the torso of a character collide and its limbs not, as its
/// `Humanoid` does each step: a script that wants it otherwise says so each step, or
/// turns `EvaluateStateMachine` off.
pub(super) fn keep_collisions(
    model: &mut DataModel,
    humanoid: InstanceId,
    character: InstanceId,
    knowledge: &mut Knowledge,
) {
    let known = knowledge.of(model, character);
    if known.kept {
        return;
    }
    known.kept = true;
    if !model.read(humanoid).flag("EvaluateStateMachine", true) {
        return;
    }
    for (parts, wanted) in [(&known.trunk, true), (&known.limbs, false)] {
        for part in parts {
            if collides(model, *part) != wanted {
                // Fails only for a part already gone, which needs nothing more.
                let _ = model.set_quietly(*part, "CanCollide", Value::Bool(wanted));
            }
        }
    }
}
