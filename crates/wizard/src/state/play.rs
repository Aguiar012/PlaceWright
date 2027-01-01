//! What the Android step leads a developer through at Google, a stage at a time: the app in
//! Play Console, its testing release, Google Login's clients, and what selling needs. Nothing
//! of Google's tells whether most of it is done, so the developer ticks it, and the wizard
//! remembers the ticks on this computer and not in the project's file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use placewright_pack::Hash;
use placewright_packager::project::Paid;
use placewright_packager::{outputs, project};
use placewright_payments::google_play::catalog::Sent;
use placewright_payments::{Fault, Sales};

use super::providers::PLAY;
use super::{absolute, capitalise, Notice, Stage, Stands, Wizard};

/// What a stage waits for before there is anything to do in it.
pub const AFTER_BUILD: &str = "After the build";
pub const AFTER_RELEASE: &str = "After the release";
pub const AFTER_TRYING: &str = "After you have tried it";

/// One of the two apps a game can be on Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum App {
    /// The single-player game.
    Alone,
    Client,
}

impl App {
    pub const fn title(self) -> &'static str {
        match self {
            App::Alone => "Single-player game",
            App::Client => "Client",
        }
    }
}

/// Something only the developer can say is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tick {
    /// The apps' ids are as the developer wants them.
    Ids,
    /// The signing key's folder is kept somewhere else too.
    Backup,
    /// The app is there in Play Console.
    Made(App),
    /// A bundle of it was rolled out to the testers.
    Released(App),
    /// It has testers, who have the link.
    Testers(App),
    Installed(App),
    /// Google Login's name and audience are set.
    Branding,
    /// Google Login knows the app by this SHA-1.
    Client(App, String),
    /// The payments profile is there.
    Payments,
    LicenceTesters,
    /// The privacy policy, as it is now, was read and is true.
    PolicyRead,
    /// The app's page in the store was filled in by hand.
    Listing(App),
    /// So are Google's questions about it.
    Questions(App),
    /// Enough testers have had it for long enough, where Google asks that.
    ClosedTest(App),
    /// It was sent to Google for everybody to have.
    Public(App),
    /// The developer uploads a game that sells nothing without a key.
    ByHand,
}

/// A client of the type Android to be made in Google Cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidClient {
    pub app: App,
    pub id: String,
    pub sha1: String,
    /// Whether the SHA-1 is of a key Google Play signs with, and not of the developer's own.
    pub of_play: bool,
}

/// What is remembered of a project on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Notes {
    on_play: bool,
    ticks: BTreeSet<String>,
    /// Where each app is in Play Console, by its id.
    pages: BTreeMap<String, String>,
    /// The SHA-1s of the keys Google Play signs each app with, by its id.
    prints: BTreeMap<String, Vec<String>>,
    /// What was last sent to each provider's store, as a hash, by the provider's name.
    sent: BTreeMap<String, String>,
}

impl Notes {
    fn read(text: &str) -> Notes {
        let mut notes = Notes::default();
        for line in text.lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            match words[..] {
                ["publish", "play"] => notes.on_play = true,
                ["tick", what] => drop(notes.ticks.insert(what.to_owned())),
                ["page", app, page] if page_of(page).as_deref() == Some(page) => {
                    notes.pages.insert(app.to_owned(), page.to_owned());
                }
                ["play-sha1", app, print] => {
                    let prints = notes.prints.entry(app.to_owned()).or_default();
                    prints.push(print.to_owned());
                }
                ["sent", name, what] => {
                    notes.sent.insert(name.to_owned(), what.to_owned());
                }
                _ => {}
            }
        }
        notes
    }

    fn text(&self) -> String {
        let mut lines = Vec::new();
        if self.on_play {
            lines.push("publish play".to_owned());
        }
        lines.extend(self.ticks.iter().map(|what| format!("tick {what}")));
        let pages = self.pages.iter();
        lines.extend(pages.map(|(app, page)| format!("page {app} {page}")));
        for (app, prints) in &self.prints {
            lines.extend(prints.iter().map(|one| format!("play-sha1 {app} {one}")));
        }
        let sent = self.sent.iter();
        lines.extend(sent.map(|(name, what)| format!("sent {name} {what}")));
        lines.join("\n") + "\n"
    }
}

/// The part of an address in Play Console that every page of one app begins with.
fn page_of(address: &str) -> Option<String> {
    let is_number = |text: &&str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let address = address.trim();
    let rest = address
        .strip_prefix("https://")
        .unwrap_or(address)
        .strip_prefix("play.google.com/console/")?;
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<_> = rest.split('/').collect();
    let (user, parts) = match parts[..] {
        ["u", user, ref rest @ ..] if is_number(&user) => (user, rest),
        _ => ("0", &parts[..]),
    };
    match parts {
        ["developers", developer, "app", app, ..] if is_number(developer) && is_number(app) => {
            Some(format!(
                "https://play.google.com/console/u/{user}/developers/{developer}/app/{app}"
            ))
        }
        _ => None,
    }
}

/// Reads a SHA-1 as Play Console shows it, with what it is called before it or not. Why it is
/// not one, if it is not.
fn sha1_of(text: &str, ours: Option<&project::Fingerprints>) -> Result<String, String> {
    const WANTED: &str = "Copy the SHA-1 under App signing key, Classical key";
    let digits = |text: &str| -> String {
        let all = text.chars().filter(|c| !c.is_whitespace() && *c != ':');
        all.collect::<String>().to_ascii_uppercase()
    };
    // What it is called ends in a digit too, so it goes first.
    let text = text.trim().to_ascii_uppercase();
    let names = ["SHA-256", "SHA256", "SHA-1", "SHA1"];
    let name = names.iter().find_map(|name| text.strip_prefix(name));
    let name = name.map(|rest| rest.trim_start_matches(" CERTIFICATE FINGERPRINT"));
    let print = digits(name.unwrap_or(&text));
    let is_hex = !print.is_empty() && print.bytes().all(|b| b.is_ascii_hexdigit());
    let is = |ours: &str| digits(ours) == print;
    match print.len() {
        40 if is_hex && ours.is_some_and(|ours| is(&ours.sha1)) => Err(format!(
            "That is the SHA-1 of your own key, which Play Console calls the upload key, and \
             which has its client already. {WANTED}."
        )),
        40 if is_hex => {
            let pairs = print.as_bytes().chunks(2);
            let pairs: Vec<_> = pairs.map(String::from_utf8_lossy).collect();
            Ok(pairs.join(":"))
        }
        64 if is_hex && ours.is_some_and(|ours| is(&ours.sha256)) => Err(format!(
            "That is the SHA-256 of your own key, which Play Console calls the upload key. \
             {WANTED}."
        )),
        64 if is_hex => Err(format!(
            "That is a SHA-256, and Google Login wants the SHA-1. {WANTED}: it is the shorter \
             one."
        )),
        _ => Err(format!(
            "That is not a SHA-1, which is 20 pairs of letters and digits, as `AB:CD:...`. \
             {WANTED}."
        )),
    }
}

pub(super) fn part(all: &[bool]) -> Stands {
    match all.iter().filter(|done| **done).count() {
        done if done == all.len() => Stands::Done(String::new()),
        0 => Stands::ToDo,
        done => Stands::Part(done, all.len()),
    }
}

impl Wizard {
    /// Whether the game is made for Android at all, and so has the step.
    pub fn is_on_android(&self) -> bool {
        self.android() != (false, false)
    }

    /// The apps made, each with its id once it has one.
    pub fn apps(&self) -> Vec<(App, Option<String>)> {
        let (alone, client) = self.android();
        let android = &self.project.android;
        let all = [
            (alone, App::Alone, &android.standalone_id),
            (client, App::Client, &android.client_id),
        ];
        let made = all.into_iter().filter(|(made, ..)| *made);
        made.map(|(_, app, id)| (app, id.clone())).collect()
    }

    pub fn app_id(&self, app: App) -> Option<String> {
        let id = match app {
            App::Alone => &self.project.android.standalone_id,
            App::Client => &self.project.android.client_id,
        };
        id.clone()
    }

    /// Whether the apps sell through the store of the device, which takes no others.
    pub fn sells_through_play(&self) -> bool {
        self.providers_on_android().next().is_some()
    }

    /// The providers that are set up in the Android step: those that are the store of the
    /// device, if anything is sold through them.
    pub(super) fn providers_on_android(&self) -> impl Iterator<Item = &Paid> {
        let through = self.project.purchases.through().iter();
        through.filter(|paid| {
            let name = paid.provider().name();
            self.is_set_up_on_android(name) && self.sells() && !self.uses_of(name).is_empty()
        })
    }

    /// Whether a provider is set up in the Android step and not in Purchases.
    pub(super) fn is_set_up_on_android(&self, name: &str) -> bool {
        self.is_on_android() && self.paid(name).is_some_and(Paid::sells_by_device)
    }

    /// Whether the game is to be in Google Play, as it has to be to sell there.
    pub fn publishes_on_play(&self) -> bool {
        self.phone.notes.on_play || self.sells_through_play()
    }

    pub fn set_publishes_on_play(&mut self, on: bool) {
        self.change_notes(|notes| notes.on_play = on);
        self.recall_store_keys();
    }

    /// Whether Google Login is set up in the Android step and not in the Game step.
    pub fn is_google_login_on_android(&self) -> bool {
        self.project.logins.google && self.is_on_android()
    }

    /// The stages of the Android step, in the order they can be done in: those of a build come
    /// before those of what it makes.
    pub fn android_stages(&self) -> Vec<Stage> {
        if !self.is_on_android() {
            return Vec::new();
        }
        let (on_play, login) = (self.publishes_on_play(), self.project.logins.google);
        let sells = self.providers_on_android().map(|paid| paid.provider());
        let sells: Vec<_> = sells.collect();
        let mut stages = vec![Stage::App];
        stages.extend(on_play.then_some(Stage::PlayApp));
        stages.extend(login.then_some(Stage::GoogleClients));
        stages.extend((!sells.is_empty()).then_some(Stage::Payout));
        for one in &sells {
            stages.extend(one.store().map(|_| Stage::StoreKey(one.name())));
            stages.push(Stage::Provider(one.name()));
        }
        let has_key = stages.contains(&Stage::StoreKey(PLAY));
        stages.extend((on_play && !has_key).then_some(Stage::StoreKey(PLAY)));
        stages.extend(on_play.then_some(Stage::PlayTest));
        stages.extend(login.then_some(Stage::AndroidClients));
        let sends = sells.iter().filter(|one| one.store().is_some());
        stages.extend(sends.map(|one| Stage::Products(one.name())));
        if on_play {
            stages.extend([Stage::Policy, Stage::StorePage, Stage::GoPublic]);
        }
        stages.extend(self.updates_public().then_some(Stage::PublicUpdate));
        stages
    }

    /// How a stage that is the Android step's alone stands.
    pub(super) fn android_stands(&self, stage: Stage) -> Stands {
        let apps: Vec<_> = self.apps().into_iter().map(|(app, _)| app).collect();
        let ticked = |tick: Tick| self.is_ticked(&tick);
        match stage {
            Stage::App => self.app_stands(),
            Stage::PlayApp => part(
                &apps
                    .iter()
                    .map(|app| ticked(Tick::Made(*app)))
                    .collect::<Vec<_>>(),
            ),
            Stage::PublicUpdate => self.public_stands(),
            Stage::Policy => self.policy_stands(),
            Stage::StorePage => self.page_stands(),
            Stage::PlayTest => {
                if let Some(fault) = self.upload_fault() {
                    return Stands::Wrong(fault.clone());
                }
                let waits = |app: &App| !self.tried(*app)[0] && !self.is_built(*app);
                let mut left = apps
                    .iter()
                    .filter(|app| self.tried(**app).contains(&false))
                    .peekable();
                if left.peek().is_some() && left.all(waits) {
                    return Stands::Later(AFTER_BUILD);
                }
                part(
                    &apps
                        .iter()
                        .flat_map(|app| self.tried(*app))
                        .collect::<Vec<_>>(),
                )
            }
            Stage::GoPublic => {
                let is_tried = |app: &App| self.tried(*app) == [true; 3];
                if !apps.iter().all(is_tried) {
                    return Stands::Later(AFTER_TRYING);
                }
                let of = |app: &App| {
                    [
                        Tick::Questions(*app),
                        Tick::ClosedTest(*app),
                        Tick::Public(*app),
                    ]
                    .map(ticked)
                };
                part(&apps.iter().flat_map(of).collect::<Vec<_>>())
            }
            Stage::GoogleClients => {
                let logins = &self.project.logins;
                if let Some(why) = self.google_id_problem() {
                    return Stands::Wrong(Fault::new("Not valid", why));
                }
                part(&[
                    ticked(Tick::Branding),
                    logins.google_client.is_some() && logins.google_secret.is_some(),
                    logins.google_web_client.is_some(),
                ])
            }
            Stage::AndroidClients => self.clients_stand(&apps),
            Stage::Payout => part(&[ticked(Tick::Payments), ticked(Tick::LicenceTesters)]),
            _ => Stands::ToDo,
        }
    }

    /// Whether an app was released to testers, has them, and was installed from there.
    fn tried(&self, app: App) -> [bool; 3] {
        [
            Tick::Released(app),
            Tick::Testers(app),
            Tick::Installed(app),
        ]
        .map(|tick| self.is_ticked(&tick))
    }

    fn app_stands(&self) -> Stands {
        let android = &self.project.android;
        match project::check_android(android, &self.project.outputs) {
            Err(wrong) if wrong.missing => return Stands::ToDo,
            Err(wrong) => {
                return Stands::Wrong(Fault::new("Not valid", capitalise(&wrong.message)));
            }
            Ok(()) => {}
        }
        match self.signing_key() {
            Err(why) => Stands::Wrong(Fault::new("Signing key missing", capitalise(why))),
            Ok(None) if self.is_ticked(&Tick::Ids) => Stands::Later(AFTER_BUILD),
            Ok(None) => Stands::ToDo,
            Ok(Some(_)) => part(&[true, self.is_ticked(&Tick::Backup)]),
        }
    }

    fn clients_stand(&self, apps: &[App]) -> Stands {
        if !matches!(self.signing_key(), Ok(Some(_))) {
            return Stands::Later(AFTER_BUILD);
        }
        let clients = self.android_clients();
        let is_made =
            |one: &AndroidClient| self.is_ticked(&Tick::Client(one.app, one.sha1.clone()));
        let mut all: Vec<_> = clients.iter().map(is_made).collect();
        let to_come = apps
            .iter()
            .filter(|app| self.publishes_on_play() && self.play_prints(**app).is_empty());
        let to_come: Vec<_> = to_come.collect();
        // Google Play tells its key's only once it has a bundle.
        let waits = |app: &&App| !self.is_ticked(&Tick::Released(**app));
        if !to_come.is_empty() && !all.contains(&false) && to_come.iter().all(waits) {
            return Stands::Later(AFTER_RELEASE);
        }
        all.extend(to_come.iter().map(|_| false));
        part(&all)
    }

    /// Whether any of the apps is still to have its first bundle in Google Play, which has no
    /// products for it until then.
    pub(super) fn waits_for_a_release(&self) -> bool {
        let mut apps = self.apps().into_iter();
        apps.any(|(app, _)| !self.is_ticked(&Tick::Released(app)))
    }

    /// The clients of the type Android that Google Login needs, as far as they are known.
    pub fn android_clients(&self) -> Vec<AndroidClient> {
        let Ok(Some(ours)) = self.signing_key() else {
            return Vec::new();
        };
        let mut clients = Vec::new();
        for (app, id) in self.apps() {
            let Some(id) = id else {
                continue;
            };
            let play: &[String] = match self.publishes_on_play() {
                true => self.play_prints(app),
                false => &[],
            };
            let all =
                std::iter::once((&ours.sha1, false)).chain(play.iter().map(|one| (one, true)));
            clients.extend(all.map(|(sha1, of_play)| AndroidClient {
                app,
                id: id.clone(),
                sha1: sha1.clone(),
                of_play,
            }));
        }
        clients
    }

    /// The SHA-1s of the keys that Google Play signs an app with, as the developer gave them.
    pub fn play_prints(&self, app: App) -> &[String] {
        let id = self.app_id(app).unwrap_or_default();
        let prints = self.phone.notes.prints.get(&id);
        prints.map(Vec::as_slice).unwrap_or_default()
    }

    /// Takes a SHA-1 from Play Console, and says which was wanted where it is another thing.
    pub fn add_play_print(&mut self, app: App, text: &str) -> Result<(), String> {
        let ours = self.signing_key().as_ref().ok().and_then(Option::as_ref);
        let print = match sha1_of(text, ours) {
            Ok(print) => print,
            Err(why) => return self.refuse(why),
        };
        let Some(id) = self.app_id(app) else {
            return self.refuse("Give the app's id first.".to_owned());
        };
        self.notice = None;
        self.change_notes(|notes| {
            let prints = notes.prints.entry(id).or_default();
            if !prints.contains(&print) {
                prints.push(print);
            }
        });
        Ok(())
    }

    pub fn remove_play_print(&mut self, app: App, print: &str) {
        let id = self.app_id(app).unwrap_or_default();
        self.change_notes(|notes| {
            if let Some(prints) = notes.prints.get_mut(&id) {
                prints.retain(|one| one != print);
            }
        });
    }

    /// The name a tick is remembered by: with what it is of, so that it is there no more once
    /// that is another. `None` while there is nothing to tick.
    fn tick_name(&self, tick: &Tick) -> Option<String> {
        let of = |what: &str, app: App| Some(format!("{what}:{}", self.app_id(app)?));
        match tick {
            Tick::Ids => Some(format!("ids:{}", self.apps_made()?.replace(", ", ":"))),
            Tick::Backup => match self.signing_key() {
                Ok(Some(key)) => Some(format!("backup:{}", key.sha256)),
                _ => None,
            },
            Tick::Made(app) => of("made", *app),
            Tick::Released(app) => of("released", *app),
            Tick::Testers(app) => of("testers", *app),
            Tick::Installed(app) => of("installed", *app),
            Tick::Client(app, sha1) => Some(format!("{}:{sha1}", of("client", *app)?)),
            Tick::Branding => Some("branding".to_owned()),
            Tick::Payments => Some("payments".to_owned()),
            Tick::LicenceTesters => Some("licence-testers".to_owned()),
            Tick::PolicyRead => Some(format!("policy-read:{}", self.policy_sum()?)),
            Tick::Listing(app) => of("listing", *app),
            Tick::Questions(app) => of("questions", *app),
            Tick::ClosedTest(app) => of("closed-test", *app),
            Tick::Public(app) => of("public", *app),
            Tick::ByHand => Some("by-hand".to_owned()),
        }
    }

    pub fn is_ticked(&self, tick: &Tick) -> bool {
        // An app whose page was given is there.
        let is_there = matches!(tick, Tick::Made(app) if self.console_page(*app).is_some());
        let name = self.tick_name(tick);
        is_there || name.is_some_and(|name| self.phone.notes.ticks.contains(&name))
    }

    /// Takes the developer's word that something is done, or that it is not.
    pub fn set_ticked(&mut self, tick: &Tick, on: bool) {
        let Some(name) = self.tick_name(tick) else {
            return;
        };
        self.change_notes(|notes| {
            match on {
                true => notes.ticks.insert(name),
                false => notes.ticks.remove(&name),
            };
        });
        // Google Play took that number, and takes each once.
        if matches!(tick, Tick::Released(app) if on && self.is_built(*app)) {
            self.raise_build_number(self.project.android.build);
        }
    }

    /// Ticks by itself that an app was released to its testers.
    pub(super) fn remember_released(&mut self, app: App) {
        if let Some(name) = self.tick_name(&Tick::Released(app)) {
            self.change_notes(|notes| {
                notes.ticks.insert(name);
            });
        }
    }

    /// Gives the next build a number of its own once an app is in Google Play, as each upload
    /// needs a higher one.
    pub(super) fn number_next_build(&mut self) {
        let apps = self.apps();
        let mut apps = apps.iter();
        if apps.any(|(app, _)| self.is_ticked(&Tick::Released(*app))) {
            self.raise_build_number(self.project.android.build);
        }
    }

    /// Has the next build have a higher number than this one, which is used.
    pub(super) fn raise_build_number(&mut self, used: u32) {
        if self.project.android.build <= used {
            self.keep_build_number(used.saturating_add(1));
        }
    }

    /// Takes the number of the next build, and saves it if nothing else is to be saved.
    pub(super) fn keep_build_number(&mut self, number: u32) {
        let was_saved = !self.changed && self.saved.is_some();
        self.set_build_number(number);
        if was_saved {
            let notice = self.notice.take();
            // One that cannot be written says so.
            if self.save().is_ok() {
                self.notice = notice;
            }
        }
    }

    /// Makes up an id for each app that has none, from the game's name, for the developer to
    /// change.
    pub(super) fn suggest_app_ids(&mut self) {
        let name = self.project.name.to_ascii_lowercase();
        let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        if !name.starts_with(|first: char| first.is_ascii_alphabetic()) {
            return;
        }
        let (alone, client) = self.android();
        let android = &self.project.android;
        let of = |made: bool, id: &Option<String>, end: &str| match id {
            Some(id) => id.clone(),
            None if made => format!("com.{name}.{end}"),
            None => String::new(),
        };
        let ids = [
            of(alone, &android.standalone_id, "game"),
            of(client, &android.client_id, "online"),
        ];
        let before = self.project.android.clone();
        let changed = self.changed;
        self.set_app_ids(&ids[0], &ids[1]);
        // A name that is a word of Java's makes no id.
        let checked = project::check_android(&self.project.android, &self.project.outputs);
        if checked.is_err_and(|wrong| {
            before.build == self.project.android.build && wrong.table == "android"
        }) {
            self.project.android = before;
            self.changed = changed;
        }
    }

    /// What a stage that asked a service was asked with, as it is remembered: nothing of a key
    /// but whose it is.
    fn checked_name(&self, stage: Stage) -> Option<String> {
        let (what, name, account) = match stage {
            Stage::StoreKey(name) => ("store-key", name, self.store_account(name)?),
            Stage::Provider(name) => {
                let paid = self.paid(name)?;
                ("server-key", name, paid.provider().account(&paid.settings)?)
            }
            _ => return None,
        };
        let apps = self.sent_to(name);
        let of = Hash::of(format!("{account} {apps}").as_bytes()).to_string();
        Some(format!("{what}:{name}:{}", &of[..16]))
    }

    pub(super) fn was_checked(&self, stage: Stage) -> bool {
        let name = self.checked_name(stage);
        name.is_some_and(|name| self.phone.notes.ticks.contains(&name))
    }

    pub(super) fn remember_checked(&mut self, stage: Stage, is_known: bool) {
        let Some(name) = self.checked_name(stage) else {
            return;
        };
        self.change_notes(|notes| {
            match is_known {
                true => notes.ticks.insert(name),
                false => notes.ticks.remove(&name),
            };
        });
    }

    fn sent_to(&self, name: &str) -> String {
        self.apps_of(name).unwrap_or_default()
    }

    fn sent_hash(&self, name: &str, sales: &Sales) -> String {
        let what = format!("{} {sales:?}", self.sent_to(name));
        Hash::of(what.as_bytes()).to_string()[..16].to_owned()
    }

    /// Whether what was last sent to a provider's store is what is sold now; `None` if nothing
    /// was.
    pub(super) fn was_sent(&self, name: &str) -> Option<bool> {
        let sent = self.phone.notes.sent.get(name)?;
        Some(*sent == self.sent_hash(name, &self.project.purchases.sales))
    }

    pub(super) fn remember_sent(&mut self, name: &str, sales: &Sales, said: Result<&Sent, &Fault>) {
        if said.is_ok_and(|sent| sent.refused.is_empty()) {
            let hash = self.sent_hash(name, sales);
            self.change_notes(|notes| drop(notes.sent.insert(name.to_owned(), hash)));
        }
    }

    /// Whether a bundle of an app was built, where the outputs go now.
    pub fn is_built(&self, app: App) -> bool {
        self.phone.built[app as usize]
    }

    /// The file to upload for an app.
    pub fn bundle(&self, app: App) -> PathBuf {
        let all = outputs::bundles(&self.project, &self.out_folder());
        all[app as usize].clone()
    }

    /// Looks for the bundles again: after a build, and as the step is shown.
    pub(super) fn look_at_bundles(&mut self) {
        self.phone.built = [App::Alone, App::Client].map(|app| self.bundle(app).is_file());
    }

    /// Where an app is in Play Console, if the developer has said.
    pub fn console_page(&self, app: App) -> Option<&str> {
        let id = self.app_id(app)?;
        self.phone.notes.pages.get(&id).map(String::as_str)
    }

    /// Takes the address of any page of an app in Play Console; empty to forget it. Why it
    /// will not do, if it will not.
    pub fn set_console_page(&mut self, app: App, address: &str) -> Result<(), &'static str> {
        let id = self.app_id(app).ok_or("Give the app's id first.")?;
        if address.trim().is_empty() {
            self.change_notes(|notes| drop(notes.pages.remove(&id)));
            return Ok(());
        }
        let page = page_of(address).ok_or(
            "That is not the URL of an app. Open your app in Play Console, and copy the whole URL \
             from your browser: it has /developers/ and /app/ in it, each with a long number after it.",
        )?;
        let mut others = self.phone.notes.pages.iter();
        if others.any(|(other, theirs)| *other != id && *theirs == page) {
            return Err("That is the URL of your other app. Open this one and copy its own.");
        }
        self.change_notes(|notes| drop(notes.pages.insert(id, page)));
        Ok(())
    }

    /// An address of Google's as it is for the developer's own app, or project: as they stand
    /// Google's links name none, and ask which.
    pub fn own_page(&self, address: &str, app: Option<App>) -> String {
        const CONSOLE: &str = "https://play.google.com/console/developers";
        if address.starts_with("https://console.cloud.google.com/") {
            return match self.cloud_project() {
                Some(project) => format!("{address}?project={project}"),
                None => address.to_owned(),
            };
        }
        let apps = [app, Some(App::Alone), Some(App::Client)];
        let mut pages = apps
            .into_iter()
            .flatten()
            .filter_map(|one| self.console_page(one));
        // Google gives some of its links without the developers.
        let rest = address
            .strip_prefix(CONSOLE)
            .or_else(|| address.strip_prefix("https://play.google.com/console"));
        let (Some(page), Some(rest)) = (pages.next(), rest) else {
            return address.to_owned();
        };
        let account = page.split("/app/").next().unwrap_or(page);
        match rest.strip_prefix("/app/") {
            // A page of one app is not that of the other.
            Some(_) if app.is_some_and(|app| self.console_page(app).is_none()) => {
                address.to_owned()
            }
            Some(of_app) => format!("{page}/{of_app}"),
            None if rest.is_empty() => format!("{account}/app-list"),
            None => format!("{account}{rest}"),
        }
    }

    /// The developer's project in Google Cloud, which the name of an account in it ends in.
    fn cloud_project(&self) -> Option<String> {
        let through = self.project.purchases.through().iter();
        let mut accounts = through.filter_map(|paid| {
            let store = self.store_account(paid.provider().name());
            store.or_else(|| paid.provider().account(&paid.settings))
        });
        let account = accounts.next().or_else(|| self.store_account(PLAY))?;
        let project = account.split_once('@')?.1;
        let project = project.strip_suffix(".iam.gserviceaccount.com")?;
        let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        project.bytes().all(is_id).then(|| project.to_owned())
    }

    /// What is left to do for Android, in a line or two.
    pub fn android_left(&self) -> String {
        let stages = self.android_stages().into_iter();
        let all: Vec<_> = stages
            .map(|stage| (self.stage_title(stage), self.stands(stage)))
            .collect();
        let few = |names: &[&str]| match names.len() {
            0..=2 => names.join(", "),
            many => format!("{many} more stages"),
        };
        let of = |wanted: &dyn Fn(&Stands) -> bool| {
            let names = all.iter().filter(|(_, stands)| wanted(stands));
            let names: Vec<_> = names.map(|(name, _)| name.as_str()).collect();
            few(&names)
        };
        let later = |when: &'static str| (when, of(&|stands| *stands == Stands::Later(when)));
        let is_now = |stands: &Stands| {
            !matches!(
                stands,
                Stands::Done(_) | Stands::Later(_) | Stands::Warned(_)
            )
        };
        let mut next = all.iter().filter(|(_, stands)| is_now(stands));
        let first = next
            .next()
            .map(|(name, _)| name.as_str())
            .unwrap_or_default();
        let then: Vec<_> = next.map(|(name, _)| name.as_str()).collect();
        let warned = of(&|stands| matches!(stands, Stands::Warned(_)));
        let mut says = Vec::new();
        let waits = all
            .iter()
            .any(|(_, stands)| *stands == Stands::Later(AFTER_BUILD));
        let builds_next = first.is_empty() && waits;
        if builds_next {
            says.push("Now build the game, in the last step, and come back.".to_owned());
        }
        for (when, names) in [
            ("Next", first.to_owned()),
            ("Then", few(&then)),
            ("To look at again", warned),
            later(AFTER_BUILD),
            later(AFTER_RELEASE),
            later(AFTER_TRYING),
        ] {
            if !names.is_empty() && !(builds_next && when == AFTER_BUILD) {
                says.push(format!("{when}: {names}."));
            }
        }
        match says.is_empty() {
            true => "Everything here is done.".to_owned(),
            false => says.join(" "),
        }
    }

    /// What of Google Login's ids will not do, in the developer's words.
    pub(super) fn google_id_problem(&self) -> Option<String> {
        let logins = &self.project.logins;
        for (id, name) in [
            (&logins.google_client, "The Google client id"),
            (&logins.google_secret, "The Google client secret"),
            (&logins.google_web_client, "The Google web client id"),
        ] {
            if id.as_deref().is_some_and(|id| !project::is_one_word(id)) {
                return Some(format!(
                    "{name} must be one word, as Google Cloud shows it."
                ));
            }
        }
        None
    }

    /// What of Google Login's ids looks as if it was pasted in the wrong box. It stops
    /// nothing.
    pub fn google_ids_mixed_up(&self) -> Option<&'static str> {
        let logins = &self.project.logins;
        let begins =
            |id: &Option<String>| id.as_deref().is_some_and(|id| id.starts_with("GOCSPX-"));
        let ends = |id: &Option<String>| {
            id.as_deref()
                .is_some_and(|id| id.ends_with(".apps.googleusercontent.com"))
        };
        if begins(&logins.google_client) || begins(&logins.google_web_client) {
            return Some(
                "A client secret is where a client id belongs: a client id ends in \
                 `.apps.googleusercontent.com`.",
            );
        }
        if ends(&logins.google_secret) {
            return Some("A client id is where the client secret belongs.");
        }
        if logins.google_client.is_some() && logins.google_client == logins.google_web_client {
            return Some(
                "Both ids are the same: the web client is another client, of the type Web \
                 application.",
            );
        }
        None
    }

    /// What stops the Android step, and the stage it is of.
    pub(super) fn android_fault(&self) -> Option<(Option<Stage>, String)> {
        let (android, outputs) = (&self.project.android, &self.project.outputs);
        if let Err(wrong) = project::check_android(android, outputs) {
            return Some((Some(Stage::App), capitalise(&wrong.message)));
        }
        if let Err(why) = self.signing_key() {
            return Some((Some(Stage::App), capitalise(why)));
        }
        if let Some(why) = self.login_problem().filter(|_| self.project.logins.google) {
            return Some((Some(Stage::GoogleClients), why));
        }
        self.providers_fault(true)
    }

    fn change_notes(&mut self, change: impl FnOnce(&mut Notes)) {
        let before = self.phone.notes.clone();
        change(&mut self.phone.notes);
        if self.phone.notes != before {
            self.keep_notes();
        }
    }

    /// The file the notes are in, once the project has a file: named for the game's id, which
    /// stays when its folder is moved, or else for where it is.
    fn notes_file(&self) -> Option<PathBuf> {
        let folder = self.assets.services.as_ref()?.notes.as_ref()?;
        let path = absolute(self.saved.as_ref()?);
        let name = match self.project.game_id {
            0 => Hash::of(path.to_string_lossy().as_bytes()).to_string()[..16].to_owned(),
            id => id.to_string(),
        };
        Some(folder.join(format!("{name}.txt")))
    }

    pub(super) fn keep_notes(&mut self) {
        let Some(file) = self.notes_file() else {
            return;
        };
        if self.phone.notes == Notes::default() && !file.exists() {
            return;
        }
        let folder = file.parent().unwrap_or(Path::new(""));
        let written = std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&file, self.phone.notes.text()));
        if let Err(why) = written {
            self.notice = Some(Notice::Refused(format!(
                "What is ticked is not remembered: {} cannot be written: {why}.",
                file.display()
            )));
        }
    }

    pub(super) fn recall_notes(&mut self) {
        let text = self
            .notes_file()
            .and_then(|file| std::fs::read_to_string(file).ok());
        self.phone.notes = text.map(|text| Notes::read(&text)).unwrap_or_default();
    }

    /// Where the ticks and addresses are remembered, in words.
    pub fn notes_place(&self) -> String {
        let services = self.assets.services.as_ref();
        match services.and_then(|services| services.notes.as_ref()) {
            Some(folder) => format!("in {}", folder.display()),
            None => "until this window closes".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_apps_page_is_known_by_any_address_of_it() {
        let page = "https://play.google.com/console/u/0/developers/123/app/456";
        for address in [
            page,
            "https://play.google.com/console/developers/123/app/456",
            " https://play.google.com/console/u/0/developers/123/app/456/tracks/internal-testing?tab=testers ",
            "play.google.com/console/u/0/developers/123/app/456/app-dashboard#top",
        ] {
            assert_eq!(page_of(address).as_deref(), Some(page), "{address}");
        }
        let second = page.replace("/u/0/", "/u/1/");
        assert_eq!(page_of(&second), Some(second));
        for address in [
            "",
            "https://play.google.com/console/u/0/developers/123/app-list",
            "https://play.google.com/store/apps/details?id=com.studio.mygame",
            "https://example.com/console/u/0/developers/123/app/456",
            "https://play.google.com/console/u/0/developers/x/app/456",
        ] {
            assert_eq!(page_of(address), None, "{address}");
        }
    }

    #[test]
    fn only_the_right_fingerprint_is_taken_and_others_are_named() {
        let of = |pair: &str, pairs| vec![pair; pairs].join(":");
        let ours = project::Fingerprints {
            sha1: of("AA", 20),
            sha256: of("BB", 32),
        };
        let take = |text: &str| sha1_of(text, Some(&ours));
        let right = of("C1", 20);
        for text in [
            right.clone(),
            right.to_lowercase(),
            right.replace(':', ""),
            format!("SHA-1: {right}"),
            format!("SHA-1 certificate fingerprint:\n{right} "),
        ] {
            assert_eq!(take(&text).as_ref(), Ok(&right), "{text}");
        }
        for (text, told) in [
            (of("AA", 20), "upload key"),
            (of("BB", 32), "upload key"),
            (of("CC", 32), "a SHA-256"),
            (format!("SHA-256: {}", of("CC", 32)), "a SHA-256"),
            (of("CC", 16), "not a SHA-1"),
            (of("XY", 20), "not a SHA-1"),
            (String::new(), "not a SHA-1"),
        ] {
            let why = take(&text).unwrap_err();
            assert!(why.contains(told) && why.contains("Classical key"), "{why}");
        }
    }

    #[test]
    fn notes_are_read_as_they_were_written() {
        let mut notes = Notes {
            on_play: true,
            ..Notes::default()
        };
        notes.ticks.insert("made:a.b".to_owned());
        let page = "https://play.google.com/console/u/0/developers/1/app/2";
        notes.pages.insert("a.b".to_owned(), page.to_owned());
        notes
            .sent
            .insert("google-play".to_owned(), "ab12".to_owned());
        let prints = vec!["AA:BB".to_owned(), "CC:DD".to_owned()];
        notes.prints.insert("a.b".to_owned(), prints);
        assert_eq!(Notes::read(&notes.text()), notes);
        // What is no note is passed over, and no address but the console's is opened.
        let odd = "odd\n\npage a.b https://example.com/\ntick\n";
        assert_eq!(Notes::read(odd), Notes::default());
    }
}
