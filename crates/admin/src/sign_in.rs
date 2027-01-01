//! Signing in and out, and the password asked for again.

use std::net::IpAddr;

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::address::network;
use crate::attempts::{hour_has_room, Held, HOUR_MS, OWN_FOR_MS};
use crate::guard::{Admin, Caller};
use crate::panel::Shared;
use crate::refusal::Refusal;
use crate::store::{token_hash, Limits, Outcome};
use crate::{password, wall_clock};

/// What an address that is not one of those allowed is told.
pub(crate) const NOT_ALLOWED: &str =
    "This address is not one the admin panel may be used from. On the server, \
     placewright-server admin allow-any-address allows any.";

/// Where the game's icon is, which needs no sign-in.
const ICON: &str = "/v1/admin/icon";

/// The bytes of a session's token.
const TOKEN_LEN: usize = 32;

/// What can be asked without having signed in.
pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/front", get(front))
        .route(ICON, get(icon))
        .route("/v1/admin/sign-in", post(sign_in))
        .route("/v1/admin/sign-out", post(sign_out))
}

/// The game's name, as the sign-in shows it.
async fn front(State(panel): State<Shared>) -> Response {
    let front = panel.front();
    Json(json!({
        "name": front.name,
        "address": front.address,
        "icon": front.icon.as_ref().map(|_| ICON),
    }))
    .into_response()
}

async fn icon(State(panel): State<Shared>) -> Result<Response, Refusal> {
    let icon = panel.front().icon.clone();
    let icon = icon.ok_or_else(|| Refusal::not_found("The game has no icon."))?;
    let kept = [
        (header::CONTENT_TYPE, "image/png"),
        (header::CACHE_CONTROL, "private, max-age=300"),
    ];
    Ok((kept, icon).into_response())
}

#[derive(Deserialize)]
struct SignIn {
    name: String,
    password: String,
}

async fn sign_in(
    State(panel): State<Shared>,
    caller: Caller,
    headers: HeaderMap,
    Json(given): Json<SignIn>,
) -> Result<Response, Refusal> {
    let old = token(&panel, &headers);
    let browser = browser(&headers);
    // A task of its own, so that one who hangs up is counted all the same.
    let task = tokio::spawn(async move {
        let _door = panel.door().lock().await;
        let limits = look_at(&panel, caller.address, Some(given.name), given.password).await?;
        let address = caller.address.to_string();
        let counted = network(caller.address).to_string();
        let store = panel.store();
        let now = wall_clock();
        store
            .add_attempt(&address, &counted, Outcome::SignedIn, now)
            .await?;
        if let Some(old) = old {
            store.end_session(&token_hash(&old)).await?;
        }
        start_session(&panel, &caller, &browser, &limits).await
    });
    let cookie = task.await.map_err(Refusal::failed)??;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({}))).into_response())
}

/// Starts a session, and gives the cookie that holds its token.
pub(crate) async fn start_session(
    panel: &Shared,
    caller: &Caller,
    browser: &str,
    limits: &Limits,
) -> Result<HeaderValue, Refusal> {
    let mut token = [0; TOKEN_LEN];
    getrandom::fill(&mut token).map_err(Refusal::failed)?;
    let address = caller.address.to_string();
    let now = wall_clock();
    let store = panel.store();
    store.add_session(&token, &address, browser, now).await?;
    let hex: String = token.iter().map(|byte| format!("{byte:02x}")).collect();
    cookie(panel, &hex, limits.life_ms / 1000, caller.over_https)
}

async fn sign_out(
    State(panel): State<Shared>,
    caller: Caller,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    if let Some(token) = token(&panel, &headers) {
        panel.store().end_session(&token_hash(&token)).await?;
    }
    let cookie = cookie(&panel, "", 0, caller.over_https)?;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({}))).into_response())
}

/// The cookie's name. Cookies do not tell ports apart, and a machine may have the panels of
/// several games, so it has the port.
fn cookie_name(panel: &Shared) -> String {
    format!("placewright-admin-{}", panel.listen().port())
}

fn cookie(panel: &Shared, token: &str, seconds: i64, https: bool) -> Result<HeaderValue, Refusal> {
    let name = cookie_name(panel);
    let secure = if https { "; Secure" } else { "" };
    let cookie = format!(
        "{name}={token}; Path=/v1/admin/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}"
    );
    HeaderValue::from_str(&cookie).map_err(Refusal::failed)
}

/// The token a request's cookie holds.
pub(crate) fn token(panel: &Shared, headers: &HeaderMap) -> Option<Vec<u8>> {
    let name = cookie_name(panel);
    let given = headers.get_all(header::COOKIE).iter();
    let hex = given
        .filter_map(|line| line.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(given, _)| *given == name)?
        .1;
    if hex.len() != 2 * TOKEN_LEN || !hex.is_ascii() {
        return None;
    }
    (0..TOKEN_LEN)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// Looks whether a password is the admin's, and with a `name` whether that is, if the
/// address may try at all; what it gives wrong is counted and written down. The
/// [door](Shared::door) is held by whoever calls. Gives the limits.
async fn look_at(
    panel: &Shared,
    address: IpAddr,
    name: Option<String>,
    given: String,
) -> Result<Limits, Refusal> {
    let store = panel.store();
    let now = wall_clock();
    let limits = store.limits().await?;
    let counted = network(address).to_string();
    let shown = address.to_string();
    if !limits.allowed.holds(address) {
        let outcome = Outcome::NotAllowed;
        store.add_attempt(&shown, &counted, outcome, now).await?;
        return Err(Refusal::forbidden(NOT_ALLOWED));
    }
    let held = store.held(&counted).await?;
    if held.left(now) > 0 {
        let outcome = Outcome::MustWait;
        store.add_attempt(&shown, &counted, outcome, now).await?;
        return Err(must_wait(held.left(now)));
    }
    let own = store.signed_in_since(&counted, now - OWN_FOR_MS).await?;
    if !hour_has_room(store.tried_since(now - HOUR_MS).await?, own) {
        let outcome = Outcome::FullHour;
        store.add_attempt(&shown, &counted, outcome, now).await?;
        return Err(Refusal::too_many(
            "There have been too many attempts to sign in, from everywhere together. Try again \
             in an hour, or from an address you have signed in from before.",
            HOUR_MS,
        ));
    }
    let login = store.login().await?;
    let login = login.ok_or_else(|| Refusal::failed("there is no password"))?;
    // The hash is looked at whatever the name is, and the two are judged together, so that
    // neither the words nor the time tell which was wrong.
    let hash = login.hash;
    let right = tokio::task::spawn_blocking(move || password::is_right(&given, &hash));
    let right = right.await.map_err(Refusal::failed)?;
    let asks_name = name.is_some();
    if right & name.is_none_or(|name| name.trim() == login.name) {
        store.set_held(&counted, Held::default()).await?;
        return Ok(limits);
    }
    let held = held.after_a_wrong_one(now, limits.tries, limits.wait_ms);
    store.set_held(&counted, held).await?;
    let outcome = Outcome::Wrong;
    store.add_attempt(&shown, &counted, outcome, now).await?;
    Err(match (held.left(now), asks_name) {
        (0, true) => Refusal::forbidden("The username or the password is wrong."),
        (0, false) => Refusal::forbidden("The password is wrong."),
        (left, _) => must_wait(left),
    })
}

fn must_wait(left: i64) -> Refusal {
    let minutes = (left.max(0) as u64).div_ceil(60_000);
    let wait = match minutes {
        ..=1 => "a minute".to_owned(),
        2..=119 => format!("{minutes} minutes"),
        _ => format!("{} hours", minutes.div_ceil(60)),
    };
    Refusal::too_many(
        format!("Too many wrong passwords came from this address. Try again in {wait}."),
        left,
    )
}

impl Shared {
    /// Asks for the password again, before what an unlocked computer must not be enough
    /// for: `given` is what the page's `askPassword` gave. A wrong one counts as at the
    /// sign-in, so that whoever has the session cannot guess it here.
    pub(crate) async fn password_again(
        &self,
        admin: &Admin,
        given: &str,
    ) -> Result<Limits, Refusal> {
        let (panel, address, given) = (self.clone(), admin.address, given.to_owned());
        let task = tokio::spawn(async move {
            let _door = panel.door().lock().await;
            look_at(&panel, address, None, given).await
        });
        task.await.map_err(Refusal::failed)?
    }
}

/// A browser and its system, as `Chrome, Windows`, of what it says it is.
pub(crate) fn browser(headers: &HeaderMap) -> String {
    let says = headers.get(header::USER_AGENT);
    let says = says.and_then(|says| says.to_str().ok()).unwrap_or_default();
    // Every browser names those it stands in for, so the order matters.
    let first = |known: &[(&str, &'static str)]| {
        let found = known.iter().find(|(mark, _)| says.contains(mark));
        found.map(|(_, name)| *name)
    };
    let browser = first(&[
        ("Edg", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("CriOS/", "Chrome"),
        ("Safari/", "Safari"),
    ]);
    let system = first(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Mac OS X", "Mac"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ]);
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser}, {system}"),
        (Some(one), None) | (None, Some(one)) => one.to_owned(),
        (None, None) => "Another program".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_named_by_what_it_is() {
        let of = |says: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::USER_AGENT, says.parse().unwrap());
            browser(&headers)
        };
        let chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like \
                      Gecko) Chrome/140.0.0.0 Safari/537.36";
        assert_eq!(of(chrome), "Chrome, Windows");
        assert_eq!(of(&format!("{chrome} Edg/140.0")), "Edge, Windows");
        assert_eq!(
            of("Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Version/19.0 Safari/604.1"),
            "Safari, iPhone"
        );
        assert_eq!(of("<b>curl</b>"), "Another program");
    }
}
