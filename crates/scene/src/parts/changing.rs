//! What a character shows while its new clothes are still to come: the last it wore.
//!
//! A shirt or trousers are an image, and a surface whose image has not come is not drawn,
//! so a limb would be bare until then. The skin under them is of another colour as well, so
//! each limb changes in one go, its colour with its clothes, once all it is to wear is there.
//!
//! The [feed](crate::images::ImageFeed) fetches what is waited for. A tree that no feed
//! follows is drawn as it says.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use placewright_core::made::SCHEME;
use placewright_core::DataModel;
use placewright_render::Block;

use super::clothing;

/// The images of clothes that one tree waits for.
#[derive(Default)]
pub(crate) struct Changing {
    is_fed: Cell<bool>,
    waited: RefCell<BTreeSet<Arc<str>>>,
    /// Those that have come, or that cannot be had.
    settled: RefCell<HashSet<Arc<str>>>,
    /// Another number each time more have.
    revision: Cell<u64>,
}

impl Changing {
    pub(crate) fn of(model: &DataModel) -> Rc<Changing> {
        model.attached(model.root()).unwrap_or_default()
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Says that a feed follows the tree, and gives the images it is to fetch.
    pub(crate) fn begin(&self) -> Vec<Arc<str>> {
        self.is_fed.set(true);
        self.waited.borrow().iter().cloned().collect()
    }

    /// Hears which of those waited for have come, or never will.
    pub(crate) fn settle(&self, mut is_settled: impl FnMut(&Arc<str>) -> bool) {
        let mut waited = self.waited.borrow_mut();
        let before = waited.len();
        waited.retain(|name| {
            let is_settled = is_settled(name);
            if is_settled {
                self.settled.borrow_mut().insert(name.clone());
            }
            !is_settled
        });
        if waited.len() != before {
            self.revision.set(self.revision.get() + 1);
        }
    }

    /// Whether an image has still to come, which then is waited for. What the running game
    /// draws is there at once.
    fn lacks(&self, image: &Arc<str>) -> bool {
        let is_there = image.starts_with(SCHEME) || self.settled.borrow().contains(image);
        if !is_there {
            self.waited.borrow_mut().insert(image.clone());
        }
        !is_there
    }

    /// Has a limb go on showing what it last did if any of its clothes have still to come,
    /// and says whether it does.
    pub(crate) fn hold(&self, now: &mut Block, last: &Block) -> bool {
        let is_same = now.size == last.size
            && now.transparency == last.transparency
            && now.model.is_none()
            && last.model.is_none();
        if !self.is_fed.get() || !is_same {
            return false;
        }
        // All are looked at, so that all are asked for at once.
        let lacking = clothing::images(now).filter(|image| self.lacks(image));
        if lacking.count() == 0 {
            return false;
        }
        now.color = last.color;
        now.surfaces.clone_from(&last.surfaces);
        true
    }
}
