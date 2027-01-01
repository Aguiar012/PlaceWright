//! The game's icon. Android 8 and later draw an app's icon as two layers of 108 units a
//! side, cut to the shape the phone's maker chose: of the 72 in the middle at most is
//! seen, and the rest shows only as the layers move. So the game's picture fills the
//! middle 72 of the front layer, and its edge runs on to the sides of it; where the
//! picture is clear, the template's back layer shows.

use placewright_pack::image::{decode_png, encode_png, Rgba};

/// The name of the front layer's resource in the template.
pub const LAYER: &str = "icon_foreground";

/// The smallest side an icon may have, as on the other platforms.
pub const SMALLEST: u32 = 16;

/// A picture in the template that the game's takes the place of.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Its path in the APK or the module.
    pub path: String,
    /// How many pixels a side it is to have.
    pub side: u32,
    /// Whether it is the front layer, and not the whole icon.
    pub layer: bool,
}

impl Picture {
    /// The picture a file resource is, if it is one of the icon's: of the app's icon
    /// itself where `icon`, or of the front layer, by its `name`. `density` is its
    /// configuration's. An icon that is XML, which puts the layers together, is kept.
    pub fn of(icon: bool, name: &str, path: String, density: u32) -> Option<Picture> {
        let layer = name == LAYER;
        if !(icon || layer) || path.ends_with(".xml") {
            return None;
        }
        // An icon is 48 units a side; a unit is a pixel at 160 dots an inch. One for any
        // density is made for the finest.
        let units = if layer { 108 } else { 48 };
        let density = match density {
            0 => 160,
            0xfffe | 0xffff => 640,
            density => density,
        };
        Some(Picture {
            path,
            side: units * density / 160,
            layer,
        })
    }
}

/// The game's icon, read.
pub struct Icon(Rgba);

impl Icon {
    /// Reads a square PNG of at least [`SMALLEST`] pixels a side.
    pub fn read(png: &[u8]) -> Result<Icon, String> {
        let image = decode_png(png).map_err(|_| {
            "the icon is not a PNG image. Give a square PNG, as 512 by 512 pixels".to_owned()
        })?;
        if image.width != image.height || image.width < SMALLEST {
            return Err(format!(
                "the icon is {} by {} pixels. Give a square PNG of at least {SMALLEST} pixels \
                 a side, as 512 by 512",
                image.width, image.height
            ));
        }
        Ok(Icon(image))
    }

    /// The PNG that takes a template's picture's place.
    pub fn draw(&self, picture: &Picture) -> Result<Vec<u8>, String> {
        let side = picture.side;
        if !picture.layer {
            let rgba = scale(&self.0.rgba, self.0.width, side);
            return encode_png(side, side, &rgba);
        }
        let inner = side * 72 / 108;
        let from = (side - inner) / 2;
        let middle = scale(&self.0.rgba, self.0.width, inner);
        let mut rgba = Vec::with_capacity((side * side * 4) as usize);
        let clamp = |n: u32| n.saturating_sub(from).min(inner - 1);
        for y in 0..side {
            for x in 0..side {
                let at = ((clamp(y) * inner + clamp(x)) * 4) as usize;
                rgba.extend_from_slice(&middle[at..at + 4]);
            }
        }
        encode_png(side, side, &rgba)
    }
}

/// Scales a square RGBA image, larger or smaller, each pixel a weighted mean of those
/// near it. Colours are weighted by their alpha, so that clear pixels add none.
fn scale(rgba: &[u8], from: u32, to: u32) -> Vec<u8> {
    let (from, to) = (from as usize, to as usize);
    let weights = weights(from, to);
    // Across, then down.
    let mut across = vec![[0.0f32; 4]; to * from];
    for y in 0..from {
        for (x, near) in weights.iter().enumerate() {
            let sum = &mut across[y * to + x];
            for &(at, weight) in near {
                let pixel = &rgba[(y * from + at) * 4..][..4];
                let alpha = f32::from(pixel[3]) * weight;
                for c in 0..3 {
                    sum[c] += f32::from(pixel[c]) * alpha;
                }
                sum[3] += alpha;
            }
        }
    }
    let mut out = Vec::with_capacity(to * to * 4);
    for near in &weights {
        for x in 0..to {
            let mut sum = [0.0f32; 4];
            for &(at, weight) in near {
                for (sum, part) in sum.iter_mut().zip(across[at * to + x]) {
                    *sum += part * weight;
                }
            }
            for c in 0..3 {
                let colour = if sum[3] > 0.0 { sum[c] / sum[3] } else { 0.0 };
                out.push((colour + 0.5) as u8);
            }
            out.push((sum[3] + 0.5) as u8);
        }
    }
    out
}

/// For each pixel of a row of `to`, the pixels of a row of `from` it is made of and how
/// much of each, which add up to 1.
fn weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f32 / to as f32;
    let reach = step.max(1.0);
    let row = |n: usize| {
        let middle = (n as f32 + 0.5) * step;
        let first = (middle - reach).max(0.0) as usize;
        let last = ((middle + reach) as usize).min(from - 1);
        let mut near: Vec<(usize, f32)> = (first..=last)
            .map(|at| (at, 1.0 - (at as f32 + 0.5 - middle).abs() / reach))
            .filter(|(_, weight)| *weight > 0.0)
            .collect();
        let sum: f32 = near.iter().map(|(_, weight)| weight).sum();
        near.iter_mut().for_each(|(_, weight)| *weight /= sum);
        near
    };
    (0..to).map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(density: u32, layer: bool) -> Picture {
        let name = if layer { LAYER } else { "icon" };
        Picture::of(!layer, name, "res/a.png".to_owned(), density).unwrap()
    }

    #[test]
    fn the_icon_fills_the_middle_of_its_layer_and_runs_on_to_the_sides() {
        // Red on the left, blue on the right.
        let side = 64;
        let half = |x| {
            if x < side / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        };
        let rgba: Vec<u8> = (0..side * side).flat_map(|i| half(i % side)).collect();
        let icon = Icon::read(&encode_png(side, side, &rgba).unwrap()).unwrap();
        let layer = decode_png(&icon.draw(&picture(640, true)).unwrap()).unwrap();
        assert_eq!((layer.width, layer.height), (432, 432));
        let at = |x: usize, y: usize| &layer.rgba[(y * 432 + x) * 4..][..4];
        for y in [0, 216, 431] {
            assert_eq!(at(0, y), [255, 0, 0, 255]);
            assert_eq!(at(200, y), [255, 0, 0, 255]);
            assert_eq!(at(431, y), [0, 0, 255, 255]);
        }
        let whole = decode_png(&icon.draw(&picture(0, false)).unwrap()).unwrap();
        assert_eq!((whole.width, whole.height), (48, 48));
    }

    #[test]
    fn clear_pixels_add_no_colour_at_any_size() {
        let rgba: Vec<u8> = (0..32 * 32)
            .flat_map(|i| {
                if i % 2 == 0 {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 0]
                }
            })
            .collect();
        for to in [16, 32, 100] {
            for pixel in scale(&rgba, 32, to).chunks_exact(4) {
                assert!(
                    pixel[3] == 0 || pixel[..3] == [255, 0, 0],
                    "{to}: {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn an_icon_that_is_not_square_or_not_png_is_refused() {
        let png = encode_png(32, 16, &[0; 32 * 16 * 4]).unwrap();
        let why = |png: &[u8]| Icon::read(png).err().unwrap();
        assert!(why(&png).contains("is 32 by 16 pixels"));
        assert!(why(b"GIF89a").contains("is not a PNG"));
    }
}
