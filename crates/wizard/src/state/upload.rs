//! Sending what was built to Google Play with the developer's own key: to the testers, and as
//! an update to every player of a game that is public there.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use placewright_download::Fetching;
use placewright_packager::outputs::{self, Runtimes};
use placewright_payments::google_play::upload::{
    self, Kind, Left, Order, Refused, Released, Standing, To, MOST_NOTES,
};
use placewright_payments::hosts::Job;
use placewright_payments::{Asks, Fault};

use super::providers::PLAY;
use super::setup::Said;
use super::{App, Stage, Stands, Step, Tick, Wizard};
use crate::build;

/// What a stage says that is for when the developer wants it, and holds nothing up.
pub const WHEN_WANTED: &str = "When you have an update";
pub const IS_READY: &str = "An update is ready";
pub const IN_PART: &str = "Some players have it";

/// How so many of the players are chosen who get an update first.
pub const FIRST: u8 = 10;

/// What came of sending, and what it is sent with.
#[derive(Default)]
pub(super) struct Uploads {
    notes: String,
    /// What came of the last upload of each app to its testers, and of its last update.
    testers: BTreeMap<App, Result<Released, Refused>>,
    public: BTreeMap<App, Result<Released, Refused>>,
    /// Who had what as Google was last asked.
    stand: BTreeMap<App, Result<Standing, Refused>>,
}

/// One thing said of an app, as it comes.
pub(super) enum OfApp {
    Sent(App, Result<Released, Refused>),
    Updated(App, Result<Released, Refused>),
    Stands(App, Result<Standing, Refused>),
}

/// The bundle that an app is sent as, which is of that app.
fn parcel(
    file: &std::path::Path,
    id: &str,
    runtimes: &Runtimes,
) -> Result<upload::Parcel, Refused> {
    let refused = |short: &str, why: String| Refused {
        kind: Kind::Other,
        fault: Fault::new(short, why),
    };
    let parcel = outputs::parcel(file, runtimes)
        .map_err(|why| refused("No whole file", super::capitalise(&format!("{why}."))))?;
    match parcel.app == id {
        true => Ok(parcel),
        false => Err(refused(
            "Of another app",
            format!(
                "The file in the output folder is of `{}`, and this app is `{id}`. Build the game \
                 again.",
                parcel.app
            ),
        )),
    }
}

/// What a build asks Google before it begins: which number it may have.
pub(super) struct Numbers {
    asks: Arc<dyn Asks>,
    key: String,
    apps: Vec<String>,
}

impl Numbers {
    /// The number for the next build: `wanted`, or the first that is free after it. A build
    /// goes on without an answer, as it may be made for other than Google Play.
    pub(super) fn free(&self, wanted: u32, say: &mut dyn FnMut(build::Said)) -> u32 {
        let (stop, quiet) = (AtomicBool::new(false), |_: &str, _: f32| ());
        let job = Job {
            asks: &*self.asks,
            stop: &stop,
            say: &quiet,
            // Nobody is to wait for a build because the connection is down.
            wait: Duration::ZERO,
        };
        let line = match upload::free_number(&self.key, &self.apps, wanted, &job) {
            Ok(number) if number == wanted => return wanted,
            Ok(number) => {
                say(build::Said::Number(number));
                let line = format!(
                    "Google Play has build {}: this one is number {number}",
                    number - 1
                );
                say(build::Said::Line(line));
                return number;
            }
            Err(refused) => format!(
                "Google Play did not say which build numbers are used, so this build keeps number \
                 {wanted}: {}",
                refused.fault.short
            ),
        };
        say(build::Said::Line(line));
        wanted
    }
}

impl Wizard {
    /// Whether the developer gave a key that uploads, for a game that is to be in Google Play.
    pub fn can_upload(&self) -> bool {
        self.publishes_on_play() && self.is_on_android() && self.has_store_key(PLAY)
    }

    /// What is new in the next release, in the developer's words.
    pub fn release_notes(&self) -> &str {
        &self.uploads.notes
    }

    pub fn set_release_notes(&mut self, notes: String) {
        self.uploads.notes = notes;
    }

    /// Why nothing can be uploaded now, as a sentence.
    pub fn cannot_upload(&self) -> Option<String> {
        if !self.can_upload() {
            return Some("Give the key that uploads your game first.".to_owned());
        }
        if self.is_building() {
            return Some("Wait until the build is done.".to_owned());
        }
        if !self.apps().iter().any(|(app, _)| self.is_built(*app)) {
            return Some("Build the game first, in the last step.".to_owned());
        }
        self.notes_fault()
    }

    fn notes_fault(&self) -> Option<String> {
        let count = self.uploads.notes.trim().chars().count();
        (count > MOST_NOTES).then(|| {
            format!("What is new has {count} characters, and Google Play takes {MOST_NOTES}.")
        })
    }

    /// Uploads each app that is built to its own place in Google Play, and releases it to its
    /// testers. `anew` has Google begin again with changes it is looking at now.
    pub fn upload(&mut self, anew: bool) -> Result<(), String> {
        let asks = self.asks()?;
        if let Some(why) = self.cannot_upload() {
            return self.refuse(why);
        }
        let apps = self.apps().into_iter();
        let apps = apps.filter(|(app, _)| self.is_built(*app));
        let apps = apps.filter_map(|(app, id)| Some((app, id?, self.bundle(app))));
        let apps: Vec<_> = apps.collect();
        let runtimes = Runtimes {
            folder: self.runtimes.clone(),
        };
        self.uploads.testers.clear();
        // What the testers have is another thing after this.
        self.uploads.stand.clear();
        self.uploads.public.clear();
        let (key, notes) = self.sends_with();
        let wait = self.asks_again();
        let running = Fetching::on_a_thread("upload", move |stop, say| {
            let count = apps.len();
            for (at, (app, id, file)) in apps.iter().enumerate() {
                let doing = |what: &str, done: f32| {
                    let what = match count {
                        1 => what.to_owned(),
                        _ => format!("{}: {what}", app.title()),
                    };
                    say(Said::Doing(what, (at as f32 + done) / count as f32));
                };
                let job = Job {
                    asks: &*asks,
                    stop,
                    say: &doing,
                    wait,
                };
                let order = Order {
                    to: To::Testers,
                    notes: &notes,
                    anew,
                };
                let sent = parcel(file, id, &runtimes)
                    .and_then(|parcel| upload::send(&key, &parcel, &order, &job));
                let is_stopped = matches!(&sent, Err(refused) if refused.kind == Kind::Stopped);
                say(Said::OfApp(OfApp::Sent(*app, sent)));
                if is_stopped {
                    return;
                }
            }
        });
        self.begin(Stage::PlayTest, "Uploading your game".to_owned(), running);
        Ok(())
    }

    /// The same from the page of the build, with the stage that says how it goes brought up.
    pub fn upload_from_build(&mut self) {
        self.go(Step::Android);
        // A refusal is shown by the notice it sets.
        let _ = self.upload(false);
        self.show_stage(Some(Stage::PlayTest));
    }

    pub(super) fn sends_with(&self) -> (String, String) {
        let key = self.store_key(PLAY).unwrap_or_default().to_owned();
        (key, self.uploads.notes.trim().to_owned())
    }

    pub(super) fn asks_again(&self) -> Duration {
        let services = self.assets.services.as_ref();
        services.map(|all| all.asks_again).unwrap_or_default()
    }

    /// What came of the last upload of an app to its testers.
    pub fn uploaded(&self, app: App) -> Option<&Result<Released, Refused>> {
        self.uploads.testers.get(&app)
    }

    /// What came of the last update of an app for every player.
    pub fn updated(&self, app: App) -> Option<&Result<Released, Refused>> {
        self.uploads.public.get(&app)
    }

    /// Who has which version of an app, as Google said when it was last asked.
    pub fn who_has(&self, app: App) -> Option<&Result<Standing, Refused>> {
        self.uploads.stand.get(&app)
    }

    /// Asks Google who has which version of each app.
    pub fn ask_who_has(&mut self) -> Result<(), String> {
        let asks = self.asks()?;
        let apps = self.apps().into_iter();
        let apps: Vec<_> = apps.filter_map(|(app, id)| Some((app, id?))).collect();
        self.uploads.public.clear();
        let (key, _) = self.sends_with();
        let wait = self.asks_again();
        let running = Fetching::on_a_thread("who has it", move |stop, say| {
            let job = Job {
                asks: &*asks,
                stop,
                say: &|_, _| (),
                wait,
            };
            for (app, id) in &apps {
                let stands = upload::standing(&key, id, &job);
                say(Said::OfApp(OfApp::Stands(*app, stands)));
            }
        });
        let doing = "Asking Google Play who has which version".to_owned();
        self.begin(Stage::PublicUpdate, doing, running);
        Ok(())
    }

    /// Gives the players of a public game what its testers have: all of them, or a part first.
    pub fn update_public(&mut self, app: App, to: To, anew: bool) -> Result<(), String> {
        let asks = self.asks()?;
        if let Some(why) = self.notes_fault() {
            return self.refuse(why);
        }
        let tested = match self.who_has(app) {
            Some(Ok(standing)) => standing.testers.clone(),
            _ => None,
        };
        let (Some(tested), Some(id)) = (tested.filter(|_| to != To::Testers), self.app_id(app))
        else {
            return self.refuse("Ask first which version your testers have.".to_owned());
        };
        let (key, notes) = self.sends_with();
        let wait = self.asks_again();
        let running = Fetching::on_a_thread("update", move |stop, say| {
            let doing = |what: &str, done: f32| say(Said::Doing(what.to_owned(), done));
            let job = Job {
                asks: &*asks,
                stop,
                say: &doing,
                wait,
            };
            let order = Order {
                to,
                notes: &notes,
                anew,
            };
            let sent = upload::promote(&key, &id, &tested, &order, &job);
            let is_sent = sent.is_ok();
            say(Said::OfApp(OfApp::Updated(app, sent)));
            if is_sent {
                let stands = upload::standing(&key, &id, &job);
                say(Said::OfApp(OfApp::Stands(app, stands)));
            }
        });
        self.begin(
            Stage::PublicUpdate,
            "Updating the public game".to_owned(),
            running,
        );
        Ok(())
    }

    pub(super) fn take_of_app(&mut self, said: OfApp) {
        match said {
            OfApp::Sent(app, sent) => {
                match &sent {
                    Ok(released) => {
                        let number = released.number;
                        if released.left != Left::RollOut {
                            self.remember_released(app);
                        }
                        self.raise_build_number(number);
                    }
                    Err(refused) if refused.kind == Kind::Number => {
                        self.raise_build_number(self.project.android.build);
                    }
                    Err(_) => {}
                }
                self.uploads.testers.insert(app, sent);
            }
            OfApp::Updated(app, sent) => drop(self.uploads.public.insert(app, sent)),
            OfApp::Stands(app, stands) => drop(self.uploads.stand.insert(app, stands)),
        }
    }

    /// Lets go of what was said of an upload, as of a file that is there no more.
    pub(super) fn forget_uploads(&mut self) {
        self.uploads.testers.clear();
    }

    /// What is wrong with the last upload, where it is for the developer to put right.
    pub(super) fn upload_fault(&self) -> Option<&Fault> {
        fault_of(&self.uploads.testers)
    }

    /// What a build asks Google with, if it has a key to ask with.
    pub(super) fn numbers(&self) -> Option<Numbers> {
        let services = self
            .assets
            .services
            .as_ref()
            .filter(|_| self.can_upload())?;
        Some(Numbers {
            asks: services.asks.clone(),
            key: self.store_key(PLAY)?.to_owned(),
            apps: self.apps().into_iter().filter_map(|(_, id)| id).collect(),
        })
    }

    /// Whether the public game can be updated from here: it is public, as far as the developer
    /// has said, and there is a key.
    pub(super) fn updates_public(&self) -> bool {
        let apps = self.apps();
        let mut apps = apps.iter();
        self.can_upload() && apps.any(|(app, _)| self.is_ticked(&Tick::Public(*app)))
    }

    pub(super) fn public_stands(&self) -> Stands {
        if let Some(fault) = fault_of(&self.uploads.public).or(fault_of(&self.uploads.stand)) {
            return Stands::Wrong(fault.clone());
        }
        let known = self.uploads.stand.values().flatten();
        let known: Vec<_> = known.filter(|standing| standing.is_public).collect();
        if known.iter().any(|standing| standing.update().is_some()) {
            return Stands::Later(IS_READY);
        }
        let in_part = |one: &&Standing| matches!(&one.public, Some(out) if out.part.is_some());
        match known.iter().any(in_part) {
            true => Stands::Later(IN_PART),
            false => Stands::Later(WHEN_WANTED),
        }
    }
}

/// The first of these that is wrong, and not only stopped or said how to go on from.
pub(super) fn fault_of<T>(all: &BTreeMap<App, Result<T, Refused>>) -> Option<&Fault> {
    let mut refused = all.values().filter_map(|one| one.as_ref().err());
    let refused = refused.find(|one| matches!(one.kind, Kind::Other | Kind::Number));
    refused.map(|one| &one.fault)
}
