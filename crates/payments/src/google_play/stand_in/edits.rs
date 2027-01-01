//! The half of the stand-in that takes bundles, releases and the page of an app: edits, files in pieces and
//! tracks, as Google's documentation has them, and strict in what it takes. The words of most
//! refusals are from public reports of them.

use std::collections::BTreeMap;

use placewright_roles::hex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::super::service::UPLOADS;
use super::{refusal, Answer, Google};
use crate::{Method, Piece, Reply, Took};

/// Google takes pieces of a whole number of these, but for the last.
const UNIT: u64 = 256 * 1024;

/// A bundle that Google has.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    number: u32,
    sha256: String,
}

/// An app as it is at Google: its bundles, its releases, and how Google takes changes to it.
#[derive(Clone, Debug)]
pub struct Shelf {
    bundles: Vec<Kept>,
    /// The releases of each track, as they were given.
    pub tracks: BTreeMap<String, Vec<Value>>,
    /// The build numbers that have symbols, and how long those are.
    pub symbols: BTreeMap<u32, usize>,
    /// The language of its page.
    pub language: String,
    /// The texts of its page by language, as they were given.
    pub listings: BTreeMap<String, Value>,
    /// The pictures of its page, by language and kind, as `en-GB/icon`.
    pub images: BTreeMap<String, Vec<Vec<u8>>>,
    /// How its developer is reached, by Google's names.
    pub contact: BTreeMap<String, String>,
    /// Whether it was never released, so that only drafts are taken.
    pub is_draft: bool,
    /// Whether a release for every player was accepted.
    pub is_public: bool,
    /// Whether Google is looking at changes sent before.
    pub is_in_review: bool,
    /// Whether Google turned the last one down, so that changes are sent for review by hand.
    pub is_turned_down: bool,
    /// Whether it takes no symbols.
    pub takes_no_symbols: bool,
    /// The key its bundles must be signed with, if that matters.
    pub key: Option<String>,
    /// How often the review was begun anew, and what was left to be sent by hand.
    pub reviews_begun_anew: usize,
    pub left_to_send: usize,
}

impl Default for Shelf {
    fn default() -> Shelf {
        Shelf {
            bundles: Vec::new(),
            tracks: BTreeMap::from(
                [("internal", ()), ("production", ())]
                    .map(|(name, ())| (name.to_owned(), Vec::new())),
            ),
            symbols: BTreeMap::new(),
            language: "en-GB".to_owned(),
            listings: BTreeMap::new(),
            images: BTreeMap::new(),
            contact: BTreeMap::new(),
            is_draft: false,
            is_public: false,
            is_in_review: false,
            is_turned_down: false,
            takes_no_symbols: false,
            key: None,
            reviews_begun_anew: 0,
            left_to_send: 0,
        }
    }
}

impl Shelf {
    /// The build numbers of its bundles.
    pub fn numbers(&self) -> Vec<u32> {
        self.bundles.iter().map(|one| one.number).collect()
    }

    /// Has it have a build, released to a track.
    pub fn have(&mut self, track: &str, number: u32, name: &str) {
        let sha256 = hex::encode(&Sha256::digest(number.to_string()));
        self.bundles.push(Kept { number, sha256 });
        let release = json!({
            "name": name, "versionCodes": [number.to_string()], "status": "completed",
        });
        self.tracks.insert(track.to_owned(), vec![release]);
    }
}

/// Changes that are not committed.
struct Edit {
    id: String,
    app: String,
    shelf: Shelf,
}

/// A file on its way.
struct Session {
    edit: String,
    path: String,
    /// What kind of file it is said to be.
    kind: String,
    len: u64,
    got: Vec<u8>,
    /// What was answered once all of it was there.
    answered: Option<Answer>,
}

/// What a bundle says of itself: its app, its build number and its key.
type Reads = fn(&[u8]) -> Option<(String, u32, String)>;

pub(super) struct Edits {
    shelves: BTreeMap<String, Shelf>,
    /// Google lets an account have one, and a new one ends it.
    open: Option<Edit>,
    sessions: BTreeMap<String, Session>,
    made: usize,
    reads: Reads,
    /// The bytes taken of files.
    taken: u64,
    /// What becomes of the next piece: so much of it is kept.
    keeps: Option<usize>,
}

impl Default for Edits {
    fn default() -> Edits {
        Edits {
            shelves: BTreeMap::new(),
            open: None,
            sessions: BTreeMap::new(),
            made: 0,
            reads: marks_of,
            taken: 0,
            keeps: None,
        }
    }
}

/// The bytes of something that stands for a bundle, of this length at least.
pub fn marked(app: &str, number: u32, key: &str, len: usize) -> Vec<u8> {
    let mut bytes = format!("bundle {app} {number} {key}\n").into_bytes();
    let fill = (0..len.saturating_sub(bytes.len())).map(|at| (at % 251) as u8);
    bytes.extend(fill);
    bytes
}

fn marks_of(bytes: &[u8]) -> Option<(String, u32, String)> {
    let line = bytes.split(|byte| *byte == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut words = line.strip_prefix("bundle ")?.split(' ');
    let (app, number, key) = (words.next()?, words.next()?, words.next()?);
    Some((app.to_owned(), number.parse().ok()?, key.to_owned()))
}

pub(super) fn took((status, body): Answer) -> Took {
    let body = match body {
        Value::Null => String::new(),
        body => body.to_string(),
    };
    Took {
        reply: Reply { status, body },
        location: None,
        range: None,
    }
}

fn no(message: &str) -> Answer {
    refusal(400, "invalid", message)
}

fn no_method() -> Answer {
    refusal(404, "notFound", "No such method.")
}

impl Google {
    /// An app as it is for everybody, with nothing of an edit that is not committed.
    pub fn shelf(&self, app: &str) -> Shelf {
        self.state()
            .edits
            .shelves
            .get(app)
            .cloned()
            .unwrap_or_default()
    }

    /// Changes an app as its developer might in Play Console, which ends an edit.
    pub fn change_shelf(&self, app: &str, change: impl FnOnce(&mut Shelf)) {
        let mut state = self.state();
        state.edits.open = None;
        change(state.edits.shelves.entry(app.to_owned()).or_default());
    }

    /// How it reads the bundles it is given, if they are not [`marked`].
    pub fn reads_bundles(&self, reads: Reads) {
        self.state().edits.reads = reads;
    }

    /// Whether an edit is open that was neither committed nor deleted.
    pub fn has_open_edit(&self) -> bool {
        self.state().edits.open.is_some()
    }

    /// How many bytes of files it was sent and took.
    pub fn bytes_taken(&self) -> u64 {
        self.state().edits.taken
    }

    /// Keeps only so many bytes of the next piece, as where the connection ends within it.
    pub fn keeps_of_next(&self, bytes: usize) {
        self.state().edits.keeps = Some(bytes);
    }

    /// Knows no more of the files on their way.
    pub fn forget_uploads(&self) {
        self.state().edits.sessions.clear();
    }
}

impl Edits {
    pub(super) fn answer(&mut self, method: Method, app: &str, path: &str, body: &str) -> Answer {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let shelf = self.shelves.entry(app.to_owned()).or_default();
        if (method, path) == (Method::Get, "tracks/production/releases") {
            let state = match shelf.is_public {
                true => "RELEASE_LIFECYCLE_STATE_PUBLISHED",
                false => "RELEASE_LIFECYCLE_STATE_DRAFT",
            };
            let releases = shelf.tracks.get("production").into_iter().flatten();
            let releases: Vec<_> = releases
                .map(|one| {
                    json!({
                        "releaseName": one["name"], "track": "production",
                        "releaseLifecycleState": state,
                    })
                })
                .collect();
            return (200, json!({ "releases": releases }));
        }
        if (method, path) == (Method::Post, "edits") {
            self.made += 1;
            let id = format!("0{}", self.made);
            self.open = Some(Edit {
                id: id.clone(),
                app: app.to_owned(),
                shelf: shelf.clone(),
            });
            return (200, json!({ "id": id, "expiryTimeSeconds": "4000000000" }));
        }
        let rest = path.strip_prefix("edits/").unwrap_or_default();
        let at = rest.find(['/', ':']).unwrap_or(rest.len());
        let (id, rest) = rest.split_at(at);
        let open = self.open.as_mut();
        let Some(edit) = open.filter(|edit| edit.id == id && edit.app == app) else {
            return no("This Edit has been deleted.");
        };
        match (method, rest) {
            (Method::Get, "") => (200, json!({ "id": id })),
            (Method::Delete, "") => {
                self.open = None;
                (204, Value::Null)
            }
            (Method::Get, "/bundles") => {
                let all = edit.shelf.bundles.iter();
                let all: Vec<_> = all
                    .map(|one| json!({ "versionCode": one.number, "sha256": one.sha256 }))
                    .collect();
                (200, json!({ "bundles": all }))
            }
            (Method::Get, "/apks") => (200, json!({})),
            (Method::Get, "/details") => (200, edit.shelf.details()),
            (Method::Patch, "/details") => edit.shelf.put_details(body),
            (Method::Get, "/listings") => {
                let all: Vec<_> = edit.shelf.listings.values().collect();
                (200, json!({ "listings": all }))
            }
            (Method::Get, "/tracks") => {
                let all = edit.shelf.tracks.iter();
                let all: Vec<_> = all
                    .map(|(name, releases)| json!({ "track": name, "releases": releases }))
                    .collect();
                (200, json!({ "tracks": all }))
            }
            (Method::Post, ":validate") if body.is_empty() => edit.shelf.validate(),
            (Method::Post, ":commit") if body.is_empty() => {
                let has = |what: &str| query.split('&').any(|one| one == what);
                if let (400.., refused) = edit.shelf.validate() {
                    return (400, refused);
                }
                let anew = has("changesInReviewBehavior=CANCEL_IN_REVIEW_AND_SUBMIT");
                if edit.shelf.is_in_review && !anew {
                    return in_review(id);
                }
                let by_hand = has("changesNotSentForReview=true");
                if edit.shelf.is_turned_down != by_hand {
                    return no(match by_hand {
                        true => {
                            "Changes are sent for review automatically. The query parameter \
                             changesNotSentForReview must not be set."
                        }
                        false => {
                            "Changes cannot be sent for review automatically. Please set the query \
                             parameter changesNotSentForReview to true. Once committed, the changes \
                             in this edit can be sent for review from the Google Play Console UI."
                        }
                    });
                }
                edit.shelf.reviews_begun_anew += usize::from(edit.shelf.is_in_review);
                edit.shelf.left_to_send += usize::from(by_hand);
                let edit = self.open.take();
                if let Some(edit) = edit {
                    self.shelves.insert(edit.app, edit.shelf);
                }
                (200, json!({ "id": id }))
            }
            _ if rest.starts_with("/listings/") => {
                edit.shelf
                    .of_page(method, &rest["/listings/".len()..], body)
            }
            _ => match (method, rest.strip_prefix("/tracks/")) {
                (Method::Get, Some(name)) => match edit.shelf.tracks.get(name) {
                    Some(releases) => (200, json!({ "track": name, "releases": releases })),
                    None => refusal(404, "notFound", "Track not found."),
                },
                (Method::Put, Some(name)) => edit.shelf.put(name, body),
                _ => no_method(),
            },
        }
    }

    /// Begins a file, or takes a piece of one.
    pub(super) fn take_file(&mut self, piece: &Piece<'_>) -> Took {
        let header = |name: &str| {
            let mut all = piece.headers.iter();
            let found = all.find(|(of, _)| of.eq_ignore_ascii_case(name));
            found.map_or("", |(_, value)| value.as_str())
        };
        let path = piece.address.strip_prefix(UPLOADS).unwrap_or_default();
        let Some((path, query)) = path.split_once("?uploadType=resumable") else {
            return took(no_method());
        };
        if let Some(id) = query.strip_prefix("&upload_id=") {
            return self.take_piece(piece, id, header("Content-Range"));
        }
        let (app, rest) = path.split_once("/edits/").unwrap_or_default();
        let (edit, kind) = rest.split_once('/').unwrap_or_default();
        let open = self.open.as_ref();
        if open.is_none_or(|open| open.id != edit || open.app != app) {
            return took(no("This Edit has been deleted."));
        }
        let len: u64 = header("X-Upload-Content-Length").parse().unwrap_or(0);
        let sent_as = header("X-Upload-Content-Type");
        let picture = kind.strip_prefix("listings/");
        let is_sent_as = match picture {
            Some(_) => matches!(sent_as, "image/png" | "image/jpeg"),
            None => sent_as == "application/octet-stream",
        };
        let is_right = piece.method == Method::Post
            && query.is_empty()
            && piece.body.is_empty()
            && is_sent_as
            && len > 0;
        let is_kind = kind == "bundles"
            || (kind.starts_with("apks/") && kind.ends_with("/deobfuscationFiles/nativeCode"))
            || picture.is_some_and(|of| open.is_some_and(|open| open.shelf.has_page(of)));
        if !is_right || !is_kind {
            return took(no("The upload is not as it should be."));
        }
        self.made += 1;
        let id = format!("upload-{}", self.made);
        let session = Session {
            edit: edit.to_owned(),
            path: kind.to_owned(),
            kind: sent_as.to_owned(),
            len,
            got: Vec::new(),
            answered: None,
        };
        self.sessions.insert(id.clone(), session);
        Took {
            location: Some(format!("{}&upload_id={id}", piece.address)),
            ..took((200, Value::Null))
        }
    }

    fn take_piece(&mut self, piece: &Piece<'_>, id: &str, range: &str) -> Took {
        let keeps = self.keeps.take();
        let Some(session) = self.sessions.get_mut(id) else {
            return took(refusal(404, "notFound", "No such upload."));
        };
        let there = session.got.len() as u64;
        let (part, len) = range
            .strip_prefix("bytes ")
            .and_then(|range| range.split_once('/'))
            .unwrap_or_default();
        if piece.method != Method::Put || len != session.len.to_string() {
            return took(no("The range is not as it should be."));
        }
        if part != "*" {
            let ends = part.split_once('-').unwrap_or_default();
            let [from, last] = [ends.0, ends.1].map(|at| at.parse().unwrap_or(u64::MAX));
            let sent = piece.body.len() as u64;
            let is_last = from.saturating_add(sent) == session.len;
            let is_right = from == there
                && sent > 0
                && last == from + sent - 1
                && (is_last || (sent.is_multiple_of(UNIT) && from + sent < session.len));
            if !is_right {
                return took(no("The piece is not the one that comes next."));
            }
            let kept = keeps.unwrap_or(piece.body.len()).min(piece.body.len());
            session.got.extend_from_slice(&piece.body[..kept]);
            self.taken += kept as u64;
        } else if !piece.body.is_empty() {
            return took(no("A question has no body."));
        }
        let there = session.got.len() as u64;
        if there < session.len {
            return Took {
                range: (there > 0).then(|| format!("bytes=0-{}", there - 1)),
                ..took((308, Value::Null))
            };
        }
        let open = self.open.as_mut();
        let Some(edit) = open.filter(|edit| edit.id == session.edit) else {
            return took(no("This Edit has been deleted."));
        };
        // Asked again, it answers again.
        let answer = session.answered.get_or_insert_with(|| {
            if session.path == "bundles" {
                edit.shelf.take_bundle(&edit.app, &session.got, self.reads)
            } else if let Some(of) = session.path.strip_prefix("listings/") {
                edit.shelf.take_picture(of, &session.kind, &session.got)
            } else {
                edit.shelf.take_symbols(&session.path, &session.got)
            }
        });
        took(answer.clone())
    }
}

fn in_review(id: &str) -> Answer {
    let error = json!({
        "code": 400, "status": "FAILED_PRECONDITION",
        "message": "You already have changes in review. Cancel this review or wait for it to \
                    complete before you try again.",
        "details": [{
            "@type": "type.googleapis.com/google.rpc.ErrorInfo",
            "reason": "CHANGES_ALREADY_IN_REVIEW", "domain": "googleapis.com",
            "metadata": { "editId": id, "method": "edits.commit" },
        }],
    });
    (400, json!({ "error": error }))
}

impl Shelf {
    fn take_bundle(&mut self, app: &str, bytes: &[u8], reads: Reads) -> Answer {
        let Some((of, number, key)) = reads(bytes) else {
            return no("The file is not a valid Android App Bundle.");
        };
        let sha256 = hex::encode(&Sha256::digest(bytes));
        let kept = Kept { number, sha256 };
        let said = json!({ "versionCode": number, "sha256": kept.sha256 });
        if self.bundles.contains(&kept) {
            return (200, said);
        }
        if of != app {
            return no("APK has the wrong package name.");
        }
        if self.key.as_ref().is_some_and(|ours| *ours != key) {
            return refusal(
                403,
                "forbidden",
                "Your Android App Bundle is signed with the wrong key. Ensure that your App \
                 Bundle is signed with the correct signing key and try again.",
            );
        }
        if self.bundles.iter().any(|one| one.number == number) {
            let message = format!("Version code {number} has already been used.");
            return refusal(403, "forbidden", &message);
        }
        self.bundles.push(kept);
        (200, said)
    }

    fn take_symbols(&mut self, path: &str, bytes: &[u8]) -> Answer {
        let number = path
            .split('/')
            .nth(1)
            .and_then(|number| number.parse().ok());
        let number = number.filter(|number| self.numbers().contains(number));
        match number {
            None => refusal(404, "notFound", "No such version code."),
            Some(_) if self.takes_no_symbols => no("The native debug symbols are not valid."),
            Some(number) => {
                self.symbols.insert(number, bytes.len());
                let said = json!({ "deobfuscationFile": { "symbolType": "nativeCode" } });
                (200, said)
            }
        }
    }

    fn details(&self) -> Value {
        let mut details = json!(self.contact);
        details["defaultLanguage"] = json!(self.language);
        details
    }

    fn put_details(&mut self, body: &str) -> Answer {
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        for (name, value) in body.as_object().into_iter().flatten() {
            let value = value.as_str().unwrap_or_default();
            let is_right = match name.as_str() {
                "contactEmail" => value.contains('@'),
                "contactWebsite" => value.starts_with("http"),
                _ => false,
            };
            if !is_right {
                return no("The details are not valid.");
            }
            self.contact.insert(name.clone(), value.to_owned());
        }
        (200, self.details())
    }

    /// Whether a picture of this language and kind has a page to be on.
    fn has_page(&self, of: &str) -> bool {
        let (language, kind) = of.split_once('/').unwrap_or_default();
        self.listings.contains_key(language)
            && matches!(kind, "icon" | "featureGraphic" | "phoneScreenshots")
    }

    fn pictures(&self, of: &str) -> Vec<Value> {
        let all = self.images.get(of).into_iter().flatten().enumerate();
        all.map(|(at, bytes)| {
            json!({ "id": at.to_string(), "sha256": hex::encode(&Sha256::digest(bytes)) })
        })
        .collect()
    }

    /// The texts of a language, or its pictures of a kind.
    fn of_page(&mut self, method: Method, of: &str, body: &str) -> Answer {
        if of.contains('/') {
            return match method {
                Method::Get if self.pictures(of).is_empty() => (200, json!({})),
                Method::Get => (200, json!({ "images": self.pictures(of) })),
                Method::Delete => {
                    self.images.remove(of);
                    (200, json!({}))
                }
                _ => no_method(),
            };
        }
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let fits = |name: &str, most: usize| {
            let text = body[name].as_str().unwrap_or_default();
            text.chars().count() <= most
        };
        if method != Method::Put || body["language"] != of {
            return no_method();
        }
        let is_named = body["title"]
            .as_str()
            .is_some_and(|title| !title.is_empty());
        if !is_named
            || !fits("title", 30)
            || !fits("shortDescription", 80)
            || !fits("fullDescription", 4000)
        {
            return no("The listing is not valid.");
        }
        self.listings.insert(of.to_owned(), body.clone());
        (200, body)
    }

    fn take_picture(&mut self, of: &str, kind: &str, bytes: &[u8]) -> Answer {
        let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
        let is_jpeg = bytes.starts_with(&[0xff, 0xd8, 0xff]);
        if (kind == "image/png" && !is_png) || (kind == "image/jpeg" && !is_jpeg) {
            return no("The image is not valid.");
        }
        if is_png {
            let side = |at: usize| {
                let bytes = bytes.get(at..at + 4).and_then(|four| four.try_into().ok());
                bytes.map_or(0, u32::from_be_bytes)
            };
            let (size, has_alpha) = ([side(16), side(20)], matches!(bytes.get(25), Some(4 | 6)));
            let (least, most) = (size[0].min(size[1]), size[0].max(size[1]));
            let is_right = match of.rsplit('/').next() {
                Some("icon") => size == [512, 512] && bytes.len() <= 1024 * 1024,
                Some("featureGraphic") => size == [1024, 500] && !has_alpha,
                _ => least >= 320 && most <= 3840 && most * 10 <= least * 23 && !has_alpha,
            };
            if !is_right {
                return no("The image is not of a size or a format that is taken.");
            }
        }
        let all = self.images.entry(of.to_owned()).or_default();
        if all.len() == 8 {
            return no("There are too many images.");
        }
        all.push(bytes.to_vec());
        let image = self.pictures(of).pop();
        (200, json!({ "image": image }))
    }

    fn put(&mut self, name: &str, body: &str) -> Answer {
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let releases = body["releases"].as_array().cloned().unwrap_or_default();
        if !self.tracks.contains_key(name) || body["track"] != name || releases.is_empty() {
            return no("The track is not valid.");
        }
        for one in &releases {
            let numbers = one["versionCodes"].as_array().into_iter().flatten();
            let numbers: Vec<Option<u32>> = numbers
                .map(|number| number.as_str()?.parse().ok())
                .collect();
            let is_there = |number: &Option<u32>| {
                number.is_some_and(|number| self.numbers().contains(&number))
            };
            if numbers.is_empty() || !numbers.iter().all(is_there) {
                return no("The release has a version code that is not there.");
            }
            let part = one["userFraction"].as_f64();
            let is_status = match one["status"].as_str() {
                Some("completed" | "draft") => part.is_none(),
                Some("inProgress") => part.is_some_and(|part| part > 0.0 && part < 1.0),
                _ => false,
            };
            let name = one["name"].as_str().unwrap_or_default();
            if !is_status || name.chars().count() > 50 {
                return no("The release is not valid.");
            }
            for note in one["releaseNotes"].as_array().into_iter().flatten() {
                let text = note["text"].as_str().unwrap_or_default();
                if note["language"] != *self.language || !(1..=500).contains(&text.chars().count())
                {
                    return no("The release notes are not valid.");
                }
            }
        }
        self.tracks.insert(name.to_owned(), releases);
        (200, body)
    }

    fn validate(&self) -> Answer {
        let releases = self.tracks.values().flatten();
        if self.is_draft && releases.clone().any(|one| one["status"] != "draft") {
            return no("Only releases with status draft may be created on draft app.");
        }
        (200, json!({}))
    }
}
