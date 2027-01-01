//! The table `[android]`: what Android and Google Play know a game by, and where the key
//! that signs it is kept.

use std::path::PathBuf;

use placewright_apk::{check_id, check_version_code, LARGEST_VERSION_CODE};
use toml_edit::{Table, TableLike};

use super::{path_text, put, put_text, Checker, Note, Outputs, ProjectError};

/// Where the key that signs the game for Android is kept when the project does not say,
/// from the project file's folder.
pub const DEFAULT_ANDROID_KEY_FOLDER: &str = "android-key";

const STANDALONE_ID: &str = "standalone-app-id";
const CLIENT_ID: &str = "client-app-id";
const BUILD: &str = "build-number";
const KEY: &str = "key";

const FIELDS: [(&str, bool); 4] = [
    (STANDALONE_ID, true),
    (CLIENT_ID, true),
    (BUILD, true),
    (KEY, true),
];

/// What a game's outputs for Android are made with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Android {
    /// The app id of the single-player game, as `com.studio.mygame`, and the client's. One
    /// phone has one app of an id, so they are two. Needed only for an output that is made.
    pub standalone_id: Option<String>,
    pub client_id: Option<String>,
    /// A whole number that goes up with each release, of both.
    pub build: u32,
    /// The folder of the key that signs both, from the project file's folder.
    pub key: PathBuf,
}

impl Default for Android {
    fn default() -> Android {
        Android {
            standalone_id: None,
            client_id: None,
            build: 1,
            key: PathBuf::from(DEFAULT_ANDROID_KEY_FOLDER),
        }
    }
}

/// What is wrong with a project's Android fields: the table and the field to blame, what it
/// is and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    pub table: &'static str,
    pub field: &'static str,
    pub message: String,
}

/// Whether the outputs asked for can be made for Android: why not, if they cannot.
pub fn check_android(android: &Android, outputs: &Outputs) -> Result<(), Wrong> {
    let wrong = |table, field, message| {
        Err(Wrong {
            table,
            field,
            message,
        })
    };
    let (alone, client) = outputs.for_android();
    for (asked, output, field, id, example) in [
        (
            alone,
            "standalone-android",
            STANDALONE_ID,
            &android.standalone_id,
            "com.studio.mygame",
        ),
        (
            client,
            "client-android",
            CLIENT_ID,
            &android.client_id,
            "com.studio.mygame.online",
        ),
    ] {
        match id {
            Some(id) => {
                if let Err(why) = check_id(id) {
                    return wrong("android", field, format!("android.{field}: {why}"));
                }
            }
            None if asked => {
                let why = format!(
                    "{output} = true needs the app id that Android and Google Play will know \
                     the game by, which can never change once it is published: add to [android] \
                     {field} = \"{example}\""
                );
                return wrong("outputs", output, why);
            }
            None => {}
        }
    }
    if alone && client && android.standalone_id == android.client_id {
        let why = format!(
            "android.{CLIENT_ID} is the same as {STANDALONE_ID}, and a phone has only one app of \
             an id: one would take the other's place. Give each its own"
        );
        return wrong("android", CLIENT_ID, why);
    }
    if let Err(why) = check_version_code(android.build) {
        return wrong("android", BUILD, format!("android.{BUILD}: {why}"));
    }
    Ok(())
}

impl Checker<'_> {
    pub(super) fn android(
        &self,
        root: &dyn TableLike,
        outputs: &Outputs,
        notes: &mut Vec<Note>,
    ) -> Result<Android, ProjectError> {
        let within = "android";
        let mut android = Android::default();
        if let Some(table) = self.table(root, within, false)? {
            self.note_fields(table, "android.", &FIELDS, notes);
            for (field, id) in [
                (STANDALONE_ID, &mut android.standalone_id),
                (CLIENT_ID, &mut android.client_id),
            ] {
                let how = format!("an app id, as {field} = \"com.studio.mygame\"");
                *id = self.string(table, within, field, &how)?;
            }
            let most = u64::from(LARGEST_VERSION_CODE);
            if let Some(build) = self.integer(table, within, BUILD, 1, most)? {
                android.build = build as u32;
            }
            let how = format!("a folder, as {KEY} = \"{DEFAULT_ANDROID_KEY_FOLDER}\"");
            let key = self.string(table, within, KEY, &how)?;
            self.not_empty(table, within, KEY, &key, &how)?;
            if let Some(key) = key {
                android.key = PathBuf::from(key);
            }
        }
        check_android(&android, outputs).map_err(|wrong| {
            let table = root.get(wrong.table).and_then(|item| item.as_table_like());
            let line = table.and_then(|table| self.value_line(table, wrong.field));
            self.error(line, &wrong.message)
        })?;
        Ok(android)
    }
}

/// Writes the table, if it says anything or was there.
pub(super) fn write(root: &mut Table, android: &Android) {
    let usual = Android::default();
    if !root.contains_key("android") && *android == usual {
        return;
    }
    let table = root.entry("android").or_insert_with(toml_edit::table);
    let Some(table) = table.as_table_like_mut() else {
        return;
    };
    put_text(table, STANDALONE_ID, android.standalone_id.as_deref());
    put_text(table, CLIENT_ID, android.client_id.as_deref());
    let build = i64::from(android.build);
    put(table, BUILD, android.build == usual.build, build.into());
    let key = path_text(&android.key);
    put(table, KEY, android.key == usual.key, key.as_str().into());
}
