//! One field of the file read or changed, with its comments and its order left alone.

use serde_json::Value;
use toml_edit::{DocumentMut, Item};

use super::fields::{Effect, Kind, GROUPS};

pub(crate) type Document = DocumentMut;

/// The most characters of one text.
const MOST_TEXT: usize = 2000;
/// The most texts of a list.
const MOST_LISTED: usize = 50;

pub(crate) fn read(text: &str) -> Result<Document, String> {
    text.parse()
        .map_err(|error: toml_edit::TomlError| format!("it is not TOML: {}", error.message()))
}

/// What a field of the file is; `null` if it has no line.
pub(crate) fn says(document: &Document, name: &str) -> Value {
    fn json(value: &toml_edit::Value) -> Value {
        if let Some(text) = value.as_str() {
            return text.into();
        }
        if let Some(number) = value.as_integer() {
            return number.into();
        }
        if let Some(on) = value.as_bool() {
            return on.into();
        }
        match value.as_array() {
            Some(all) => all.iter().map(json).collect(),
            None => value.to_string().trim().into(),
        }
    }
    match document.get(name) {
        Some(Item::Value(value)) => json(value),
        Some(Item::None) | None => Value::Null,
        Some(other) => other.to_string().trim().into(),
    }
}

/// A value from the page as the file holds it, if it is of the field's kind; `None` takes the
/// field's line away. An error is words to show.
pub(crate) fn given(kind: Kind, value: &Value) -> Result<Option<toml_edit::Value>, String> {
    let text = |value: &Value| {
        let text = value.as_str().ok_or("it must be text")?.trim();
        if text.chars().count() > MOST_TEXT || text.chars().any(char::is_control) {
            return Err("it is too long, or has what is no letter or sign in it".to_owned());
        }
        Ok(text.to_owned())
    };
    if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
        return Ok(None);
    }
    Ok(Some(match kind {
        Kind::Number => value.as_i64().ok_or("it must be a whole number")?.into(),
        Kind::Switch => value.as_bool().ok_or("it must be on or off")?.into(),
        Kind::Text | Kind::Secret => text(value)?.into(),
        Kind::List | Kind::Ways => {
            let all = value.as_array().ok_or("it must be a list")?;
            if all.len() > MOST_LISTED {
                return Err("it lists too many".to_owned());
            }
            let all: Vec<String> = all.iter().map(text).collect::<Result<_, _>>()?;
            match &all[..] {
                [] if kind == Kind::List => return Ok(None),
                [one] if kind == Kind::List => one.as_str().into(),
                all => all.iter().collect::<toml_edit::Array>().into(),
            }
        }
    }))
}

/// The file's text with those fields changed, and nothing else.
pub(crate) fn edited(
    text: &str,
    changes: Vec<(&'static str, Option<toml_edit::Value>)>,
) -> Result<String, String> {
    let mut document = read(text)?;
    for (name, value) in changes {
        match value {
            Some(value) => set(&mut document, name, value),
            None => take_out(&mut document, name),
        }
    }
    let mut new = document.to_string();
    // The lines end as they did, and the mark some editors begin a file with stays.
    if text.contains("\r\n") {
        new = new.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if text.starts_with('\u{feff}') && !new.starts_with('\u{feff}') {
        new.insert(0, '\u{feff}');
    }
    Ok(new)
}

fn set(document: &mut Document, name: &str, mut value: toml_edit::Value) {
    if let Some(Item::Value(now)) = document.get_mut(name) {
        // What is written after it on its line.
        *value.decor_mut() = now.decor().clone();
        *now = value;
    } else {
        document.insert(name, toml_edit::value(value));
    }
}

/// Takes a field's line away. The comments above it and after it stay where it was.
fn take_out(document: &mut Document, name: &str) {
    let after = document.iter().skip_while(|(key, _)| *key != name).nth(1);
    let after = after.map(|(key, _)| key.to_owned());
    let Some((key, item)) = document.remove_entry(name) else {
        return;
    };
    let text = |raw: Option<&toml_edit::RawString>| {
        raw.and_then(|raw| raw.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let mut comments = text(key.leaf_decor().prefix());
    let beside = text(item.as_value().and_then(|value| value.decor().suffix()));
    if !beside.trim().is_empty() {
        comments.push_str(beside.trim());
        comments.push('\n');
    }
    match after.and_then(|after| document.key_mut(&after)) {
        Some(mut next) => {
            let decor = next.leaf_decor_mut();
            let own = text(decor.prefix());
            decor.set_prefix(comments + &own);
        }
        None => {
            let own = text(Some(document.trailing()));
            document.set_trailing(comments + &own);
        }
    }
}

/// A field whose change waits for a restart.
#[derive(serde::Serialize)]
pub(crate) struct Waiting {
    pub name: String,
    /// What it was at the start and is in the file, for a field that may be shown.
    pub values: Option<(Value, Value)>,
}

/// What the file says otherwise than at the start, but for what was taken up meanwhile and
/// what a flag decides.
pub(crate) fn waiting(started: &Document, now: &Document, flags: &[String]) -> Vec<Waiting> {
    let shown = |name: &str| {
        let mut all = GROUPS.iter().flat_map(|group| group.fields);
        all.find(|field| field.name == name)
    };
    let mut names: Vec<&str> = started
        .iter()
        .chain(now.iter())
        .map(|(name, _)| name)
        .collect();
    names.sort_unstable();
    names.dedup();
    let names = names
        .into_iter()
        .filter(|name| !flags.iter().any(|flag| flag == name));
    names
        .filter_map(|name| {
            let (before, after) = (says(started, name), says(now, name));
            let field = shown(name);
            let waits = field.is_none_or(|field| field.effect == Effect::Restart);
            (waits && before != after).then(|| Waiting {
                name: name.to_owned(),
                values: field
                    .is_some_and(|field| field.kind != Kind::Secret)
                    .then_some((before, after)),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FILE: &str = "# The server's settings.\npack = \"server-pack\"   # the game\n\n\
                        # How many play together.\nmax-players = 50              # the most\n\
                        chat = true\n\n# Logging in.\nlogin = [\"guest\"]   # any of four\n\
                        # google-client = \"...\"\n";

    fn change(text: &str, name: &'static str, kind: Kind, value: Value) -> String {
        edited(text, vec![(name, given(kind, &value).unwrap())]).unwrap()
    }

    #[test]
    fn one_field_changes_and_every_comment_stays() {
        assert_eq!(
            change(FILE, "max-players", Kind::Number, json!(40)),
            FILE.replace("= 50 ", "= 40 ")
        );
        assert_eq!(
            change(FILE, "login", Kind::Ways, json!(["guest", "email"])),
            FILE.replace("[\"guest\"]", "[\"guest\", \"email\"]")
        );
        // One that had no line gets one, and nothing else moves.
        let new = change(FILE, "google-client", Kind::Text, json!(" a\"b "));
        assert!(
            new.starts_with(FILE.split("# google-client").next().unwrap()),
            "{new}"
        );
        assert!(new.contains("# google-client = \"...\"\n"), "{new}");
        assert_eq!(says(&read(&new).unwrap(), "google-client"), json!("a\"b"));
    }

    #[test]
    fn a_line_taken_away_leaves_its_comments() {
        let new = change(FILE, "max-players", Kind::Number, Value::Null);
        assert_eq!(
            new,
            FILE.replace("max-players = 50              # the most", "# the most")
        );
        let new = change(FILE, "login", Kind::List, json!([]));
        assert_eq!(new, FILE.replace("login = [\"guest\"]   # any", "# any"));
        assert_eq!(change(FILE, "listen", Kind::Text, json!("")), FILE);
    }

    #[test]
    fn the_ends_of_lines_and_the_first_mark_stay() {
        let windows = format!("\u{feff}{}", FILE.replace('\n', "\r\n"));
        let new = change(&windows, "chat", Kind::Switch, json!(false));
        assert_eq!(new, windows.replace("chat = true", "chat = false"));
        // A last line with no end takes one more after it all the same.
        let new = change("chat = true", "listen", Kind::Text, json!("127.0.0.1:1"));
        assert_eq!(read(&new).unwrap().len(), 2, "{new}");
    }

    #[test]
    fn a_value_of_another_kind_is_refused() {
        for (kind, value) in [
            (Kind::Number, json!("5")),
            (Kind::Number, json!(1.5)),
            (Kind::Switch, json!("true")),
            (Kind::Text, json!(["a"])),
            (Kind::Text, json!("a\nsave = \"/\"")),
            (Kind::Text, json!("a".repeat(MOST_TEXT + 1))),
            (Kind::List, json!("a")),
            (Kind::List, json!([1])),
        ] {
            assert!(given(kind, &value).is_err(), "{value}");
        }
        // A list of one is a text, as most write it.
        let one = given(Kind::List, &json!(["https://a.b"])).unwrap().unwrap();
        assert_eq!(one.as_str(), Some("https://a.b"));
    }

    #[test]
    fn what_waits_for_a_restart_shows_no_secret() {
        let started = read("max-players = 5\nlisten = \"a\"\nusers-url = \"x\"\nchat = true\n");
        let now = read(
            "max-players = 6\nlisten = \"b\"\nusers-url = \"y\"\nchat = false\n\
             google-client-secret = \"s\"\n",
        );
        let all = waiting(&started.unwrap(), &now.unwrap(), &["chat".to_owned()]);
        let all: Vec<_> = all.iter().map(|w| (w.name.as_str(), &w.values)).collect();
        assert_eq!(
            all,
            [
                ("google-client-secret", &None),
                ("listen", &Some((json!("a"), json!("b")))),
                ("users-url", &None),
            ]
        );
    }
}
