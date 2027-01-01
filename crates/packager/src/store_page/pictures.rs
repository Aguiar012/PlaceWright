//! The pictures of a game's page in a store: its icon, its banner and its screenshots. Each is
//! a file, made here or given by the developer, in the sizes and formats that Google Play takes.
//!
//! <https://support.google.com/googleplay/android-developer/answer/9866151>

use std::path::{Path, PathBuf};

use placewright_assets::disk;
use placewright_pack::image::{decode, encode_opaque_png, encode_png, size, Rgba};
use placewright_pack::FileType;
use placewright_text::{Align, Face, Fonts, Request, FONT_FILES};

const ICON: u32 = 512;
const BANNER: [u32; 2] = [1024, 500];

/// How many screenshots Google takes, and how many it wants before it recommends a game.
pub const FEWEST: usize = 2;
pub const MOST: usize = 8;
pub const GOOD: usize = 4;

const LEAST_SIDE: u32 = 320;
const MOST_SIDE: u32 = 3840;
/// The longer side of a screenshot is at most this part of the shorter.
const MOST_RATIO: f32 = 2.3;
const LARGEST_ICON: usize = 1024 * 1024;
const LARGEST_SHOT: usize = 8 * 1024 * 1024;

/// A picture that a page has one of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Icon,
    /// Google calls it the feature graphic.
    Banner,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Kind::Icon => "icon",
            Kind::Banner => "banner",
        }
    }

    fn size(self) -> [u32; 2] {
        match self {
            Kind::Icon => [ICON, ICON],
            Kind::Banner => BANNER,
        }
    }

    fn file(self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.png", self.words()))
    }
}

/// The file of a picture, if it is there.
pub fn find(folder: &Path, kind: Kind) -> Option<PathBuf> {
    Some(kind.file(folder)).filter(|file| file.is_file())
}

/// The screenshots, in the order they are shown.
pub fn screenshots(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = entries
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let (stem, kind) = name.strip_prefix("screenshot-")?.rsplit_once('.')?;
            let number: u32 = stem.parse().ok()?;
            matches!(kind, "png" | "jpg" | "jpeg").then(|| (number, entry.path()))
        })
        .collect();
    all.sort();
    all.into_iter().map(|(_, path)| path).collect()
}

/// What Google would not take of the pictures, or still needs, each as a sentence.
pub fn wrongs(folder: &Path) -> Vec<String> {
    let mut wrongs = Vec::new();
    for kind in [Kind::Icon, Kind::Banner] {
        match find(folder, kind) {
            None => wrongs.push(format!("There is no {}.", kind.words())),
            Some(path) => wrongs.extend(wrong_with(&path, Some(kind))),
        }
    }
    let shots = screenshots(folder);
    if shots.len() < FEWEST || shots.len() > MOST {
        wrongs.push(format!(
            "There are {} screenshots, and Google Play takes from {FEWEST} to {MOST}.",
            shots.len()
        ));
    }
    wrongs.extend(shots.iter().filter_map(|path| wrong_with(path, None)));
    wrongs
}

/// What is wrong with a picture's file, by its first bytes: one of a kind, or a screenshot.
fn wrong_with(path: &Path, kind: Option<Kind>) -> Option<String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let Ok(bytes) = std::fs::read(path) else {
        return Some(format!("{name} cannot be read."));
    };
    let Some((width, height)) = size(&bytes) else {
        return Some(format!("{name} is no PNG and no JPEG picture."));
    };
    let has_alpha = FileType::of(&bytes) == FileType::Png && matches!(bytes.get(25), Some(4 | 6));
    let is_right = match kind {
        Some(kind) => [width, height] == kind.size(),
        None => is_shot(width, height),
    };
    let largest = match kind {
        Some(Kind::Icon) => LARGEST_ICON,
        _ => LARGEST_SHOT,
    };
    if is_right && bytes.len() <= largest && (!has_alpha || kind == Some(Kind::Icon)) {
        return None;
    }
    Some(format!(
        "{name} is not as Google Play takes it. Give it again from here, which puts it right."
    ))
}

fn is_shot(width: u32, height: u32) -> bool {
    let (least, most) = (width.min(height), width.max(height));
    least >= LEAST_SIDE && most <= MOST_SIDE && most as f32 <= least as f32 * MOST_RATIO
}

/// Reads a picture that the developer chose.
fn read(path: &Path) -> Result<Rgba, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let bytes = std::fs::read(path).map_err(|error| format!("{name} cannot be read: {error}."))?;
    decode(&bytes).map_err(|_| format!("{name} is no PNG and no JPEG picture."))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    disk::make_folder(path.parent().unwrap_or(Path::new("")))?;
    disk::write(path.to_owned(), bytes)
}

/// Makes the developer's own picture the icon or the banner: cut to its shape and brought to
/// its size. What to know of it, if the picture is smaller than it should be.
pub fn give(folder: &Path, kind: Kind, from: &Path) -> Result<Option<String>, String> {
    let image = read(from)?;
    let [width, height] = kind.size();
    let small = image.width < width || image.height < height;
    save(folder, kind, &covering(&image, [width, height]))?;
    Ok(small.then(|| {
        format!(
            "The picture is {} by {} pixels, so it was made larger and may look blurred. One of \
             {width} by {height} is best.",
            image.width, image.height
        )
    }))
}

fn save(folder: &Path, kind: Kind, image: &Rgba) -> Result<(), String> {
    let bytes = match kind {
        Kind::Icon => encode_png(image.width, image.height, &image.rgba)?,
        Kind::Banner => encode_opaque_png(image.width, image.height, &image.rgba)?,
    };
    write(&kind.file(folder), &bytes)
}

/// Makes the icon: the game's own, or without one the first letters of its name.
pub fn make_icon(folder: &Path, game_icon: Option<&Path>, title: &str) -> Result<(), String> {
    if let Some(from) = game_icon {
        give(folder, Kind::Icon, from)?;
        return Ok(());
    }
    let mut image = plain([ICON, ICON], colour_of(title));
    let words = title.split_whitespace();
    let letters: String = words
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect();
    words_on(
        &mut image,
        &letters.to_uppercase(),
        [60, 60, 392, 392],
        300.0,
    )?;
    save(folder, Kind::Icon, &image)
}

/// A picture of the game's world alone, for the banner to be made over.
const VIEW: &str = "view.png";

/// Keeps a picture of the game's world, with nothing else on it.
pub(super) fn keep_view(folder: &Path, from: &Path) -> Result<(), String> {
    let image = covering(&read(from)?, [1280, 720]);
    let bytes = encode_opaque_png(image.width, image.height, &image.rgba)?;
    write(&folder.join(VIEW), &bytes)
}

/// What a banner is best made over: the game's world, or the first screenshot, or a colour.
pub fn best_behind(folder: &Path, title: &str) -> Behind {
    let view = Some(folder.join(VIEW)).filter(|view| view.is_file());
    match view.or_else(|| screenshots(folder).into_iter().next()) {
        Some(picture) => Behind::Picture(picture),
        None => Behind::Colour(colour_of(title)),
    }
}

/// What is behind the name on a banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Behind {
    /// A picture, as one of the screenshots.
    Picture(PathBuf),
    Colour([u8; 3]),
}

/// Makes the banner: the game's name over a picture or a colour.
pub fn make_banner(folder: &Path, title: &str, behind: &Behind) -> Result<(), String> {
    let [width, height] = BANNER;
    let mut image = match behind {
        Behind::Colour(colour) => plain(BANNER, *colour),
        Behind::Picture(path) => {
            let mut image = covering(&read(path)?, BANNER);
            // Darker in the middle, where the name is, so that it is read over anything.
            for (at, pixel) in image.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let y = (at as u32 / width) as f32 / height as f32;
                let keeps = 0.45 + 0.9 * (y - 0.5).abs();
                for channel in &mut pixel[..3] {
                    *channel = (f32::from(*channel) * keeps) as u8;
                }
            }
            image
        }
    };
    // Google may cut off the edges, and lay a button over the middle of a page with a video.
    words_on(&mut image, title, [112, 90, 800, 320], 128.0)?;
    save(folder, Kind::Banner, &image)
}

/// A colour of a game's own, of its name: never near black, white or grey, which are lost on
/// the store's page.
pub fn colour_of(title: &str) -> [u8; 3] {
    const COLOURS: [[u8; 3]; 8] = [
        [36, 99, 201],
        [198, 64, 52],
        [32, 132, 92],
        [126, 66, 186],
        [204, 98, 24],
        [14, 124, 148],
        [184, 48, 116],
        [84, 104, 36],
    ];
    let sum: usize = title.bytes().map(usize::from).sum();
    COLOURS[sum % COLOURS.len()]
}

/// A picture of one colour, a little lighter at the top.
fn plain([width, height]: [u32; 2], colour: [u8; 3]) -> Rgba {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let by = 1.2 - 0.45 * y as f32 / height as f32;
        let [r, g, b] = colour.map(|channel| (f32::from(channel) * by).min(255.0) as u8);
        for _ in 0..width {
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    Rgba {
        width,
        height,
        rgba,
    }
}

/// Writes words in the middle of a box, as large as they fit, white over a soft shadow.
fn words_on(
    image: &mut Rgba,
    words: &str,
    [x, y, w, h]: [u32; 4],
    most: f32,
) -> Result<(), String> {
    let mut fonts = Fonts::new();
    let mut face = Face::from_name("Montserrat");
    face.weight = 800;
    let request = Request {
        bounds: Some([w as f32, h as f32]),
        wrapped: true,
        scaled: Some((16.0, most)),
        x_align: Align::Centre,
        y_align: Align::Centre,
        ..Request::new(words, &face, most)
    };
    let layout = loop {
        let layout = fonts.layout(&request);
        let wanted = fonts.take_wanted();
        if wanted.is_empty() {
            break layout;
        }
        for id in wanted {
            let at = FONT_FILES.iter().position(|file| file.id == &*id);
            match at.map(|at| placewright_assets::content::FONTS[at]) {
                Some(bytes) => fonts.supply(&id, bytes.into())?,
                None => fonts.refuse(&id),
            }
        }
    };
    let deep = layout.text_size / 18.0;
    for (blur, down, colour) in [(deep, deep * 0.6, [0u8; 3]), (0.0, 0.0, [255; 3])] {
        for glyph in &layout.glyphs {
            let drawn = fonts.raster(&glyph.key.blurred(blur));
            let left = x as i32 + glyph.x as i32 + drawn.left;
            let top = y as i32 + (glyph.y + down) as i32 + drawn.top;
            for (at, covers) in drawn.coverage.iter().enumerate() {
                let to_x = left + (at as u32 % drawn.width) as i32;
                let to_y = top + (at as u32 / drawn.width) as i32;
                let is_in = |at: i32, side: u32| (0..side as i32).contains(&at);
                if !is_in(to_x, image.width) || !is_in(to_y, image.height) {
                    continue;
                }
                let at = (to_y as u32 * image.width + to_x as u32) as usize * 4;
                let covers = u32::from(*covers);
                for (channel, ink) in image.rgba[at..at + 3].iter_mut().zip(colour) {
                    let mixed = u32::from(*channel) * (255 - covers) + u32::from(ink) * covers;
                    *channel = (mixed / 255) as u8;
                }
            }
        }
    }
    Ok(())
}

/// Adds a screenshot after the others, brought to a size that Google takes.
pub fn add_screenshot(folder: &Path, from: &Path) -> Result<(), String> {
    let there = screenshots(folder);
    if there.len() >= MOST {
        return Err(format!("There are {MOST} screenshots, which is the most."));
    }
    let image = read(from)?;
    let (least, most) = (
        image.width.min(image.height) as f32,
        image.width.max(image.height) as f32,
    );
    if most > least * MOST_RATIO {
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!(
            "{name} is {} by {} pixels, which is too long and narrow. A wide screenshot of a \
             phone is best.",
            image.width, image.height
        ));
    }
    let by = (MOST_SIDE as f32 / most)
        .min(1.0)
        .max(LEAST_SIDE as f32 / least);
    let mut to = [image.width, image.height].map(|side| (side as f32 * by).round() as u32);
    let bytes = loop {
        let image = covering(&image, to);
        let bytes = encode_opaque_png(image.width, image.height, &image.rgba)?;
        if bytes.len() <= LARGEST_SHOT {
            break bytes;
        }
        to = to.map(|side| side * 4 / 5);
    };
    renumber(folder)?;
    let name = format!("screenshot-{}.png", there.len() + 1);
    write(&folder.join(name), &bytes)
}

/// Takes a screenshot away, and gives the others their numbers anew.
pub fn remove_screenshot(folder: &Path, at: usize) -> Result<(), String> {
    if let Some(path) = screenshots(folder).get(at) {
        std::fs::remove_file(path)
            .map_err(|error| format!("{} cannot be deleted: {error}.", path.display()))?;
    }
    renumber(folder)
}

/// Numbers the screenshots from 1, in the order they are in.
fn renumber(folder: &Path) -> Result<(), String> {
    let all = screenshots(folder);
    let name = |at: usize, path: &Path, more: &str| {
        let kind = path.extension().unwrap_or_default().to_string_lossy();
        folder.join(format!("screenshot-{}{more}.{kind}", at + 1))
    };
    let all: Vec<_> = all.iter().enumerate().collect();
    if all.iter().all(|(at, path)| name(*at, path, "") == **path) {
        return Ok(());
    }
    // By other names first, as one's new name may be another's old one.
    let rename = |from: &Path, to: &Path| {
        std::fs::rename(from, to)
            .map_err(|error| format!("{} cannot be renamed: {error}.", from.display()))
    };
    for (at, path) in &all {
        rename(path, &name(*at, path, "-new"))?;
    }
    for (at, path) in &all {
        rename(&name(*at, path, "-new"), &name(*at, path, ""))?;
    }
    Ok(())
}

/// The middle of a picture, cut to the shape of this size and brought to it.
fn covering(image: &Rgba, [width, height]: [u32; 2]) -> Rgba {
    let (from_w, from_h) = (image.width as f32, image.height as f32);
    let by = (from_w / width as f32).min(from_h / height as f32);
    let (cut_x, cut_y) = (
        (from_w - width as f32 * by) / 2.0,
        (from_h - height as f32 * by) / 2.0,
    );
    let columns = parts(width, cut_x, by, image.width);
    let rows = parts(height, cut_y, by, image.height);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in &rows {
        for column in &columns {
            let mut sum = [0.0f32; 4];
            for (y, tall) in row {
                for (x, wide) in column {
                    let at = (y * image.width as usize + x) * 4;
                    let pixel = &image.rgba[at..at + 4];
                    let part = tall * wide * f32::from(pixel[3]);
                    for (sum, channel) in sum.iter_mut().zip(&pixel[..3]) {
                        *sum += part * f32::from(*channel);
                    }
                    sum[3] += part;
                }
            }
            let [r, g, b] = [0, 1, 2].map(|at| match sum[3] > 0.0 {
                true => (sum[at] / sum[3]).round() as u8,
                false => 0,
            });
            rgba.extend_from_slice(&[r, g, b, sum[3].round() as u8]);
        }
    }
    Rgba {
        width,
        height,
        rgba,
    }
}

/// What of a side each pixel of a new one is made of, and how much of it: those it covers, or
/// where it is enlarged the two it lies between.
fn parts(count: u32, from: f32, by: f32, side: u32) -> Vec<Vec<(usize, f32)>> {
    let last = side as usize - 1;
    (0..count)
        .map(|at| {
            if by <= 1.0 {
                let middle = (from + (at as f32 + 0.5) * by - 0.5).max(0.0);
                let (one, past) = (middle as usize, middle.fract());
                return vec![(one.min(last), 1.0 - past), ((one + 1).min(last), past)];
            }
            let (start, end) = (from + at as f32 * by, from + (at + 1) as f32 * by);
            let all = start as usize..=(end.ceil() as usize - 1).min(last);
            let covers = |one: usize| {
                let covered = end.min(one as f32 + 1.0) - start.max(one as f32);
                (one, covered.max(0.0) / by)
            };
            all.map(covers).collect()
        })
        .collect()
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
