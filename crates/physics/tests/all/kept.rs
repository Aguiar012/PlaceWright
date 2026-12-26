//! A world brought up to date by what changed has the bodies of one made of the whole
//! tree, whatever changed.

use std::collections::BTreeSet;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;
use placewright_testkit::tree;

/// Numbers that look random and are the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % sides
    }
}

struct Place {
    model: DataModel,
    parts: Vec<InstanceId>,
    welds: Vec<InstanceId>,
    holders: [InstanceId; 2],
}

impl Place {
    fn change(&mut self, dice: &mut Dice) {
        let model = &mut self.model;
        let part = self.parts[dice.roll(self.parts.len())];
        let weld = self.welds[dice.roll(self.welds.len())];
        // Each fails only for what was destroyed, which changes nothing.
        let _ = match dice.roll(10) {
            0 | 1 => {
                let made = model.create("Part").unwrap();
                self.parts.push(made);
                model.set_parent(made, Some(self.holders[0]))
            }
            2 => {
                let class = ["Weld", "Motor6D", "WeldConstraint"][dice.roll(3)];
                let made = model.create(class).unwrap();
                self.welds.push(made);
                model.set_parent(made, Some(part))
            }
            3 | 4 => {
                let end = ["Part0", "Part1"][dice.roll(2)];
                model.set(weld, end, Value::Instance(Some(part)))
            }
            5 => model.set(weld, "Enabled", Value::Bool(dice.roll(2) == 0)),
            6 => model.set(part, "Anchored", Value::Bool(dice.roll(3) == 0)),
            7 => {
                let size = [1.0, 1.0, dice.roll(6) as f32 + 1.0];
                model.set(part, "Size", Value::Vector3(size))
            }
            8 => {
                let holder = [Some(self.holders[1]), None][dice.roll(2)];
                model.set_parent([part, weld][dice.roll(2)], holder)
            }
            _ => match dice.roll(3) {
                0 => model.destroy(weld),
                1 => model.destroy(part),
                _ => model.set(part, "Massless", Value::Bool(dice.roll(2) == 0)),
            },
        };
    }
}

#[test]
fn what_is_kept_up_to_date_is_what_is_made_anew() {
    for seed in 1..60 {
        let mut dice = Dice(seed);
        let mut model = tree::model();
        let workspace = model.create_service("Workspace").unwrap();
        let holders = [0, 1].map(|_| tree::child(&mut model, "Model", workspace));
        let parts = (0..4)
            .map(|_| tree::child(&mut model, "Part", holders[0]))
            .collect();
        let welds = vec![tree::child(&mut model, "Weld", workspace)];
        let mut place = Place {
            model,
            parts,
            welds,
            holders,
        };
        let mut kept = Physics::new();
        for turn in 0..50 {
            for _ in 0..dice.roll(6) {
                place.change(&mut dice);
            }
            let claimed: BTreeSet<InstanceId> = if dice.roll(3) == 0 {
                [place.parts[dice.roll(place.parts.len())]].into()
            } else {
                BTreeSet::new()
            };
            let mut anew = Physics::new();
            for physics in [&mut kept, &mut anew] {
                physics.set_claimed(claimed.clone());
                if turn >= 25 {
                    physics.follow_all_but(place.parts.iter().take(3).copied().collect());
                }
                physics.sync(&place.model);
            }
            let hung = |physics: &Physics| {
                let hanging = physics.hanging().iter();
                hanging.map(|(_, part, _)| *part).collect::<BTreeSet<_>>()
            };
            assert_eq!(hung(&kept), hung(&anew), "seed {seed}, turn {turn}");
            for part in &place.parts {
                assert_eq!(
                    kept.body_of(*part),
                    anew.body_of(*part),
                    "seed {seed}, turn {turn}, {part:?}"
                );
                assert_eq!(kept.tracks(*part), anew.tracks(*part));
            }
        }
    }
}
