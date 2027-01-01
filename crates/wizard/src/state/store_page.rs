//! What Google Play shows of a game and asks of it: its page, with its pictures, and its
//! privacy policy. The texts are in the project file, and the rest are files beside it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use placewright_download::Fetching;
use placewright_pack::Hash;
use placewright_packager::outputs::Runtimes;
use placewright_packager::project::{shortened, StorePage};
use placewright_packager::store_page::answers::{self, Answer, Of};
use placewright_packager::store_page::pictures::{self, Kind as Picture};
use placewright_packager::store_page::{self as made, policy, Uses};
use placewright_payments::google_play::upload::page::{self, How, Sent};
use placewright_payments::google_play::upload::{Kind, Refused};
use placewright_payments::hosts::Job;
use placewright_payments::{Method, Request};

use super::play::AFTER_BUILD;
use super::setup::Said;
use super::upload::fault_of;
use super::{App, Stage, Stands, Tick, Wizard};

/// What the files and the project come to, as they were last looked at.
#[derive(Debug)]
pub struct Looked {
    of: Key,
    pub uses: Uses,
    /// How the policy's file stands to what the game does.
    pub policy: policy::Stands,
    /// What a store would not take of the page, or still needs, each as a sentence.
    pub wrongs: Vec<String>,
    pub icon: Option<PathBuf>,
    pub banner: Option<PathBuf>,
    pub screenshots: Vec<PathBuf>,
    /// Whether the pictures are all there, as Google takes them.
    pictures_done: bool,
    /// The sum of the policy as it is.
    policy_sum: Option<String>,
    /// The apps that were sent a page, and whether it was this one.
    sent: BTreeMap<App, bool>,
}

/// What [`Looked`] is made from, as far as it is cheap to compare.
#[derive(Debug, PartialEq)]
struct Key {
    uses: Uses,
    page: StorePage,
    apps: Vec<(App, Option<String>)>,
    files: Vec<(PathBuf, u64, Option<SystemTime>)>,
}

/// What came of what was asked for, beside the project.
#[derive(Default)]
pub(super) struct Shelf {
    looked: RefCell<Option<Arc<Looked>>>,
    /// Why some of the pictures were not made.
    not_made: Vec<String>,
    sent: BTreeMap<App, Result<Sent, Refused>>,
    /// What the developer allowed the last time it was sent to an app.
    how: BTreeMap<App, How>,
    /// What was found at an address of the policy.
    found: Option<(String, Result<(), String>)>,
}

/// One thing said, as it comes.
pub(super) enum OfPage {
    Made(Vec<String>),
    Sent(App, Result<Sent, Refused>),
    Found(String, Result<(), String>),
}

/// The files that the page and the policy are, with what tells that one was changed.
fn files(folder: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let of = |folder: &Path| {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries
            .filter_map(|entry| {
                let about = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
                Some((entry.path(), about.len(), about.modified().ok()))
            })
            .collect::<Vec<_>>()
    };
    let mut all = of(folder);
    all.extend(of(&folder.join(policy::FOLDER)));
    all.sort();
    all
}

/// The words of a web page that its reader sees, by which two are compared: a web host may put
/// comments and scripts of its own in a page, and lay it out anew.
fn words_of(page: &str) -> String {
    // ASCII letters alone change, so the places in both are the same.
    let lower = page.to_ascii_lowercase();
    let (mut words, mut from) = (String::new(), 0);
    while let Some(at) = page[from..].find('<') {
        words.push_str(&page[from..from + at]);
        words.push(' ');
        from += at;
        let rest = &lower[from..];
        let end = match () {
            () if rest.starts_with("<!--") => "-->",
            () if rest.starts_with("<script") => "</script>",
            () if rest.starts_with("<style") => "</style>",
            () => ">",
        };
        from = rest
            .find(end)
            .map_or(page.len(), |at| from + at + end.len());
    }
    words.push_str(&page[from..]);
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Wizard {
    /// Where the pictures and the policy are, once the project has a file to be beside.
    pub fn store_folder(&self) -> Option<PathBuf> {
        self.saved.as_ref().map(|_| self.project.store_folder())
    }

    /// The project's pictures, its policy and what is still to be given, looked at again only
    /// after a change.
    pub fn store_page(&self) -> Arc<Looked> {
        let folder = self.store_folder();
        let of = Key {
            uses: Uses::of(&self.project, &self.reports),
            page: self.project.store_page.clone(),
            apps: self.apps(),
            files: folder.as_deref().map(files).unwrap_or_default(),
        };
        let last = self.shelf.looked.borrow().clone();
        if let Some(last) = last.filter(|last| last.of == of) {
            return last;
        }
        // A folder that is nowhere has nothing in it.
        let folder = folder.unwrap_or_else(|| PathBuf::from("\0"));
        let sent = of.apps.iter().filter_map(|(app, id)| {
            let id = id.as_deref()?;
            let known = made::sent(&folder, id);
            let is_known = known != page::Known::default();
            is_known.then(|| (*app, known.is_of(&made::page(&self.project, id))))
        });
        let text = std::fs::read(policy::path(&folder)).ok();
        let looked = Arc::new(Looked {
            uses: of.uses.clone(),
            policy: policy::stands(&folder, &of.uses),
            wrongs: made::wrongs(&self.project),
            icon: pictures::find(&folder, Picture::Icon),
            banner: pictures::find(&folder, Picture::Banner),
            screenshots: pictures::screenshots(&folder),
            pictures_done: pictures::wrongs(&folder).is_empty(),
            policy_sum: text.map(|text| Hash::of(&text).to_string()[..16].to_owned()),
            sent: sent.collect(),
            of,
        });
        *self.shelf.looked.borrow_mut() = Some(looked.clone());
        looked
    }

    /// Takes the texts as they are typed.
    pub fn set_store_page(&mut self, mut page: StorePage) {
        for text in [
            &mut page.title,
            &mut page.client_title,
            &mut page.short,
            &mut page.description,
            &mut page.developer,
            &mut page.contact,
            &mut page.website,
            &mut page.privacy_policy,
            &mut page.sends,
        ] {
            if text.as_ref().is_some_and(|text| text.trim().is_empty()) {
                *text = None;
            }
        }
        // The game's own name, or as much of it as a store takes, needs no second one.
        let own = shortened(&self.project.name);
        if page.title.as_deref().is_some_and(|title| title == own) {
            page.title = None;
        }
        // Nor does the client's, if it is the one it has anyway.
        let was = std::mem::replace(&mut self.project.store_page, page);
        if let Some(given) = self.project.store_page.client_title.take() {
            if given != self.project.client_title() {
                self.project.store_page.client_title = Some(given);
            }
        }
        self.changed |= was != self.project.store_page;
    }

    /// What an app is called in Google Play and under its icon.
    pub fn app_name(&self, app: App) -> String {
        match app {
            App::Alone => self.project.store_title().to_owned(),
            App::Client => self.project.client_title(),
        }
    }

    /// Names an app. The only one of a game has the game's name there.
    pub fn set_app_name(&mut self, app: App, name: String) {
        let mut page = self.project.store_page.clone();
        let is_own = self.android() == (true, true) || page.client_title.is_some();
        match app {
            App::Client if is_own => page.client_title = Some(name),
            _ => page.title = Some(name),
        }
        self.set_store_page(page);
    }

    fn needs_store_folder(&mut self) -> Result<PathBuf, String> {
        match self.store_folder() {
            Some(folder) => Ok(folder),
            None => self.refuse("Save the project first: these files go beside it.".to_owned()),
        }
    }

    /// Writes the privacy policy from what the game does, over one that is there. The page to
    /// open.
    pub fn write_policy(&mut self) -> Result<PathBuf, String> {
        let folder = self.needs_store_folder()?;
        let uses = self.store_page().uses.clone();
        match policy::write(&folder, &uses, policy::today()) {
            Ok(path) => {
                self.notice = None;
                Ok(path)
            }
            Err(why) => self.refuse(why),
        }
    }

    /// The file of the policy, if it is there.
    pub fn policy_file(&self) -> Option<PathBuf> {
        let path = policy::path(&self.store_folder()?);
        path.is_file().then_some(path)
    }

    /// The name that the policy as it is now is remembered by.
    pub(super) fn policy_sum(&self) -> Option<String> {
        self.store_page().policy_sum.clone()
    }

    /// Where the developer's own server shows the policy, if it has an address that a browser
    /// opens safely.
    pub fn policy_on_server(&self) -> Option<String> {
        let address = self.project.coordinator.as_deref()?;
        let is_ours = self.project.outputs.server && address.starts_with("https://");
        is_ours.then(|| format!("{}/privacy-policy", address.trim_end_matches('/')))
    }

    /// Asks whether the policy's address opens, and has the policy.
    pub fn check_policy_address(&mut self) -> Result<(), String> {
        let address = self.project.store_page.privacy_policy.clone();
        let address = address.unwrap_or_default().trim().to_owned();
        if !made::is_address(&address, true) {
            return self.refuse(
                "Give the whole address of the page, which begins with https://".to_owned(),
            );
        }
        let asks = self.asks()?;
        let ours = self.policy_file();
        let ours = ours.and_then(|path| std::fs::read_to_string(path).ok());
        self.shelf.found = None;
        let running = Fetching::on_a_thread("policy", move |_, say| {
            let request = Request {
                method: Method::Get,
                address: address.clone(),
                headers: Vec::new(),
                body: String::new(),
            };
            let found = match asks.ask(&request) {
                Err(why) => Err(format!(
                    "The page does not open, so Google could not read it either: {why}."
                )),
                Ok(reply) if reply.status != 200 => Err(format!(
                    "There is no page at this address: the answer is {}.",
                    reply.status
                )),
                Ok(reply) => match &ours {
                    Some(ours) if !words_of(&reply.body).contains(&words_of(ours)) => Err(
                        "A page opens, but it is not the policy as it is in the file here. Put the \
                         file there again, or look whether the address is the right one."
                            .to_owned(),
                    ),
                    _ => Ok(()),
                },
            };
            say(Said::OfPage(OfPage::Found(address.clone(), found)));
        });
        self.begin(Stage::Policy, "Opening the page".to_owned(), running);
        Ok(())
    }

    /// What was found at the policy's address, if that is the one that was asked.
    pub fn policy_found(&self) -> Option<&Result<(), String>> {
        let now = self.project.store_page.privacy_policy.as_deref()?.trim();
        let (address, found) = self.shelf.found.as_ref()?;
        (address == now).then_some(found)
    }

    /// Makes the pictures that are not there, the screenshots from the game itself.
    pub fn make_pictures(&mut self) -> Result<(), String> {
        if self.setting_up().is_some() {
            return self.refuse("Something is being done already.".to_owned());
        }
        self.needs_store_folder()?;
        self.shelf.not_made.clear();
        let project = self.project.clone();
        let runtimes = Runtimes {
            folder: self.runtimes.clone(),
        };
        let running = Fetching::on_a_thread("pictures", move |stop, say| {
            let doing = |what: &str| say(Said::At(what.to_owned()));
            let wrongs = made::make_pictures(&project, &runtimes, stop, &doing);
            say(Said::OfPage(OfPage::Made(wrongs)));
        });
        self.begin(Stage::StorePage, "Making the pictures".to_owned(), running);
        Ok(())
    }

    /// Why some of the pictures were not made, the last time.
    pub fn pictures_not_made(&self) -> &[String] {
        &self.shelf.not_made
    }

    fn change_pictures(
        &mut self,
        change: impl FnOnce(&Path, &Wizard) -> Result<Option<String>, String>,
    ) -> Result<(), String> {
        let folder = self.needs_store_folder()?;
        match change(&folder, self) {
            Ok(said) => {
                self.notice = None;
                self.shelf.not_made.clear();
                if let Some(said) = said {
                    self.done(said);
                }
                Ok(())
            }
            Err(why) => self.refuse(why),
        }
    }

    /// Takes the developer's own picture as the icon or the banner.
    pub fn give_picture(&mut self, kind: Picture, from: &Path) -> Result<(), String> {
        self.change_pictures(|folder, _| pictures::give(folder, kind, from))
    }

    /// Makes the icon or the banner anew, as of a game that has another name by now.
    pub fn make_picture(&mut self, kind: Picture) -> Result<(), String> {
        self.change_pictures(|folder, wizard| {
            let (title, own) = (wizard.project.store_title(), wizard.project.icon_path());
            match kind {
                Picture::Icon => pictures::make_icon(folder, own.as_deref(), title),
                Picture::Banner => {
                    let behind = pictures::best_behind(folder, title);
                    pictures::make_banner(folder, title, &behind)
                }
            }
            .map(|()| None)
        })
    }

    pub fn add_screenshot(&mut self, from: &Path) -> Result<(), String> {
        self.change_pictures(|folder, _| pictures::add_screenshot(folder, from).map(|()| None))
    }

    /// Takes a screenshot away, by its place among them.
    pub fn remove_screenshot(&mut self, at: usize) -> Result<(), String> {
        self.change_pictures(|folder, _| pictures::remove_screenshot(folder, at).map(|()| None))
    }

    /// Why the page cannot be sent now, as a sentence.
    pub fn cannot_send_page(&self) -> Option<String> {
        if !self.can_upload() {
            return Some("Give the key that uploads your game first.".to_owned());
        }
        if self.saved.is_none() {
            return Some("Save the project first.".to_owned());
        }
        let wrongs = self.store_page().wrongs.len();
        (wrongs > 0).then(|| "Give what is missing first.".to_owned())
    }

    /// Sends the page to each app in Google Play. What is there from elsewhere stays.
    pub fn send_page(&mut self) -> Result<(), String> {
        self.shelf.how.clear();
        let apps = self.apps().into_iter().map(|(app, _)| app);
        self.send_page_to(apps.collect())
    }

    /// Sends it to one app again, with what Google Play has of it from elsewhere replaced, or
    /// with Google's look at other changes begun anew: what only the developer may say.
    pub fn send_page_anyway(&mut self, app: App, how: How) -> Result<(), String> {
        let before = self.shelf.how.entry(app).or_default();
        before.replaces |= how.replaces;
        before.anew |= how.anew;
        self.send_page_to(vec![app])
    }

    fn send_page_to(&mut self, to: Vec<App>) -> Result<(), String> {
        let asks = self.asks()?;
        if let Some(why) = self.cannot_send_page() {
            return self.refuse(why);
        }
        let folder = self.needs_store_folder()?;
        let apps = self.apps().into_iter();
        let apps = apps
            .filter(|(app, _)| to.contains(app))
            .filter_map(|(app, id)| {
                let id = id?;
                let known = made::sent(&folder, &id);
                let how = self.shelf.how.get(&app).copied().unwrap_or_default();
                let page = made::page(&self.project, &id);
                Some((app, id, page, known, how))
            });
        let apps: Vec<_> = apps.collect();
        self.shelf.sent.retain(|app, _| !to.contains(app));
        let (key, _) = self.sends_with();
        let wait = self.asks_again();
        let running = Fetching::on_a_thread("page", move |stop, say| {
            let count = apps.len();
            for (at, (app, id, page, known, how)) in apps.iter().enumerate() {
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
                let sent = page::put(&key, id, page, known, *how, &job);
                let is_stopped = matches!(&sent, Err(refused) if refused.kind == Kind::Stopped);
                say(Said::OfPage(OfPage::Sent(*app, sent)));
                if is_stopped {
                    return;
                }
            }
        });
        self.begin(Stage::StorePage, "Sending the page".to_owned(), running);
        Ok(())
    }

    /// What came of sending the page to an app, the last time.
    pub fn page_sent(&self, app: App) -> Option<&Result<Sent, Refused>> {
        self.shelf.sent.get(&app)
    }

    pub(super) fn take_of_page(&mut self, said: OfPage) {
        match said {
            OfPage::Made(wrongs) => self.shelf.not_made = wrongs,
            OfPage::Found(address, found) => self.shelf.found = Some((address, found)),
            OfPage::Sent(app, sent) => {
                if let (Ok(sent), Some(folder), Some(id)) =
                    (&sent, self.store_folder(), self.app_id(app))
                {
                    if let Err(why) = made::keep_sent(&folder, &id, &sent.known) {
                        let _ = self.refuse::<()>(format!(
                            "The page is sent, but that is not remembered: {why}."
                        ));
                    }
                }
                self.shelf.sent.insert(app, sent);
            }
        }
    }

    /// What to answer where Google asks about an app, in its groups.
    pub fn google_answers(&self, app: App) -> [(&'static str, Vec<Answer>); 4] {
        let of = match app {
            App::Alone => Of::Alone,
            App::Client => Of::Online,
        };
        let looked = self.store_page();
        let uses = &looked.uses;
        let address = self.project.store_page.privacy_policy.as_deref();
        let address = address.map(str::trim);
        [
            ("The short questions", answers::short_ones(uses, of)),
            ("Data safety", answers::data_safety(uses, of, address)),
            ("Content rating", answers::content_rating(uses, of)),
            ("Target audience", answers::audience(uses, of)),
        ]
    }

    /// Whether the build is to come before this: nothing of it was begun, and the game is not
    /// built yet.
    fn comes_later(&self, is_begun: bool) -> bool {
        let is_built = |app: App| self.is_built(app) || self.is_ticked(&Tick::Released(app));
        !is_begun && !self.apps().iter().all(|(app, _)| is_built(*app))
    }

    pub(super) fn policy_stands(&self) -> Stands {
        let (looked, page) = (self.store_page(), &self.project.store_page);
        let is_there = looked.policy != policy::Stands::None;
        if looked.policy == policy::Stands::Old {
            return Stands::Behind;
        }
        if self.comes_later(is_there || page.privacy_policy.is_some()) {
            return Stands::Later(AFTER_BUILD);
        }
        let given = |text: &Option<String>| text.is_some();
        let is_mail = page.contact.as_deref().is_some_and(made::is_mail);
        let has_address = page.privacy_policy.as_deref();
        super::play::part(&[
            given(&page.developer) && is_mail && (!looked.uses.asks || given(&page.sends)),
            is_there,
            self.is_ticked(&Tick::PolicyRead),
            has_address.is_some_and(|text| made::is_address(text, true)),
        ])
    }

    pub(super) fn page_stands(&self) -> Stands {
        if let Some(fault) = fault_of(&self.shelf.sent) {
            return Stands::Wrong(fault.clone());
        }
        let (looked, page) = (self.store_page(), &self.project.store_page);
        let has_pictures = looked.icon.is_some() || !looked.screenshots.is_empty();
        if self.comes_later(has_pictures || page.short.is_some()) {
            return Stands::Later(AFTER_BUILD);
        }
        let apps = self.apps().into_iter().map(|(app, _)| app);
        let apps: Vec<_> = apps.collect();
        let is_there =
            |app: &App| self.is_ticked(&Tick::Listing(*app)) || looked.sent.get(app) == Some(&true);
        if apps.iter().all(is_there) {
            return Stands::Done(String::new());
        }
        let is_old = |app: &App| !is_there(app) && looked.sent.contains_key(app);
        if apps.iter().any(is_old) {
            return Stands::Behind;
        }
        let texts_done = page.short.is_some() && page.description.is_some();
        let mut parts = vec![texts_done, looked.pictures_done, looked.wrongs.is_empty()];
        parts.extend(apps.iter().map(is_there));
        super::play::part(&parts)
    }
}
