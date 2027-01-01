//! Which of the game's own records the admin panel reads, chosen at startup as a game
//! server's are: the save folder's files, or the databases that many machines share. Nothing
//! is opened until the panel asks.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use placewright_admin::{Kept, Opens};
use placewright_netstore::{PostgresDataStore, PostgresUserRecords};
use placewright_pack::ids;
use placewright_roles::{DataStore, GameId, Goods, UserRecords};
use placewright_store::{SqliteDataStore, SqliteUserRecords};

use crate::commands::pack;

/// What is chosen among.
pub struct Sources<'a> {
    pub game: GameId,
    /// The place or server pack, for the names of what it sells.
    pub place: Option<&'a Path>,
    pub save: &'a Path,
    pub users_url: Option<String>,
    pub data_url: Option<String>,
    /// Whether the game servers keep their data in this save folder when there is no
    /// `data_url`. Those of other machines do not.
    pub servers_save_here: bool,
}

pub fn kept(sources: Sources) -> Kept {
    let save: PathBuf = sources.save.to_path_buf();
    let folder = save.clone();
    let people: Opens<dyn UserRecords> = match sources.users_url {
        Some(url) => Arc::new(move || Ok(Box::new(PostgresUserRecords::connect(&url)?))),
        None => Arc::new(move || Ok(Box::new(SqliteUserRecords::open_in(&folder)?))),
    };
    let words = |error: placewright_roles::DataError| error.to_string();
    let data: Option<Opens<dyn DataStore>> = match sources.data_url {
        Some(url) => Some(Arc::new(move || {
            Ok(Box::new(PostgresDataStore::connect(&url).map_err(words)?))
        })),
        None if sources.servers_save_here => Some(Arc::new(move || {
            Ok(Box::new(SqliteDataStore::open_in(&save).map_err(words)?))
        })),
        None => None,
    };
    let providers = placewright_payments::providers().iter();
    Kept {
        game: sources.game,
        people,
        data,
        providers: providers
            .map(|one| (one.name().to_owned(), one.title().to_owned()))
            .collect(),
        items: sources.place.map(items_of).unwrap_or_default(),
    }
}

/// What the server pack in `folder` sells, by name; nothing for a place file.
fn items_of(folder: &Path) -> Vec<(Goods, i64, String)> {
    let Some(bytes) = pack::read_of(folder, ids::DETAILS) else {
        return Vec::new();
    };
    let Ok(details) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Vec::new();
    };
    let list = |part: &str, goods: Goods| {
        let items = details[part].as_object().into_iter().flatten();
        let named = items.filter_map(move |(id, item)| {
            let name = item["Name"].as_str()?.to_owned();
            Some((goods, id.parse().ok()?, name))
        });
        named.collect::<Vec<_>>()
    };
    [
        list("Products", Goods::Product),
        list("Passes", Goods::Pass),
    ]
    .concat()
}
