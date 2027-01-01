//! Which versions of the game's saved data were written from this panel. It is kept for as
//! long as the file is, as the latest version of an entry may be of any age; but not what is about a deleted user.

use sqlx::{Connection as _, Row};

use super::{Result, Store, IMMEDIATE};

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

    /// Takes users who were deleted out of the file: the entries with their number in the
    /// name, and their names in the record of what was done.
    pub(crate) async fn forget_users(&self, users: &[i64]) -> Result<()> {
        if users.is_empty() {
            return Ok(());
        }
        let mut file = self.file().await;
        let mut transaction = file.begin_with(IMMEDIATE).await?;
        let rows = sqlx::query("SELECT DISTINCT entry FROM edits")
            .fetch_all(&mut *transaction)
            .await?;
        for row in rows {
            let entry: String = row.try_get(0)?;
            if users.iter().any(|user| has_number(&entry, *user)) {
                sqlx::query("DELETE FROM edits WHERE entry = ?")
                    .bind(entry)
                    .execute(&mut *transaction)
                    .await?;
            }
        }
        let rows = sqlx::query("SELECT id, action FROM actions WHERE action LIKE '%(user %'")
            .fetch_all(&mut *transaction)
            .await?;
        for row in rows {
            let action: String = row.try_get(1)?;
            let nameless = users.iter().find_map(|user| without_name(&action, *user));
            if let Some(nameless) = nameless {
                sqlx::query("UPDATE actions SET action = ? WHERE id = ?")
                    .bind(nameless)
                    .bind(row.try_get::<i64, _>(0)?)
                    .execute(&mut *transaction)
                    .await?;
            }
        }
        transaction.commit().await
    }
}

/// Whether a text has a number in it that is no part of a longer one.
fn has_number(text: &str, number: i64) -> bool {
    let number = number.to_string();
    text.split(|letter: char| !letter.is_ascii_digit())
        .any(|digits| digits == number)
}

/// What comes before a player's name in the record of what was done to them: see
/// `screens/players.rs`.
const DONE_TO: [&str; 3] = ["Kicked ", "Banned ", "Lifted the ban of "];

/// A line of what was done to a player with their number alone in place of their name too;
/// `None` if it is of no such player.
fn without_name(action: &str, user: i64) -> Option<String> {
    let (before, after) = action.split_once(&format!(" (user {user})"))?;
    let done = DONE_TO.iter().find(|done| before.starts_with(**done));
    let done = done.copied().unwrap_or_default();
    Some(format!("{done}user {user}{after}"))
}

#[cfg(test)]
mod tests {
    use crate::store::tests::with_store;

    #[test]
    fn a_deleted_user_is_taken_out_of_what_was_done() {
        with_store("users", |store| async move {
            for entry in ["Save/Player_12", "Save/Player_123", "Save/Map"] {
                store.add_edit(entry, 1).await.unwrap();
            }
            for action in [
                "Kicked Ada B (user 12): \"Bye\"",
                "Lifted the ban of Ada B (user 12)",
                "Banned Bob (user 123) for good",
                "Ada B (user 12) is banned and could not be disconnected: it is gone",
            ] {
                store.add_action("a", action, 1).await.unwrap();
            }
            store.forget_users(&[12, 7]).await.unwrap();
            let actions = store.actions(9).await.unwrap();
            let actions: Vec<_> = actions.iter().rev().map(|line| &*line.what).collect();
            assert_eq!(
                actions,
                [
                    "Kicked user 12: \"Bye\"",
                    "Lifted the ban of user 12",
                    "Banned Bob (user 123) for good",
                    "user 12 is banned and could not be disconnected: it is gone",
                ]
            );
            assert!(store.edits("Save/Player_12").await.unwrap().is_empty());
            for entry in ["Save/Player_123", "Save/Map"] {
                assert_eq!(store.edits(entry).await.unwrap(), [1]);
            }
        });
    }
}
