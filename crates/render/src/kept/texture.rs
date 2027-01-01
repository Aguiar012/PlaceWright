//! An image packed into blocks the device reads as they are, with each smaller copy of
//! itself, for each thing it is drawn as.
//!
//! ```text
//! "PWTEXT" | version u8
//!   | the image's own width u32, height u32
//!   | the small copy: width u8, height u8, four bytes a pixel
//!   | runs u8: kind u8, levels u8: width u32, height u32, bytes u32
//!   | uses u8: use u8, run u8, first level u8
//!   | the levels' blocks, one after another
//! ```
//!
//! Numbers are little-endian. Two uses whose pixels are the same share a run of levels,
//! and one that is held smaller starts further into it. An image packed
//! [smaller](Packing::smaller) holds no copy as large as itself, and still says its size.

use std::borrow::Cow;

use crate::device::images::{shown_levels, small_of};
use crate::kept::{take, take_bytes, take_u32};
use crate::{Image, MapKind, ModelMap};

const HEAD: &[u8] = b"PWTEXT\x02";

/// The blocks a device reads. One of a computer reads the first, one of a phone the second,
/// and some read both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// BC.
    Bc,
    /// ASTC for colour, and EAC for numbers.
    Astc,
}

/// Which families of blocks a device reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Families {
    pub bc: bool,
    pub astc: bool,
}

impl Families {
    pub fn has(self, family: Family) -> bool {
        match family {
            Family::Bc => self.bc,
            Family::Astc => self.astc,
        }
    }

    pub fn any(self) -> bool {
        self.bc || self.astc
    }
}

/// How blocks of pixels hold them: of four by four, but where it says otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// Colour in sRGB and alpha: BC7, sixteen bytes a block.
    Color,
    /// Red and green: BC5, sixteen bytes a block.
    Two,
    /// Red: BC4, eight bytes a block.
    One,
    /// Colour in sRGB with no alpha: BC1, eight bytes a block, half of what
    /// [`Color`](Self::Color) takes and not as near.
    Opaque,
    /// [`Color`](Self::Color) in ASTC, as large and as near.
    AstcColor,
    /// [`Two`](Self::Two) in EAC, as large and nearer.
    EacTwo,
    /// [`One`](Self::One) in EAC, as large.
    EacOne,
    /// [`Opaque`](Self::Opaque) in ASTC: sixteen bytes a block of eight pixels by eight, a
    /// quarter of what [`AstcColor`](Self::AstcColor) takes.
    AstcOpaque,
}

impl BlockKind {
    const ALL: [BlockKind; 8] = [
        BlockKind::Color,
        BlockKind::Two,
        BlockKind::One,
        BlockKind::Opaque,
        BlockKind::AstcColor,
        BlockKind::EacTwo,
        BlockKind::EacOne,
        BlockKind::AstcOpaque,
    ];

    pub fn family(self) -> Family {
        match self {
            BlockKind::Color | BlockKind::Two | BlockKind::One | BlockKind::Opaque => Family::Bc,
            BlockKind::AstcColor
            | BlockKind::EacTwo
            | BlockKind::EacOne
            | BlockKind::AstcOpaque => Family::Astc,
        }
    }

    /// Whether it holds colour, and alpha too.
    pub fn is_color(self) -> bool {
        matches!(self, BlockKind::Color | BlockKind::AstcColor)
    }

    /// The smaller kind for colour with no alpha.
    pub fn opaque(self) -> BlockKind {
        match self.family() {
            Family::Bc => BlockKind::Opaque,
            Family::Astc => BlockKind::AstcOpaque,
        }
    }

    /// Its number in a file, which the pack crate reads blocks by.
    pub fn number(self) -> u8 {
        BlockKind::ALL
            .iter()
            .position(|of| *of == self)
            .unwrap_or_default() as u8
    }

    /// Pixels a side of a block.
    pub fn side(self) -> u32 {
        match self {
            BlockKind::AstcOpaque => 8,
            _ => 4,
        }
    }

    /// The blocks a copy of an image takes.
    pub fn blocks(self, width: u32, height: u32) -> usize {
        width.div_ceil(self.side()) as usize * height.div_ceil(self.side()) as usize
    }

    pub(crate) fn format(self) -> wgpu::TextureFormat {
        match self {
            BlockKind::Color => wgpu::TextureFormat::Bc7RgbaUnormSrgb,
            BlockKind::Two => wgpu::TextureFormat::Bc5RgUnorm,
            BlockKind::One => wgpu::TextureFormat::Bc4RUnorm,
            BlockKind::Opaque => wgpu::TextureFormat::Bc1RgbaUnormSrgb,
            BlockKind::AstcColor => astc(wgpu::AstcBlock::B4x4),
            BlockKind::EacTwo => wgpu::TextureFormat::EacRg11Unorm,
            BlockKind::EacOne => wgpu::TextureFormat::EacR11Unorm,
            BlockKind::AstcOpaque => astc(wgpu::AstcBlock::B8x8),
        }
    }

    /// Bytes a pixel is given to the [`Encoder`] in.
    pub fn channels(self) -> usize {
        match self {
            BlockKind::Color | BlockKind::Opaque | BlockKind::AstcColor | BlockKind::AstcOpaque => {
                4
            }
            BlockKind::Two | BlockKind::EacTwo => 2,
            BlockKind::One | BlockKind::EacOne => 1,
        }
    }

    /// Bytes a block takes.
    pub fn block_bytes(self) -> usize {
        match self {
            BlockKind::One | BlockKind::Opaque | BlockKind::EacOne => 8,
            _ => 16,
        }
    }

    fn of(kind: Option<MapKind>, family: Family) -> BlockKind {
        match (kind, family) {
            (Some(MapKind::Normal), Family::Bc) => BlockKind::Two,
            (Some(MapKind::Normal), Family::Astc) => BlockKind::EacTwo,
            (Some(MapKind::Grey), Family::Bc) => BlockKind::One,
            (Some(MapKind::Grey), Family::Astc) => BlockKind::EacOne,
            (_, Family::Bc) => BlockKind::Color,
            (_, Family::Astc) => BlockKind::AstcColor,
        }
    }
}

fn astc(block: wgpu::AstcBlock) -> wgpu::TextureFormat {
    wgpu::TextureFormat::Astc {
        block,
        channel: wgpu::AstcChannel::UnormSrgb,
    }
}

/// Packs pixels into blocks: the kind, the width and height, each a multiple of its
/// [`side`](BlockKind::side), and the pixels, [`channels`](BlockKind::channels) bytes each.
pub type Encoder<'a> = dyn FnMut(BlockKind, u32, u32, &[u8]) -> Vec<u8> + 'a;

/// Says which kind of blocks the copies of one use are packed in, given the kind they
/// would be, and the width, the height and the pixels of the largest: that kind, or for
/// [colour](BlockKind::is_color) with no alpha the [smaller one](BlockKind::opaque), where
/// the sides are multiples of its blocks'.
pub type Chooser<'a> = dyn FnMut(BlockKind, u32, u32, &[u8]) -> BlockKind + 'a;

/// How an image is packed.
pub struct Packing<'a, 'b> {
    /// The blocks the device reads.
    pub family: Family,
    /// Leaves out the largest copy of an image of over [`SMALLER_OVER`] pixels a side, so
    /// that it is held at half its width and height.
    pub smaller: bool,
    pub choose: &'a mut Chooser<'b>,
    pub encode: &'a mut Encoder<'b>,
}

/// The most pixels a side of an image that is not made [smaller](Packing::smaller): an
/// icon shows each of its pixels.
pub const SMALLER_OVER: u32 = 256;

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
    /// The image's own width and height, which its largest copy may be smaller than.
    pub(crate) size: [u32; 2],
}

impl BlockTexture {
    /// The image's width and height, as its file has them.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The blocks a device has to read for it.
    pub fn family(&self) -> Family {
        self.kind.family()
    }

    /// The width and height of the largest copy held.
    pub(crate) fn held(&self) -> [u32; 2] {
        self.levels.first().map_or([0; 2], |(w, h, _)| [*w, *h])
    }
}

/// An image in blocks for each thing it was packed for.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    /// The image's own width and height.
    size: [u32; 2],
    small: Image,
    runs: Vec<(BlockKind, Vec<Level>)>,
    /// For each use, the run it reads and the level it starts at.
    uses: Vec<(Option<MapKind>, usize, usize)>,
}

/// Whether bytes are what [`Texture::write`] wrote, and not an image's file.
pub fn is_texture(bytes: &[u8]) -> bool {
    bytes.starts_with(HEAD)
}

/// The family of the blocks of what [`Texture::write`] wrote.
pub fn family_of(bytes: &[u8]) -> Option<Family> {
    let mut left = bytes.strip_prefix(HEAD)?;
    let left = &mut left;
    let (_, _) = (take_u32(left)?, take_u32(left)?);
    let [width, height] = take(left)?;
    take_bytes(left, usize::from(width) * usize::from(height) * 4)?;
    let [_, kind] = take(left)?;
    Some(BlockKind::ALL.get(usize::from(kind))?.family())
}

impl Texture {
    /// Packs an image for each of `uses`, by `encode`. `None` for one whose sides are no
    /// multiples of four, which no device takes in blocks.
    pub fn new(image: &Image, uses: &[Option<MapKind>], encode: &mut Encoder<'_>) -> Option<Self> {
        let packing = Packing {
            family: Family::Bc,
            smaller: false,
            choose: &mut |kind, _, _, _| kind,
            encode,
        };
        Texture::packed(image, uses, packing)
    }

    /// As [`new`](Self::new), packed as `packing` says.
    pub fn packed(
        image: &Image,
        uses: &[Option<MapKind>],
        packing: Packing<'_, '_>,
    ) -> Option<Self> {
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
            let kind = BlockKind::of(used, packing.family);
            let same = runs.iter().position(|(of, run)| {
                *of == kind && run.len() >= levels.len() && run.ends_with(&levels)
            });
            let count = levels.len();
            let run = same.unwrap_or_else(|| {
                runs.push((kind, levels));
                runs.len() - 1
            });
            found.push((used, run, runs[run].1.len() - count));
        }
        // Packing takes most memory next, and the runs are all it needs.
        drop(whole);
        if packing.smaller {
            for (at, (_, levels)) in runs.iter_mut().enumerate() {
                let fits =
                    |level: Option<&Level>| level.is_some_and(|(w, h, _)| w % 4 == 0 && h % 4 == 0);
                let large = (levels.first()).is_some_and(|(w, h, _)| *w.max(h) > SMALLER_OVER);
                if !large || !fits(levels.get(1)) {
                    continue;
                }
                levels.remove(0);
                // Each use reads the copy after the one it read, where a device takes that
                // one first.
                for (_, _, first) in found.iter_mut().filter(|(_, run, _)| *run == at) {
                    if !fits(levels.get(*first)) {
                        *first -= 1;
                    }
                }
            }
        }
        for (at, (kind, levels)) in runs.iter_mut().enumerate() {
            // A device takes a copy first only where its sides are whole blocks.
            let side = kind.opaque().side();
            let fits = (found.iter().filter(|(_, run, _)| *run == at)).all(|(.., first)| {
                (levels.get(*first)).is_some_and(|(w, h, _)| w % side == 0 && h % side == 0)
            });
            if let Some((width, height, pixels)) = levels.first().filter(|_| fits) {
                let (across, down, filled) = filled(*width, *height, *kind, pixels);
                *kind = (packing.choose)(*kind, across, down, &filled);
            }
            for (width, height, pixels) in levels {
                let (across, down, filled) = filled(*width, *height, *kind, pixels);
                let blocks = (packing.encode)(*kind, across, down, &filled);
                *pixels = blocks;
            }
        }
        Some(Texture {
            size: [image.width(), image.height()],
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
            size: self.size,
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
        for side in self.size {
            out.extend(side.to_le_bytes());
        }
        out.extend([self.small.width() as u8, self.small.height() as u8]);
        out.extend(self.small.rgba());
        out.push(self.runs.len() as u8);
        for (kind, levels) in &self.runs {
            out.extend([kind.number(), levels.len() as u8]);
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
        let size = [take_u32(left)?, take_u32(left)?];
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
            let sound = (sizes.first()).is_some_and(|(w, h)| {
                *w > 0 && *h > 0 && w % kind.side() == 0 && h % kind.side() == 0
            }) && (sizes.windows(2))
                .all(|two| two[1] == (halves(two[0].0), halves(two[0].1)));
            if !sound {
                return None;
            }
            runs.push((kind, sizes));
        }
        let [count] = take(left)?;
        let mut uses = Vec::new();
        for _ in 0..count {
            let [used, run, first] = take(left)?.map(usize::from);
            let (kind, levels) = runs.get(run)?;
            let (width, height) = levels.get(first)?;
            if width % kind.side() != 0 || height % kind.side() != 0 {
                return None;
            }
            uses.push((*USES.get(used)?, run, first));
        }
        let mut read = Vec::new();
        for (kind, sizes) in runs {
            let levels: Option<Vec<Level>> = (sizes.into_iter())
                .map(|(width, height)| {
                    let blocks = kind.blocks(width, height);
                    let blocks = take_bytes(left, blocks.checked_mul(kind.block_bytes())?)?;
                    Some((width, height, blocks.to_vec()))
                })
                .collect();
            read.push((kind, levels?));
        }
        left.is_empty().then_some(Texture {
            size,
            small,
            runs: read,
            uses,
        })
    }
}

/// Pixels with their last column and row again until they fill whole blocks.
fn filled(width: u32, height: u32, kind: BlockKind, pixels: &[u8]) -> (u32, u32, Cow<'_, [u8]>) {
    let (side, each) = (kind.side(), kind.channels());
    let (across, down) = (width.next_multiple_of(side), height.next_multiple_of(side));
    if (across, down) == (width, height) {
        return (width, height, Cow::Borrowed(pixels));
    }
    let mut out = Vec::with_capacity(across as usize * down as usize * each);
    for y in 0..down {
        for x in 0..across {
            let at = (y.min(height - 1) * width + x.min(width - 1)) as usize * each;
            out.extend(&pixels[at..at + each]);
        }
    }
    (across, down, Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps a mark of what it was given in blocks of the right size.
    fn mark(kind: BlockKind, width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        assert_eq!(pixels.len(), (width * height) as usize * kind.channels());
        vec![pixels[0]; kind.blocks(width, height) * kind.block_bytes()]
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
    fn an_image_packed_smaller_keeps_its_size_and_its_kind_is_chosen() {
        let image = picture(1024, 512, false);
        let mut asked = Vec::new();
        let packing = Packing {
            family: Family::Bc,
            smaller: true,
            choose: &mut |kind, width, height, pixels| {
                assert_eq!(pixels.len(), (width * height) as usize * kind.channels());
                asked.push((kind, width, height));
                match kind {
                    BlockKind::Color => BlockKind::Opaque,
                    kind => kind,
                }
            },
            encode: &mut mark,
        };
        let uses = [None, Some(MapKind::Over), Some(MapKind::Grey)];
        let small = Texture::packed(&image, &uses, packing).unwrap();
        // The kind is asked of each run once, by its largest copy that is kept.
        assert_eq!(
            asked,
            [(BlockKind::Color, 512, 256), (BlockKind::One, 256, 128)]
        );
        let whole = small.whole().unwrap();
        assert_eq!((whole.size(), whole.held()), ([1024, 512], [512, 256]));
        assert_eq!(whole.kind, BlockKind::Opaque);
        assert_eq!(whole.levels[0].2.len(), 128 * 64 * 8);
        let over = small.map(MapKind::Over).unwrap();
        assert_eq!((over.levels[0].0, over.levels[0].1), (512, 256));
        assert_eq!(over.format(), BlockKind::Opaque.format());
        let grey = small.map(MapKind::Grey).unwrap();
        assert_eq!((grey.levels[0].0, grey.levels[0].1), (256, 128));
        assert_eq!(Texture::read(&small.write()), Some(small));

        // An icon is kept at its size, and so is one whose half no device takes.
        for (width, height) in [(256, 256), (1004, 1004)] {
            let packing = Packing {
                family: Family::Bc,
                smaller: true,
                choose: &mut |kind, _, _, _| kind,
                encode: &mut mark,
            };
            let kept = Texture::packed(&picture(width, height, false), &[None], packing);
            assert_eq!(kept.unwrap().whole().unwrap().held(), [width, height]);
        }
    }

    #[test]
    fn an_image_in_a_phones_blocks_reads_back_and_large_blocks_are_only_where_they_fit() {
        let packed = |width: u32, height: u32| {
            let packing = Packing {
                family: Family::Astc,
                smaller: false,
                choose: &mut |kind, _, _, _| if kind.is_color() { kind.opaque() } else { kind },
                encode: &mut mark,
            };
            Texture::packed(&picture(width, height, false), &USES, packing).unwrap()
        };
        let texture = packed(256, 128);
        let kept = texture.write();
        assert_eq!(family_of(&kept), Some(Family::Astc));
        assert_eq!(Texture::read(&kept), Some(texture.clone()));
        let whole = texture.whole().unwrap();
        assert_eq!(
            (whole.kind, whole.family()),
            (BlockKind::AstcOpaque, Family::Astc)
        );
        // Sixteen bytes for eight pixels by eight, down to the copy of one pixel.
        assert_eq!(whole.levels[0].2.len(), 32 * 16 * 16);
        assert_eq!(whole.levels.last().unwrap().2.len(), 16);
        let normal = texture.map(MapKind::Normal).unwrap();
        assert_eq!(normal.format(), wgpu::TextureFormat::EacRg11Unorm);
        let grey = texture.map(MapKind::Grey).unwrap();
        assert_eq!(grey.format(), wgpu::TextureFormat::EacR11Unorm);
        let odd = packed(132, 128);
        assert_eq!(odd.whole().unwrap().kind, BlockKind::AstcColor);
        assert_eq!(Texture::read(&odd.write()), Some(odd));
        let bc = Texture::new(&picture(64, 64, false), &[None], &mut mark).unwrap();
        assert_eq!(family_of(&bc.write()), Some(Family::Bc));
        assert_eq!(family_of(&kept[..12]), None);
    }

    #[test]
    fn an_image_no_device_takes_in_blocks_is_not_packed() {
        assert!(Texture::new(&picture(30, 64, false), &[None], &mut mark).is_none());
    }
}
