//! Every answer of the panel but a good one.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

/// Why something was not done: a status, and words the page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    status: StatusCode,
    words: String,
    /// In how many seconds it may be tried again.
    after: Option<u64>,
}

impl Refusal {
    fn with(status: StatusCode, words: impl Into<String>) -> Refusal {
        Refusal {
            status,
            words: words.into(),
            after: None,
        }
    }

    /// What was asked for cannot be done as it was given.
    pub(crate) fn wrong(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::BAD_REQUEST, words)
    }

    /// Whoever asks may not.
    pub(crate) fn forbidden(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::FORBIDDEN, words)
    }

    /// There is nothing of that name.
    pub(crate) fn not_found(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::NOT_FOUND, words)
    }

    /// What it was asked over has changed meanwhile.
    pub(crate) fn conflict(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::CONFLICT, words)
    }

    /// Nobody is signed in. The page shows the sign-in again.
    pub(crate) fn signed_out(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::UNAUTHORIZED, words)
    }

    pub(crate) fn not_ours(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::MISDIRECTED_REQUEST, words)
    }

    pub(crate) fn too_many(words: impl Into<String>, after_ms: i64) -> Refusal {
        Refusal {
            after: Some((after_ms.max(0) as u64).div_ceil(1000)),
            ..Refusal::with(StatusCode::TOO_MANY_REQUESTS, words)
        }
    }

    /// What is asked for is too much for now, and may be tried again.
    pub(crate) fn busy(words: impl Into<String>) -> Refusal {
        Refusal::with(StatusCode::SERVICE_UNAVAILABLE, words)
    }

    /// The game is stopping, so nothing answers.
    pub(crate) fn stopping() -> Refusal {
        Refusal::with(StatusCode::SERVICE_UNAVAILABLE, "The game is stopping.")
    }

    /// Something of ours failed. The page is told no more than that; the log says what.
    pub(crate) fn failed(why: impl std::fmt::Display) -> Refusal {
        eprintln!("error: the admin panel: {why}");
        Refusal::with(
            StatusCode::INTERNAL_SERVER_ERROR,
            "That failed on the server. Its log says why.",
        )
    }
}

impl From<sqlx::Error> for Refusal {
    fn from(error: sqlx::Error) -> Refusal {
        Refusal::failed(format_args!("its file failed: {error}"))
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let words = Json(serde_json::json!({ "error": self.words }));
        let mut response = (self.status, words).into_response();
        if let Some(after) = self.after {
            let headers = response.headers_mut();
            headers.insert(header::RETRY_AFTER, HeaderValue::from(after));
        }
        response
    }
}
