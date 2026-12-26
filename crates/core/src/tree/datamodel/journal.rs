//! The journals of changes: the host's own, and one for each that follows the tree.

use std::rc::Rc;

use super::{DataModel, InstanceId};

/// One change to the tree, as the journal records it; see
/// [`DataModel::record_changes`]. It says what changed and not what to: whoever reads
/// the journal reads the tree as it is by then.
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
        self.journal
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub(super) fn note(&mut self, change: impl FnOnce() -> TreeChange) {
        let followed = self.followed.get_mut();
        if self.journal.is_none() && followed.is_empty() {
            return;
        }
        let change = change();
        for changes in followed {
            if let Followed::Kept(all) = changes {
                if all.len() < MOST_FOLLOWED {
                    all.push(change.clone());
                } else {
                    *changes = Followed::Dropped;
                }
            }
        }
        if let Some(journal) = &mut self.journal {
            journal.push(change);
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
            *changes = Followed::Free;
        }
    }

    /// Empties a follower's journal, oldest first. `None` if it fell so far behind
    /// that its journal was dropped: it is to read the tree anew.
    pub fn changes_for(&self, follower: Follower) -> Option<Vec<TreeChange>> {
        let mut followed = self.followed.borrow_mut();
        match std::mem::replace(followed.get_mut(follower.0)?, Followed::Kept(Vec::new())) {
            Followed::Kept(changes) => Some(changes),
            Followed::Free | Followed::Dropped => None,
        }
    }

    /// Whether anything changed since a follower last read its journal.
    pub fn has_changes_for(&self, follower: Follower) -> bool {
        let followed = self.followed.borrow();
        !matches!(followed.get(follower.0), Some(Followed::Kept(changes)) if changes.is_empty())
    }
}
