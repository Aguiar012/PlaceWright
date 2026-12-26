//! Where a frame's meshes are laid out for the device, kept from frame to frame: only what
//! belongs to blocks that changed is laid out again, and only that is sent.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use rustc_hash::FxHashMap as HashMap;

use crate::device::make::bytes;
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
    /// A key of the shadow it casts, if it casts one.
    pub(super) casts: Option<u64>,
    /// Whether it is in the shadow maps alone.
    pub(super) unseen: bool,
    /// How many times as large as its mesh it is, along the side where that is most.
    pub(super) scale: f32,
    /// The mark of the highlight it is in, or 0.
    pub(super) mark: u32,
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

/// What is in view of a picture, side by side, as the device is told of it anew each frame.
#[derive(Default)]
pub(super) struct Shown {
    buffer: Option<wgpu::Buffer>,
    room: usize,
    used: usize,
}

impl Shown {
    /// Begins a frame, whose first instances may take the place of the last one's.
    pub(super) fn begin(&mut self) {
        self.used = 0;
    }

    /// Sends the instances of some draws, and gives the buffer they are in and the place of the
    /// first. What the frame sent before stays where it is.
    pub(super) fn send(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        told: &[f32],
    ) -> Option<(wgpu::Buffer, u32)> {
        let count = told.len() / INSTANCE_FLOATS;
        if self.buffer.is_none() || self.used + count > self.room {
            // The one there was is held by the passes that read it until they are done.
            self.room = (self.room.max(count) * 2).max(256);
            self.buffer = Some(instance_buffer(device, self.room));
            self.used = 0;
        }
        let (buffer, first) = (self.buffer.clone()?, self.used);
        if count > 0 {
            let offset = (first * INSTANCE_FLOATS * 4) as u64;
            queue.write_buffer(&buffer, offset, &bytes(told));
        }
        self.used += count;
        Some((buffer, first as u32))
    }
}

/// The least room a batch is given.
const LEAST_ROOM: usize = 4;

/// How many instances that did not change are sent along to make one write of two.
const NEAR: usize = 16;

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
    /// Changes whenever the shadows cast do.
    pub(super) shadows: u64,
}

impl Layout {
    /// Takes in what stamps the blocks now have, and gives the places of those not looked
    /// at since they changed.
    pub(super) fn follow(&mut self, stamps: &[u64]) -> Vec<usize> {
        for gone in stamps.len()..self.laid.len() {
            self.settle(gone, &[]);
        }
        let count = stamps.len();
        if self.notes > 8 * count + 1024 {
            // Mostly of blocks that are no more.
            self.users.clear();
            self.notes = 0;
            self.named.clear();
            self.looked.clear();
        }
        self.reach.retain(|at, _| *at < count);
        self.posed.split_off(&count);
        self.plain.split_off(&count);
        self.looked.resize(count, NONE);
        self.laid.resize(count, NONE);
        self.named.resize(count, 0);
        self.marks.resize(count, 0);
        self.stands.resize(count, Stand::Block);
        self.places.resize_with(count, Vec::new);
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
        if matches!(stand, Stand::Block | Stand::Clear) {
            self.plain.insert(at);
        } else {
            self.plain.remove(&at);
        }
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
    /// otherwise, those with bones, and those `another` says are at another level of detail.
    pub(super) fn due(
        &mut self,
        stamps: &[u64],
        marks: &[u32],
        mut another: impl FnMut(&mut Reach) -> bool,
    ) -> Vec<usize> {
        let mut due: Vec<usize> = Vec::new();
        for (at, (stamp, laid)) in stamps.iter().zip(&mut self.laid).enumerate() {
            if stamp != laid {
                *laid = *stamp;
                due.push(at);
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
        let further = self
            .reach
            .iter_mut()
            .filter_map(|(at, reach)| another(reach).then_some(*at));
        due.extend(further);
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

    fn replace(&mut self, place: Place, laid: &Laid) {
        let batch = &mut self.batches[place.batch];
        let slot = batch.start + place.at;
        let old = std::mem::replace(&mut batch.items[place.at], laid.item);
        if (old.casts, old.low, old.high) != (laid.item.casts, laid.item.low, laid.item.high) {
            self.shadows += u64::from(old.casts.is_some() || laid.item.casts.is_some());
        }
        self.count(&old, false);
        self.count(&laid.item, true);
        let told = &mut self.data[slot * INSTANCE_FLOATS..][..INSTANCE_FLOATS];
        if *told != laid.instance {
            told.copy_from_slice(&laid.instance);
            self.changed.push(slot);
        }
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
        self.shadows += u64::from(gone.casts.is_some());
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
                });
                self.order.insert(laid.key, self.batches.len() - 1);
                self.batches.len() - 1
            }
        };
        let held = &mut self.batches[batch];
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
        self.shadows += u64::from(laid.item.casts.is_some());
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

    /// The draws of what is `inside` the view of the keys `of` takes, but for what is too small
    /// for `sight` to see. What the device is to be told of each goes into `told`, those of one
    /// draw side by side and the nearest first, as what they hide is then not lit.
    pub(super) fn seen(
        &self,
        of: impl Fn(&Key) -> bool,
        inside: impl Fn(&Item) -> bool,
        sight: &Sight,
        told: &mut Vec<f32>,
    ) -> Vec<Draw> {
        let mut draws: Vec<Draw> = Vec::new();
        // In one number that sorts: whether it is small, how far off it is and its place.
        let mut order: Vec<u64> = Vec::new();
        for batch in self.in_order().filter(|batch| of(&batch.key)) {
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
            for alike in order.chunk_by(|a, b| a >> 63 == b >> 63) {
                let from = (told.len() / INSTANCE_FLOATS) as u32;
                let mut scale: f32 = 0.0;
                for at in alike.iter().map(|key| (key & u64::from(u32::MAX)) as usize) {
                    let slot = (batch.start + at) * INSTANCE_FLOATS;
                    told.extend_from_slice(&self.data[slot..slot + INSTANCE_FLOATS]);
                    scale = scale.max(batch.items[at].scale);
                }
                draws.push(Draw {
                    key: batch.key,
                    instances: from..from + alike.len() as u32,
                    scale,
                    large: alike[0] >> 63 == 0,
                });
            }
        }
        draws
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
                casts: Some(tag.to_bits().into()),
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
        let mut told = Vec::new();
        let inside = |item: &Item| item.low[2] != 30.0;
        let draws = layout.seen(|_| true, inside, &sight, &mut told);
        let told: Vec<f32> = told.iter().step_by(INSTANCE_FLOATS).copied().collect();
        let drawn: Vec<(bool, &[f32])> = draws
            .iter()
            .map(|draw| {
                let at = draw.instances.start as usize..draw.instances.end as usize;
                (draw.large, &told[at])
            })
            .collect();
        assert_eq!(drawn, [(true, &[2.0, 3.0][..]), (false, &[20.0, 90.0][..])]);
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
        for turn in 0..3000 {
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
            for at in layout.due(&stamps, &[], |_| false) {
                let meshes = (0..roll(4)).map(|_| (roll(9 + turn / 100) as u32, roll(1000) as u32));
                now[at] = meshes.collect();
                let all: Vec<Laid> = now[at]
                    .iter()
                    .map(|(mesh, tag)| laid(at, *mesh, *tag as f32))
                    .collect();
                layout.settle(at, &all);
            }
            layout.close_up();
            if turn % 50 == 0 {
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
        assert_eq!(layout.due(&[5, 6, 7], &[], |_| false), [0, 1, 2]);
        assert!(layout.follow(&[5, 6, 7]).is_empty());
        assert!(layout.due(&[5, 6, 7], &[], |_| false).is_empty());
        let rock: Arc<str> = "rock".into();
        layout.note(1, 9, [&rock].into_iter());
        layout.touch("rock");
        layout.touch("tree");
        assert_eq!(layout.follow(&[5, 6, 8]), [1, 2]);
        assert_eq!(layout.due(&[5, 6, 8], &[], |_| false), [1, 2]);
    }
}
