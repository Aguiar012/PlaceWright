//! The panel's own file, `admin.sqlite` in the save folder. `admin set-password` writes it
//! from another process while the game runs, so what it holds is read at each request and
//! nothing of it is kept in memory.

mod edits;
mod login;
mod record;
mod samples;
mod sessions;

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use placewright_native::files;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Connection as _, Row};
use tokio::sync::{Mutex, MutexGuard};

pub(crate) use login::Limits;
pub(crate) use record::Outcome;
pub(crate) use samples::{Known, SourceKind};
pub(crate) use sessions::token_hash;

/// The file's name in the save folder.
pub const FILE_NAME: &str = "admin.sqlite";

/// The file, open.
pub(crate) type Connection = sqlx::SqliteConnection;

pub(crate) type Result<T> = std::result::Result<T, sqlx::Error>;

/// How long a write waits for the other process's write to end.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The tables, one step a version. A step that has been released is never changed.
const STEPS: &[&str] = &[
    "
CREATE TABLE login (
    only INTEGER PRIMARY KEY CHECK (only = 1),
    name TEXT NOT NULL,
    hash TEXT NOT NULL
);
CREATE TABLE limits (
    only INTEGER PRIMARY KEY CHECK (only = 1),
    tries INTEGER NOT NULL,
    wait_ms INTEGER NOT NULL,
    idle_ms INTEGER NOT NULL,
    life_ms INTEGER NOT NULL,
    allowed TEXT NOT NULL
);
CREATE TABLE sessions (
    hash BLOB NOT NULL PRIMARY KEY,
    made_ms INTEGER NOT NULL,
    seen_ms INTEGER NOT NULL,
    address TEXT NOT NULL,
    browser TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE attempts (
    id INTEGER PRIMARY KEY,
    ms INTEGER NOT NULL,
    address TEXT NOT NULL,
    network TEXT NOT NULL,
    outcome TEXT NOT NULL,
    times INTEGER NOT NULL
);
CREATE INDEX attempts_by_time ON attempts (ms);
CREATE INDEX attempts_by_network ON attempts (network, outcome, ms);
CREATE TABLE held (
    network TEXT NOT NULL PRIMARY KEY,
    wrong INTEGER NOT NULL,
    waits INTEGER NOT NULL,
    until_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE actions (
    id INTEGER PRIMARY KEY,
    ms INTEGER NOT NULL,
    address TEXT NOT NULL,
    action TEXT NOT NULL
);
CREATE INDEX actions_by_time ON actions (ms);
",
    "
CREATE TABLE edits (
    entry TEXT NOT NULL,
    version INTEGER NOT NULL,
    PRIMARY KEY (entry, version)
) WITHOUT ROWID;
",
    "
CREATE TABLE sources (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    started_ms INTEGER NOT NULL,
    UNIQUE (kind, name, started_ms)
);
CREATE TABLE samples (
    source INTEGER NOT NULL,
    ms INTEGER NOT NULL,
    players REAL,
    processor REAL,
    memory REAL,
    received REAL,
    sent REAL,
    steps REAL,
    slowest REAL,
    PRIMARY KEY (source, ms)
) WITHOUT ROWID;
",
];

/// The panel's file.
pub(crate) struct Store(Mutex<Connection>);

impl Store {
    /// Opens the file in `folder`, making it if it is not there.
    pub(crate) async fn open(folder: &Path) -> std::result::Result<Store, String> {
        let path = folder.join(FILE_NAME);
        let cannot =
            |why: &dyn std::fmt::Display| format!("cannot open `{}`: {why}", path.display());
        // Made first, for its owner alone; what SQLite keeps beside it is made alike.
        match files::write_secret(&path, b"") {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(cannot(&error)),
            _ => {}
        }
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .busy_timeout(BUSY_TIMEOUT);
        let opened = async {
            let mut connection = Connection::connect_with(&options).await?;
            create_tables(&mut connection).await?;
            Ok::<_, sqlx::Error>(connection)
        };
        let connection = opened.await.map_err(|error| cannot(&error))?;
        Ok(Store(Mutex::new(connection)))
    }

    /// The file, for one thing read or written. What takes several statements is one
    /// transaction, begun with [`IMMEDIATE`].
    pub(crate) async fn file(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().await
    }

    /// Closes the file, which puts all it holds in the one file.
    pub(crate) async fn close(self) {
        let _ = self.0.into_inner().close().await;
    }
}

/// How a transaction that writes begins: with the lock, so that it never has to be tried
/// again.
pub(crate) const IMMEDIATE: &str = "BEGIN IMMEDIATE";

/// Runs the steps the file has not run, and refuses a file of a newer program.
async fn create_tables(connection: &mut Connection) -> Result<()> {
    let mut transaction = connection.begin_with(IMMEDIATE).await?;
    let found: i64 = sqlx::query("PRAGMA user_version")
        .fetch_one(&mut *transaction)
        .await?
        .try_get(0)?;
    let known = STEPS.len() as i64;
    if found > known {
        return Err(sqlx::Error::Protocol(format!(
            "it is version {found}, newer than this program's {known}"
        )));
    }
    for step in STEPS.iter().skip(found.max(0) as usize) {
        sqlx::raw_sql(*step).execute(&mut *transaction).await?;
    }
    if found < known {
        // A pragma takes no value from outside its text.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "PRAGMA user_version = {known}"
        )))
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

#[cfg(test)]
pub(crate) mod tests {
    use std::future::Future;

    use super::*;

    /// Runs `check` on a new store in a folder of its own.
    pub(crate) fn with_store<F: Future<Output = ()>>(name: &str, check: impl FnOnce(Store) -> F) {
        let folder =
            std::env::temp_dir().join(format!("placewright-admin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async { check(Store::open(&folder).await.unwrap()).await });
        drop(runtime);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_file_is_opened_again_as_it_was() {
        let folder =
            std::env::temp_dir().join(format!("placewright-admin-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let store = Store::open(&folder).await.unwrap();
            store.set_login("ada", "hash").await.unwrap();
            store.close().await;
            let store = Store::open(&folder).await.unwrap();
            assert_eq!(store.login().await.unwrap().unwrap().name, "ada");
            store.close().await;
        });
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = std::fs::metadata(folder.join(FILE_NAME)).unwrap();
            assert_eq!(file.permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
