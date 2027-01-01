//! An edit: changes to an app that Google keeps apart until they are committed.

use serde_json::{json, Value};

use super::super::service::said;
use super::file::Source;
use super::page::Changes;
use super::{
    numbers, refusals, stopped, Fault, Left, Method, Order, Parcel, Refused, To, Work, LANGUAGE,
    PUBLIC, TESTERS, TRIES, WAIT,
};

/// How much of the work is done once the bundle is there, and the symbols.
const GAME: f32 = 0.85;
const SYMBOLS: f32 = 0.93;
/// What bundles and symbols are sent as.
const BUNDLE: &str = "application/octet-stream";

pub(super) struct Edit<'w, 'a> {
    pub(super) work: &'w mut Work<'a>,
    /// Its path from the app's id.
    pub(super) path: String,
    /// Whether Google has made it the app's state.
    is_committed: bool,
}

/// What is on each track.
pub(super) struct Tracks(Vec<(String, Vec<Value>)>);

impl Tracks {
    pub fn of(&self, name: &str) -> &[Value] {
        let mut all = self.0.iter();
        all.find(|(of, _)| of == name)
            .map_or(&[], |(_, all)| all.as_slice())
    }

    pub fn testers(&self) -> &[Value] {
        self.of(self.testers_name())
    }

    /// What Google calls the testers' track here.
    fn testers_name(&self) -> &'static str {
        let is_there = |name: &&str| self.0.iter().any(|(of, _)| of == *name);
        TESTERS.into_iter().find(is_there).unwrap_or(TESTERS[0])
    }

    fn name(&self, to: To) -> &'static str {
        match to {
            To::Testers => self.testers_name(),
            To::Public | To::Some(_) => PUBLIC,
        }
    }
}

impl<'w, 'a> Edit<'w, 'a> {
    /// Opens an edit, does `work` in it, and deletes it unless that committed it.
    pub fn with<T>(
        work: &'w mut Work<'a>,
        job: impl FnOnce(&mut Edit<'_, 'a>) -> Result<T, Refused>,
    ) -> Result<T, Refused> {
        // One whose answer was lost is let go by Google as the next is made.
        let said = work.call(Method::Post, "edits", Some(&json!({})), true)?;
        let id = said["id"].as_str().unwrap_or_default();
        let is_id = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
        if id.is_empty() || !id.bytes().all(is_id) {
            let why = "Google Play did not let the app be changed. Try again later.";
            return Err(Fault::passing("Google Play takes no change now", why).into());
        }
        let mut edit = Edit {
            path: format!("edits/{id}"),
            work,
            is_committed: false,
        };
        let done = job(&mut edit);
        if !edit.is_committed {
            // One that cannot be deleted is never committed, and ends by itself.
            let path = edit.path.clone();
            let _ = edit.work.call(Method::Delete, &path, None, false);
        }
        done
    }

    pub(super) fn get(&mut self, path: &str) -> Result<Value, Refused> {
        let path = format!("{}/{path}", self.path);
        self.work.call(Method::Get, &path, None, true)
    }

    pub fn tracks(&mut self) -> Result<Tracks, Refused> {
        let said = self.get("tracks")?;
        let all = said["tracks"].as_array().into_iter().flatten();
        let all = all.filter_map(|one| {
            let releases = one["releases"].as_array().cloned();
            Some((
                one["track"].as_str()?.to_owned(),
                releases.unwrap_or_default(),
            ))
        });
        Ok(Tracks(all.collect()))
    }

    /// The highest build number that Google has, 0 if it has none.
    pub fn highest(&mut self) -> Result<u32, Refused> {
        let mut highest = 0;
        for kind in ["bundles", "apks"] {
            let said = self.get(kind)?;
            let all = said[kind].as_array().into_iter().flatten();
            let all = all.filter_map(|one| u32::try_from(one["versionCode"].as_u64()?).ok());
            highest = highest.max(all.max().unwrap_or(0));
        }
        let Tracks(tracks) = self.tracks()?;
        let released = tracks.iter().flat_map(|(_, releases)| releases);
        Ok(highest.max(released.flat_map(numbers).max().unwrap_or(0)))
    }

    /// Has Google take a bundle and its symbols. Why it did not take the symbols, if only
    /// those.
    pub fn take(&mut self, parcel: &Parcel) -> Result<Option<String>, Refused> {
        self.work.say("Reading the file", 0.01)?;
        let sum = self.work.sum(&parcel.file)?;
        let said = self.get("bundles")?;
        let mut there = said["bundles"].as_array().into_iter().flatten();
        let is_there = there.any(|one| {
            let theirs = one["sha256"].as_str().unwrap_or_default();
            one["versionCode"] == parcel.number && theirs.eq_ignore_ascii_case(&sum)
        });
        if !is_there {
            let to = format!("{}/bundles", self.path);
            let taken = self.work.put_file(
                &to,
                &Source {
                    path: &parcel.file,
                    what: "the game",
                    share: (0.02, GAME),
                    kind: BUNDLE,
                },
            )?;
            self.work.is_whole(&taken, &sum, &parcel.file)?;
            if taken["versionCode"].as_u64() != Some(parcel.number.into()) {
                let why = "Google Play reads another build number in the file than we do. Nothing \
                           was released. Build the game again, and send that.";
                return Err(Fault::new("Another build number", why).into());
            }
        }
        let Some(symbols) = &parcel.symbols else {
            return Ok(None);
        };
        let to = format!(
            "{}/apks/{}/deobfuscationFiles/nativeCode",
            self.path, parcel.number
        );
        let sent = self.work.put_file(
            &to,
            &Source {
                path: symbols,
                what: "what crashes are read with",
                share: (GAME, SYMBOLS),
                kind: BUNDLE,
            },
        );
        match sent {
            Ok(_) => Ok(None),
            Err(refused) if refused.fault.passes || refused.kind != super::Kind::Other => {
                Err(refused)
            }
            // The game is as good without them.
            Err(refused) => Ok(Some(refused.fault.why)),
        }
    }

    /// Releases the build with this number, and commits the edit.
    pub fn release(&mut self, number: u32, name: &str, order: &Order) -> Result<Left, Refused> {
        self.work.say("Making the release", SYMBOLS)?;
        let track = self.tracks()?.name(order.to);
        let mut release = json!({
            "name": name, "versionCodes": [number.to_string()], "status": "completed",
        });
        if let To::Some(part) = order.to {
            release["status"] = json!("inProgress");
            release["userFraction"] = json!(f64::from(part) / 100.0);
        }
        let notes = order.notes.trim();
        if !notes.is_empty() {
            let language = language_of(&self.get("details")?);
            release["releaseNotes"] = json!([{ "language": language, "text": notes }]);
        }
        self.place_and_commit(Commit {
            change: Change::Release {
                track,
                release,
                number,
            },
            anew: order.anew,
            left: Left::Nothing,
        })
    }

    /// Commits changes to the app's page that are in the edit.
    pub fn commit_page(&mut self, changes: Changes, anew: bool) -> Result<Left, Refused> {
        self.place_and_commit(Commit {
            change: Change::Page(changes),
            anew,
            left: Left::Nothing,
        })
    }

    fn place_and_commit(&mut self, mut commit: Commit) -> Result<Left, Refused> {
        self.place(&mut commit)?;
        self.commit(commit)
    }

    /// Puts a release on its track and has Google look at the whole. A draft app's is left
    /// to be rolled out by hand.
    fn place(&mut self, commit: &mut Commit) -> Result<(), Refused> {
        let validate = format!("{}:validate", self.path);
        loop {
            let placed = match &commit.change {
                Change::Release { track, release, .. } => {
                    let to = format!("{}/tracks/{track}", self.path);
                    let body = json!({ "track": track, "releases": [release] });
                    self.ask(Method::Put, &to, Some(&body))?
                }
                Change::Page(_) => Ok(Value::Null),
            };
            let placed = match placed {
                Ok(_) => {
                    self.work.say("Having Google Play check it", 0.95)?;
                    self.ask(Method::Post, &validate, None)?
                }
                refused => refused,
            };
            match placed {
                Ok(_) => return Ok(()),
                Err(Answer::Draft) if commit.can_be_by_hand() => commit.by_hand(),
                // Said of committing, which may be told.
                Err(Answer::Sending) => return Ok(()),
                Err(Answer::InReview(_)) if commit.anew => return Ok(()),
                Err(answer) => return Err(answer.refused(&commit.change)),
            }
        }
    }

    /// The same as [`Work::call`], with the refusals that there is something to be done about.
    fn ask(
        &mut self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Result<Value, Answer>, Refused> {
        let address = self.work.address(path);
        let headers: Vec<_> = body
            .map(|_| ("Content-Type", "application/json".to_owned()))
            .into_iter()
            .collect();
        let body = body.map(Value::to_string).unwrap_or_default();
        let mut tries = 0;
        loop {
            self.work.go_on()?;
            let google = &mut self.work.google;
            let refused = match google.send(method, &address, &headers, body.as_bytes(), WAIT) {
                Ok(took) if took.reply.status == 200 => return Ok(Ok(said(&took.reply))),
                Ok(took) if refusals::wants_draft(&took.reply) => return Ok(Err(Answer::Draft)),
                Ok(took) if refusals::wants_sending(&took.reply) => {
                    return Ok(Err(Answer::Sending))
                }
                Ok(took) => refusals::read(google, &took.reply, self.work.app),
                Err(fault) => fault.into(),
            };
            if refused.kind == super::Kind::InReview {
                return Ok(Err(Answer::InReview(refused)));
            }
            tries += 1;
            if !refused.fault.passes || tries >= TRIES {
                return Err(refused);
            }
            self.work.pause(tries, true)?;
        }
    }

    /// Commits the edit. What becomes of one whose answer is lost is found out, as it may be
    /// out already.
    fn commit(&mut self, mut commit: Commit) -> Result<Left, Refused> {
        let doing = match &commit.change {
            Change::Release { .. } => "Releasing it",
            Change::Page(_) => "Giving it to Google Play",
        };
        self.work.say(doing, 0.97)?;
        let (mut tries, mut is_lost) = (0, false);
        loop {
            let mut query = match commit.anew {
                true => "changesInReviewBehavior=CANCEL_IN_REVIEW_AND_SUBMIT".to_owned(),
                false => "changesInReviewBehavior=ERROR_IF_IN_REVIEW".to_owned(),
            };
            if commit.left == Left::SendForReview {
                query.push_str("&changesNotSentForReview=true");
            }
            let path = format!("{}:commit?{query}", self.path);
            let address = self.work.address(&path);
            let google = &mut self.work.google;
            let refused = match google.send(Method::Post, &address, &[], b"", WAIT) {
                Ok(took) if took.reply.status == 200 => {
                    self.is_committed = true;
                    return Ok(commit.left);
                }
                Ok(took) => {
                    let reply = took.reply;
                    if refusals::wants_draft(&reply) && commit.can_be_by_hand() {
                        commit.by_hand();
                        self.place(&mut commit)?;
                        continue;
                    }
                    if refusals::wants_sending(&reply) && commit.left == Left::Nothing {
                        commit.left = Left::SendForReview;
                        continue;
                    }
                    let is_gone = refusals::is_edit_gone(&reply);
                    if refusals::wants_draft(&reply) {
                        return Err(Answer::Draft.refused(&commit.change));
                    }
                    let refused = refusals::read(google, &reply, self.work.app);
                    if !refused.fault.passes && !(is_lost && is_gone) {
                        return Err(refused);
                    }
                    refused
                }
                Err(fault) => fault.into(),
            };
            is_lost = true;
            tries += 1;
            if tries >= TRIES {
                return Err(unsure(&commit.change, &refused));
            }
            // It is not stopped here: whether the release is out has to be known first.
            self.work.pause(tries, false)?;
            match self.is_open() {
                Ok(true) if self.work.job.is_stopped() => return Err(stopped()),
                Ok(true) => {}
                Ok(false) => {
                    self.is_committed = true;
                    return match self.is_out(&commit) {
                        Ok(true) => Ok(commit.left),
                        Ok(false) => Err(refused),
                        Err(_) => Err(unsure(&commit.change, &refused)),
                    };
                }
                Err(_) => return Err(unsure(&commit.change, &refused)),
            }
        }
    }

    /// Whether the edit can still be committed.
    fn is_open(&mut self) -> Result<bool, Refused> {
        let path = self.path.clone();
        match self.work.call(Method::Get, &path, None, false) {
            Ok(_) => Ok(true),
            Err(refused) if refused.fault.passes => Err(refused),
            Err(_) => Ok(false),
        }
    }

    /// Whether the release, or the page's changes, are in the app as it is now.
    fn is_out(&mut self, commit: &Commit) -> Result<bool, Refused> {
        let said = self
            .work
            .call(Method::Post, "edits", Some(&json!({})), false)?;
        let id = said["id"].as_str().unwrap_or_default().to_owned();
        let path = format!("edits/{id}");
        let is_out = match &commit.change {
            Change::Release {
                track,
                release,
                number,
            } => {
                let track = format!("{path}/tracks/{track}");
                let said = self.work.call(Method::Get, &track, None, false);
                said.map(|said| {
                    let mut releases = said["releases"].as_array().into_iter().flatten();
                    releases.any(|one| {
                        one["status"] == release["status"]
                            && one["userFraction"] == release["userFraction"]
                            && numbers(one).any(|one| one == *number)
                    })
                })
            }
            Change::Page(changes) => changes.are_there(self.work, &path),
        };
        let _ = self.work.call(Method::Delete, &path, None, false);
        is_out
    }
}

/// A change to the app that is to be committed.
struct Commit {
    change: Change,
    anew: bool,
    left: Left,
}

enum Change {
    Release {
        track: &'static str,
        release: Value,
        number: u32,
    },
    Page(Changes),
}

impl Commit {
    fn can_be_by_hand(&self) -> bool {
        self.left == Left::Nothing && matches!(self.change, Change::Release { .. })
    }

    /// Leaves a release to be rolled out by hand.
    fn by_hand(&mut self) {
        let Change::Release { release, .. } = &mut self.change else {
            return;
        };
        self.left = Left::RollOut;
        release["status"] = json!("draft");
        if let Some(release) = release.as_object_mut() {
            release.remove("userFraction");
        }
    }
}

/// The language an app's page is in first, by its details.
pub(super) fn language_of(details: &Value) -> String {
    let language = details["defaultLanguage"].as_str();
    let language = language.filter(|one| !one.is_empty());
    language.unwrap_or(LANGUAGE).to_owned()
}

/// A refusal that another way of asking is an answer to.
enum Answer {
    Draft,
    Sending,
    InReview(Refused),
}

impl Answer {
    fn refused(self, change: &Change) -> Refused {
        match (self, change) {
            (Answer::InReview(refused), _) => refused,
            (_, Change::Page(_)) => Fault::new(
                "Google Play takes no change now",
                "Google Play takes no change to this app's page from here before the app's first \
                 release is out. Fill the page in by hand in Play Console, or send it from here \
                 after that.",
            )
            .into(),
            (Answer::Draft | Answer::Sending, _) => Fault::new(
                "Google Play takes no release now",
                "Google Play takes no release of this app from here. Make it in Play Console, by \
                 the steps for that.",
            )
            .into(),
        }
    }
}

/// Said where the connection went in the last step, and did not come back.
fn unsure(change: &Change, refused: &Refused) -> Refused {
    let (what, title) = match change {
        Change::Release { .. } => ("the release was made", "Not known whether it was released"),
        Change::Page(_) => ("Google Play has the page", "Not known whether it was sent"),
    };
    let why = format!(
        "The connection was lost in the last step, so it is not known whether {what}. \
         Send it again once there is a connection: what Google has already is not sent twice. {}",
        refused.fault.why
    );
    Fault::passing(title, why).into()
}
