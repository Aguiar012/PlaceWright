//! Player data: what the game's scripts have saved, found by player or by store and key; its
//! older versions; and changing it. A change is written only over the version it was made
//! from. The engine's own stores are neither listed, read nor written here.

use std::future::Future;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_native::worker::ask_and_wait;
use placewright_roles::{
    is_engines, DataError, DataKey, DataReply, DataRequest, DataStore, Entry, FindPeople, Forget,
    ListKeys, ListKeysOf, ListStores, ListVersions, Sorted, UserId, Version, VersionInfo, Write,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ask::Ask;
use crate::guard::Admin;
use crate::panel::Shared;
use crate::query::Query;
use crate::refusal::Refusal;
use crate::{json as text, kick, wall_clock};

/// How many entries, stores or keys are given at once.
const PAGE: u32 = 50;
/// How many people a search gives.
const PEOPLE: u32 = 20;
/// How many older versions are given at once. Each is read whole, and may have 4 MB.
const VERSIONS: u32 = 20;
/// Finding a player's entries looks at every key of the game.
const FIND_WITHIN: Duration = Duration::from_secs(30);
/// How long the page waits to hear of a change, which goes on without it.
const CHANGE_WITHIN: Duration = Duration::from_secs(75);
/// The largest request that changes a value: 4 MB as it is kept is more with its lines, and
/// with each of its quotes written as two characters.
const MOST_BODY: usize = 24 * 1024 * 1024;
/// The scope of a store that is opened with none.
const DEFAULT_SCOPE: &str = "global";
/// The largest whole number an ordered store holds: the largest a script's number is exact at.
const MOST_RANK: i64 = 9_007_199_254_740_992;

pub(crate) fn routes() -> Router<Shared> {
    let large = || DefaultBodyLimit::max(MOST_BODY);
    Router::new()
        .route("/v1/admin/data", get(about))
        .route("/v1/admin/data/people", get(people))
        .route("/v1/admin/data/playing", get(playing))
        .route("/v1/admin/data/of", get(entries_of))
        .route("/v1/admin/data/stores", get(stores))
        .route("/v1/admin/data/keys", get(keys))
        .route("/v1/admin/data/ranks", get(ranks))
        .route("/v1/admin/data/entry", get(entry))
        .route("/v1/admin/data/versions", get(versions))
        .route("/v1/admin/data/version", get(version))
        .route("/v1/admin/data/save", post(save).layer(large()))
        .route("/v1/admin/data/put-back", post(put_back))
        .route("/v1/admin/data/erase", post(erase))
}

/// Which entry, as the page names it.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct At {
    ordered: bool,
    store: String,
    scope: String,
    key: String,
}

impl At {
    fn of(key: &DataKey) -> At {
        At {
            ordered: key.ordered,
            store: key.store.clone(),
            scope: key.scope.clone(),
            key: key.key.clone(),
        }
    }

    fn asked(query: &Query) -> At {
        At {
            ordered: query.is("ordered"),
            store: query.text("store").to_owned(),
            scope: query.text("scope").to_owned(),
            key: query.text("key").to_owned(),
        }
    }

    /// Where the entry is. Every read and every write of one comes through here.
    fn key(self, panel: &Shared) -> Result<DataKey, Refusal> {
        not_engines(&self.store)?;
        let key = DataKey::new(panel.desk().game, self.store, self.scope, self.key);
        Ok(if self.ordered { key.ordered() } else { key })
    }

    /// The entry's name in the panel's own file.
    fn name(key: &DataKey) -> String {
        json!([key.game.0, key.ordered, key.store, key.scope, key.key]).to_string()
    }
}

fn not_engines(store: &str) -> Result<(), Refusal> {
    match is_engines(store) {
        true => Err(Refusal::forbidden(
            "That store is the server's own, and is neither shown nor changed here.",
        )),
        false => Ok(()),
    }
}

/// An entry in words, for the record of what was done.
fn in_words(key: &DataKey) -> String {
    let store = match key.store.as_str() {
        "" => "the global data store",
        named => named,
    };
    let ordered = if key.ordered { " (ordered)" } else { "" };
    let scope = match key.scope.as_str() {
        DEFAULT_SCOPE => String::new(),
        _ if key.store.is_empty() => String::new(),
        scope => format!(", scope {scope}"),
    };
    format!("{store}{ordered}{scope}, {}", key.key)
}

fn now() -> u64 {
    wall_clock().max(0) as u64
}

/// Asks the store for one thing, on the thread that has it.
fn asked(store: &mut dyn DataStore, request: DataRequest) -> Result<DataReply, String> {
    ask_and_wait(store, request).map_err(|error| error.to_string())
}

async fn ask(panel: &Shared, request: DataRequest) -> Result<DataReply, Refusal> {
    let data = panel.desk().data()?;
    data.ask(move |store| asked(store, request)).await
}

fn another<T>() -> Result<T, Refusal> {
    Err(Refusal::failed("the data store gave another answer"))
}

/// Cuts what was asked for one too many of to a page, and says whether there is more.
fn page<T>(mut all: Vec<T>, most: u32) -> (Vec<T>, bool) {
    let more = all.len() > most as usize;
    all.truncate(most as usize);
    (all, more)
}

async fn about(State(panel): State<Shared>) -> Json<Value> {
    Json(json!({ "shared": panel.desk().is_shared() }))
}

async fn people(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let find = FindPeople {
        text: query.text("text").trim().to_owned(),
        after: None,
        limit: PEOPLE + 1,
    };
    let found = panel.desk().people.ask(move |people| people.people(find));
    let (found, more) = page(found.await?, PEOPLE);
    let found = found.iter().map(|person| {
        json!({
            "id": person.user.user.0,
            "name": person.user.name,
            "display": person.user.display_name,
            "seen": person.last_ms,
        })
    });
    Ok(Json(
        json!({ "people": found.collect::<Vec<_>>(), "more": more }),
    ))
}

/// Which of these users play now: each one's name and server.
async fn who_plays(panel: &Shared, users: Vec<UserId>) -> Result<Vec<Value>, Refusal> {
    if users.is_empty() {
        return Ok(Vec::new());
    }
    let found = panel.ask(|reply| Ask::Playing { users, reply }).await?;
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let named = panel.desk().people.ask(move |people| {
        let each = found.into_iter().map(|(user, server)| {
            let name = people.person(user)?.map(|person| person.user.name);
            Ok(json!({ "user": user.0, "server": server.0, "name": name }))
        });
        each.collect::<Result<Vec<_>, String>>()
    });
    named.await
}

async fn playing(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let users = query.text("users").split(',').take(PAGE as usize);
    let users = users.filter_map(|user| user.parse().ok().map(UserId));
    let found = who_plays(&panel, users.collect()).await?;
    Ok(Json(json!({ "playing": found })))
}

async fn entries_of(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let after = query.given("key").map(|_| At::asked(&query).key(&panel));
    let list = DataRequest::ListKeysOf(ListKeysOf {
        game: panel.desk().game,
        user: query.must("user")?,
        after: after.transpose()?,
        limit: PAGE + 1,
        now_ms: now(),
    });
    let data = panel.desk().data()?;
    let found = data.ask_within(FIND_WITHIN, move |store| asked(store, list));
    let DataReply::Found(found) = found.await? else {
        return another();
    };
    let (found, more) = page(found, PAGE);
    let found = found.iter().map(|found| {
        json!({ "at": At::of(&found.key), "saved": found.updated_ms, "removed": found.deleted })
    });
    Ok(Json(
        json!({ "entries": found.collect::<Vec<_>>(), "more": more }),
    ))
}

async fn stores(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let list = DataRequest::ListStores(ListStores {
        game: panel.desk().game,
        ordered: query.is("ordered"),
        prefix: query.text("prefix").to_owned(),
        after: query.given("after").map(str::to_owned),
        limit: PAGE + 1,
        now_ms: now(),
    });
    let DataReply::Stores(stores) = ask(&panel, list).await? else {
        return another();
    };
    let (stores, more) = page(stores, PAGE);
    let stores = stores
        .iter()
        .map(|store| json!({ "name": store.name, "saved": store.updated_ms }));
    Ok(Json(
        json!({ "stores": stores.collect::<Vec<_>>(), "more": more }),
    ))
}

/// The keys of a store in the order of their bytes: of one scope, or of every scope by their
/// paths.
async fn keys(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let store = query.text("store").to_owned();
    not_engines(&store)?;
    let scope = query.given("scope").filter(|scope| !scope.is_empty());
    let list = DataRequest::ListKeys(ListKeys {
        game: panel.desk().game,
        ordered: query.is("ordered"),
        store,
        scope: scope.map(str::to_owned),
        prefix: query.text("prefix").to_owned(),
        after: query.given("after").map(str::to_owned),
        limit: PAGE + 1,
        exclude_deleted: !query.is("removed"),
        now_ms: now(),
    });
    let DataReply::Keys(keys) = ask(&panel, list).await? else {
        return another();
    };
    let (keys, more) = page(keys, PAGE);
    Ok(Json(json!({ "keys": keys, "more": more })))
}

/// The keys of an ordered store by what they hold, the greatest first or the least.
async fn ranks(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let store = query.text("store").to_owned();
    not_engines(&store)?;
    let rank = query.number("rank")?;
    let after = rank.map(|rank| (rank, query.text("after").to_owned()));
    let list = DataRequest::Sorted(Sorted {
        game: panel.desk().game,
        store,
        scope: match query.text("scope") {
            "" => DEFAULT_SCOPE.to_owned(),
            scope => scope.to_owned(),
        },
        prefix: query.text("prefix").to_owned(),
        ascending: query.is("least"),
        min: None,
        max: None,
        after,
        limit: PAGE + 1,
    });
    let DataReply::Sorted(ranks) = ask(&panel, list).await? else {
        return another();
    };
    let (ranks, more) = page(ranks, PAGE);
    let ranks = ranks
        .iter()
        .map(|(key, value)| json!({ "key": key, "value": value }));
    Ok(Json(
        json!({ "ranks": ranks.collect::<Vec<_>>(), "more": more }),
    ))
}

/// The entry a path of a list over every scope names: `scope/key`. Either may have a `/` in
/// it, so it is the first of those it could be that is there.
fn at_path(
    store: &mut dyn DataStore,
    like: &DataKey,
    path: &str,
) -> Result<Option<DataKey>, String> {
    for (at, _) in path.match_indices('/') {
        let key = DataKey {
            scope: path[..at].to_owned(),
            key: path[at + 1..].to_owned(),
            ..like.clone()
        };
        if !matches!(
            asked(store, DataRequest::Get(key.clone()))?,
            DataReply::Got(None)
        ) || !list_versions(store, &key, None, 1)?.is_empty()
        {
            return Ok(Some(key));
        }
    }
    Ok(None)
}

fn list_versions(
    store: &mut dyn DataStore,
    key: &DataKey,
    after: Option<Version>,
    limit: u32,
) -> Result<Vec<VersionInfo>, String> {
    // An ordered store keeps none.
    if key.ordered {
        return Ok(Vec::new());
    }
    let list = DataRequest::ListVersions(ListVersions {
        key: key.clone(),
        ascending: false,
        from_ms: None,
        to_ms: None,
        after,
        limit,
        now_ms: now(),
    });
    match asked(store, list)? {
        DataReply::Versions(versions) => Ok(versions),
        _ => Err("the data store gave another answer".to_owned()),
    }
}

/// An entry as it is read for the page.
struct Found {
    key: DataKey,
    entry: Option<Entry>,
    /// The versions before this one, the newest first, and one more than a page has if there
    /// are more.
    older: Vec<VersionInfo>,
}

fn find(store: &mut dyn DataStore, key: DataKey) -> Result<Option<Found>, String> {
    let DataReply::Got(entry) = asked(store, DataRequest::Get(key.clone()))? else {
        return Err("the data store gave another answer".to_owned());
    };
    // The one there is now is among them, if there is one.
    let mut older = list_versions(store, &key, None, VERSIONS + 2)?;
    if let Some(entry) = &entry {
        older.retain(|version| version.version < entry.version);
    }
    older.truncate(VERSIONS as usize + 1);
    let is_there = entry.is_some() || !older.is_empty();
    Ok(is_there.then_some(Found { key, entry, older }))
}

/// A value, as text to read, and whether it can be edited as JSON.
fn shown(value: &[u8]) -> (String, bool) {
    match text::readable(value) {
        Some(text) => (text, true),
        None => (String::from_utf8_lossy(value).into_owned(), false),
    }
}

/// The users an entry is about, as far as its key and what is kept beside it say.
fn users_of(key: &DataKey, entry: Option<&Entry>) -> Vec<UserId> {
    let digits = key.key.split(|c: char| !c.is_ascii_digit());
    let named = digits.filter_map(|digits| digits.parse().ok());
    let kept = entry.iter().flat_map(|entry| &entry.info.user_ids).copied();
    let mut users: Vec<_> = named.chain(kept).map(UserId).collect();
    users.sort_unstable();
    users.dedup();
    users.truncate(PAGE as usize);
    users
}

async fn versions_shown(
    panel: &Shared,
    key: &DataKey,
    older: Vec<VersionInfo>,
) -> Result<Value, Refusal> {
    let here = panel.store().edits(&At::name(key)).await?;
    let (older, more) = page(older, VERSIONS);
    let older = older.iter().map(|version| {
        json!({
            // A number of a script may not hold it.
            "version": version.version.0.to_string(),
            "saved": version.created_ms,
            "removed": version.deleted,
            "here": here.contains(&version.version.0),
        })
    });
    Ok(json!({ "older": older.collect::<Vec<_>>(), "more": more }))
}

async fn found_shown(panel: &Shared, found: Found) -> Result<Value, Refusal> {
    let Found { key, entry, older } = found;
    let users = users_of(&key, entry.as_ref());
    let latest = entry.as_ref().map(|entry| {
        let (value, editable) = shown(&entry.value);
        json!({
            "version": entry.version.0.to_string(),
            "value": value,
            "editable": editable,
            "bytes": entry.value.len(),
            "saved": entry.info.updated_ms,
            "users": entry.info.user_ids,
            "metadata": entry.info.metadata.as_deref().map(|notes| shown(notes).0),
        })
    });
    let versions = versions_shown(panel, &key, older).await?;
    Ok(json!({
        "at": At::of(&key),
        "about": users.iter().map(|user| user.0).collect::<Vec<_>>(),
        "playing": who_plays(panel, users).await?,
        "latest": latest,
        "versions": versions,
    }))
}

fn no_entry() -> Refusal {
    Refusal::not_found("There is no such entry now.")
}

async fn entry(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let key = At::asked(&query).key(&panel)?;
    let path = query.given("path").map(str::to_owned);
    let found = panel.desk().data()?.ask(move |store| {
        let key = match path {
            Some(path) => at_path(store, &key, &path)?,
            None => Some(key),
        };
        key.map_or(Ok(None), |key| find(store, key))
    });
    let found = found.await?.ok_or_else(no_entry)?;
    found_shown(&panel, found).await.map(Json)
}

async fn versions(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let key = At::asked(&query).key(&panel)?;
    let before = Version(query.must("before")?);
    let of = key.clone();
    let data = panel.desk().data()?;
    let older = data.ask(move |store| list_versions(store, &of, Some(before), VERSIONS + 1));
    let older = older.await?;
    versions_shown(&panel, &key, older).await.map(Json)
}

async fn version(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let request = DataRequest::GetVersion {
        key: At::asked(&query).key(&panel)?,
        version: Version(query.must("version")?),
        now_ms: now(),
    };
    let DataReply::Got(Some(entry)) = ask(&panel, request).await? else {
        return Err(Refusal::not_found("That version is no longer kept."));
    };
    Ok(Json(json!({ "value": shown(&entry.value).0 })))
}

/// What became of a change.
enum Changed {
    /// The version it was written as, and what it took the place of.
    Done(Version, Option<Entry>),
    /// The entry is another than the one it was made from. Nothing was written.
    Newer(Option<Box<Found>>),
    /// It would write what is there.
    Same,
    /// The version to put back is no longer kept.
    Gone,
}

/// Writes over the version that the page showed, and over no other. `make` makes the write
/// of what is there.
fn change(
    store: &mut dyn DataStore,
    key: DataKey,
    expected: Option<Version>,
    make: impl FnOnce(&mut dyn DataStore, Option<&Entry>) -> Result<Result<Write, Changed>, String>,
) -> Result<Changed, String> {
    let newer = |store: &mut dyn DataStore, key| {
        find(store, key).map(|found| Changed::Newer(found.map(Box::new)))
    };
    let DataReply::Got(there) = asked(store, DataRequest::Get(key.clone()))? else {
        return Err("the data store gave another answer".to_owned());
    };
    if there.as_ref().map(|entry| entry.version) != expected {
        return newer(store, key);
    }
    let write = match make(store, there.as_ref())? {
        Ok(write) => write,
        Err(ended) => return Ok(ended),
    };
    let request = DataRequest::WriteIf {
        key: key.clone(),
        expected,
        write,
    };
    match ask_and_wait(store, request) {
        Ok(DataReply::Stored(version, _)) => Ok(Changed::Done(version, there)),
        Ok(_) => Err("the data store gave another answer".to_owned()),
        // Written since it was read above.
        Err(DataError::Conflict(_)) => newer(store, key),
        Err(DataError::Failed(why)) => Err(why),
        Err(error) => Err(error.to_string()),
    }
}

/// Finishes what a request began, whatever becomes of the request: a change that was made is
/// always written down.
async fn to_its_end(
    doing: impl Future<Output = Result<Response, Refusal>> + Send + 'static,
) -> Result<Response, Refusal> {
    match tokio::time::timeout(CHANGE_WITHIN, tokio::spawn(doing)).await {
        Ok(done) => done.map_err(Refusal::failed)?,
        Err(_) => Err(Refusal::busy(
            "That takes long and may still be done. Look at the entry again before you try \
             again.",
        )),
    }
}

/// Answers a change, having written down one that was made, in the words `said` has for it.
async fn answered(
    panel: &Shared,
    admin: &Admin,
    key: &DataKey,
    changed: Changed,
    said: impl FnOnce(Option<Entry>) -> String,
) -> Result<Response, Refusal> {
    match changed {
        Changed::Done(version, before) => {
            panel.record(admin, said(before)).await?;
            panel.store().add_edit(&At::name(key), version.0).await?;
            Ok(Json(json!({})).into_response())
        }
        Changed::Newer(found) => {
            let found = match found {
                Some(found) => Some(found_shown(panel, *found).await?),
                None => None,
            };
            let words = "This entry was saved again since it was shown here, so nothing was \
                         changed.";
            let answer = Json(json!({ "error": words, "now": found }));
            Ok((StatusCode::CONFLICT, answer).into_response())
        }
        Changed::Same => Err(Refusal::wrong("Nothing is changed.")),
        Changed::Gone => Err(Refusal::not_found("That version is no longer kept.")),
    }
}

fn version_of(text: &str) -> Result<Version, Refusal> {
    let read = text.parse().map(Version);
    read.map_err(|_| Refusal::wrong("The version must be a number."))
}

/// The value as it is to be kept, and its rank in an ordered store.
fn value_of(key: &DataKey, typed: &str) -> Result<(String, Option<i64>), String> {
    if !key.ordered {
        return Ok((text::to_keep(typed)?, None));
    }
    let whole = typed.trim().parse::<i64>().ok();
    let whole = whole.filter(|n| (-MOST_RANK..=MOST_RANK).contains(n));
    let whole = whole.ok_or("An ordered store holds whole numbers alone, as 1200.")?;
    Ok((whole.to_string(), Some(whole)))
}

#[derive(Deserialize)]
struct Edited {
    password: String,
    at: At,
    /// The version the edit was made from.
    version: String,
    value: String,
    /// Who is to be kicked first.
    kick: Option<i64>,
}

async fn save(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Edited>,
) -> Result<Response, Refusal> {
    let key = given.at.key(&panel)?;
    panel.desk().data()?;
    let expected = version_of(&given.version)?;
    let (value, rank) = value_of(&key, &given.value).map_err(Refusal::wrong)?;
    panel.password_again(&admin, &given.password).await?;
    to_its_end(async move {
        if let Some(user) = given.kick {
            kick::kick_and_wait(&panel, &admin, UserId(user), &key).await?;
        }
        let (at, to) = (key.clone(), value.clone());
        let changed = panel.desk().data()?.change(move |store| {
            change(store, at, Some(expected), |_, there| {
                Ok(match there {
                    Some(there) if there.value == value.as_bytes() => Err(Changed::Same),
                    Some(there) => Ok(Write::edit(there, value, rank, now())),
                    None => Err(Changed::Gone),
                })
            })
        });
        let changed = changed.await?;
        answered(&panel, &admin, &key, changed, |before| {
            let words = format!("Changed {}", in_words(&key));
            // No older version has what was there.
            match before.filter(|_| key.ordered) {
                Some(before) => {
                    let before = String::from_utf8_lossy(&before.value);
                    format!("{words}, from {before} to {to}")
                }
                None => words,
            }
        })
        .await
    })
    .await
}

#[derive(Deserialize)]
struct Erase {
    password: String,
    at: At,
}

/// Erases an entry with every version of it, as what is about a player who was deleted.
async fn erase(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Erase>,
) -> Result<Response, Refusal> {
    let key = given.at.key(&panel)?;
    panel.desk().data()?;
    panel.password_again(&admin, &given.password).await?;
    to_its_end(async move {
        let request = Forget::key(key.clone());
        let erased = panel
            .desk()
            .data()?
            .change(move |store| asked(store, request));
        match erased.await? {
            DataReply::Forgotten(0) => Err(Refusal::not_found("There is no such entry any more.")),
            _ => {
                let words = format!("Erased {} with its older versions", in_words(&key));
                panel.record(&admin, words).await?;
                Ok(Json(json!({})).into_response())
            }
        }
    })
    .await
}

#[derive(Deserialize)]
struct PutBack {
    password: String,
    at: At,
    /// The version shown as the latest; none for an entry that was removed.
    version: Option<String>,
    /// The version to put back.
    put: String,
}

async fn put_back(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<PutBack>,
) -> Result<Response, Refusal> {
    let key = given.at.key(&panel)?;
    panel.desk().data()?;
    let expected = given.version.as_deref().map(version_of).transpose()?;
    let put = version_of(&given.put)?;
    panel.password_again(&admin, &given.password).await?;
    to_its_end(async move {
        let at = key.clone();
        let changed = panel.desk().data()?.change(move |store| {
            let older = DataRequest::GetVersion {
                key: at.clone(),
                version: put,
                now_ms: now(),
            };
            change(store, at, expected, |store, _| {
                Ok(match asked(store, older)? {
                    // All of it: the users and the notes it was saved with too.
                    DataReply::Got(Some(old)) => {
                        Ok(Write::edit(&old, old.value.clone(), None, now()))
                    }
                    _ => Err(Changed::Gone),
                })
            })
        });
        let changed = changed.await?;
        answered(&panel, &admin, &key, changed, |_| {
            format!("Put back an older version of {}", in_words(&key))
        })
        .await
    })
    .await
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, MemoryDataStore};

    use super::*;

    fn key(store: &str, key: &str) -> DataKey {
        DataKey::new(GameId(1), store, DEFAULT_SCOPE, key)
    }

    fn set(store: &mut MemoryDataStore, key: &DataKey, value: &str, at: u64) -> Version {
        let request = DataRequest::Set(key.clone(), Write::new(value, at));
        match asked(store, request) {
            Ok(DataReply::Stored(version, _)) => version,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_change_is_written_over_the_version_it_was_made_from_alone() {
        let mut store = MemoryDataStore::new();
        let save = key("PlayerSave", "Player_1042");
        let first = set(&mut store, &save, "1", now());
        let second = set(&mut store, &save, "2", now());
        let edit = |_: &mut dyn DataStore, there: Option<&Entry>| {
            Ok(Ok(Write::edit(there.unwrap(), "3", None, now())))
        };
        let Ok(Changed::Newer(Some(found))) = change(&mut store, save.clone(), Some(first), edit)
        else {
            panic!("it was written");
        };
        assert_eq!(found.entry.unwrap().value, b"2");
        // The game saves between the look and the write.
        let late = |store: &mut dyn DataStore, there: Option<&Entry>| {
            asked(
                store,
                DataRequest::Set(save.clone(), Write::new("4", now())),
            )?;
            edit(store, there)
        };
        let changed = change(&mut store, save.clone(), Some(second), late);
        let Ok(Changed::Newer(Some(found))) = changed else {
            panic!("it was written");
        };
        let there = found.entry.unwrap();
        assert_eq!(there.value, b"4");
        let changed = change(&mut store, save.clone(), Some(there.version), edit);
        assert!(matches!(changed, Ok(Changed::Done(..))));
        // What it took the place of is kept, though it is of the same hour.
        let found = find(&mut store, save).unwrap().unwrap();
        assert_eq!(found.older[0].version, there.version);
    }

    #[test]
    fn a_path_is_the_entry_that_is_there_wherever_its_slashes_are() {
        let mut store = MemoryDataStore::new();
        let like = key("Saves", "");
        for (scope, name) in [("global", "a/b"), ("team/red", "c")] {
            let key = DataKey::new(GameId(1), "Saves", scope, name);
            set(&mut store, &key, "1", now());
            let path = format!("{scope}/{name}");
            assert_eq!(at_path(&mut store, &like, &path), Ok(Some(key)));
        }
        assert_eq!(at_path(&mut store, &like, "team/c"), Ok(None));
    }

    #[test]
    fn an_ordered_store_takes_whole_numbers_and_the_record_names_an_entry_plainly() {
        let best = key("BestLaps", "1042").ordered();
        assert_eq!(value_of(&best, " -12\n"), Ok(("-12".to_owned(), Some(-12))));
        for wrong in ["1.5", "\"1\"", "9007199254740993", ""] {
            assert!(value_of(&best, wrong).is_err(), "{wrong}");
        }
        assert_eq!(in_words(&best), "BestLaps (ordered), 1042");
        let global = DataKey::new(GameId(1), "", "u", "k");
        assert_eq!(in_words(&global), "the global data store, k");
        let users = users_of(&key("S", "Player_1042/slot2"), None);
        assert_eq!(users, [UserId(2), UserId(1042)]);
    }
}
