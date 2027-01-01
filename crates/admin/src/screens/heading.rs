//! The heading of every screen: who the admin is and how the game is doing.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::ask::{Ask, Game};
use crate::panel::Shared;
use crate::refusal::Refusal;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/game", get(game))
        .route("/v1/admin/who", get(who))
}

async fn game(State(panel): State<Shared>) -> Result<Json<Game>, Refusal> {
    panel.ask(Ask::Game).await.map(Json)
}

/// The admin's user name. The page asks at its start whether anyone is signed in.
async fn who(State(panel): State<Shared>) -> Result<Json<Value>, Refusal> {
    let login = panel.store().login().await?;
    Ok(Json(json!({ "name": login.map(|login| login.name) })))
}
