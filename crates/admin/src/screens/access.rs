//! Admin access: who is signed in, attempts to sign in and what was done; and the user
//! name, the password, the limits and the addresses allowed. Every change here asks for
//! the password again.

use axum::extract::State;
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::address::Allowed;
use crate::guard::{Admin, Caller};
use crate::panel::Shared;
use crate::refusal::Refusal;
use crate::store::Limits;
use crate::{password, sign_in, wall_clock};

const MINUTE_MS: i64 = 60_000;

/// The most lines shown of each record.
const MOST_LINES: i64 = 200;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/access", get(show))
        .route("/v1/admin/access/login", post(change_login))
        .route("/v1/admin/access/limits", post(change_limits))
        .route("/v1/admin/access/sign-out-others", post(sign_out_others))
}

async fn show(State(panel): State<Shared>, admin: Admin) -> Result<Json<Value>, Refusal> {
    let store = panel.store();
    let limits = store.limits().await?;
    let login = store.login().await?;
    let sessions = store.sessions(&limits, wall_clock()).await?;
    let sessions = sessions.iter().map(|session| {
        json!({
            "browser": session.browser,
            "address": session.address,
            "seen": session.seen_ms,
            "own": session.hash == admin.session,
        })
    });
    let attempts = store.attempts(MOST_LINES).await?;
    let attempts = attempts.iter().map(|line| {
        json!({
            "at": line.ms,
            "address": line.address,
            "outcome": line.what,
            "times": line.times,
        })
    });
    let actions = store.actions(MOST_LINES).await?;
    let actions = actions
        .iter()
        .map(|line| json!({ "at": line.ms, "address": line.address, "action": line.what }));
    Ok(Json(json!({
        "name": login.map(|login| login.name),
        "address": admin.address.to_string(),
        "listen": panel.listen().to_string(),
        "limits": shown(&limits),
        "sessions": sessions.collect::<Vec<_>>(),
        "attempts": attempts.collect::<Vec<_>>(),
        "actions": actions.collect::<Vec<_>>(),
    })))
}

fn shown(limits: &Limits) -> Value {
    json!({
        "tries": limits.tries,
        "wait": limits.wait_ms / MINUTE_MS,
        "idle": limits.idle_ms / MINUTE_MS,
        "life": limits.life_ms / MINUTE_MS,
        "allowed": limits.allowed.to_string(),
    })
}

#[derive(Deserialize)]
struct NewLogin {
    /// The password now.
    password: String,
    name: String,
    /// Empty to keep the one there is.
    new_password: String,
}

/// Changes the user name, the password or both, and ends every session but the one it is
/// done from, which goes on under a new token.
async fn change_login(
    State(panel): State<Shared>,
    admin: Admin,
    caller: Caller,
    headers: HeaderMap,
    Json(given): Json<NewLogin>,
) -> Result<Response, Refusal> {
    let limits = panel.password_again(&admin, &given.password).await?;
    let name = password::name(&given.name).map_err(Refusal::wrong)?;
    let changes_password = !given.new_password.is_empty();
    let hash = if changes_password {
        password::check(&given.new_password, &name).map_err(Refusal::wrong)?;
        let hashing = tokio::task::spawn_blocking(move || password::hash(&given.new_password));
        let hash = hashing.await.map_err(Refusal::failed)?;
        Some(hash.map_err(Refusal::failed)?)
    } else {
        None
    };
    let _door = panel.door().lock().await;
    let store = panel.store();
    let now = store.login().await?;
    let now = now.ok_or_else(|| Refusal::failed("there is no password"))?;
    let changes_name = now.name != name;
    if !changes_name && !changes_password {
        return Err(Refusal::wrong("Nothing is changed."));
    }
    store.set_login(&name, &hash.unwrap_or(now.hash)).await?;
    let browser = sign_in::browser(&headers);
    let cookie = sign_in::start_session(&panel, &caller, &browser, &limits).await?;
    let what = match (changes_name, changes_password) {
        (true, true) => format!("Changed the username to {name}, and the password"),
        (true, false) => format!("Changed the username to {name}"),
        _ => "Changed the password".to_owned(),
    };
    panel.record(&admin, what).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({}))).into_response())
}

#[derive(Deserialize)]
struct NewLimits {
    password: String,
    tries: i64,
    /// In minutes, as the two below.
    wait: i64,
    idle: i64,
    life: i64,
    allowed: String,
}

impl NewLimits {
    fn read(&self) -> Result<Limits, String> {
        let within = |what: &str, given: i64, least: i64, most: i64| {
            let fits = (least..=most).contains(&given);
            fits.then_some(given)
                .ok_or_else(|| format!("{what} must be from {least} to {most}."))
        };
        let wait = within("The minutes an address waits", self.wait, 5, 1440)?;
        let idle = within("The minutes with no activity", self.idle, 5, 1440)?;
        let life = within("The minutes a session lasts", self.life, 15, 1440)?;
        Ok(Limits {
            tries: within("The number of wrong passwords", self.tries, 1, 10)?,
            wait_ms: wait * MINUTE_MS,
            idle_ms: idle * MINUTE_MS,
            life_ms: life * MINUTE_MS,
            allowed: Allowed::parse(&self.allowed)?,
        })
    }
}

async fn change_limits(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<NewLimits>,
) -> Result<Json<Value>, Refusal> {
    let limits = given.read().map_err(Refusal::wrong)?;
    if !limits.allowed.holds(admin.address) {
        return Err(Refusal::wrong(format!(
            "That would shut you out: your address, {}, is not among them.",
            admin.address
        )));
    }
    let before = panel.password_again(&admin, &given.password).await?;
    let what = changes(&before, &limits);
    if what.is_empty() {
        return Err(Refusal::wrong("Nothing is changed."));
    }
    panel.store().set_limits(&limits).await?;
    panel
        .record(&admin, format!("Changed {}", what.join("; ")))
        .await?;
    Ok(Json(json!({ "limits": shown(&limits) })))
}

/// What is different, in words.
fn changes(before: &Limits, after: &Limits) -> Vec<String> {
    let minutes = |ms: i64| format!("{} minutes", ms / MINUTE_MS);
    let listed = |limits: &Limits| match limits.allowed.to_string() {
        none if none.is_empty() => "any".to_owned(),
        some => some,
    };
    type Said<'a> = &'a dyn Fn(&Limits) -> String;
    let fields: [(&str, Said); 5] = [
        ("wrong passwords before a wait", &|l| l.tries.to_string()),
        ("the wait", &|l| minutes(l.wait_ms)),
        ("the sign-out after no activity", &|l| minutes(l.idle_ms)),
        ("the sign-out in any case", &|l| minutes(l.life_ms)),
        ("the addresses allowed", &listed),
    ];
    fields
        .iter()
        .map(|(what, said)| (what, said(before), said(after)))
        .filter(|(_, before, after)| before != after)
        .map(|(what, before, after)| format!("{what} from {before} to {after}"))
        .collect()
}

#[derive(Deserialize)]
struct Confirmed {
    password: String,
}

async fn sign_out_others(
    State(panel): State<Shared>,
    admin: Admin,
    Json(given): Json<Confirmed>,
) -> Result<Json<Value>, Refusal> {
    panel.password_again(&admin, &given.password).await?;
    panel.store().end_others(&admin.session).await?;
    panel
        .record(&admin, "Signed out every other session")
        .await?;
    Ok(Json(json!({})))
}
