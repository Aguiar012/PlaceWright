//! The outputs for Android, with the small template of `crates/apk`: what is in each, the
//! key that signs them, what is refused, and that no secret is in any output of a project
//! built for every platform.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::common;
use crate::outputs::{runtimes, ALL};
use crate::purchases::{files, secret, selling, FULL, SECRET};

use placewright_apk::{SigningKey, CERTIFICATE_FILE, PRIVATE_FILE};
use placewright_pack::ids::Form;
use placewright_pack::image::{decode_png, encode_png, Effort};
use placewright_pack::{Kind, Stored};
use placewright_packager::build::ForAndroid;
use placewright_packager::outputs::{self, Runtimes, Written};
use placewright_packager::project::{self, Android};
use placewright_packager::{inspect, purchases, Built, Project};

const EVERYTHING: &str = "standalone = true\nclient = true\nserver = true\nbrowser = true\n\
     standalone-android = true\nclient-android = true\n\
     coordinator = \"https://play.example.com:50000\"\n\n\
     [android]\nstandalone-app-id = \"com.studio.mygame\"\n\
     client-app-id = \"com.studio.mygame.online\"\nbuild-number = 7";

/// Puts the template in a runtimes folder.
fn with_template(runtimes: Runtimes) -> Runtimes {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apk/tests/fixtures/template.zip");
    let folder = runtimes.folder.join(outputs::ANDROID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(from, folder.join(outputs::ANDROID_PLAYER)).unwrap();
    runtimes
}

/// Keeps a short key for the project, as a long one takes seconds to make.
fn give_key(project: &Project) -> SigningKey {
    let key = SigningKey::generate(&project.name, 2048).unwrap();
    std::fs::create_dir_all(project.android_key_folder()).unwrap();
    std::fs::write(project.android_key_folder().join(PRIVATE_FILE), key.pem()).unwrap();
    key
}

/// What is in a zip, by name.
fn unzip(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let zip = std::fs::read(path).unwrap();
    let short = |at: usize| usize::from(u16::from_le_bytes([zip[at], zip[at + 1]]));
    let long = |at: usize| short(at) | short(at + 2) << 16;
    let end = zip.windows(4).rposition(|at| at == b"PK\x05\x06").unwrap();
    let mut at = long(end + 16);
    let mut all = BTreeMap::new();
    for _ in 0..short(end + 10) {
        let (name, packed, from) = (short(at + 28), long(at + 20), long(at + 42));
        let from = from + 30 + short(from + 26) + short(from + 28);
        let mut bytes = zip[from..from + packed].to_vec();
        if short(at + 10) != 0 {
            bytes = miniz_oxide::inflate::decompress_to_vec(&bytes).unwrap();
        }
        let text = String::from_utf8(zip[at + 46..at + 46 + name].to_vec()).unwrap();
        assert!(all.insert(text, bytes).is_none());
        at += 46 + name + short(at + 30) + short(at + 32);
    }
    all
}

fn has(bytes: &[u8], part: &[u8]) -> bool {
    let mut starts = bytes.split(|byte| *byte == part[0]).scan(0, |at, run| {
        *at += run.len() + 1;
        Some(*at - 1)
    });
    starts.any(|at| bytes[at..].starts_with(part))
}

/// Whether a manifest has a text, in either way of writing one.
fn holds(manifest: &[u8], text: &str) -> bool {
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    has(manifest, text.as_bytes()) || has(manifest, &wide)
}

fn write(project: &Project, built: &Built, runtimes: &Runtimes) -> Result<Written, String> {
    outputs::write(project, built, runtimes, &project.out_folder())
}

#[test]
fn a_game_for_every_platform_has_an_apk_and_a_bundle_of_each_and_no_secret() {
    let dir = common::folder("android", "every");
    let mut project = selling(&dir, EVERYTHING, FULL);
    project.icon = Some(PathBuf::from("icon.png"));
    // Larger than any other output has it.
    let icon = encode_png(512, 512, &[200, 30, 10, 255].repeat(512 * 512)).unwrap();
    std::fs::write(dir.join("icon.png"), &icon).unwrap();
    project.purchases.take_secrets(secret);
    let key = give_key(&project);
    let mut built = common::bake(&project);
    assert!(built.whole_icon.as_ref() == Some(&icon));
    // The Windows program made up here cannot take one.
    built.icon = None;
    // Packs of their own, with an image in a phone's blocks.
    let image = (built.client.index.assets.iter())
        .find(|(_, asset)| asset.kind == Kind::Image)
        .map(|(id, _)| Form::Drawn.of(id));
    let blocks = Stored::new(&[7; 40], Kind::Texture, Effort::Quick);
    let textures = [(image.unwrap(), Some(blocks))].into();
    let android = ForAndroid {
        game: built.game.with_textures(&textures),
        client: built.client.with_textures(&textures),
    };
    assert!(android.game != built.game && android.client != built.client);
    built.android = Some(android);
    let android = built.android.as_ref().unwrap();
    let runtimes = with_template(runtimes(&dir, &ALL, true));
    let out = project.out_folder();
    let mut told = Vec::new();
    let written = outputs::write_with(&project, &built, &runtimes, &out, &mut |writing| {
        told.push((writing.what.to_owned(), writing.done));
    })
    .unwrap();
    assert!(
        written
            .skipped
            .iter()
            .all(|why| why.starts_with("purchases: ")),
        "{:?}",
        written.skipped
    );

    for (name, id, other, pack) in [
        (
            "Test-single-player",
            "com.studio.mygame",
            "online",
            &android.game,
        ),
        (
            "Test-client",
            "com.studio.mygame.online",
            "no other",
            &android.client,
        ),
    ] {
        let join =
            (name == "Test-client").then(|| std::fs::read(out.join("client/join.toml")).unwrap());
        for (ending, assets, manifest) in [
            ("apk", "assets/", "AndroidManifest.xml"),
            ("aab", "base/assets/", "base/manifest/AndroidManifest.xml"),
        ] {
            let file = out.join("android").join(format!("{name}.{ending}"));
            assert!(written.made.iter().any(|(path, _)| *path == file));
            let held = unzip(&file);
            let asset = |name: &str| held.get(&format!("{assets}{name}"));
            assert!(asset("game.pwpack").unwrap() == pack.bundle().as_slice());
            assert_eq!(asset("join.toml"), join.as_ref());
            assert_eq!(asset(outputs::NOTICES).unwrap(), b"Licences");
            let label = match name {
                "Test-client" => "Test Online",
                _ => "Test",
            };
            for text in [id, label, "1.0"] {
                assert!(holds(&held[manifest], text), "{text} in {name}.{ending}");
            }
            assert!(!holds(&held[manifest], other));
            let layer = held
                .iter()
                .find(|(name, _)| name.ends_with("icon_foreground.png"));
            let layer = decode_png(layer.unwrap().1).unwrap();
            assert_eq!(layer.rgba[..4], [200, 30, 10, 255]);
        }
    }
    // Each bundle says which app it is of. This template's library came with no symbols.
    let [alone, client] = outputs::bundles(&project, &out);
    for (file, app) in [
        (&alone, "com.studio.mygame"),
        (&client, "com.studio.mygame.online"),
    ] {
        let parcel = outputs::parcel(file, &runtimes).unwrap();
        assert_eq!((parcel.app.as_str(), parcel.number), (app, 7));
        assert_eq!((parcel.version.as_str(), &parcel.file), ("1.0", file));
        assert_eq!(parcel.symbols, None);
    }
    // The client for computers is given out with nothing of Android's.
    assert!(unzip(&out.join("Test-client.zip"))
        .keys()
        .all(|name| !name.contains("apk")));

    // Each is said as it is begun, and how far it all is only goes up.
    assert!(told
        .iter()
        .any(|(what, _)| what == "making Test-client.aab"));
    assert!(told.windows(2).all(|two| two[0].1 <= two[1].1), "{told:?}");
    assert!((told.last().unwrap().1 - 1.0).abs() < 1e-3, "{told:?}");

    // No secret is in an output, unpacked or not, but the two the server has.
    let pem = key.pem().lines().nth(3).unwrap().to_owned();
    let game_key = std::fs::read_to_string(project.key_folder().join("game-key.pem")).unwrap();
    let game_key = game_key.lines().nth(1).unwrap();
    for path in files(&out) {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.strip_prefix(&out).unwrap().to_string_lossy();
        let mut parts = vec![(name.to_string(), bytes.clone())];
        if bytes.starts_with(b"PK\x03\x04") {
            parts.extend(unzip(&path));
        }
        for (part, bytes) in parts {
            assert!(
                !has(&bytes, pem.as_bytes()),
                "the signing key is in {part} of {name}"
            );
            if !name.contains("server") {
                assert!(
                    !has(&bytes, game_key.as_bytes()),
                    "the game key is in {part} of {name}"
                );
                assert!(
                    !has(&bytes, SECRET.as_bytes()),
                    "a secret is in {part} of {name}"
                );
            }
        }
    }

    // PayPal sells nothing on Android, and the report says so.
    let report = outputs::report(&built, &written).join("\n");
    assert!(
        report.contains("nothing can be bought on Android, where PayPal does not sell"),
        "{report}"
    );
}

#[test]
fn a_game_for_android_alone_makes_its_key_once_and_keeps_it() {
    let dir = common::folder("android", "alone");
    let outputs_of = "standalone-windows = false\nstandalone-linux = false\n\
         standalone-android = true\n\n[android]\nstandalone-app-id = \"com.studio.mygame\"\n\
         key = \"keys/android\"";
    let mut project = selling(&dir, outputs_of, FULL);
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    let missing = purchases::missing(&project, &purchases::of_project(&[report]));
    assert_eq!(missing.len(), 1, "no relay is asked for: {missing:?}");
    let built = common::bake(&project);
    let bare = runtimes(&dir, &ALL, false);

    // With no template there is nothing to sign, so no key is made.
    let written = write(&project, &built, &bare).unwrap();
    let skipped = written.skipped.join("\n");
    assert!(
        skipped.contains(
            "the single-player game: there is no placewright-player runtime for android in"
        ),
        "{skipped}"
    );
    assert!(written.made.is_empty(), "{:?}", written.made);
    assert_eq!(project.android_fingerprints().unwrap(), None);

    let runtimes = with_template(bare);
    let first = write(&project, &built, &runtimes).unwrap();
    let folder = dir.join("keys/android");
    let prints = project.android_fingerprints().unwrap().unwrap();
    let said = first.made.iter().find(|(path, _)| *path == folder).unwrap();
    for words in [
        "Back this folder up",
        "no copy installed from the APK can ever be updated",
        "Keep it private",
        &prints.sha1,
        &prints.sha256,
    ] {
        assert!(said.1.contains(words), "{words}: {}", said.1);
    }
    assert!(folder.join(CERTIFICATE_FILE).is_file());
    let out = project.out_folder();
    assert!(!out.join("single-player").exists() && !out.join("client").exists());
    let apk = out.join("android/Test-single-player.apk");
    // With no icon of its own, the game has the template's.
    let held = unzip(&apk);
    let layer = held
        .iter()
        .find(|(name, _)| name.ends_with("icon_foreground.png"));
    assert_eq!(decode_png(layer.unwrap().1).unwrap().width, 8);

    // The same again is the same bytes, by the same key, which is not told of again.
    let (kept, bytes) = (
        std::fs::read(folder.join(PRIVATE_FILE)).unwrap(),
        std::fs::read(&apk).unwrap(),
    );
    let again = write(&project, &built, &runtimes).unwrap();
    assert_eq!(again.made.len(), 2, "{:?}", again.made);
    assert!(kept == std::fs::read(folder.join(PRIVATE_FILE)).unwrap());
    assert!(bytes == std::fs::read(&apk).unwrap());

    // One that fails leaves the earlier ones and nothing of its own.
    let listed = || {
        let mut names: Vec<_> = std::fs::read_dir(out.join("android"))
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let before = listed();
    assert_eq!(before, ["Test-single-player.aab", "Test-single-player.apk"]);
    let template = runtimes
        .folder
        .join("android")
        .join(outputs::ANDROID_PLAYER);
    let good = std::fs::read(&template).unwrap();
    std::fs::write(&template, "not a zip").unwrap();
    let why = write(&project, &built, &runtimes).err().unwrap();
    assert!(
        why.contains("cannot make Test-single-player.apk") && why.contains("is not a zip"),
        "{why}"
    );
    assert_eq!(listed(), before);
    assert!(bytes == std::fs::read(&apk).unwrap());

    std::fs::write(&template, good).unwrap();

    // Once the project says which key it is, another is not taken, and none is made.
    project.android.key_sha256 = Some(prints.sha256.clone());
    assert_eq!(project.check_android_key().unwrap(), Some(prints.clone()));
    write(&project, &built, &runtimes).unwrap();
    let text = project.to_toml();
    assert!(
        text.contains(&format!("key-sha256 = \"{}\"", prints.sha256)),
        "{text}"
    );
    let other = SigningKey::generate("Other", 2048).unwrap();
    std::fs::write(folder.join(PRIVATE_FILE), other.pem()).unwrap();
    let why = write(&project, &built, &runtimes).err().unwrap();
    assert!(why.contains("is another than the one"), "{why}");
    std::fs::remove_file(folder.join(PRIVATE_FILE)).unwrap();
    let why = write(&project, &built, &runtimes).err().unwrap();
    assert!(
        why.contains("is not there") && why.contains(&prints.sha256),
        "{why}"
    );
    assert!(!folder.join(PRIVATE_FILE).exists());
    assert!(bytes == std::fs::read(&apk).unwrap());
    project.android.key_sha256 = None;

    // A damaged key is never made again.
    std::fs::write(folder.join(PRIVATE_FILE), "damaged").unwrap();
    let why = write(&project, &built, &runtimes).err().unwrap();
    assert!(why.contains(PRIVATE_FILE), "{why}");
    assert!(project.android_fingerprints().is_err());
    assert_eq!(
        std::fs::read(folder.join(PRIVATE_FILE)).unwrap(),
        b"damaged"
    );

    // Of another name, the files of the old one go.
    std::fs::write(folder.join(PRIVATE_FILE), kept).unwrap();
    project.name = "My Game".into();
    write(&project, &built, &runtimes).unwrap();
    assert_eq!(
        listed(),
        ["My-Game-single-player.aab", "My-Game-single-player.apk"]
    );
}

/// What Google Cloud is to be told for Google Login: nothing without it, the web client
/// first, and then each app made with the key that signs it.
#[test]
fn what_google_login_on_android_needs_is_said() {
    let dir = common::folder("android", "google-login");
    let outputs = "\n[outputs]\nclient = true\ncoordinator = \"https://a.example:1\"\n\
                   standalone-android = true\nclient-android = true\n\n\
                   [android]\nstandalone-app-id = \"com.studio.g\"\n\
                   client-app-id = \"com.studio.g.online\"\n";
    let mut project = parse(outputs).unwrap();
    project.path = dir.join("placewright.toml");
    assert_eq!(project.google_login_on_android(), None);
    project.logins.google = true;
    project.logins.google_client = Some("desktop.example".to_owned());
    let says = project.google_login_on_android().unwrap();
    assert!(says.contains("the type Web application"), "{says}");
    project.logins.google_web_client = Some("web.example".to_owned());
    let says = project.google_login_on_android().unwrap();
    assert!(says.contains("com.studio.g and com.studio.g.online with your key's SHA-1, which"));
    give_key(&project);
    let prints = project.android_fingerprints().unwrap().unwrap();
    let says = project.google_login_on_android().unwrap();
    assert!(says.contains(&prints.sha1), "{says}");
    assert!(says.contains("under Play app signing"), "{says}");
    project.outputs.standalone_android = false;
    project.outputs.client_android = false;
    assert_eq!(project.google_login_on_android(), None);
}

const FILE: &str = "[game]\nname = \"G\"\n\n[[places]]\nfile = \"G.rbxl\"\n";

fn parse(more: &str) -> Result<Project, String> {
    let text = format!("{FILE}{more}");
    project::parse(Path::new("placewright.toml"), &text).map_err(|error| error.to_string())
}

#[test]
fn the_android_fields_are_read_checked_and_written_back() {
    // A file with none of them is written back with none, one with them as it was.
    let plain = parse("").unwrap();
    assert_eq!(plain.android, Android::default());
    assert_eq!(plain.outputs.for_android(), (false, false));
    assert_eq!(plain.to_toml(), FILE);
    let full = "\n[outputs]\nstandalone-android = true # and phones\nclient-android = true\n\n\
         [android]\n# never to change\nstandalone-app-id = \"com.studio.mygame\"\n\
         client-app-id = \"com.studio.mygame.online\"\nbuild-number = 2100000000\n\
         key = \"keys\"\nflavour = 1\n";
    let mut project = parse(full).unwrap();
    assert_eq!(project.to_toml(), format!("{FILE}{full}"));
    let notes: Vec<_> = project.notes.iter().map(|note| &*note.field).collect();
    assert_eq!(notes, ["android.flavour"]);
    assert_eq!(project.android.build, 2_100_000_000);
    assert_eq!(project.android_key_folder(), Path::new("keys"));
    // The client is not asked for, so its platform is none of the game's.
    assert_eq!(project.outputs.for_android(), (true, false));
    project.android.build = 3;
    let text = project.to_toml();
    assert!(text.contains("# never to change\n") && text.contains("build-number = 3\n"));
    assert!(text.contains("flavour = 1"));

    let mut new = project::Project::new(PathBuf::from("placewright.toml"), "N".into());
    assert!(!new.to_toml().contains("android"));
    new.android.client_id = Some("com.studio.n".into());
    assert!(new
        .to_toml()
        .contains("[android]\nclient-app-id = \"com.studio.n\"\n"));

    for (wrong, line, says) in [
        (
            "[outputs]\nstandalone-android = true",
            7,
            "add to [android] standalone-app-id = \"com.studio.mygame\"",
        ),
        (
            "[outputs]\nclient = true\nclient-android = true",
            8,
            "add to [android] client-app-id = ",
        ),
        (
            "[android]\nclient-app-id = \"mygame\"",
            7,
            "android.client-app-id: the app id `mygame` has one part",
        ),
        (
            "[android]\nbuild-number = 0",
            7,
            "android.build-number must be a whole number from 1 to 2100000000",
        ),
        (
            "[android]\nbuild-number = 2100000001",
            7,
            "from 1 to 2100000000",
        ),
        ("[android]\nkey = \"\"", 7, "android.key is empty"),
        (
            "[outputs]\nclient = true\nclient-android = true\nstandalone-android = true\n\
             [android]\nstandalone-app-id = \"a.b\"\nclient-app-id = \"a.b\"",
            12,
            "is the same as standalone-app-id",
        ),
        (
            "[outputs]\nclient = true\nclient-windows = false\nclient-linux = false",
            7,
            "client-windows, client-linux and client-android are all false",
        ),
    ] {
        let why = parse(wrong).unwrap_err();
        assert!(why.contains(says), "{wrong}: {why}");
        assert!(
            why.starts_with(&format!("placewright.toml:{line}: ")),
            "{why}"
        );
    }
    // Android alone is platform enough.
    parse(
        "[outputs]\nstandalone-windows = false\nstandalone-linux = false\n\
         standalone-android = true\n[android]\nstandalone-app-id = \"a.b\"",
    )
    .unwrap();
}
