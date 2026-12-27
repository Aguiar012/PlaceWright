//! Putting things somewhere the short way does all that setting the property does.

use std::collections::BTreeSet;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, TreeChange, Value};

use crate::support::{child, model};

const CLASSES: [&str; 6] = [
    "Part",
    "Attachment",
    "Motor6D",
    "Bone",
    "Camera",
    "StringValue",
];

fn stage() -> (DataModel, Vec<InstanceId>) {
    let mut model = model();
    let workspace = model.create_service("Workspace").unwrap();
    let all = CLASSES.map(|class| child(&mut model, class, class, workspace));
    model.record_changes();
    model.record_places();
    (model, all.to_vec())
}

#[test]
fn an_instance_is_put_somewhere_as_its_property_is_set() {
    let ((mut short, ids), (mut long, _)) = (stage(), stage());
    let follower = short.follow();
    let at =
        |x: f32| CFrame::from_euler_xyz_radians([f64::from(x), 0.5, 0.0]).with_position([x; 3]);
    // Twice to the same place, back again, and to where a thing is by default.
    for x in [1.0, 1.0, 2.0, 1.0, 0.0] {
        let to = if x == 0.0 { CFrame::IDENTITY } else { at(x) };
        for (id, class) in ids.iter().zip(CLASSES) {
            for name in ["CFrame", "Transform", "WorldCFrame", "Value"] {
                assert_eq!(
                    short.place_quietly(*id, name, to),
                    long.set_quietly(*id, name, Value::CFrame(to)),
                    "{class}.{name}"
                );
                assert_eq!(short.place(*id, name), long.read(*id).cframe(name));
                assert_eq!(short.get(*id, name), long.get(*id, name));
            }
            assert_eq!(short.edits(*id), long.edits(*id), "{class}");
            assert_eq!(short.below_revision(*id), long.below_revision(*id));
        }
        let changes = short.take_changes();
        assert_eq!(changes, long.take_changes());
        assert_eq!(short.changes_for(follower), Some(changes));
    }
    let moved = |model: &mut DataModel| {
        let all = model.take_places().into_iter();
        all.map(|one| (one.id, one.property, one.was))
            .collect::<Vec<_>>()
    };
    assert_eq!(moved(&mut short), moved(&mut long));
    assert!(short.take_pending().is_empty());
}

/// What a journal says has changed.
fn told(changes: Vec<TreeChange>) -> BTreeSet<(InstanceId, String)> {
    let one = |change| match change {
        TreeChange::Property { id, property } => (id, property.to_string()),
        TreeChange::Parent { id, .. } => (id, "Parent".to_owned()),
    };
    changes.into_iter().map(one).collect()
}

/// Whoever reads its journal, at whatever pace, is told of everything that changed since it
/// last did, and of what only moved once.
#[test]
fn each_journal_has_every_place_that_changed_since_it_was_read() {
    let (mut model, ids) = stage();
    let mut draw = 11_u32;
    let mut next = move |sides: u32| {
        draw = draw.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((draw >> 16) % sides) as usize
    };
    // Each reader, with what it is to be told; the last is the host.
    let mut readers = vec![(None, BTreeSet::new())];
    for turn in 0..20_000 {
        // In the second half more than are kept account of: those are told more than once.
        let most = if turn < 10_000 { 12 } else { 40 };
        let id = ids[next(4)];
        let changed = match next(12) {
            0 => {
                let name = Value::string(format!("{turn}"));
                model.set(id, "Name", name).unwrap();
                Some("Name")
            }
            1 if readers.len() < most => {
                readers.insert(0, (Some(model.follow()), BTreeSet::new()));
                None
            }
            2 | 3 => {
                let at = next(readers.len() as u32);
                let (reader, expected) = &mut readers[at];
                let changes = match reader {
                    Some(reader) => model.changes_for(*reader).unwrap(),
                    None => model.take_changes(),
                };
                let places = |change: &&TreeChange| matches!(change, TreeChange::Property { property, .. } if &**property != "Name");
                let moved = changes.iter().filter(places).count();
                let told = told(changes);
                assert_eq!(told, std::mem::take(expected));
                let once = told.iter().filter(|(_, name)| name != "Name").count();
                assert!(moved == once || most == 40, "{moved} for {once}");
                None
            }
            4 if readers.len() > 1 && next(4) == 0 => {
                let (reader, _) = readers.remove(0);
                model.unfollow(reader.unwrap());
                None
            }
            _ => {
                let to = CFrame::from_position([turn as f32; 3]);
                let name = ["CFrame", "Transform"][next(2)];
                let set = model.place_quietly(id, name, to);
                set.is_ok().then_some(name)
            }
        };
        for (_, expected) in &mut readers {
            expected.extend(changed.map(|name| (id, name.to_owned())));
        }
    }
}
