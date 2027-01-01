//! Who is signed in. A session's token is kept as its hash alone, so a stolen file opens
//! nothing.

use sha2::{Digest, Sha256};
use sqlx::Row;

use super::{Limits, Result, Store};

/// How much later than last kept a session must be seen to be written again, which spares
/// the disk.
const SEEN_EVERY_MS: i64 = 10_000;

/// One that has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub hash: Vec<u8>,
    pub seen_ms: i64,
    pub address: String,
    pub browser: String,
}

/// What is kept of a token.
pub(crate) fn token_hash(token: &[u8]) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

/// What of `sessions` has not ended: three values to bind, [`since`]'s and the time now.
const LIVE: &str = "seen_ms > ? AND made_ms > ? AND made_ms <= ?";

/// Since when a session must have been seen, and made.
fn since(limits: &Limits, now: i64) -> (i64, i64) {
    (now - limits.idle_ms, now - limits.life_ms)
}

impl Store {
    pub(crate) async fn add_session(
        &self,
        token: &[u8],
        address: &str,
        browser: &str,
        now: i64,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO sessions (hash, made_ms, seen_ms, address, browser)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(token_hash(token))
        .bind(now)
        .bind(now)
        .bind(address)
        .bind(browser)
        .execute(&mut *self.file().await)
        .await
        .map(drop)
    }

    /// The hash of a token's session, if it has not ended. With `active` the admin did
    /// something, and it goes on from now.
    pub(crate) async fn session(
        &self,
        token: &[u8],
        limits: &Limits,
        now: i64,
        active: bool,
    ) -> Result<Option<Vec<u8>>> {
        let hash = token_hash(token);
        let (seen, made) = since(limits, now);
        let mut file = self.file().await;
        let sql = live("SELECT seen_ms FROM sessions WHERE hash = ? AND ");
        let found = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(&hash)
            .bind(seen)
            .bind(made)
            .bind(now)
            .fetch_optional(&mut *file)
            .await?;
        let Some(row) = found else {
            return Ok(None);
        };
        if active && now - row.try_get::<i64, _>("seen_ms")? > SEEN_EVERY_MS {
            sqlx::query("UPDATE sessions SET seen_ms = ? WHERE hash = ?")
                .bind(now)
                .bind(&hash)
                .execute(&mut *file)
                .await?;
        }
        Ok(Some(hash))
    }

    /// Every session that has not ended, the last seen first.
    pub(crate) async fn sessions(&self, limits: &Limits, now: i64) -> Result<Vec<Session>> {
        let (seen, made) = since(limits, now);
        let sql = live("SELECT hash, seen_ms, address, browser FROM sessions WHERE ")
            + " ORDER BY seen_ms DESC";
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(seen)
            .bind(made)
            .bind(now)
            .fetch_all(&mut *self.file().await)
            .await?;
        rows.iter()
            .map(|row| {
                Ok(Session {
                    hash: row.try_get("hash")?,
                    seen_ms: row.try_get("seen_ms")?,
                    address: row.try_get("address")?,
                    browser: row.try_get("browser")?,
                })
            })
            .collect()
    }

    pub(crate) async fn end_session(&self, hash: &[u8]) -> Result<()> {
        sqlx::query("DELETE FROM sessions WHERE hash = ?")
            .bind(hash)
            .execute(&mut *self.file().await)
            .await
            .map(drop)
    }

    /// Ends every session but one.
    pub(crate) async fn end_others(&self, hash: &[u8]) -> Result<()> {
        sqlx::query("DELETE FROM sessions WHERE hash <> ?")
            .bind(hash)
            .execute(&mut *self.file().await)
            .await
            .map(drop)
    }

    /// Lets go of the sessions that have ended.
    pub(crate) async fn forget_ended(&self, limits: &Limits, now: i64) -> Result<()> {
        let (seen, made) = since(limits, now);
        let sql = live("DELETE FROM sessions WHERE NOT (") + ")";
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(seen)
            .bind(made)
            .bind(now)
            .execute(&mut *self.file().await)
            .await
            .map(drop)
    }
}

/// A statement about the sessions that have not ended.
fn live(start: &str) -> String {
    format!("{start}{LIVE}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::with_store;

    const MINUTE: i64 = 60_000;

    #[test]
    fn a_session_ends_when_nothing_is_done_and_after_its_life_in_any_case() {
        with_store("sessions", |store| async move {
            let limits = Limits::default();
            let token = [7; 32];
            let start = 1_000_000_000;
            store
                .add_session(&token, "192.0.2.1", "Chrome", start)
                .await
                .unwrap();
            let asked = |now: i64, active: bool| {
                let (store, limits) = (&store, &limits);
                async move {
                    let found = store.session(&token, limits, now, active).await;
                    found.unwrap().is_some()
                }
            };
            assert!(asked(start + 20 * MINUTE, true).await);
            // What the page asks by itself does not keep it.
            assert!(asked(start + 49 * MINUTE, false).await);
            assert!(!asked(start + 50 * MINUTE, false).await);
            assert!(!asked(start + 50 * MINUTE, true).await);
            store
                .forget_ended(&limits, start + 50 * MINUTE)
                .await
                .unwrap();
            assert!(!asked(start + 21 * MINUTE, true).await);

            store
                .add_session(&token, "192.0.2.1", "Chrome", start)
                .await
                .unwrap();
            let life = 12 * 60;
            for minute in (20..life).step_by(20) {
                assert!(asked(start + minute * MINUTE, true).await, "{minute}");
            }
            assert!(!asked(start + life * MINUTE, true).await);
            // A token is not in the file, and another opens nothing.
            let kept = store.sessions(&limits, start + MINUTE).await.unwrap();
            assert_ne!(kept[0].hash, token);
            assert!(store
                .session(&[8; 32], &limits, start, true)
                .await
                .unwrap()
                .is_none());
        });
    }

    #[test]
    fn a_new_password_ends_every_session_and_the_others_can_be_ended() {
        with_store("others", |store| async move {
            let limits = Limits::default();
            for n in 1..=3 {
                store
                    .add_session(&[n; 32], "192.0.2.1", "", 5)
                    .await
                    .unwrap();
            }
            store.end_others(&token_hash(&[2; 32])).await.unwrap();
            let left = store.sessions(&limits, 5).await.unwrap();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].hash, token_hash(&[2; 32]));
            store.set_login("ada", "hash").await.unwrap();
            assert!(store.sessions(&limits, 5).await.unwrap().is_empty());
        });
    }
}
