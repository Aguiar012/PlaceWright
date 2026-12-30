//! The command line.

use placewright_render::{Level, Quality};

use crate::startup::options::parse;

/// `--quality` fixes a level or has it picked. Without it a window's is picked, and a
/// hidden run draws all there is, so its pictures are the same on any machine.
#[test]
fn the_quality_is_automatic_unless_fixed_or_hidden() {
    let quality = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.quality)
    };
    let place = "place.rbxlx";
    assert_eq!(quality(&[place]), Ok(Quality::Automatic));
    let all = Ok(Quality::Fixed(Level::HIGHEST));
    assert_eq!(quality(&[place, "--hidden"]), all);
    let auto = quality(&[place, "--hidden", "--quality", "auto"]);
    assert_eq!(auto, Ok(Quality::Automatic));
    let three = Quality::Fixed(Level::new(3).unwrap());
    assert_eq!(quality(&[place, "--quality", "3"]), Ok(three));
    assert!(quality(&[place, "--quality", "11"]).is_err());
    assert!(quality(&[place, "--quality"]).is_err());
}

/// `--locale` says the player's language. A hidden run without it is in English, so its
/// pictures are the same on any machine.
#[test]
fn the_locale_is_the_systems_unless_given_or_hidden() {
    let locale = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.locale)
    };
    let place = "place.rbxlx";
    assert_eq!(locale(&[place, "--hidden"]).as_deref(), Ok("en-us"));
    let given = locale(&[place, "--hidden", "--locale", "de-at"]);
    assert_eq!(given.as_deref(), Ok("de-at"));
    assert_eq!(locale(&[place]), Ok(crate::startup::locale::system()));
    assert!(locale(&[place, "--locale"]).is_err());
}

/// `--scale` shows the interface as a display set to that scale does.
#[test]
fn the_displays_scale_can_be_given() {
    let scale = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.scale)
    };
    let place = "place.rbxlx";
    assert_eq!(scale(&[place]), Ok(None));
    assert_eq!(scale(&[place, "--scale", "1.75"]), Ok(Some(1.75)));
    for wrong in ["0", "9", "large", "NaN"] {
        assert!(scale(&[place, "--scale", wrong]).is_err(), "{wrong}");
    }
}

/// What a join is held to is taken from the command line, and only with a join.
#[test]
fn the_route_and_locked_down_can_be_given() {
    use placewright_transport::routes::{Route, RouteChoice};

    let read = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| (options.route, options.locked_down))
    };
    let join = ["--join", "https://a.example:1", "--game-key", "00"];
    let with = |more: &[&str]| read(&[&join[..], more].concat());
    assert_eq!(with(&[]), Ok((RouteChoice::Automatic, false)));
    assert_eq!(
        with(&["--route", "websocket", "--locked-down"]),
        Ok((RouteChoice::Only(Route::WebSocket), true))
    );
    assert_eq!(
        with(&["--route", "quic"]),
        Ok((RouteChoice::Only(Route::Quic), false))
    );
    assert!(with(&["--route", "tcp"]).is_err());
    assert!(with(&["--route"]).is_err());
    assert!(read(&["place.rbxlx", "--locked-down"]).is_err());
}

/// The client's join file, as the packager writes it, says whether it is locked down.
#[test]
fn a_join_file_says_whether_the_client_is_locked_down() {
    use crate::session::pack::{join_file, JOIN_FILE};
    use placewright_packager::outputs;

    let folder = placewright_testkit::process::folder(
        placewright_testkit::process::build_folder(),
        "test-files/options",
        "join-file",
    );
    let program = folder.join("Game.exe");
    assert_eq!(join_file(&program), Ok(None));
    for locked_down in [false, true] {
        let text = outputs::join_file("https://a.example:1", "00ff", locked_down);
        std::fs::write(folder.join(JOIN_FILE), text).unwrap();
        let file = join_file(&program).unwrap().unwrap();
        assert_eq!(file.coordinator, "https://a.example:1");
        assert_eq!(file.game_key, "00ff");
        assert_eq!(file.locked_down, locked_down);
    }
    // One that does not read is not taken for a client that trusts more.
    let text = outputs::join_file("https://a.example:1", "00ff", true);
    let text = text.replace("= true", "= \"yes\"");
    std::fs::write(folder.join(JOIN_FILE), text).unwrap();
    assert!(join_file(&program).unwrap_err().contains("locked-down"));
}

/// `--resolution` has the world drawn at a share of the window's size, whatever the
/// quality.
#[test]
fn the_worlds_resolution_can_be_given() {
    let resolution = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.resolution)
    };
    let place = "place.rbxlx";
    assert_eq!(resolution(&[place]), Ok(None));
    assert_eq!(resolution(&[place, "--resolution", "0.75"]), Ok(Some(0.75)));
    for wrong in ["0.4", "1.1", "half", "NaN"] {
        assert!(
            resolution(&[place, "--resolution", wrong]).is_err(),
            "{wrong}"
        );
    }
}
