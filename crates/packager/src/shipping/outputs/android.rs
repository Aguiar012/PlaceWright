//! The outputs for Android: an APK to install directly and a bundle (AAB) for Google Play,
//! of the single-player game and of the client, made from the player's template by
//! `placewright-apk`. Each takes the place of an earlier build's once it is whole.

use std::path::{Path, PathBuf};

use placewright_apk::{fits, read_bundle, write_aab, write_apk, App, Game, SigningKey};
use placewright_assets::disk;
use placewright_pack::Pack;
use placewright_payments::google_play::upload::Parcel;

use super::{Runtimes, Teller, Written, ANDROID, JOIN_FILE, NOTICES, PLAYER, STANDALONE_FOLDER};
use crate::build::Built;
use crate::project::{Outputs, Project};

/// The form of an output: what its file's name ends with, what it is for, and what makes it.
type Form = (
    &'static str,
    &'static str,
    fn(&Path, &Game, &SigningKey, &Path) -> Result<(), String>,
);

const FORMS: [Form; 2] = [
    ("apk", "to install directly", write_apk),
    ("aab", "to upload to Google Play", write_aab),
];

/// The bundles for Google Play that a build into `out` makes: of the single-player game and of
/// the client.
pub fn bundles(project: &Project, out: &Path) -> [PathBuf; 2] {
    [STANDALONE_FOLDER, CLIENT].map(|name| {
        let file = format!("{}-{name}.aab", project.file_name());
        out.join(ANDROID).join(file)
    })
}

/// A bundle as it is sent to Google Play: what it says of itself, and the symbols of its
/// library if they are there.
pub fn parcel(bundle: &Path, runtimes: &Runtimes) -> Result<Parcel, String> {
    let info = read_bundle(bundle)?;
    Ok(Parcel {
        app: info.id,
        number: info.version_code,
        version: info.version_name,
        file: bundle.to_owned(),
        symbols: runtimes.symbols().into_iter().find(|zip| fits(zip, bundle)),
    })
}

/// What ends the name of a release's zip of symbols, which is beside the release's folder or is
/// put in it. `scripts/android-build.sh` leaves those of a checkout under the plain name.
const SYMBOLS: &str = "symbols.zip";

impl Runtimes {
    /// The zips that may hold the symbols of the Android player: with its template, beside the
    /// runtimes, beside the folder they are in, and in a checkout's `android` folder.
    fn symbols(&self) -> Vec<PathBuf> {
        let folder = std::path::absolute(&self.folder).unwrap_or_else(|_| self.folder.clone());
        let mut places = vec![folder.join(ANDROID)];
        for above in folder.ancestors().skip(1).take(2) {
            places.extend([above.to_owned(), above.join(ANDROID)]);
        }
        let mut found = Vec::new();
        for place in places {
            let files = std::fs::read_dir(place).into_iter().flatten().flatten();
            let named = files.filter(|file| file.file_name().to_string_lossy().ends_with(SYMBOLS));
            found.extend(named.map(|file| file.path()));
        }
        found
    }
}

/// What ends the names of the client's files.
const CLIENT: &str = "client";

/// How many files the outputs asked for have for Android.
pub(super) fn files(outputs: &Outputs) -> usize {
    let (alone, client) = outputs.for_android();
    FORMS.len() * (usize::from(alone) + usize::from(client))
}

/// Writes those the project asks for, if the runtimes have the template. `join` is the
/// client's file of where to join.
pub(super) fn write(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    join: &str,
    out: &Path,
    written: &mut Written,
    say: &mut Teller<'_>,
) -> Result<(), String> {
    let (alone, client) = project.outputs.for_android();
    let android = &project.android;
    let packs = (built.android.as_ref()).map_or((&built.game, &built.client), |made| {
        (&made.game, &made.client)
    });
    let asked = [
        (
            alone,
            "the single-player game",
            STANDALONE_FOLDER,
            &android.standalone_id,
            packs.0,
            None,
        ),
        (
            client,
            "the client",
            CLIENT,
            &android.client_id,
            packs.1,
            Some(join),
        ),
    ];
    let asked: Vec<_> = asked.into_iter().filter(|(asked, ..)| *asked).collect();
    let template = runtimes.android();
    if !template.is_file() {
        written.skipped.extend(asked.iter().map(|(_, what, ..)| {
            let folder = runtimes.folder.join(ANDROID);
            format!(
                "{what}: there is no {PLAYER} runtime for {ANDROID} in `{}`",
                folder.display()
            )
        }));
        return Ok(());
    }
    if asked.is_empty() {
        return Ok(());
    }
    let key = signing_key(project, written, say)?;
    let folder = out.join(ANDROID);
    disk::make_folder(&folder)?;
    let notices = runtimes.folder.join(NOTICES);
    let notices = match notices.is_file() {
        true => Some(disk::read(&notices)?),
        false => None,
    };
    let build = &built.game.index.build;
    let mut made = Vec::new();
    for (_, what, name, id, pack, join) in asked {
        let name = format!("{}-{name}", project.file_name());
        let files = [
            (NOTICES, notices.as_deref()),
            (JOIN_FILE, join.map(str::as_bytes)),
        ];
        let files: Vec<_> = files
            .into_iter()
            .filter_map(|(name, bytes)| Some((name, bytes?)))
            .collect();
        let path = folder.join(format!("{name}.pwpack.part"));
        let pack = PackFile::write(pack, &path)?;
        // The project's check has seen that there is one.
        let id = id.as_deref().unwrap_or_default();
        let game = Game {
            app: App {
                id,
                label: &project.title_of_app(id),
                version_code: android.build,
                version_name: project.version(),
                icon: built.whole_icon.as_deref(),
            },
            pack: pack.0,
            files: &files,
        };
        for (ending, purpose, write) in FORMS {
            let file = format!("{name}.{ending}");
            say.say(&format!("making {file}"), 0.0);
            let path = folder.join(&file);
            write(&template, &game, &key, &path)
                .map_err(|why| format!("cannot make {file}: {why}"))?;
            say.say(&format!("made {file}"), 1.0);
            say.made += 1;
            let what = format!("{what} for Android, {purpose}, build {build}");
            written.made.push((path, what));
            made.push(file);
        }
    }
    clear(&folder, &made)
}

/// A pack as one file, there while the outputs are made of it.
struct PackFile<'a>(&'a Path);

impl PackFile<'_> {
    fn write<'a>(pack: &Pack, path: &'a Path) -> Result<PackFile<'a>, String> {
        let file = PackFile(path);
        placewright_assets::write_bundle(pack, path)?;
        Ok(file)
    }
}

impl Drop for PackFile<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

/// The key that signs the game, made now if this is its first build for Android.
fn signing_key(
    project: &Project,
    written: &mut Written,
    say: &mut Teller<'_>,
) -> Result<SigningKey, String> {
    say.say("reading the key that signs the game for Android", 0.0);
    project.check_android_key()?;
    let folder = project.android_key_folder();
    let (key, made) = SigningKey::load_or_make(&folder, &project.name)?;
    if made {
        let prints = key.fingerprints();
        let what = format!(
            "the key that signs the game for Android, made now and used by every later build. \
             Back this folder up: without it, no copy installed from the APK can ever be updated. \
             Keep it private: whoever has it can sign an update as you. Its fingerprints, for \
             Google: SHA-1 {}, SHA-256 {}. With key-sha256 = \"{}\" in [android], no build ever \
             signs with another",
            prints.sha1, prints.sha256, prints.sha256
        );
        written.made.push((folder, what));
    }
    Ok(key)
}

/// Takes out of the folder what an earlier build left in it and this one did not make.
fn clear(folder: &Path, made: &[String]) -> Result<(), String> {
    let failed = |error| disk::cannot_read(folder, &error);
    for file in std::fs::read_dir(folder).map_err(failed)? {
        let path = file.map_err(failed)?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let ending = path.extension().unwrap_or_default();
        let is_ours = FORMS.iter().any(|(ours, ..)| ending == *ours) || ending == "part";
        if is_ours && !made.iter().any(|made| *made == name) {
            std::fs::remove_file(&path)
                .map_err(|error| format!("cannot remove `{}`: {error}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_are_looked_for_where_a_release_and_a_checkout_have_them() {
        let root = std::env::temp_dir().join(format!("placewright-symbols-{}", std::process::id()));
        let runtimes = Runtimes {
            folder: root.join("dist/PlaceWright-1/runtimes"),
        };
        let zips = [
            "dist/PlaceWright-1/runtimes/android/symbols.zip",
            "dist/PlaceWright-1/PlaceWright-1-android-symbols.zip",
            "dist/PlaceWright-1-android-symbols.zip",
            "dist/android/symbols.zip",
        ];
        for zip in zips {
            let zip = root.join(zip);
            std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
            std::fs::write(&zip, "").unwrap();
            std::fs::write(zip.with_file_name("other.zip"), "").unwrap();
        }
        assert_eq!(runtimes.symbols(), zips.map(|zip| root.join(zip)));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(runtimes.symbols().is_empty());
    }
}
