//! Log: what the coordinator, the machines, the game servers and their scripts wrote. Its
//! page is `web/screens/log.js`.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::log::{Cursor, Level, Line, Search, Writer};
use crate::panel::Shared;
use crate::query::Query;
use crate::refusal::Refusal;

/// The most lines in one answer.
const MOST_LINES: usize = 500;
/// The most characters looked for.
const MOST_WORDS: usize = 200;

pub(crate) fn routes() -> Router<Shared> {
    Router::new().route("/v1/admin/log", get(show))
}

/// Lines, the newest first: those of a `level`, by a `writer`, by `scripts` alone, with all
/// of `words`; before or after a place in the log that an answer gave. It looks through so
/// much at a time: with an `older` in the answer there is more to look through before that.
async fn show(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let Some(log) = panel.log() else {
        return Err(Refusal::not_found("No log is kept."));
    };
    let wrong = |name: &str| Refusal::wrong(format!("`{name}` is not one of this log's."));
    let place = |name: &str| match query.text(name) {
        "" => Ok(None),
        given => given.parse::<Cursor>().map(Some).map_err(|()| wrong(name)),
    };
    let level = match query.text("level") {
        "" => None,
        word => Some(Level::named(word).ok_or_else(|| wrong("level"))?),
    };
    let writer = match query.text("writer") {
        "" => None,
        word => Some(Writer::named(word).ok_or_else(|| wrong("writer"))?),
    };
    let search = Search {
        level,
        writer,
        scripts: query.is("scripts"),
        words: query.text("words").chars().take(MOST_WORDS).collect(),
        before: place("before")?,
        after: place("after")?,
        most: query.number("most")?.unwrap_or(100).clamp(1, MOST_LINES),
    };
    let found = log.search(search).await.map_err(Refusal::failed)?;
    let lines = found.lines.iter().map(|(at, line)| shown(*at, line));
    Ok(Json(json!({
        "lines": lines.collect::<Vec<_>>(),
        "older": found.older.map(|at| at.to_string()),
        "end": found.end.map(|at| at.to_string()),
        "writers": log.writers().iter().map(Writer::word).collect::<Vec<_>>(),
        "fault": log.fault(),
    })))
}

fn shown(at: Cursor, line: &Line) -> Value {
    json!({
        "at": at.to_string(),
        "ms": line.ms,
        "level": line.level.word(),
        "writer": line.writer.word(),
        "script": line.script,
        "text": line.text,
    })
}
