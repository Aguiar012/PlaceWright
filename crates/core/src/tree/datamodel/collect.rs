//! Finding the destroyed instances that nothing can reach any more, a few at a time.
//!
//! The tree counts how many properties name each instance. A destroyed one that no property
//! names and that its host does not use is garbage. So is one that only others such name,
//! round in a circle too: a [`Collector`] goes from an instance to all that it names, and
//! what is named from nowhere else, and used by nobody, goes with it.

use std::collections::VecDeque;

use rustc_hash::FxHashMap;

use super::{DataModel, InstanceId};
use crate::value::Value;

/// The most instances looked at together. A circle of more is never let go.
const MOST_TOGETHER: usize = 1024;

/// How far a collector is with an instance.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stage {
    /// It waits to be looked at.
    waits: bool,
    /// It was destroyed long enough ago.
    due: bool,
}

/// What happened to destroyed instances since the collector last looked.
#[derive(Debug, Default)]
pub(super) struct LetGo {
    pub(super) destroyed: Vec<InstanceId>,
    /// Those that are due and that the last property let go of.
    unnamed: Vec<InstanceId>,
}

/// Finds the destroyed instances of one tree that can be [released](DataModel::release).
/// There is one for a tree at most.
#[derive(Debug, Default)]
pub struct Collector {
    /// What is to be looked at and from when on, the soonest first.
    waiting: VecDeque<(f64, InstanceId)>,
}

/// An instance that is looked at with others.
struct Seen {
    id: InstanceId,
    /// How many times those looked at name it.
    named: u32,
    kept: bool,
}

/// Instances looked at together, in the order they were found.
#[derive(Default)]
struct Together {
    all: Vec<Seen>,
    at: FxHashMap<InstanceId, usize>,
}

impl Together {
    /// The place of an instance, which is added if it is new.
    fn place(&mut self, id: InstanceId) -> usize {
        *self.at.entry(id).or_insert_with(|| {
            self.all.push(Seen {
                id,
                named: 0,
                kept: false,
            });
            self.all.len() - 1
        })
    }
}

impl Collector {
    /// One for a tree, which from now on is told of what is destroyed there.
    pub fn new(model: &mut DataModel) -> Self {
        model.let_go.get_or_insert_default();
        Collector::default()
    }

    /// How many destroyed instances wait to be looked at.
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Looks at about `most` instances of those that were destroyed `after` seconds before
    /// `now`, and finds the ones that can go: in groups that are let go as a whole. What
    /// cannot go yet is looked at again after as long.
    ///
    /// `is_used` says whether the host has a use for an instance that no property tells
    /// of. Whoever is given a group [frees](Self::free) it before anything else is done to
    /// the tree.
    pub fn find(
        &mut self,
        model: &mut DataModel,
        (now, after): (f64, f64),
        most: usize,
        is_used: impl Fn(&DataModel, InstanceId) -> bool,
    ) -> Vec<Vec<InstanceId>> {
        let Some(let_go) = &mut model.let_go else {
            return Vec::new();
        };
        let mut unnamed = std::mem::take(&mut let_go.unnamed);
        for id in std::mem::take(&mut let_go.destroyed) {
            self.wait(model, id, now + after);
        }
        let mut found = Vec::new();
        let mut looked = 0;
        while looked < most {
            let id = match unnamed.pop() {
                Some(id) => id,
                None => match self.waiting.front() {
                    Some((from, id)) if *from <= now => {
                        let id = *id;
                        self.waiting.pop_front();
                        if let Ok(instance) = model.inst_mut(id) {
                            instance.stage = Stage {
                                waits: false,
                                due: true,
                            };
                        }
                        id
                    }
                    _ => break,
                },
            };
            looked += 1;
            if !model.contains(id) {
                continue;
            }
            let (group, count) = model.unreachable_from(id, &is_used);
            looked += count;
            if group.is_empty() {
                self.wait(model, id, now + after);
            } else {
                found.push(group);
            }
        }
        // The rest have their turn next.
        if let Some(let_go) = &mut model.let_go {
            let_go.unnamed.append(&mut unnamed);
        }
        found
    }

    fn wait(&mut self, model: &mut DataModel, id: InstanceId, from: f64) {
        if let Ok(instance) = model.inst_mut(id) {
            if !std::mem::replace(&mut instance.stage.waits, true) {
                self.waiting.push_back((from, id));
            }
        }
    }

    /// Frees a group, and gives those of it that were still there.
    pub fn free(model: &mut DataModel, mut group: Vec<InstanceId>) -> Vec<InstanceId> {
        for id in &group {
            // One that was put under a destroyed one is not destroyed itself. Fails only
            // for one that is gone.
            let _ = model.destroy(*id);
        }
        group.retain(|id| model.release(*id).is_ok());
        group
    }
}

impl DataModel {
    /// Counts one more property that names an instance.
    pub(super) fn now_named(&mut self, target: InstanceId) {
        if let Ok(instance) = self.inst_mut(target) {
            instance.named = instance.named.saturating_add(1);
        }
    }

    /// A property no longer has a value: if that named an instance, it is one fewer.
    pub(super) fn no_longer_named(&mut self, value: &Value) {
        let Value::Instance(Some(target)) = value else {
            return;
        };
        let Ok(instance) = self.inst_mut(*target) else {
            return;
        };
        instance.named = instance.named.saturating_sub(1);
        if instance.named == 0 && instance.destroyed && instance.stage.due {
            if let Some(let_go) = &mut self.let_go {
                let_go.unnamed.push(*target);
            }
        }
    }

    /// Whether an instance is due to be let go, or is under one that is.
    fn is_due(&self, id: InstanceId) -> bool {
        let mut at = self.inst(id);
        while let Ok(instance) = at {
            match instance.parent {
                Some(parent) => at = self.inst(parent),
                None => return instance.destroyed && instance.stage.due,
            }
        }
        false
    }

    /// The instances that can be reached from one and from nowhere else, with it first, and
    /// how many were looked at. None if it is itself in use.
    fn unreachable_from(
        &self,
        start: InstanceId,
        is_used: &impl Fn(&DataModel, InstanceId) -> bool,
    ) -> (Vec<InstanceId>, usize) {
        if is_used(self, start) {
            return (Vec::new(), 0);
        }
        let mut together = Together::default();
        together.place(start);
        let mut next = 0;
        while let Some(id) = together.all.get(next).map(|seen| seen.id) {
            if together.all.len() > MOST_TOGETHER {
                // One that nothing names can go by itself, and others after it.
                let alone = self.inst(start).is_ok_and(|instance| {
                    instance.named == 0 && instance.parent.is_none() && instance.children.is_empty()
                });
                let group = if alone { vec![start] } else { Vec::new() };
                return (group, next);
            }
            if next > 0 && is_used(self, id) {
                together.all[next].kept = true;
            } else if let Ok(instance) = self.inst(id) {
                for (_, value) in instance.properties.iter() {
                    if let Value::Instance(Some(target)) = value {
                        if self.is_due(*target) {
                            let at = together.place(*target);
                            together.all[at].named += 1;
                        }
                    }
                }
                // One is found through its parent, and its parent through it.
                for other in instance.children.iter().copied().chain(instance.parent) {
                    together.place(other);
                }
            }
            next += 1;
        }
        // What is in use, or named from elsewhere, keeps what can be reached from it.
        let mut keeping = Vec::new();
        for (at, seen) in together.all.iter_mut().enumerate() {
            let named = self.inst(seen.id).map_or(0, |instance| instance.named);
            seen.kept |= named > seen.named;
            if seen.kept {
                keeping.push(at);
            }
        }
        while let Some(at) = keeping.pop() {
            let Ok(instance) = self.inst(together.all[at].id) else {
                continue;
            };
            let named = instance
                .properties
                .iter()
                .filter_map(|(_, value)| match value {
                    Value::Instance(target) => *target,
                    _ => None,
                });
            let near = instance.children.iter().copied().chain(instance.parent);
            for other in named.chain(near) {
                if let Some(other) = together.at.get(&other).copied() {
                    if !std::mem::replace(&mut together.all[other].kept, true) {
                        keeping.push(other);
                    }
                }
            }
        }
        if together.all[0].kept {
            return (Vec::new(), next);
        }
        let free = together.all.iter().filter(|seen| !seen.kept);
        (free.map(|seen| seen.id).collect(), next)
    }
}
