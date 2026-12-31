//! How long the device takes over a whole frame, measured without waiting for it: the
//! device's own counter as a frame's first pass begins and as its last one ends, read
//! some frames later, once the device has done them.
//!
//! What picks a [quality](crate::frame::quality) by how fast frames are drawn needs this: the
//! time between frames says nothing of the room left, since each waits for the display.
//! Unlike [`Stamps`](crate::frame::stamps::Stamps), which measure each part of a frame, it
//! needs only stamps at the ends of passes, which a browser offers too.

use crate::device::make::buffer_of;

use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// The device's features this needs.
pub(crate) const FEATURES: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY;

/// How many frames may be on their way at once; one more is not measured.
const SLOTS: usize = 4;

/// The most passes of a frame that are measured one by one; the last of a frame always is.
const MOST_PASSES: usize = 24;

/// How many stamps there are: as a pass begins and as it ends.
const STAMPS: u32 = 2 * MOST_PASSES as u32;

/// The bytes of so many stamps.
const BYTES: u64 = STAMPS as u64 * 8;

/// Longer than any frame takes: a reading past it is a counter that started again.
const LONGEST: f64 = 5.0;

const FREE: u8 = 0;
/// Handed to the device, whose stamps are on their way.
const SENT: u8 = 1;
const COME: u8 = 2;
const FAILED: u8 = 3;

struct Slot {
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// The passes measured one by one, two stamps each. With none, the first two stamps are
    /// the whole frame's.
    passes: Vec<&'static str>,
}

pub(crate) struct FrameTimer {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    slots: Vec<Slot>,
    /// The next slot to use, and the next to be read: frames finish in order.
    next: usize,
    oldest: usize,
    /// Seconds a tick of the device's counter lasts.
    tick: f64,
    /// What the last frame measured took, in seconds.
    last: Option<f64>,
    /// Whether each pass is measured too, once that has been asked for.
    parted: bool,
    /// The passes so far of the frame being drawn.
    passes: RefCell<Vec<&'static str>>,
    /// What the passes of each name took, all together, over the frames measured since it was
    /// last asked, and how many frames those were.
    took: Vec<(&'static str, f64)>,
    frames: u32,
}

impl FrameTimer {
    /// A timer on `device`, if it has the feature.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<FrameTimer> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let buffer = |usage| buffer_of(device, "frame timer", BYTES, usage);
        Some(FrameTimer {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("frame timer"),
                ty: wgpu::QueryType::Timestamp,
                count: STAMPS,
            }),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            slots: (0..SLOTS)
                .map(|_| Slot {
                    read: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                    state: Arc::new(AtomicU8::new(FREE)),
                    passes: Vec::new(),
                })
                .collect(),
            next: 0,
            oldest: 0,
            tick: f64::from(queue.get_timestamp_period()) / 1e9,
            last: None,
            parted: false,
            passes: RefCell::default(),
            took: Vec::new(),
            frames: 0,
        })
    }

    /// Whether a frame can be measured now.
    pub fn free(&self) -> bool {
        self.slots[self.next].state.load(Ordering::Acquire) == FREE
    }

    /// What a pass of this name writes, which may be the frame's first, its last, or both.
    pub fn writes(
        &self,
        name: &'static str,
        first: bool,
        last: bool,
    ) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        if self.parted {
            let mut passes = self.passes.borrow_mut();
            if passes.len() + 1 >= MOST_PASSES && !last {
                return None;
            }
            let at = 2 * passes.len() as u32;
            passes.push(name);
            return Some(wgpu::RenderPassTimestampWrites {
                query_set: &self.set,
                beginning_of_pass_write_index: Some(at),
                end_of_pass_write_index: Some(at + 1),
            });
        }
        (first || last).then(|| wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: first.then_some(0),
            end_of_pass_write_index: last.then_some(1),
        })
    }

    /// Has the device put the frame's stamps where they can be read: the last thing its
    /// `encoder` does.
    pub fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        let stamps = 2 * self.passes.borrow().len().max(1) as u32;
        let read = &self.slots[self.next].read;
        encoder.resolve_query_set(&self.set, 0..stamps, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, read, 0, u64::from(stamps) * 8);
    }

    /// Asks for the stamps of the frame just handed to the device.
    pub fn sent(&mut self) {
        let slot = &mut self.slots[self.next];
        slot.passes = self.passes.take();
        slot.state.store(SENT, Ordering::Release);
        let state = Arc::clone(&slot.state);
        slot.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let now = if result.is_ok() { COME } else { FAILED };
                state.store(now, Ordering::Release);
            });
        self.next = (self.next + 1) % SLOTS;
    }

    /// How long the device took over the last frame it has told of, in seconds; `None`
    /// until it has told of one. Does not wait.
    pub fn last(&mut self, device: &wgpu::Device) -> Option<f64> {
        let _ = device.poll(wgpu::PollType::Poll);
        loop {
            let slot = &mut self.slots[self.oldest];
            match slot.state.load(Ordering::Acquire) {
                COME => {
                    if let Ok(data) = slot.read.slice(..).get_mapped_range() {
                        let at = |i: usize| {
                            data.get(i..i + 8)
                                .and_then(|b| b.try_into().ok())
                                .map_or(0, u64::from_le_bytes)
                        };
                        let passed = |from: usize, to: usize| {
                            at(8 * to).saturating_sub(at(8 * from)) as f64 * self.tick
                        };
                        self.frames += u32::from(!slot.passes.is_empty());
                        for (pass, name) in slot.passes.iter().enumerate() {
                            let took = passed(2 * pass, 2 * pass + 1);
                            match self.took.iter_mut().find(|(held, _)| held == name) {
                                Some((_, all)) => *all += took,
                                None => self.took.push((name, took)),
                            }
                        }
                        let took = passed(0, 2 * slot.passes.len().max(1) - 1);
                        if took > 0.0 && took < LONGEST {
                            self.last = Some(took);
                        }
                    }
                    slot.read.unmap();
                }
                FAILED => {}
                _ => return self.last,
            }
            slot.state.store(FREE, Ordering::Release);
            self.oldest = (self.oldest + 1) % SLOTS;
        }
    }

    /// What the passes of each name took of a frame, in seconds, on average over the frames
    /// measured since this was last asked. The first call has them measured.
    pub fn parts(&mut self) -> Vec<(&'static str, f64)> {
        self.parted = true;
        let frames = f64::from(std::mem::take(&mut self.frames).max(1));
        let took = std::mem::take(&mut self.took).into_iter();
        took.map(|(name, all)| (name, all / frames)).collect()
    }
}
