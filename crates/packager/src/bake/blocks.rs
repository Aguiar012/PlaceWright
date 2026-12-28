//! Images packed into the blocks a graphics card reads.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use intel_tex_2::{bc1, bc4, bc5, bc7, RSurface, RgSurface, RgbaSurface};
use placewright_render::{BlockKind, Image, MapKind, Packing, Texture};

use crate::bake::Want;
use crate::project::Compression;

/// The fewest pixels an image has that is packed: a smaller one is read in no time, and an
/// icon shows each of its pixels.
const FEWEST: u32 = 128 * 128;

/// How near the packed colours must come to the image's, in decibels of the peak signal to
/// the noise. One that does not stays as it is.
const NEAREST: f64 = 38.0;

/// An image file as a texture for each use, or `None` for one that is not packed.
pub(super) fn texture(
    bytes: &[u8],
    wants: &BTreeSet<Want>,
    compression: Compression,
) -> Option<Vec<u8>> {
    let image = placewright_pack::image::decode(bytes).ok()?;
    if image.width * image.height < FEWEST {
        return None;
    }
    let image = Image::new(image.width, image.height, image.rgba)?;
    let uses: Vec<Option<MapKind>> = wants
        .iter()
        .filter_map(|want| match want {
            Want::Image(used) => Some(*used),
            Want::Fit(_) | Want::File | Want::Placed | Want::Around => None,
        })
        .collect();
    // With high compression an image is packed however far from it the blocks come.
    let high = compression == Compression::High;
    let near = Cell::new(true);
    // The blocks a kind was chosen by, which are those of the first copy packed in it.
    let tried: RefCell<Option<Vec<u8>>> = RefCell::new(None);
    let mut choose = |kind: BlockKind, width: u32, height: u32, pixels: &[u8]| {
        let opaque = pixels.chunks_exact(4).all(|pixel| pixel[3] == 255);
        if kind != BlockKind::Color || compression == Compression::None || !opaque {
            return kind;
        }
        if high {
            return BlockKind::Opaque;
        }
        let blocks = pack(BlockKind::Opaque, width, height, pixels);
        // Blocks of half the bytes are taken where they come as near as any must.
        if nearness(BlockKind::Opaque, &blocks, width, pixels) < NEAREST {
            if compression == Compression::Minimal {
                return kind;
            }
            // With medium they are taken all the same, by an image that is packed at
            // all: one the nearest blocks come near enough to.
            let nearest = pack(kind, width, height, pixels);
            if width * height >= FEWEST && nearness(kind, &nearest, width, pixels) < NEAREST {
                near.set(false);
            }
        }
        *tried.borrow_mut() = Some(blocks);
        BlockKind::Opaque
    };
    let mut encode = |kind: BlockKind, width: u32, height: u32, pixels: &[u8]| {
        if !near.get() {
            return Vec::new();
        }
        if let Some(blocks) = tried.borrow_mut().take() {
            return blocks;
        }
        let blocks = pack(kind, width, height, pixels);
        if kind == BlockKind::Color && width * height >= FEWEST && !high {
            near.set(nearness(kind, &blocks, width, pixels) >= NEAREST);
        }
        blocks
    };
    let packing = Packing {
        smaller: high,
        choose: &mut choose,
        encode: &mut encode,
    };
    let texture = Texture::packed(&image, &uses, packing)?;
    near.get().then(|| texture.write())
}

fn pack(kind: BlockKind, width: u32, height: u32, data: &[u8]) -> Vec<u8> {
    let stride = width * kind.channels() as u32;
    match kind {
        BlockKind::Color => {
            let opaque = data.chunks_exact(4).all(|pixel| pixel[3] == 255);
            let settings = if opaque {
                bc7::opaque_basic_settings()
            } else {
                bc7::alpha_basic_settings()
            };
            let surface = RgbaSurface {
                data,
                width,
                height,
                stride,
            };
            bc7::compress_blocks(&settings, &surface)
        }
        BlockKind::Opaque => bc1::compress_blocks(&RgbaSurface {
            data,
            width,
            height,
            stride,
        }),
        BlockKind::Two => bc5::compress_blocks(&RgSurface {
            data,
            width,
            height,
            stride,
        }),
        BlockKind::One => bc4::compress_blocks(&RSurface {
            data,
            width,
            height,
            stride,
        }),
    }
}

/// How near colours in blocks are to `pixels`, in decibels: the colour of a pixel counts
/// for as much as it shows.
fn nearness(kind: BlockKind, blocks: &[u8], width: u32, pixels: &[u8]) -> f64 {
    let read = unpack(kind, blocks, width);
    let (mut wrong, mut count) = (0.0, 0.0);
    for (a, b) in pixels.chunks_exact(4).zip(read.chunks_exact(4)) {
        let off = |n: usize| (f64::from(a[n]) - f64::from(b[n])).powi(2);
        let shows = f64::from(a[3]) / 255.0;
        wrong += (off(0) + off(1) + off(2)) * shows * shows + off(3);
        count += 3.0 * shows * shows + 1.0;
    }
    if wrong == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0 * 255.0 * count / wrong).log10()
}

/// Reads blocks back to pixels.
fn unpack(kind: BlockKind, blocks: &[u8], width: u32) -> Vec<u8> {
    let (each, size) = (kind.channels(), kind.block_bytes());
    let (across, stride) = (width as usize / 4, width as usize * each);
    let mut out = vec![0; blocks.len() / size * 16 * each];
    for (at, block) in blocks.chunks_exact(size).enumerate() {
        let to = &mut out[(at / across * 4) * stride + at % across * 4 * each..];
        match kind {
            BlockKind::Color => bcdec_rs::bc7(block, to, stride),
            BlockKind::Two => bcdec_rs::bc5(block, to, stride, false),
            BlockKind::One => bcdec_rs::bc4(block, to, stride, false),
            BlockKind::Opaque => bcdec_rs::bc1(block, to, stride),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(clear: bool) -> Vec<u8> {
        let pixel = |n: usize| {
            let (x, y) = (n % 256, n / 256);
            let wave = ((x as f32 / 9.0).sin() * 40.0 + 128.0) as u8;
            let alpha = if clear { (y as u8).max(8) } else { 255 };
            [x as u8, y as u8, wave, alpha]
        };
        let rgba: Vec<u8> = (0..256 * 256).flat_map(pixel).collect();
        placewright_pack::image::encode_png(256, 256, &rgba).unwrap()
    }

    /// A texture's blocks read back are the image a player would make of the file.
    #[test]
    fn a_baked_texture_is_the_image_made_as_it_loads() {
        for clear in [false, true] {
            let kinds = [
                MapKind::Over,
                MapKind::Color,
                MapKind::Normal,
                MapKind::Grey,
            ];
            let uses = [None].into_iter().chain(kinds.map(Some));
            let wants = uses.clone().map(Want::Image).collect();
            let file = picture(clear);
            let read = Texture::read(&texture(&file, &wants, Compression::None).unwrap()).unwrap();
            let image = placewright_pack::image::decode(&file).unwrap();
            let image = Image::new(image.width, image.height, image.rgba).unwrap();
            for used in uses {
                // The same work with pixels for blocks gives what it is to be near to.
                let mut plain = Vec::new();
                Texture::new(&image, &[used], &mut |kind, width, _, pixels| {
                    plain.push((kind, width, pixels.to_vec()));
                    Vec::new()
                })
                .unwrap();
                let levels = read.blocks(used).unwrap();
                assert_eq!(levels.len(), plain.len(), "{used:?}");
                for (blocks, (kind, width, pixels)) in levels.iter().zip(&plain) {
                    let back = unpack(*kind, blocks, *width);
                    assert_eq!(back.len(), pixels.len());
                    let off = back.iter().zip(pixels);
                    let off: f64 = off
                        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
                        .sum();
                    let off = (off / pixels.len() as f64).sqrt();
                    // A copy of a few pixels changes much from each to the next.
                    let most = if *width > 64 { 2.0 } else { 12.0 };
                    assert!(off < most, "{used:?} {clear} {width}: {off}");
                }
            }
        }
    }

    #[test]
    fn a_small_image_and_one_that_would_look_otherwise_are_not_packed() {
        let wants = [Want::Image(None)].into();
        let small = placewright_pack::image::encode_png(64, 64, &[9; 64 * 64 * 4]).unwrap();
        assert_eq!(texture(&small, &wants, Compression::None), None);
        let mut last = 1u32;
        let noise: Vec<u8> = (0..256 * 256 * 4)
            .map(|_| {
                last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (last >> 24) as u8
            })
            .collect();
        let noise = placewright_pack::image::encode_png(256, 256, &noise).unwrap();
        assert_eq!(texture(&noise, &wants, Compression::None), None);
    }

    /// A picture of `side` pixels a side with nothing clear in it: flat tiles, which any
    /// blocks hold as they are, or stripes of three colours a block, which those of half
    /// the bytes cannot.
    fn opaque(side: usize, striped: bool) -> Vec<u8> {
        let pixel = |n: usize| {
            let (x, y) = (n % side, n / side);
            let tile = ((x / 8 * 37 + y / 8 * 91) % 200) as u8;
            match (striped, x % 4) {
                (false, _) => [tile, 255 - tile, 60, 255],
                (true, 0 | 1) => [250, tile, 0, 255],
                (true, 2) => [0, 250, tile, 255],
                (true, _) => [tile, 0, 250, 255],
            }
        };
        let rgba: Vec<u8> = (0..side * side).flat_map(pixel).collect();
        placewright_pack::image::encode_png(side as u32, side as u32, &rgba).unwrap()
    }

    /// How far the pixels of two images are from each other, on average.
    fn off(a: &[u8], b: &[u8]) -> f64 {
        assert_eq!(a.len(), b.len());
        let off = a.iter().zip(b);
        let off: f64 = off
            .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
            .sum();
        (off / a.len() as f64).sqrt()
    }

    #[test]
    fn an_image_is_made_as_small_as_the_compression_says_and_reads_back_to_its_pixels() {
        let wants: BTreeSet<Want> = [Want::Image(None)].into();
        // The bytes of the largest copy, and the pixels the pack reads back of it.
        let made = |file: &[u8], compression| {
            let kept = texture(file, &wants, compression)?;
            let largest = Texture::read(&kept)?.blocks(None)?.remove(0).len();
            assert!(placewright_pack::image::is_blocks(&kept));
            let read = placewright_pack::image::decode(&kept).unwrap();
            let own = placewright_pack::image::decode(file).unwrap();
            assert_eq!((read.width, read.height), (own.width, own.height));
            Some((largest, off(&read.rgba, &own.rgba)))
        };
        let (color, opaque_blocks) = (512 * 512, 512 * 512 / 2);
        let (flat, striped, clear) = (opaque(512, false), opaque(512, true), picture(true));
        // With none, every image is in the blocks that come nearest.
        for file in [&flat, &striped] {
            let (bytes, off) = made(file, Compression::None).unwrap();
            assert!(bytes == color && off < 2.0, "{bytes} {off}");
        }
        // With minimal, one that half the bytes hold as well is in those, and no other.
        let (bytes, off) = made(&flat, Compression::Minimal).unwrap();
        assert!(bytes == opaque_blocks && off < 2.0, "{bytes} {off}");
        assert_eq!(made(&striped, Compression::Minimal).unwrap().0, color);
        assert_eq!(made(&clear, Compression::Minimal).unwrap().0, 256 * 256);
        // With medium every one with nothing clear in it is, at its full size.
        for (file, off) in [(&flat, 2.0), (&striped, 255.0)] {
            let (bytes, was_off) = made(file, Compression::Medium).unwrap();
            assert_eq!(bytes, color / 2);
            assert!(was_off < off, "{was_off}");
        }
        assert_eq!(made(&clear, Compression::Medium).unwrap().0, 256 * 256);
        // With high, all with nothing clear are, at half their width and height, and what
        // reads them is still given the image's own size.
        for file in [&flat, &striped] {
            let (bytes, _) = made(file, Compression::High).unwrap();
            assert_eq!(bytes, opaque_blocks / 4);
        }
        // Its tiles' edges are soft, and no more is lost.
        let off = made(&flat, Compression::High).unwrap().1;
        assert!(off < 30.0, "{off}");
        // An icon keeps its size, and one that is clear in places its kind.
        assert_eq!(made(&clear, Compression::High).unwrap().0, 256 * 256);
        // What no blocks come near to is packed all the same.
        let mut last = 1u32;
        let noise: Vec<u8> = (0..256 * 256 * 4)
            .map(|_| {
                last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (last >> 24) as u8
            })
            .collect();
        let noise = placewright_pack::image::encode_png(256, 256, &noise).unwrap();
        assert!(made(&noise, Compression::Minimal).is_none());
        assert!(made(&noise, Compression::High).is_some());
    }
}
