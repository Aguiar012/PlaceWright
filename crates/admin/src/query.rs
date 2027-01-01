//! What a request asks for after its path's `?`.

use std::collections::HashMap;
use std::convert::Infallible;
use std::str::FromStr;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use crate::refusal::Refusal;

/// The fields after the `?`, by name.
pub(crate) struct Query(HashMap<String, String>);

impl<S: Sync> FromRequestParts<S> for Query {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Query, Infallible> {
        let text = parts.uri.query().unwrap_or_default();
        let fields = url::form_urlencoded::parse(text.as_bytes()).into_owned();
        Ok(Query(fields.collect()))
    }
}

impl Query {
    /// A field as it was given.
    pub(crate) fn given(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// A field, or nothing for one left out.
    pub(crate) fn text(&self, name: &str) -> &str {
        self.given(name).unwrap_or_default()
    }

    pub(crate) fn is(&self, name: &str) -> bool {
        self.given(name) == Some("true")
    }

    /// A field that is a number, if it is given.
    pub(crate) fn number<T: FromStr>(&self, name: &str) -> Result<Option<T>, Refusal> {
        let given = self.given(name).filter(|given| !given.is_empty());
        let read = given.map(|given| given.parse().map_err(|_| wrong(name)));
        read.transpose()
    }

    /// A field that is a number, which must be given.
    pub(crate) fn must<T: FromStr>(&self, name: &str) -> Result<T, Refusal> {
        self.number(name)?.ok_or_else(|| wrong(name))
    }
}

fn wrong(name: &str) -> Refusal {
    Refusal::wrong(format!("`{name}` must be a number."))
}
