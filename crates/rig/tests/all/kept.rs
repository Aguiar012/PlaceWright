//! What is kept of a rig from step to step gives what a fresh look at the tree gives,
//! whatever was changed in between.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};
use placewright_rig::{joints, JointPose};

use crate::support::{child, Stage};

/// Numbers that look random and are the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % sides
    }
}

/// A stage and, in the same order in each, what is changed on it.
struct Side {
    stage: Stage,
    all: Vec<InstanceId>,
    joints: Vec<InstanceId>,
    parts: Vec<InstanceId>,
    /// Something moved and renamed to have all be looked for anew.
    stir: InstanceId,
}

impl Side {
    fn new() -> Side {
        let mut stage = Stage::new();
        let under = stage.character;
        let stir = child(&mut stage.model, "Folder", "Stir", under);
        let head = stage.part("Head");
        let bone = child(&mut stage.model, "Bone", "LeftFoot", head);
        let mut all = stage.model.descendants(under).unwrap();
        all.retain(|id| *id != stir);
        let of = |class: &str| -> Vec<InstanceId> {
            let is = |id: &InstanceId| stage.model.is_a(*id, class) == Ok(true);
            all.iter().copied().filter(is).collect()
        };
        let (joints, parts) = (of("Motor6D"), of("BasePart"));
        assert!(joints.len() == 15 && all.contains(&bone));
        Side {
            stage,
            all,
            joints,
            parts,
            stir,
        }
    }

    fn change(&mut self, dice: &mut Dice) {
        let joint = self.joints[dice.roll(self.joints.len())];
        let part = self.parts[dice.roll(self.parts.len())];
        let other = self.parts[dice.roll(self.parts.len())];
        let any = self.all[dice.roll(self.all.len())];
        let at = CFrame::from_position([dice.roll(9) as f32, dice.roll(9) as f32, 1.0]);
        let on = Value::Bool(dice.roll(3) > 0);
        let model = &mut self.stage.model;
        let workspace = model.service("Workspace");
        // One that cannot be done changes nothing on either side.
        let _ = match dice.roll(10) {
            0 => model.set(joint, "Enabled", on),
            1 => model.set(joint, "C0", Value::CFrame(at)),
            2 => model.set(joint, "Transform", Value::CFrame(at)),
            3 => model.set(joint, "Part1", Value::Instance(Some(part))),
            4 => model.set(joint, "Part0", Value::Instance(Some(other))),
            5 => model.set(part, "CFrame", Value::CFrame(at)),
            6 => {
                let name = model.name(other).unwrap();
                model.set(part, "Name", Value::String(name))
            }
            7 => model.set_parent(any, None),
            8 => model.set_parent(any, workspace),
            _ => model.set_parent(any, Some(self.stage.character)),
        };
    }

    fn step(&mut self, pose: &BTreeMap<Rc<str>, JointPose>) {
        let Stage {
            model,
            posed,
            character,
            ..
        } = &mut self.stage;
        joints::apply_pose(model, *character, pose, &BTreeMap::new(), posed);
        joints::assemble(model);
    }

    fn stir(&mut self) {
        let (model, under) = (&mut self.stage.model, self.stage.character);
        model.set_parent(self.stir, None).unwrap();
        model.set_parent(self.stir, Some(under)).unwrap();
    }

    fn places(&self) -> Vec<Value> {
        let read = |ids: &[InstanceId], name: &str| -> Vec<Value> {
            let get = |id: &InstanceId| self.stage.model.get(*id, name).unwrap();
            ids.iter().map(get).collect()
        };
        let mut all = read(&self.parts, "CFrame");
        all.extend(read(&self.joints, "Transform"));
        all
    }
}

#[test]
fn a_rig_changed_in_any_way_is_posed_and_placed_as_one_looked_at_anew() {
    let mut dice = Dice(11);
    for _ in 0..40 {
        let (mut kept, mut anew) = (Side::new(), Side::new());
        for turn in 0..60 {
            let seed = dice.roll(1 << 30) as u64;
            if turn % 3 != 0 {
                kept.change(&mut Dice(seed));
                anew.change(&mut Dice(seed));
            }
            let mut pose = BTreeMap::new();
            for name in ["Head", "LeftUpperArm", "LeftFoot", "UpperTorso"] {
                if dice.roll(4) > 0 {
                    let along = dice.roll(100) as f64 / 50.0;
                    let turned = JointPose::new([0.0, 0.0, 0.0, 1.0], [along, 0.0, 0.0]);
                    pose.insert(name.into(), turned);
                }
            }
            anew.stir();
            kept.step(&pose);
            anew.step(&pose);
            assert_eq!(kept.places(), anew.places(), "turn {turn}");
        }
    }
}
