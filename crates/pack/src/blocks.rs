//! An image the packager packed into the blocks a graphics card reads, read back to
//! pixels: for what wants the pixels of an image whose file a pack leaves out.
//!
//! The layout is `placewright_render::Texture`'s, which writes it. This reads the largest
//! copy of the image whole, or, of one packed only to lie over a mesh, of its colour.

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

/// Bytes a block takes, and bytes a pixel read from it, for each kind by its number.
fn kind_sizes(kind: u8) -> Option<(usize, usize)> {
    Some(match kind {
        0 => (16, 4),
        1 => (16, 2),
        2 => (8, 1),
        3 => (8, 4),
        _ => return None,
    })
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
        let (block, _) = kind_sizes(*kind)?;
        for (level, (width, height)) in sizes.iter().enumerate() {
            let blocks = (width.div_ceil(4) as usize).checked_mul(height.div_ceil(4) as usize)?;
            let bytes = blocks.checked_mul(block)?;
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

/// Reads blocks to RGBA pixels.
fn unpack(kind: u8, blocks: &[u8], width: u32, height: u32) -> Option<Rgba> {
    let (size, each) = kind_sizes(kind)?;
    let (across, down) = (width.div_ceil(4) as usize, height.div_ceil(4) as usize);
    let stride = across * 4 * each;
    let mut read = vec![0; stride * down * 4];
    for (n, block) in blocks.chunks_exact(size).enumerate() {
        let to = &mut read[(n / across * 4) * stride + n % across * 4 * each..];
        match kind {
            0 => bcdec_rs::bc7(block, to, stride),
            1 => bcdec_rs::bc5(block, to, stride, false),
            2 => bcdec_rs::bc4(block, to, stride, false),
            _ => bcdec_rs::bc1(block, to, stride),
        }
    }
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
}
