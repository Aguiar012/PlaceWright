//! Where a game keeps what it saves on this machine, when no folder is given.

use std::path::{Path, PathBuf};

/// The file in the save folder that keeps how the player chose to look.
const LOOK: &str = "look.txt";

/// The most bytes such a file has: more is none of ours.
const LONGEST_LOOK: u64 = 4096;

/// What the player chose to look like in an earlier play, if they did.
pub fn look(folder: &Path) -> Option<String> {
    let path = folder.join(LOOK);
    let fits = std::fs::metadata(&path).is_ok_and(|file| file.len() <= LONGEST_LOOK);
    fits.then(|| std::fs::read_to_string(path).ok()).flatten()
}

/// Keeps what the player chose to look like for the next play.
pub fn keep_look(folder: &Path, look: &str) -> Result<(), String> {
    let path = folder.join(LOOK);
    let kept = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, look));
    kept.map_err(|error| format!("cannot keep your look in {}: {error}", path.display()))
}

/// Where a player's login is kept between runs, in the game's save folder: one file for
/// the coordinator of this process, and one for each coordinator elsewhere, named for what
/// it is known by, so that none is ever sent the login of another.
pub fn login_file(folder: &Path, coordinator: Option<&str>) -> PathBuf {
    folder.join(match coordinator {
        Some(given) => format!("login-{}.key", known_by(given)),
        None => "login.key".to_owned(),
    })
}

/// Where the route that last reached a coordinator's game servers is kept, beside the
/// login.
pub fn route_file(folder: &Path, coordinator: &str) -> PathBuf {
    folder.join(format!("route-{}", known_by(coordinator)))
}

/// What a coordinator is known by, as a file's name may have it. A friend's game is known
/// by the fingerprint in its join code, wherever it is.
fn known_by(coordinator: &str) -> String {
    plain(match coordinator.split_once("://") {
        Some((_, address)) => address.trim_end_matches('/'),
        None => coordinator
            .split_once('/')
            .map_or(coordinator, |(_, print)| print),
    })
}

/// A name as a file may have it.
fn plain(name: &str) -> String {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    name.chars()
        .map(|c| if fits(c) { c } else { '_' })
        .collect()
}

/// What the player is told when no folder can be found.
pub const NOWHERE: &str = "there is no folder to save in: give one with `--save`";

/// A folder of the user's own application data.
pub fn in_user_data(folder: impl AsRef<Path>) -> Result<PathBuf, String> {
    placewright_store::save_folder(folder).ok_or_else(|| NOWHERE.to_owned())
}

/// Where a player joining a coordinator keeps its guest key when no folder is
/// given: the user's own application data, in `PlaceWright`, in a folder named for
/// the coordinator's host and port.
pub fn joined_folder(coordinator: &str) -> Result<PathBuf, String> {
    let name = plain(coordinator.split("://").last().unwrap_or_default());
    in_user_data(Path::new("PlaceWright").join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_coordinator_has_a_login_of_its_own() {
        let name = |of: Option<&str>| {
            let file = login_file(Path::new("save"), of);
            file.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(name(None), "login.key");
        let address = name(Some("https://play.example.com:50000/"));
        assert_eq!(address, "login-play.example.com_50000.key");
        let friend = "login-k3vq-9xme-2hdp-7wta.key";
        for at in ["192.168.1.20:51234", "192.168.1.9:4"] {
            let code = format!("{at}/k3vq-9xme-2hdp-7wta");
            assert_eq!(name(Some(&code)), friend);
        }
    }

    #[test]
    fn a_look_is_kept_in_the_save_folder() {
        let group = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tmp");
        let folder = Path::new(group).join(format!("look-{}", std::process::id()));
        assert_eq!(look(&folder), None);
        keep_look(&folder, "hair=-101").unwrap();
        assert_eq!(look(&folder).as_deref(), Some("hair=-101"));
        std::fs::write(folder.join(LOOK), "x".repeat(5000)).unwrap();
        assert_eq!(look(&folder), None, "it is none of ours");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
