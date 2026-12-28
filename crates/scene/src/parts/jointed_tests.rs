//! Limbs whose skin goes with the parts beside them.

use std::rc::Rc;
use std::sync::Arc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_mesh::{Bone, Frame, Mesh, Pose, Vertex};
use placewright_render::{Block, Transform};
use placewright_testkit::tree::named;

struct Arm {
    model: DataModel,
    parts: [InstanceId; 3],
    joints: Vec<InstanceId>,
}

fn up(y: f32) -> CFrame {
    CFrame {
        position: [0.0, y, 0.0],
        ..CFrame::IDENTITY
    }
}

/// A quarter turn about Z.
const TURNED: [[f32; 3]; 3] = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];

fn put(model: &mut DataModel, id: InstanceId, property: &str, value: Value) {
    model.set_unchecked(id, property, value).unwrap();
}

/// Three parts two studs tall, one above the other, held where they meet.
fn arm() -> Arm {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let body = named(&mut model, "Model", "Body", workspace);
    let parts = [("Hand", 0.0), ("Fore", 2.0), ("Upper", 4.0)].map(|(name, y)| {
        let part = named(&mut model, "MeshPart", name, body);
        put(
            &mut model,
            part,
            "MeshContent",
            Value::Content(Some(name.into())),
        );
        put(&mut model, part, "Size", Value::Vector3([2.0; 3]));
        put(&mut model, part, "CFrame", Value::CFrame(up(y)));
        part
    });
    let mut joints = Vec::new();
    for two in parts.windows(2) {
        let joint = named(&mut model, "Motor6D", "Joint", two[0]);
        put(&mut model, joint, "Part0", Value::Instance(Some(two[1])));
        put(&mut model, joint, "Part1", Value::Instance(Some(two[0])));
        put(&mut model, joint, "C0", Value::CFrame(up(-1.0)));
        put(&mut model, joint, "C1", Value::CFrame(up(1.0)));
        joints.push(joint);
    }
    Arm {
        model,
        parts,
        joints,
    }
}

impl Arm {
    fn drawn(&self, part: usize) -> Block {
        let (blocks, _) = crate::kept_blocks(&self.model);
        blocks[part].clone()
    }

    fn limbs(&self, part: usize) -> Vec<(Arc<str>, Transform)> {
        self.drawn(part).model.unwrap().limbs
    }

    /// Turns the lowest part a quarter about the joint that holds it.
    fn bend(&mut self) {
        let turned = CFrame {
            position: [1.0, 1.0, 0.0],
            rotation: TURNED,
        };
        put(
            &mut self.model,
            self.parts[0],
            "CFrame",
            Value::CFrame(turned),
        );
    }
}

/// Where a corner at the joint, held half by each of two parts, is in the world as a part
/// of the arm draws it. `at` is where the part's middle is in the arm.
fn corner(block: &Block, at: f32) -> [f32; 3] {
    let bone = |name: &str, y: f32| Bone {
        name: name.to_owned(),
        parent: None,
        rest: Frame {
            position: [0.0, y - at, 0.0],
            ..Frame::IDENTITY
        },
    };
    let on_root = |bone: Bone| Bone {
        parent: Some(0),
        ..bone
    };
    let mesh = Mesh {
        vertices: vec![Vertex {
            position: [0.5, 1.0 - at, 0.0],
            ..Default::default()
        }],
        bones: vec![
            bone("Root", 7.0),
            on_root(bone("Hand", 1.0)),
            on_root(bone("Fore", 3.0)),
        ],
        weights: vec![[(1, 0.5), (2, 0.5), (0, 0.0), (0, 0.0)]],
        ..Default::default()
    };
    let drawn = block.model.as_ref().unwrap();
    let frame = |at: &Transform| Frame {
        position: at.position,
        rotation: at.rotation,
    };
    let all = |of: &[(Arc<str>, Transform)]| {
        let framed = of.iter().map(|(name, at)| (name.clone(), frame(at)));
        framed.collect::<Vec<_>>()
    };
    let pose = Pose {
        bones: all(&drawn.pose),
        limbs: all(&drawn.limbs),
        scale: [1.0; 3],
        ..Pose::default()
    };
    let vertex = mesh.posed(&pose).vertices[0].position;
    block.transform.point_to_world(vertex)
}

#[test]
fn the_skin_of_two_limbs_meets_where_their_joint_bends() {
    let mut arm = arm();
    assert!(arm.limbs(0).is_empty(), "nothing bends at rest");
    arm.bend();
    let [low, high] = [corner(&arm.drawn(0), 0.0), corner(&arm.drawn(1), 2.0)];
    let meets = (0..3).all(|axis| (low[axis] - high[axis]).abs() < 1e-5);
    assert!(meets, "{low:?} is not {high:?}");
    // Half way between where each part alone would have it.
    assert!(
        (low[0] - 0.25).abs() < 1e-5 && (low[1] - 1.25).abs() < 1e-5,
        "{low:?}"
    );
}

#[test]
fn a_limb_hears_of_the_parts_two_joints_off_until_they_are_let_go() {
    let mut arm = arm();
    arm.limbs(2);
    arm.bend();
    let limbs = arm.limbs(2);
    let names: Vec<&str> = limbs.iter().map(|(name, _)| &**name).collect();
    assert_eq!(names, ["Fore", "Hand", "Upper"]);
    assert_eq!(limbs[1].1.rotation, TURNED);
    arm.model.destroy(arm.joints[0]).unwrap();
    assert_eq!(arm.limbs(2), []);
    assert!(arm.limbs(0).is_empty());
}

/// A body's root part often holds the `Bone` that the bones of every limb's file hang from. The
/// arm is raised off it with its lower joint straight: the lowest part sees none of those near
/// it move, and the bone of the root must not take it along.
#[test]
fn a_straight_joint_stays_closed_while_the_body_moves_on_a_root_with_bones() {
    let mut arm = arm();
    let model = &mut arm.model;
    let body = model.parent(arm.parts[0]).unwrap().unwrap();
    let mut above = arm.parts[2];
    for (name, y) in [("Chest", 6.0), ("Base", 8.0)] {
        let part = named(model, "Part", name, body);
        put(model, part, "CFrame", Value::CFrame(up(y)));
        let joint = named(model, "Motor6D", "Joint", part);
        put(model, joint, "Part0", Value::Instance(Some(part)));
        put(model, joint, "Part1", Value::Instance(Some(above)));
        put(model, joint, "C0", Value::CFrame(up(-2.0)));
        above = part;
    }
    let root = named(model, "Bone", "Root", above);
    put(model, root, "CFrame", Value::CFrame(up(-1.0)));
    let meets = |arm: &Arm, y: f32| {
        let [low, high] = [corner(&arm.drawn(0), 0.0), corner(&arm.drawn(1), 2.0)];
        for at in [low, high] {
            let off = [at[0] - 0.5, at[1] - y, at[2]];
            let is_there = off.iter().all(|n| n.abs() < 1e-5);
            assert!(is_there, "{low:?} and {high:?} are not at {y}");
        }
    };
    meets(&arm, 1.0);
    // Moved as an animation moves the joint under the root: all but the root.
    for (part, y) in arm.parts.into_iter().zip([0.0, 2.0, 4.0]) {
        put(&mut arm.model, part, "CFrame", Value::CFrame(up(y + 0.5)));
    }
    meets(&arm, 1.5);
    // Read whole, it is the same.
    let (blocks, _) = crate::blocks_and_highlights(&arm.model);
    assert_eq!(blocks[0].model, arm.drawn(0).model);
}
