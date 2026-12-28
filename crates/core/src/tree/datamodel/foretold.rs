//! Events told before what they are about is done.
//!
//! A change queues its events when it is made, so a listener finds it made. Where a place
//! has events heard at once, some are to be heard while everything is still as it was:
//! `Destroying` and `DescendantRemoving`. The host queues those first with
//! [`foretell_destroy`](DataModel::foretell_destroy) or
//! [`foretell_move`](DataModel::foretell_move), lets the listeners run, makes the change,
//! which does not tell of them again, and ends with
//! [`foretold`](DataModel::foretold).

use super::{DataModel, InstanceId, Signal};
use crate::value::Value;

/// An event told already: whose, which, and the instance it was about.
type Told = (InstanceId, Signal, Option<InstanceId>);

/// The events told ahead of each change under way, the innermost last.
#[derive(Default)]
pub(super) struct Foretold(Vec<Vec<Told>>);

fn about(args: &[Value]) -> Option<InstanceId> {
    match args.first() {
        Some(Value::Instance(id)) => *id,
        _ => None,
    }
}

impl DataModel {
    /// Whether that event was told ahead of a change that is under way.
    pub(super) fn is_foretold(&self, id: InstanceId, signal: &Signal, args: &[Value]) -> bool {
        let mut told = self.foretold.0.iter().flatten();
        told.any(|(of, which, on)| *of == id && which == signal && *on == about(args))
    }

    /// Begins to tell ahead of a change. Each call is ended by one of
    /// [`foretold`](Self::foretold), once the change is made.
    pub fn foretell(&mut self) {
        self.foretold.0.push(Vec::new());
    }

    /// Queues an event of the change that [`foretell`](Self::foretell) began, which the
    /// change itself then does not tell of.
    pub fn foretell_event(&mut self, id: InstanceId, signal: &Signal, args: &[Value]) {
        if self.is_listened(id, signal) && !self.is_foretold(id, signal, args) {
            self.queue(id, signal, args);
            if let Some(told) = self.foretold.0.last_mut() {
                told.push((id, signal.clone(), about(args)));
            }
        }
    }

    /// Queues what is to be heard before an instance goes under another parent, or under
    /// none: `DescendantRemoving`, on every ancestor it leaves.
    pub fn foretell_move(&mut self, id: InstanceId, parent: Option<InstanceId>) {
        self.foretell();
        let allowed = self.inst(id).is_ok_and(|instance| {
            !instance.parent_locked && instance.parent.is_some() && instance.parent != parent
        });
        // A move that makes a cycle is refused.
        if allowed && !self.chain_from(parent).any(|ancestor| ancestor == id) {
            self.foretell_leaving(id, parent);
        }
    }

    /// Queues what is to be heard before an instance is destroyed: `Destroying`, on it and
    /// on all that is under it, and `DescendantRemoving` on every ancestor.
    pub fn foretell_destroy(&mut self, id: InstanceId) {
        self.foretell();
        self.foretell_destroying(id);
    }

    /// As [`foretell_destroy`](Self::foretell_destroy), for one of several events of the
    /// change that [`foretell`](Self::foretell) began.
    pub fn foretell_destroying(&mut self, id: InstanceId) {
        if id == self.root || self.is_destroyed(id) != Ok(false) {
            return;
        }
        for instance in self.subtree(id, false) {
            self.foretell_event(instance, &Signal::Destroying, &[]);
        }
        self.foretell_leaving(id, None);
    }

    fn foretell_leaving(&mut self, id: InstanceId, parent: Option<InstanceId>) {
        let kept: Vec<InstanceId> = self.chain_from(parent).collect();
        let from = self.inst(id).ok().and_then(|instance| instance.parent);
        let lost: Vec<InstanceId> = self
            .chain_from(from)
            .filter(|ancestor| !kept.contains(ancestor))
            .filter(|ancestor| self.is_listened(*ancestor, &Signal::DescendantRemoving))
            .collect();
        if lost.is_empty() {
            return;
        }
        for instance in self.subtree(id, false) {
            let args = [Value::Instance(Some(instance))];
            for ancestor in &lost {
                self.foretell_event(*ancestor, &Signal::DescendantRemoving, &args);
            }
        }
    }

    /// The change last told ahead of is made, or was refused.
    pub fn foretold(&mut self) {
        self.foretold.0.pop();
    }
}
