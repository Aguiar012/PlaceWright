//! Puts a game in the template: what goes where in an APK and in a bundle.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use placewright_native::files::{cannot_read, cannot_write};

use crate::icon::{Icon, Picture};
use crate::zip::{Template, Writer};
use crate::{bundle, check, chunks, signing, Game, SigningKey};

/// The asset that is the game's pack, where it is one piece. In several, each has its
/// number after this, from 1: `game.pwpack.1`, `game.pwpack.2`.
pub const PACK: &str = "game.pwpack";

/// The asset that says a pack is in several pieces: how many bytes each has, one to a
/// line, in order. It is there only then.
pub const PIECES: &str = "game.pwpack.pieces";

/// What a stored file starts on a multiple of. Android's devices have pages of 4 or of 16
/// KiB, and a library or a pack on a boundary of the larger is mapped as it lies on both.
const PAGE: u16 = 16 * 1024;

/// The limits a bundle is made to, in bytes.
#[derive(Clone, Copy)]
struct Limits {
    /// The app's own module, with the pack in it.
    module: u64,
    /// One asset pack.
    asset_pack: u64,
    /// All that is installed with the app.
    all: u64,
}

/// Google Play takes 500 MB for a module and 1.5 GB for an asset pack, and 4 GB for all
/// that is installed with the app. Each is kept under, for what Play adds; and above 200
/// MB Play asks a player on a phone network first, so nothing is lost by a module's being
/// no larger.
const PLAY: Limits = Limits {
    module: 200_000_000,
    asset_pack: 1_400_000_000,
    all: 3_950_000_000,
};

/// Writes the game as a signed APK at `out`. It is written beside it and takes its place
/// once whole, so one that fails leaves what was there. The pack is stored as it is and
/// starts on a page, so the player reads it where it lies.
pub fn write_apk(template: &Path, game: &Game, key: &SigningKey, out: &Path) -> Result<(), String> {
    let icon = check::check(game)?;
    let mut template = Template::open(template)?;
    whole(out, |file| {
        let mut zip = Writer::new(out, file);
        let manifest = template.need("apk/AndroidManifest.xml")?;
        let (manifest, icon_id) = chunks::manifest(&manifest, &game.app)?;
        zip.deflate("AndroidManifest.xml", &manifest)?;
        let table = template.need("apk/resources.arsc")?;
        let (table, pictures) = chunks::resources(&table, game.app.id, icon_id)?;
        // Android 11 and later refuse an app whose table is compressed or out of place.
        zip.store("resources.arsc", &table, 4)?;
        let mut pictures = Pictures::new(icon.as_ref(), pictures)?;
        for (folder, to) in [
            ("apk/res/", "res/"),
            ("dex/", ""),
            ("lib/", "lib/"),
            ("assets/", "assets/"),
            ("root/", ""),
        ] {
            for (name, record) in template.under(folder) {
                let name = format!("{to}{name}");
                if let Some(png) = pictures.take(&name) {
                    zip.store(&name, &png?, 4)?;
                    continue;
                }
                let entry = template.read(&record)?;
                match folder {
                    // A library is mapped from the APK, not unpacked.
                    "lib/" => zip.store(&name, &entry.bytes, PAGE)?,
                    "assets/" => zip.store(&name, &entry.bytes, 4)?,
                    _ if name.ends_with(".png") => zip.store(&name, &entry.bytes, 4)?,
                    _ => zip.keep(&name, &entry)?,
                }
            }
        }
        pictures.finish()?;
        for (name, bytes) in game.files {
            zip.store(&format!("assets/{name}"), bytes, 4)?;
        }
        let (mut pack, len) = open(game.pack)?;
        let name = format!("assets/{PACK}");
        zip.copy(&name, &mut pack, game.pack, len, PAGE)?;
        let (file, end) = zip.finish()?;
        signing::apk(file, &end, out, key)
    })
}

/// Writes the game as a signed bundle for Google Play at `out`, whole or not at all. A
/// pack that does not fit in the app's own module goes in asset packs that are installed
/// with the app, a piece in each.
pub fn write_aab(template: &Path, game: &Game, key: &SigningKey, out: &Path) -> Result<(), String> {
    aab(template, game, key, out, PLAY)
}

fn aab(
    template: &Path,
    game: &Game,
    key: &SigningKey,
    out: &Path,
    limits: Limits,
) -> Result<(), String> {
    let icon = check::check(game)?;
    let mut template = Template::open(template)?;
    let (mut pack, len) = open(game.pack)?;
    // What the app's own module holds but for the pack, as Play compresses it, or more.
    let own: u64 = ["aab/", "dex/", "lib/", "assets/", "root/"]
        .iter()
        .flat_map(|folder| template.under(folder))
        .map(|(_, record)| u64::from(record.packed))
        .chain(game.files.iter().map(|(_, bytes)| bytes.len() as u64))
        .sum();
    if own + len > limits.all {
        return Err(format!(
            "the game is {} MB. Google Play takes at most {} MB with the app",
            (own + len).div_ceil(1_000_000),
            limits.all / 1_000_000
        ));
    }
    let pieces = pieces(len, own, limits);
    whole(out, |file| {
        let mut zip = Writer::new(out, file);
        zip.deflate("BundleConfig.pb", &bundle::config())?;
        let manifest = template.need("aab/AndroidManifest.xml")?;
        let (manifest, icon_id) = bundle::manifest(&manifest, &game.app)?;
        zip.deflate("base/manifest/AndroidManifest.xml", &manifest)?;
        let table = template.need("aab/resources.pb")?;
        let (table, pictures) = bundle::resources(&table, game.app.id, icon_id)?;
        zip.deflate("base/resources.pb", &table)?;
        let libraries = template.under("lib/");
        let mut abis: Vec<String> = libraries
            .iter()
            .filter_map(|(name, _)| Some(name.split_once('/')?.0.to_owned()))
            .collect();
        abis.dedup();
        if !abis.is_empty() {
            zip.deflate("base/native.pb", &bundle::native(&abis)?)?;
        }
        let mut pictures = Pictures::new(icon.as_ref(), pictures)?;
        for (folder, to) in [
            ("aab/res/", "res/"),
            ("dex/", "dex/"),
            ("lib/", "lib/"),
            ("assets/", "assets/"),
            ("root/", "root/"),
        ] {
            for (name, record) in template.under(folder) {
                let name = format!("{to}{name}");
                let path = format!("base/{name}");
                match pictures.take(&name) {
                    Some(png) => zip.store(&path, &png?, 1)?,
                    None => zip.keep(&path, &template.read(&record)?)?,
                }
            }
        }
        pictures.finish()?;
        for (name, bytes) in game.files {
            zip.deflate(&format!("base/assets/{name}"), bytes)?;
        }
        if let Some(pieces) = &pieces {
            let lines: String = pieces.iter().map(|len| format!("{len}\n")).collect();
            zip.deflate(&format!("base/assets/{PIECES}"), lines.as_bytes())?;
            for (n, len) in (1..).zip(pieces) {
                let module = format!("game_pack_{n}");
                let manifest = bundle::asset_pack(game.app.id, &module);
                zip.deflate(&format!("{module}/manifest/AndroidManifest.xml"), &manifest)?;
                let name = format!("{module}/assets/{PACK}.{n}");
                zip.copy(&name, &mut pack, game.pack, *len, 1)?;
            }
        } else {
            let name = format!("base/assets/{PACK}");
            zip.copy(&name, &mut pack, game.pack, len, 1)?;
        }
        signing::jar(&mut zip, key)?;
        let (mut file, end) = zip.finish()?;
        let rest = [&end.central[..], &end.record(end.entries)?].concat();
        std::io::Write::write_all(&mut file, &rest).map_err(|error| cannot_write(out, &error))
    })
}

/// How long each piece of a pack of `len` bytes is, where the app's own module, which
/// holds `own` besides, has no room for it.
fn pieces(len: u64, own: u64, limits: Limits) -> Option<Vec<u64>> {
    if own + len <= limits.module {
        return None;
    }
    let most = limits.asset_pack;
    let pieces = (0..len).step_by(most as usize);
    Some(pieces.map(|at| most.min(len - at)).collect())
}

/// Opens a pack; gives its length too.
fn open(pack: &Path) -> Result<(File, u64), String> {
    let wrong = |error| cannot_read(pack, &error);
    let file = File::open(pack).map_err(wrong)?;
    let len = file.metadata().map_err(wrong)?.len();
    Ok((file, len))
}

/// Has `fill` write a file beside `out`, and puts it in its place once whole.
fn whole(out: &Path, fill: impl FnOnce(File) -> Result<(), String>) -> Result<(), String> {
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    // It is read again to be signed.
    let made = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&part)
        .map_err(|error| cannot_write(out, &error))
        .and_then(fill)
        .and_then(|()| std::fs::rename(&part, out).map_err(|error| cannot_write(out, &error)));
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

/// The template's pictures of the icon, which the game's take the place of. They stay for a
/// game with none.
struct Pictures<'a> {
    icon: Option<&'a Icon>,
    left: HashMap<String, Picture>,
}

impl Pictures<'_> {
    fn new(icon: Option<&Icon>, found: Vec<Picture>) -> Result<Pictures<'_>, String> {
        if !found.iter().any(|picture| picture.layer) {
            return Err(format!(
                "the template has no picture named `{}` for the icon",
                crate::icon::LAYER
            ));
        }
        if let Some(other) = found.iter().find(|p| !p.path.ends_with(".png")) {
            return Err(format!("the template's icon `{}` is not a PNG", other.path));
        }
        let left = found.into_iter().map(|p| (p.path.clone(), p)).collect();
        Ok(Pictures { icon, left })
    }

    /// The game's picture for a path, if it is one of the icon's.
    fn take(&mut self, path: &str) -> Option<Result<Vec<u8>, String>> {
        let picture = self.left.remove(path)?;
        Some(self.icon?.draw(&picture))
    }

    fn finish(self) -> Result<(), String> {
        match self.left.into_keys().min() {
            Some(path) => Err(format!(
                "the template has no `{path}`, which its icon names"
            )),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
