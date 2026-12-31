//! Room in memory for the files that threads work on at once.
//!
//! An image takes many times its file's bytes while it is read and packed, so a machine of
//! many threads that worked on as many large ones would run out. Each thread says about how
//! much its file will take, and waits until what the others have leaves room for that.

use std::sync::{Condvar, Mutex, PoisonError};

use placewright_pack::{image, FileType};

/// About the most memory that files being worked on take together: 4 images of 4096 pixels
/// a side, 16 of 2048 or 64 of 1024, which few games' images are larger than. So a machine
/// of 16 threads waits only for images of over 2048, and a build beside that has room on
/// one of 8 GB.
pub const MOST: u64 = 1 << 30;

/// The memory an image takes for each of its pixels as it is decoded and packed, but for
/// its file. Most take 10 to 16 bytes; one with alpha that is drawn in more ways than one
/// takes 20, or 35 if in all there are.
const A_PIXEL: u64 = 16;

/// About how much memory working on a file takes, beside the file itself, from its first
/// bytes and its length.
pub fn needed(head: &[u8], len: u64) -> u64 {
    if let Some((width, height)) = image::size(head) {
        let pixels = u64::from(width).saturating_mul(u64::from(height));
        return pixels.saturating_mul(A_PIXEL);
    }
    // How many times its own length: samples and pixels that are not compressed grow least,
    // and a mesh or a compressed sound was found to take from 7 to 29 times.
    let times = match FileType::of(head) {
        file if file.is_video() => 2,
        FileType::Wav | FileType::Bmp | FileType::Tga => 8,
        _ => 32,
    };
    len.saturating_mul(times)
}

/// So much memory, which threads take parts of.
pub struct Room {
    most: u64,
    taken: Mutex<u64>,
    left: Condvar,
}

/// A part of a [`Room`], given back when it is dropped.
pub struct Part<'a> {
    room: &'a Room,
    size: u64,
}

impl Room {
    pub fn new(most: u64) -> Room {
        Room {
            most,
            taken: Mutex::new(0),
            left: Condvar::new(),
        }
    }

    /// Waits for room for `size`, and takes it. What is larger than all the room there is
    /// waits until nothing else is taken. A thread that holds a part must not take another.
    pub fn take(&self, size: u64) -> Part<'_> {
        let taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        let full = |taken: &mut u64| *taken > 0 && taken.saturating_add(size) > self.most;
        let mut taken = (self.left.wait_while(taken, full)).unwrap_or_else(PoisonError::into_inner);
        *taken = taken.saturating_add(size);
        Part { room: self, size }
    }
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        let taken = self.room.taken.lock();
        *taken.unwrap_or_else(PoisonError::into_inner) -= self.size;
        self.room.left.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_file_needs_is_told_from_its_head() {
        let png = image::encode_png(64, 32, &[9; 64 * 32 * 4]).unwrap();
        assert_eq!(needed(&png[..40], 1000), 64 * 32 * A_PIXEL);
        assert_eq!(needed(b"RIFF\0\0\0\0WAVEfmt ", 1000), 8000);
        assert_eq!(needed(b"version 1.00\n", 1000), 32_000);
        assert_eq!(needed(b"", u64::MAX), u64::MAX);
        // One cut off before its size is as any other file.
        assert_eq!(needed(&png[..20], 1000), 32_000);
    }
}
