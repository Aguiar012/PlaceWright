//! Blocks kept from picture to picture are the blocks a look at the whole tree gives,
//! whatever changed between two pictures.

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_scene::{blocks_and_highlights, kept_blocks};
use placewright_testkit::tree;

/// Numbers that look random and are the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % sides
    }
}

/// What a picture shows, in no order: the blocks, and those each highlight marks.
fn shown(
    blocks: &[placewright_render::Block],
    highlights: Vec<placewright_render::Highlight>,
) -> Vec<String> {
    let mut all: Vec<String> = blocks.iter().map(|block| format!("{block:?}")).collect();
    for highlight in highlights {
        let mut marks: Vec<String> = (highlight.blocks.iter())
            .map(|at| format!("{:?}", blocks[*at]))
            .collect();
        marks.sort();
        all.push(format!("marked {marks:?}"));
    }
    all.sort();
    all
}

const CLASSES: [&str; 20] = [
    "Part",
    "Part",
    "MeshPart",
    "Model",
    "Model",
    "Decal",
    "SpecialMesh",
    "SurfaceAppearance",
    "Attachment",
    "Bone",
    "ForceField",
    "Shirt",
    "Humanoid",
    "Highlight",
    "CylinderMesh",
    "Motor6D",
    "ParticleEmitter",
    "PointLight",
    "Weld",
    "RopeConstraint",
];

/// A place, turned a quarter about one of the axes or not at all.
fn place(dice: &mut Dice) -> CFrame {
    let mut at = CFrame::from_position([dice.roll(100) as f32, 0.0, 0.0]);
    at.rotation = [
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
    ][dice.roll(3)];
    at
}

/// Two limbs with meshes, a joint between them, and bones in one of them; and a part with a mesh
/// that lies off it.
fn body(model: &mut DataModel, of: InstanceId) -> Vec<InstanceId> {
    let [one, two] = ["Left Arm", "Torso"].map(|name| {
        let limb = tree::child(model, "MeshPart", of);
        model.set(limb, "Name", Value::string(name)).unwrap();
        let mesh = Value::Content(Some("rbxassetid://9".into()));
        model.set_unchecked(limb, "MeshContent", mesh).unwrap();
        limb
    });
    let joint = tree::child(model, "Motor6D", two);
    model
        .set(joint, "Part0", Value::Instance(Some(two)))
        .unwrap();
    model
        .set(joint, "Part1", Value::Instance(Some(one)))
        .unwrap();
    let upper = tree::child(model, "Bone", one);
    let lower = tree::child(model, "Bone", upper);
    let part = tree::child(model, "Part", of);
    let mesh = tree::child(model, "CylinderMesh", part);
    let offset = Value::Vector3([1.0, 2.0, 3.0]);
    model.set(mesh, "Offset", offset).unwrap();
    // The bones of a part with no mesh, and the weld that lends them.
    let root = tree::child(model, "Part", of);
    let hips = tree::child(model, "Bone", root);
    let weld = tree::child(model, "WeldConstraint", root);
    for (end, part) in [("Part0", root), ("Part1", two)] {
        let part = Value::Instance(Some(part));
        model.set(weld, end, part).unwrap();
    }
    vec![one, two, joint, upper, lower, part, mesh, root, hips, weld]
}

fn change(
    model: &mut DataModel,
    dice: &mut Dice,
    all: &mut Vec<InstanceId>,
    workspace: InstanceId,
) {
    let one = all[dice.roll(all.len())];
    let name = |n| Value::string(["Torso", "Head", "Left Arm", "Rock"][n]);
    let image = Value::string("rbxassetid://7");
    // Most of these fail for a class without the property, which changes nothing.
    let _ = match dice.roll(21) {
        0..=2 => {
            let made = model.create(CLASSES[dice.roll(CLASSES.len())]).unwrap();
            all.push(made);
            model.set_parent(made, Some(one))
        }
        3 => model.set_parent(one, Some(workspace)),
        4 => model.set_parent(one, None),
        5 => {
            let other = all[dice.roll(all.len())];
            model.set_parent(one, Some(other))
        }
        6 => model.destroy(one),
        7 | 12 | 13 => model.set_quietly(one, "CFrame", Value::CFrame(place(dice))),
        14 | 15 => model.set_quietly(one, "Transform", Value::CFrame(place(dice))),
        16 => {
            let offset = Value::Vector3([dice.roll(3) as f32, 0.0, 1.0]);
            model.set(one, "Offset", offset)
        }
        17 => {
            let end = ["Part0", "Part1"][dice.roll(2)];
            let other = all[dice.roll(all.len())];
            model.set(one, end, Value::Instance(Some(other)))
        }
        18 => ["Enabled", "Brightness", "Rate"]
            .into_iter()
            .try_for_each(|property| match property {
                "Enabled" => model.set(one, property, Value::Bool(dice.roll(2) == 0)),
                _ => model.set(one, property, Value::Number(dice.roll(3) as f64)),
            })
            .or(Ok(())),
        8 => model.set(one, "Name", name(dice.roll(4))),
        19 => {
            let studs = dice.roll(2) as u32 * 3;
            model.set(one, "TopSurface", Value::enum_item("SurfaceType", studs))
        }
        20 => {
            let rig = dice.roll(2) as u32;
            model.set(one, "RigType", Value::enum_item("HumanoidRigType", rig))
        }
        9 => model.set(one, "Visible", Value::Bool(dice.roll(2) == 0)),
        10 => model.set(
            one,
            "Size",
            Value::Vector3([1.0, 2.0, dice.roll(5) as f32 + 1.0]),
        ),
        _ => ["Texture", "ShirtTemplate", "MeshId", "TextureID"]
            .into_iter()
            .try_for_each(|property| model.set(one, property, image.clone()))
            .or(Ok(())),
    };
}

#[test]
fn kept_blocks_are_those_of_the_whole_tree() {
    for seed in 1..40 {
        let mut dice = Dice(seed);
        let mut model = tree::model();
        let workspace = model.create_service("Workspace").unwrap();
        let first = tree::child(&mut model, "Model", workspace);
        let mut all = vec![first];
        all.extend(body(&mut model, first));
        for turn in 0..60 {
            for _ in 0..dice.roll(6) {
                change(&mut model, &mut dice, &mut all, workspace);
            }
            let (kept, marked) = kept_blocks(&model);
            let (whole, whole_marked) = blocks_and_highlights(&model);
            assert_eq!(
                shown(&kept, marked),
                shown(&whole, whole_marked),
                "seed {seed}, turn {turn}"
            );
        }
    }
}

#[test]
fn what_nothing_changed_is_not_made_again() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    for _ in 0..3 {
        tree::child(&mut model, "Part", workspace);
    }
    let first = kept_blocks(&model).0.as_ptr();
    let again = kept_blocks(&model).0.as_ptr();
    assert_eq!(first, again);
}

#[test]
fn only_a_block_that_changed_has_a_new_stamp() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let [_, one, _] = [(); 3].map(|()| tree::child(&mut model, "Part", workspace));
    // Drawn after the parts, and read for each picture.
    tree::child(&mut model, "ForceField", one);
    let of = |model: &DataModel| kept_blocks(model).0.stamps().to_vec();
    let first = of(&model);
    model.set(one, "Transparency", Value::Number(0.5)).unwrap();
    let second = of(&model);
    assert_ne!(first[1], second[1]);
    assert_eq!((first[0], &first[2..]), (second[0], &second[2..]));
}
