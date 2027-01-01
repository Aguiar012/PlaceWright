//! Setting up the services purchases need, a stage at a time: whether each is done, asking
//! the service itself whether what was given is right, and putting the relay on its host.
//! Every request is made on a thread of its own.

use std::collections::BTreeMap;
use std::sync::Arc;

use placewright_download::{Fetching, NamedKey};
use placewright_packager::project::{Deployed, Standing};
use placewright_payments::hosts::Job;
use placewright_payments::{Asks, Fault, Field, Host, Item, Settings, Use};

use super::{Notice, Wizard};

/// A service to set up, in the order they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// Who takes the players' money.
    Provider,
    /// Where names and prices are looked up.
    Catalog,
    /// Where the relay of the game played alone runs.
    Host,
    /// Putting the relay there.
    Relay,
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
}

/// What a service said of what it was asked with.
struct Checked {
    of: &'static str,
    told: Settings,
    said: Result<String, Fault>,
}

enum Said {
    Doing(String, f32),
    Checked(Checked, Settings),
    Deployed(Result<Deployed, Fault>),
}

/// What is being asked now.
struct Work {
    stage: Stage,
    running: Fetching<Said>,
    /// What is being done, and how much of it is, if that can be told.
    doing: (String, Option<f32>),
    stopping: bool,
    /// What the provider was told when it began.
    told: Settings,
}

/// The stages' state, beside the project.
#[derive(Default)]
pub(super) struct Setup {
    work: Option<Work>,
    checked: BTreeMap<Stage, Checked>,
    /// Why the last deployment failed.
    failed: Option<Fault>,
    /// What the provider was told as the project was opened: it was asked about when it
    /// was given, so nobody is held up for it again.
    trusted: Option<Settings>,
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

impl Wizard {
    /// The stages the outputs chosen need.
    pub fn stages(&self) -> Vec<Stage> {
        let uses = self.sells_in();
        let alone = uses.contains(&Use::Alone)
            && self.project.purchases.provider().serves(Use::Alone).is_ok();
        let mut stages = Vec::new();
        if !uses.is_empty() {
            stages.push(Stage::Provider);
        }
        if self.looking_up().is_some() || !self.sold_to_look_up(true).is_empty() {
            stages.push(Stage::Catalog);
        }
        if alone {
            stages.extend([Stage::Host, Stage::Relay]);
        }
        stages
    }

    pub fn stands(&self, stage: Stage) -> Stands {
        let purchases = &self.project.purchases;
        let relay = &purchases.relay;
        match stage {
            Stage::Provider => {
                let given = given(purchases.fields(&self.sells_in()), purchases.settings());
                self.checked(stage, purchases.provider().name(), given)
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
        match checked.filter(|checked| checked.of == of && checked.told == *told) {
            Some(checked) => match &checked.said {
                Ok(said) => Stands::Done(said.clone()),
                Err(fault) => Stands::Wrong(fault.clone()),
            },
            None => Stands::Given,
        }
    }

    /// Takes what the provider is told now as right.
    pub(super) fn trust_provider(&mut self) {
        self.setup.trusted = Some(self.project.purchases.settings().0.clone());
    }

    /// Whether the provider is told what it was as the project was opened.
    pub(super) fn is_trusted(&self) -> bool {
        self.setup.trusted.as_ref() == Some(&self.project.purchases.settings().0)
    }

    pub(super) fn show_stage(&mut self, stage: Option<Stage>) {
        self.setup.show = stage;
    }

    /// The stage to open and bring into view, told once.
    pub fn take_shown(&mut self) -> Option<Stage> {
        self.setup.show.take()
    }

    /// What was given for the stages that have fields of a service's own.
    fn told(&self, stage: Stage) -> &Settings {
        match stage {
            Stage::Provider => self.project.purchases.settings(),
            _ => &self.project.purchases.relay.told,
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

    fn asks(&mut self) -> Result<Arc<dyn Asks>, String> {
        if self.setup.work.is_some() {
            return self.refuse("Something is being checked already.".to_owned());
        }
        match &self.assets.services {
            Some(services) => Ok(services.asks.clone()),
            None => self.refuse("This window was started with nothing to ask with.".to_owned()),
        }
    }

    fn begin(&mut self, stage: Stage, doing: String, running: Fetching<Said>) {
        self.notice = None;
        self.setup.work = Some(Work {
            stage,
            running,
            doing: (doing, None),
            stopping: false,
            told: self.project.purchases.settings().0.clone(),
        });
    }

    /// Asks the service of a stage whether it knows the developer by what was given.
    pub fn check_stage(&mut self, stage: Stage) -> Result<(), String> {
        let asks = self.asks()?;
        let told = self.told(stage).clone();
        let before = told.clone();
        let purchases = &self.project.purchases;
        let (provider, host) = (purchases.provider(), purchases.relay.host());
        let (of, title) = match stage {
            Stage::Provider => (provider.name(), provider.title()),
            _ => (host.name(), host.title()),
        };
        let running = Fetching::on_a_thread("check", move |_, say| {
            let mut told = told;
            let said = match stage {
                Stage::Provider => provider.check(&told, &*asks),
                _ => host.check(&mut told, &*asks),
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
        ready(Stage::Provider, purchases.provider().title())
            .or_else(|| ready(Stage::Host, host.title()))
            .or_else(|| {
                let none = !all.any(priced);
                none.then(|| "Give what you sell its prices first.".to_owned())
            })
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

    /// Stops what is being asked. A check is let go at once; a deployment ends after the
    /// request it is at.
    pub fn stop_setting_up(&mut self) {
        let Some(work) = &mut self.setup.work else {
            return;
        };
        work.running.stop();
        work.stopping = true;
        if work.stage != Stage::Relay {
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
                Said::Checked(checked, before) => self.take_checked(stage, checked, &before),
                Said::Deployed(result) => self.take_deployed(result, &told),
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
        if stage == Stage::Host && self.told(stage) == before {
            let told = checked.told.clone();
            self.set_purchases(|purchases| purchases.relay.told.0 = told);
        }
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
        let purchases = &self.project.purchases;
        let mut secrets = purchases.provider().fields().iter().filter(|f| f.secret);
        let same = secrets.all(|field| told.get(field.key) == purchases.settings().get(field.key));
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
