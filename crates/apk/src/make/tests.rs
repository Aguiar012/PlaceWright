use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use placewright_pack::image::{decode_png, encode_png};
use ring::digest::{digest, SHA256};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};

use super::*;
use crate::der::{key_bits, Certificate};
use crate::proto::Message;
use crate::App;

/// Made by `scripts/android-check.py --save` from the app in `tests/template`.
fn template() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/template.zip")
}

/// A short key, as a long one takes seconds to make in a debug build.
fn key() -> &'static SigningKey {
    static KEY: OnceLock<SigningKey> = OnceLock::new();
    KEY.get_or_init(|| SigningKey::generate("Test Game", 2048).unwrap())
}

fn icon() -> Vec<u8> {
    encode_png(64, 64, &[200, 30, 10, 255].repeat(64 * 64)).unwrap()
}

/// A folder for one test, with a pack of `len` bytes in it.
fn folder(test: &str, len: usize) -> (PathBuf, Vec<u8>) {
    let root = std::env::temp_dir().join(format!("placewright-apk-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let pack: Vec<u8> = (0..len).map(|n| (n * 7 + n / 251) as u8).collect();
    std::fs::write(root.join("pack"), &pack).unwrap();
    (root, pack)
}

fn game<'a>(pack: &'a Path, icon: &'a [u8]) -> Game<'a> {
    Game {
        app: App {
            id: "com.studio.mygame",
            label: "My Gamé",
            version_code: 77,
            version_name: "1.2.3",
            icon: Some(icon),
        },
        pack,
        files: &[("join.toml", b"join = 1\n")],
    }
}

/// Every string of a binary or a protocol buffer manifest that has a text in it.
fn holds(manifest: &[u8], text: &str) -> bool {
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let find = |part: &[u8]| manifest.windows(part.len()).any(|at| at == part);
    find(text.as_bytes()) || find(&wide)
}

/// Where a stored entry's bytes are in a zip.
fn place(zip: &[u8], bytes: &[u8], name: &str) -> usize {
    let at = zip
        .windows(name.len())
        .position(|at| at == name.as_bytes())
        .unwrap();
    let extra = usize::from(u16::from_le_bytes([zip[at - 2], zip[at - 1]]));
    let from = at + name.len() + extra;
    assert!(zip[from..from + bytes.len()] == *bytes, "{name}");
    from
}

/// Takes bytes with their length before them from the front.
fn long<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
    let (len, rest) = bytes.split_at(4);
    let (taken, rest) = rest.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
    *bytes = rest;
    taken
}

#[test]
fn an_apk_is_the_games_and_what_is_read_in_place_lies_right() {
    let (root, pack) = folder("apk", 70_000);
    let icon = icon();
    let (out, from) = (root.join("game.apk"), root.join("pack"));
    write_apk(&template(), &game(&from, &icon), key(), &out).unwrap();
    let apk = std::fs::read(&out).unwrap();
    let mut zip = Template::open(&out).unwrap();

    assert_eq!(place(&apk, &pack, "assets/game.pwpack") % 16384, 0);
    let library = zip.need("lib/arm64-v8a/libproof.so").unwrap();
    assert_eq!(
        place(&apk, &library, "lib/arm64-v8a/libproof.so") % 16384,
        0
    );
    let table = zip.need("resources.arsc").unwrap();
    assert_eq!(place(&apk, &table, "resources.arsc") % 4, 0);
    assert!(holds(&table, "com.studio.mygame"));
    assert!(!holds(&table, "dev.placewright.template"));
    assert_eq!(zip.need("assets/join.toml").unwrap(), b"join = 1\n");
    assert!(zip.need("classes.dex").unwrap().starts_with(b"dex\n"));

    let manifest = zip.need("AndroidManifest.xml").unwrap();
    for text in [
        "My Gamé",
        "1.2.3",
        "com.studio.mygame.OWN",
        "com.studio.mygame.files;com.studio.mygame.more",
        "dev.placewright.proof.Main",
    ] {
        assert!(holds(&manifest, text), "{text}");
    }
    // Made into another game's, every value is found again and changed.
    let other = App {
        id: "a.b",
        ..game(&from, &icon).app
    };
    let (again, _) = chunks::manifest(&manifest, &other).unwrap();
    assert!(holds(&again, "a.b.files;a.b.more"));

    for (path, side) in [
        ("res/drawable-xxxhdpi-v4/icon_foreground.png", 432),
        ("res/mipmap-xxxhdpi-v4/icon.png", 192),
    ] {
        let picture = decode_png(&zip.need(path).unwrap()).unwrap();
        assert_eq!((picture.width, picture.height), (side, side));
        assert_eq!(picture.rgba[..4], [200, 30, 10, 255]);
    }

    // A game with no icon of its own has the template's.
    let plain = root.join("plain.apk");
    let mut bare = game(&from, &icon);
    bare.app.icon = None;
    write_apk(&template(), &bare, key(), &plain).unwrap();
    let mut plain_zip = Template::open(&plain).unwrap();
    let mut own = Template::open(&template()).unwrap();
    for path in [
        "res/drawable-xxxhdpi-v4/icon_foreground.png",
        "res/mipmap-xxxhdpi-v4/icon.png",
    ] {
        let kept = plain_zip.need(path).unwrap();
        assert!(kept == own.need(&format!("apk/{path}")).unwrap(), "{path}");
    }
    std::fs::remove_file(&plain).unwrap();

    // The same game and key give the same bytes, and nothing else is left.
    let second = root.join("second.apk");
    write_apk(&template(), &game(&from, &icon), key(), &second).unwrap();
    assert!(apk == std::fs::read(&second).unwrap());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_apks_signatures_are_of_its_bytes() {
    // Over 1 MiB, so that the digest is of several chunks.
    let (root, _) = folder("signed", 2_500_000);
    let icon = icon();
    let (out, from) = (root.join("game.apk"), root.join("pack"));
    write_apk(&template(), &game(&from, &icon), key(), &out).unwrap();
    let mut apk = std::fs::read(&out).unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    let end = apk.len() - 22;
    let number = |at: usize| u32::from_le_bytes(apk[at..at + 4].try_into().unwrap()) as usize;
    let central = number(end + 16);
    assert_eq!(central + number(end + 12), end);
    assert_eq!(&apk[central - 16..central], b"APK Sig Block 42");
    let start = central - number(central - 24) - 8;
    assert_eq!(number(start), number(central - 24));
    let pairs = apk[start + 8..central - 24].to_vec();

    // The digest is over the end record as if the block were not there.
    apk[end + 16..end + 20].copy_from_slice(&(start as u32).to_le_bytes());
    let mut sums = vec![0x5a];
    let parts = [&apk[..start], &apk[central..end], &apk[end..]];
    let chunks: Vec<&[u8]> = parts.iter().flat_map(|part| part.chunks(1 << 20)).collect();
    assert_eq!(chunks.len(), 5);
    sums.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    for chunk in chunks {
        let head = [&[0xa5][..], &(chunk.len() as u32).to_le_bytes()].concat();
        sums.extend_from_slice(digest(&SHA256, &[&head, chunk].concat()).as_ref());
    }
    let sum = digest(&SHA256, &sums);

    let mut rest = &pairs[..];
    let mut ids = Vec::new();
    while !rest.is_empty() {
        let (len, after) = rest.split_at(8);
        let (pair, after) = after.split_at(u64::from_le_bytes(len.try_into().unwrap()) as usize);
        rest = after;
        let id = u32::from_le_bytes(pair[..4].try_into().unwrap());
        ids.push(id);
        let mut signers = &pair[4..];
        let mut signers = long(&mut signers);
        let mut signer = long(&mut signers);
        assert!(signers.is_empty());
        let signed = long(&mut signer);
        if id == 0xf053_68c0 {
            assert_eq!(signer[..8], [28, 0, 0, 0, 255, 255, 255, 127]);
            signer = &signer[8..];
        }
        let mut signatures = long(&mut signer);
        let signature = long(&mut signatures);
        assert_eq!(signature[..4], [3, 1, 0, 0]);
        let signature = long(&mut &signature[4..]);
        let public = long(&mut signer);
        assert!(signer.is_empty());
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key_bits(public).unwrap())
            .verify(signed, signature)
            .unwrap();
        let mut signed = signed;
        let mut digests = long(&mut signed);
        let found = long(&mut digests);
        assert_eq!(&found[8..], sum.as_ref());
        let mut certificates = long(&mut signed);
        let certificate = long(&mut certificates);
        assert_eq!(certificate, key().certificate());
        assert_eq!(Certificate::read(certificate).unwrap().public_key, public);
    }
    assert_eq!(ids, [0x7109_871a, 0xf053_68c0]);
}

#[test]
fn a_bundle_holds_a_small_pack_in_its_own_module() {
    let (root, pack) = folder("aab", 50_000);
    let icon = icon();
    let (out, from) = (root.join("game.aab"), root.join("pack"));
    write_aab(&template(), &game(&from, &icon), key(), &out).unwrap();
    let mut zip = Template::open(&out).unwrap();
    assert!(zip.need("base/assets/game.pwpack").unwrap() == pack);
    assert_eq!(zip.need("base/assets/join.toml").unwrap(), b"join = 1\n");
    assert!(zip.need("base/assets/game.pwpack.pieces").is_err());
    assert!(zip.need("base/dex/classes.dex").is_ok());
    assert!(holds(&zip.need("base/native.pb").unwrap(), "lib/arm64-v8a"));
    let info = crate::read_bundle(&out).unwrap();
    assert_eq!(
        (info.id.as_str(), info.version_code),
        ("com.studio.mygame", 77)
    );
    assert_eq!(info.version_name, "1.2.3");
    assert!(holds(&zip.need("BundleConfig.pb").unwrap(), "assets/**"));

    let manifest = zip.need("base/manifest/AndroidManifest.xml").unwrap();
    assert!(holds(
        &manifest,
        "com.studio.mygame.files;com.studio.mygame.more"
    ));
    assert!(!holds(&manifest, "dev.placewright.template"));
    let root_element = Message::read(&manifest).unwrap().get(1).unwrap();
    let code = root_element
        .all(4)
        .filter_map(Message::read)
        .find(|attribute| attribute.get_text(2) == "versionCode")
        .unwrap();
    assert_eq!(code.get_text(3), "77");
    let number = code.get(6).and_then(|item| item.get(7)).unwrap();
    assert_eq!(number.get_number(6), Some(77));
    let table = zip.need("base/resources.pb").unwrap();
    assert!(holds(&table, "com.studio.mygame"));
    let layer = zip.need("base/res/drawable-xxxhdpi-v4/icon_foreground.png");
    assert_eq!(decode_png(&layer.unwrap()).unwrap().width, 432);

    // Every entry is on the list, and the list is what was signed.
    let list = String::from_utf8(zip.need("META-INF/MANIFEST.MF").unwrap()).unwrap();
    let list = list.replace("\r\n ", "");
    for (name, record) in zip.under("") {
        if !name.starts_with("META-INF/") {
            let sum = digest(&SHA256, &zip.read(&record).unwrap().bytes);
            let sum = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sum);
            let section = format!("Name: {name}\r\nSHA-256-Digest: {sum}\r\n\r\n");
            assert!(list.contains(&section), "{name}");
        }
    }
    let signed = zip.need("META-INF/UPLOAD.SF").unwrap();
    let signature = zip.need("META-INF/UPLOAD.RSA").unwrap();
    // The signature is last in it, and 256 bytes for a key of 2048 bits.
    let signature = &signature[signature.len() - 256..];
    let public = Certificate::read(key().certificate()).unwrap().public_key;
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key_bits(public).unwrap())
        .verify(&signed, signature)
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_pack_too_large_for_a_module_goes_in_asset_packs() {
    let (root, pack) = folder("pieces", 50_000);
    let icon = icon();
    let (out, from) = (root.join("game.aab"), root.join("pack"));
    let limits = Limits {
        module: 40_000,
        asset_pack: 20_000,
        all: 100_000,
    };
    aab(&template(), &game(&from, &icon), key(), &out, limits).unwrap();
    let mut zip = Template::open(&out).unwrap();
    assert!(zip.need("base/assets/game.pwpack").is_err());
    let pieces = zip.need("base/assets/game.pwpack.pieces").unwrap();
    assert_eq!(pieces, b"20000\n20000\n10000\n");
    let mut whole = Vec::new();
    for n in 1..=3 {
        let piece = zip.need(&format!("game_pack_{n}/assets/game.pwpack.{n}"));
        whole.extend(piece.unwrap());
        let manifest = zip.need(&format!("game_pack_{n}/manifest/AndroidManifest.xml"));
        let manifest = manifest.unwrap();
        for text in ["com.studio.mygame", "asset-pack", "install-time"] {
            assert!(holds(&manifest, text), "{text}");
        }
        assert!(holds(&manifest, &format!("game_pack_{n}")));
    }
    assert!(whole == pack);

    // More than Play takes is refused, and what was there stays.
    let limits = Limits {
        all: 50_000,
        ..limits
    };
    let error = aab(&template(), &game(&from, &icon), key(), &out, limits).unwrap_err();
    assert!(error.contains("Google Play takes at most"), "{error}");
    assert!(Template::open(&out).is_ok());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn what_cannot_be_made_is_explained_and_leaves_nothing() {
    let (root, _) = folder("refused", 10);
    let icon = icon();
    let (out, from) = (root.join("game.apk"), root.join("pack"));
    let good = game(&from, &icon);
    let why = |game: &Game, template: &Path| write_apk(template, game, key(), &out).unwrap_err();
    let mut nameless = good;
    nameless.app.label = " ";
    assert!(why(&nameless, &template()).contains("no name"));
    let mut outside = good;
    outside.files = &[("../x", b"")];
    assert!(why(&outside, &template()).contains("cannot be the name of a file"));
    let mut twice = good;
    twice.files = &[("own.txt", b"")];
    assert!(why(&twice, &template()).contains("`assets/own.txt` is there twice"));
    let missing = root.join("none");
    let mut unpacked = good;
    unpacked.pack = &missing;
    assert!(why(&unpacked, &template()).contains("cannot read"));
    assert!(why(&good, &from).contains("is not a zip"));
    // An app id that the template's own classes are under.
    let mut template_zip = Template::open(&template()).unwrap();
    let manifest = template_zip.need("apk/AndroidManifest.xml").unwrap();
    let mut proof = good.app;
    proof.id = "dev.placewright.proof";
    let (manifest, _) = chunks::manifest(&manifest, &proof).unwrap();
    let error = chunks::manifest(&manifest, &good.app).unwrap_err();
    assert!(
        error.contains("give its classes a package of their own"),
        "{error}"
    );
    assert_eq!(
        std::fs::read_dir(&root).unwrap().count(),
        1,
        "the pack alone"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_damaged_template_is_refused_and_never_a_panic() {
    let icon = icon();
    let app = game(Path::new(""), &icon).app;
    let mut zip = Template::open(&template()).unwrap();
    let manifest = zip.need("apk/AndroidManifest.xml").unwrap();
    let table = zip.need("apk/resources.arsc").unwrap();
    let proto = zip.need("aab/AndroidManifest.xml").unwrap();
    for at in 0..manifest.len() {
        assert!(chunks::manifest(&manifest[..at], &app).is_err());
        let mut bytes = manifest.clone();
        bytes[at] ^= 0xff;
        let _ = chunks::manifest(&bytes, &app);
    }
    for at in 0..table.len() {
        assert!(chunks::resources(&table[..at], app.id, 0).is_err());
        let mut bytes = table.clone();
        bytes[at] ^= 0xff;
        let _ = chunks::resources(&bytes, app.id, 0);
    }
    for at in 0..proto.len() {
        let mut bytes = proto.clone();
        bytes[at] ^= 0xff;
        let _ = bundle::manifest(&bytes, &app);
    }
}

#[test]
fn a_key_is_made_once_and_kept() {
    let (root, _) = folder("key", 0);
    let keys = root.join("android-key");
    let file = keys.join(crate::PRIVATE_FILE);
    std::fs::create_dir_all(&keys).unwrap();
    assert!(SigningKey::load(&keys).unwrap().is_none());
    std::fs::write(&file, key().pem()).unwrap();
    // One that is there is read, and never written over.
    let (read, made) = SigningKey::load_or_make(&keys, "Other").unwrap();
    assert!(!made);
    assert_eq!(read.certificate(), key().certificate());
    assert_eq!(read.fingerprints(), key().fingerprints());
    assert_eq!(read.fingerprints().sha1.len(), 59);
    assert_eq!(read.fingerprints().sha256.len(), 95);
    let certificate = std::fs::read_to_string(keys.join(crate::CERTIFICATE_FILE)).unwrap();
    assert!(key().pem().ends_with(&certificate));
    // A damaged one is an error, not a reason to make another.
    std::fs::write(&file, &key().pem()[..900]).unwrap();
    let error = SigningKey::load_or_make(&keys, "Other").err().unwrap();
    assert!(error.contains("cannot read"), "{error}");
    assert_eq!(std::fs::read(&file).unwrap().len(), 900);
    // So is a certificate of another key's.
    let other = SigningKey::generate("Other", 2048).unwrap();
    let start = key().pem().find("-----BEGIN CERTIFICATE").unwrap();
    let certificate = std::fs::read_to_string(keys.join(crate::CERTIFICATE_FILE)).unwrap();
    assert!(SigningKey::from_pem(&format!("{}{certificate}", &key().pem()[..start])).is_ok());
    let start = other.pem().find("-----BEGIN CERTIFICATE").unwrap();
    let mixed = format!("{}{certificate}", &other.pem()[..start]);
    let error = SigningKey::from_pem(&mixed).err().unwrap();
    assert!(error.contains("for another key"), "{error}");
    std::fs::remove_dir_all(&root).unwrap();
}

fn finish(zip: Writer) {
    let (mut file, end) = zip.finish().unwrap();
    file.write_all(&end.central).unwrap();
    file.write_all(&end.record(end.entries).unwrap()).unwrap();
}

#[test]
fn symbols_are_told_by_the_build_of_their_library() {
    let (root, _) = folder("symbols", 1_000);
    let library = |build: u8| {
        let note = [4, 0, 0, 0, 20, 0, 0, 0, 3, 0, 0, 0];
        [&[7; 800][..], &note, b"GNU\0", &[build; 20], &[5; 90_000]].concat()
    };
    // The template again, with a library that says its build.
    let made = root.join("template.zip");
    let mut from = Template::open(&template()).unwrap();
    let mut zip = Writer::new(&made, File::create(&made).unwrap());
    for (name, record) in from.under("") {
        match name.ends_with(".so") {
            true => zip.deflate(&name, &library(1)).unwrap(),
            false => zip.keep(&name, &from.read(&record).unwrap()).unwrap(),
        }
    }
    finish(zip);
    let (out, pack, icon) = (root.join("game.aab"), root.join("pack"), icon());
    write_aab(&made, &game(&pack, &icon), key(), &out).unwrap();
    for (build, fit) in [(1, true), (2, false)] {
        let symbols = root.join(format!("{build}-symbols.zip"));
        let mut zip = Writer::new(&symbols, File::create(&symbols).unwrap());
        zip.deflate("arm64-v8a/libproof.so", &library(build))
            .unwrap();
        finish(zip);
        assert_eq!(crate::fits(&symbols, &out), fit);
    }
    assert!(!crate::fits(&root.join("none.zip"), &out));

    // What is no bundle is said to be none.
    for bytes in [&b"no zip"[..], &std::fs::read(&made).unwrap()] {
        std::fs::write(&out, bytes).unwrap();
        let why = crate::read_bundle(&out).unwrap_err();
        assert!(why.contains("is not a whole bundle"), "{why}");
    }
    std::fs::remove_dir_all(&root).unwrap();
    assert!(crate::read_bundle(&out)
        .unwrap_err()
        .contains("cannot read"));
}
