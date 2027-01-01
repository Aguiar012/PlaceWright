//! The identity role's user records in Postgres, so that coordinators and agents
//! on different machines share one set of users.
//!
//! Finding or making a credential's user is one transaction that first takes an
//! advisory lock named by the credential: two logins with the same new key, on any
//! machines, take turns, and the second finds the user the first made. Ids come from
//! a sequence, which never hands out a number twice.

use std::time::Duration;

use placewright_datasql::{come_back, only_reads, people, People, Query};
use placewright_native::worker::UserWorker;
use placewright_roles::{hex, Credential, UserAsk, UserId, UserRecord, UserRecords, UserReply};
use sqlx::postgres::{PgPool, PgRow};
use sqlx::{Connection, PgConnection, Row};

use crate::migrate::{describe, parse_url, plain, run_on_pool, wait_of};
use crate::postgres::ready;
use crate::{not_opened, NETWORK_TIMEOUT};

/// The name of the records' thread.
const THREAD: &str = "placewright-users";

const STEPS: &[&str] = &[
    "
CREATE SEQUENCE user_ids;
CREATE TABLE users (
    id bigint PRIMARY KEY,
    name text NOT NULL,
    display_name text NOT NULL
);
CREATE TABLE credentials (
    kind text NOT NULL,
    id bytea NOT NULL,
    user_id bigint NOT NULL REFERENCES users (id),
    PRIMARY KEY (kind, id)
);
",
    "
CREATE TABLE passwords (
    email text PRIMARY KEY,
    hash text NOT NULL
);
CREATE TABLE sessions (
    hash bytea PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users (id),
    expires_ms bigint NOT NULL
);
",
    // When someone was first and last here is 0 until they next come.
    "
ALTER TABLE users
    ADD COLUMN first_ms bigint NOT NULL DEFAULT 0,
    ADD COLUMN last_ms bigint NOT NULL DEFAULT 0,
    ADD COLUMN last_address text,
    ADD COLUMN played_ms bigint NOT NULL DEFAULT 0;
CREATE INDEX users_by_last ON users (last_ms, id);
CREATE INDEX credentials_by_user ON credentials (user_id);
CREATE TABLE bans (
    user_id bigint PRIMARY KEY REFERENCES users (id),
    until_ms bigint,
    told text NOT NULL,
    note text NOT NULL,
    made_ms bigint NOT NULL,
    address text,
    address_until_ms bigint
);
CREATE INDEX bans_by_address ON bans (address) WHERE address IS NOT NULL;
",
    // When a session from before times were kept was begun is not known, which is 0.
    "
ALTER TABLE sessions ADD COLUMN begun_ms bigint NOT NULL DEFAULT 0;
CREATE INDEX sessions_by_user ON sessions (user_id);
CREATE TABLE kept_bans (
    login text NOT NULL PRIMARY KEY,
    until_ms bigint,
    told text NOT NULL,
    made_ms bigint NOT NULL,
    address text,
    address_until_ms bigint
);
CREATE TABLE deletions (
    user_id bigint NOT NULL PRIMARY KEY,
    asked_ms bigint NOT NULL
);
CREATE TABLE erasures (
    user_id bigint NOT NULL,
    game bigint NOT NULL,
    passes bigint NOT NULL,
    next_ms bigint,
    entries_left bigint NOT NULL,
    PRIMARY KEY (user_id, game)
);
",
];

/// User records in a Postgres database. Ids count up from 1 and are never given
/// twice. It is `Send`. A call waits for its answer, at most about
/// [`NETWORK_TIMEOUT`] twice over when the database is down;
/// it is asked at login and by the admin's panel.
pub struct PostgresUserRecords {
    worker: UserWorker,
    place: String,
}

impl PostgresUserRecords {
    /// Connects to the database at a URL and makes or updates the schema, and waits
    /// for that.
    pub fn connect(url: &str) -> Result<Self, String> {
        Self::connect_within(url, NETWORK_TIMEOUT)
    }

    /// As [`connect`](Self::connect), waiting at most `wait` in place of
    /// [`NETWORK_TIMEOUT`], here and in each call.
    pub fn connect_within(url: &str, wait: Duration) -> Result<Self, String> {
        let options = parse_url(url)?;
        let place = describe(&options);
        let worker = UserWorker::open(THREAD, move |opened, requests| {
            run_on_pool(
                THREAD,
                options,
                wait,
                "users",
                STEPS,
                opened,
                |runtime, pool| {
                    requests.answer_each(|ask| runtime.block_on(answer(pool, ask)));
                },
            );
        })
        .map_err(|error| {
            let stopped = format!("cannot open {place}: the thread stopped");
            not_opened(THREAD, stopped, error)
        })?;
        Ok(PostgresUserRecords { worker, place })
    }

    /// Where the records are, without user or password.
    pub fn place(&self) -> &str {
        &self.place
    }
}

impl UserRecords for PostgresUserRecords {
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String> {
        self.worker.ask(ask)
    }
}

/// Does one thing asked in the time it is given.
async fn answer(pool: &PgPool, ask: UserAsk) -> Result<UserReply, String> {
    let wait = wait_of(pool);
    match tokio::time::timeout(wait * 2, carry_out(pool, ask)).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(error)) => Err(format!("the user records failed: {}", plain(&error, wait))),
        Err(_) => Err("the user records' database did not answer in time".to_owned()),
    }
}

/// The credential's name for its advisory lock: its kind and its bytes in hex.
fn lock_name(credential: &Credential) -> String {
    format!("{}:{}", credential.kind(), hex::encode(credential.id()))
}

/// A user's record in a row that has its columns.
fn record(row: &PgRow) -> Result<UserRecord, sqlx::Error> {
    Ok(UserRecord {
        user: UserId(row.try_get("id")?),
        name: row.try_get("name")?,
        display_name: row.try_get("display_name")?,
    })
}

/// Does one thing asked, in one transaction. What may make a user first takes the
/// credential's lock.
async fn carry_out(pool: &PgPool, ask: UserAsk) -> Result<UserReply, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    // One query, with no transaction around it: it is asked at every join.
    if only_reads(&ask) {
        let reply = people(&mut Users(&mut connection), &ask).await?;
        return Ok(reply.unwrap_or(UserReply::Done));
    }
    let mut transaction = connection.begin().await?;
    let attached = match &ask {
        UserAsk::Find { credential, .. } => Some(credential.clone()),
        UserAsk::Register { email, .. } => Some(Credential::Email(email.clone())),
        _ => None,
    };
    if let Some(credential) = attached {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(lock_name(&credential))
            .execute(&mut *transaction)
            .await?;
    }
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
                sqlx::query("INSERT INTO passwords (email, hash) VALUES ($1, $2)")
                    .bind(&email)
                    .bind(&hash)
                    .execute(&mut *transaction)
                    .await?;
                UserReply::User(Some(add(&mut transaction, &credential, Some(&name)).await?))
            }
        }
        UserAsk::Password { email } => {
            let user = find(&mut transaction, &Credential::Email(email.clone())).await?;
            let hash = sqlx::query("SELECT hash FROM passwords WHERE email = $1")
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
            sqlx::query("DELETE FROM sessions WHERE expires_ms <= $1")
                .bind(now_ms as i64)
                .execute(&mut *transaction)
                .await?;
            sqlx::query(
                "INSERT INTO sessions (hash, user_id, expires_ms, begun_ms)
                 VALUES ($1, $2, $3, $4)",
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
            sqlx::query("UPDATE sessions SET expires_ms = $1 WHERE hash = $2 AND expires_ms > $3")
                .bind(expires_ms as i64)
                .bind(&session[..])
                .bind(now_ms as i64)
                .execute(&mut *transaction)
                .await?;
            let row = sqlx::query(
                "SELECT users.id, users.name, users.display_name FROM sessions
                 JOIN users ON users.id = sessions.user_id
                 WHERE sessions.hash = $1 AND sessions.expires_ms > $2",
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
                 JOIN users ON users.id = sessions.user_id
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
            sqlx::query("DELETE FROM sessions WHERE hash = $1")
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
    connection: &mut PgConnection,
    credential: &Credential,
) -> Result<Option<UserRecord>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT users.id, users.name, users.display_name FROM credentials
         JOIN users ON users.id = credentials.user_id
         WHERE credentials.kind = $1 AND credentials.id = $2",
    )
    .bind(credential.kind())
    .bind(credential.id())
    .fetch_optional(connection)
    .await?;
    row.as_ref().map(record).transpose()
}

/// A new user with a credential.
async fn add(
    connection: &mut PgConnection,
    credential: &Credential,
    given: Option<&str>,
) -> Result<UserRecord, sqlx::Error> {
    let id: i64 = sqlx::query("SELECT nextval('user_ids')")
        .fetch_one(&mut *connection)
        .await?
        .try_get(0)?;
    let user = UserId(id);
    let (name, display_name) = credential.new_user_names(user, given);
    sqlx::query("INSERT INTO users (id, name, display_name) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&name)
        .bind(&display_name)
        .execute(&mut *connection)
        .await?;
    sqlx::query("INSERT INTO credentials (kind, id, user_id) VALUES ($1, $2, $3)")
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
    connection: &mut PgConnection,
    user: UserId,
    name: &str,
    display_name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET name = $1, display_name = $2 WHERE id = $3")
        .bind(name)
        .bind(display_name)
        .bind(user.0)
        .execute(connection)
        .await?;
    Ok(())
}

/// The users of an open database, as what is kept of them is asked after.
struct Users<'c>(&'c mut PgConnection);

impl People for Users<'_> {
    type Row = PgRow;
    type Error = sqlx::Error;

    const PLACE_OF: &'static str = "strpos";
    const WAYS: &'static str =
        "(SELECT string_agg(kind, ',') FROM credentials WHERE user_id = users.id)";
    const USER: &'static str = "user_id";
    const ID_IN_HEX: &'static str = "encode(id, 'hex')";
    // A session begun meanwhile waits for it, and then finds no user.
    const HOLD: &'static str = " FOR UPDATE";

    async fn rows(&mut self, query: Query) -> Result<Vec<PgRow>, sqlx::Error> {
        ready(query).fetch_all(&mut *self.0).await
    }

    fn number(row: &PgRow, column: &str) -> Result<i64, sqlx::Error> {
        row.try_get(column)
    }

    fn maybe_number(row: &PgRow, column: &str) -> Result<Option<i64>, sqlx::Error> {
        row.try_get(column)
    }

    fn text(row: &PgRow, column: &str) -> Result<String, sqlx::Error> {
        row.try_get(column)
    }

    fn maybe_text(row: &PgRow, column: &str) -> Result<Option<String>, sqlx::Error> {
        row.try_get(column)
    }
}
