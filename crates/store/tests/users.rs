//! The user records in a SQLite file.

use placewright_roles::{conformance, Credential, GuestPublicKey, UserRecords};
use placewright_store::SqliteUserRecords;

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("placewright-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn sqlite_user_records_pass_the_checks_of_every_store() {
    let folder = folder("users");
    conformance::user_records(&mut SqliteUserRecords::open_in(&folder).unwrap());
    // They are in the file, for the next run.
    let mut again = SqliteUserRecords::open_in(&folder).unwrap();
    let guest = Credential::GuestKey(GuestPublicKey([7; 32]));
    assert_eq!(again.user_for(&guest).unwrap().name, "Guest1");
    drop(again);
    let _ = std::fs::remove_dir_all(&folder);
}
