//! Which versions of the game's saved data were written from this panel. It is kept for as
//! long as the file is, as the latest version of an entry may be of any age.

use sqlx::Row;

use super::{Result, Store};

impl Store {
    /// Notes that a version of an entry was written here.
    pub(crate) async fn add_edit(&self, entry: &str, version: u64) -> Result<()> {
        sqlx::query("INSERT OR IGNORE INTO edits (entry, version) VALUES (?, ?)")
            .bind(entry)
            .bind(version as i64)
            .execute(&mut *self.file().await)
            .await
            .map(drop)
    }

    /// The versions of an entry that were written here.
    pub(crate) async fn edits(&self, entry: &str) -> Result<Vec<u64>> {
        let rows = sqlx::query("SELECT version FROM edits WHERE entry = ?")
            .bind(entry)
            .fetch_all(&mut *self.file().await)
            .await?;
        rows.iter()
            .map(|row| row.try_get::<i64, _>(0).map(|version| version as u64))
            .collect()
    }
}
