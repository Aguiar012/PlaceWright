//! The mechanisms kept as a tree changes, against those a walk of all of it finds.

use std::rc::Rc;

use placewright_core::mechanism::{kept, mechanisms};
use placewright_core::{DataModel, InstanceId, Value};

/// Numbers that look drawn and are the same each time.
struct Dice(u32);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % most
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

#[test]
fn what_is_kept_is_what_a_walk_finds_after_every_change() {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = DataModel::new(classes);
    let workspace = model.create_service("Workspace").unwrap();
    let storage = model.create_service("ReplicatedStorage").unwrap();
    let mut dice = Dice(7);
    let mut parts: Vec<InstanceId> = Vec::new();
    let mut seats: Vec<InstanceId> = Vec::new();
    let mut ties: Vec<InstanceId> = Vec::new();
    let mut folders = vec![workspace, workspace, storage];
    let mut revision = 0;
    let mut changed = 0;
    for turn in 0..4000 {
        // Some turns change several things before anyone asks.
        for _ in 0..=dice.below(3) {
            let all = [&parts[..], &seats, &ties, &folders].concat();
            match dice.below(16) {
                0..=2 if parts.len() < 60 => {
                    let part = model.create("Part").unwrap();
                    let anchored = Value::Bool(dice.below(3) == 0);
                    model.set(part, "Anchored", anchored).unwrap();
                    model.set_parent(part, Some(dice.of(&folders))).unwrap();
                    parts.push(part);
                }
                3 if folders.len() < 12 => {
                    let folder = model.create("Model").unwrap();
                    model.set_parent(folder, Some(dice.of(&folders))).unwrap();
                    folders.push(folder);
                }
                4 if !parts.is_empty() => {
                    let seat = model.create("Attachment").unwrap();
                    let on = [&parts[..], &seats].concat();
                    model.set_parent(seat, Some(dice.of(&on))).unwrap();
                    seats.push(seat);
                }
                5..=7 if parts.len() > 1 && ties.len() < 60 => {
                    let class = dice.of(&[
                        "Weld",
                        "WeldConstraint",
                        "Motor6D",
                        "HingeConstraint",
                        "RigidConstraint",
                        "NoCollisionConstraint",
                    ]);
                    let tie = model.create(class).unwrap();
                    model.set_parent(tie, Some(dice.of(&all))).unwrap();
                    ties.push(tie);
                }
                8..=11 if !ties.is_empty() => {
                    let tie = dice.of(&ties);
                    let name = dice.of(&["Part0", "Part1", "Attachment0", "Attachment1"]);
                    let ends = if name.starts_with("Part") {
                        &parts
                    } else {
                        &seats
                    };
                    if !ends.is_empty() {
                        // Not every class has it.
                        let _ = model.set(tie, name, Value::Instance(Some(dice.of(ends))));
                    }
                }
                12 if !parts.is_empty() => {
                    let anchored = Value::Bool(dice.below(2) == 0);
                    model.set(dice.of(&parts), "Anchored", anchored).unwrap();
                }
                13 if !ties.is_empty() => {
                    let tie = dice.of(&ties);
                    let _ = model.set(tie, "Enabled", Value::Bool(dice.below(2) == 0));
                    let name = dice.of(&["SeatWeld", "Weld"]);
                    model.set(tie, "Name", Value::String(name.into())).unwrap();
                }
                14 if all.len() > 3 => {
                    // One under itself is refused.
                    let one = dice.of(&all);
                    if one != workspace && one != storage {
                        let _ = model.set_parent(one, Some(dice.of(&all)));
                    }
                }
                15 if dice.below(3) == 0 => {
                    let gone = dice.of(&all);
                    if gone != workspace && gone != storage {
                        model.destroy(gone).unwrap();
                        for list in [&mut parts, &mut seats, &mut ties, &mut folders] {
                            let gone: Vec<_> = list
                                .iter()
                                .filter(|id| model.is_destroyed(**id) == Ok(true))
                                .copied()
                                .collect();
                            list.retain(|id| !gone.contains(id));
                        }
                        if dice.below(2) == 0 {
                            let _ = model.release(gone);
                        }
                    }
                }
                _ => {}
            }
        }
        let now = kept(&model).unwrap();
        let now = now.borrow();
        let found: Vec<_> = now.iter().cloned().collect();
        assert_eq!(found, mechanisms(&model), "turn {turn}");
        changed += usize::from(now.revision() != revision);
        revision = now.revision();
    }
    assert!(changed > 500, "{changed}");
}

#[test]
fn a_change_of_no_concern_to_them_leaves_them_as_they_are() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    let before = kept(&model).unwrap().borrow().revision();
    model.set(part, "Transparency", Value::Number(0.5)).unwrap();
    model
        .set(part, "Name", Value::String("Other".into()))
        .unwrap();
    let wall = model.create("Part").unwrap();
    model.set(wall, "Anchored", Value::Bool(true)).unwrap();
    model.set_parent(wall, Some(workspace)).unwrap();
    assert_eq!(kept(&model).unwrap().borrow().revision(), before);
}
