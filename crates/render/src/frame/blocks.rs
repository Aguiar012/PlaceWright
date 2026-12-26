//! The blocks of a frame, each known by a stamp, so that what is made of them is made
//! again only for those that changed since the last frame.

use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::{Block, Model, Transform};

/// Where bones are, by name.
type Bones = Vec<(Arc<str>, Transform)>;

/// The blocks of a frame. They read as a slice. Each has a stamp no other block ever has
/// unless it is a copy, so blocks of one stamp are the same; one that is changed gets a new
/// one. Cloning them copies none.
#[derive(Clone, Debug, Default)]
pub struct Blocks(Arc<Held>);

#[derive(Clone, Debug, Default)]
struct Held {
    blocks: Vec<Block>,
    stamps: Vec<u64>,
}

/// Blocks taken off the end of others, for [`Blocks::extend_as`].
pub struct Tail(Vec<Block>, Vec<u64>);

fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Blocks {
    fn held(&mut self) -> &mut Held {
        Arc::make_mut(&mut self.0)
    }

    /// The stamp of each.
    pub fn stamps(&self) -> &[u64] {
        &self.0.stamps
    }

    pub fn push(&mut self, block: Block) {
        let held = self.held();
        held.blocks.push(block);
        held.stamps.push(stamp());
    }

    /// Puts a block in the place of another. One that is as the other was changes nothing.
    pub fn set(&mut self, at: usize, block: Block) {
        if self.get(at).is_none_or(|old| *old == block) {
            return;
        }
        let held = self.held();
        held.blocks[at] = block;
        held.stamps[at] = stamp();
    }

    /// Moves a block, and bends its mesh by these bones of its own and by these limbs, where they
    /// are given. One that is left as it was changes nothing.
    pub fn bend(&mut self, at: usize, to: Transform, pose: Option<Bones>, limbs: Option<Bones>) {
        let Some(old) = self.get(at) else {
            return;
        };
        let model = old.model.as_deref();
        let same = |held: fn(&Model) -> &Bones, given: &Option<Bones>| match (model, given) {
            (Some(model), Some(given)) => held(model) == given,
            _ => true,
        };
        if old.transform == to && same(|of| &of.pose, &pose) && same(|of| &of.limbs, &limbs) {
            return;
        }
        let held = self.held();
        let block = &mut held.blocks[at];
        block.transform = to;
        if let Some(model) = &mut block.model {
            model.pose = pose.unwrap_or_else(|| std::mem::take(&mut model.pose));
            model.limbs = limbs.unwrap_or_else(|| std::mem::take(&mut model.limbs));
        }
        held.stamps[at] = stamp();
    }

    /// Takes a block out, and puts the last in its place.
    pub fn swap_remove(&mut self, at: usize) {
        let held = self.held();
        held.blocks.swap_remove(at);
        held.stamps.swap_remove(at);
    }

    /// Takes off those from `at` on.
    pub fn split_off(&mut self, at: usize) -> Tail {
        if at >= self.len() {
            return Tail(Vec::new(), Vec::new());
        }
        let held = self.held();
        Tail(held.blocks.split_off(at), held.stamps.split_off(at))
    }

    /// Adds blocks after the others. Each that is as the one in its place in `tail` was
    /// is known as that.
    pub fn extend_as(&mut self, tail: &Tail, blocks: Vec<Block>) {
        let held = self.held();
        for (at, block) in blocks.into_iter().enumerate() {
            let same = tail.0.get(at) == Some(&block);
            held.stamps.push(if same { tail.1[at] } else { stamp() });
            held.blocks.push(block);
        }
    }

    pub fn clear(&mut self) {
        *self = Blocks::default();
    }

    /// The blocks, as a list to do as one likes with.
    pub fn into_vec(self) -> Vec<Block> {
        Arc::unwrap_or_clone(self.0).blocks
    }
}

impl Deref for Blocks {
    type Target = [Block];

    fn deref(&self) -> &[Block] {
        &self.0.blocks
    }
}

impl PartialEq for Blocks {
    fn eq(&self, other: &Blocks) -> bool {
        self.0.stamps == other.0.stamps || self.0.blocks == other.0.blocks
    }
}

impl From<Vec<Block>> for Blocks {
    fn from(blocks: Vec<Block>) -> Blocks {
        let stamps = blocks.iter().map(|_| stamp()).collect();
        Blocks(Arc::new(Held { blocks, stamps }))
    }
}

impl FromIterator<Block> for Blocks {
    fn from_iter<I: IntoIterator<Item = Block>>(blocks: I) -> Blocks {
        blocks.into_iter().collect::<Vec<Block>>().into()
    }
}
