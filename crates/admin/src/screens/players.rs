//! Players: who plays now, everyone who has, who is banned, and one player; kicking, banning
//! and lifting a ban; and deleting a player's account, and who was deleted. Its page is `web/screens/players.js`. What a player logs in with is never
//! told, only the way.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_roles::{
    Ban, FindPeople, HostedPlayer, HostedServer, ListBans, NewBan, Person, UserId, UserRecord,
    LONGEST_WORDS,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::{sleep, timeout, Instant};

use super::overview::{quoted, words_of};
use crate::ask::Order;
use crate::guard::Admin;
use crate::panel::Shared;
use crate::picture::{seen, Seen};
use crate::query::Query;
use crate::refusal::Refusal;
use crate::screens::sales_of;
use crate::{tasks, wall_clock};

/// How many players or bans are given at once.
const PAGE: u32 = 50;
/// A search among the bans reads so many at a time, and so many in all.
const BANS_READ: u32 = 200;
const MOST_BANS_READ: u32 = 20_000;
/// The longest ban that has an end, in hours: ten years.
const LONGEST_BAN: u64 = 10 * 365 * 24;
const HOUR_MS: u64 = 60 * 60 * 1000;
/// The most deleted players that are shown.
const MOST_DELETED: u32 = 200;
/// How long a banned player who is on their way in is waited for, and how often it is looked. A
/// ticket is good for 30 seconds.
const ARRIVES_WITHIN: Duration = Duration::from_secs(45);
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How long what a player spent is waited for.
const SPENT_WITHIN: Duration = Duration::from_secs(2);

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/players/now", get(now))
        .route("/v1/admin/players/ways", get(ways))
        .route("/v1/admin/players/everyone", get(everyone))
        .route("/v1/admin/players/banned", get(banned))
        .route("/v1/admin/players/deleted", get(deleted))
        .route("/v1/admin/players/one", get(one))
        .route("/v1/admin/players/kick", post(kick))
        .route("/v1/admin/players/ban", post(ban))
        .route("/v1/admin/players/lift", post(lift))
        .route("/v1/admin/players/delete", post(delete))
}

fn now_ms() -> u64 {
    wall_clock().max(0) as u64
}

/// Whether a name or an id is what is looked for, as the user records find one.
fn is_found(user: &UserRecord, text: &str) -> bool {
    let text = text.trim().to_lowercase();
    let has = |name: &str| name.to_lowercase().contains(&text);
    has(&user.name) || has(&user.display_name) || text == user.user.to_string()
}

/// Cuts what was asked for one too many of to a page, and says whether there is more.
fn page<T>(mut all: Vec<T>) -> (Vec<T>, bool) {
    let more = all.len() > PAGE as usize;
    all.truncate(PAGE as usize);
    (all, more)
}

/// Where the last page ended, if this is not the first.
fn after(query: &Query) -> Result<Option<(u64, UserId)>, Refusal> {
    let (at, id) = (query.number("at")?, query.number("id")?);
    Ok(at.zip(id).map(|(at, id)| (at, UserId(id))))
}

/// A player as they play now. One who was given a seat and is not in yet has no time.
fn playing(seen: &Seen, server: &HostedServer, player: &HostedPlayer) -> Value {
    let load = player.load.as_ref();
    json!({
        "server": server.record.server.0,
        "place": seen.place(server.record.place),
        "ping": load.and_then(|load| load.ping_ms),
        "websocket": load.map(|load| load.relayed),
        "seconds": load.map(|load| load.seconds_in),
    })
}

/// Everyone who has a seat.
async fn now(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let seen = seen(&panel).await?;
    let text = query.text("text");
    let mut all = Vec::new();
    for server in &seen.picture.servers {
        for player in &server.players {
            if is_found(&player.user, text) {
                let mut shown = playing(&seen, server, player);
                shown["id"] = player.user.user.0.into();
                shown["name"] = player.user.name.as_str().into();
                all.push(shown);
            }
        }
    }
    let counted = panel.desk().counted(query.must("from")?).await;
    Ok(Json(json!({
        "players": all,
        "all": counted.map(|counted| counted.all),
    })))
}

/// How each of these users logs in. The page asks it once for each that it shows.
async fn ways(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let users = query.text("users").split(',').take(PAGE as usize);
    let users: Vec<i64> = users.filter_map(|user| user.parse().ok()).collect();
    let ways = panel.desk().people.ask(move |people| {
        let mut ways = BTreeMap::new();
        for user in users {
            let person = people.person(UserId(user))?;
            ways.insert(user, person.map(|person| person.ways).unwrap_or_default());
        }
        Ok(ways)
    });
    Ok(Json(json!({ "ways": ways.await? })))
}

fn shown(person: &Person) -> Value {
    json!({
        "id": person.user.user.0,
        "name": person.user.name,
        "display": person.user.display_name,
        "first": person.first_ms,
        "last": person.last_ms,
        "address": person.address.map(|address| address.to_string()),
        "ways": person.ways,
        "played": person.played_ms / 1000,
    })
}

fn shown_ban(ban: &Ban) -> Value {
    json!({
        "until": ban.until_ms,
        "told": ban.told,
        "note": ban.note,
        "made": ban.made_ms,
        "address": ban.address.map(|address| address.to_string()),
        "address_until": ban.address_until_ms(),
    })
}

/// Everyone who has come, those seen last first.
async fn everyone(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let find = FindPeople {
        text: query.text("text").trim().to_owned(),
        after: after(&query)?,
        limit: PAGE + 1,
    };
    let found = panel.desk().people.ask(move |people| people.people(find));
    let (found, more) = page(found.await?);
    let next = found.last().filter(|_| more).map(Person::place);
    Ok(Json(json!({
        "players": found.iter().map(shown).collect::<Vec<_>>(),
        "next": next.map(|(at, user)| json!({ "at": at, "id": user.0 })),
    })))
}

/// The bans that hold, the newest first.
async fn banned(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let text = query.text("text").to_owned();
    let mut after = after(&query)?;
    let found = panel.desk().people.ask(move |people| {
        let now_ms = now_ms();
        let mut found = Vec::new();
        for _ in 0..MOST_BANS_READ / BANS_READ {
            let limit = BANS_READ;
            let some = people.bans(ListBans {
                after,
                limit,
                now_ms,
            })?;
            let read = some.len();
            after = some.last().map(|(_, ban)| (ban.made_ms, ban.user));
            found.extend(some.into_iter().filter(|(user, _)| is_found(user, &text)));
            if read < BANS_READ as usize || found.len() > PAGE as usize {
                break;
            }
        }
        Ok(found)
    });
    let (found, more) = page(found.await?);
    let next = found.last().filter(|_| more);
    let next = next.map(|(_, ban)| json!({ "at": ban.made_ms, "id": ban.user.0 }));
    let found = found.iter().map(|(user, ban)| {
        let mut shown = shown_ban(ban);
        shown["id"] = user.user.0.into();
        shown["name"] = user.name.as_str().into();
        shown
    });
    Ok(Json(
        json!({ "players": found.collect::<Vec<_>>(), "next": next }),
    ))
}

/// The players deleted in the last weeks, by themselves or here, and how far erasing what the
/// game saved of them is. Only their number is known.
async fn deleted(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let text = query.text("text").trim().to_owned();
    let game = panel.desk().game;
    let found = panel
        .desk()
        .people
        .ask(move |people| people.deleted(game, MOST_DELETED));
    let found = found.await?;
    let found = found
        .iter()
        .filter(|one| text.is_empty() || one.user.to_string() == text)
        .map(|one| {
            json!({
                "id": one.user.0,
                "asked": one.asked_ms,
                "erased": one.passes > 0,
                "next": one.next_ms,
                // Each machine with a store of its own says it in its own log.
                "left": panel.desk().is_shared().then_some(one.left),
            })
        });
    Ok(Json(json!({ "players": found.collect::<Vec<_>>() })))
}

fn nobody() -> Refusal {
    Refusal::not_found("There is no player with that id.")
}

/// One player: what is kept of them, where they play now, and their ban.
async fn one(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let user = UserId(query.must("user")?);
    let seen = seen(&panel).await?;
    let found = panel.desk().people.ask(move |people| {
        let person = people.person(user)?;
        Ok(person.zip(Some(people.barred(user, None, now_ms())?)))
    });
    let (person, ban) = found.await?.ok_or_else(nobody)?;
    let servers = seen.picture.servers.iter();
    let here = servers.flat_map(|server| server.players.iter().map(move |one| (server, one)));
    let mut here: Vec<_> = here.filter(|(_, one)| one.user.user == user).collect();
    // One who teleports has two seats: that which they are in comes first.
    here.sort_by_key(|(_, one)| one.load.is_none());
    let mut shown = shown(&person);
    shown["now"] = here.first().map(|(on, one)| playing(&seen, on, one)).into();
    shown["ban"] = ban.as_ref().map(shown_ban).into();
    shown["spent"] = spent(&panel, user).await.into();
    Ok(Json(shown))
}

/// What a player has spent, in words; `None` for nothing, or if the data store cannot tell now.
async fn spent(panel: &Shared, user: UserId) -> Option<String> {
    let sales = timeout(SPENT_WITHIN, sales_of(panel, user)).await;
    let words = sales.ok()?.ok()??.in_words();
    (!words.is_empty()).then_some(words)
}

/// A player in words, for the record of what was done.
async fn named(panel: &Shared, user: UserId) -> Result<String, Refusal> {
    let person = panel.desk().people.ask(move |people| people.person(user));
    let person = person.await?.ok_or_else(nobody)?;
    Ok(format!("{} (user {user})", person.user.name))
}

#[derive(Deserialize)]
struct Kick {
    user: i64,
    /// What the player reads; the engine's own words if it is empty.
    message: String,
}

async fn kick(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Kick>,
) -> Result<Json<Value>, Refusal> {
    let user = UserId(given.user);
    let message = words_of(&given.message)?;
    // Records that do not answer keep nobody in the game.
    let name = named(&panel, user).await;
    let name = name.unwrap_or_else(|_| format!("user {user}"));
    let what = format!("Kicked {name}{}", quoted(&message));
    tasks::run(&panel, &admin, Order::Kick { user, message }, what).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct BanGiven {
    user: i64,
    /// For how many hours; none for good.
    hours: Option<u64>,
    told: String,
    note: String,
    /// Whether their address is banned too.
    address: bool,
}

/// Bans a player and disconnects them if they play. Answers whether they did: `gone`, or
/// `coming` for one who is on their way in and is disconnected as they arrive.
async fn ban(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<BanGiven>,
) -> Result<Json<Value>, Refusal> {
    let hours = given.hours;
    if hours.is_some_and(|hours| hours == 0 || hours > LONGEST_BAN) {
        return Err(Refusal::wrong(
            "A ban is for an hour at least and ten years at most, or for good.",
        ));
    }
    let user = UserId(given.user);
    let now_ms = now_ms();
    let new = NewBan {
        user,
        until_ms: hours.map(|hours| now_ms + hours * HOUR_MS),
        told: given.told.trim().to_owned(),
        note: given.note.trim().to_owned(),
        address: given.address,
        now_ms,
    };
    let checked = new.check();
    checked.map_err(|why| Refusal::wrong(tasks::sentence(&why)))?;
    let name = named(&panel, user).await?;
    // To its end, though the page goes away: a ban that is made is written down, and the
    // player is disconnected.
    let doing = tokio::spawn(async move {
        let made = panel.desk().people.change(move |people| people.ban(new));
        let ban = made.await?.ok_or_else(nobody)?;
        let what = format!(
            "Banned {name} {}{}{}",
            for_how_long(hours),
            if ban.address.is_some() {
                ", and their address"
            } else {
                ""
            },
            quoted(&ban.told)
        );
        panel.record(&admin, what).await?;
        let words = ban.barred(user, now_ms).to_string();
        let playing = put_out(&panel, &admin, user, &name, shortened(&words)).await?;
        let address = ban.address.map(|address| address.to_string());
        Ok(Json(json!({ "playing": playing, "address": address })))
    });
    doing.await.map_err(Refusal::failed)?
}

fn for_how_long(hours: Option<u64>) -> String {
    let many = |n: u64, unit: &str| format!("for {n} {unit}{}", if n == 1 { "" } else { "s" });
    match hours {
        None => "for good".to_owned(),
        Some(hours) if hours % 24 == 0 => many(hours / 24, "day"),
        Some(hours) => many(hours, "hour"),
    }
}

/// Words cut to what a connection can be closed with.
fn shortened(words: &str) -> String {
    match words.chars().count() > LONGEST_WORDS {
        true => words.chars().take(LONGEST_WORDS - 1).chain(['…']).collect(),
        false => words.to_owned(),
    }
}

/// Has the coordinator disconnect a player from every server they have a seat in. `None` if
/// they have none; or else why some did not, if any.
async fn try_to_put_out(
    panel: &Shared,
    user: UserId,
    words: &str,
) -> Result<Option<Option<String>>, Refusal> {
    let message = words.to_owned();
    let outcome = tasks::order_of(panel, Order::Kick { user, message }).await?;
    let has_seat = outcome.is_done() || outcome.failed.iter().any(|(server, _)| server.is_some());
    Ok(has_seat.then(|| tasks::why_not(&outcome)))
}

/// Disconnects a player who was banned, if they play. One who was given a seat just before and is
/// on their way in cannot be disconnected yet, so that goes on until they arrive or their ticket
/// is no longer good.
async fn put_out(
    panel: &Shared,
    admin: &Admin,
    user: UserId,
    name: &str,
    words: String,
) -> Result<Option<&'static str>, Refusal> {
    match try_to_put_out(panel, user, &words).await? {
        None => return Ok(None),
        Some(None) => return Ok(Some("gone")),
        Some(Some(_)) => {}
    }
    let (panel, admin, name) = (panel.clone(), admin.clone(), name.to_owned());
    tokio::spawn(async move {
        let until = Instant::now() + ARRIVES_WITHIN;
        loop {
            sleep(LOOK_EVERY).await;
            let Ok(Some(Some(why))) = try_to_put_out(&panel, user, &words).await else {
                return;
            };
            if Instant::now() < until {
                continue;
            }
            // One who never came has lost nothing.
            let Ok(seen) = seen(&panel).await else {
                return;
            };
            let players = seen.picture.servers.iter().flat_map(|one| &one.players);
            let is_in = { players }.any(|one| one.user.user == user && one.load.is_some());
            if is_in {
                let what = format!("{name} is banned and could not be disconnected: {why}");
                let _ = panel.record(&admin, what).await;
            }
            return;
        }
    });
    Ok(Some("coming"))
}

#[derive(Deserialize)]
struct Lift {
    user: i64,
}

async fn lift(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Lift>,
) -> Result<Json<Value>, Refusal> {
    let user = UserId(given.user);
    let name = named(&panel, user).await?;
    let doing = tokio::spawn(async move {
        let lifted = panel
            .desk()
            .people
            .change(move |people| people.lift(user, now_ms()));
        if lifted.await?.is_none() {
            return Err(Refusal::wrong("That player is not banned any more."));
        }
        let what = format!("Lifted the ban of {name}");
        panel.record(&admin, what).await?;
        Ok(Json(json!({})))
    });
    doing.await.map_err(Refusal::failed)?
}

#[derive(Deserialize)]
struct Delete {
    user: i64,
    password: String,
}

/// Deletes a player's account as they can themselves. Whoever erases what the game saved of
/// them puts them out of the game first. What is written down has nothing but their number.
async fn delete(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Delete>,
) -> Result<Json<Value>, Refusal> {
    let user = UserId(given.user);
    panel.password_again(&admin, &given.password).await?;
    let doing = tokio::spawn(async move {
        let people = &panel.desk().people;
        let deleted = people.change(move |people| people.delete(user, now_ms()));
        deleted.await?.ok_or_else(nobody)?;
        panel
            .record(&admin, format!("Deleted the account of user {user}"))
            .await?;
        panel.store().forget_users(&[user.0]).await?;
        Ok(Json(json!({})))
    });
    doing.await.map_err(Refusal::failed)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_is_found_by_a_part_of_the_name_or_the_whole_id() {
        let user = UserRecord {
            user: UserId(1042),
            name: "Nova_Ray".to_owned(),
            display_name: "Ray ✦".to_owned(),
        };
        for text in ["", "nova", "RAY", "✦", " 1042 "] {
            assert!(is_found(&user, text), "{text}");
        }
        for text in ["104", "kestrel"] {
            assert!(!is_found(&user, text), "{text}");
        }
    }

    #[test]
    fn what_a_banned_player_reads_fits_the_end_of_a_connection() {
        let long = shortened(&"é".repeat(LONGEST_WORDS + 1));
        assert_eq!(long.chars().count(), LONGEST_WORDS);
        assert!(long.ends_with('…'));
        let fits = "é".repeat(LONGEST_WORDS);
        assert_eq!(shortened(&fits), fits);
        assert_eq!(for_how_long(None), "for good");
        assert_eq!(for_how_long(Some(1)), "for 1 hour");
        assert_eq!(for_how_long(Some(36)), "for 36 hours");
        assert_eq!(for_how_long(Some(72)), "for 3 days");
    }
}
