//! What each part of a frame costs the device, for a host that measures: stamps of
//! the device's own counter written between the parts of a frame, read back once the
//! device has done it.
//!
//! Only made on a device asked for with [`Graphics::request_timed`](crate::Graphics),
//! which has the features where the adapter offers them; a frame without them, as
//! every normal run's, writes none and costs nothing more. They are read some frames later,
//! so that a run that measures draws as one that does not. The renderer keeps no clock
//! of its own: the counter is the device's, and only differences of it are told.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::device::make::buffer_of;
use crate::PassTimes;

/// The most stamps a frame writes; those past it are left out.
const MOST: u32 = 96;

/// How many frames may be on their way at once; one more is not measured.
const SLOTS: usize = 4;

const FREE: u8 = 0;
/// Handed to the device, whose stamps are on their way.
const SENT: u8 = 1;
const COME: u8 = 2;
const FAILED: u8 = 3;

/// The stamps of one frame, on their way.
struct Slot {
    read: wgpu::Buffer,
    /// What the time up to each was spent on.
    labels: Vec<&'static str>,
    state: Arc<AtomicU8>,
}

/// The device's features stamps need: stamps written inside a pass, between draws.
pub(crate) const FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES);

pub(crate) struct Stamps {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    slots: Vec<Slot>,
    /// The next slot to use, and the next to be read: frames finish in order.
    next: usize,
    oldest: usize,
    /// What the time up to each stamp written this frame was spent on.
    labels: Vec<&'static str>,
    /// Whether the frame going on is measured.
    on: bool,
    /// Nanoseconds a tick of the device's counter lasts.
    period: f32,
}

impl Stamps {
    /// Stamps for `device`, if it has the features they need.
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Stamps> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let size = u64::from(MOST) * 8;
        Some(Stamps {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("stamps"),
                ty: wgpu::QueryType::Timestamp,
                count: MOST,
            }),
            resolved: buffer_of(
                device,
                "stamps",
                size,
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            slots: (0..SLOTS)
                .map(|_| Slot {
                    read: buffer_of(
                        device,
                        "stamps read",
                        size,
                        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    ),
                    labels: Vec::new(),
                    state: Arc::new(AtomicU8::new(FREE)),
                })
                .collect(),
            next: 0,
            oldest: 0,
            labels: Vec::new(),
            on: false,
            period: queue.get_timestamp_period(),
        })
    }

    /// Starts a frame's stamps.
    pub(crate) fn begin(&mut self) {
        self.labels.clear();
        self.on = self.slots[self.next].state.load(Ordering::Acquire) == FREE;
    }

    /// Writes a stamp: the time since the last was spent on `label`. The first of a
    /// frame only starts it.
    pub(crate) fn mark(&mut self, pass: &mut wgpu::RenderPass<'_>, label: &'static str) {
        if !self.on || self.labels.len() as u32 >= MOST {
            return;
        }
        pass.write_timestamp(&self.set, self.labels.len() as u32);
        self.labels.push(label);
    }

    /// Ends a frame's stamps: has the device copy them where they can be read.
    pub(crate) fn end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        self.on &= self.labels.len() >= 2;
        if !self.on {
            return;
        }
        let count = self.labels.len() as u32;
        encoder.resolve_query_set(&self.set, 0..count, &self.resolved, 0);
        let slot = &mut self.slots[self.next];
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &slot.read, 0, u64::from(count) * 8);
        slot.labels = std::mem::take(&mut self.labels);
    }

    /// Asks for the stamps of the frame just handed to the device.
    pub(crate) fn sent(&mut self) {
        if !std::mem::take(&mut self.on) {
            return;
        }
        let slot = &self.slots[self.next];
        slot.state.store(SENT, Ordering::Release);
        let state = Arc::clone(&slot.state);
        slot.read.slice(..slot.labels.len() as u64 * 8).map_async(
            wgpu::MapMode::Read,
            move |result| {
                let now = if result.is_ok() { COME } else { FAILED };
                state.store(now, Ordering::Release);
            },
        );
        self.next = (self.next + 1) % SLOTS;
    }

    /// The parts of each frame the device has told of since the last read, and what each cost
    /// in milliseconds, those of the same name summed, in the order first written. Does not
    /// wait.
    pub(crate) fn read(&mut self, device: &wgpu::Device) -> Vec<PassTimes> {
        let _ = device.poll(wgpu::PollType::Poll);
        let mut out = Vec::new();
        loop {
            let slot = &self.slots[self.oldest];
            match slot.state.load(Ordering::Acquire) {
                COME => {
                    let bytes = slot.labels.len() as u64 * 8;
                    if let Ok(data) = slot.read.slice(..bytes).get_mapped_range() {
                        let mut parts = PassTimes::new();
                        let ticks: Vec<u64> = data
                            .chunks_exact(8)
                            .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
                            .collect();
                        for (i, label) in slot.labels.iter().enumerate().skip(1) {
                            let ticks = ticks[i].saturating_sub(ticks[i - 1]);
                            let ms = ticks as f64 * f64::from(self.period) / 1e6;
                            match parts.iter_mut().find(|(name, _)| name == label) {
                                Some((_, sum)) => *sum += ms,
                                None => parts.push((label, ms)),
                            }
                        }
                        out.push(parts);
                    }
                    slot.read.unmap();
                }
                FAILED => {}
                _ => return out,
            }
            slot.state.store(FREE, Ordering::Release);
            self.oldest = (self.oldest + 1) % SLOTS;
        }
    }
}
