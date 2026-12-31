//! Chunks' triangles on the device, and the buffers they are put in.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use crate::device::make::vertex_buffer;
use crate::math::{Mat4, Sides};
use crate::terrain::vertices::{simple_first, vertices_into, Simple, TERRAIN_VERTEX_BYTES};
use crate::terrain::TerrainChunk;

/// The least room a chunk's triangles are given, in corners. Room is a power of two in size, so a
/// chunk that grows a little after an edit still fits.
const LEAST_ROOM: u32 = 256;

/// How many corners a page holds, unless one chunk has more.
const PAGE: u32 = 1 << 17;

/// Room for so many corners, from the `first` of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    page: u32,
    first: u32,
    size: u32,
}

struct Page<T> {
    buffer: T,
    size: u32,
    /// How much of it has been given out, from its start.
    taken: u32,
    /// How many rooms of it are in use.
    used: usize,
}

/// Room for chunks' triangles in few large buffers, so that most draws follow one another in the
/// same buffer. A page with no room in use is let go of.
struct Rooms<T> {
    pages: BTreeMap<u32, Page<T>>,
    next: u32,
    /// What was given back, by its size.
    free: BTreeMap<u32, Vec<Room>>,
}

impl<T> Default for Rooms<T> {
    fn default() -> Self {
        Rooms {
            pages: BTreeMap::new(),
            next: 0,
            free: BTreeMap::new(),
        }
    }
}

impl<T> Rooms<T> {
    /// Whether so many corners fit in a room, and it is no more than four times what they would
    /// get now.
    fn fits(room: Room, corners: u32) -> bool {
        room.size >= corners && room.size / 4 <= Self::wanted(corners)
    }

    fn wanted(corners: u32) -> u32 {
        corners.next_power_of_two().max(LEAST_ROOM)
    }

    /// Room for so many corners. `make` makes a page's buffer.
    fn take(&mut self, corners: u32, make: impl FnOnce(u32) -> T) -> Room {
        let size = Self::wanted(corners);
        let free = self.free.range_mut(size..=size.saturating_mul(4));
        let free = free.map(|(_, free)| free).find_map(Vec::pop);
        let room = free.unwrap_or_else(|| {
            let open = |page: &&mut Page<T>| page.size - page.taken >= size;
            let found = self
                .pages
                .iter_mut()
                .map(|(number, page)| (*number, page))
                .find(|(_, page)| open(page));
            let (page, held) = match found {
                Some(found) => found,
                None => {
                    let number = self.next;
                    self.next += 1;
                    let whole = size.max(PAGE);
                    let page = Page {
                        buffer: make(whole),
                        size: whole,
                        taken: 0,
                        used: 0,
                    };
                    (number, self.pages.entry(number).or_insert(page))
                }
            };
            let first = held.taken;
            held.taken += size;
            Room { page, first, size }
        });
        if let Some(page) = self.pages.get_mut(&room.page) {
            page.used += 1;
        }
        room
    }

    /// Takes back a room no longer used.
    fn give(&mut self, room: Room) {
        let Some(page) = self.pages.get_mut(&room.page) else {
            return;
        };
        page.used -= 1;
        if page.used == 0 {
            self.pages.remove(&room.page);
            for free in self.free.values_mut() {
                free.retain(|free| free.page != room.page);
            }
        } else {
            self.free.entry(room.size).or_default().push(room);
        }
    }
}

/// Triangles on the device, and the box that holds them.
pub(super) struct Part {
    room: Room,
    corners: u32,
    /// Which of them are simpler to shade, of ground.
    simple: Simple,
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
}

/// Which of a part's triangles are drawn.
#[derive(Clone, Copy)]
pub(super) enum Run {
    Whole,
    /// The ground of one image of one material, nearly level.
    Level,
    /// The rest of that of one image of one material.
    One,
    /// Where materials meet.
    Mixed,
}

impl Part {
    /// The corners of a run of it, in its page.
    fn run(&self, run: Run) -> Range<u32> {
        let (from, to) = match run {
            Run::Whole => (0, self.corners),
            Run::Level => (0, self.simple.level),
            Run::One => (self.simple.level, self.simple.one),
            Run::Mixed => (self.simple.one, self.corners),
        };
        self.room.first + from..self.room.first + to
    }
}

/// One chunk on the device: the chunk it was made from, its ground and its water.
pub(super) struct Slot {
    pub(super) from: Arc<TerrainChunk>,
    pub(super) ground: Option<Part>,
    pub(super) water: Option<Part>,
}

/// Buffers for chunks' triangles, used again as chunks change.
#[derive(Default)]
pub(super) struct Buffers {
    rooms: Rooms<wgpu::Buffer>,
    /// The corners of the chunk being uploaded, as the device takes them.
    bytes: Vec<u8>,
}

impl Buffers {
    /// Puts the triangles of the ground or the water of the chunk at a place on the device, in `old`'s room if they fit it well, else in
    /// another. `None` for no triangles.
    pub(super) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        chunk: &TerrainChunk,
        ground: bool,
        at: [i32; 3],
        old: Option<Part>,
    ) -> Option<Part> {
        let triangles = if ground { &chunk.solid } else { &chunk.water };
        let Some((low, high)) = triangles.bounds() else {
            self.retire(old);
            return None;
        };
        vertices_into(triangles, at, chunk.level, &mut self.bytes);
        let simple = match ground {
            true => simple_first(&mut self.bytes),
            // Water is seen through, so its order shows.
            false => Simple::default(),
        };
        let corners = (self.bytes.len() / TERRAIN_VERTEX_BYTES) as u32;
        let room = match old {
            Some(old) if Rooms::<wgpu::Buffer>::fits(old.room, corners) => old.room,
            old => {
                self.retire(old);
                self.rooms.take(corners, |size| {
                    let bytes = u64::from(size) * TERRAIN_VERTEX_BYTES as u64;
                    vertex_buffer(device, "terrain chunks", bytes)
                })
            }
        };
        let page = self.rooms.pages.get(&room.page)?;
        let from = u64::from(room.first) * TERRAIN_VERTEX_BYTES as u64;
        queue.write_buffer(&page.buffer, from, &self.bytes);
        Some(Part {
            room,
            corners,
            simple,
            low,
            high,
        })
    }

    /// Takes back the room of triangles no longer drawn.
    pub(super) fn retire(&mut self, part: Option<Part>) {
        if let Some(part) = part {
            self.rooms.give(part.room);
        }
    }

    /// Draws a run of those of the parts that can be in what `view` maps into its clip space, page by page.
    pub(super) fn draw<'p>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        parts: impl Iterator<Item = &'p Part>,
        run: Run,
        view: &Mat4,
    ) {
        let sides = Sides::new(view);
        let seen = parts.filter(|part| sides.hold(part.low, part.high));
        let mut seen: Vec<(u32, Range<u32>)> = seen
            .map(|part| (part.room.page, part.run(run)))
            .filter(|(_, corners)| !corners.is_empty())
            .collect();
        seen.sort_unstable_by_key(|(page, corners)| (*page, corners.start));
        for same in seen.chunk_by(|a, b| a.0 == b.0) {
            let Some(page) = self.rooms.pages.get(&same[0].0) else {
                continue;
            };
            pass.set_vertex_buffer(0, page.buffer.slice(..));
            for (_, corners) in same {
                pass.draw(corners.clone(), 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_chunks_are_given_the_same_room() {
        let mut rooms: Rooms<u32> = Rooms::default();
        let mut held: Vec<(Room, u32)> = Vec::new();
        let mut random = 7u32;
        let mut next = |most: u32| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 8) % most
        };
        for turn in 0..3000 {
            // Many come at first, and then most go.
            if held.is_empty() || next(10) < if turn < 1500 { 7 } else { 3 } {
                let most = if next(200) == 0 { 300_000 } else { 9000 };
                let corners = 1 + next(most);
                let room = rooms.take(corners, |size| size);
                assert!(Rooms::<u32>::fits(room, corners));
                let page = &rooms.pages[&room.page];
                assert!(room.first + room.size <= page.buffer);
                for (other, _) in &held {
                    let apart = other.page != room.page
                        || other.first + other.size <= room.first
                        || room.first + room.size <= other.first;
                    assert!(apart, "{other:?} {room:?}");
                }
                held.push((room, corners));
            } else {
                let gone = next(held.len() as u32) as usize;
                rooms.give(held.swap_remove(gone).0);
            }
        }
        for (room, _) in held.drain(..) {
            rooms.give(room);
        }
        assert!(rooms.pages.is_empty());
        assert!(rooms.free.values().all(Vec::is_empty));
    }
}
