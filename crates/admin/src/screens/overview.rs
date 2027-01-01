//! Overview: what is wrong, today, the servers and machines, and what happened last. Its page is
//! `web/screens/overview.js`.

use std::time::Duration;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_roles::LONGEST_WORDS;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::timeout;

use crate::ask::{Event, Happened, Order};
use crate::guard::Admin;
use crate::panel::Shared;
use crate::picture::{seen, Seen};
use crate::query::Query;
use crate::refusal::Refusal;
use crate::screens::sales_since;
use crate::tasks;

/// How many of the last things that happened are shown.
const MOST_EVENTS: usize = 8;
/// How long today's sales are waited for.
const SALES_WITHIN: Duration = Duration::from_secs(2);

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/overview", get(show))
        .route("/v1/admin/announce", post(announce))
}

/// `from` is when the day of whoever looks began, in milliseconds since 1970.
async fn show(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let from: u64 = query.must("from")?;
    let seen = seen(&panel).await?;
    let counted = panel.desk().counted(from).await;
    let crashes = seen.picture.crashes.iter();
    let crashes: Vec<_> = crashes.filter(|crash| crash.at_ms >= from).collect();
    let today = json!({
        "players": counted.map(|counted| json!([counted.here, counted.new])),
        "servers": seen.picture.servers.len(),
        "room": seen.room(),
        "crashes": crashes.len(),
        "crashed": crashes.last().map(|last| json!([last.server.0, last.at_ms])),
        "sales": sales_today(&panel, from).await,
    });
    Ok(Json(json!({
        "wrong": seen.wrong(),
        "today": today,
        "servers": seen.servers(),
        "machines": seen.machines(true),
        "events": events(&panel, &seen).await?,
        "chart": players_over_a_day(&panel).await?,
    })))
}

/// What was sold since a time. A data store that is slow or does not answer leaves it out, and
/// keeps nothing else from being shown.
async fn sales_today(panel: &Shared, from_ms: u64) -> Option<Value> {
    let sales = timeout(SALES_WITHIN, sales_since(panel, from_ms)).await;
    let sales = sales.ok()?.ok()??;
    Some(json!({ "orders": sales.sales.given, "money": sales.in_words() }))
}

/// How many played over the last 24 hours, for the page's `playersChart`. Nothing keeps that yet,
/// so the page says so.
async fn players_over_a_day(_panel: &Shared) -> Result<Option<Value>, Refusal> {
    Ok(None)
}

/// What happened last in the game, and what the admin did, the newest first.
async fn events(panel: &Shared, seen: &Seen) -> Result<Vec<Value>, Refusal> {
    let crashes = &seen.picture.crashes;
    let crashed = |server| crashes.iter().any(|crash| crash.server == server);
    let mut all: Vec<(i64, Value)> = Vec::new();
    for Event { at_ms, what } in seen.picture.events.iter().rev().take(MOST_EVENTS) {
        let words = match what {
            Happened::Joined { user, server } => {
                format!("{} joined game server {server}", user.name)
            }
            Happened::Started {
                server,
                place,
                agent,
            } => format!(
                "Game server {server} ({}) started on {}",
                seen.place(*place),
                seen.on(*agent)
            ),
            // That is told of as a crash.
            Happened::Ended { server, .. } if crashed(*server) => continue,
            Happened::Ended { server, place } => {
                format!("Game server {server} ({}) stopped", seen.place(*place))
            }
        };
        all.push((*at_ms as i64, json!({ "words": words })));
    }
    for crash in crashes.iter().rev().take(MOST_EVENTS) {
        let bad = format!("Game server {} crashed.", crash.server);
        let words = match crash.players {
            0 => "Nobody was playing on it".to_owned(),
            1 => "1 player lost their connection".to_owned(),
            n => format!("{n} players lost their connection"),
        };
        all.push((crash.at_ms as i64, json!({ "bad": bad, "words": words })));
    }
    for done in panel.store().actions(MOST_EVENTS as i64).await? {
        all.push((done.ms, json!({ "words": done.what })));
    }
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    all.truncate(MOST_EVENTS);
    let all = all.into_iter().map(|(at, mut event)| {
        event["at"] = at.into();
        event
    });
    Ok(all.collect())
}

/// Words a player is to read: trimmed, and no longer than the coordinator sends.
pub(super) fn words_of(given: &str) -> Result<String, Refusal> {
    let words = given.trim();
    match words.chars().count() > LONGEST_WORDS {
        true => Err(Refusal::wrong(format!(
            "What players are told may have {LONGEST_WORDS} characters at most."
        ))),
        false => Ok(words.to_owned()),
    }
}

/// Words as they are written down after what was done with them, if there are any.
pub(super) fn quoted(words: &str) -> String {
    match words {
        "" => String::new(),
        words => format!(": \"{words}\""),
    }
}

#[derive(Deserialize)]
struct Announcement {
    text: String,
}

/// Tells everyone who plays. Answers how many servers showed it, and why others did not.
async fn announce(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Announcement>,
) -> Result<Json<Value>, Refusal> {
    let text = words_of(&given.text)?;
    if text.is_empty() {
        return Err(Refusal::wrong("There is nothing to announce."));
    }
    let what = format!("Announced to all players{}", quoted(&text));
    let outcome = tasks::run(&panel, &admin, Order::Announce { text }, what).await?;
    Ok(Json(json!({
        "servers": outcome.done.len(),
        "failed": tasks::why_not(&outcome),
    })))
}
