//! A packaged game: the runtime finds its pack attached to it or beside it, and
//! reads the place it starts in from it.

use placewright_assets::{content, Piece};
use placewright_pack::image::Effort;
use placewright_pack::{Kind, Sides};
use placewright_roles::{PlaceId, BUILD_ID};

use super::friends::save;
use super::network::PLACE;
use crate::session::pack::{self, Found};

/// A place file's text as a pack holds the place: baked whole.
pub(super) fn baked(place: &str) -> Vec<u8> {
    let mut model =
        placewright_place::load(place.as_bytes(), &placewright_testkit::places::classes()).unwrap();
    placewright_replication::snapshot::write_whole(
        &mut model,
        Some(placewright_classdata::wire::encode_other),
    )
    .unwrap()
}

fn bundle() -> Vec<u8> {
    let mut builder = content::engine_with(Effort::Quick).unwrap();
    builder.add(&content::place_id(3), Kind::Place, baked(PLACE));
    builder.add(&content::place_view_id(3), Kind::PlaceView, Vec::new());
    content::set_start(&mut builder, 3);
    builder.set_game("My Game");
    builder.build(BUILD_ID, Sides::BOTH).unwrap().bundle()
}

#[test]
fn the_runtime_finds_its_pack_attached_then_beside() {
    let folder = save("packaged", "game");
    let program = folder.join("MyGame.exe");
    std::fs::write(&program, b"MZ pretend this is the runtime".repeat(100)).unwrap();
    // None: the player is told what is missing, by name.
    assert_eq!(pack::find(&program), None);
    let words = pack::missing(&program);
    assert!(
        words.contains("`MyGame.pwpack`") && words.contains("`MyGame.exe`"),
        "{words}"
    );

    // Beside it, under its name: the default layout.
    let beside = folder.join("MyGame.pwpack");
    let bundle = bundle();
    std::fs::write(&beside, &bundle).unwrap();
    let found = pack::find(&program).unwrap();
    assert_eq!(found, Found::Beside(beside.clone()));
    assert_eq!(found.game_name(), "MyGame");
    assert_eq!(pack::place(&found, None).unwrap(), baked(PLACE));

    // Attached is looked for before beside.
    let mut attached = b"MZ pretend this is the runtime".repeat(100);
    attached.extend(bundle);
    std::fs::write(&program, attached).unwrap();
    let found = pack::find(&program).unwrap();
    assert_eq!(found, Found::Attached(program.clone()));
    assert_eq!(pack::place(&found, None).unwrap(), baked(PLACE));
    assert_eq!(pack::place(&found, Some(PlaceId(3))).unwrap(), baked(PLACE));
    assert!(pack::place(&found, Some(PlaceId(4))).is_err());
    let content = pack::Content::read(Some(&found), None).unwrap();
    assert!(content.open(Some(&found)).is_ok());

    // And one that is part of a file, as it is in an Android app's.
    let bundle = std::fs::read(&beside).unwrap();
    let lay = |name: &str, bytes: &[u8]| {
        let file = folder.join(name);
        std::fs::write(&file, [b"before".as_slice(), bytes, b"after"].concat()).unwrap();
        Piece {
            file,
            start: 6,
            len: bytes.len() as u64,
        }
    };
    let whole = lay("base.apk", &bundle);
    let open = |name: &str| Ok((name == pack::PACK).then(|| whole.clone()));
    let found = pack::find_within(None, open).unwrap().unwrap();
    assert_eq!(found, Found::Within(vec![whole.clone()]));
    assert_eq!(pack::place(&found, None).unwrap(), baked(PLACE));
    assert_eq!(pack::find_within(None, |_| Ok(None)).unwrap(), None);

    // Or in several, each in a file of its own. They are short, so that the index and the
    // place go over their ends.
    let most = bundle.len().div_ceil(40);
    let pieces: Vec<_> = (1..)
        .zip(bundle.chunks(most))
        .map(|(n, part)| (format!("game.pwpack.{n}"), lay(&format!("{n}.apk"), part)))
        .collect();
    let lengths: String = pieces
        .iter()
        .map(|(_, one)| format!("{}\n", one.len))
        .collect();
    let open = |name: &str| {
        let mut all = pieces.iter();
        Ok(all.find(|one| one.0 == name).map(|one| one.1.clone()))
    };
    let found = pack::find_within(Some(&lengths), open).unwrap().unwrap();
    assert_eq!(pack::place(&found, None).unwrap(), baked(PLACE));
    let content = pack::Content::read(Some(&found), None).unwrap();
    assert!(content.open(Some(&found)).is_ok());
    // One that is not there, or not as long as it should be, is said.
    for wrong in [format!("{lengths}9\n"), lengths.replacen('\n', "0\n", 1)] {
        let why = pack::find_within(Some(&wrong), open).unwrap_err();
        assert!(why.contains("missing or damaged"), "{why}");
    }
}
