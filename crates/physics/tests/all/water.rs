//! The terrain's water: a ray stops at it unless told to pass, a part less dense than
//! water floats and a denser one sinks, a write to the voxels takes effect at the next
//! sync, and a terrain with no water costs nothing.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::{CFrame, CustomPhysicalProperties};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, MeshShape, Physics, PhysicsWorld};
use placewright_terrain::{Live, Material, Voxel};
use placewright_testkit::places::{terrain_place, terrain_rays};
use placewright_testkit::tree::position;

use crate::support::DT;

fn live(model: &DataModel, terrain: InstanceId) -> Rc<RefCell<Live>> {
    model.attached::<RefCell<Live>>(terrain).unwrap()
}

fn water(liquid: u8) -> Voxel {
    Voxel {
        material: Material::AIR,
        solid: 0,
        liquid,
    }
}

/// A loose block of a material, 4 studs a side, centred at `at`.
fn block(model: &mut DataModel, at: [f32; 3], material: &str) -> InstanceId {
    let workspace = model.service("Workspace").unwrap();
    let block = model.create("Part").unwrap();
    model
        .set(block, "CFrame", Value::CFrame(CFrame::from_position(at)))
        .unwrap();
    model
        .set(block, "Size", Value::Vector3([4.0, 4.0, 4.0]))
        .unwrap();
    let item = model
        .class_db()
        .enum_item("Material", material)
        .unwrap()
        .value;
    model
        .set(block, "Material", Value::enum_item("Material", item))
        .unwrap();
    model.set_parent(block, Some(workspace)).unwrap();
    block
}

/// Each row of Studio's record over water: x, z, the ground and the water's height.
fn rays_over_water() -> Vec<(f32, f32, f32, f32)> {
    terrain_rays()
        .into_iter()
        .filter_map(|ray| Some((ray.x, ray.z, ray.ground, ray.water?)))
        .collect()
}

#[test]
fn a_ray_stops_at_the_pond_unless_it_ignores_water() {
    let (mut model, terrain) = terrain_place();
    let mut physics = Physics::new();
    physics.step(&mut model, DT);
    let rays = rays_over_water();
    assert!(rays.len() > 20, "{}", rays.len());
    let water = Material::WATER.enum_value();
    for (x, z, ground, surface) in rays {
        let from = [x, 200.0, z];
        let down = [0.0, -400.0, 0.0];
        let hit = physics.cast_ray(from, down, &|_| false).unwrap();
        assert_eq!(hit.part, terrain);
        assert_eq!(hit.material, Some(water), "at {x}, {z}");
        assert!(
            (hit.point[1] - surface).abs() <= 0.25,
            "at {x}, {z}: {:?}",
            hit.point
        );
        assert!((hit.distance - (200.0 - hit.point[1])).abs() < 1e-3);
        assert_eq!(hit.normal, [0.0, 1.0, 0.0]);
        // With `IgnoreWater`, the ground under it.
        let hit = physics.cast_ray_with(from, down, &|_| false, true).unwrap();
        assert_ne!(hit.material, Some(water));
        assert!(
            (hit.point[1] - ground).abs() <= 1.0,
            "at {x}, {z}: {:?}",
            hit.point
        );
        // A ray that skips the terrain skips its water.
        assert!(physics.cast_ray(from, down, &|id| id == terrain).is_none());
    }
    // A ray from under the water passes out of it and finds nothing above.
    assert!(physics
        .cast_ray([55.7, -10.0, -12.7], [0.0, 100.0, 0.0], &|_| false)
        .is_none());
    // One across the pond, under its surface, from the bank: it meets the water at
    // the bank's side, short of the middle.
    let hit = physics
        .cast_ray([0.0, 2.0, -12.7], [200.0, 0.0, 0.0], &|_| false)
        .unwrap();
    assert!(hit.point[0] < 55.0, "{:?}", hit.point);
    // Too short to reach the water: nothing.
    assert!(physics
        .cast_ray([55.7, 10.0, -12.7], [0.0, -5.0, 0.0], &|_| false)
        .is_none());
}

#[test]
fn a_wooden_block_floats_and_a_metal_one_sinks() {
    let (mut model, _) = terrain_place();
    // Over the deep middle of the pond, whose bottom is 25 studs down and whose top
    // is at 4.
    let wood = block(&mut model, [55.7, 12.0, -12.7], "Wood");
    let plastic = block(&mut model, [55.7, 12.0, -1.7], "Plastic");
    let metal = block(&mut model, [66.7, 12.0, -1.7], "Metal");
    let mut physics = Physics::new();
    for _ in 0..600 {
        physics.step(&mut model, DT);
    }
    // Afloat with as much of itself under the surface as its density against
    // water's: wood 0.35 and plastic 0.7 of its 4 studs.
    let floats = |part, density: f32| {
        let at = position(&model, part);
        let expected = 4.0 - 4.0 * density + 2.0;
        assert!(
            (at[1] - expected).abs() < 0.2,
            "{at:?}, expected {expected}"
        );
    };
    floats(wood, 0.35);
    floats(plastic, 0.7);
    assert!(physics.water_chunks() > 0);
    let metal_at = position(&model, metal);
    assert!(metal_at[1] < -18.0, "{metal_at:?}");
    // Each that floats stays about where it fell in; the metal one slides down the
    // pond's side.
    for (part, x, z) in [(wood, 55.7, -12.7), (plastic, 55.7, -1.7)] {
        let at = position(&model, part);
        assert!((at[0] - x).abs() < 2.0 && (at[2] - z).abs() < 2.0, "{at:?}");
    }
    // Floating still, it is left to sleep.
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    assert!(physics.world().is_asleep(BodyId::Instance(wood)));
    assert!(physics.world().is_asleep(BodyId::Instance(plastic)));
    // A part asleep is not tested: at most the metal one, if it still slides.
    let work = physics.water_work();
    for _ in 0..60 {
        physics.step(&mut model, DT);
    }
    let after = physics.water_work();
    assert!(after.0 - work.0 <= 60 * 8, "{work:?} {after:?}");
}

/// A place whose terrain is a floor of grass, 64 studs square, with its ground at 2,
/// and whatever else is asked for; the physics synced once.
fn floor() -> (DataModel, InstanceId, Physics) {
    let (mut model, terrain) = terrain_place();
    // The spawn location stands over the floor: away with it.
    let workspace = model.service("Workspace").unwrap();
    let spawn = model
        .find_first_child_of_class(workspace, "SpawnLocation")
        .unwrap()
        .unwrap();
    model.destroy(spawn).unwrap();
    let mut physics = Physics::new();
    physics.sync(&model);
    {
        let live = live(&model, terrain);
        let mut live = live.borrow_mut();
        let grid = live.grid_mut();
        grid.clear();
        grid.fill([-8, -3, -8], [7, -1, 7], Voxel::full(Material::GRASS));
    }
    physics.sync(&model);
    while physics.terrain_chunks_waiting() > 0 {
        physics.sync(&model);
    }
    physics.step(&mut model, DT);
    (model, terrain, physics)
}

fn down(physics: &Physics, x: f32, z: f32) -> Option<(f32, Option<u32>)> {
    physics
        .cast_ray([x, 50.0, z], [0.0, -100.0, 0.0], &|_| false)
        .map(|hit| (hit.point[1], hit.material))
}

#[test]
fn water_written_to_the_live_grid_takes_effect_after_sync() {
    let (mut model, terrain, mut physics) = floor();
    assert_eq!(physics.water_chunks(), 0);
    assert!(physics.terrain_water().is_none());
    let (ground, _) = down(&physics, -10.0, -10.0).unwrap();
    assert!((ground - 2.0).abs() < 0.01, "{ground}");
    let wood = block(&mut model, [2.0, 30.0, 2.0], "Wood");
    for _ in 0..120 {
        physics.step(&mut model, DT);
    }
    assert!((position(&model, wood)[1] - 4.0).abs() < 0.1);

    // Water three voxels deep over the floor: its top is at 12.
    let live = live(&model, terrain);
    live.borrow_mut()
        .grid_mut()
        .fill([-8, 0, -8], [7, 2, 7], water(255));
    // Not yet: the water is the grid's as of the last sync.
    assert!((down(&physics, -10.0, -10.0).unwrap().0 - 2.0).abs() < 0.01);
    physics.sync(&model);
    let (top, material) = down(&physics, -10.0, -10.0).unwrap();
    assert!((top - 12.0).abs() < 1e-3, "{top}");
    assert_eq!(material, Some(Material::WATER.enum_value()));
    let surface = physics
        .terrain_water()
        .unwrap()
        .surface_over([2.0, 3.0, 2.0])
        .unwrap();
    assert!((surface - 12.0).abs() < 1e-4);

    // The block, asleep on the floor, is woken and floats up.
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    let afloat = position(&model, wood)[1];
    assert!((afloat - (12.0 - 1.4 + 2.0)).abs() < 0.2, "{afloat}");

    // Half full on top: the surface comes down to about a stud over the centre of
    // the top voxel, and the block with it.
    live.borrow_mut()
        .grid_mut()
        .fill([-8, 2, -8], [7, 2, 7], water(128));
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    let lower = 10.0 + 2.0 * 128.0 / 255.0;
    let (top, _) = down(&physics, -10.0, -10.0).unwrap();
    assert!((top - lower).abs() < 1e-3, "{top}");
    let afloat = position(&model, wood)[1];
    assert!((afloat - (lower - 1.4 + 2.0)).abs() < 0.2, "{afloat}");

    // Drained: it settles on the floor again, and nothing more is tested.
    live.borrow_mut()
        .grid_mut()
        .fill([-8, 0, -8], [7, 2, 7], Voxel::EMPTY);
    for _ in 0..300 {
        physics.step(&mut model, DT);
    }
    assert!((position(&model, wood)[1] - 4.0).abs() < 0.1);
    assert_eq!(physics.water_chunks(), 0);
    let work = physics.water_work();
    physics.step(&mut model, DT);
    assert_eq!(physics.water_work(), work);
}

/// A bent post, thin in its box: it fills about an eighth of it.
fn bent_post() -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let rings = [(0.0, 3.0), (20.0, -3.0), (40.0, 3.0)];
    let square = [(-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (1.0, -1.0)];
    let corners = rings
        .iter()
        .flat_map(|(y, bend)| square.map(|(x, z)| [x + bend, *y, z * 4.0 / 3.0]))
        .collect();
    let mut triangles = vec![[0, 2, 1], [0, 3, 2], [8, 9, 10], [8, 10, 11]];
    for ring in [0, 4] {
        for n in 0..4 {
            let (a, b) = (ring + n, ring + (n + 1) % 4);
            triangles.extend([[a, b, b + 4], [a, b + 4, a + 4]]);
        }
    }
    (corners, triangles)
}

/// A post of a density made from the bent mesh, lying in the air over deep water, with a
/// great light crown that does not collide welded to it: the highest and the last heights
/// it is at in 10 seconds.
fn post_in_deep_water(density: f32) -> (f32, f32) {
    let (mut model, terrain, mut physics) = floor();
    let water_deep = [[-8, 0, -8], [7, 9, 7]];
    live(&model, terrain)
        .borrow_mut()
        .grid_mut()
        .fill(water_deep[0], water_deep[1], water(255));
    let workspace = model.service("Workspace").unwrap();
    let mut at = CFrame::from_position([0.0, 46.0, 0.0]);
    at.rotation = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let post = model.create("MeshPart").unwrap();
    let crown = model.create("MeshPart").unwrap();
    for (part, size) in [(post, [8.0, 40.0, 8.0]), (crown, [30.0; 3])] {
        let size = Value::Vector3(size);
        model.set_unchecked(part, "Size", size).unwrap();
        model.set(part, "CFrame", Value::CFrame(at)).unwrap();
        model
            .set_unchecked(part, "MeshId", Value::string("post"))
            .unwrap();
    }
    let hull = Value::enum_item("CollisionFidelity", 1);
    model
        .set_unchecked(post, "CollisionFidelity", hull)
        .unwrap();
    let wood = Value::PhysicalProperties(Some(CustomPhysicalProperties {
        density,
        friction: 0.3,
        elasticity: 0.5,
        friction_weight: 1.0,
        elasticity_weight: 1.0,
        acoustic_absorption: 0.0,
    }));
    model.set(post, "CustomPhysicalProperties", wood).unwrap();
    model.set(crown, "CanCollide", Value::Bool(false)).unwrap();
    model.set(crown, "Massless", Value::Bool(true)).unwrap();
    let weld = model.create("WeldConstraint").unwrap();
    model
        .set(weld, "Part0", Value::Instance(Some(post)))
        .unwrap();
    model
        .set(weld, "Part1", Value::Instance(Some(crown)))
        .unwrap();
    for part in [post, crown] {
        model.set_parent(part, Some(workspace)).unwrap();
    }
    model.set_parent(weld, Some(post)).unwrap();
    physics.sync(&model);
    let (corners, triangles) = bent_post();
    let mesh = MeshShape {
        corners: &corners,
        triangles: &triangles,
    };
    physics.give_mesh(&model, "post", Some(mesh));
    let mut highest = f32::MIN;
    for _ in 0..600 {
        physics.step(&mut model, DT);
        highest = highest.max(position(&model, post)[1]);
    }
    (highest, position(&model, post)[1])
}

/// Water lifts a part made from a mesh by what the mesh encloses, which is what it weighs
/// too, and not by its box: a dense felled trunk sinks and is not thrown out of a river.
#[test]
fn a_part_made_from_a_mesh_floats_or_sinks_by_its_density() {
    // The water's top is at 40, and the floor at 2.
    let (highest, last) = post_in_deep_water(5.0);
    assert!(highest < 46.1, "{highest}");
    assert!(last < 8.0, "{last}");
    let (highest, last) = post_in_deep_water(0.5);
    assert!(highest < 46.1, "{highest}");
    assert!((last - 40.0).abs() < 3.0, "{last}");
}

#[test]
fn a_terrain_with_no_water_costs_nothing() {
    let (mut model, _, mut physics) = floor();
    for i in 0..20 {
        let x = (i % 5) as f32 * 6.0 - 12.0;
        let z = (i / 5) as f32 * 6.0 - 12.0;
        block(&mut model, [x, 10.0, z], "Plastic");
    }
    for _ in 0..120 {
        physics.step(&mut model, DT);
    }
    assert_eq!(physics.water_chunks(), 0);
    assert_eq!(physics.water_work(), (0, 0));

    // On the terrain place, which has a pond, parts far from it cost nothing either.
    let (mut model, _) = terrain_place();
    let mut physics = Physics::new();
    for i in 0..20 {
        let x = 300.0 + (i % 5) as f32 * 6.0;
        let z = 300.0 + (i / 5) as f32 * 6.0;
        block(&mut model, [x, 20.0, z], "Plastic");
    }
    for _ in 0..120 {
        physics.step(&mut model, DT);
    }
    assert!(physics.water_chunks() > 0);
    assert_eq!(physics.water_work(), (0, 0));
}
