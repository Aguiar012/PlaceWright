//! The restart, which more than one screen asks for: `web/restart.js` has its button.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_native::files;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::ask::{Ask, Restart};
use crate::guard::Admin;
use crate::panel::Shared;
use crate::refusal::Refusal;

/// The longest players are given before a restart, in seconds.
const MOST_WARNING: u64 = 60 * 60;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/restart", get(show).post(restart))
        .route("/v1/admin/restart/call-off", post(call_off))
}

/// When the game was started, which tells the page that a restart is over, how that went, and
/// how long is left to the next if one is coming.
async fn show(State(panel): State<Shared>) -> Result<Json<Value>, Refusal> {
    let game = panel.ask(Ask::Game).await?;
    Ok(Json(json!({
        "started": panel.started_ms(),
        "restarted": panel.config().restarted,
        "restarts_in": game.restarts_in,
    })))
}

#[derive(Deserialize)]
struct Asked {
    password: String,
    /// How many seconds players are given; 0 restarts at once.
    warn: u64,
}

async fn restart(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Asked>,
) -> Result<Json<Restart>, Refusal> {
    if given.warn > MOST_WARNING {
        return Err(Refusal::wrong("Players can be given an hour at most."));
    }
    panel.password_again(&admin, &given.password).await?;
    // Found out now, while the game still runs.
    let checking = panel.clone();
    let checked = tokio::task::spawn_blocking(move || {
        let config = checking.config();
        let Some(file) = &config.file else {
            return Ok(());
        };
        let text = files::read_text(&file.path)?;
        (config.check)(&text).map(|_| ())
    });
    checked.await.map_err(Refusal::failed)?.map_err(|why| {
        Refusal::wrong(format!(
            "The config file will not do as it is now, so the game goes on as it is: {why}"
        ))
    })?;
    let what = match given.warn {
        0 => "Restarted the game".to_owned(),
        warn => format!("Asked for a restart of the game in {warn} seconds"),
    };
    panel.record(&admin, what).await?;
    let in_seconds = given.warn;
    let told = panel.ask(|reply| Ask::Restart { in_seconds, reply });
    told.await.map(Json)
}

async fn call_off(State(panel): State<Shared>, admin: Admin) -> Result<Json<Value>, Refusal> {
    if !panel.ask(Ask::CallOffRestart).await? {
        return Err(Refusal::wrong("No restart is coming."));
    }
    panel.record(&admin, "Called off the restart").await?;
    Ok(Json(json!({})))
}
