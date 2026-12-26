//! The defaults library: our originals for the files Roblox ships with its programs, in the
//! packs of the games that name them and in no others.

use crate::common;

use std::collections::BTreeSet;
use std::path::Path;

use common::tree::{item, script, Item};
use common::{bake, load, look, supply};
use placewright_pack::{image, Kind, Pack, Side};
use placewright_packager::assets::Status;
use placewright_packager::defaults::{self, stands_for, ORIGINALS};
use placewright_packager::references::resolve;
use placewright_packager::{Project, Resolution};

const LIBRARY: &str = "placewright://defaults/";
const ARROW: &str = "rbxasset://textures/ui/MenuBar/arrow_up.png";

fn image_label(name: &'static str, reference: &str) -> Item {
    let mut label = item("ImageLabel", name, Vec::new());
    label.properties = format!("<Content name=\"Image\"><url>{reference}</url></Content>");
    label
}

fn project_with(name: &str, inside: Vec<Item>) -> Project {
    let place = common::tree::place_text(&[item("Workspace", "Workspace", inside)]);
    common::project_in(&common::folder("defaults", name), &place, "", "")
}

/// The library's originals in a pack.
fn library(pack: &Pack) -> Vec<&str> {
    let ids = pack.index.assets.keys().map(String::as_str);
    ids.filter(|id| id.starts_with(LIBRARY)).collect()
}

fn ours(reference: &str) -> &'static str {
    match resolve(reference) {
        Resolution::Replaced(id) => id,
        other => panic!("{reference}: {other:?}"),
    }
}

#[test]
fn a_default_a_game_names_is_our_original_in_its_pack() {
    let source =
        "local a, b = 'rbxasset://sounds\\\\SWORDSLASH.wav', 'rbxasset://sounds/Rocket shot.wav'\n\
         print('rbxasset://textures/ui/MenuBar/arrow_up.png\\n')";
    let shouted = "RBXASSET://textures/UI/menubar/arrow_up@2x.PNG";
    let named = vec![
        image_label("A", ARROW),
        image_label("B", shouted),
        script("Script", "Main", source),
    ];
    let project = project_with("named", named);
    let list = look(&project);
    for asset in &list {
        assert!(matches!(asset.status, Status::Ours(_)), "{asset}");
        assert!(!asset.to_string().contains("MISSING"), "{asset}");
    }
    let built = bake(&project);
    let [arrow, rocket, slash] = ["icons/arrow-up", "sounds/rocket", "sounds/sword-slash"]
        .map(|name| format!("{LIBRARY}{name}"));
    assert_eq!(library(&built.client), [&*arrow, &*rocket, &*slash]);
    // A server draws and plays nothing.
    assert!(library(&built.server).is_empty());
    for (reference, id) in [
        (ARROW, &arrow),
        (shouted, &arrow),
        ("rbxasset://sounds\\SWORDSLASH.wav", &slash),
        ("rbxasset://sounds/Rocket shot.wav", &rocket),
    ] {
        let bytes = load(&built.client, Side::Client, reference);
        assert_eq!(bytes, *defaults::bytes(id).unwrap(), "{reference}");
    }
}

#[test]
fn a_game_that_names_no_default_has_none_of_the_library() {
    let built = bake(&project_with("none", vec![image_label("A", "")]));
    for pack in [&built.game, &built.client, &built.server] {
        assert!(library(pack).is_empty());
    }
}

#[test]
fn the_developers_own_file_goes_before_our_original() {
    let project = project_with("supplied", vec![image_label("A", ARROW)]);
    let mine = image::encode_png(1, 1, &[9, 8, 7, 255]).unwrap();
    supply(&project, "rbxasset/textures/ui/MenuBar/arrow_up.png", &mine);
    assert!(matches!(look(&project)[0].status, Status::Supplied(_)));
    let built = bake(&project);
    assert_eq!(load(&built.client, Side::Client, ARROW), mine);
    assert!(library(&built.client).is_empty());
}

#[test]
fn every_original_can_be_read_and_every_default_has_one() {
    let engine = placewright_assets::content::engine_with(image::Effort::Quick).unwrap();
    let engine: BTreeSet<&str> = [Kind::Image, Kind::Sound]
        .into_iter()
        .flat_map(|kind| engine.named(kind))
        .map(|(names, _)| names[0])
        .collect();
    let mut names = BTreeSet::new();
    let mut files = BTreeSet::new();
    for original in ORIGINALS {
        let id = original.id;
        match original.kind {
            Some(kind) => {
                let bytes = defaults::bytes(id).unwrap();
                let end = if kind == Kind::Sound {
                    placewright_sound::read(&bytes).unwrap();
                    "wav"
                } else {
                    image::decode(&bytes).unwrap();
                    "png"
                };
                let name = id.strip_prefix(LIBRARY).unwrap();
                assert!(files.insert(format!("{name}.{end}")), "{id} has two rows");
            }
            None => assert!(engine.contains(id), "{id}"),
        }
        for default in original.stands_for {
            assert!(names.insert(default.to_lowercase()), "{default} is twice");
            // Nothing that is looked at before the library hides its row.
            for end in [".png", ".dds", ".tex", ".mp3", ".ogg", "@3x.png"] {
                let reference = format!("rbxasset://{default}{end}");
                assert_eq!(ours(&reference), id, "{reference}");
            }
        }
    }
    // No file is left with no row.
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/defaults");
    let mut found = BTreeSet::new();
    for group in std::fs::read_dir(&folder).unwrap() {
        let group = group.unwrap();
        for file in std::fs::read_dir(group.path()).unwrap() {
            let [group, file] = [group.file_name(), file.unwrap().file_name()];
            found.insert(format!("{}/{}", group.display(), file.display()));
        }
    }
    assert_eq!(files, found);
}

#[test]
fn the_defaults_games_name_most_have_originals() {
    for (default, original) in [
        (
            "textures/ui/MenuBar/arrow_up.png",
            "defaults/icons/arrow-up",
        ),
        ("textures/particles/smoke_main.dds", "effects/smoke"),
        ("textures/particles/Smoke_Main.png", "effects/smoke"),
        ("textures/meshPartFallback.png", "defaults/shapes/checks"),
        (
            "textures/DeveloperFramework/button_arrow_right.png",
            "defaults/icons/triangle-right",
        ),
        (
            "textures/DeveloperFramework/button_arrow_down.png",
            "defaults/icons/triangle-down",
        ),
        (
            "textures/AnimationEditor/icon_close.png",
            "defaults/icons/close",
        ),
        (
            "textures/AnimationEditor/icon_checkmark.png",
            "defaults/icons/check",
        ),
        ("sounds/uuhhh.wav", "sounds/death"),
        ("textures/face.png", "avatar/face"),
        ("textures/GunCursor.png", "defaults/cursors/gun"),
    ] {
        let reference = format!("rbxasset://{default}");
        assert_eq!(ours(&reference), format!("placewright://{original}"));
    }
    for other in ["rbxassetid://5", "rbxasset://textures/Mine.png", "arrow_up"] {
        assert!(stands_for(other).is_none(), "{other}");
    }
}
