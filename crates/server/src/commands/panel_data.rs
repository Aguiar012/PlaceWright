//! Which of the game's own records the admin panel reads, chosen at startup as a game
//! server's are: the save folder's files, or the databases that many machines share. Nothing
//! is opened until the panel asks.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use placewright_admin::{Kept, Opens};
use placewright_netstore::PostgresUserRecords;
use placewright_roles::UserRecords;
use placewright_store::SqliteUserRecords;

/// What is chosen among.
pub struct Sources<'a> {
    pub save: &'a Path,
    pub users_url: Option<String>,
}

pub fn kept(sources: Sources) -> Kept {
    let folder: PathBuf = sources.save.to_path_buf();
    let people: Opens<dyn UserRecords> = match sources.users_url {
        Some(url) => Arc::new(move || Ok(Box::new(PostgresUserRecords::connect(&url)?))),
        None => Arc::new(move || Ok(Box::new(SqliteUserRecords::open_in(&folder)?))),
    };
    Kept { people }
}
