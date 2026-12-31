//! Ground made of surfaces of triangles, as something solid under its surface: what
//! reaches through the surface comes back up, however far through it is.
//!
//! The engine meets a triangle from either side and parts two solids the shortest way.
//! For a body whose middle is under the surface that way is down, into ground that is
//! hollow to the engine, and the body would fall out of the world.

use rapier3d::parry::query::RayIntersection;
use rapier3d::parry::shape::FeatureId;
use rapier3d::pipeline::ModifiableManifold;

use super::*;

/// How fast ground lifts what is sunk into it, in studs a second.
const RISE: f32 = 10.0;

/// The deepest a contact turned [outward](keep_outward) counts, in studs, so that a
/// body far in comes up steadily and is not thrown.
const DEEPEST: f32 = 0.25;

/// What the engine calls the side of a triangle that a ray meets from behind.
const FROM_BEHIND: FeatureId = FeatureId::Face(1);

/// A flat piece of the surface: a point of it, and the way it faces.
#[derive(Clone, Copy)]
struct Face {
    point: Vector,
    out: Vector,
}

impl Face {
    /// A triangle of a piece of ground.
    fn of(ground: &Collider, triangle: u32) -> Option<Face> {
        let mesh = ground.shape().as_trimesh()?;
        let corners = mesh.indices().get(triangle as usize)?;
        let [a, b, c] = corners.map(|corner| mesh.vertices()[corner as usize]);
        let out = (b - a).cross(c - a).try_normalize()?;
        let place = ground.position();
        Some(Face {
            point: place * a,
            out: place.rotation * out,
        })
    }

    /// How far a point is in front of it.
    fn before(&self, point: Vector) -> f32 {
        self.out.dot(point - self.point)
    }

    /// How far a solid reaches from its middle: against the way this faces, and along it.
    fn reach(&self, solid: &Collider) -> [f32; 2] {
        let upright = Rotation::from_rotation_arc(self.out, Vector::Y);
        let turned = Pose::from_parts(Vector::ZERO, upright * solid.position().rotation);
        let bounds = solid.shape().compute_aabb(&turned);
        [-bounds.mins.y, bounds.maxs.y]
    }
}

/// Whether a collider is ground.
pub(super) fn is_ground(collider: &Collider) -> bool {
    collider.shape().as_trimesh().is_some()
}

impl RapierWorld {
    /// Lifts each body that is sunk into the ground, the way the surface over its middle
    /// faces, and notes them: their [contacts](Weighted) with the ground count for
    /// nothing in the step to come.
    pub(super) fn lift_sunk(&mut self) {
        let mut sunk: BTreeMap<(u32, u32), Vector> = BTreeMap::new();
        // One over several pieces of ground is in a pair with each.
        let mut looked = BTreeSet::new();
        for pair in self.world.contact_pairs() {
            let get = |handle| self.world.colliders.get(handle);
            let (Some(one), Some(two)) = (get(pair.collider1), get(pair.collider2)) else {
                continue;
            };
            let (ground, solid, which) = match (is_ground(one), is_ground(two)) {
                (true, false) => (one, two, pair.collider2),
                (false, true) => (two, one, pair.collider1),
                _ => continue,
            };
            let Some(handle) = solid.parent() else {
                continue;
            };
            let body = self.world.bodies.get(handle);
            let moves = body.is_some_and(|body| body.is_dynamic() && !body.is_sleeping());
            let meet = solid.collision_groups().test(ground.collision_groups());
            if !moves || !meet || solid.is_sensor() || sunk.contains_key(&handle.into_raw_parts()) {
                continue;
            }
            if !looked.insert(which.into_raw_parts()) {
                continue;
            }
            if let Some(over) = self.surface_through(solid) {
                sunk.insert(handle.into_raw_parts(), over.out);
            }
        }
        for ((index, generation), out) in &sunk {
            let handle = RigidBodyHandle::from_raw_parts(*index, *generation);
            if let Some(body) = self.world.bodies.get_mut(handle) {
                let velocity = body.linvel();
                let short = RISE - velocity.dot(*out);
                if short > 0.0 {
                    body.set_linvel(velocity + *out * short, true);
                }
            }
        }
        self.sunk = sunk.into_keys().collect();
    }

    /// The first ground along a way, of the colliders `takes` says yes to.
    pub(super) fn first_ground(
        &self,
        along: Way,
        solid: bool,
        takes: impl Fn(ColliderHandle) -> bool,
    ) -> Option<(&Collider, RayIntersection)> {
        let ray = Ray::new(along.origin, along.way);
        let best = self
            .grounds
            .first_along(along, Vector::ZERO, |index, best| {
                let (ground, handle) = self.world.colliders.get_unknown_gen(index)?;
                if !takes(handle) {
                    return None;
                }
                let shape = ground.shape();
                let hit = shape.cast_ray_and_get_normal(ground.position(), &ray, best, solid)?;
                Some((hit.time_of_impact, (ground, hit)))
            });
        best.map(|(_, met)| met)
    }

    /// The surface over the middle of a solid that is under it and reaches through it.
    fn surface_through(&self, solid: &Collider) -> Option<Face> {
        let middle = solid.position().translation;
        let bounds = solid.compute_aabb();
        let up = Way {
            origin: middle,
            way: Vector::Y,
            // Steep ground may be further over the middle than the solid's own top.
            reach: (bounds.maxs - bounds.mins).length() * 2.0,
        };
        let (ground, hit) = self.first_ground(up, false, |_| true)?;
        // Met from the front it is a roof, with the solid in the open under it.
        if hit.feature != FROM_BEHIND {
            return None;
        }
        let over = Face::of(ground, hit.subshape)?;
        let [_, above] = over.reach(solid);
        (-over.before(middle) < above).then_some(over)
    }
}

/// Turns a contact that presses a body into ground its middle is in front of into one
/// that presses it away: the engine takes the way out along the body's own faces or
/// edges where that is shorter, whichever side of the surface it leads to. `second` says
/// the ground is the pair's second collider.
pub(super) fn keep_outward(
    [ground, solid]: [&Collider; 2],
    second: bool,
    manifold: &mut ModifiableManifold,
) {
    let triangle = if second {
        manifold.manifold.subshape2
    } else {
        manifold.manifold.subshape1
    };
    let Some(met) = Face::of(ground, triangle) else {
        return;
    };
    let sign = if second { -1.0 } else { 1.0 };
    let middle = solid.position().translation;
    let before = met.before(middle);
    if before < 0.0 || met.out.dot(*manifold.normal) * sign >= 0.0 {
        return;
    }
    let [below, _] = met.reach(solid);
    let deep = (below - before).clamp(0.0, DEEPEST);
    // One contact under its middle, so that it is not turned.
    manifold.solver_contacts.truncate(1);
    if let Some(contact) = manifold.solver_contacts.first_mut() {
        let lowest = middle - met.out * below;
        let surface = lowest + met.out * deep;
        [contact.anchor1, contact.anchor2] = if second {
            [lowest, surface]
        } else {
            [surface, lowest]
        };
        contact.dist = -deep;
        *manifold.normal = met.out * sign;
    }
}
