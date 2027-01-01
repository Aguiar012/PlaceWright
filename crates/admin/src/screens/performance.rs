//! Performance: how the machines and the game servers do now, and did over the last hour,
//! day or week. Its page is `web/screens/performance.js`.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::ask::Ask;
use crate::panel::Shared;
use crate::query::Query;
use crate::refusal::Refusal;
use crate::samples::{Figures, Source, Span};
use crate::store::{Known, SourceKind};
use crate::wall_clock;

/// The most lines in a chart.
const MOST_LINES: usize = 4;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/performance", get(now))
        .route("/v1/admin/performance/charts", get(charts))
}

/// What a machine is called; the coordinator's own has no name of its own.
fn machine(name: &str, others: bool) -> String {
    match name {
        "" if others => "Coordinator".to_owned(),
        "" => "This machine".to_owned(),
        name => name.to_owned(),
    }
}

/// Each machine, and its game servers after it.
async fn now(State(panel): State<Shared>) -> Result<Json<Value>, Refusal> {
    let all = panel.ask(Ask::Performance).await?;
    let is_named = |source: &Source| matches!(source, Source::Machine(name) if !name.is_empty());
    let others = all.iter().any(|now| is_named(&now.source));
    let lines = all.iter().map(|now| {
        let (name, server) = match &now.source {
            Source::Game => ("The game".to_owned(), None),
            Source::Machine(name) => (machine(name, others), None),
            Source::Server { number, .. } => (format!("Server {number}"), Some(number)),
        };
        json!({
            "name": name,
            "server": server,
            "now": now.figures,
            "memory_total": now.memory_total,
            "disk_free": now.disk_free,
        })
    });
    Ok(Json(json!({ "lines": lines.collect::<Vec<_>>() })))
}

/// The lines of the charts over the last `hours`: `of` is `machines`, `servers` or the
/// number of one that `choices` names. Of more than there is room for, the busiest are
/// given, and how many were left out.
async fn charts(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let span = Span::hours(query.must("hours")?, wall_clock());
    let store = panel.store();
    let machines = store.sources(SourceKind::Machine, span.from).await?;
    let servers = store.sources(SourceKind::Server, span.from).await?;
    let others = machines.iter().any(|known| !known.name.is_empty());
    let name = |known: &Known| match known.started_ms {
        0 => machine(&known.name, others),
        _ => format!("Server {}", known.name),
    };
    let mut wanted: Vec<&Known> = match query.text("of") {
        "" | "machines" => machines.iter().collect(),
        "servers" => servers.iter().collect(),
        _ => {
            let id: i64 = query.must("of")?;
            let all = machines.iter().chain(&servers);
            all.filter(|known| known.id == id).collect()
        }
    };
    let left_out = wanted.len().saturating_sub(MOST_LINES);
    wanted.truncate(MOST_LINES);
    wanted.sort_by_key(|known| known.id);
    let mut lines = Vec::new();
    for known in wanted {
        lines.push(json!({
            "id": known.id,
            "name": name(known),
            "server": known.started_ms != 0,
            "values": by_figure(&store.figures(known.id, &span).await?),
        }));
    }
    let game = match store.sources(SourceKind::Game, span.from).await?.first() {
        Some(game) => store.figures(game.id, &span).await?,
        None => vec![Figures::default(); span.count],
    };
    let choices = |of: &[Known]| -> Vec<Value> {
        let choice = |known: &Known| json!([known.id, name(known), known.started_ms]);
        of.iter().map(choice).collect()
    };
    Ok(Json(json!({
        "from": span.from,
        "step": span.step,
        "lines": lines,
        "left_out": left_out,
        "game": by_figure(&game),
        "machines": choices(&machines),
        "servers": choices(&servers),
    })))
}

/// The values of each figure, in a list of its own.
fn by_figure(all: &[Figures]) -> Value {
    let of = |figure: fn(&Figures) -> Option<f64>| all.iter().map(figure).collect::<Vec<_>>();
    json!({
        "players": of(|f| f.players),
        "processor": of(|f| f.processor),
        "memory": of(|f| f.memory),
        "received": of(|f| f.received),
        "sent": of(|f| f.sent),
        "steps": of(|f| f.steps),
        "slowest": of(|f| f.slowest),
    })
}
