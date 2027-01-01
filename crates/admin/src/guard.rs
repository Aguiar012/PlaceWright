//! What every request passes before anything answers it: whose page it comes from, what
//! address it is counted under and, for a screen's, whether someone is signed in.

use std::net::IpAddr;

use axum::extract::connect_info::ConnectInfo;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::address;
use crate::panel::Shared;
use crate::refusal::Refusal;
use crate::serve::Peer;
use crate::{sign_in, wall_clock};

/// The page marks with this header what it asks by itself, which is nothing the admin did.
const BY_ITSELF: &str = "x-by-itself";

/// What the page may load and do: its own files and the panel's own routes, in no frame.
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'self'; \
    style-src 'self'; font-src 'self'; img-src 'self'; connect-src 'self'; \
    form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

/// Who makes a request, signed in or not.
#[derive(Clone, Debug)]
pub(crate) struct Caller {
    pub address: IpAddr,
    /// Whether the page that asks came over HTTPS, known of a request that changes
    /// something.
    pub over_https: bool,
}

/// The admin, signed in: every route of a screen is asked by one.
#[derive(Clone, Debug)]
pub(crate) struct Admin {
    pub address: IpAddr,
    /// The hash of their session.
    pub session: Vec<u8>,
}

impl<S: Sync> FromRequestParts<S> for Caller {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Caller, Refusal> {
        let caller = parts.extensions.get::<Caller>().cloned();
        caller.ok_or_else(|| Refusal::failed("a request came past the guard"))
    }
}

impl<S: Sync> FromRequestParts<S> for Admin {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Admin, Refusal> {
        let admin = parts.extensions.get::<Admin>().cloned();
        admin.ok_or_else(|| Refusal::signed_out("Sign in first."))
    }
}

fn text(headers: &HeaderMap, name: HeaderName) -> &str {
    let value = headers.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}

/// Every request, whatever it is for, and every answer.
pub(crate) async fn every_request(
    State(panel): State<Shared>,
    ConnectInfo(Peer(peer)): ConnectInfo<Peer>,
    mut request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let caller = is_ours(&panel, request.method(), headers).map(|over_https| Caller {
        address: address::of_request(peer.ip(), headers),
        over_https,
    });
    let mut response = match caller {
        Ok(caller) => {
            request.extensions_mut().insert(caller);
            next.run(request).await
        }
        Err(refusal) => refusal.into_response(),
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // What a screen shows is kept by nobody on the way.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

/// Whether a request is to the panel by its own name and, if it may change something, from
/// its own page, as JSON, which another site's form cannot send. Gives whether that page
/// came over HTTPS.
fn is_ours(panel: &Shared, method: &Method, headers: &HeaderMap) -> Result<bool, Refusal> {
    let host = text(headers, header::HOST);
    if !panel.own().has_host(host) {
        return Err(Refusal::not_ours(
            "This is not the admin panel's address. If it is meant to be, give it as \
             admin-origin in server.toml.",
        ));
    }
    if method == Method::GET || method == Method::HEAD {
        return Ok(false);
    }
    let origin = text(headers, header::ORIGIN);
    if !panel.own().has_origin(origin, host) {
        return Err(Refusal::forbidden(
            "Only the admin panel's own page may ask for that. Behind a proxy its address is \
             admin-origin in server.toml.",
        ));
    }
    let kind = text(headers, header::CONTENT_TYPE);
    let kind = kind.split(';').next().unwrap_or_default().trim();
    if !kind.eq_ignore_ascii_case("application/json") {
        return Err(Refusal::forbidden(
            "What changes something is sent as JSON.",
        ));
    }
    Ok(origin.starts_with("https://"))
}

/// Every route of a screen: only for someone signed in, from an address that is allowed.
pub(crate) async fn signed_in(
    State(panel): State<Shared>,
    caller: Caller,
    mut request: Request,
    next: Next,
) -> Result<Response, Refusal> {
    let limits = panel.store().limits().await?;
    if !limits.allowed.holds(caller.address) {
        return Err(Refusal::signed_out(sign_in::NOT_ALLOWED));
    }
    let active = !request.headers().contains_key(BY_ITSELF);
    let session = match sign_in::token(&panel, request.headers()) {
        Some(token) => {
            let now = wall_clock();
            panel.store().session(&token, &limits, now, active).await?
        }
        None => None,
    };
    let session = session.ok_or_else(|| Refusal::signed_out("Sign in first."))?;
    request.extensions_mut().insert(Admin {
        address: caller.address,
        session,
    });
    Ok(next.run(request).await)
}
