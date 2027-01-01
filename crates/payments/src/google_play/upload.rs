//! Puts a game's bundle in Google Play and releases it: to the testers, or as an update to
//! every player of a game that is public there already.
//!
//! All of it is done in an edit, which Google takes as a whole when it is committed. One that
//! is not is deleted, so a stop or a fault leaves the app as it was.
//!
//! <https://developers.google.com/android-publisher/edits>

mod edit;
mod file;
pub mod page;
mod refusals;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::service::{said, Google};
use crate::asks::{Asks, Method};
use crate::hosts::Job;
use crate::Fault;
use edit::Edit;

/// The most characters Google takes of what is new in a release, in one language.
pub const MOST_NOTES: usize = 500;

/// The language of a game's page that names none.
const LANGUAGE: &str = "en-US";

/// The testers' track, by the name Google's documentation has and the one its answers have.
const TESTERS: [&str; 2] = ["qa", "internal"];
const PUBLIC: &str = "production";

/// A bundle to be sent, as its file says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parcel {
    /// The id of its app, which is the app in Google Play it goes to.
    pub app: String,
    /// Its build number: Google's version code.
    pub number: u32,
    /// The version players see.
    pub version: String,
    pub file: PathBuf,
    /// A zip with the symbols of its library, by which Google reads a crash.
    pub symbols: Option<PathBuf>,
}

/// Who is to have a release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// Those on the lists of Google Play's internal testing.
    Testers,
    /// Every player.
    Public,
    /// So many of every hundred players, and the others later.
    Some(u8),
}

/// How a release is to be made.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub to: To,
    /// What is new in it, for its players; empty for nothing.
    pub notes: &'a str,
    /// Whether changes that Google is looking at now may be sent anew with this one, so that it
    /// begins again.
    pub anew: bool,
}

/// What is left to do with a release that Google has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    Nothing,
    /// To roll it out in Play Console, which takes that from nobody else for an app that is a
    /// draft still.
    RollOut,
    /// To send it for review there, after Google turned an earlier one down.
    SendForReview,
}

/// A release that was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Released {
    pub app: String,
    pub number: u32,
    /// What it is called, as `1.2 (build 7)`.
    pub name: String,
    pub to: To,
    pub left: Left,
    /// Why Google did not take the symbols, if it did not. The release is there all the same.
    pub no_symbols: Option<String>,
}

/// What a refusal leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Other,
    Stopped,
    /// The build number was used before, or is lower than one players have.
    Number,
    /// Google is looking at changes that were sent before.
    InReview,
    /// Google knows the app only once its first bundle was given by hand.
    FirstByHand,
    /// The app's page has something other than what was sent from here, which would be lost.
    Differs,
}

/// Why nothing was released.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub kind: Kind,
    pub fault: Fault,
}

impl Refused {
    fn new(kind: Kind, fault: Fault) -> Refused {
        Refused { kind, fault }
    }
}

impl From<Fault> for Refused {
    fn from(fault: Fault) -> Refused {
        Refused::new(Kind::Other, fault)
    }
}

fn stopped() -> Refused {
    let why = "Stopped. Nothing was released, and nothing in Google Play has changed.";
    Refused::new(Kind::Stopped, Fault::new("Stopped", why))
}

/// One release as Google has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    pub number: u32,
    pub name: String,
    /// How many of every hundred players have it, where it is not all of them.
    pub part: Option<u8>,
}

/// What an app's testers and its players have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub testers: Option<Out>,
    pub public: Option<Out>,
    /// Whether Google has accepted a release for every player, after which it takes updates.
    pub is_public: bool,
}

impl Standing {
    /// What the testers have and the players do not.
    pub fn update(&self) -> Option<&Out> {
        let has = self.public.as_ref().map_or(0, |out| out.number);
        self.testers.as_ref().filter(|out| out.number > has)
    }
}

/// At work on one app.
struct Work<'a> {
    google: Google<&'a dyn Asks>,
    app: &'a str,
    job: &'a Job<'a>,
}

/// How often a call that did not get through is made again, and the longest wait between two,
/// in times of [`Job::wait`].
const TRIES: u32 = 8;
const LONGEST_WAIT: u32 = 16;

/// How long a call may take. Google looks at a whole bundle in some of them.
const WAIT: Duration = Duration::from_secs(180);

impl<'a> Work<'a> {
    fn new(key: &str, app: &'a str, job: &'a Job<'a>) -> Result<Work<'a>, Refused> {
        Ok(Work {
            google: Google::new(key, job.asks)?,
            app,
            job,
        })
    }

    fn go_on(&self) -> Result<(), Refused> {
        match self.job.is_stopped() {
            true => Err(stopped()),
            false => Ok(()),
        }
    }

    /// Says what is being done, unless it is to stop.
    fn say(&self, what: &str, done: f32) -> Result<(), Refused> {
        self.go_on()?;
        (self.job.say)(what, done);
        Ok(())
    }

    /// Waits before something is tried for the so-manieth time.
    fn pause(&self, tries: u32, heeds_stop: bool) -> Result<(), Refused> {
        let times = 1 << tries.saturating_sub(1).min(8);
        let until = Instant::now() + self.job.wait * LONGEST_WAIT.min(times);
        loop {
            if heeds_stop {
                self.go_on()?;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }

    /// The address of something of the app's. `path` is what comes after its id.
    fn address(&self, path: &str) -> String {
        format!("{}{}/{path}", super::service::API, self.app)
    }

    /// Makes a call that does no harm when it is made twice, again and again while Google cannot
    /// be reached.
    fn call(
        &mut self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        heeds_stop: bool,
    ) -> Result<Value, Refused> {
        let address = self.address(path);
        let headers: Vec<_> = body
            .map(|_| ("Content-Type", "application/json".to_owned()))
            .into_iter()
            .collect();
        let body = body.map(Value::to_string).unwrap_or_default();
        let mut tries = 0;
        loop {
            if heeds_stop {
                self.go_on()?;
            }
            let took = self
                .google
                .send(method, &address, &headers, body.as_bytes(), WAIT);
            let refused = match took {
                Ok(took) if matches!(took.reply.status, 200 | 201 | 204) => {
                    return Ok(said(&took.reply));
                }
                Ok(took) => refusals::read(&self.google, &took.reply, self.app),
                Err(fault) => fault.into(),
            };
            tries += 1;
            if !refused.fault.passes || tries >= TRIES {
                return Err(refused);
            }
            self.pause(tries, heeds_stop)?;
        }
    }

    /// Whether Google has accepted a release of it for every player.
    fn is_public(&mut self) -> Result<bool, Refused> {
        let path = format!("tracks/{PUBLIC}/releases");
        let said = self.call(Method::Get, &path, None, true)?;
        let mut releases = said["releases"].as_array().into_iter().flatten();
        Ok(releases.any(|one| one["releaseLifecycleState"] == "RELEASE_LIFECYCLE_STATE_PUBLISHED"))
    }

    fn needs_public(&mut self, to: To) -> Result<(), Refused> {
        if to == To::Testers || self.is_public()? {
            return Ok(());
        }
        Err(Fault::new(
            "Not public yet",
            format!(
                "`{}` has no release for every player that Google has accepted. The first is made \
                 in Play Console, where Google has questions about the game. After that its updates \
                 can be sent from here.",
                self.app
            ),
        )
        .into())
    }
}

/// Checks an order before anything is asked.
fn check(order: &Order) -> Result<(), Refused> {
    let count = order.notes.trim().chars().count();
    if count > MOST_NOTES {
        let why = format!(
            "What is new has {count} characters, and Google Play takes {MOST_NOTES}. Make it \
             shorter."
        );
        return Err(Fault::new("Too much text", why).into());
    }
    if matches!(order.to, To::Some(part) if !(1..100).contains(&part)) {
        return Err(Fault::new(
            "No such part",
            "Give a part of the players from 1 to 99 percent.",
        )
        .into());
    }
    Ok(())
}

/// Uploads a bundle and releases it. One that Google has already is not sent again.
pub fn send(key: &str, parcel: &Parcel, order: &Order, job: &Job<'_>) -> Result<Released, Refused> {
    check(order)?;
    let mut work = Work::new(key, &parcel.app, job)?;
    work.say("Asking Google Play about the app", 0.0)?;
    work.needs_public(order.to)?;
    let name = release_name(&parcel.version, parcel.number);
    Edit::with(&mut work, |edit| {
        let no_symbols = edit.take(parcel)?;
        let left = edit.release(parcel.number, &name, order)?;
        Ok(Released {
            app: parcel.app.clone(),
            number: parcel.number,
            name,
            to: order.to,
            left,
            no_symbols,
        })
    })
}

/// Releases to the players what the testers have, which is not sent again.
pub fn promote(
    key: &str,
    app: &str,
    tested: &Out,
    order: &Order,
    job: &Job<'_>,
) -> Result<Released, Refused> {
    check(order)?;
    let mut work = Work::new(key, app, job)?;
    work.say("Asking Google Play about the app", 0.0)?;
    work.needs_public(order.to)?;
    Edit::with(&mut work, |edit| {
        let left = edit.release(tested.number, &tested.name, order)?;
        Ok(Released {
            app: app.to_owned(),
            number: tested.number,
            name: tested.name.clone(),
            to: order.to,
            left,
            no_symbols: None,
        })
    })
}

/// What an app's testers and players have now.
pub fn standing(key: &str, app: &str, job: &Job<'_>) -> Result<Standing, Refused> {
    let mut work = Work::new(key, app, job)?;
    work.say("Asking Google Play who has which version", 0.2)?;
    let is_public = work.is_public()?;
    let tracks = Edit::with(&mut work, |edit| edit.tracks())?;
    Ok(Standing {
        testers: newest(tracks.testers()),
        public: newest(tracks.of(PUBLIC)),
        is_public,
    })
}

/// The build number to make the next build of these apps with: `wanted`, or if Google has that
/// or a higher one, the one after. An app that Google does not know yet has used none.
pub fn free_number(key: &str, apps: &[String], wanted: u32, job: &Job<'_>) -> Result<u32, Refused> {
    let mut number = wanted;
    for app in apps {
        let mut work = Work::new(key, app, job)?;
        work.say("Asking Google Play which build numbers are used", 0.0)?;
        let highest = match Edit::with(&mut work, |edit| edit.highest()) {
            Ok(highest) => highest,
            Err(refused) if refused.kind == Kind::FirstByHand => continue,
            Err(refused) => return Err(refused),
        };
        if number <= highest {
            number = highest.saturating_add(1);
        }
    }
    Ok(number)
}

/// What a release is called, in the 50 characters that Google takes.
fn release_name(version: &str, number: u32) -> String {
    let build = format!(" (build {number})");
    let version: String = version.chars().take(50 - build.len()).collect();
    version + &build
}

/// The release of a track with the highest number that its people have.
fn newest(releases: &[Value]) -> Option<Out> {
    let out = releases.iter().filter_map(|one| {
        let is_out = matches!(one["status"].as_str(), Some("completed" | "inProgress"));
        let number = numbers(one).max().filter(|_| is_out)?;
        let part = one["userFraction"].as_f64();
        let part = part.map(|part| (part * 100.0).round().clamp(1.0, 99.0) as u8);
        let name = one["name"].as_str().filter(|name| !name.is_empty());
        Some(Out {
            number,
            name: name.map_or_else(|| format!("build {number}"), str::to_owned),
            part: part.filter(|_| one["status"] == "inProgress"),
        })
    });
    out.max_by_key(|one| one.number)
}

/// The build numbers in a release, which Google writes as texts.
fn numbers(release: &Value) -> impl Iterator<Item = u32> + '_ {
    let all = release["versionCodes"].as_array().into_iter().flatten();
    all.filter_map(|one| match one.as_str() {
        Some(text) => text.parse().ok(),
        None => one.as_u64()?.try_into().ok(),
    })
}

#[cfg(test)]
mod tests;
