//! Game servers: each one and each machine, and starting, draining and stopping a server. Its page
//! is `web/screens/servers.js`.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_roles::{PlaceId, ServerId};
use serde::Deserialize;
use serde_json::{json, Value};

use super::overview::{quoted, words_of};
use crate::ask::Order;
use crate::guard::Admin;
use crate::panel::Shared;
use crate::picture::{seen, Seen};
use crate::refusal::Refusal;
use crate::tasks;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/servers", get(show))
        .route("/v1/admin/servers/start", post(start))
        .route("/v1/admin/servers/drain", post(drain))
        .route("/v1/admin/servers/stop", post(stop))
}

async fn show(State(panel): State<Shared>) -> Result<Json<Value>, Refusal> {
    let seen = seen(&panel).await?;
    let places = seen.picture.places.iter();
    let places = places.map(|place| json!({ "id": place.0, "name": seen.place(*place) }));
    Ok(Json(json!({
        "places": places.collect::<Vec<_>>(),
        "room": seen.room(),
        "servers": seen.servers(),
        "machines": seen.machines(false),
        "agents": !seen.picture.hosts_here,
    })))
}

/// A server in words, for the record of what was done.
fn named(seen: &Seen, server: ServerId) -> String {
    let servers = seen.picture.servers.iter();
    let found = { servers }.find(|one| one.record.server == server);
    match found {
        Some(one) => format!("game server {server} ({})", seen.place(one.record.place)),
        None => format!("game server {server}"),
    }
}

#[derive(Deserialize)]
struct Start {
    place: u64,
}

/// Starts a server of a place, and answers with it once it takes players.
async fn start(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Start>,
) -> Result<Json<Value>, Refusal> {
    let place = PlaceId(given.place);
    let what = format!(
        "Started a game server of {}",
        seen(&panel).await?.place(place)
    );
    let outcome = tasks::run(&panel, &admin, Order::Start { place }, what).await?;
    Ok(Json(
        json!({ "server": outcome.done.first().map(|server| server.0) }),
    ))
}

#[derive(Deserialize)]
struct Which {
    server: u64,
}

async fn drain(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Which>,
) -> Result<Json<Value>, Refusal> {
    let server = ServerId(given.server);
    let what = format!("Drained {}", named(&seen(&panel).await?, server));
    tasks::run(&panel, &admin, Order::Drain { server }, what).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Stop {
    server: u64,
    /// What its players are told; the engine's own words if it is empty.
    message: String,
}

async fn stop(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Stop>,
) -> Result<Json<Value>, Refusal> {
    let server = ServerId(given.server);
    let message = words_of(&given.message)?;
    let name = named(&seen(&panel).await?, server);
    let what = format!("Stopped {name}{}", quoted(&message));
    tasks::run(&panel, &admin, Order::Stop { server, message }, what).await?;
    Ok(Json(json!({})))
}
