//! An image the packager packed into the blocks a graphics card reads, read back to
//! pixels: for what wants the pixels of an image whose file a pack leaves out.
//!
//! The layout is `placewright_render::Texture`'s, which writes it. This reads the largest
//! copy of the image whole, or, of one packed only to lie over a mesh, of its colour.

use astc_decode::{astc_decode_block, Footprint};

use crate::eac;
use crate::image::Rgba;

const HEAD: &[u8] = b"PWTEXT\x02";

/// The uses a texture numbers that hold colour: whole, then over a mesh three ways.
const COLOUR_USES: [u8; 4] = [0, 1, 2, 3];

/// Whether bytes are an image in blocks, and not an image's file.
pub fn is_blocks(bytes: &[u8]) -> bool {
    bytes.starts_with(HEAD)
}

fn take<'a>(left: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (taken, rest) = left.split_at_checked(count)?;
    *left = rest;
    Some(taken)
}

fn take_u32(left: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(take(left, 4)?.try_into().ok()?))
}

/// A kind of block.
struct Sizes {
    /// Pixels a side.
    side: u32,
    /// Bytes it takes.
    bytes: usize,
    /// Bytes of a pixel read from it.
    each: usize,
}

/// The kinds by their numbers, which are `placewright_render::BlockKind`'s: four of BC,
/// which computers read, and four of ASTC and EAC, which phones do.
fn kind_sizes(kind: u8) -> Option<Sizes> {
    let (side, bytes, each) = match kind {
        0 | 4 => (4, 16, 4),
        1 | 5 => (4, 16, 2),
        2 | 6 => (4, 8, 1),
        3 => (4, 8, 4),
        7 => (8, 16, 4),
        _ => return None,
    };
    Some(Sizes { side, bytes, each })
}

/// The pixels of an image in blocks, at the image's own width and height.
pub fn pixels(bytes: &[u8]) -> Result<Rgba, String> {
    read(bytes).ok_or_else(|| "its blocks are not whole".to_owned())
}

fn read(bytes: &[u8]) -> Option<Rgba> {
    let mut left = bytes.strip_prefix(HEAD)?;
    let left = &mut left;
    let size = [take_u32(left)?, take_u32(left)?];
    let small = take(left, 2)?;
    take(left, usize::from(small[0]) * usize::from(small[1]) * 4)?;
    // Each run's kind and the sizes of its copies.
    let mut runs = Vec::new();
    for _ in 0..take(left, 1)?[0] {
        let head = take(left, 2)?;
        let sizes: Option<Vec<_>> = (0..head[1])
            .map(|_| Some((take_u32(left)?, take_u32(left)?)))
            .collect();
        runs.push((head[0], sizes?));
    }
    let mut uses = Vec::new();
    for _ in 0..take(left, 1)?[0] {
        let used = take(left, 3)?;
        uses.push((used[0], usize::from(used[1]), usize::from(used[2])));
    }
    // The whole image if it is there, or else the largest colour, or else anything.
    let side = |(_, run, first): &(u8, usize, usize)| {
        let level: Option<&(u32, u32)> = runs.get(*run).and_then(|(_, sizes)| sizes.get(*first));
        level.map_or(0, |(w, h)| u64::from(*w) * u64::from(*h))
    };
    let colour = uses.iter().filter(|used| COLOUR_USES.contains(&used.0));
    let (_, run, first) = *(uses.iter().find(|used| used.0 == 0))
        .or_else(|| colour.max_by_key(|used| side(used)))
        .or(uses.first())?;
    let mut at = 0usize;
    let mut found = None;
    for (n, (kind, sizes)) in runs.iter().enumerate() {
        let of = kind_sizes(*kind)?;
        for (level, (width, height)) in sizes.iter().enumerate() {
            let across = width.div_ceil(of.side) as usize;
            let blocks = across.checked_mul(height.div_ceil(of.side) as usize)?;
            let bytes = blocks.checked_mul(of.bytes)?;
            if (n, level) == (run, first) {
                found = Some((*kind, *width, *height, at, bytes));
            }
            at = at.checked_add(bytes)?;
        }
    }
    let (kind, width, height, at, count) = found?;
    if width == 0 || height == 0 || width.max(height) > crate::image::MOST_SIDE {
        return None;
    }
    let blocks = left.get(at..at.checked_add(count)?)?;
    let held = unpack(kind, blocks, width, height)?;
    Some(sized(held, size))
}

/// Reads the blocks of a copy `width` pixels wide to the bytes its kind, by its number,
/// holds of each pixel, in rows as wide as the blocks are.
pub fn unpacked(kind: u8, blocks: &[u8], width: u32) -> Option<Vec<u8>> {
    let Sizes { side, bytes, each } = kind_sizes(kind)?;
    let (across, side) = (width.div_ceil(side) as usize, side as usize);
    let stride = across * side * each;
    let mut read = vec![0; stride * (blocks.len() / bytes).div_ceil(across.max(1)) * side];
    for (n, block) in blocks.chunks_exact(bytes).enumerate() {
        let to = &mut read[(n / across * side) * stride + n % across * side * each..];
        match kind {
            0 => bcdec_rs::bc7(block, to, stride),
            1 => bcdec_rs::bc5(block, to, stride, false),
            2 => bcdec_rs::bc4(block, to, stride, false),
            3 => bcdec_rs::bc1(block, to, stride),
            4 | 7 => {
                let size = Footprint::new(side as u32, side as u32);
                let block = <&[u8; 16]>::try_from(block).ok()?;
                // One that is not sound is let be, all clear.
                astc_decode_block(block, size, |x, y, pixel| {
                    let at = y as usize * stride + x as usize * 4;
                    to[at..at + 4].copy_from_slice(&pixel);
                });
            }
            _ => {
                for (channel, block) in block.as_chunks().0.iter().enumerate() {
                    for (n, number) in eac::unpack(*block).into_iter().enumerate() {
                        to[n / 4 * stride + n % 4 * each + channel] = number;
                    }
                }
            }
        }
    }
    Some(read)
}

/// Reads blocks to RGBA pixels.
fn unpack(kind: u8, blocks: &[u8], width: u32, height: u32) -> Option<Rgba> {
    let Sizes { side, each, .. } = kind_sizes(kind)?;
    let read = unpacked(kind, blocks, width)?;
    let stride = (width.div_ceil(side) * side) as usize * each;
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for row in read.chunks_exact(stride).take(height as usize) {
        for pixel in row.chunks_exact(each).take(width as usize) {
            rgba.extend(match *pixel {
                [r, g, b, a] => [r, g, b, a],
                [r, g] => [r, g, 255, 255],
                _ => [pixel[0], pixel[0], pixel[0], 255],
            });
        }
    }
    Some(Rgba {
        width,
        height,
        rgba,
    })
}

/// An image at another width and height, each pixel blended from the four about it.
fn sized(image: Rgba, [width, height]: [u32; 2]) -> Rgba {
    let most = crate::image::MOST_SIDE;
    if [image.width, image.height] == [width, height] || width == 0 || height == 0 {
        return image;
    }
    if width > most || height > most {
        return image;
    }
    let (from_w, from_h) = (image.width as usize, image.height as usize);
    let at = |n: u32, of: u32, from: usize| {
        let place = ((n as f32 + 0.5) * from as f32 / of as f32 - 0.5).max(0.0);
        let low = (place as usize).min(from - 1);
        (low, (low + 1).min(from - 1), place - low as f32)
    };
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let (top, bottom, down) = at(y, height, from_h);
        for x in 0..width {
            let (left, right, across) = at(x, width, from_w);
            for c in 0..4 {
                let of = |x: usize, y: usize| f32::from(image.rgba[(y * from_w + x) * 4 + c]);
                let upper = of(left, top) + (of(right, top) - of(left, top)) * across;
                let lower = of(left, bottom) + (of(right, bottom) - of(left, bottom)) * across;
                rgba.push((upper + (lower - upper) * down).round() as u8);
            }
        }
    }
    Rgba {
        width,
        height,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_made_another_size_and_bytes_that_are_no_blocks_are_refused() {
        let image = Rgba {
            width: 2,
            height: 1,
            rgba: vec![0, 0, 0, 255, 200, 100, 0, 255],
        };
        let wide = sized(image.clone(), [4, 2]);
        assert_eq!((wide.width, wide.height, wide.rgba.len()), (4, 2, 32));
        assert_eq!(wide.rgba[..4], [0, 0, 0, 255]);
        assert_eq!(wide.rgba[12..16], [200, 100, 0, 255]);
        assert_eq!(wide.rgba[4], 50);
        assert_eq!(sized(image.clone(), [2, 1]), image);
        assert!(!is_blocks(b"\x89PNG"));
        assert!(pixels(HEAD).is_err());
        let mut cut = HEAD.to_vec();
        cut.extend([4, 0, 0, 0, 4, 0, 0, 0, 1, 1, 9, 9, 9, 9, 1, 0, 1]);
        assert!(is_blocks(&cut) && pixels(&cut).is_err());
    }

    /// A pack may come from anywhere, so blocks that no encoder makes are read too.
    #[test]
    fn blocks_of_any_bytes_are_read_to_as_many_pixels() {
        let mut last = 1u32;
        let noise: Vec<u8> = (0..64 * 4096)
            .map(|_| {
                last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (last >> 24) as u8
            })
            .collect();
        for kind in 0..8 {
            let Sizes { side, bytes, each } = kind_sizes(kind).unwrap();
            let read = unpacked(kind, &noise, side * 64).unwrap();
            let pixels = noise.len() / bytes * (side * side) as usize;
            assert_eq!(read.len(), pixels * each, "{kind}");
        }
        assert!(unpacked(8, &noise, 64).is_none());
        // One colour all over a block, as the format's public description has it.
        let mut flat = vec![0xFC, 0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        flat.extend([0x80, 0x80, 0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF]);
        for (kind, side) in [(4, 4), (7, 8)] {
            let read = unpack(kind, &flat, side, side).unwrap();
            assert!(read.rgba.chunks(4).all(|pixel| pixel == [128, 255, 0, 255]));
        }
    }
}
