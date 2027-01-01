//! The admin's user name and password, and the limits a sign-in is held to.

use sqlx::{Connection as _, Row};

use super::{Result, Store, IMMEDIATE};
use crate::address::Allowed;

const MINUTE_MS: i64 = 60_000;

/// Who the admin is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Login {
    pub name: String,
    pub hash: String,
}

/// What Admin access can change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// How many wrong passwords an address has before it waits.
    pub tries: i64,
    /// How long it waits, the first time.
    pub wait_ms: i64,
    /// A session ends after as long with nothing done.
    pub idle_ms: i64,
    /// A session ends after as long in any case.
    pub life_ms: i64,
    pub allowed: Allowed,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            tries: 5,
            wait_ms: 15 * MINUTE_MS,
            idle_ms: 30 * MINUTE_MS,
            life_ms: 12 * 60 * MINUTE_MS,
            allowed: Allowed::default(),
        }
    }
}

impl Store {
    /// The admin's user name and hash, once there is a password.
    pub(crate) async fn login(&self) -> Result<Option<Login>> {
        let row = sqlx::query("SELECT name, hash FROM login")
            .fetch_optional(&mut *self.file().await)
            .await?;
        row.map(|row| {
            Ok(Login {
                name: row.try_get("name")?,
                hash: row.try_get("hash")?,
            })
        })
        .transpose()
    }

    /// Sets the user name and the password's hash, and ends every session.
    pub(crate) async fn set_login(&self, name: &str, hash: &str) -> Result<()> {
        let mut file = self.file().await;
        let mut transaction = file.begin_with(IMMEDIATE).await?;
        sqlx::query("INSERT OR REPLACE INTO login (only, name, hash) VALUES (1, ?, ?)")
            .bind(name)
            .bind(hash)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM sessions")
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await
    }

    pub(crate) async fn limits(&self) -> Result<Limits> {
        let row = sqlx::query("SELECT tries, wait_ms, idle_ms, life_ms, allowed FROM limits")
            .fetch_optional(&mut *self.file().await)
            .await?;
        let Some(row) = row else {
            return Ok(Limits::default());
        };
        let allowed: String = row.try_get("allowed")?;
        Ok(Limits {
            tries: row.try_get("tries")?,
            wait_ms: row.try_get("wait_ms")?,
            idle_ms: row.try_get("idle_ms")?,
            life_ms: row.try_get("life_ms")?,
            // A list that cannot be read lets nobody in by accident.
            allowed: Allowed::parse(&allowed).map_err(sqlx::Error::Protocol)?,
        })
    }

    pub(crate) async fn set_limits(&self, limits: &Limits) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO limits (only, tries, wait_ms, idle_ms, life_ms, allowed)
             VALUES (1, ?, ?, ?, ?, ?)",
        )
        .bind(limits.tries)
        .bind(limits.wait_ms)
        .bind(limits.idle_ms)
        .bind(limits.life_ms)
        .bind(limits.allowed.to_string())
        .execute(&mut *self.file().await)
        .await
        .map(drop)
    }
}
