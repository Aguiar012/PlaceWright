use super::*;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> Temp {
    let name = format!("placewright-pictures-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Temp(folder)
}

/// A picture of one colour, half clear.
fn drawn(folder: &Path, name: &str, [width, height]: [u32; 2], colour: u8) -> PathBuf {
    let rgba = [colour, 0, 0, 128].repeat((width * height) as usize);
    let path = folder.join(name);
    std::fs::write(&path, encode_png(width, height, &rgba).unwrap()).unwrap();
    path
}

fn what(path: &Path) -> Rgba {
    decode(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn whatever_is_given_becomes_what_google_takes() {
    let folder = temp("given");
    let store = folder.0.join("store-page");
    assert_eq!(wrongs(&store).len(), 3);
    let small = drawn(&folder.0, "small.png", [64, 48], 200);
    let told = give(&store, Kind::Icon, &small).unwrap();
    assert!(told.unwrap().contains("64 by 48"));
    let large = drawn(&folder.0, "large.png", [2000, 1000], 100);
    assert_eq!(give(&store, Kind::Banner, &large).unwrap(), None);
    let icon = what(&find(&store, Kind::Icon).unwrap());
    assert_eq!((icon.width, icon.height), (512, 512));
    assert_eq!(icon.rgba[..4], [200, 0, 0, 128]);
    let banner = what(&find(&store, Kind::Banner).unwrap());
    assert_eq!((banner.width, banner.height), (1024, 500));
    assert_eq!(banner.rgba[..4], [100, 0, 0, 255], "with no alpha");

    for (size, colour) in [([1280, 720], 1), ([100, 200], 2), ([5000, 3000], 3)] {
        let shot = drawn(&folder.0, "shot.png", size, colour);
        add_screenshot(&store, &shot).unwrap();
    }
    assert!(wrongs(&store).is_empty(), "{:?}", wrongs(&store));
    let long = drawn(&folder.0, "long.png", [1000, 300], 4);
    assert!(add_screenshot(&store, &long)
        .unwrap_err()
        .contains("narrow"));
    // One is taken away, and the others close up.
    remove_screenshot(&store, 0).unwrap();
    let left = screenshots(&store);
    let names: Vec<_> = left.iter().map(|path| path.file_name().unwrap()).collect();
    assert_eq!(names, ["screenshot-1.png", "screenshot-2.png"]);
    assert_eq!([what(&left[0]).rgba[0], what(&left[1]).rgba[0]], [2, 3]);

    // A file the developer put there by hand is looked at.
    std::fs::copy(&small, store.join("icon.png")).unwrap();
    std::fs::write(store.join("screenshot-7.jpg"), b"text").unwrap();
    let wrongs = wrongs(&store).join(" ");
    assert!(wrongs.contains("icon.png is not as") && wrongs.contains("screenshot-7.jpg is no"));
}

#[test]
fn a_game_with_no_pictures_has_some_made() {
    let folder = temp("made");
    make_icon(&folder.0, None, "Kart Town").unwrap();
    let icon = what(&find(&folder.0, Kind::Icon).unwrap());
    let white = |image: &Rgba| {
        let pixels = image.rgba.as_chunks::<4>().0.iter();
        pixels.filter(|pixel| pixel[..3] == [255; 3]).count()
    };
    assert!(white(&icon) > 10_000, "its letters are on it");
    let shot = drawn(&folder.0, "shot.png", [1280, 720], 250);
    for (title, behind) in [
        ("Kart Town", Behind::Picture(shot)),
        (
            "The Longest Name of a Game Yet",
            Behind::Colour(colour_of("x")),
        ),
    ] {
        make_banner(&folder.0, title, &behind).unwrap();
        let banner = what(&find(&folder.0, Kind::Banner).unwrap());
        assert!(white(&banner) > 5_000, "{title}");
        // The edges, which may be cut off, have nothing of it.
        let edge = banner.rgba.chunks(1024 * 4).all(|row| row[..3] != [255; 3]);
        assert!(edge);
    }
}
