//! What a client is told of how hard a mover pushes a body that another side simulates.
//!
//! A script that holds a body up sets its mover each step, to a little more or less each
//! time. Only the side that simulates the body pushes with it, so a client that does not
//! is told again once it has changed enough to matter, and exactly once it is let be or
//! the body is the client's own.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::constraint;
use placewright_core::{DataModel, InstanceId, Value};

use crate::server_end::server::class_is;
use crate::server_end::view::ClientView;

/// The movers that push as hard as a property says.
const PUSHES: [(&str, &str); 3] = [
    ("VectorForce", "Force"),
    ("Torque", "Torque"),
    ("LineForce", "Magnitude"),
];

/// How far a push may be from what a client was last told, as a share of that.
/// **Proposed.**
const WITHIN: f32 = 0.001;

/// How many turns a push is let be before the client is told it exactly. A turn may have
/// had no step, and so no script that sets it. **Proposed.**
const LET_BE: u32 = 15;

/// What a client was last told of the movers' pushes.
#[derive(Debug, Default)]
pub(super) struct Pushes {
    told: HashMap<InstanceId, [f32; 3]>,
    /// Those that are not quite as it was told, and for how many turns each was let be.
    owed: HashMap<InstanceId, u32>,
}

impl Pushes {
    /// The client has a mover no longer, or is told of it otherwise.
    pub(super) fn forget(&mut self, mover: InstanceId) {
        self.told.remove(&mover);
        self.owed.remove(&mover);
    }
}

fn push(model: &DataModel, mover: InstanceId, property: &str) -> Option<[f32; 3]> {
    match model.set_value(mover, property).ok()?? {
        Value::Vector3(push) => Some(*push),
        Value::Number(push) => Some([*push as f32, 0.0, 0.0]),
        _ => None,
    }
}

fn is_near(push: [f32; 3], told: [f32; 3]) -> bool {
    let long = |v: [f32; 3]| v.iter().map(|n| n * n).sum::<f32>().sqrt();
    let off = [0, 1, 2].map(|i| push[i] - told[i]);
    long(off) <= long(told) * WITHIN
}

/// Whether the client simulates a body the mover pushes.
fn is_its_own(model: &DataModel, view: &ClientView, mover: InstanceId) -> bool {
    ["Attachment0", "Attachment1"].into_iter().any(|end| {
        let end = model.read(mover).instance(end);
        let part = end.and_then(|end| constraint::seat(model, end)?.0);
        part.is_some_and(|part| view.simulates(part))
    })
}

/// Leaves out of what was set what the client need not hear of the movers, and adds what
/// it is still owed.
pub(super) fn leave_out(
    model: &DataModel,
    view: &mut ClientView,
    sets: &mut Vec<(InstanceId, Rc<str>)>,
) {
    if view.whole {
        return;
    }
    let mut met = HashSet::new();
    sets.retain(|(id, property)| {
        let is_push = PUSHES
            .iter()
            .any(|(class, name)| **property == **name && class_is(model, *id, class));
        if !is_push {
            return true;
        }
        met.insert(*id);
        let Some(now) = push(model, *id, property) else {
            view.pushes.forget(*id);
            return true;
        };
        let told = view.pushes.told.get(id);
        if told.is_some_and(|told| is_near(now, *told)) && !is_its_own(model, view, *id) {
            view.pushes.owed.insert(*id, 0);
            return false;
        }
        view.pushes.told.insert(*id, now);
        view.pushes.owed.remove(id);
        true
    });
    let mut due = Vec::new();
    let mut owed = std::mem::take(&mut view.pushes.owed);
    owed.retain(|id, quiet| {
        *quiet += u32::from(!met.contains(id));
        let is_due = *quiet >= LET_BE || is_its_own(model, view, *id);
        if is_due {
            due.push(*id);
        }
        !is_due
    });
    view.pushes.owed = owed;
    due.sort_unstable();
    for id in due {
        let of = PUSHES.iter().find(|(class, _)| class_is(model, id, class));
        let Some((_, property)) = of else {
            continue;
        };
        if let Some(now) = push(model, id, property) {
            view.pushes.told.insert(id, now);
        }
        sets.push((id, (*property).into()));
    }
}
