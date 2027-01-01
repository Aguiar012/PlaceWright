//! The table `[android]`: what Android and Google Play know a game by, and where the key
//! that signs it is kept.

use std::path::{Path, PathBuf};

use placewright_apk::{
    check_id, check_version_code, Fingerprints, SigningKey, LARGEST_VERSION_CODE,
};
use toml_edit::{Table, TableLike};

use super::{path_text, put, put_text, Checker, Note, Outputs, Project, ProjectError};

/// Where the key that signs the game for Android is kept when the project does not say,
/// from the project file's folder.
pub const DEFAULT_ANDROID_KEY_FOLDER: &str = "android-key";

const STANDALONE_ID: &str = "standalone-app-id";
const CLIENT_ID: &str = "client-app-id";
const BUILD: &str = "build-number";
const KEY: &str = "key";
const KEY_SHA256: &str = "key-sha256";

const FIELDS: [(&str, bool); 5] = [
    (STANDALONE_ID, true),
    (CLIENT_ID, true),
    (BUILD, true),
    (KEY, true),
    (KEY_SHA256, true),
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
    /// The SHA-256 fingerprint of the key the game is signed with, once it has one. No build
    /// makes or takes another while it is said. There is nothing secret in it.
    pub key_sha256: Option<String>,
}

impl Default for Android {
    fn default() -> Android {
        Android {
            standalone_id: None,
            client_id: None,
            build: 1,
            key: PathBuf::from(DEFAULT_ANDROID_KEY_FOLDER),
            key_sha256: None,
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
    /// Whether it is only still to be given, and nothing that is there is wrong.
    pub missing: bool,
}

/// Whether the outputs asked for can be made for Android: why not, if they cannot.
pub fn check_android(android: &Android, outputs: &Outputs) -> Result<(), Wrong> {
    let wrong = |table, field, message| {
        Err(Wrong {
            table,
            field,
            message,
            missing: false,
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
                return wrong("outputs", output, why).map_err(|wrong| Wrong {
                    missing: true,
                    ..wrong
                });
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

impl Project {
    /// Where the key that signs the game for Android is kept.
    pub fn android_key_folder(&self) -> PathBuf {
        self.folder().join(&self.android.key)
    }

    /// What that key is known by at Google, or `None` while it is not made. Nothing is
    /// written.
    pub fn android_fingerprints(&self) -> Result<Option<Fingerprints>, String> {
        fingerprints_in(&self.android_key_folder())
    }

    /// The same, if the key there is the one the project says it is signed with: why not,
    /// if it is another or is gone. A build that went on would sign the game with a key
    /// that no copy players have can be updated by.
    pub fn check_android_key(&self) -> Result<Option<Fingerprints>, String> {
        let there = self.android_fingerprints()?;
        let Some(ours) = &self.android.key_sha256 else {
            return Ok(there);
        };
        let what = match &there {
            Some(there) if there.sha256.eq_ignore_ascii_case(ours) => {
                return Ok(Some(there.clone()))
            }
            Some(_) => "is another than",
            None => "is not there:",
        };
        let folder = self.android_key_folder();
        Err(format!(
            "the key that signs the game for Android, in `{}`, {what} the one the game is signed \
             with, whose SHA-256 is {ours}. Signed with another, the game can never update the \
             copies players have. Put the folder back from your backup, or say where it is with \
             android.{KEY}. Only if the key is lost for good, take android.{KEY_SHA256} out",
            folder.display()
        ))
    }
}

impl Project {
    /// What the developer is still to do in Google Cloud for Google Login in the games made
    /// for Android, in sentences; `None` if no such game has it. Nothing of Google's tells
    /// whether it is done.
    pub fn google_login_on_android(&self) -> Option<String> {
        let (alone, client) = self.outputs.for_android();
        let ids = [
            (alone, &self.android.standalone_id),
            (client, &self.android.client_id),
        ];
        let ids = ids.into_iter().filter(|(made, _)| *made);
        let ids: Vec<_> = ids.filter_map(|(_, id)| id.as_deref()).collect();
        if !self.logins.google || !(alone || client) {
            return None;
        }
        if self.logins.google_web_client.is_none() {
            return Some(
                "Google Login is not offered on Android yet: in Google Cloud make a client of \
                 the type Web application, and add its id to [login] as google-web-client"
                    .to_owned(),
            );
        }
        let key = match self.android_fingerprints() {
            Ok(Some(prints)) => format!("your key's SHA-1, {}", prints.sha1),
            _ => "your key's SHA-1, which is known once the first build for Android has made \
                  the key"
                .to_owned(),
        };
        let ids = match ids.is_empty() {
            true => "the app id".to_owned(),
            false => ids.join(" and "),
        };
        Some(format!(
            "Google Login works on Android only in the apps Google Cloud knows. In the project \
             that google-web-client is in, make a client of the type Android for {ids} with \
             {key}. For copies installed from Google Play, make one more for each SHA-1 that \
             the Play Console shows under Play app signing"
        ))
    }
}

/// What the key in a folder is known by, or `None` where there is none.
pub fn fingerprints_in(folder: &Path) -> Result<Option<Fingerprints>, String> {
    let path = folder.join(placewright_apk::PRIVATE_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read `{}`: {error}", path.display())),
    };
    let key = SigningKey::from_pem(&text);
    let key = key.map_err(|why| format!("cannot use `{}`: {why}", path.display()))?;
    Ok(Some(key.fingerprints()))
}

/// Whether a text is a SHA-256 fingerprint, as `AB:CD:...`.
fn is_sha256(text: &str) -> bool {
    let pairs: Vec<_> = text.split(':').collect();
    let is_pair = |pair: &&str| pair.len() == 2 && pair.bytes().all(|b| b.is_ascii_hexdigit());
    pairs.len() == 32 && pairs.iter().all(is_pair)
}

impl Checker<'_> {
    pub(super) fn android(
        &self,
        root: &dyn TableLike,
        outputs: &Outputs,
        finished: bool,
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
            let how = format!("the key's SHA-256 fingerprint, as {KEY_SHA256} = \"AB:CD:...\"");
            if let Some(print) = self.string(table, within, KEY_SHA256, &how)? {
                if !is_sha256(&print) {
                    let why = format!("{within}.{KEY_SHA256} must be {how}");
                    return Err(self.error(self.value_line(table, KEY_SHA256), &why));
                }
                android.key_sha256 = Some(print);
            }
        }
        match check_android(&android, outputs) {
            Err(wrong) if finished || !wrong.missing => {
                let table = root.get(wrong.table).and_then(|item| item.as_table_like());
                let line = table.and_then(|table| self.value_line(table, wrong.field));
                Err(self.error(line, &wrong.message))
            }
            _ => Ok(android),
        }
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
    put_text(table, KEY_SHA256, android.key_sha256.as_deref());
}
