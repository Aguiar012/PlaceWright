//! Images packed into the blocks a graphics card reads.

use std::collections::BTreeSet;

use intel_tex_2::{bc4, bc5, bc7, RSurface, RgSurface, RgbaSurface};
use placewright_render::{BlockKind, Image, MapKind, Texture};

use crate::bake::Want;

/// The fewest pixels an image has that is packed: a smaller one is read in no time, and an
/// icon shows each of its pixels.
const FEWEST: u32 = 128 * 128;

/// How near the packed colours must come to the image's, in decibels of the peak signal to
/// the noise. One that does not stays as it is.
const NEAREST: f64 = 38.0;

/// An image file as a texture for each use, or `None` for one that is not packed.
pub(super) fn texture(bytes: &[u8], wants: &BTreeSet<Want>) -> Option<Vec<u8>> {
    let image = placewright_pack::image::decode(bytes).ok()?;
    if image.width * image.height < FEWEST {
        return None;
    }
    let image = Image::new(image.width, image.height, image.rgba)?;
    let uses: Vec<Option<MapKind>> = wants
        .iter()
        .filter_map(|want| match want {
            Want::Image(used) => Some(*used),
            Want::Fit(_) => None,
        })
        .collect();
    let mut near = true;
    let texture = Texture::new(&image, &uses, &mut |kind, width, height, pixels| {
        if !near {
            return Vec::new();
        }
        let blocks = pack(kind, width, height, pixels);
        if kind == BlockKind::Color && width * height >= FEWEST {
            near &= nearness(&blocks, width, pixels) >= NEAREST;
        }
        blocks
    })?;
    near.then(|| texture.write())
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
fn nearness(blocks: &[u8], width: u32, pixels: &[u8]) -> f64 {
    let read = unpack(BlockKind::Color, blocks, width);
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
    let (each, size) = (kind.channels(), if kind == BlockKind::One { 8 } else { 16 });
    let (across, stride) = (width as usize / 4, width as usize * each);
    let mut out = vec![0; blocks.len() / size * 16 * each];
    for (at, block) in blocks.chunks_exact(size).enumerate() {
        let to = &mut out[(at / across * 4) * stride + at % across * 4 * each..];
        match kind {
            BlockKind::Color => bcdec_rs::bc7(block, to, stride),
            BlockKind::Two => bcdec_rs::bc5(block, to, stride, false),
            BlockKind::One => bcdec_rs::bc4(block, to, stride, false),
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
            let read = Texture::read(&texture(&file, &wants).unwrap()).unwrap();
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
        assert_eq!(texture(&small, &wants), None);
        let mut last = 1u32;
        let noise: Vec<u8> = (0..256 * 256 * 4)
            .map(|_| {
                last = last.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (last >> 24) as u8
            })
            .collect();
        let noise = placewright_pack::image::encode_png(256, 256, &noise).unwrap();
        assert_eq!(texture(&noise, &wants), None);
    }
}
