//! What is written down: every attempt to sign in and every change, with its address, for
//! 90 days; and what wrong passwords hold against an address.

use sqlx::Row;

use super::{Result, Store};
use crate::attempts::{Held, DAY_MS, HOUR_MS};

/// How long a line is kept.
const KEPT_FOR_MS: i64 = 90 * DAY_MS;
/// The most attempts kept: a flood of them from many addresses must not fill the disk.
const MOST_ATTEMPTS: i64 = 50_000;

/// What became of an attempt to sign in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    SignedIn,
    Wrong,
    /// Its address is not one of those allowed.
    NotAllowed,
    /// Its address gave too many wrong passwords.
    MustWait,
    /// All addresses together had tried too often.
    FullHour,
}

impl Outcome {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Outcome::SignedIn => "signed-in",
            Outcome::Wrong => "wrong",
            Outcome::NotAllowed => "not-allowed",
            Outcome::MustWait => "must-wait",
            Outcome::FullHour => "full-hour",
        }
    }

    /// Whether the password was looked at.
    fn was_tried(self) -> bool {
        matches!(self, Outcome::SignedIn | Outcome::Wrong)
    }
}

/// A line of the record: when, from where, what, and how often.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub ms: i64,
    pub address: String,
    pub what: String,
    pub times: i64,
}

impl Store {
    /// Writes an attempt down. One refused unheard, like the last of its address within
    /// an hour, adds one to that line.
    pub(crate) async fn add_attempt(
        &self,
        address: &str,
        network: &str,
        outcome: Outcome,
        now: i64,
    ) -> Result<()> {
        let mut file = self.file().await;
        if !outcome.was_tried() {
            let more = sqlx::query(
                "UPDATE attempts SET times = times + 1 WHERE id =
                 (SELECT max(id) FROM attempts WHERE network = ? AND outcome = ? AND ms > ?)",
            )
            .bind(network)
            .bind(outcome.word())
            .bind(now - HOUR_MS)
            .execute(&mut *file)
            .await?;
            if more.rows_affected() > 0 {
                return Ok(());
            }
        }
        sqlx::query(
            "INSERT INTO attempts (ms, address, network, outcome, times) VALUES (?, ?, ?, ?, 1)",
        )
        .bind(now)
        .bind(address)
        .bind(network)
        .bind(outcome.word())
        .execute(&mut *file)
        .await
        .map(drop)
    }

    /// How many passwords were looked at since then, from anywhere.
    pub(crate) async fn tried_since(&self, since: i64) -> Result<i64> {
        sqlx::query(
            "SELECT count(*) FROM attempts
             WHERE ms > ? AND outcome IN ('signed-in', 'wrong')",
        )
        .bind(since)
        .fetch_one(&mut *self.file().await)
        .await?
        .try_get(0)
    }

    /// Whether the admin signed in from there since then.
    pub(crate) async fn signed_in_since(&self, network: &str, since: i64) -> Result<bool> {
        let found = sqlx::query(
            "SELECT 1 FROM attempts
             WHERE network = ? AND outcome = 'signed-in' AND ms > ? LIMIT 1",
        )
        .bind(network)
        .bind(since)
        .fetch_optional(&mut *self.file().await)
        .await?;
        Ok(found.is_some())
    }

    /// What is held against an address.
    pub(crate) async fn held(&self, network: &str) -> Result<Held> {
        let row = sqlx::query("SELECT wrong, waits, until_ms, last_ms FROM held WHERE network = ?")
            .bind(network)
            .fetch_optional(&mut *self.file().await)
            .await?;
        let Some(row) = row else {
            return Ok(Held::default());
        };
        Ok(Held {
            wrong: row.try_get("wrong")?,
            waits: row.try_get("waits")?,
            until: row.try_get("until_ms")?,
            last: row.try_get("last_ms")?,
        })
    }

    pub(crate) async fn set_held(&self, network: &str, held: Held) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO held (network, wrong, waits, until_ms, last_ms)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(network)
        .bind(held.wrong)
        .bind(held.waits)
        .bind(held.until)
        .bind(held.last)
        .execute(&mut *self.file().await)
        .await
        .map(drop)
    }

    /// Writes down what was done.
    pub(crate) async fn add_action(&self, address: &str, action: &str, now: i64) -> Result<()> {
        sqlx::query("INSERT INTO actions (ms, address, action) VALUES (?, ?, ?)")
            .bind(now)
            .bind(address)
            .bind(action)
            .execute(&mut *self.file().await)
            .await
            .map(drop)
    }

    /// The last attempts, the newest first; what of each is its [`Outcome::word`].
    pub(crate) async fn attempts(&self, most: i64) -> Result<Vec<Line>> {
        let rows = sqlx::query(
            "SELECT ms, address, outcome AS what, times FROM attempts ORDER BY id DESC LIMIT ?",
        )
        .bind(most)
        .fetch_all(&mut *self.file().await)
        .await?;
        rows.iter().map(line).collect()
    }

    /// What was done last, the newest first.
    pub(crate) async fn actions(&self, most: i64) -> Result<Vec<Line>> {
        let rows = sqlx::query(
            "SELECT ms, address, action AS what, 1 AS times FROM actions ORDER BY id DESC LIMIT ?",
        )
        .bind(most)
        .fetch_all(&mut *self.file().await)
        .await?;
        rows.iter().map(line).collect()
    }

    /// Lets go of what has been kept long enough.
    pub(crate) async fn forget_old(&self, now: i64) -> Result<()> {
        let mut file = self.file().await;
        let old = now - KEPT_FOR_MS;
        for statement in [
            "DELETE FROM attempts WHERE ms <= ?",
            "DELETE FROM actions WHERE ms <= ?",
            "DELETE FROM held WHERE last_ms <= ?",
        ] {
            sqlx::query(statement).bind(old).execute(&mut *file).await?;
        }
        sqlx::query(
            "DELETE FROM attempts WHERE outcome NOT IN ('signed-in', 'wrong')
             AND id <= (SELECT max(id) FROM attempts) - ?",
        )
        .bind(MOST_ATTEMPTS)
        .execute(&mut *file)
        .await
        .map(drop)
    }
}

fn line(row: &sqlx::sqlite::SqliteRow) -> Result<Line> {
    Ok(Line {
        ms: row.try_get("ms")?,
        address: row.try_get("address")?,
        what: row.try_get("what")?,
        times: row.try_get("times")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::with_store;

    #[test]
    fn a_line_is_kept_for_90_days() {
        with_store("record", |store| async move {
            store
                .add_attempt("a", "a", Outcome::Wrong, 1000)
                .await
                .unwrap();
            store.add_action("a", "did it", 1000).await.unwrap();
            store.forget_old(999 + KEPT_FOR_MS).await.unwrap();
            assert_eq!(store.attempts(9).await.unwrap().len(), 1);
            assert_eq!(store.actions(9).await.unwrap()[0].what, "did it");
            store.forget_old(1000 + KEPT_FOR_MS).await.unwrap();
            assert!(store.attempts(9).await.unwrap().is_empty());
            assert!(store.actions(9).await.unwrap().is_empty());
        });
    }

    #[test]
    fn what_is_refused_unheard_is_one_line_an_hour_and_does_not_fill_the_hour() {
        with_store("refused", |store| async move {
            for _ in 0..5 {
                store
                    .add_attempt("a", "a", Outcome::MustWait, 10)
                    .await
                    .unwrap();
            }
            store
                .add_attempt("a", "a", Outcome::Wrong, 10)
                .await
                .unwrap();
            store
                .add_attempt("a", "a", Outcome::SignedIn, 11)
                .await
                .unwrap();
            let lines = store.attempts(9).await.unwrap();
            assert_eq!(lines.len(), 3);
            assert_eq!(lines[2].times, 5);
            assert_eq!(store.tried_since(0).await.unwrap(), 2);
            assert_eq!(store.tried_since(10).await.unwrap(), 1);
            assert!(store.signed_in_since("a", 10).await.unwrap());
            assert!(!store.signed_in_since("a", 11).await.unwrap());
            assert!(!store.signed_in_since("b", 0).await.unwrap());
        });
    }
}
