//! The game key kept in a folder.

use placewright_http::{GameKey, GamePublicKey, PRIVATE_FILE, PUBLIC_FILE};

#[test]
fn a_key_is_made_once_and_kept() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("game-key");
    let _ = std::fs::remove_dir_all(&folder);
    let (first, made) = GameKey::load_or_make(&folder).unwrap();
    assert!(made);
    assert!(folder.join(PRIVATE_FILE).is_file());
    let (second, made) = GameKey::load_or_make(&folder).unwrap();
    assert!(!made);
    assert_eq!(first.public(), second.public());
    let written = std::fs::read_to_string(folder.join(PUBLIC_FILE)).unwrap();
    assert_eq!(written.trim(), first.public().to_string());
    let read = GamePublicKey::from_argument(folder.join(PUBLIC_FILE).to_str().unwrap());
    assert_eq!(read.as_ref(), Ok(first.public()));
    assert!(GamePublicKey::from_argument("no-such-file").is_err());
    // A key file that is not one is an error, not a new key.
    std::fs::write(folder.join(PRIVATE_FILE), "not a key").unwrap();
    assert!(GameKey::load_or_make(&folder).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A host may keep the key where the server cannot write: the public half is left alone
/// when it is right, and made again when it is lost or another's.
#[test]
fn a_public_half_that_is_right_is_not_written_again() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("game-key-read-only");
    let _ = std::fs::remove_dir_all(&folder);
    let (key, _) = GameKey::load_or_make(&folder).unwrap();
    let public = folder.join(PUBLIC_FILE);
    let read_only = |yes: bool| {
        let mut permissions = std::fs::metadata(&public).unwrap().permissions();
        permissions.set_readonly(yes);
        std::fs::set_permissions(&public, permissions).unwrap();
    };
    let before = std::fs::metadata(&public).unwrap().modified().unwrap();
    read_only(true);
    let (again, made) = GameKey::load_or_make(&folder).unwrap();
    assert!(!made && again.public() == key.public());
    let after = std::fs::metadata(&public).unwrap().modified().unwrap();
    assert_eq!(before, after);
    #[allow(clippy::permissions_set_readonly_false)]
    read_only(false);
    for lost in [None, Some("00ff\n")] {
        match lost {
            None => std::fs::remove_file(&public).unwrap(),
            Some(text) => std::fs::write(&public, text).unwrap(),
        }
        GameKey::load_or_make(&folder).unwrap();
        let read = GamePublicKey::from_argument(public.to_str().unwrap()).unwrap();
        assert!(read == *key.public());
    }
}
