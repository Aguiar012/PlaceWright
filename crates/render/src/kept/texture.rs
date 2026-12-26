//! An image packed into blocks the device reads as they are, with each smaller copy of
//! itself, for each thing it is drawn as.
//!
//! ```text
//! "PWTEXT" | version u8
//!   | the small copy: width u8, height u8, four bytes a pixel
//!   | runs u8: kind u8, levels u8: width u32, height u32, bytes u32
//!   | uses u8: use u8, run u8, first level u8
//!   | the levels' blocks, one after another
//! ```
//!
//! Numbers are little-endian. Two uses whose pixels are the same share a run of levels,
//! and one that is held smaller starts further into it.

use crate::device::images::{shown_levels, small_of};
use crate::kept::{take, take_bytes, take_u32};
use crate::{Image, MapKind, ModelMap};

const HEAD: &[u8] = b"PWTEXT\x01";

/// How blocks of four pixels by four hold them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// Colour in sRGB and alpha: BC7, sixteen bytes a block.
    Color,
    /// Red and green: BC5, sixteen bytes a block.
    Two,
    /// Red: BC4, eight bytes a block.
    One,
}

impl BlockKind {
    const ALL: [BlockKind; 3] = [BlockKind::Color, BlockKind::Two, BlockKind::One];

    pub(crate) fn format(self) -> wgpu::TextureFormat {
        match self {
            BlockKind::Color => wgpu::TextureFormat::Bc7RgbaUnormSrgb,
            BlockKind::Two => wgpu::TextureFormat::Bc5RgUnorm,
            BlockKind::One => wgpu::TextureFormat::Bc4RUnorm,
        }
    }

    /// Bytes a pixel is given to the [`Encoder`] in.
    pub fn channels(self) -> usize {
        match self {
            BlockKind::Color => 4,
            BlockKind::Two => 2,
            BlockKind::One => 1,
        }
    }

    fn block_bytes(self) -> usize {
        match self {
            BlockKind::One => 8,
            BlockKind::Color | BlockKind::Two => 16,
        }
    }

    fn of(kind: Option<MapKind>) -> BlockKind {
        match kind {
            Some(MapKind::Normal) => BlockKind::Two,
            Some(MapKind::Grey) => BlockKind::One,
            _ => BlockKind::Color,
        }
    }
}

/// Packs pixels into blocks: the kind, the width and height, each a multiple of four, and
/// the pixels, [`channels`](BlockKind::channels) bytes each.
pub type Encoder<'a> = dyn FnMut(BlockKind, u32, u32, &[u8]) -> Vec<u8> + 'a;

/// The width, the height and the pixels or blocks of a copy of an image.
type Level = (u32, u32, Vec<u8>);

/// What an image is drawn as, by its number in a file: `None` whole, on a face, in the
/// sky, on the ground or in an interface, or over a custom mesh.
const USES: [Option<MapKind>; 6] = [
    None,
    Some(MapKind::Over),
    Some(MapKind::Cut),
    Some(MapKind::Color),
    Some(MapKind::Normal),
    Some(MapKind::Grey),
];

/// An image in blocks, drawn whole.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockTexture {
    pub(crate) kind: BlockKind,
    /// Each copy's width, height and blocks, the largest first.
    pub(crate) levels: Vec<Level>,
    /// The image a few pixels each way.
    pub(crate) small: Image,
}

impl BlockTexture {
    /// The image's width and height.
    pub fn size(&self) -> [u32; 2] {
        self.levels.first().map_or([0; 2], |(w, h, _)| [*w, *h])
    }
}

/// An image in blocks for each thing it was packed for.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    small: Image,
    runs: Vec<(BlockKind, Vec<Level>)>,
    /// For each use, the run it reads and the level it starts at.
    uses: Vec<(Option<MapKind>, usize, usize)>,
}

/// Whether bytes are what [`Texture::write`] wrote, and not an image's file.
pub fn is_texture(bytes: &[u8]) -> bool {
    bytes.starts_with(HEAD)
}

impl Texture {
    /// Packs an image for each of `uses`, by `encode`. `None` for one whose sides are no
    /// multiples of four, which no device takes in blocks.
    pub fn new(image: &Image, uses: &[Option<MapKind>], encode: &mut Encoder<'_>) -> Option<Self> {
        if !image.width().is_multiple_of(4) || !image.height().is_multiple_of(4) {
            return None;
        }
        let whole = shown_levels(image);
        let small = small_of(&whole)?.clone();
        // The runs as pixels, to tell which uses are alike.
        let mut runs: Vec<(BlockKind, Vec<Level>)> = Vec::new();
        let mut found = Vec::new();
        for &used in uses {
            let levels: Vec<Level> = match used {
                None => (whole.iter())
                    .map(|level| (level.width(), level.height(), level.rgba().to_vec()))
                    .collect(),
                Some(kind) => ModelMap::new(kind, image.clone()).levels,
            };
            if levels
                .first()
                .is_none_or(|(w, h, _)| w % 4 != 0 || h % 4 != 0)
            {
                return None;
            }
            let kind = BlockKind::of(used);
            let same = runs.iter().position(|(of, run)| {
                *of == kind && run.len() >= levels.len() && run.ends_with(&levels)
            });
            let run = same.unwrap_or_else(|| {
                runs.push((kind, levels.clone()));
                runs.len() - 1
            });
            found.push((used, run, runs[run].1.len() - levels.len()));
        }
        for (kind, levels) in &mut runs {
            for (width, height, pixels) in levels {
                let (across, down, filled) = filled(*width, *height, kind.channels(), pixels);
                *pixels = encode(*kind, across, down, &filled);
            }
        }
        Some(Texture {
            small,
            runs,
            uses: found,
        })
    }

    /// The image whole, if it was packed for that.
    pub fn whole(&self) -> Option<BlockTexture> {
        let (kind, levels) = self.levels(None)?;
        Some(BlockTexture {
            kind,
            levels,
            small: self.small.clone(),
        })
    }

    /// The image as what covers a mesh, if it was packed for that.
    pub fn map(&self, kind: MapKind) -> Option<ModelMap> {
        let (blocks, levels) = self.levels(Some(kind))?;
        Some(ModelMap {
            kind,
            levels,
            blocks: Some(blocks),
        })
    }

    /// The blocks of each copy for one use, the largest first.
    pub fn blocks(&self, used: Option<MapKind>) -> Option<Vec<Vec<u8>>> {
        let (_, levels) = self.levels(used)?;
        Some(levels.into_iter().map(|(.., blocks)| blocks).collect())
    }

    fn levels(&self, used: Option<MapKind>) -> Option<(BlockKind, Vec<Level>)> {
        let (_, run, first) = self.uses.iter().find(|(of, ..)| *of == used)?;
        let (kind, levels) = self.runs.get(*run)?;
        Some((*kind, levels.get(*first..)?.to_vec()))
    }

    /// Writes it to be kept.
    pub fn write(&self) -> Vec<u8> {
        let mut out = HEAD.to_vec();
        out.extend([self.small.width() as u8, self.small.height() as u8]);
        out.extend(self.small.rgba());
        out.push(self.runs.len() as u8);
        for (kind, levels) in &self.runs {
            let kind = BlockKind::ALL.iter().position(|of| of == kind);
            out.extend([kind.unwrap_or_default() as u8, levels.len() as u8]);
            for (width, height, _) in levels {
                out.extend(width.to_le_bytes());
                out.extend(height.to_le_bytes());
            }
        }
        out.push(self.uses.len() as u8);
        for (used, run, first) in &self.uses {
            let used = USES.iter().position(|of| of == used);
            out.extend([used.unwrap_or_default() as u8, *run as u8, *first as u8]);
        }
        for (_, _, blocks) in self.runs.iter().flat_map(|(_, levels)| levels) {
            out.extend(blocks);
        }
        out
    }

    /// Reads what [`write`](Self::write) wrote. `None` for bytes that are not whole.
    pub fn read(bytes: &[u8]) -> Option<Texture> {
        let mut left = bytes.strip_prefix(HEAD)?;
        let left = &mut left;
        let [width, height] = take(left)?;
        let pixels = take_bytes(left, usize::from(width) * usize::from(height) * 4)?;
        let small = Image::new(width.into(), height.into(), pixels.to_vec())?;
        let [count] = take(left)?;
        let mut runs = Vec::new();
        for _ in 0..count {
            let [kind, levels] = take(left)?;
            let kind = *BlockKind::ALL.get(usize::from(kind))?;
            let sizes: Option<Vec<_>> = (0..levels)
                .map(|_| Some((take_u32(left)?, take_u32(left)?)))
                .collect();
            let sizes = sizes?;
            // Each level is half the last, as the device takes it to be.
            let halves = |n: u32| (n / 2).max(1);
            let sound = (sizes.first())
                .is_some_and(|(w, h)| *w > 0 && *h > 0 && w % 4 == 0 && h % 4 == 0)
                && (sizes.windows(2)).all(|two| two[1] == (halves(two[0].0), halves(two[0].1)));
            if !sound {
                return None;
            }
            runs.push((kind, sizes));
        }
        let [count] = take(left)?;
        let mut uses = Vec::new();
        for _ in 0..count {
            let [used, run, first] = take(left)?.map(usize::from);
            let levels = &runs.get(run)?.1;
            let (width, height) = levels.get(first)?;
            if width % 4 != 0 || height % 4 != 0 {
                return None;
            }
            uses.push((*USES.get(used)?, run, first));
        }
        let mut read = Vec::new();
        for (kind, sizes) in runs {
            let levels: Option<Vec<Level>> = (sizes.into_iter())
                .map(|(width, height)| {
                    let blocks = width.div_ceil(4) as usize * height.div_ceil(4) as usize;
                    let blocks = take_bytes(left, blocks.checked_mul(kind.block_bytes())?)?;
                    Some((width, height, blocks.to_vec()))
                })
                .collect();
            read.push((kind, levels?));
        }
        left.is_empty().then_some(Texture {
            small,
            runs: read,
            uses,
        })
    }
}

/// Pixels with their last column and row again until each side is a multiple of four.
fn filled(width: u32, height: u32, each: usize, pixels: &[u8]) -> (u32, u32, Vec<u8>) {
    let (across, down) = (width.next_multiple_of(4), height.next_multiple_of(4));
    if (across, down) == (width, height) {
        return (width, height, pixels.to_vec());
    }
    let mut out = Vec::with_capacity(across as usize * down as usize * each);
    for y in 0..down {
        for x in 0..across {
            let at = (y.min(height - 1) * width + x.min(width - 1)) as usize * each;
            out.extend(&pixels[at..at + each]);
        }
    }
    (across, down, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps a mark of what it was given in blocks of the right size.
    fn mark(kind: BlockKind, width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        assert_eq!(pixels.len(), (width * height) as usize * kind.channels());
        let blocks = (width / 4 * (height / 4)) as usize;
        vec![pixels[0]; blocks * kind.block_bytes()]
    }

    fn picture(width: u32, height: u32, clear: bool) -> Image {
        Image::from_fn(width, height, |x, y| {
            [x as u8, y as u8, 9, if clear { x as u8 } else { 255 }]
        })
    }

    #[test]
    fn a_kept_texture_reads_back_and_uses_that_are_alike_share() {
        let plain = Texture::new(&picture(2048, 64, false), &USES, &mut mark).unwrap();
        // The colours share one run; a map starts a level in, as it is held smaller.
        assert_eq!(plain.runs.len(), 3);
        assert_eq!(plain.whole().unwrap().size(), [2048, 64]);
        let over = plain.map(MapKind::Over).unwrap();
        assert_eq!((over.levels[0].0, over.levels[0].1), (1024, 32));
        assert_eq!(over.format(), BlockKind::Color.format());
        let grey = plain.map(MapKind::Grey).unwrap();
        assert_eq!((grey.levels[0].0, grey.levels[0].1), (512, 16));
        // The last copy of one pixel is a block all the same.
        assert_eq!(grey.levels.last().unwrap().2.len(), 8);
        let kept = plain.write();
        assert!(is_texture(&kept));
        assert_eq!(Texture::read(&kept), Some(plain));
        for end in [0, 7, 9, 200, kept.len() / 2, kept.len() - 1] {
            assert_eq!(Texture::read(&kept[..end]), None, "{end}");
        }

        // Where the image is clear in places the colours differ.
        let see_through = Texture::new(&picture(64, 64, true), &USES[..4], &mut mark).unwrap();
        assert!(see_through.runs.len() > 1);
        assert_eq!(see_through.map(MapKind::Normal), None);
    }

    #[test]
    fn an_image_no_device_takes_in_blocks_is_not_packed() {
        assert!(Texture::new(&picture(30, 64, false), &[None], &mut mark).is_none());
    }
}
