//! The journals of changes: the host's own, and one for each that follows the tree.

use std::rc::Rc;

use super::{DataModel, InstanceId, PLACES};

/// One change to the tree, as the journal records it; see
/// [`DataModel::record_changes`]. It says what changed and not what to: whoever reads
/// the journal reads the tree as it is by then. So what is moved again and again before a
/// journal is read is in it once: another change of a `CFrame` or a `Transform` is not
/// recorded while the last is still to be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeChange {
    /// A stored property took another value, under exactly this name: the name
    /// [`DataModel::properties`] lists it by. `Name` is recorded too.
    Property {
        /// The instance.
        id: InstanceId,
        /// The stored property.
        property: Rc<str>,
    },
    /// An instance went under another parent, or under none. A destroyed instance
    /// and each of its descendants is recorded as going under none.
    Parent {
        /// The instance.
        id: InstanceId,
        /// The parent it had before.
        from: Option<InstanceId>,
    },
}

/// Names the journal of one that [follows](DataModel::follow) the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follower(usize);

/// The journal of one follower.
pub(super) enum Followed {
    /// Its follower left: another may have it.
    Free,
    /// Its follower fell too far behind.
    Dropped,
    Kept(Vec<TreeChange>),
}

/// The most changes kept for a follower that does not read them.
const MOST_FOLLOWED: usize = 1 << 20;

/// The bit of the host's journal among those that hold a change of an instance's place.
/// Each follower has the bit of its number, and those past the last have none.
const OF_HOST: u32 = 1 << 31;

fn bit_of(follower: usize) -> u32 {
    if follower < 31 {
        1 << follower
    } else {
        0
    }
}

/// Which of the [`PLACES`] a property is.
fn place_of(property: &str) -> Option<usize> {
    PLACES.iter().position(|place| *place == property)
}

impl DataModel {
    /// Starts keeping a journal of every change to the tree: each stored property
    /// that takes another value and each instance that moves, in the order they
    /// happen. A change is recorded however it was made, with its events or
    /// [quietly](Self::set_quietly). Whoever asked for the journal empties it with
    /// [`take_changes`](Self::take_changes); it grows until then.
    pub fn record_changes(&mut self) {
        self.journal.get_or_insert_with(Vec::new);
    }

    /// Empties the journal: the changes since it was last taken, oldest first.
    /// Empty if no journal is kept.
    pub fn take_changes(&mut self) -> Vec<TreeChange> {
        let changes = self.journal.as_mut().map(std::mem::take);
        let changes = changes.unwrap_or_default();
        self.no_longer_hold(&changes, OF_HOST);
        changes
    }

    /// Records a change that is no property's.
    pub(super) fn note(&mut self, change: impl FnOnce() -> TreeChange) {
        if self.journal.is_some() || !self.followed.get_mut().is_empty() {
            self.record(change(), 0);
        }
    }

    /// Records that a stored property changed.
    pub(super) fn note_property(&mut self, id: InstanceId, property: &Rc<str>) {
        if self.journal.is_none() && self.followed.get_mut().is_empty() {
            return;
        }
        let change = TreeChange::Property {
            id,
            property: property.clone(),
        };
        let Some(place) = place_of(property) else {
            self.record(change, 0);
            return;
        };
        let held = |model: &DataModel| model.inst(id).map_or(0, |i| i.marks.held[place].get());
        let holding = self.record(change, held(self));
        if let Ok(instance) = self.inst(id) {
            instance.marks.held[place].set(held(self) | holding);
        }
    }

    /// Puts a change in every journal but those of `but`, and returns the bits of those
    /// it was put in.
    fn record(&mut self, change: TreeChange, but: u32) -> u32 {
        let mut put = 0;
        let mut dropped = Vec::new();
        for (at, changes) in self.followed.get_mut().iter_mut().enumerate() {
            let bit = bit_of(at);
            match changes {
                Followed::Kept(all) if but & bit == 0 => {
                    if all.len() < MOST_FOLLOWED {
                        all.push(change.clone());
                        put |= bit;
                    } else {
                        dropped.push((std::mem::take(all), bit));
                        *changes = Followed::Dropped;
                    }
                }
                _ => {}
            }
        }
        if let Some(journal) = self.journal.as_mut().filter(|_| but & OF_HOST == 0) {
            journal.push(change);
            put |= OF_HOST;
        }
        for (changes, bit) in dropped {
            self.no_longer_hold(&changes, bit);
        }
        put
    }

    /// Has the places among changes that a journal held recorded in it again.
    fn no_longer_hold(&self, changes: &[TreeChange], bit: u32) {
        for change in changes {
            let TreeChange::Property { id, property } = change else {
                continue;
            };
            let Some(place) = place_of(property) else {
                continue;
            };
            if let Ok(instance) = self.inst(*id) {
                let held = &instance.marks.held[place];
                held.set(held.get() & !bit);
            }
        }
    }

    /// Starts a journal of its own for one that keeps something made from the tree,
    /// beside the [one journal](Self::record_changes) of the host: every change from
    /// now on, for [`changes_for`](Self::changes_for).
    pub fn follow(&self) -> Follower {
        let mut followed = self.followed.borrow_mut();
        let free = |one: &Followed| matches!(one, Followed::Free);
        let at = followed.iter().position(free).unwrap_or(followed.len());
        if at == followed.len() {
            followed.push(Followed::Free);
        }
        followed[at] = Followed::Kept(Vec::new());
        Follower(at)
    }

    /// Keeps no more changes for a follower.
    pub fn unfollow(&self, follower: Follower) {
        if let Some(changes) = self.followed.borrow_mut().get_mut(follower.0) {
            if let Followed::Kept(last) = std::mem::replace(changes, Followed::Free) {
                self.no_longer_hold(&last, bit_of(follower.0));
            }
        }
    }

    /// Empties a follower's journal, oldest first. `None` if it fell so far behind
    /// that its journal was dropped: it is to read the tree anew.
    pub fn changes_for(&self, follower: Follower) -> Option<Vec<TreeChange>> {
        let mut followed = self.followed.borrow_mut();
        match std::mem::replace(followed.get_mut(follower.0)?, Followed::Kept(Vec::new())) {
            Followed::Kept(changes) => {
                self.no_longer_hold(&changes, bit_of(follower.0));
                Some(changes)
            }
            Followed::Free | Followed::Dropped => None,
        }
    }

    /// Whether anything changed since a follower last read its journal.
    pub fn has_changes_for(&self, follower: Follower) -> bool {
        let followed = self.followed.borrow();
        !matches!(followed.get(follower.0), Some(Followed::Kept(changes)) if changes.is_empty())
    }
}
