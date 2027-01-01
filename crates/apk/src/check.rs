//! Checks of what a game's Android outputs are given, in words for its developer.

use crate::icon::Icon;
use crate::Game;

/// The largest version code Google Play takes.
pub const LARGEST_VERSION_CODE: u32 = 2_100_000_000;

/// The longest app id: what a table of resources has room for.
const LONGEST_ID: usize = 127;

/// Checks an app id by Android's rules, and for the one start that Google Play refuses
/// because every example has it.
pub fn check_id(id: &str) -> Result<(), String> {
    let wrong = |why: String| {
        Err(format!(
            "the app id `{id}` {why}. Give one as `com.studio.mygame`"
        ))
    };
    if id.is_empty() {
        return Err("there is no app id. Give one as `com.studio.mygame`".to_owned());
    }
    if let Some(c) = id
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == '_' || *c == '.'))
    {
        return wrong(format!(
            "has `{c}` in it: only the letters a to z, digits, `_` and dots may be"
        ));
    }
    let parts: Vec<&str> = id.split('.').collect();
    if parts.len() < 2 {
        return wrong("has one part: it needs two or more with dots between".to_owned());
    }
    for part in parts {
        if part.is_empty() {
            return wrong("has an empty part: one dot goes between two parts".to_owned());
        }
        if !part.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return wrong(format!(
                "has the part `{part}`, which must start with a letter"
            ));
        }
    }
    if id.len() > LONGEST_ID {
        return wrong(format!("is over {LONGEST_ID} characters long"));
    }
    if id.starts_with("com.example.") {
        return wrong("starts with `com.example`, which Google Play refuses".to_owned());
    }
    Ok(())
}

/// Checks a version code.
pub fn check_version_code(code: u32) -> Result<(), String> {
    if (1..=LARGEST_VERSION_CODE).contains(&code) {
        return Ok(());
    }
    Err(format!(
        "the build number is {code}. Give a whole number from 1 to {LARGEST_VERSION_CODE}, \
         larger than that of the last release"
    ))
}

/// Checks everything about a game but its pack; gives its icon, read, if it has one.
pub fn check(game: &Game) -> Result<Option<Icon>, String> {
    let app = &game.app;
    check_id(app.id)?;
    check_version_code(app.version_code)?;
    for (what, text) in [("name", app.label), ("version", app.version_name)] {
        if text.trim().is_empty() {
            return Err(format!("the game has no {what}"));
        }
        if text.chars().count() > 255 || text.contains(char::is_control) {
            return Err(format!(
                "the game's {what} must be one line of at most 255 characters"
            ));
        }
    }
    for (name, _) in game.files {
        let good = |part: &str| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains(|c: char| "\\:*?\"<>|#".contains(c) || c.is_control())
        };
        if !name.split('/').all(good) || name.len() > 200 {
            return Err(format!(
                "`{name}` cannot be the name of a file in an Android app"
            ));
        }
    }
    app.icon.map(Icon::read).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_id_that_android_refuses_is_explained() {
        for good in ["com.studio.mygame", "a.b", "Com.Studio_1.g2_"] {
            check_id(good).unwrap();
        }
        let long = format!("com.{}", "a".repeat(124));
        for (bad, why) in [
            ("", "there is no app id"),
            ("mygame", "has one part"),
            ("com..game", "an empty part"),
            ("com.game.", "an empty part"),
            (
                "com.2d.game",
                "the part `2d`, which must start with a letter",
            ),
            ("com._a.game", "the part `_a`"),
            ("com.my-game", "has `-` in it"),
            ("com.jeu.été", "has `é` in it"),
            ("com.example.game", "Google Play refuses"),
            (&long, "over 127 characters"),
        ] {
            let error = check_id(bad).unwrap_err();
            assert!(error.contains(why), "{bad}: {error}");
        }
    }

    #[test]
    fn a_version_code_is_from_1_to_2100000000() {
        check_version_code(1).unwrap();
        check_version_code(2_100_000_000).unwrap();
        for bad in [0, 2_100_000_001, u32::MAX] {
            let error = check_version_code(bad).unwrap_err();
            assert!(error.contains(&bad.to_string()), "{error}");
        }
    }
}
