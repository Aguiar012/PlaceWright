//! The user records in a SQLite file.

use placewright_roles::{conformance, Credential, NewBan, UserRecords};
use placewright_store::{SqliteUserRecords, USERS_FILE_NAME};
use sqlx::{ConnectOptions, Executor};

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
    let google = Credential::Google("76561190000000001".to_owned());
    assert_eq!(again.user_for(&google).unwrap().name, "Ada ✦");
    drop(again);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_users_of_an_older_file_are_kept() {
    let folder = folder("older-users");
    std::fs::create_dir_all(&folder).unwrap();
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(folder.join(USERS_FILE_NAME))
        .create_if_missing(true);
    let runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = { runtime }.build().unwrap();
    runtime.block_on(async {
        let mut old = options.connect().await.unwrap();
        old.execute(
            "CREATE TABLE users (
                id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                display_name TEXT NOT NULL
            );
            CREATE TABLE credentials (
                kind TEXT NOT NULL, id BLOB NOT NULL,
                user INTEGER NOT NULL REFERENCES users (id), PRIMARY KEY (kind, id)
            ) WITHOUT ROWID;
            CREATE TABLE passwords (
                email TEXT NOT NULL PRIMARY KEY, hash TEXT NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE sessions (
                hash BLOB NOT NULL PRIMARY KEY, user INTEGER NOT NULL REFERENCES users (id),
                expires_ms INTEGER NOT NULL
            ) WITHOUT ROWID;
            INSERT INTO users VALUES (7, 'Ada', 'Ada');
            INSERT INTO credentials VALUES ('steam', CAST('765' AS BLOB), 7);
            PRAGMA user_version = 2;",
        )
        .await
        .unwrap();
    });
    let mut records = SqliteUserRecords::open_in(&folder).unwrap();
    let ada = records
        .user_for(&Credential::Steam("765".to_owned()))
        .unwrap();
    assert_eq!((ada.user.0, ada.name.as_str()), (7, "Ada"));
    let person = records.person(ada.user).unwrap().unwrap();
    assert_eq!((person.last_ms, person.played_ms), (None, 0));
    assert_eq!(person.ways, ["steam"]);
    let ban = NewBan {
        user: ada.user,
        until_ms: None,
        told: String::new(),
        note: String::new(),
        address: true,
        now_ms: 1,
    };
    // Where they came from was not kept then.
    assert_eq!(records.ban(ban).unwrap().unwrap().address, None);
    drop(records);
    let mut again = SqliteUserRecords::open_in(&folder).unwrap();
    assert!(again.barred(ada.user, None, 2).unwrap().is_some());
    drop(again);
    let _ = std::fs::remove_dir_all(&folder);
}

/// A game opens its users twice as it starts, for who logs in and for who is deleted.
#[test]
fn a_new_file_is_opened_by_many_at_once() {
    for round in 0..20 {
        let folder = &folder(&format!("at-once-{round}"));
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(move || SqliteUserRecords::open_in(folder).unwrap());
            }
        });
    }
}
