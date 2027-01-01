//! The page on the game's own server where a player deletes their account without the game,
//! and what it asks.
//!
//! The page is a client like another: what it asks becomes the frames of
//! `placewright_login::wire`, so the login's checks and the limits on tries are the ones
//! every client meets, and the account deleted is the one the login proves. The login is in the
//! page's memory alone and in no cookie, so a request another site has a browser make carries
//! none; and a `GET` only shows the page.

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_login::pages::{read_query, Provider, Trip};
use placewright_login::{login_request, read_login};
use placewright_roles::{
    hex, Challenge, EnterAs, GameId, LoginAsk, LoginReply, Logins, Secret, SessionToken, SignIn,
};
use serde_json::{json, Value};

use crate::coordinator::face::{ask_client, not_found, Faced, Peer, PRIVACY_POLICY};

/// Where the page is.
pub const DELETE_ACCOUNT: &str = "/delete-account";

const PAGE: &str = include_str!("account/page.html");
const STYLE: &str = include_str!("account/page.css");
const SCRIPT: &str = include_str!("account/page.js");

/// Scripts, pictures and answers of this server alone, in no other site's frame.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
                      connect-src 'self'; form-action 'self'; base-uri 'none'; \
                      frame-ancestors 'none'";

/// What the page says and asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountPage {
    pub game: GameId,
    /// The game's name.
    pub name: String,
    pub logins: Logins,
    /// Where players write to, an address for mail or another, if its developer said.
    pub contact: Option<String>,
    /// Whether the game has the menu, where a player deletes their account too.
    pub menu: bool,
}

pub(super) fn routes() -> Router<Faced> {
    let file = |kind: &'static str, bytes: &'static [u8]| {
        get(move || async move { answer(kind, bytes.to_vec()) })
    };
    Router::new()
        .route(DELETE_ACCOUNT, get(page))
        .route(
            "/delete-account/page.css",
            file("text/css; charset=utf-8", STYLE.as_bytes()),
        )
        .route(
            "/delete-account/page.js",
            file("text/javascript; charset=utf-8", SCRIPT.as_bytes()),
        )
        .route(
            "/delete-account/steam.png",
            file(
                "image/png",
                include_bytes!("../../../../assets/signin/steam.png"),
            ),
        )
        .route(
            "/delete-account/google.png",
            file(
                "image/png",
                include_bytes!("../../../../assets/signin/google.png"),
            ),
        )
        .route("/v1/account/trip", post(trip))
        .route("/v1/account/log-in", post(log_in))
        .route("/v1/account/log-off", post(log_off))
        .route("/v1/account/delete", post(delete))
}

fn answer(kind: &'static str, bytes: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        bytes,
    )
        .into_response()
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

async fn page(State(faced): State<Faced>) -> Response {
    let Some(about) = &faced.files.account else {
        return not_found();
    };
    let page = written(about, faced.files.privacy_policy.is_some());
    answer("text/html; charset=utf-8", page.into_bytes())
}

/// The page of a game.
fn written(about: &AccountPage, has_policy: bool) -> String {
    let game = escaped(&about.name);
    let here = about.logins.on_a_page();
    let mut log_in = String::new();
    if here.email || here.steam || here.google {
        log_in += "<h2>Log in to show that it is yours</h2>\n";
    }
    if here.email {
        log_in += "<form id=\"log-in\">\n\
            <input id=\"email\" type=\"email\" placeholder=\"Email\" aria-label=\"Email\" \
            autocomplete=\"username\" maxlength=\"254\" required>\n\
            <input id=\"password\" type=\"password\" placeholder=\"Password\" \
            aria-label=\"Password\" autocomplete=\"current-password\" maxlength=\"128\" \
            required>\n\
            <button type=\"submit\">Log in</button>\n</form>\n";
    }
    for (on, way, words) in [
        (here.steam, "steam", "Sign in through Steam"),
        (here.google, "google", "Sign in with Google"),
    ] {
        if on {
            log_in += &format!(
                "<button id=\"{way}\" class=\"provider\" type=\"button\">\
                 <img src=\"/delete-account/{way}.png\" alt=\"{words}\"></button>\n"
            );
        }
    }
    // Those whose login no page can make.
    let in_game = match about.menu {
        true => {
            "open the game where you play it, open its menu, and choose Delete account beside your \
             name"
        }
        false => "write to the makers of the game, as it says below",
    };
    if about.logins.google && !here.google {
        log_in += &format!("<h2>If you log in with Google</h2>\n<p>Then {in_game}.</p>\n");
    }
    if about.logins.guest {
        log_in += &format!(
            "<h2>If you play as a guest</h2>\n<p>Only the device or the browser you play with \
             knows which guest you are. {}</p>\n",
            match about.menu {
                true => format!("There, {in_game}."),
                false => "So write to the makers of the game, as it says below.".to_owned(),
            }
        );
    }
    let write = match about.contact.as_deref().map(str::trim) {
        Some(contact) if contact.contains('@') && !contact.contains("://") => format!(
            "Write to <a href=\"mailto:{0}\">{0}</a>, say that it is about {game}, and give the \
             name you are shown by in it. You may be asked something that shows the account is \
             yours.",
            escaped(contact)
        ),
        Some(contact) => format!(
            "Write to the makers of the game at {}, say that it is about {game}, and give the \
             name you are shown by in it. You may be asked something that shows the account is \
             yours.",
            escaped(contact)
        ),
        None => format!(
            "Write to the makers of {game}, at the address on its page in the store or on its \
             website, and give the name you are shown by in it."
        ),
    };
    let policy = match has_policy {
        true => format!(" More is in the <a href=\"{PRIVACY_POLICY}\">privacy policy</a>."),
        false => String::new(),
    };
    // The name goes in last, so that none of it is taken for a place of another.
    PAGE.replace("{{policy}}", &policy)
        .replace("{{log-in}}", &log_in)
        .replace("{{write}}", &write)
        .replace("{{game}}", &game)
}

/// A refusal in words for the player.
fn refused(status: StatusCode, why: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "why": why })),
    )
        .into_response()
}

/// Asks the coordinator as a client does.
async fn ask(
    faced: &Faced,
    peer: Peer,
    headers: &HeaderMap,
    ask: LoginAsk,
) -> Result<LoginReply, Response> {
    let reply = ask_client(faced, peer, headers, login_request(ask)).await;
    let Some(bytes) = reply else {
        let why = "The game's server is stopping. Try again in a minute.";
        return Err(refused(StatusCode::SERVICE_UNAVAILABLE, why));
    };
    read_login(&bytes).map_err(|why| refused(StatusCode::FORBIDDEN, &why))
}

fn said(body: Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn unexpected() -> Response {
    refused(
        StatusCode::BAD_REQUEST,
        "The page asked for what cannot be read.",
    )
}

/// What a request of the page says. One that is no JSON is refused: a form of another site
/// cannot send it, and a script of another site is asked for leave first, which it is not
/// given.
fn read(
    faced: &Faced,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(AccountPage, Value), Response> {
    let Some(about) = &faced.files.account else {
        return Err(not_found());
    };
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let kind = text(header::CONTENT_TYPE).unwrap_or_default();
    let is_json = kind.split(';').next().map(str::trim) == Some("application/json");
    let site = text(header::HeaderName::from_static("sec-fetch-site"));
    if !is_json || site.is_some_and(|site| site != "same-origin") {
        return Err(refused(
            StatusCode::FORBIDDEN,
            "Only the game's own page may ask this.",
        ));
    }
    let body = serde_json::from_slice(body).map_err(|_| unexpected())?;
    Ok((about.clone(), body))
}

fn text<'a>(body: &'a Value, name: &str) -> &'a str {
    body[name].as_str().unwrap_or_default()
}

fn provider(way: &str) -> Option<Provider> {
    match way {
        "steam" => Some(Provider::Steam),
        "google" => Some(Provider::GoogleToken),
        _ => None,
    }
}

/// The trip to a provider's page with a challenge.
fn trip_of(about: &AccountPage, body: &Value, challenge: Challenge) -> Option<Trip> {
    Some(Trip {
        provider: provider(text(body, "way"))?,
        challenge,
        client: about.logins.google_web_client.clone().unwrap_or_default(),
        // For a code alone, which a page does not ask for.
        verifier: Secret(String::new()),
        back_to: text(body, "back").to_owned(),
    })
}

/// Gives the address of a provider's page, which sends the player back here.
async fn trip(
    State(faced): State<Faced>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (about, body) = match read(&faced, &headers, &body) {
        Ok(read) => read,
        Err(refused) => return refused,
    };
    if provider(text(&body, "way")).is_none() {
        return unexpected();
    }
    let challenge = match ask(&faced, peer, &headers, LoginAsk::Challenge).await {
        Ok(LoginReply::Challenge(challenge)) => challenge,
        Ok(_) => return unexpected(),
        Err(refused) => return refused,
    };
    let Some(trip) = trip_of(&about, &body, challenge) else {
        return unexpected();
    };
    said(json!({ "address": trip.address(), "challenge": hex::encode(&challenge.0) }))
}

/// Logs in with what the page gives, and answers with the login and whose it is. An account
/// that is not there and a wrong password are refused alike.
async fn log_in(
    State(faced): State<Faced>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (about, body) = match read(&faced, &headers, &body) {
        Ok(read) => read,
        Err(refused) => return refused,
    };
    let sign_in = if text(&body, "way") == "email" {
        SignIn::Email {
            email: text(&body, "email").to_owned(),
            password: Secret(text(&body, "password").to_owned()),
        }
    } else {
        let challenge = hex::decode_array(text(&body, "challenge")).map(Challenge);
        let Some(trip) = challenge.and_then(|challenge| trip_of(&about, &body, challenge)) else {
            return unexpected();
        };
        match trip.sign_in(&read_query(text(&body, "sent"))) {
            Ok(sign_in) => sign_in,
            Err(why) => return refused(StatusCode::FORBIDDEN, &why),
        }
    };
    match ask(
        &faced,
        peer,
        &headers,
        LoginAsk::SignIn(about.game, sign_in),
    )
    .await
    {
        Ok(LoginReply::SignedIn(signed_in)) => said(json!({
            "token": hex::encode(&signed_in.token.0),
            "name": signed_in.user.name,
        })),
        Ok(_) => unexpected(),
        Err(refused) => refused,
    }
}

fn token_of(body: &Value) -> Option<SessionToken> {
    hex::decode_array(text(body, "token")).map(SessionToken)
}

async fn log_off(
    State(faced): State<Faced>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let token = match read(&faced, &headers, &body) {
        Ok((_, body)) => token_of(&body),
        Err(refused) => return refused,
    };
    let Some(token) = token else {
        return unexpected();
    };
    match ask(&faced, peer, &headers, LoginAsk::SignOff(token)).await {
        Ok(_) => said(json!({})),
        Err(refused) => refused,
    }
}

/// Deletes the account of the login the page made.
async fn delete(
    State(faced): State<Faced>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (about, body) = match read(&faced, &headers, &body) {
        Ok(read) => read,
        Err(refused) => return refused,
    };
    let Some(token) = token_of(&body) else {
        return unexpected();
    };
    let login = EnterAs::Session(token);
    match ask(&faced, peer, &headers, LoginAsk::Delete(about.game, login)).await {
        Ok(LoginReply::Deleted) => said(json!({})),
        Ok(_) => unexpected(),
        Err(refused) => refused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(logins: Logins, contact: Option<&str>) -> AccountPage {
        AccountPage {
            game: GameId(1),
            name: "Ada & <b>Co</b>".to_owned(),
            logins,
            contact: contact.map(str::to_owned),
            menu: true,
        }
    }

    #[test]
    fn the_page_names_the_game_and_has_the_ways_it_has() {
        let guests = written(&about(Logins::default(), None), false);
        assert!(guests.contains("<title>Delete your account in Ada &amp; &lt;b&gt;Co"));
        assert!(
            !guests.contains("<b>") && !guests.contains("{{"),
            "{guests}"
        );
        assert!(guests.contains("If you play as a guest") && guests.contains("its menu"));
        let without = AccountPage {
            menu: false,
            ..about(Logins::default(), None)
        };
        assert!(!written(&without, false).contains("menu"));
        assert!(!guests.contains("id=\"log-in\"") && !guests.contains("privacy policy"));
        let every = Logins {
            guest: false,
            steam: true,
            google: true,
            email: true,
            google_client: Some("desktop".to_owned()),
            ..Logins::default()
        };
        let all = written(&about(every.clone(), Some("ada@example.com")), true);
        for part in [
            "id=\"log-in\"",
            "id=\"steam\"",
            "If you log in with Google",
            "mailto:ada@example.com",
            "href=\"/privacy-policy\"",
        ] {
            assert!(all.contains(part), "{part}");
        }
        assert!(!all.contains("as a guest") && !all.contains("id=\"google\""));
        let web = Logins {
            google_web_client: Some("web".to_owned()),
            ..every
        };
        assert!(written(&about(web, None), false).contains("id=\"google\""));
    }
}
