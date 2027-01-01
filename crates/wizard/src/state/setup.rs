//! Setting up the services purchases need, a stage at a time: whether each is done, asking
//! the service itself whether what was given is right, and putting the relay on its host.
//! Every request is made on a thread of its own.

use std::collections::BTreeMap;
use std::sync::Arc;

use placewright_download::{Fetching, NamedKey};
use placewright_packager::project::{Deployed, Paid, Standing};
use placewright_payments::google_play::catalog::{Prices, Sent, LANGUAGE};
use placewright_payments::hosts::Job;
use placewright_payments::{
    provider, Asks, Fault, Field, Host, Item, Provider, Sales, Settings, Store, Use,
};

use super::play::{Tick, AFTER_RELEASE};
use super::store_page::OfPage;
use super::upload::OfApp;
use super::{plural, Notice, Wizard};

/// Said where nothing on the list is for sale.
const NO_PRICES: &str = "Give what you sell its prices first.";

/// A service to set up, in the order they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// The apps' ids, the build number and the key that signs them.
    App,
    /// The apps in Play Console.
    PlayApp,
    /// Google Login's name, audience and clients that are not of an app.
    GoogleClients,
    /// How Google pays the developer, and who buys for nothing.
    Payout,
    /// One who takes the players' money, by its name.
    Provider(&'static str),
    /// Where names and prices are looked up.
    Catalog,
    /// Where the relay of the game played alone runs.
    Host,
    /// Putting the relay there.
    Relay,
    /// Putting what is sold in the store of a provider, by its name.
    Products(&'static str),
    /// The developer's own key to the store of a provider, by its name.
    StoreKey(&'static str),
    /// The first release in Google Play, to testers.
    PlayTest,
    /// Google Login's client for each app and each key that signs it.
    AndroidClients,
    /// The game's privacy policy, and where everybody can read it.
    Policy,
    /// The game's page in Google Play: its texts and its pictures.
    StorePage,
    /// What Google asks for before everybody may have the game.
    GoPublic,
    /// Updates for every player of a game that is public.
    PublicUpdate,
}

/// How a stage stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    ToDo,
    /// All of it is given, and the service was not asked yet whether it is right.
    Given,
    /// It was done, and what it was done with has changed since.
    Behind,
    /// What the service said, if it was asked.
    Done(String),
    Wrong(Fault),
    /// So many of its parts are done, of all.
    Part(usize, usize),
    /// There is nothing to do in it yet: when there is.
    Later(&'static str),
    /// It holds nothing up, and is to be looked at again.
    Warned(Fault),
}

impl Stands {
    fn of(fault: &Fault) -> Stands {
        match fault.warns {
            true => Stands::Warned(fault.clone()),
            false => Stands::Wrong(fault.clone()),
        }
    }
}

/// What a service said of what it was asked with.
pub(super) struct Checked {
    of: &'static str,
    told: Settings,
    said: Result<String, Fault>,
}

pub(super) enum Said {
    Doing(String, f32),
    /// The same of what cannot tell how much of it is done.
    At(String),
    Checked(Checked, Settings),
    Deployed(Result<Deployed, Fault>),
    Sent(Listed),
    OfApp(OfApp),
    OfPage(OfPage),
}

/// What came of putting the list in a provider's store, and what it was done with.
pub(super) struct Listed {
    of: &'static str,
    told: Settings,
    sales: Sales,
    prices: Prices,
    said: Result<Sent, Fault>,
}

/// What is being asked now.
struct Work {
    stage: Stage,
    running: Fetching<Said>,
    /// What is being done, and how much of it is, if that can be told.
    doing: (String, Option<f32>),
    stopping: bool,
    /// What the provider of the relay was told when it began.
    told: Settings,
}

/// The stages' state, beside the project.
#[derive(Default)]
pub(super) struct Setup {
    work: Option<Work>,
    checked: BTreeMap<Stage, Checked>,
    /// Why the last deployment failed.
    failed: Option<Fault>,
    /// The last list put in a store since the project was opened.
    listed: Option<Listed>,
    /// What each provider was told as the project was opened: it was asked about when it
    /// was given, so nobody is held up for it again.
    trusted: BTreeMap<&'static str, Settings>,
    /// The stage to open and bring into view.
    show: Option<Stage>,
    /// Whether the host's token was typed since the project was opened or saved.
    typed_token: bool,
}

/// The name a host's token is remembered under. A developer has one for each host.
fn token_name(host: &dyn Host, field: &Field) -> String {
    format!("{} {}", host.name(), field.key)
}

fn token_of(host: &dyn Host) -> Option<&'static Field> {
    host.fields().iter().find(|field| field.secret)
}

/// Why what was given for the fields a game needs will not do; `Ok(false)` while something
/// is still to be given.
fn given(fields: impl Iterator<Item = &'static Field>, told: &Settings) -> Result<bool, Fault> {
    let mut all = true;
    for field in fields {
        match field.given(told) {
            Some(given) => {
                (field.check)(given).map_err(|why| {
                    let label = field.label;
                    Fault::new(format!("{label} not valid"), format!("The {label} {why}."))
                })?;
            }
            None => all &= field.needed.is_empty(),
        }
    }
    Ok(all)
}

/// How many products a fault names.
const NAMED: usize = 3;

/// How a list that was sent stands: how much came of it, or what the store refused.
fn sent_words(sent: &Sent, prices: Prices) -> Stands {
    let taken = sent.made.len() + sent.changed.len() + sent.same.len();
    if let Some((_, first)) = sent.refused.first() {
        let count = sent.refused.len();
        let ids = sent.refused.iter().take(NAMED);
        let ids: Vec<_> = ids.map(|(id, _)| format!("`{id}`")).collect();
        let more = match count.saturating_sub(NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        return Stands::Wrong(Fault::new(
            format!("{count} of {} refused", count + taken),
            format!(
                "Not taken: {}{more}. {} The others are there.",
                ids.join(", "),
                first.why
            ),
        ));
    }
    let mut said = vec![format!(
        "{} new, {} changed, {} as before.",
        sent.made.len(),
        sent.changed.len(),
        sent.same.len()
    )];
    if prices == Prices::Keep && sent.changed.len() + sent.same.len() > 0 {
        said.push("Prices that were there stay.".to_owned());
    }
    let off = sent.off.len();
    if off > 0 {
        let is = plural(off, "is", "are");
        said.push(format!("{off} {is} turned off there, and not for sale."));
    }
    Stands::Done(said.join(" "))
}

impl Wizard {
    /// The stages of the Purchases step that the outputs chosen need. The store of a phone is
    /// set up in the Android step, where there is one.
    pub fn stages(&self) -> Vec<Stage> {
        let through = self.project.purchases.through().iter();
        let names = through.map(|paid| paid.provider().name());
        let names: Vec<_> = names
            .filter(|name| !self.is_set_up_on_android(name))
            .collect();
        let asked = names
            .iter()
            .filter(|name| !self.provider_fields(name).is_empty());
        let mut stages = Vec::new();
        for name in asked {
            stages.extend(self.store_used(name).map(|_| Stage::StoreKey(name)));
            stages.push(Stage::Provider(name));
        }
        if self.looking_up().is_some() || !self.sold_to_look_up(true).is_empty() {
            stages.push(Stage::Catalog);
        }
        if self.relayed().is_some() {
            stages.extend([Stage::Host, Stage::Relay]);
        }
        let sends = names.iter().filter(|name| self.store_used(name).is_some());
        stages.extend(sends.map(|name| Stage::Products(name)));
        stages
    }

    /// The store of a provider that what is sold has to be put in, if anything is sold there.
    pub fn store_used(&self, name: &str) -> Option<&'static Store> {
        let store = self.paid(name)?.provider().store()?;
        (!self.uses_of(name).is_empty()).then_some(store)
    }

    /// The provider whose payments a relay takes for the single-player game, where one does.
    pub(super) fn relayed(&self) -> Option<&Paid> {
        let relayed = self.project.purchases.relayed()?;
        let uses = self.uses_of(relayed.provider().name());
        uses.contains(&Use::Alone).then_some(relayed)
    }

    /// What a stage is called.
    pub fn stage_title(&self, stage: Stage) -> String {
        let of = |name: &str| self.paid(name).map_or("", |paid| paid.provider().title());
        match stage {
            Stage::App => "Your app".to_owned(),
            Stage::PlayApp => "The app at Google Play".to_owned(),
            Stage::PlayTest => "Try it from Google Play".to_owned(),
            Stage::GoogleClients => "Google Login".to_owned(),
            Stage::AndroidClients => "Google Login in the app".to_owned(),
            Stage::Policy => "Privacy policy".to_owned(),
            Stage::StorePage => "Your page in Google Play".to_owned(),
            Stage::GoPublic => "Go public".to_owned(),
            Stage::PublicUpdate => "Update the public game".to_owned(),
            Stage::StoreKey(_) => "Key that uploads your game".to_owned(),
            Stage::Provider(name) if self.is_set_up_on_android(name) => {
                let uses = self.uses_of(name);
                let has = |one| uses.contains(&one);
                match (has(Use::Alone), has(Use::Hosted)) {
                    (true, false) => "Key that checks purchases",
                    (false, _) => "Key for your server",
                    (true, true) => "Keys that check purchases",
                }
                .to_owned()
            }
            Stage::Payout => "Getting paid".to_owned(),
            Stage::Provider(name) => format!("{} account", of(name)),
            Stage::Products(name) => format!("Products in {}", of(name)),
            Stage::Catalog => "Names and prices from Roblox".to_owned(),
            Stage::Host => {
                let host = self.project.purchases.relay.host();
                format!("Relay host: {}", host.title())
            }
            Stage::Relay => "Deploy the relay".to_owned(),
        }
    }

    pub fn stands(&self, stage: Stage) -> Stands {
        let purchases = &self.project.purchases;
        let relay = &purchases.relay;
        match stage {
            Stage::Provider(name) => {
                let told = self.told(stage);
                let needed = self.paid(name).map(|paid| paid.fields(&self.uses_of(name)));
                let asked = given(self.provider_fields(name).into_iter(), &told);
                let given = asked.and_then(|_| given(needed.into_iter().flatten(), &told));
                if given == Ok(true) && self.asks_nothing(name) {
                    return Stands::Done(String::new());
                }
                self.checked(stage, name, given)
            }
            Stage::App
            | Stage::PlayApp
            | Stage::PlayTest
            | Stage::GoogleClients
            | Stage::AndroidClients
            | Stage::Policy
            | Stage::StorePage
            | Stage::GoPublic
            | Stage::PublicUpdate
            | Stage::Payout => self.android_stands(stage),
            Stage::Products(name) => self.products_stand(name),
            Stage::StoreKey(name) => {
                let key = self.store_key(name);
                if key.is_none() && self.uploads_by_hand(name) {
                    return Stands::Done("You upload the game yourself.".to_owned());
                }
                let given = match (self.store_of(name), key) {
                    (Some((_, store)), Some(key)) => (store.key.check)(key)
                        .map(|()| true)
                        .map_err(|why| Fault::new("Key not valid", format!("The key {why}."))),
                    _ => Ok(false),
                };
                self.checked(stage, name, given)
            }
            Stage::Host => {
                let given = given(relay.host().fields().iter(), &relay.told);
                self.checked(stage, relay.host().name(), given)
            }
            Stage::Catalog => {
                let is_left = !self.sold_to_look_up(false).is_empty()
                    || !self.icons_to_download(false).is_empty();
                match self.look_up_fault() {
                    Some(fault) => Stands::Wrong(fault),
                    None if is_left => Stands::ToDo,
                    None => Stands::Done(String::new()),
                }
            }
            Stage::Relay => match (
                &self.setup.failed,
                purchases.relay_stands(self.project.game_id),
            ) {
                (Some(why), _) => Stands::Wrong(why.clone()),
                (None, Standing::None) => Stands::ToDo,
                (None, Standing::OutOfDate) => Stands::Behind,
                (None, Standing::Current) => {
                    let address = relay.at.as_ref().map_or("", |at| at.address());
                    Stands::Done(format!("The relay takes payments at `{address}`."))
                }
            },
        }
    }

    fn checked(&self, stage: Stage, of: &str, given: Result<bool, Fault>) -> Stands {
        match given {
            Err(why) => return Stands::Wrong(why),
            Ok(false) => return Stands::ToDo,
            Ok(true) => {}
        }
        let told = self.told(stage);
        let checked = self.setup.checked.get(&stage);
        match checked.filter(|checked| checked.of == of && checked.told == told) {
            Some(checked) => match &checked.said {
                Ok(said) => Stands::Done(said.clone()),
                Err(fault) => Stands::of(fault),
            },
            None if self.was_checked(stage) => Stands::Done(String::new()),
            None => Stands::Given,
        }
    }

    /// Whether what a provider is told for the apps made is all there is to it, with no account
    /// to ask the service about.
    pub fn asks_nothing(&self, name: &str) -> bool {
        self.is_set_up_on_android(name) && !self.uses_of(name).contains(&Use::Hosted)
    }

    /// Whether the developer does without the key, which only a game that sells nothing can.
    pub fn uploads_by_hand(&self, name: &str) -> bool {
        self.store_used(name).is_none() && self.is_ticked(&Tick::ByHand)
    }

    /// How what is sold stands in a provider's store, as far as is known: what was put there
    /// before the project was opened is not.
    fn products_stand(&self, name: &str) -> Stands {
        let listed = self.setup.listed.as_ref().filter(|last| last.of == name);
        let Some(last) = listed else {
            let is_early = self.is_set_up_on_android(name) && self.waits_for_a_release();
            return match self.cannot_send(name) {
                _ if is_early && self.was_sent(name).is_none() => Stands::Later(AFTER_RELEASE),
                Some(_) => Stands::ToDo,
                None if self.was_sent(name) == Some(true) => Stands::Done(String::new()),
                None if self.was_sent(name) == Some(false) => Stands::Behind,
                None => Stands::Given,
            };
        };
        if self.told(Stage::Products(last.of)) != last.told
            || self.project.purchases.sales != last.sales
        {
            return Stands::Behind;
        }
        match &last.said {
            Ok(sent) => sent_words(sent, last.prices),
            Err(fault) => Stands::of(fault),
        }
    }

    /// Takes what the providers are told now as right.
    pub(super) fn trust_providers(&mut self) {
        let through = self.project.purchases.through().iter();
        let told = through.map(|paid| (paid.provider().name(), paid.settings.0.clone()));
        self.setup.trusted = told.collect();
    }

    /// Whether a provider is told what it was as the project was opened.
    pub(super) fn is_trusted(&self, paid: &Paid) -> bool {
        self.setup.trusted.get(paid.provider().name()) == Some(&paid.settings.0)
    }

    pub(super) fn show_stage(&mut self, stage: Option<Stage>) {
        self.setup.show = stage;
    }

    /// The stage to open and bring into view, told once.
    pub fn take_shown(&mut self) -> Option<Stage> {
        self.setup.show.take()
    }

    /// What was given for the stages that have fields of a service's own.
    fn told(&self, stage: Stage) -> Settings {
        match stage {
            // What is sent is sent to these apps, whatever it is sent with.
            Stage::Products(name) | Stage::StoreKey(name) => {
                let key = provider(name).and_then(Provider::app_ids);
                let apps = key.zip(self.apps_of(name));
                let apps = apps.map(|(key, apps)| (key.to_owned(), apps));
                let mut told: Settings = apps.into_iter().collect();
                if let (Stage::StoreKey(_), Some(key)) = (stage, self.store_key(name)) {
                    told.insert("key".to_owned(), key.to_owned());
                }
                told
            }
            Stage::Provider(name) => self
                .paid(name)
                .map(|paid| paid.settings.0.clone())
                .unwrap_or_default(),
            _ => self.project.purchases.relay.told.0.clone(),
        }
    }

    /// The host of the relay. What the last one was told is let go.
    pub fn set_host(&mut self, host: &'static dyn Host) {
        self.set_purchases(|purchases| purchases.relay.set_host(host));
        self.setup.failed = None;
        self.setup.typed_token = false;
        self.recall_token();
    }

    /// What the host is told, by its field's key; empty for nothing.
    pub fn set_host_field(&mut self, key: &str, given: &str) {
        let given = given.trim();
        self.set_purchases(|purchases| {
            let told = &mut purchases.relay.told;
            if given.is_empty() {
                told.remove(key);
            } else {
                told.insert(key.to_owned(), given.to_owned());
            }
        });
        let token = token_of(self.project.purchases.relay.host());
        self.setup.typed_token |= token.is_some_and(|token| token.key == key);
    }

    /// Takes the token remembered for the host.
    pub(super) fn recall_token(&mut self) {
        let relay = &mut self.project.purchases.relay;
        let Some(field) = token_of(relay.host()) else {
            return;
        };
        let name = token_name(relay.host(), field);
        let kept = self.assets.tokens.iter().find(|kept| kept.name == name);
        if let Some(kept) = kept.filter(|_| !self.setup.typed_token) {
            let token = kept.key.expose().to_owned();
            relay.told.insert(field.key.to_owned(), token);
        }
    }

    /// Remembers the token typed, as the project is saved: its file has none.
    pub(super) fn remember_token(&mut self) {
        let relay = &self.project.purchases.relay;
        let Some(field) = token_of(relay.host()) else {
            return;
        };
        if !std::mem::take(&mut self.setup.typed_token) {
            return;
        }
        let name = token_name(relay.host(), field);
        let store = self.assets.services.as_ref().map(|all| &all.tokens);
        let kept = &mut self.assets.tokens;
        let result = match relay
            .told
            .get(field.key)
            .map(|key| NamedKey::new(&name, key))
        {
            Some(Ok(key)) => {
                crate::keys::put(kept, &key);
                store.map_or(Ok(()), |store| store.save(&key))
            }
            Some(Err(_)) => Ok(()),
            None => {
                kept.retain(|kept| kept.name != name);
                store.map_or(Ok(()), |store| store.remove(&name))
            }
        };
        if let Err(why) = result {
            self.notice = Some(Notice::Refused(format!(
                "The project is saved, but the {} is not remembered: {why}.",
                field.label
            )));
        }
    }

    /// Where the hosts' tokens are remembered, in words.
    pub fn token_place(&self) -> String {
        let services = self.assets.services.as_ref();
        let place = services.map(|services| services.tokens.place());
        place.unwrap_or_else(|| "until this window closes".to_owned())
    }

    /// What is being asked of a service now, of which stage, how much of it is done if that
    /// can be told, and whether it was told to stop.
    pub fn setting_up(&self) -> Option<(Stage, &str, Option<f32>, bool)> {
        let work = self.setup.work.as_ref()?;
        Some((work.stage, &work.doing.0, work.doing.1, work.stopping))
    }

    pub(super) fn asks(&mut self) -> Result<Arc<dyn Asks>, String> {
        if self.setup.work.is_some() {
            return self.refuse("Something is being checked already.".to_owned());
        }
        match &self.assets.services {
            Some(services) => Ok(services.asks.clone()),
            None => self.refuse("This window was started with nothing to ask with.".to_owned()),
        }
    }

    pub(super) fn begin(&mut self, stage: Stage, doing: String, running: Fetching<Said>) {
        self.notice = None;
        self.setup.work = Some(Work {
            stage,
            running,
            doing: (doing, None),
            stopping: false,
            told: self
                .relayed()
                .map(|paid| paid.settings.0.clone())
                .unwrap_or_default(),
        });
    }

    /// Asks the service of a stage whether it knows the developer by what was given.
    pub fn check_stage(&mut self, stage: Stage) -> Result<(), String> {
        let asks = self.asks()?;
        let told = self.told(stage);
        let before = told.clone();
        let host = self.project.purchases.relay.host();
        let provider = match stage {
            Stage::Provider(name) | Stage::StoreKey(name) => provider(name),
            _ => None,
        };
        let store = match stage {
            Stage::StoreKey(name) => self.store_of(name).zip(self.store_key(name)),
            _ => None,
        };
        let store = store.map(|((_, store), key)| (store, key.to_owned()));
        let (of, title) = match provider {
            Some(provider) => (provider.name(), provider.title()),
            None => (host.name(), host.title()),
        };
        let running = Fetching::on_a_thread("check", move |_, say| {
            let mut told = told;
            let said = match provider {
                Some(_) if store.is_some() => store.as_ref().map_or_else(
                    || Ok(String::new()),
                    |(store, key)| (store.check)(key, &told, &*asks),
                ),
                Some(provider) => provider.check(&told, &*asks),
                None => host.check(&mut told, &*asks),
            };
            let checked = Checked {
                of,
                told: told.clone(),
                said,
            };
            say(Said::Checked(checked, before.clone()));
        });
        self.begin(
            stage,
            format!("Asking {title} whether it knows you"),
            running,
        );
        Ok(())
    }

    /// What must be done before the relay can be deployed, as a sentence.
    pub fn cannot_deploy(&self) -> Option<String> {
        let purchases = &self.project.purchases;
        let host = purchases.relay.host();
        let ready = |stage, title: &str| match self.stands(stage) {
            Stands::ToDo => Some(format!("Set up {title} first.")),
            Stands::Wrong(fault) if !fault.passes => Some(format!("Put {title} right first.")),
            _ => None,
        };
        let sales = &purchases.sales;
        let mut all = sales.products.iter().chain(&sales.passes);
        let priced = |item: &Item| item.price(sales).is_some();
        let provider = self.relayed().map(Paid::provider);
        provider
            .and_then(|one| ready(Stage::Provider(one.name()), one.title()))
            .or_else(|| ready(Stage::Host, host.title()))
            .or_else(|| {
                let none = !all.any(priced);
                none.then(|| NO_PRICES.to_owned())
            })
    }

    /// What must be done before what is sold can be put in a provider's store, as a sentence.
    pub fn cannot_send(&self, name: &str) -> Option<String> {
        self.store_used(name)?;
        if self.store_key(name).is_none() {
            return Some("Give the key that uploads your game first.".to_owned());
        }
        if self
            .told(Stage::Products(self.paid(name)?.provider().name()))
            .is_empty()
        {
            return Some("Give the app's id first.".to_owned());
        }
        let sales = &self.project.purchases.sales;
        let mut all = sales.products.iter().chain(&sales.passes);
        let none = !all.any(|item| item.price(sales).is_some());
        none.then(|| NO_PRICES.to_owned())
    }

    /// Puts what is sold in a provider's store. What is there keeps its price, unless
    /// `prices` says otherwise, which only the developer may.
    pub fn send_products(&mut self, name: &str, prices: Prices) -> Result<(), String> {
        let asks = self.asks()?;
        if let Some(why) = self.cannot_send(name) {
            return self.refuse(why);
        }
        let provider = self.paid(name).map(Paid::provider);
        let key = self.store_key(name).unwrap_or_default().to_owned();
        let Some((provider, store)) = provider.and_then(|one| Some((one, one.store()?))) else {
            return Ok(());
        };
        let stage = Stage::Products(provider.name());
        let (told, sales) = (self.told(stage), self.project.purchases.sales.clone());
        let wait = self.assets.services.as_ref().map(|all| all.asks_again);
        let running = Fetching::on_a_thread("send", move |stop, say| {
            let doing = |what: &str, done: f32| say(Said::Doing(what.to_owned(), done));
            let job = Job {
                asks: &*asks,
                stop,
                say: &doing,
                wait: wait.unwrap_or_default(),
            };
            let said = (store.send)(&key, &told, &sales, LANGUAGE, prices, &job);
            say(Said::Sent(Listed {
                of: provider.name(),
                told: told.clone(),
                sales: sales.clone(),
                prices,
                said,
            }));
        });
        let doing = format!("Sending what you sell to {}", provider.title());
        self.begin(stage, doing, running);
        Ok(())
    }

    /// Puts the relay on its host, or a newer one in its place. The project is saved first
    /// and after, as its file is what knows the relay.
    pub fn deploy(&mut self) -> Result<(), String> {
        let asks = self.asks()?;
        if let Some(why) = self.cannot_deploy() {
            return self.refuse(why);
        }
        if self.saved.is_none() {
            return self.refuse("Save the project first.".to_owned());
        }
        let (name, id) = (self.project.name.clone(), self.project.game_id);
        let deployment = match self.project.purchases.deployment(&name, id) {
            Ok(deployment) => deployment,
            Err(why) => return self.refuse(why),
        };
        // The relay's name, so that a deployment cut short is gone on with.
        self.save()?;
        self.setup.failed = None;
        let wait = self.assets.services.as_ref().map(|all| all.asks_again);
        let running = Fetching::on_a_thread("deploy", move |stop, say| {
            let doing = |what: &str, done: f32| say(Said::Doing(what.to_owned(), done));
            let job = Job {
                asks: &*asks,
                stop,
                say: &doing,
                wait: wait.unwrap_or_default(),
            };
            say(Said::Deployed(deployment.run(&job)));
        });
        self.begin(Stage::Relay, "Deploying the relay".to_owned(), running);
        Ok(())
    }

    /// Lets the relay's key go, so that the next deployment makes a new one.
    pub fn renew_relay_key(&mut self) {
        self.setup.failed = None;
        self.set_purchases(|purchases| {
            purchases.relay.at = None;
            purchases.relay.version = None;
        });
    }

    /// Stops what is being asked. A check is let go at once; a deployment and a sending end
    /// after the request they are at.
    pub fn stop_setting_up(&mut self) {
        let Some(work) = &mut self.setup.work else {
            return;
        };
        work.running.stop();
        work.stopping = true;
        let ends_itself = matches!(
            work.stage,
            Stage::Relay
                | Stage::Products(_)
                | Stage::PlayTest
                | Stage::PublicUpdate
                | Stage::StorePage
        );
        if !ends_itself {
            self.setup.work = None;
        }
    }

    /// Takes what the services have said; called each frame. Whether one is still asked.
    pub fn poll_setup(&mut self) -> bool {
        let Some(work) = &mut self.setup.work else {
            return false;
        };
        let (said, over) = work.running.poll();
        let (stage, told) = (work.stage, work.told.clone());
        for said in said {
            match said {
                Said::Doing(what, done) => {
                    if let Some(work) = &mut self.setup.work {
                        work.doing = (what, Some(done));
                    }
                }
                Said::At(what) => {
                    if let Some(work) = &mut self.setup.work {
                        work.doing = (what, None);
                    }
                }
                Said::Checked(checked, before) => self.take_checked(stage, checked, &before),
                Said::Deployed(result) => self.take_deployed(result, &told),
                Said::Sent(listed) => {
                    self.remember_sent(listed.of, &listed.sales, listed.said.as_ref());
                    self.setup.listed = Some(listed);
                }
                Said::OfApp(said) => self.take_of_app(said),
                Said::OfPage(said) => self.take_of_page(said),
            }
        }
        if over {
            self.setup.work = None;
        }
        self.setup.work.is_some()
    }

    fn take_checked(&mut self, stage: Stage, checked: Checked, before: &Settings) {
        // What the host's check found out is the developer's answer, if they gave no
        // other meanwhile.
        if stage == Stage::Host && self.told(stage) == *before {
            let told = checked.told.clone();
            self.set_purchases(|purchases| purchases.relay.told.0 = told);
        }
        // It was told so much as what it is asked with now, or it is of no use to remember.
        let is_known = checked.said.is_ok() && self.told(stage) == checked.told;
        self.remember_checked(stage, is_known);
        self.setup.checked.insert(stage, checked);
    }

    fn take_deployed(&mut self, result: Result<Deployed, Fault>, told: &Settings) {
        let deployed = match result {
            Ok(deployed) => deployed,
            Err(why) => {
                self.setup.failed = Some(why);
                return;
            }
        };
        // A secret changed meanwhile is not the one the relay has.
        let same = self.project.purchases.relayed().is_some_and(|paid| {
            let mut secrets = paid.provider().fields().iter().filter(|f| f.secret);
            secrets.all(|field| told.get(field.key) == paid.settings.get(field.key))
        });
        let was_saved = !self.changed;
        self.set_purchases(|purchases| {
            purchases.relay.is_at(deployed);
            if !same {
                purchases.relay.version = None;
            }
        });
        if !was_saved {
            self.done("The relay is deployed. Save the project to keep it.".to_owned());
        } else if self.save().is_ok() {
            self.done("The relay is deployed, and the project saved with it.".to_owned());
        }
    }
}
