//! Where a frame's meshes are laid out for the device, kept from frame to frame: only what
//! belongs to blocks that changed is laid out again, and only that is sent.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::ops::Range;
use std::sync::Arc;

use rustc_hash::FxHashMap as HashMap;

use crate::device::make::bytes;
use crate::lighting::shadow::{Moved, Moves, Those};
use crate::math::Mat4;
use crate::models::level::{Going, Sight, Steps};
use crate::models::model_painter::Stand;
use crate::models::model_pipelines::{instance_buffer, Variant, INSTANCE_FLOATS};

/// What the meshes one call to the device draws have in common. In order, these are the
/// order the calls are made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    /// Its pass comes first, being the first of what this has.
    pub(super) variant: Variant,
    /// 0 for the mesh itself, then the images on its faces from the lowest up.
    pub(super) order: u32,
    pub(super) mesh: u32,
    /// Which level of detail of it, 0 the fullest.
    pub(super) level: usize,
    pub(super) look: u32,
}

/// One part's mesh in a frame, or an image on a face of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Item {
    /// Its place among the frame's blocks.
    pub(super) block: usize,
    /// The box round it in the world.
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
    /// The shadow it casts, if it casts one.
    pub(super) casts: Option<Shadow>,
    /// Whether it is in the shadow maps alone.
    pub(super) unseen: bool,
    /// How many times as large as its mesh it is, along the side where that is most.
    pub(super) scale: f32,
    /// The mark of the highlight it is in, or 0.
    pub(super) mark: u32,
}

/// The shadow a mesh casts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shadow {
    /// A key of its shape and its place, whatever level of detail made here it is drawn at.
    pub(super) key: u64,
    /// How far that level strays from the full mesh, in studs.
    pub(super) strays: f32,
}

/// Something to lay out: an item, with what the device is told of it.
pub(super) struct Laid {
    pub(super) key: Key,
    pub(super) item: Item,
    pub(super) instance: [f32; INSTANCE_FLOATS],
}

/// What a mesh's level of detail goes by.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
    pub(super) steps: Steps,
    pub(super) level: usize,
    /// How far the eye will have gone before the level can be another, as
    /// [`Going`] counts it.
    pub(super) until: f64,
}

/// One call to the device.
#[derive(Clone)]
pub(super) struct Draw {
    pub(super) key: Key,
    pub(super) instances: Range<u32>,
    /// The most any of them is as large as the mesh.
    pub(super) scale: f32,
    /// Whether each is [large](LARGE) on the picture.
    pub(super) large: bool,
}

/// The items of one key, side by side among the instances from `start`, where there is
/// room for `room` of them.
struct Batch {
    key: Key,
    start: usize,
    room: usize,
    items: Vec<Item>,
    /// The layout's `turn` when an item of it last changed.
    changed: u64,
}

/// A square of the world seen from above, with the blocks whose middles are in it.
struct Cell {
    /// A box that holds them, and may be wider.
    low: [f32; 3],
    high: [f32; 3],
    blocks: Vec<usize>,
}

/// How wide a cell is, in studs.
const CELL: f32 = 64.0;

/// What is in view of the items of one batch.
struct Part {
    batch: usize,
    /// Where they are among what the device is told, and how many there is room for.
    start: usize,
    room: usize,
    draws: Vec<Draw>,
}

/// Where an item is: its batch, and its place in that.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    batch: usize,
    at: usize,
}

/// How many pixels across a mesh is that is large on the picture. What an image cuts out of
/// one is worth a draw of its depth alone first; of a smaller one the corners cost more than the
/// light on what is hidden.
const LARGE: f32 = 64.0;

/// What is in view of a picture, side by side as the device is told of it. While the view stays
/// the same only what changed in it is gathered and sent again. It holds one view a frame.
#[derive(Default)]
pub(super) struct InView {
    of: Option<(Mat4, Sight)>,
    /// The layout's `shape` and `turn` it was gathered at.
    shape: u64,
    turn: u64,
    told: Vec<f32>,
    parts: Vec<Part>,
    pub(super) draws: Vec<Draw>,
    /// The instances to send.
    changed: Vec<Range<usize>>,
    buffer: Option<wgpu::Buffer>,
    room: usize,
}

impl InView {
    /// Sends the device what changed, and gives the buffer it is all in.
    pub(super) fn send(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<wgpu::Buffer> {
        let count = self.told.len() / INSTANCE_FLOATS;
        if self.buffer.is_none() || count > self.room {
            self.room = (count * 2).max(256);
            self.buffer = Some(instance_buffer(device, self.room));
            self.changed.clear();
            self.changed.push(0..count);
        }
        let buffer = self.buffer.clone()?;
        for run in self.changed.drain(..).filter(|run| !run.is_empty()) {
            let told = &self.told[run.start * INSTANCE_FLOATS..run.end * INSTANCE_FLOATS];
            let offset = (run.start * INSTANCE_FLOATS * 4) as u64;
            queue.write_buffer(&buffer, offset, &bytes(told));
        }
        Some(buffer)
    }
}

/// The least room a batch is given.
const LEAST_ROOM: usize = 4;

/// How many instances that did not change are sent along to make one write of two.
const NEAR: usize = 16;

/// For how many turns a block that moved is held to be about to move again.
const RESTLESS: u64 = 120;

/// The stamp of no block.
const NONE: u64 = 0;

#[derive(Default)]
pub(super) struct Layout {
    /// The stamp of the block each place was last looked at for, and what became of it.
    looked: Vec<u64>,
    stands: Vec<Stand>,
    /// The places of those that stand as blocks or are seen through, which are planned anew
    /// each frame.
    pub(super) plain: BTreeSet<usize>,
    /// The stamp of the block each place was last laid out for, and its mark.
    laid: Vec<u64>,
    marks: Vec<u32>,
    places: Vec<Vec<Place>>,
    /// What decides the level each is drawn at, of those that have some to choose from.
    reach: HashMap<usize, Reach>,
    /// When each of those is to be looked at again, the bits of its `until`, the soonest first.
    /// One that has another by now is passed over.
    again: BinaryHeap<Reverse<(u64, usize)>>,
    pub(super) going: Going,
    /// Those whose bones are told anew each frame.
    posed: BTreeSet<usize>,
    /// The places of the blocks that name each mesh and image. Some may no longer.
    users: HashMap<Arc<str>, Vec<usize>>,
    /// A key of the names each place is noted under, and how many notes there are.
    named: Vec<u64>,
    notes: usize,
    /// Every variant a block here has been drawn with.
    pub(super) variants: BTreeSet<Variant>,
    batches: Vec<Batch>,
    order: BTreeMap<Key, usize>,
    /// What the device is told of each instance, and how many of them there is room for
    /// that no batch has any more.
    data: Vec<f32>,
    lost: usize,
    /// The instances to send.
    changed: Vec<usize>,
    all_changed: bool,
    buffer: Option<wgpu::Buffer>,
    room: usize,
    casting: usize,
    marked: usize,
    moves: Moves,
    /// The blocks whose shadows moved lately, and at which `turn` each last did.
    restless: HashMap<usize, u64>,
    cells: HashMap<[i32; 2], Cell>,
    /// Which cell each place's block is in, if it is laid out.
    homes: Vec<Option<[i32; 2]>>,
    /// Counts the times something was laid out.
    turn: u64,
    /// Changes when a batch comes or they are put in another order.
    shape: u64,
    /// Changes whenever one of the blocks of `plain` does.
    plain_changes: u64,
    pub(super) view: InView,
}

/// The least box round two.
fn join(a: ([f32; 3], [f32; 3]), b: ([f32; 3], [f32; 3])) -> ([f32; 3], [f32; 3]) {
    (
        [0, 1, 2].map(|i| a.0[i].min(b.0[i])),
        [0, 1, 2].map(|i| a.1[i].max(b.1[i])),
    )
}

impl Layout {
    /// Takes in what stamps the blocks now have, and gives the places of those not looked
    /// at since they changed.
    pub(super) fn follow(&mut self, stamps: &[u64]) -> Vec<usize> {
        let count = stamps.len();
        if count < self.looked.len() {
            // What was looked at in this turn does not have them gone yet.
            self.turn += 1;
            for gone in count..self.laid.len() {
                self.settle(gone, &[]);
            }
            self.reach.retain(|at, _| *at < count);
            self.posed.split_off(&count);
            self.plain_changes += u64::from(!self.plain.split_off(&count).is_empty());
        }
        if self.notes > 8 * count + 1024 {
            // Mostly of blocks that are no more.
            self.users.clear();
            self.notes = 0;
            self.named.clear();
            self.looked.clear();
        }
        if *self.looked == *stamps {
            return Vec::new();
        }
        self.looked.resize(count, NONE);
        self.laid.resize(count, NONE);
        self.named.resize(count, 0);
        self.marks.resize(count, 0);
        self.stands.resize(count, Stand::Block);
        self.places.resize_with(count, Vec::new);
        self.homes.resize(count, None);
        let now = stamps.iter().zip(&mut self.looked).enumerate();
        now.filter(|(_, (stamp, looked))| stamp != looked)
            .map(|(at, (stamp, looked))| {
                *looked = *stamp;
                at
            })
            .collect()
    }

    /// Notes what becomes of a block just looked at.
    pub(super) fn stands(&mut self, at: usize, stand: Stand) {
        self.stands[at] = stand;
        let changed = if matches!(stand, Stand::Block | Stand::Clear) {
            self.plain.insert(at);
            true
        } else {
            self.plain.remove(&at)
        };
        self.plain_changes += u64::from(changed);
    }

    /// A number that changes whenever a block of `plain` does, or which of them there are.
    pub(super) fn plain_changes(&self) -> u64 {
        self.plain_changes
    }

    /// What becomes of the block at a place.
    pub(super) fn stand(&self, at: usize) -> Stand {
        self.stands.get(at).copied().unwrap_or(Stand::Block)
    }

    /// Notes the names of what a block is drawn by, known by `key`, to look at it again
    /// when one of them is given.
    pub(super) fn note<'n>(
        &mut self,
        at: usize,
        key: u64,
        names: impl Iterator<Item = &'n Arc<str>>,
    ) {
        if self.named[at] == key {
            return;
        }
        self.named[at] = key;
        for name in names {
            self.notes += 1;
            match self.users.get_mut(name) {
                Some(users) => users.push(at),
                None => {
                    self.users.insert(Arc::clone(name), vec![at]);
                }
            }
        }
    }

    /// Has the blocks that name a mesh or an image looked at and laid out again.
    pub(super) fn touch(&mut self, name: &str) {
        for at in self.users.get(name).into_iter().flatten() {
            if let (Some(looked), Some(laid)) = (self.looked.get_mut(*at), self.laid.get_mut(*at)) {
                (*looked, *laid) = (NONE, NONE);
            }
        }
    }

    /// The places to lay out again, in order: those of blocks that changed or are marked
    /// otherwise, those with bones, and those `another` says are at another level of detail. It is
    /// asked of those the eye has gone far enough for, having gone so far.
    pub(super) fn due(
        &mut self,
        stamps: &[u64],
        marks: &[u32],
        gone: f64,
        mut another: impl FnMut(&mut Reach) -> bool,
    ) -> Vec<usize> {
        let mut due: Vec<usize> = Vec::new();
        if *self.laid != *stamps {
            for (at, (stamp, laid)) in stamps.iter().zip(&mut self.laid).enumerate() {
                if stamp != laid {
                    *laid = *stamp;
                    due.push(at);
                }
            }
        }
        if !(marks.is_empty() && self.marked == 0) {
            for (at, held) in self.marks.iter_mut().enumerate() {
                let mark = marks.get(at).copied().unwrap_or(0);
                if *held != mark {
                    *held = mark;
                    due.push(at);
                }
            }
        }
        if gone == f64::INFINITY || self.again.len() > 2 * self.reach.len() + 64 {
            // Each is looked at, or most of what is noted is of what has changed since.
            self.again.clear();
            for (at, reach) in &mut self.reach {
                if gone >= reach.until && another(reach) {
                    due.push(*at);
                }
                self.again.push(Reverse((reach.until.to_bits(), *at)));
            }
        } else {
            let mut looked = Vec::new();
            while let Some(Reverse((until, at))) = self.again.peek().copied() {
                // Numbers that are not below zero are in the order of their bits.
                if until > gone.to_bits() {
                    break;
                }
                self.again.pop();
                let Some(reach) = self.reach.get_mut(&at) else {
                    continue;
                };
                if reach.until.to_bits() != until {
                    continue;
                }
                if another(reach) {
                    due.push(at);
                }
                looked.push(Reverse((reach.until.to_bits(), at)));
            }
            self.again.extend(looked);
        }
        due.extend(&self.posed);
        due.sort_unstable();
        due.dedup();
        due
    }

    /// Notes what a block's level of detail goes by, if it has more than one, and whether
    /// its bones are told each frame.
    pub(super) fn keep(&mut self, at: usize, reach: Option<Reach>, posed: bool) {
        match reach {
            Some(reach) => {
                self.again.push(Reverse((reach.until.to_bits(), at)));
                self.reach.insert(at, reach);
            }
            None => {
                self.reach.remove(&at);
            }
        }
        if posed {
            self.posed.insert(at);
        } else {
            self.posed.remove(&at);
        }
    }

    /// Puts what draws a block in the place of what did.
    pub(super) fn settle(&mut self, block: usize, laid: &[Laid]) {
        self.shade(block, laid);
        self.house(block, laid);
        let Some(places) = self.places.get_mut(block) else {
            return;
        };
        let places = std::mem::take(places);
        let alike = places.len() == laid.len()
            && places
                .iter()
                .zip(laid)
                .all(|(place, laid)| self.batches[place.batch].key == laid.key);
        if alike {
            for (place, laid) in places.iter().zip(laid) {
                self.replace(*place, laid);
            }
            self.places[block] = places;
            return;
        }
        // From the last, as one taken out may move another of the same block.
        self.places[block] = places;
        while let Some(place) = self.places[block].pop() {
            self.take(place);
        }
        for laid in laid {
            let place = self.put(laid);
            self.places[block].push(place);
        }
    }

    /// Notes how the shadows change as `laid` takes the place of what draws a block.
    fn shade(&mut self, block: usize, laid: &[Laid]) {
        let places = self.places.get(block).into_iter().flatten();
        let items = places.map(|place| &self.batches[place.batch].items[place.at]);
        let old = items.filter(|item| item.casts.is_some());
        let new = laid.iter().map(|laid| &laid.item);
        let mut new = new.filter(|item| item.casts.is_some());
        let mut pairs: Vec<(Option<&Item>, Option<&Item>)> =
            old.map(|old| (Some(old), new.next())).collect();
        pairs.extend(new.map(|new| (None, Some(new))));
        let was = self.restless.contains_key(&block);
        let moved = pairs.iter().any(|(old, new)| match (old, new) {
            (Some(old), Some(new)) => old.casts.map(|one| one.key) != new.casts.map(|one| one.key),
            _ => false,
        });
        if moved {
            self.restless.insert(block, self.turn);
        }
        let mut moves = Vec::new();
        for (old, new) in pairs {
            let strays = match (old.and_then(|one| one.casts), new.and_then(|one| one.casts)) {
                // What begins to move leaves what stands still with all it casts.
                (Some(old), Some(new)) if old == new && (was || !moved) => continue,
                (Some(old), Some(new)) if old.key == new.key && !moved => {
                    old.strays.max(new.strays)
                }
                _ => f32::INFINITY,
            };
            for item in old.into_iter().chain(new) {
                let (low, high) = (item.low, item.high);
                moves.push(Moved {
                    low,
                    high,
                    strays,
                    still: !was,
                });
            }
        }
        moves.into_iter().for_each(|moved| self.moves.push(moved));
    }

    /// Puts a block that `laid` is to draw in the cell it is over.
    fn house(&mut self, block: usize, laid: &[Laid]) {
        let Some(home) = self.homes.get_mut(block) else {
            return;
        };
        let boxes = laid.iter().map(|laid| (laid.item.low, laid.item.high));
        let round = boxes.reduce(join);
        let next = round.map(|(low, high)| {
            [0, 2].map(|axis| ((low[axis] + high[axis]) / 2.0 / CELL).floor() as i32)
        });
        let last = std::mem::replace(home, next);
        if let Some(last) = last.filter(|_| last != next) {
            if let Some(cell) = self.cells.get_mut(&last) {
                cell.blocks.retain(|one| *one != block);
                if cell.blocks.is_empty() {
                    self.cells.remove(&last);
                }
            }
        }
        let (Some(next), Some((low, high))) = (next, round) else {
            return;
        };
        let cell = self.cells.entry(next).or_insert_with(|| Cell {
            low,
            high,
            blocks: Vec::new(),
        });
        (cell.low, cell.high) = join((cell.low, cell.high), (low, high));
        if last != Some(next) {
            cell.blocks.push(block);
        }
    }

    fn replace(&mut self, place: Place, laid: &Laid) {
        let turn = self.turn;
        let batch = &mut self.batches[place.batch];
        let slot = batch.start + place.at;
        let old = std::mem::replace(&mut batch.items[place.at], laid.item);
        let told = &mut self.data[slot * INSTANCE_FLOATS..][..INSTANCE_FLOATS];
        let same = *told == laid.instance;
        if !same || old != laid.item {
            batch.changed = turn;
        }
        if !same {
            told.copy_from_slice(&laid.instance);
            self.changed.push(slot);
        }
        self.count(&old, false);
        self.count(&laid.item, true);
    }

    fn count(&mut self, item: &Item, comes: bool) {
        let by = |count: &mut usize, counts: bool| match (counts, comes) {
            (false, _) => {}
            (true, true) => *count += 1,
            (true, false) => *count -= 1,
        };
        by(&mut self.casting, item.casts.is_some());
        by(&mut self.marked, item.mark != 0);
    }

    /// Takes out an item no block's places name any more.
    fn take(&mut self, place: Place) {
        let batch = &mut self.batches[place.batch];
        batch.changed = self.turn;
        let last = batch.items.len() - 1;
        let gone = batch.items.swap_remove(place.at);
        if place.at != last {
            let from = (batch.start + last) * INSTANCE_FLOATS;
            let to = batch.start + place.at;
            let moved = batch.items[place.at].block;
            self.data
                .copy_within(from..from + INSTANCE_FLOATS, to * INSTANCE_FLOATS);
            self.changed.push(to);
            let was = Place { at: last, ..place };
            let of = self.places[moved].iter_mut().find(|held| **held == was);
            if let Some(held) = of {
                *held = place;
            }
        }
        self.count(&gone, false);
    }

    fn put(&mut self, laid: &Laid) -> Place {
        let batch = match self.order.get(&laid.key) {
            Some(batch) => *batch,
            None => {
                self.batches.push(Batch {
                    key: laid.key,
                    start: self.data.len() / INSTANCE_FLOATS,
                    room: 0,
                    items: Vec::new(),
                    changed: 0,
                });
                self.shape += 1;
                self.order.insert(laid.key, self.batches.len() - 1);
                self.batches.len() - 1
            }
        };
        let held = &mut self.batches[batch];
        held.changed = self.turn;
        let at = held.items.len();
        if at == held.room {
            // It moves to the end, where there is room for twice as many.
            let from = held.start * INSTANCE_FLOATS;
            self.lost += held.room;
            held.room = (held.room * 2).max(LEAST_ROOM);
            held.start = self.data.len() / INSTANCE_FLOATS;
            let end = self.data.len() + held.room * INSTANCE_FLOATS;
            self.data
                .extend_from_within(from..from + at * INSTANCE_FLOATS);
            self.data.resize(end, 0.0);
            self.changed.extend(held.start..held.start + at);
        }
        held.items.push(laid.item);
        let slot = held.start + at;
        self.data[slot * INSTANCE_FLOATS..][..INSTANCE_FLOATS].copy_from_slice(&laid.instance);
        self.changed.push(slot);
        self.count(&laid.item, true);
        Place { batch, at }
    }

    /// Lays the batches side by side again where much of the room is no batch's.
    fn close_up(&mut self) {
        let empty: usize = self
            .batches
            .iter()
            .filter(|batch| batch.items.is_empty())
            .map(|batch| batch.room)
            .sum();
        let whole = self.data.len() / INSTANCE_FLOATS;
        if (self.lost + empty) * 2 <= whole || whole < 1024 {
            return;
        }
        let old = std::mem::take(&mut self.batches);
        let mut data = Vec::with_capacity(self.data.len());
        let mut moved = vec![usize::MAX; old.len()];
        self.order.clear();
        for (was, mut batch) in old.into_iter().enumerate() {
            if batch.items.is_empty() {
                continue;
            }
            let from = batch.start * INSTANCE_FLOATS;
            let floats = batch.items.len() * INSTANCE_FLOATS;
            batch.start = data.len() / INSTANCE_FLOATS;
            data.extend_from_slice(&self.data[from..from + floats]);
            data.resize((batch.start + batch.room) * INSTANCE_FLOATS, 0.0);
            moved[was] = self.batches.len();
            self.order.insert(batch.key, self.batches.len());
            self.batches.push(batch);
        }
        for place in self.places.iter_mut().flatten() {
            place.batch = moved[place.batch];
        }
        self.data = data;
        self.shape += 1;
        self.lost = 0;
        self.all_changed = true;
    }

    /// Sends the device what changed.
    pub(super) fn send(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.close_up();
        let whole = self.data.len() / INSTANCE_FLOATS;
        let mut changed = std::mem::take(&mut self.changed);
        let all = std::mem::take(&mut self.all_changed);
        if whole > self.room || self.buffer.is_none() {
            self.room = whole.next_power_of_two().max(256);
            self.buffer = Some(instance_buffer(device, self.room));
            changed.clear();
            changed.extend(0..whole);
        } else if all {
            changed.clear();
            changed.extend(0..whole);
        }
        changed.sort_unstable();
        let Some(buffer) = &self.buffer else {
            return;
        };
        for run in changed.chunk_by(|a, b| *b <= *a + NEAR) {
            let (from, to) = (run[0], run[run.len() - 1] + 1);
            // A batch may have moved from here since.
            let to = to.min(whole);
            if from < to {
                let told = &self.data[from * INSTANCE_FLOATS..to * INSTANCE_FLOATS];
                let offset = (from * INSTANCE_FLOATS * 4) as u64;
                queue.write_buffer(buffer, offset, &bytes(told));
            }
        }
        changed.clear();
        self.changed = changed;
    }

    pub(super) fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }

    /// The items of each key, in the order the keys are drawn in.
    fn in_order(&self) -> impl Iterator<Item = &Batch> {
        self.order.values().map(|batch| &self.batches[*batch])
    }

    /// The draws of the items `may` takes that are `inside` what is drawn, of the keys `of`
    /// takes. Neighbours are made one, and so are those with no more than `spare` between
    /// them that only are not inside.
    pub(super) fn draws(
        &self,
        of: impl Fn(&Key) -> bool,
        may: impl Fn(&Item) -> bool,
        inside: impl Fn(&Item) -> bool,
        spare: impl Fn(&Key) -> usize,
    ) -> Vec<Draw> {
        let mut draws: Vec<Draw> = Vec::new();
        for batch in self.in_order().filter(|batch| of(&batch.key)) {
            let spare = spare(&batch.key);
            // How many more may be passed over before another draw is begun.
            let mut left = None;
            for (at, item) in batch.items.iter().enumerate() {
                if !may(item) {
                    left = None;
                    continue;
                }
                if !inside(item) {
                    left = left.and_then(|left: usize| left.checked_sub(1));
                    continue;
                }
                let at = (batch.start + at) as u32;
                match draws.last_mut() {
                    Some(last) if left.is_some() => {
                        last.instances.end = at + 1;
                        last.scale = last.scale.max(item.scale);
                    }
                    _ => draws.push(Draw {
                        key: batch.key,
                        instances: at..at + 1,
                        scale: item.scale,
                        large: true,
                    }),
                }
                left = Some(spare);
            }
        }
        draws
    }

    /// The draws of the items of `those` that cast shadows and are `inside`, as
    /// [`draws`](Self::draws) gives them, looking only in the cells that are.
    pub(super) fn casts_in(
        &self,
        those: Those,
        inside: impl Fn([f32; 3], [f32; 3]) -> bool,
        spare: impl Fn(&Key) -> usize,
    ) -> Vec<Draw> {
        let casts = |item: &Item| item.casts.is_some() && self.among(item.block, those);
        let cells = self.cells.values();
        let cells: Vec<&Cell> = match those {
            Those::Restless => Vec::new(),
            _ => cells.filter(|cell| inside(cell.low, cell.high)).collect(),
        };
        if cells.iter().map(|cell| cell.blocks.len()).sum::<usize>() * 3 > self.places.len() {
            // To go through them all in order costs less.
            return self.draws(|_| true, casts, |item| inside(item.low, item.high), spare);
        }
        let mut found: Vec<(Key, usize, usize)> = Vec::new();
        // The few that are restless are looked through one by one.
        let restless = self.restless.keys().filter(|_| those == Those::Restless);
        let blocks = cells.into_iter().flat_map(|cell| &cell.blocks);
        for block in blocks.chain(restless) {
            for place in self.places.get(*block).into_iter().flatten() {
                let batch = &self.batches[place.batch];
                let item = &batch.items[place.at];
                if casts(item) && inside(item.low, item.high) {
                    found.push((batch.key, place.batch, place.at));
                }
            }
        }
        found.sort_unstable();
        let mut draws: Vec<Draw> = Vec::new();
        for same in found.chunk_by(|a, b| a.1 == b.1) {
            let (key, batch) = (same[0].0, &self.batches[same[0].1]);
            let spare = spare(&key);
            let near =
                |a: usize, b: usize| b - a <= spare + 1 && batch.items[a..b].iter().all(casts);
            for run in same.chunk_by(|a, b| near(a.2, b.2)) {
                let scales = run.iter().map(|(_, _, at)| batch.items[*at].scale);
                let [from, to] = [run[0].2, run[run.len() - 1].2 + 1];
                draws.push(Draw {
                    key,
                    instances: (batch.start + from) as u32..(batch.start + to) as u32,
                    scale: scales.fold(0.0, f32::max),
                    large: true,
                });
            }
        }
        draws
    }

    /// Gathers what of one batch is `inside` the view, but for what is too small for `sight` to
    /// see, and gives the draws of it. What the device is to be told of each goes into `told`,
    /// those of one draw side by side and the nearest first, as what they hide is then not lit.
    fn gather(
        &self,
        batch: &Batch,
        inside: &impl Fn(&Item) -> bool,
        sight: &Sight,
        order: &mut Vec<u64>,
        told: &mut Vec<f32>,
    ) -> Vec<Draw> {
        // In one number that sorts: whether it is small, how far off it is and its place.
        order.clear();
        for (at, item) in batch.items.iter().enumerate() {
            if item.unseen || !inside(item) {
                continue;
            }
            let (away, pixels) = sight.of(item.low, item.high);
            if pixels >= sight.least {
                let small = u64::from(pixels < LARGE) << 63;
                let away = u64::from((away * 16.0) as u32 >> 1) << 32;
                order.push(small | away | at as u64);
            }
        }
        order.sort_unstable();
        let alike = order.chunk_by(|a, b| a >> 63 == b >> 63);
        alike
            .map(|alike| {
                let from = (told.len() / INSTANCE_FLOATS) as u32;
                let mut scale: f32 = 0.0;
                for at in alike.iter().map(|key| (key & u64::from(u32::MAX)) as usize) {
                    let slot = (batch.start + at) * INSTANCE_FLOATS;
                    told.extend_from_slice(&self.data[slot..slot + INSTANCE_FLOATS]);
                    scale = scale.max(batch.items[at].scale);
                }
                Draw {
                    key: batch.key,
                    instances: from..from + alike.len() as u32,
                    scale,
                    large: alike[0] >> 63 == 0,
                }
            })
            .collect()
    }

    /// Brings `kept` up to what is `inside` the `view` of the keys `of` takes, by `sight`.
    /// `inside` and `of` are to be the same for the same view.
    pub(super) fn look(
        &self,
        kept: &mut InView,
        view: &Mat4,
        sight: &Sight,
        of: impl Fn(&Key) -> bool,
        inside: impl Fn(&Item) -> bool,
    ) {
        let mut order = Vec::new();
        let same = kept.of == Some((*view, *sight)) && kept.shape == self.shape;
        if !(same && self.look_again(kept, sight, &inside, &mut order)) {
            kept.of = Some((*view, *sight));
            kept.shape = self.shape;
            kept.told.clear();
            kept.parts.clear();
            for batch in self.order.values().copied() {
                let held = &self.batches[batch];
                if !of(&held.key) {
                    continue;
                }
                let start = kept.told.len() / INSTANCE_FLOATS;
                let draws = self.gather(held, &inside, sight, &mut order, &mut kept.told);
                // A little room, for those that come into it while the view stays.
                let count = kept.told.len() / INSTANCE_FLOATS - start;
                let room = (count + 2 + count / 8).min(held.items.len());
                kept.told.resize((start + room) * INSTANCE_FLOATS, 0.0);
                kept.parts.push(Part {
                    batch,
                    start,
                    room,
                    draws,
                });
            }
            kept.changed.clear();
            kept.changed.push(0..kept.told.len() / INSTANCE_FLOATS);
        } else if kept.changed.is_empty() {
            kept.turn = self.turn;
            return;
        }
        kept.turn = self.turn;
        kept.draws.clear();
        let draws = kept.parts.iter().flat_map(|part| &part.draws);
        kept.draws.extend(draws.cloned());
    }

    /// Gathers the batches that changed since `kept` was brought up last. Says whether there was
    /// room for them.
    fn look_again(
        &self,
        kept: &mut InView,
        sight: &Sight,
        inside: &impl Fn(&Item) -> bool,
        order: &mut Vec<u64>,
    ) -> bool {
        let mut told = Vec::new();
        for part in &mut kept.parts {
            let batch = &self.batches[part.batch];
            if batch.changed <= kept.turn {
                continue;
            }
            told.clear();
            let mut draws = self.gather(batch, inside, sight, order, &mut told);
            let count = told.len() / INSTANCE_FLOATS;
            if count > part.room {
                return false;
            }
            let start = part.start as u32;
            for draw in &mut draws {
                draw.instances = draw.instances.start + start..draw.instances.end + start;
            }
            part.draws = draws;
            kept.told[part.start * INSTANCE_FLOATS..][..told.len()].copy_from_slice(&told);
            kept.changed.push(part.start..part.start + count);
        }
        true
    }

    /// Begins laying out what changed for a frame.
    pub(super) fn begin(&mut self) {
        self.turn += 1;
        let turn = self.turn;
        let mut settled = Vec::new();
        self.restless.retain(|block, last| {
            let keep = *last + RESTLESS > turn;
            if !keep {
                settled.push(*block);
            }
            keep
        });
        for block in settled {
            // It is from now on among what stands still.
            let places = self.places.get(block).into_iter().flatten();
            let items = places.map(|place| &self.batches[place.batch].items[place.at]);
            for item in items.filter(|item| item.casts.is_some()) {
                self.moves.push(Moved {
                    low: item.low,
                    high: item.high,
                    strays: f32::INFINITY,
                    still: true,
                });
            }
        }
    }

    /// Whether a block's meshes are among `those`.
    fn among(&self, block: usize, those: Those) -> bool {
        match those {
            Those::All => true,
            Those::Still => !self.restless.contains_key(&block),
            Those::Restless => self.restless.contains_key(&block),
        }
    }

    /// The changes of the shadows cast.
    pub(super) fn moves(&self) -> &Moves {
        &self.moves
    }

    /// The draws of one block that is to be seen.
    pub(super) fn draws_of(&self, block: usize) -> Vec<Draw> {
        let places = self.places.get(block).into_iter().flatten();
        places
            .map(|place| (&self.batches[place.batch], place.at))
            .filter(|(batch, at)| !batch.items[*at].unseen)
            .map(|(batch, at)| {
                let scale = batch.items[at].scale;
                let at = (batch.start + at) as u32;
                Draw {
                    key: batch.key,
                    instances: at..at + 1,
                    scale,
                    large: true,
                }
            })
            .collect()
    }

    /// The items that cast shadows.
    #[cfg(test)]
    pub(super) fn casters(&self) -> impl Iterator<Item = &Item> {
        self.batches
            .iter()
            .flat_map(|batch| &batch.items)
            .filter(|item| item.casts.is_some())
    }

    pub(super) fn casts_any(&self) -> bool {
        self.casting > 0
    }

    /// The items with a mark.
    pub(super) fn marked(&self) -> impl Iterator<Item = &Item> {
        let any = self.marked > 0;
        let batches = self.batches.iter().filter(move |_| any);
        batches
            .flat_map(|batch| &batch.items)
            .filter(|item| item.mark != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::model_pipelines::Pass;

    fn laid(block: usize, mesh: u32, tag: f32) -> Laid {
        Laid {
            key: Key {
                variant: Variant {
                    pass: Pass::Solid,
                    patterned: false,
                    double_sided: false,
                },
                order: 0,
                mesh,
                level: 0,
                look: 0,
            },
            item: Item {
                block,
                low: [tag; 3],
                high: [tag; 3],
                casts: Some(Shadow {
                    key: tag.to_bits().into(),
                    strays: 0.0,
                }),
                unseen: false,
                scale: 1.0,
                mark: 0,
            },
            instance: [tag; INSTANCE_FLOATS],
        }
    }

    /// What each mesh is drawn with, by what the device is told of each instance.
    fn drawn(layout: &Layout) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = layout
            .draws(|_| true, |_| true, |_| true, |_| 0)
            .into_iter()
            .flat_map(|draw| draw.instances.map(move |at| (draw.key.mesh, at)))
            .map(|(mesh, at)| (mesh, layout.data[at as usize * INSTANCE_FLOATS] as u32))
            .collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn what_is_in_view_is_drawn_nearest_first_and_the_smallest_not_at_all() {
        let mut layout = Layout::default();
        // How far off each cube of a stud is, in the order they are laid out. A stud is 200
        // pixels across from one stud off.
        let away = [90.0, 3.0, 2.0, 400.0, 20.0, 1.0, 30.0];
        layout.follow(&[1; 7]);
        for (block, away) in away.into_iter().enumerate() {
            let mut one = laid(block, 0, away);
            one.item.low = [0.0, 0.0, away];
            one.item.high = [1.0, 0.0, away];
            one.item.unseen = away == 1.0;
            layout.settle(block, &[one]);
        }
        layout.close_up();
        let sight = Sight {
            eye: [0.0; 3],
            sharp: 1.0,
            parallel: false,
            stud: 200.0,
            least: 1.0,
        };
        let inside = |item: &Item| item.low[2] != 30.0;
        let mut seen = InView::default();
        let view = [[0.0; 4]; 4];
        layout.look(&mut seen, &view, &sight, |_| true, inside);
        let drawn = |seen: &InView| -> Vec<(bool, Vec<f32>)> {
            let tag = |at: u32| seen.told[at as usize * INSTANCE_FLOATS];
            let draws = seen.draws.iter();
            draws
                .map(|draw| (draw.large, draw.instances.clone().map(tag).collect()))
                .collect()
        };
        assert_eq!(
            drawn(&seen),
            [(true, vec![2.0, 3.0]), (false, vec![20.0, 90.0])]
        );

        // The view is as it was: what is sent is what changed alone, and it shows at once.
        seen.changed.clear();
        layout.begin();
        layout.look(&mut seen, &view, &sight, |_| true, inside);
        assert!(seen.changed.is_empty());
        layout.begin();
        let mut nearer = laid(3, 0, 2.5);
        nearer.item.low = [0.0, 0.0, 2.5];
        nearer.item.high = [1.0, 0.0, 2.5];
        layout.settle(3, &[nearer]);
        layout.settle(1, &[]);
        layout.look(&mut seen, &view, &sight, |_| true, inside);
        assert_eq!(
            drawn(&seen),
            [(true, vec![2.0, 2.5]), (false, vec![20.0, 90.0])]
        );
        assert_eq!(seen.changed.pop(), Some(0..4));
    }

    #[test]
    fn the_last_blocks_go_from_a_view_that_stays() {
        let mut layout = Layout::default();
        let sight = Sight {
            eye: [0.0; 3],
            sharp: 1.0,
            parallel: false,
            stud: 200.0,
            least: 0.0,
        };
        let (mut seen, view) = (InView::default(), [[0.0; 4]; 4]);
        // A frame of blocks with these stamps, and how many are then drawn.
        let mut drawn = |stamps: &[u64]| -> usize {
            layout.follow(stamps);
            layout.begin();
            for at in layout.due(stamps, &[], 0.0, |_| false) {
                layout.settle(at, &[laid(at, 0, at as f32)]);
            }
            layout.look(&mut seen, &view, &sight, |_| true, |_| true);
            let draws = seen.draws.iter();
            draws.map(|draw| draw.instances.len()).sum()
        };
        assert_eq!(drawn(&[1, 2, 3]), 3);
        assert_eq!(drawn(&[1, 2]), 2);
        assert_eq!(drawn(&[]), 0);
    }

    #[test]
    fn what_is_kept_is_what_laying_it_all_out_gives() {
        let mut layout = Layout::default();
        let mut now: Vec<Vec<(u32, u32)>> = Vec::new();
        let mut dice = 7_u64;
        let mut roll = |sides: u64| {
            dice = dice.wrapping_mul(6364136223846793005).wrapping_add(1);
            (dice >> 33) % sides
        };
        let mut stamp = 1;
        let mut stamps: Vec<u64> = Vec::new();
        let sight = Sight {
            eye: [500.0; 3],
            sharp: 1.0,
            parallel: false,
            stud: 200.0,
            least: 0.0,
        };
        let inside = |item: &Item| item.low[0] < 700.0;
        let mut kept = InView::default();
        for turn in 0..3000 {
            layout.begin();
            let count = 400 + roll(20) as usize;
            stamps.resize_with(count, || {
                stamp += 1;
                stamp
            });
            now.resize(count, Vec::new());
            for _ in 0..roll(30) {
                stamp += 1;
                stamps[roll(count as u64) as usize] = stamp;
            }
            layout.follow(&stamps);
            for at in layout.due(&stamps, &[], 0.0, |_| false) {
                let meshes = (0..roll(4)).map(|_| (roll(9 + turn / 100) as u32, roll(1000) as u32));
                now[at] = meshes.collect();
                let all: Vec<Laid> = now[at]
                    .iter()
                    .map(|(mesh, tag)| laid(at, *mesh, *tag as f32))
                    .collect();
                layout.settle(at, &all);
            }
            layout.close_up();
            let view = [[0.0; 4]; 4];
            layout.look(&mut kept, &view, &sight, |_| true, inside);
            if turn % 50 == 0 {
                // The same as is seen, and as casts shadows, with nothing kept.
                let mut anew = InView::default();
                layout.look(&mut anew, &view, &sight, |_| true, inside);
                let shown = |seen: &InView| -> Vec<(Key, bool, Vec<u32>)> {
                    let tag = |at: u32| seen.told[at as usize * INSTANCE_FLOATS] as u32;
                    let draws = seen.draws.iter();
                    draws
                        .map(|draw| {
                            let mut tags: Vec<u32> = draw.instances.clone().map(tag).collect();
                            tags.sort_unstable();
                            (draw.key, draw.large, tags)
                        })
                        .collect()
                };
                assert_eq!(shown(&kept), shown(&anew), "turn {turn}");
                let few = |low: [f32; 3]| low[0] < 100.0;
                let near = layout.casts_in(Those::All, |low, _| few(low), |_| 0);
                let all = layout.draws(|_| true, |_| true, |item| few(item.low), |_| 0);
                let runs = |draws: Vec<Draw>| -> Vec<(Key, Range<u32>)> {
                    let draws = draws.into_iter();
                    draws.map(|draw| (draw.key, draw.instances)).collect()
                };
                assert_eq!(runs(near), runs(all));
                let mut all: Vec<_> = now.iter().flatten().copied().collect();
                all.sort_unstable();
                assert_eq!(drawn(&layout), all, "turn {turn}");
                assert_eq!(layout.casters().count(), all.len());
                assert_eq!(layout.casting, all.len());
                let of_one = layout.draws_of(3);
                let tags = of_one.iter().map(|draw| {
                    let at = draw.instances.start as usize * INSTANCE_FLOATS;
                    (draw.key.mesh, layout.data[at] as u32)
                });
                assert_eq!(tags.collect::<Vec<_>>(), now[3]);
            }
        }
    }

    #[test]
    fn a_level_is_looked_at_again_once_the_eye_has_gone_far_enough() {
        let mut layout = Layout::default();
        layout.follow(&[1; 3]);
        layout.due(&[1; 3], &[], f64::INFINITY, |_| false);
        for (at, until) in [(0, 5.0), (1, 9.0), (2, f64::INFINITY)] {
            let reach = Reach {
                low: [0.0; 3],
                high: [0.0; 3],
                steps: Steps::new(crate::Fidelity::Automatic, 3, &[0.1], 1.0).unwrap(),
                level: 0,
                until,
            };
            layout.keep(at, Some(reach), false);
        }
        let mut due = |gone: f64, next: f64| {
            let mut asked = 0;
            let due = layout.due(&[1; 3], &[], gone, |reach| {
                asked += 1;
                reach.until = next;
                true
            });
            (due, asked)
        };
        assert_eq!(due(4.0, 0.0), (vec![], 0));
        assert_eq!(due(5.0, 8.0), (vec![0], 1));
        assert_eq!(due(6.0, 0.0), (vec![], 0));
        assert_eq!(due(9.0, 20.0), (vec![0, 1], 2));
        // Another sharpness: all of them.
        assert_eq!(due(f64::INFINITY, 30.0), (vec![0, 1, 2], 3));
        assert_eq!(due(29.0, 0.0), (vec![], 0));
    }

    #[test]
    fn what_shadows_change_is_told_of() {
        let mut layout = Layout::default();
        layout.follow(&[1; 2]);
        let one = |tag, level, strays| {
            let mut one = laid(0, 0, tag);
            one.key.level = level;
            one.item.casts = Some(Shadow {
                key: tag as u64,
                strays,
            });
            one
        };
        let told = |layout: &Layout, from: u64| -> Vec<(f32, f32)> {
            let moved = layout.moves().since(from).unwrap().iter();
            moved.map(|moved| (moved.low[0], moved.strays)).collect()
        };
        layout.settle(0, &[one(3.0, 0, 0.0)]);
        assert_eq!(told(&layout, 0), [(3.0, f32::INFINITY)]);
        // As it was.
        layout.settle(0, &[one(3.0, 0, 0.0)]);
        assert_eq!(layout.moves().now(), 1);
        // Only its level is another.
        layout.settle(0, &[one(3.0, 1, 0.5)]);
        assert_eq!(told(&layout, 1), [(3.0, 0.5), (3.0, 0.5)]);
        // It moves: where it was and where it is.
        layout.settle(0, &[one(4.0, 1, 0.5)]);
        assert_eq!(
            told(&layout, 3),
            [(3.0, f32::INFINITY), (4.0, f32::INFINITY)]
        );
        layout.settle(0, &[]);
        assert_eq!(told(&layout, 5), [(4.0, f32::INFINITY)]);
    }

    #[test]
    fn what_moves_is_restless_until_it_has_stood_still_a_while() {
        let mut layout = Layout::default();
        layout.follow(&[1; 3]);
        let one = |block, at: f32| {
            let mut one = laid(block, 0, at);
            one.item.casts = Some(Shadow {
                key: at as u64,
                strays: 0.0,
            });
            one
        };
        for block in 0..3 {
            layout.settle(block, &[one(block, block as f32)]);
        }
        let of = |layout: &Layout, those| -> u32 {
            let draws = layout.casts_in(those, |_, _| true, |_| 9);
            draws.iter().map(|draw| draw.instances.len() as u32).sum()
        };
        let told = |layout: &Layout, from: u64| -> Vec<bool> {
            let moved = layout.moves().since(from).unwrap().iter();
            moved.map(|moved| moved.still).collect()
        };
        assert_eq!(told(&layout, 0), [true; 3]);
        // As it starts, it leaves what stands still. After that it is no part of it.
        for (at, still) in [(10.0, true), (11.0, false), (12.0, false)] {
            let from = layout.moves().now();
            layout.begin();
            layout.settle(1, &[one(1, at)]);
            assert_eq!(told(&layout, from), [still; 2]);
            let counts = [Those::All, Those::Still, Those::Restless].map(|t| of(&layout, t));
            assert_eq!(counts, [3, 2, 1]);
        }
        // One of the two shadows a block casts moves: both leave.
        layout.settle(2, &[one(2, 2.0), one(2, 5.0)]);
        let from = layout.moves().now();
        layout.settle(2, &[one(2, 2.0), one(2, 6.0)]);
        assert_eq!(told(&layout, from), [true; 4]);
        layout.settle(2, &[one(2, 2.0)]);
        layout.restless.remove(&2);
        let from = layout.moves().now();
        (1..RESTLESS).for_each(|_| layout.begin());
        assert!(told(&layout, from).is_empty());
        layout.begin();
        assert_eq!(told(&layout, from), [true]);
        assert_eq!(
            [Those::Still, Those::Restless].map(|t| of(&layout, t)),
            [3, 0]
        );
    }

    #[test]
    fn few_out_of_view_are_drawn_along_and_none_that_may_not_be() {
        let mut layout = Layout::default();
        layout.follow(&[1; 9]);
        for at in 0..9 {
            layout.settle(at, &[laid(at, 1, at as f32)]);
        }
        let runs = |spare: usize, never: usize| {
            let inside = |item: &Item| matches!(item.block, 1 | 3 | 7);
            let draws = layout.draws(|_| true, |item| item.block != never, inside, |_| spare);
            let base = layout.batches[0].start as u32;
            let runs = draws.into_iter().map(|draw| draw.instances);
            runs.map(|run| (run.start - base, run.end - base))
                .collect::<Vec<_>>()
        };
        assert_eq!(runs(0, 99), [(1, 2), (3, 4), (7, 8)]);
        assert_eq!(runs(1, 99), [(1, 4), (7, 8)]);
        assert_eq!(runs(3, 99), [(1, 8)]);
        assert_eq!(runs(3, 2), [(1, 2), (3, 8)]);
    }

    #[test]
    fn only_what_changed_is_due() {
        let mut layout = Layout::default();
        assert_eq!(layout.follow(&[5, 6, 7]), [0, 1, 2]);
        assert_eq!(layout.due(&[5, 6, 7], &[], 0.0, |_| false), [0, 1, 2]);
        assert!(layout.follow(&[5, 6, 7]).is_empty());
        assert!(layout.due(&[5, 6, 7], &[], 0.0, |_| false).is_empty());
        let rock: Arc<str> = "rock".into();
        layout.note(1, 9, [&rock].into_iter());
        layout.touch("rock");
        layout.touch("tree");
        assert_eq!(layout.follow(&[5, 6, 8]), [1, 2]);
        assert_eq!(layout.due(&[5, 6, 8], &[], 0.0, |_| false), [1, 2]);
    }
}
