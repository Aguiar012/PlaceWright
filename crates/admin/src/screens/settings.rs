//! Settings: the fields of the config file, each with when a change is taken up, and a change
//! of them. What may be changed is `config/fields.rs`; the page decides nothing of it.

use std::path::Path;

use axum::extract::State;
use axum::http::{header, HeaderMap};
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_native::files;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::ask::Ask;
use crate::config::{self, Config, ConfigFile, Field, Kind, GROUPS};
use crate::guard::Admin;
use crate::own::own_origin;
use crate::panel::Shared;
use crate::refusal::Refusal;

/// The field that says where a proxy serves the panel.
const ADMIN_ORIGIN: &str = "admin-origin";
/// The longest value that is written down with what was done.
const MOST_SAID: usize = 120;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/settings", get(show))
        .route("/v1/admin/settings", post(save))
}

async fn show(State(panel): State<Shared>) -> Result<Json<Value>, Refusal> {
    // Files are read, which may wait on a disk.
    let shown = tokio::task::spawn_blocking(move || shown(panel.config()));
    shown.await.map_err(Refusal::failed).map(Json)
}

fn shown(config: &Config) -> Value {
    let Some(file) = &config.file else {
        return json!({
            "file": null,
            "locked": "The server was started with no config file, so each setting is a flag's. \
                       Start it with --config, or beside a server.toml, to change them here.",
            "groups": groups(config, None),
            "machine": config.machine,
            "waiting": [],
        });
    };
    let text = files::read_text(&file.path);
    let document = text.as_deref().map_err(Clone::clone).and_then(config::read);
    let text = text.unwrap_or_default();
    // Whoever edits it by hand hears here what is wrong before a restart does.
    let wrong = match &document {
        Ok(_) => (config.check)(&text).err(),
        Err(why) => Some(why.clone()),
    };
    let locked = match &document {
        Ok(_) => config::cannot_write(&file.path),
        Err(_) => Some("The file must be put right on the server first.".to_owned()),
    };
    let document = document.ok();
    let started = config::read(&file.text).ok();
    let waiting = match (&started, &document) {
        (Some(started), Some(now)) => config::waiting(started, now, &config.flags),
        _ => Vec::new(),
    };
    json!({
        "file": file.path.display().to_string(),
        "revision": config::revision(&text),
        "locked": locked,
        "wrong": wrong,
        "undone": config.restarted.as_ref().and_then(|how| how.failed.as_deref()),
        "groups": groups(config, document.as_ref()),
        "machine": config.machine,
        "waiting": waiting,
    })
}

fn groups(config: &Config, document: Option<&config::Document>) -> Value {
    let group = |group: &config::Group| {
        let fields = group.fields.iter().filter(|field| field.is_of(config));
        json!({
            "title": group.title,
            "fields": fields.map(|field| shown_field(field, config, document)).collect::<Value>(),
        })
    };
    GROUPS.iter().map(group).collect()
}

fn shown_field(field: &Field, config: &Config, document: Option<&config::Document>) -> Value {
    let flag = config.flags.iter().any(|flag| flag == field.name);
    let running = config.running.get(field.name).cloned().unwrap_or_default();
    let value = match document {
        Some(document) if !flag => config::says(document, field.name),
        _ => running.clone(),
    };
    let mut shown = json!({
        "name": field.name,
        "title": field.title,
        "note": field.note,
        "kind": field.kind,
        "effect": field.effect,
        "guarded": field.guarded,
        "flag": flag,
    });
    if field.kind == Kind::Secret {
        // Whether there is one, and never what it is. The environment may give it.
        shown["set"] = (value != Value::Null || running == Value::Bool(true)).into();
    } else {
        shown["value"] = value;
        shown["default"] = config.defaults.get(field.name).cloned().unwrap_or_default();
    }
    shown
}

#[derive(Deserialize)]
struct Save {
    /// The file's, as the page read it.
    revision: String,
    /// What each field becomes, by its name; `null` takes its line away.
    changes: Map<String, Value>,
    /// Asked for again when how the panel is reached changes.
    #[serde(default)]
    password: String,
}

async fn save(
    State(panel): State<Shared>,
    admin: Admin,
    headers: HeaderMap,
    Json(given): Json<Save>,
) -> Result<Json<Value>, Refusal> {
    let config = panel.config();
    let Some(file) = &config.file else {
        return Err(Refusal::wrong(
            "The server was started with no config file.",
        ));
    };
    let mut changes = Vec::new();
    let mut guarded = false;
    for (name, value) in &given.changes {
        let field = config::field(name, config).ok_or_else(|| {
            Refusal::forbidden(format!("{name:?} is not changed from this panel."))
        })?;
        if config.flags.iter().any(|flag| flag == field.name) {
            return Err(Refusal::forbidden(format!(
                "{name} was given as a flag when the server was started, which wins over the \
                 file. Change it there."
            )));
        }
        let value = config::given(field.kind, value)
            .map_err(|why| Refusal::wrong(format!("{name}: {why}.")))?;
        if name == ADMIN_ORIGIN {
            let origin = value.as_ref().and_then(|value| value.as_str());
            still_open(&panel, &headers, origin)?;
        }
        guarded |= field.guarded;
        changes.push((field, value));
    }
    if changes.is_empty() {
        return Err(Refusal::wrong("Nothing is changed."));
    }
    if guarded {
        panel.password_again(&admin, &given.password).await?;
    }
    // One at a time, or two saves at once would each be made over the file as it was.
    let _one = panel.saving().lock().await;
    let (config_file, check) = (file.clone(), config.check.clone());
    let folder = panel.folder().to_path_buf();
    let revision = given.revision;
    let saving = tokio::task::spawn_blocking(move || {
        write(&config_file, &folder, &revision, changes, |text| {
            check(text)
        })
    });
    let (said, live) = saving.await.map_err(Refusal::failed)??;
    panel.record(&admin, format!("Changed {said}")).await?;
    panel.ask(|reply| Ask::TakeUp { live, reply }).await?;
    Ok(Json(json!({})))
}

/// Refuses a public address by which the page this is asked from would no longer be the
/// panel's.
fn still_open(panel: &Shared, headers: &HeaderMap, origin: Option<&str>) -> Result<(), Refusal> {
    let text = |name| {
        let value = headers.get(name).and_then(|value| value.to_str().ok());
        value.unwrap_or_default()
    };
    let origin = origin.map(own_origin).transpose().map_err(Refusal::wrong)?;
    let (host, from) = (text(header::HOST), text(header::ORIGIN));
    let own = panel.own().opened_at(origin);
    if own.has_host(host) && own.has_origin(from, host) {
        return Ok(());
    }
    Err(Refusal::wrong(format!(
        "That would shut you out: you have this panel open at {from}, which would no longer be \
         its address. Open it through an SSH tunnel to change this."
    )))
}

type Changes = Vec<(&'static Field, Option<toml_edit::Value>)>;

/// Changes the file, if it is still the one the page read and a start would take it. Gives
/// what was changed in words, and what is taken up now.
fn write(
    file: &ConfigFile,
    folder: &Path,
    revision: &str,
    changes: Changes,
    check: impl Fn(&str) -> Result<config::Live, String>,
) -> Result<(String, config::Live), Refusal> {
    let text = files::read_text(&file.path).map_err(Refusal::wrong)?;
    if config::revision(&text) != revision {
        return Err(Refusal::conflict(
            "The file has changed since this page read it. Look at it as it is now, then save \
             again.",
        ));
    }
    let before = config::read(&text).map_err(Refusal::wrong)?;
    let named = changes
        .iter()
        .map(|(field, value)| (field.name, value.clone()));
    let new = config::edited(&text, named.collect()).map_err(Refusal::wrong)?;
    let after = config::read(&new).map_err(Refusal::failed)?;
    let said: Vec<String> = changes
        .iter()
        .filter_map(|(field, _)| {
            let (from, to) = (
                config::says(&before, field.name),
                config::says(&after, field.name),
            );
            (from != to).then(|| match field.kind {
                Kind::Secret => field.name.to_owned(),
                _ => format!("{} from {} to {}", field.name, words(&from), words(&to)),
            })
        })
        .collect();
    if said.is_empty() {
        return Err(Refusal::wrong("Nothing is changed."));
    }
    let live = check(&new)
        .map_err(|why| Refusal::wrong(format!("The server would not start with that: {why}")))?;
    // What is kept is what the game last started with, which is known to do.
    config::replace(&file.path, folder, &new, &file.text).map_err(Refusal::wrong)?;
    Ok((said.join("; "), live))
}

/// A value as it is written down.
fn words(value: &Value) -> String {
    let words = match value {
        Value::Null => "unset".to_owned(),
        Value::String(text) => text.clone(),
        Value::Array(all) => all.iter().map(words).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    };
    match words.char_indices().nth(MOST_SAID) {
        Some((end, _)) => format!("{}…", &words[..end]),
        None => words,
    }
}
