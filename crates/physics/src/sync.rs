//! [`Physics`]: a physics world, and bringing it up to date with the parts under
//! `Workspace`.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::world::PartContact;
use placewright_core::{collision, DataModel, InstanceId};
use placewright_terrain::Mesher;

use crate::air::Air;
use crate::assembly::{self, Assembly, Part};
use crate::constraint::Constraints;
use crate::controllers::Drive;
use crate::load::Load;
use crate::movers::Movers;
use crate::rapier::RapierWorld;
use crate::solids::touch::Touches;
use crate::solids::{Fresh, Solids};
use crate::terrain::body::{terrain_of, TerrainBody, TERRAIN_CHUNKS_PER_SYNC};
use crate::terrain::making::Making;
use crate::vehicles::Wheels;
use crate::welds::{Changed, Welds};
use crate::world::{BodyId, BoxDesc, PhysicsWorld, Rider};

/// How many times the world is stepped for each call of [`Physics::step`]. At the
/// scheduler's 60 steps a second this simulates at 240 Hz.
pub const SUBSTEPS: u32 = 4;

/// The properties a moving part's velocities are read from and written to.
pub(crate) const LINEAR_VELOCITY: &str = "AssemblyLinearVelocity";
pub(crate) const ANGULAR_VELOCITY: &str = "AssemblyAngularVelocity";

/// The unanchored parts another side simulates.
#[derive(Debug, Default, PartialEq)]
pub(crate) enum Followed {
    #[default]
    None,
    /// A client's: all but those its server gave it.
    AllBut(BTreeSet<InstanceId>),
    /// A server's: those it gave to clients.
    Only(BTreeSet<InstanceId>),
}

impl Followed {
    pub(crate) fn has(&self, id: InstanceId) -> bool {
        match self {
            Followed::None => false,
            Followed::AllBut(own) => !own.contains(&id),
            Followed::Only(given) => given.contains(&id),
        }
    }

    /// Whether every part but its own is another side's to move, as a client's are.
    pub(crate) fn leaves_the_rest(&self) -> bool {
        matches!(self, Followed::AllBut(_))
    }
}

/// What was last mirrored of one part.
pub(crate) struct Tracked {
    pub(crate) desc: BoxDesc,
    pub(crate) massless: bool,
    /// The part whose body this one is in, itself for one on its own, and where it is
    /// from that part.
    pub(crate) root: InstanceId,
    pub(crate) offset: CFrame,
    /// For a root, how many parts its body has.
    pub(crate) members: usize,
    /// The `CFrame` last read from the tree or written to it: any other is a script's.
    pub(crate) placed: CFrame,
    /// The velocities last read from the tree or written to it: any other value
    /// there is a script's.
    pub(crate) linear: Option<[f32; 3]>,
    pub(crate) angular: Option<[f32; 3]>,
}

/// Which parts are welded to which and move by what, as the last sync found it: it holds
/// until a weld, a claim or a part that stands for others changes.
#[derive(Debug, Default)]
pub(crate) struct Arranged {
    /// The claimed parts that something moves, and those that go where they are welded.
    moved: BTreeSet<InstanceId>,
    idle: BTreeSet<InstanceId>,
    /// The parts that are no body of their own: claimed, held by a motor to one that is,
    /// or welded to one.
    led: BTreeSet<InstanceId>,
    groups: Vec<Assembly>,
    /// Which group each part welded to another is in.
    group_of: BTreeMap<InstanceId, usize>,
    /// The parts motors hold or hold to.
    turned: BTreeSet<InstanceId>,
}

/// A physics world kept in step with one `DataModel`.
///
/// Every instance under `Workspace` whose class derives from `BasePart` is a box in the
/// world, from its `CFrame`, `Size`, `Anchored`, `CanCollide` and
/// `CustomPhysicalProperties`. An anchored part is fixed; an unanchored one is
/// simulated, and its `CFrame` is written back after each step.
///
/// The `Terrain` under `Workspace` is one fixed body: the surface of its live voxel
/// grid, one surface of triangles for each chunk and material, each made of that
/// material. Water is no part of it. A change to the grid builds again only the
/// chunks whose mesh changed, at most [`TERRAIN_CHUNKS_PER_SYNC`] a sync, or, for a
/// host that [builds it itself](Physics::leave_terrain_to_host), as many as its
/// budget allows.
#[derive(Debug)]
pub struct Physics<W: PhysicsWorld = RapierWorld> {
    pub(crate) world: W,
    pub(crate) tracked: BTreeMap<InstanceId, Tracked>,
    /// Those of the parts tracked that are simulated.
    pub(crate) moving: BTreeSet<InstanceId>,
    /// Those that were put in their place by what they are welded to, for the step to
    /// write.
    pub(crate) unsettled: BTreeSet<InstanceId>,
    /// None until the first sync, and when everything is to be looked at again.
    pub(crate) arranged: Option<Arranged>,
    /// The parts to look at again though the tree says nothing of them, and whether what
    /// is welded to what is.
    pub(crate) stirred: BTreeSet<InstanceId>,
    pub(crate) rearrange: bool,
    pub(crate) terrain: Option<TerrainBody>,
    /// The terrain's collision group.
    pub(crate) ground_group: Option<u8>,
    /// Meshes the terrain's chunks.
    pub(crate) mesher: Mesher,
    /// How many chunks of the terrain's body have been built.
    pub(crate) terrain_chunk_builds: u64,
    /// The parts water now pushes.
    pub(crate) buoyed: BTreeSet<InstanceId>,
    /// How many points of bodies have been tested against the water, and how many
    /// voxels were read to do it.
    pub(crate) water_points: u64,
    pub(crate) water_reads: u64,
    /// Parts something else simulates.
    pub(crate) claimed: BTreeSet<InstanceId>,
    /// The welds between parts.
    pub(crate) welds: Welds,
    /// Parts welded to one something else moves, in an order they can be placed in:
    /// the part each hangs from, itself, and where it is from that.
    pub(crate) hanging: Vec<(InstanceId, InstanceId, CFrame)>,
    /// The constraints between parts.
    pub(crate) constraints: Constraints,
    /// The older movers, and the joints that turn.
    pub(crate) movers: Movers,
    /// Every part as the tree has it, for queries and touches.
    pub(crate) solids: Solids,
    /// The parts of each `WorldModel` a script asked about, and at which sync it last did.
    pub(crate) models: BTreeMap<InstanceId, (Solids, u64)>,
    /// Which parts touch.
    pub(crate) touches: Touches,
    /// The parts listened to for touches, as of the last step.
    pub(crate) heard: BTreeSet<InstanceId>,
    /// The parts moved relative to what they are welded to since the last sync.
    pub(crate) reseated: BTreeSet<InstanceId>,
    /// The parts whose contacts are wanted, and those of the last step.
    pub(crate) watched: BTreeSet<InstanceId>,
    pub(crate) seen_contacts: Vec<PartContact>,
    /// The unanchored parts held where the tree puts them.
    pub(crate) follows: Followed,
    /// Whether the terrain's body is built only by [`Physics::build_terrain`].
    pub(crate) host_builds_terrain: bool,
    /// The chunks of the terrain's body made away from the steps.
    pub(crate) making: Making,
    pub(crate) pass: u64,
    /// The pushes of the next step.
    pub(crate) loads: Vec<Load>,
    pub(crate) riders: Vec<Rider>,
    /// The air, where it pushes on parts.
    pub(crate) air: Air,
    /// What the managers of controllers push in this step.
    pub(crate) drives: Vec<Drive>,
    /// How fast each driven wheel now turns.
    pub(crate) wheels: Wheels,
}

impl std::fmt::Debug for Tracked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.desc.fmt(f)
    }
}

impl Physics<RapierWorld> {
    /// An empty world.
    pub fn new() -> Self {
        Self::with_world(RapierWorld::new())
    }
}

impl Default for Physics<RapierWorld> {
    fn default() -> Self {
        Self::new()
    }
}

impl<W: PhysicsWorld> Physics<W> {
    /// Keeps the given world in step. It should hold no body of an instance.
    pub fn with_world(mut world: W) -> Self {
        let solids = Solids::default();
        world.share_hulls(Rc::clone(solids.hulls()));
        Physics {
            world,
            tracked: BTreeMap::new(),
            moving: BTreeSet::new(),
            unsettled: BTreeSet::new(),
            arranged: None,
            stirred: BTreeSet::new(),
            rearrange: false,
            terrain: None,
            ground_group: None,
            mesher: Mesher::new(),
            terrain_chunk_builds: 0,
            buoyed: BTreeSet::new(),
            water_points: 0,
            water_reads: 0,
            claimed: BTreeSet::new(),
            welds: Welds::default(),
            hanging: Vec::new(),
            constraints: Constraints::default(),
            movers: Movers::default(),
            solids,
            models: BTreeMap::new(),
            touches: Touches::default(),
            heard: BTreeSet::new(),
            reseated: BTreeSet::new(),
            watched: BTreeSet::new(),
            seen_contacts: Vec::new(),
            follows: Followed::None,
            host_builds_terrain: false,
            making: Making::default(),
            pass: 0,
            loads: Vec::new(),
            riders: Vec::new(),
            air: Air::default(),
            drives: Vec::new(),
            wheels: Wheels::default(),
        }
    }

    /// The world, for queries and for bodies that are not parts.
    pub fn world(&self) -> &W {
        &self.world
    }

    /// The world, to add, move or push bodies that are not parts.
    pub fn world_mut(&mut self) -> &mut W {
        &mut self.world
    }

    /// Whether the instance has a body.
    pub fn tracks(&self, id: InstanceId) -> bool {
        self.tracked.contains_key(&id)
            || self
                .terrain
                .as_ref()
                .is_some_and(|terrain| terrain.id == id && self.world.contains(id.into()))
    }

    /// Names the parts something else simulates, such as the parts of a character.
    /// They are no boxes here and their `CFrame` is not written: whoever claims them
    /// gives them a body, or none. The box of a part claimed now is removed at once,
    /// so the claimer may use the part's [`BodyId`] for a body of its own. A part no
    /// longer claimed is a box again from the next [`sync`](Self::sync).
    pub fn set_claimed(&mut self, claimed: BTreeSet<InstanceId>) {
        for id in &claimed {
            self.untrack(*id);
        }
        if self.claimed != claimed {
            // Which part of an assembly stands for it goes by them.
            self.solids.forget_trees();
            self.stirred
                .extend(self.claimed.symmetric_difference(&claimed));
            self.rearrange = true;
            self.claimed = claimed;
        }
    }

    /// Leaves every unanchored part to another simulation, as a client leaves them
    /// to its game server: each is a fixed box where the tree puts it, moved only when
    /// its `CFrame` changes, never written back and never destroyed for falling. A
    /// character still stands on one and is blocked by it, but cannot push it.
    pub fn follow_unanchored(&mut self) {
        self.follow_all_but(BTreeSet::new());
    }

    /// As [`follow_unanchored`](Self::follow_unanchored), but for the parts the game
    /// server gave this client to simulate. Those move as a server's do, welded and
    /// constrained to each other alone, but are not destroyed for falling.
    pub fn follow_all_but(&mut self, own: BTreeSet<InstanceId>) {
        self.follow(Followed::AllBut(own));
    }

    /// Leaves these unanchored parts to the clients that simulate them, as a game server
    /// does: each stays where the tree puts it, and takes what is welded to it along. One
    /// that falls out of the world is destroyed as any other.
    pub fn follow_only(&mut self, given: BTreeSet<InstanceId>) {
        self.follow(Followed::Only(given));
    }

    fn follow(&mut self, follows: Followed) {
        if self.follows == follows {
            return;
        }
        match (&self.follows, &follows) {
            (Followed::AllBut(was), Followed::AllBut(now))
            | (Followed::Only(was), Followed::Only(now)) => {
                self.stirred.extend(was.symmetric_difference(now));
                self.rearrange = true;
            }
            _ => self.arranged = None,
        }
        self.follows = follows;
    }

    /// Lets go of a part's box, if it has one.
    pub(crate) fn untrack(&mut self, id: InstanceId) {
        if self.tracked.remove(&id).is_some() {
            self.moving.remove(&id);
            self.world.remove(BodyId::Instance(id));
        }
    }

    /// The part whose body a part is in, itself for one on its own; `None` for one with
    /// no body.
    pub fn body_of(&self, id: InstanceId) -> Option<InstanceId> {
        self.tracked.get(&id).map(|tracked| tracked.root)
    }

    /// Whether something else simulates the part.
    pub fn is_claimed(&self, id: InstanceId) -> bool {
        self.claimed.contains(&id)
    }

    /// Brings the world up to date with the tree: gravity from `Workspace.Gravity`, a
    /// box for each part under `Workspace`, and no box for a part that has left it.
    /// [`step`](Self::step) does this first; call it alone to query the world before
    /// the first step.
    pub fn sync(&mut self, model: &DataModel) {
        self.pass += 1;
        self.solids.refresh(model);
        self.leave_models(model);
        self.world.set_groups(self.solids.groups.masks());
        if let Some(workspace) = model.service("Workspace") {
            self.world.set_gravity(gravity(model));
            self.sync_parts(model, workspace);
            self.constraints
                .read(model, workspace, &mut self.world, &self.claimed);
            self.movers.read(
                model,
                workspace,
                &mut self.world,
                &self.claimed,
                &self.wheels,
            );
            // A character is in the group its root part is in.
            for id in &self.claimed {
                if self.world.contains(BodyId::Instance(*id)) {
                    let group = self.solids.part(*id).and_then(|part| part.desc.group);
                    self.world.set_group(BodyId::Instance(*id), group);
                }
            }
        } else {
            self.arranged = None;
            for id in self.tracked.keys().copied().collect::<Vec<_>>() {
                self.untrack(id);
            }
        }
        self.reseated.clear();
        let terrain = terrain_of(model);
        // Once the body is there, a sync builds at most so many chunks again; a body
        // that is not there yet is built whole. A host that builds the body itself
        // has none built here.
        let host = self.host_builds_terrain;
        let new = !terrain.is_some_and(|id| self.world.contains(BodyId::Instance(id)));
        self.sync_terrain(model, terrain, &mut |built| {
            !host && (new || built < TERRAIN_CHUNKS_PER_SYNC)
        });
        if let Some(id) = terrain {
            let group = collision::group_of(model, id);
            self.ground_group = self.solids.groups.number(&group);
            self.world
                .set_group(BodyId::Instance(id), self.ground_group);
        }
        self.world.set_riders(&self.riders);
    }

    /// Brings the boxes up to date: those of the parts that changed, and of what they are
    /// welded to.
    fn sync_parts(&mut self, model: &DataModel, workspace: InstanceId) {
        let leaves_the_rest = self.follows.leaves_the_rest();
        let welds = self
            .welds
            .refresh(model, workspace, leaves_the_rest, &self.reseated);
        let Fresh { parts, remade } = self.solids.take_fresh();
        let mut stirred = std::mem::take(&mut self.stirred);
        stirred.extend(parts);
        stirred.extend(&self.reseated);
        // Of the parts a character claims, only its root part is moved by it, with
        // its body or by its seat. The rest, such as a hat, go where they are welded.
        let (moved, idle): (BTreeSet<InstanceId>, BTreeSet<InstanceId>) =
            self.claimed.iter().partition(|id| {
                let id = BodyId::Instance(**id);
                self.world.contains(id) || self.riders.iter().any(|rider| rider.root == id)
            });
        let rearrange = std::mem::take(&mut self.rearrange);
        let last = self.arranged.take();
        let holds = last.as_ref().is_some_and(|last| {
            // A limb a motor turns is placed by whoever turns it.
            let of_limb = |weld: &assembly::Weld| {
                weld.motor && weld.parts.iter().any(|part| last.led.contains(part))
            };
            let same_welds = match &welds {
                Changed::Turned(turned) => turned.iter().all(of_limb),
                Changed::Anew => false,
            };
            !rearrange
                && same_welds
                && last.moved == moved
                && last.idle == idle
                && !remade.iter().any(|part| self.welds.holds(*part))
        });
        let arranged = match last {
            Some(last) if holds => last,
            last => {
                let now = self.arrange(moved, idle);
                match last {
                    Some(last) => {
                        for one in [&last, &now] {
                            stirred.extend(&one.led);
                            stirred.extend(one.group_of.keys());
                        }
                    }
                    None => {
                        stirred.extend(self.solids.ids());
                        stirred.extend(self.tracked.keys());
                    }
                }
                now
            }
        };
        let groups: BTreeSet<usize> = stirred
            .iter()
            .filter_map(|id| arranged.group_of.get(id).copied())
            .collect();
        for group in groups {
            self.mirror(model, &arranged.groups[group].members, &arranged.turned);
        }
        let mut gone = Vec::new();
        for id in stirred {
            if arranged.led.contains(&id) || self.solids.part(id).is_none() {
                gone.push(id);
            } else if !arranged.group_of.contains_key(&id) {
                self.mirror(model, &[(id, CFrame::IDENTITY)], &arranged.turned);
            }
        }
        for id in gone {
            self.untrack(id);
        }
        self.arranged = Some(arranged);
    }

    /// Finds which parts are of one body, and which go where another does.
    fn arrange(&mut self, moved: BTreeSet<InstanceId>, idle: BTreeSet<InstanceId>) -> Arranged {
        let welds: Vec<assembly::Weld> = self.welds.iter().copied().collect();
        // A limb a motor holds to a character goes where that one goes: whoever
        // places jointed parts moves it, and it is no box of its own.
        let mut led = assembly::limbs(&self.claimed, &welds);
        led.extend(&moved);
        // Neither is one welded to such a part.
        let plain: Vec<_> = welds.iter().filter(|weld| !weld.motor).copied().collect();
        self.hanging = if plain.is_empty() {
            Vec::new()
        } else {
            assembly::followers(&led, &idle, &plain)
        };
        led.extend(&self.claimed);
        led.extend(self.hanging.iter().map(|(_, part, _)| *part));
        // Where the server puts each part, a client leaves it: it welds only its own.
        let welds: Vec<_> = if self.follows.leaves_the_rest() {
            let own = |weld: &assembly::Weld| !weld.parts.iter().any(|id| self.follows.has(*id));
            welds.into_iter().filter(own).collect()
        } else {
            welds
        };
        let parts: BTreeMap<InstanceId, Part> = (self.welds.parts().iter())
            .filter(|id| !led.contains(id))
            .filter_map(|id| Some((*id, *self.solids.part(*id)?)))
            .collect();
        let groups = assembly::group(&parts, &welds);
        let group_of = (groups.iter().enumerate())
            .flat_map(|(at, group)| group.members.iter().map(move |(id, _)| (*id, at)))
            .collect();
        let motors = welds.iter().filter(|weld| weld.motor);
        Arranged {
            moved,
            idle,
            led,
            groups,
            group_of,
            turned: motors.flat_map(|weld| weld.parts).collect(),
        }
    }
}
