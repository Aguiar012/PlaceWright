//! The identity role's user records in a SQLite file of their own.
//!
//! [`UserRecords`] is asked at login and by the admin's panel, never in a game's frame, so a
//! call waits for its answer. The waiting is here, behind the trait: the store has a thread of
//! its own that owns a current-thread `tokio` runtime and the connection, as the data
//! store does, so a caller inside a runtime of its own can use it too (from a thread
//! where blocking is allowed).

use std::path::{Path, PathBuf};

use placewright_datasql::{come_back, only_reads, people, People, Query};
use placewright_native::files::make_folder;
use placewright_native::worker::UserWorker;
use placewright_roles::{Credential, UserAsk, UserId, UserRecord, UserRecords, UserReply};
use sqlx::sqlite::SqliteRow;
use sqlx::{Connection, Row, SqliteConnection};

use crate::data::ready;
use crate::sqlite::{not_opened, run_on_file, Schema};

/// The file name of the user records in a folder.
pub const USERS_FILE_NAME: &str = "users.sqlite";

/// Every user, with when they were here, every credential attached to one, the hash of each
/// email's password, the hash of each session's token, the bans, and what is left of the users
/// who were deleted. `AUTOINCREMENT` makes SQLite
/// never give an id twice, even after the user with the highest is removed.
const SCHEMA: Schema = Schema {
    steps: &[
        "
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    display_name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS credentials (
    kind TEXT NOT NULL,
    id BLOB NOT NULL,
    user INTEGER NOT NULL REFERENCES users (id),
    PRIMARY KEY (kind, id)
) WITHOUT ROWID;
PRAGMA user_version = 1;
",
        "
CREATE TABLE IF NOT EXISTS passwords (
    email TEXT NOT NULL PRIMARY KEY,
    hash TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sessions (
    hash BLOB NOT NULL PRIMARY KEY,
    user INTEGER NOT NULL REFERENCES users (id),
    expires_ms INTEGER NOT NULL
) WITHOUT ROWID;
PRAGMA user_version = 2;
",
        // When someone was first and last here is 0 until they next come.
        "
ALTER TABLE users ADD COLUMN first_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN last_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN last_address TEXT;
ALTER TABLE users ADD COLUMN played_ms INTEGER NOT NULL DEFAULT 0;
CREATE INDEX users_by_last ON users (last_ms, id);
CREATE INDEX credentials_by_user ON credentials (user);
CREATE TABLE bans (
    user_id INTEGER NOT NULL PRIMARY KEY REFERENCES users (id),
    until_ms INTEGER,
    told TEXT NOT NULL,
    note TEXT NOT NULL,
    made_ms INTEGER NOT NULL,
    address TEXT,
    address_until_ms INTEGER
);
CREATE INDEX bans_by_address ON bans (address) WHERE address IS NOT NULL;
PRAGMA user_version = 3;
",
        // When a session from before times were kept was begun is not known, which is 0.
        "
ALTER TABLE sessions ADD COLUMN begun_ms INTEGER NOT NULL DEFAULT 0;
CREATE INDEX sessions_by_user ON sessions (user);
CREATE TABLE kept_bans (
    login TEXT NOT NULL PRIMARY KEY,
    until_ms INTEGER,
    told TEXT NOT NULL,
    made_ms INTEGER NOT NULL,
    address TEXT,
    address_until_ms INTEGER
);
CREATE TABLE deletions (
    user_id INTEGER NOT NULL PRIMARY KEY,
    asked_ms INTEGER NOT NULL
);
CREATE TABLE erasures (
    user_id INTEGER NOT NULL,
    game INTEGER NOT NULL,
    passes INTEGER NOT NULL,
    next_ms INTEGER,
    entries_left INTEGER NOT NULL,
    PRIMARY KEY (user_id, game)
);
PRAGMA user_version = 4;
",
    ],
};

/// User records kept in one SQLite file. Ids count up from 1 and are never given
/// twice. It is `Send`. Dropping it waits for its thread to close the file.
pub struct SqliteUserRecords {
    worker: UserWorker,
    path: PathBuf,
}

impl SqliteUserRecords {
    /// Opens the records in a file, making the file and its schema if they are not
    /// there. The folder must exist. Waits for the file to be open.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_owned();
        let in_thread = path.clone();
        let worker = UserWorker::open("placewright-users", move |opened, requests| {
            run_on_file(&in_thread, &SCHEMA, opened, |runtime, connection| {
                requests.answer_each(|ask| {
                    runtime
                        .block_on(carry_out(connection, ask))
                        .map_err(|error| format!("the user records failed: {error}"))
                });
            });
        })
        .map_err(|error| {
            let thread = "the user records' thread";
            not_opened(&path, thread, "the thread stopped", error)
        })?;
        Ok(SqliteUserRecords { worker, path })
    }

    /// Opens the records in their file in a folder, making the folder if it is not
    /// there.
    pub fn open_in(folder: impl AsRef<Path>) -> Result<Self, String> {
        let folder = folder.as_ref();
        make_folder(folder)?;
        Self::open(folder.join(USERS_FILE_NAME))
    }

    /// The file the records are kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl UserRecords for SqliteUserRecords {
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String> {
        self.worker.ask(ask)
    }
}

/// A user's record in a row that has its columns.
fn record(row: &SqliteRow) -> Result<UserRecord, sqlx::Error> {
    Ok(UserRecord {
        user: UserId(row.try_get("id")?),
        name: row.try_get("name")?,
        display_name: row.try_get("display_name")?,
    })
}

/// Does one thing asked, in one write transaction, so that two connections cannot both
/// make a user for the same new credential.
async fn carry_out(
    connection: &mut SqliteConnection,
    ask: UserAsk,
) -> Result<UserReply, sqlx::Error> {
    // Another's write holds up no reading, and reading holds up no write.
    if only_reads(&ask) {
        let reply = people(&mut Users(connection), &ask).await?;
        return Ok(reply.unwrap_or(UserReply::Done));
    }
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let reply = match ask {
        UserAsk::Find { credential, given } => {
            let found = find(&mut transaction, &credential).await?;
            UserReply::User(Some(match (found, given) {
                (None, given) => add(&mut transaction, &credential, given.as_deref()).await?,
                (Some(user), Some(given)) if user.name != given => {
                    rename(&mut transaction, user.user, &given, &given).await?;
                    UserRecord {
                        user: user.user,
                        name: given.clone(),
                        display_name: given,
                    }
                }
                (Some(user), _) => user,
            }))
        }
        UserAsk::Register { email, hash, name } => {
            let credential = Credential::Email(email.clone());
            if find(&mut transaction, &credential).await?.is_some() {
                UserReply::User(None)
            } else {
                sqlx::query("INSERT INTO passwords (email, hash) VALUES (?, ?)")
                    .bind(&email)
                    .bind(&hash)
                    .execute(&mut *transaction)
                    .await?;
                UserReply::User(Some(add(&mut transaction, &credential, Some(&name)).await?))
            }
        }
        UserAsk::Password { email } => {
            let user = find(&mut transaction, &Credential::Email(email.clone())).await?;
            let hash = sqlx::query("SELECT hash FROM passwords WHERE email = ?")
                .bind(&email)
                .fetch_optional(&mut *transaction)
                .await?;
            match (user, hash) {
                (Some(user), Some(row)) => UserReply::Password(user, row.try_get(0)?),
                _ => UserReply::User(None),
            }
        }
        UserAsk::Keep {
            session,
            user,
            now_ms,
            expires_ms,
        } => {
            sqlx::query("DELETE FROM sessions WHERE expires_ms <= ?")
                .bind(now_ms as i64)
                .execute(&mut *transaction)
                .await?;
            sqlx::query(
                "INSERT INTO sessions (hash, user, expires_ms, begun_ms) VALUES (?, ?, ?, ?)",
            )
            .bind(&session[..])
            .bind(user.0)
            .bind(expires_ms as i64)
            .bind(now_ms as i64)
            .execute(&mut *transaction)
            .await?;
            UserReply::Done
        }
        UserAsk::Renew {
            session,
            now_ms,
            expires_ms,
        } => {
            sqlx::query("UPDATE sessions SET expires_ms = ? WHERE hash = ? AND expires_ms > ?")
                .bind(expires_ms as i64)
                .bind(&session[..])
                .bind(now_ms as i64)
                .execute(&mut *transaction)
                .await?;
            let row = sqlx::query(
                "SELECT users.id, users.name, users.display_name FROM sessions
                 JOIN users ON users.id = sessions.user
                 WHERE sessions.hash = ? AND sessions.expires_ms > ?",
            )
            .bind(&session[..])
            .bind(now_ms as i64)
            .fetch_optional(&mut *transaction)
            .await?;
            UserReply::User(row.as_ref().map(record).transpose()?)
        }
        UserAsk::Holder(credential) => UserReply::User(find(&mut transaction, &credential).await?),
        UserAsk::Fresh {
            session,
            since_ms,
            now_ms,
        } => {
            let row = sqlx::query(
                "SELECT users.id, users.name, users.display_name FROM sessions
                 JOIN users ON users.id = sessions.user
                 WHERE sessions.hash = $1 AND sessions.expires_ms > $2
                   AND sessions.begun_ms >= $3",
            )
            .bind(&session[..])
            .bind(now_ms as i64)
            .bind(since_ms as i64)
            .fetch_optional(&mut *transaction)
            .await?;
            UserReply::User(row.as_ref().map(record).transpose()?)
        }
        UserAsk::End { session } => {
            sqlx::query("DELETE FROM sessions WHERE hash = ?")
                .bind(&session[..])
                .execute(&mut *transaction)
                .await?;
            UserReply::Done
        }
        other => {
            let reply = people(&mut Users(&mut transaction), &other).await?;
            reply.unwrap_or(UserReply::Done)
        }
    };
    transaction.commit().await?;
    Ok(reply)
}

/// The user a credential is attached to.
async fn find(
    connection: &mut SqliteConnection,
    credential: &Credential,
) -> Result<Option<UserRecord>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT users.id, users.name, users.display_name FROM credentials
         JOIN users ON users.id = credentials.user
         WHERE credentials.kind = ? AND credentials.id = ?",
    )
    .bind(credential.kind())
    .bind(credential.id())
    .fetch_optional(connection)
    .await?;
    row.as_ref().map(record).transpose()
}

/// A new user with a credential.
async fn add(
    connection: &mut SqliteConnection,
    credential: &Credential,
    given: Option<&str>,
) -> Result<UserRecord, sqlx::Error> {
    // The id is known only once the row is in, and a name may be made from it.
    let id: i64 =
        sqlx::query("INSERT INTO users (name, display_name) VALUES ('', '') RETURNING id")
            .fetch_one(&mut *connection)
            .await?
            .try_get(0)?;
    let user = UserId(id);
    let (name, display_name) = credential.new_user_names(user, given);
    rename(connection, user, &name, &display_name).await?;
    sqlx::query("INSERT INTO credentials (kind, id, user) VALUES (?, ?, ?)")
        .bind(credential.kind())
        .bind(credential.id())
        .bind(id)
        .execute(&mut *connection)
        .await?;
    come_back(&mut Users(connection), credential, user).await?;
    Ok(UserRecord {
        user,
        name,
        display_name,
    })
}

async fn rename(
    connection: &mut SqliteConnection,
    user: UserId,
    name: &str,
    display_name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET name = ?, display_name = ? WHERE id = ?")
        .bind(name)
        .bind(display_name)
        .bind(user.0)
        .execute(connection)
        .await?;
    Ok(())
}

/// The users of an open file, as what is kept of them is asked after.
struct Users<'c>(&'c mut SqliteConnection);

impl People for Users<'_> {
    type Row = SqliteRow;
    type Error = sqlx::Error;

    const PLACE_OF: &'static str = "instr";
    const WAYS: &'static str =
        "(SELECT group_concat(kind, ',') FROM credentials WHERE user = users.id)";
    const USER: &'static str = "user";
    const ID_IN_HEX: &'static str = "hex(id)";
    // A write transaction has the whole file.
    const HOLD: &'static str = "";

    async fn rows(&mut self, query: Query) -> Result<Vec<SqliteRow>, sqlx::Error> {
        ready(query).fetch_all(&mut *self.0).await
    }

    fn number(row: &SqliteRow, column: &str) -> Result<i64, sqlx::Error> {
        row.try_get(column)
    }

    fn maybe_number(row: &SqliteRow, column: &str) -> Result<Option<i64>, sqlx::Error> {
        row.try_get(column)
    }

    fn text(row: &SqliteRow, column: &str) -> Result<String, sqlx::Error> {
        row.try_get(column)
    }

    fn maybe_text(row: &SqliteRow, column: &str) -> Result<Option<String>, sqlx::Error> {
        row.try_get(column)
    }
}
