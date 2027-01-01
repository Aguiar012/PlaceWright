//! What the game sells and how its players pay, as the Purchases step asks: the products and
//! passes the scripts name, what the service that keeps them says of each, and what the
//! developer says in its stead. The list is the project file's own.

use std::collections::{BTreeMap, BTreeSet};

use placewright_download::{look_up, Answer, Details, Failure, Fetching, Lookup, NamedKey};
use placewright_pack::Hash;
use placewright_packager::assets::Status;
use placewright_packager::place_ids::check_id;
use placewright_packager::project::{
    check_currency, check_worth, Purchases, Standing, MOST_SALE_NAME,
};
use placewright_packager::purchases::{self, Evidence};
use placewright_payments::{Fault, Field, Item, Provider, Settings, Use};
use placewright_roles::Goods;

use super::looked;
use super::setup::{Setup, Stage, Stands};
use super::{capitalise, plural, Notice, Wizard};
use crate::assets::Fetch;

/// One of what the game sells: its kind and its id.
pub type Sold = (Goods, u64);

/// How looking one up stands, since the project was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookUp {
    Asking,
    Came,
    Failed(Failure),
}

/// The step's state, beside the project.
#[derive(Default)]
pub(super) struct Shop {
    found: Evidence,
    stands: BTreeMap<Sold, LookUp>,
    running: Option<Fetching<Answer>>,
    /// What the run going may write over: one edited meanwhile is the developer's.
    may: BTreeSet<Sold>,
    /// How many the run asked for, and how many of them have come or failed.
    run: (usize, usize),
    icons: Icons,
    /// The id being typed, and what it is of.
    typed: Option<(Goods, String)>,
    /// The keys of the secrets typed since the project was opened or saved.
    typed_secrets: BTreeSet<String>,
}

/// How the icons of what was looked up stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Icons {
    /// Nothing is to be done for them.
    #[default]
    Idle,
    /// They are to be downloaded as soon as that can be begun.
    Wanted,
    /// The download that runs now is theirs.
    Coming,
}

/// Whether nothing at all is known of an item.
fn is_bare(item: &Item) -> bool {
    *item
        == Item {
            id: item.id,
            ..Item::default()
        }
}

impl Wizard {
    /// Whether the game's scripts sell anything, so that there is anything to ask.
    pub fn sells(&self) -> bool {
        self.shop.found.sells()
    }

    /// What the scripts say of what the game sells.
    pub fn sold_found(&self) -> &Evidence {
        &self.shop.found
    }

    /// Looks again at what the places sell, and lists what is new. Whether the project
    /// changed by it.
    pub(super) fn take_sold(&mut self) -> bool {
        self.shop.found = purchases::of_project(&self.reports);
        self.sells() && purchases::list(&mut self.project.purchases, &self.shop.found)
    }

    /// The step for another project.
    pub(super) fn close_shop(&mut self) {
        self.shop = Shop::default();
        self.setup = Setup::default();
    }

    pub(super) fn set_purchases(&mut self, change: impl FnOnce(&mut Purchases)) {
        let mut purchases = self.project.purchases.clone();
        change(&mut purchases);
        if purchases != self.project.purchases {
            self.project.purchases = purchases;
            self.changed = true;
        }
    }

    /// Who takes the players' money.
    pub fn set_provider(&mut self, provider: &'static dyn Provider) {
        self.set_purchases(|purchases| purchases.set_provider(provider));
        self.recall_secrets();
    }

    /// What the provider is told, by its field's key; empty for nothing. What will not do
    /// is kept, and stops the step with the provider's words. Another client id or the like
    /// brings back the secret remembered for it.
    pub fn set_provider_field(&mut self, key: &str, given: &str) {
        let given = given.trim();
        self.set_purchases(|purchases| {
            if given.is_empty() {
                purchases.settings_mut().remove(key);
            } else {
                purchases
                    .settings_mut()
                    .insert(key.to_owned(), given.to_owned());
            }
        });
        let fields = self.project.purchases.provider().fields();
        if fields.iter().any(|field| field.key == key && field.secret) {
            self.shop.typed_secrets.insert(key.to_owned());
            // The relay has the one from before.
            self.set_purchases(|purchases| purchases.relay.version = None);
        } else {
            self.recall_secrets();
        }
    }

    /// The name a secret is remembered under: what else the provider is told is part of
    /// it, as each app of a developer's has a secret of its own. `None` while some of that
    /// is still to be given.
    fn secret_name(&self, secret: &Field) -> Option<String> {
        let purchases = &self.project.purchases;
        let provider = purchases.provider();
        let mut told = String::new();
        for field in provider.fields().iter().filter(|field| !field.secret) {
            told.push_str(field.given(purchases.settings())?);
            told.push('\n');
        }
        let hash = Hash::of(told.as_bytes()).to_string();
        Some(format!(
            "{} {} {}",
            provider.name(),
            secret.key,
            &hash[..16]
        ))
    }

    /// The provider's secrets, each with its name if it can have one.
    fn secrets(&self) -> Vec<(&'static Field, Option<String>)> {
        let fields = self.project.purchases.provider().fields().iter();
        let secrets = fields.filter(|field| field.secret);
        secrets
            .map(|field| (field, self.secret_name(field)))
            .collect()
    }

    /// Takes the secrets remembered for what the provider is told now, but for one the
    /// developer typed.
    pub(super) fn recall_secrets(&mut self) {
        for (field, name) in self.secrets() {
            if self.shop.typed_secrets.contains(field.key) {
                continue;
            }
            let kept = self.assets.secrets.iter();
            let mut kept = kept.filter(|kept| Some(&kept.name) == name.as_ref());
            let settings = self.project.purchases.settings_mut();
            match kept.next() {
                Some(kept) => settings.insert(field.key.to_owned(), kept.key.expose().to_owned()),
                None => settings.remove(field.key),
            };
        }
    }

    /// Remembers the secrets typed, as the project is saved: its file has none.
    pub(super) fn remember_secrets(&mut self) {
        for (field, name) in self.secrets() {
            // One typed before the client id waits for it.
            let Some(name) = name else {
                continue;
            };
            let is_typed = self.shop.typed_secrets.remove(field.key);
            let store = self.assets.services.as_ref().map(|all| &all.secrets);
            let kept = &mut self.assets.secrets;
            let given = self.project.purchases.settings().get(field.key);
            let result = match given.map(|given| NamedKey::new(&name, given)) {
                Some(Ok(key)) if !kept.contains(&key) => {
                    crate::keys::put(kept, &key);
                    store.map_or(Ok(()), |store| store.save(&key))
                }
                None if is_typed => {
                    kept.retain(|kept| kept.name != name);
                    store.map_or(Ok(()), |store| store.remove(&name))
                }
                _ => Ok(()),
            };
            if let Err(why) = result {
                self.notice = Some(Notice::Refused(format!(
                    "The project is saved, but the {} is not remembered: {why}.",
                    field.label
                )));
            }
        }
    }

    /// Where the provider's secrets are remembered, in words.
    pub fn secret_place(&self) -> String {
        let services = self.assets.services.as_ref();
        let place = services.map(|services| services.secrets.place());
        place.unwrap_or_else(|| "until this window closes".to_owned())
    }

    /// The currency players pay in, by its code, and what one Robux is worth in it.
    pub fn set_robux_value(&mut self, currency: &str, robux: f64) {
        self.set_purchases(|purchases| {
            purchases.sales.currency = currency.to_owned();
            purchases.sales.robux = robux;
        });
    }

    /// Whether the single-player game sells what the game sells, through its relay, or
    /// nothing.
    pub fn set_sells_alone(&mut self, sells: bool) {
        if self.project.purchases.sells_alone == sells {
            return;
        }
        self.set_purchases(|purchases| purchases.sells_alone = sells);
        // What stopped the step may do so no more.
        self.notice = None;
    }

    /// The ways of playing the outputs chosen have that the game sells in.
    pub fn sells_in(&self) -> Vec<Use> {
        let uses = self.project.outputs.uses();
        self.project.purchases.sells_in(uses)
    }

    /// The game's own id on Roblox; none when it is not known.
    pub fn set_experience(&mut self, id: Option<u64>) {
        self.set_purchases(|purchases| purchases.experience = id);
    }

    /// Takes what the developer says of a product or a pass in place of what is on the
    /// list. From then on it is theirs, and nothing fetched replaces it.
    pub fn set_sold(&mut self, goods: Goods, mut item: Item) {
        let all = self.project.purchases.items(goods);
        let Some(at) = all.iter().position(|one| one.id == item.id) else {
            return;
        };
        if all[at] == item {
            return;
        }
        item.fetched = false;
        self.shop.may.remove(&(goods, item.id));
        self.set_purchases(|purchases| purchases.items_mut(goods)[at] = item);
    }

    /// The id being typed to add, and what it is of.
    pub fn typed_sold(&mut self) -> &mut (Goods, String) {
        self.shop
            .typed
            .get_or_insert_with(|| (Goods::Product, String::new()))
    }

    /// Adds the id typed to the list.
    pub fn add_sold(&mut self) -> Result<(), String> {
        let (goods, text) = self.typed_sold().clone();
        let id = match check_id(text.trim()) {
            Ok(id) => id,
            Err(why) => return self.refuse(format!("That is no id: {why}.")),
        };
        let what = name_of(goods);
        if self
            .project
            .purchases
            .items(goods)
            .iter()
            .any(|one| one.id == id)
        {
            return self.refuse(format!("The {what} {id} is on the list already."));
        }
        self.set_purchases(|purchases| {
            purchases
                .skipped_mut(goods)
                .retain(|skipped| *skipped != id);
            purchases.items_mut(goods).push(Item {
                id,
                ..Item::default()
            });
        });
        self.typed_sold().1.clear();
        self.done(format!("Added the {what} {id}."));
        Ok(())
    }

    /// Takes one off the list. One the scripts name stays off it when they are read again.
    pub fn remove_sold(&mut self, goods: Goods, id: u64) {
        let is_found = self.shop.found.ids(goods).contains_key(&id);
        self.shop.may.remove(&(goods, id));
        self.shop.stands.remove(&(goods, id));
        self.set_purchases(|purchases| {
            purchases.items_mut(goods).retain(|item| item.id != id);
            if is_found && !purchases.skipped(goods).contains(&id) {
                purchases.skipped_mut(goods).push(id);
            }
        });
    }

    /// Puts what was taken off the list back on it.
    pub fn restore_sold(&mut self) {
        let found = self.shop.found.clone();
        self.set_purchases(|purchases| {
            purchases.skipped_products.clear();
            purchases.skipped_passes.clear();
            purchases::list(purchases, &found);
        });
    }

    /// Those looking up would ask for: the ones nothing is known of, or, `again`, those
    /// that were fetched too. One the developer wrote is never among them.
    pub fn sold_to_look_up(&self, again: bool) -> Vec<Sold> {
        let purchases = &self.project.purchases;
        let kinds = [Goods::Product, Goods::Pass].into_iter();
        kinds
            .flat_map(|goods| purchases.items(goods).iter().map(move |one| (goods, one)))
            .filter(|(_, item)| is_bare(item) || (again && item.fetched))
            .map(|(goods, item)| (goods, item.id))
            .collect()
    }

    /// Looks up what these are called and cost, on a thread of its own, in place of what
    /// the list says of them.
    pub fn look_up_sold(&mut self, sold: Vec<Sold>) -> Result<(), String> {
        if self.shop.running.is_some() {
            return self.refuse("Product details are being fetched already.".to_owned());
        }
        let Some(experience) = self.project.purchases.experience else {
            return self.refuse("Give the experience's id first.".to_owned());
        };
        // A key typed and not yet added is meant to be used: it is kept first.
        if self.assets.key_is_typed() {
            self.keep_key()?;
        }
        let Some(services) = &self.assets.services else {
            return self
                .refuse("This window was started with nothing to download with.".to_owned());
        };
        if self.assets.keys().is_empty() {
            return self.refuse("Add an API key first.".to_owned());
        }
        for one in &sold {
            self.shop.stands.remove(one);
        }
        self.shop.run = (0, sold.len());
        self.shop.may = sold.iter().copied().collect();
        let lookup = Lookup {
            experience,
            sold,
            keys: self.assets.keys().to_vec(),
        };
        self.shop.running = Some(look_up(lookup, services.catalog.clone(), services.pace));
        self.notice = None;
        Ok(())
    }

    pub fn stop_looking_up(&mut self) {
        if let Some(running) = &self.shop.running {
            running.stop();
        }
    }

    /// How many of those being looked up are done, and how many there are, while any are.
    pub fn looking_up(&self) -> Option<(usize, usize)> {
        self.shop.running.as_ref().map(|_| self.shop.run)
    }

    /// How looking one up stands, if it was asked for.
    pub fn look_up_of(&self, sold: Sold) -> Option<&LookUp> {
        self.shop.stands.get(&sold)
    }

    /// Takes what looking up has found; called each frame. Whether it is still running.
    pub fn poll_sold(&mut self) -> bool {
        let Some(running) = &mut self.shop.running else {
            self.start_icons();
            return false;
        };
        let (answers, over) = running.poll();
        for answer in answers {
            let (sold, stands) = match answer {
                Answer::Started(goods, id) => ((goods, id), LookUp::Asking),
                Answer::Came(goods, id, details) => {
                    self.take_details((goods, id), details);
                    ((goods, id), LookUp::Came)
                }
                Answer::Failed(goods, id, why) => ((goods, id), LookUp::Failed(why)),
            };
            if stands != LookUp::Asking {
                self.shop.run.0 = (self.shop.run.0 + 1).min(self.shop.run.1);
            }
            self.shop.stands.insert(sold, stands);
        }
        if over {
            self.shop.running = None;
            let stands = &mut self.shop.stands;
            // A run that was stopped leaves nothing being asked for.
            stands.retain(|_, stands| *stands != LookUp::Asking);
            match self.look_up_fault() {
                Some(fault) => self.notice = Some(Notice::Refused(fault.why)),
                None if self.shop.run.0 < self.shop.run.1 => {}
                None => self.done("Product details fetched.".to_owned()),
            }
            // An icon is an asset like any other, and is downloaded as one.
            let _ = self.look_at_assets();
            self.shop.icons = Icons::Wanted;
            self.start_icons();
        }
        self.shop.running.is_some()
    }

    /// What went wrong as what is on the list was looked up, if anything did.
    pub(super) fn look_up_fault(&self) -> Option<Fault> {
        let list = self.sold_to_look_up(true);
        let failed = list.iter().filter_map(|sold| match self.look_up_of(*sold) {
            Some(LookUp::Failed(why)) => Some((*sold, why)),
            _ => None,
        });
        let failed: Vec<_> = failed.collect();
        looked::fault(&failed, list.len(), self.project.purchases.experience)
    }

    /// The icons of what is sold that have no file and would be downloaded; `retry` for
    /// those too that could not be.
    pub fn icons_to_download(&self, retry: bool) -> Vec<u64> {
        let sales = &self.project.purchases.sales;
        let items = sales.products.iter().chain(&sales.passes);
        let icons: BTreeSet<u64> = items.filter_map(|item| item.icon).collect();
        let mut wanted = self.assets.wanted(retry);
        wanted.retain(|id| icons.contains(id));
        wanted
    }

    /// Why an icon has no file, if it was asked for and did not come.
    pub fn icon_failure(&self, icon: u64) -> Option<&Failure> {
        let mut assets = self.assets.list().iter();
        let asset = assets.find(|asset| asset.id() == Some(icon))?;
        match self.assets.fetch_of(asset) {
            Some(Fetch::Failed(why)) if asset.status == Status::Missing => Some(why),
            _ => None,
        }
    }

    /// Downloads the icons that have no file, those too that could not be before.
    pub fn download_icons(&mut self) -> Result<(), String> {
        let ids = self.icons_to_download(true);
        self.fetch_assets(ids, false)?;
        self.shop.icons = Icons::Coming;
        Ok(())
    }

    /// How many of the icons being downloaded are done, and how many there are, while any
    /// are.
    pub fn downloading_icons(&self) -> Option<(usize, usize)> {
        let on = self.shop.icons == Icons::Coming && self.assets.is_fetching();
        on.then(|| self.assets.progress())
    }

    /// Begins to download the icons that looking up brought, once there is a folder for
    /// them and nothing else is being downloaded.
    fn start_icons(&mut self) {
        let waits = self.saved.is_none() || self.assets.is_fetching() || self.looking.is_some();
        if self.shop.icons != Icons::Wanted || waits {
            return;
        }
        self.shop.icons = Icons::Idle;
        let ids = self.icons_to_download(false);
        let folder = self.project.assets_folder();
        if !ids.is_empty() && self.assets.start(ids, folder, false, false).is_ok() {
            self.shop.icons = Icons::Coming;
        }
    }

    /// Says how a download of icons ended, if the one that ended was one. An icon that did
    /// not come is no fault of the project's.
    pub(super) fn icons_over(&mut self) -> bool {
        if self.shop.icons != Icons::Coming {
            return false;
        }
        self.shop.icons = Icons::Idle;
        // What the look-up found wrong matters more.
        if matches!(self.notice, Some(Notice::Refused(_))) {
            return true;
        }
        let left = self.icons_to_download(true);
        let failed = left.iter().filter(|id| self.icon_failure(**id).is_some());
        match (failed.count(), left.len()) {
            (0, 0) => self.done("Product details and icons fetched.".to_owned()),
            // It was stopped.
            (0, _) => {}
            (failed, _) => self.done(format!(
                "Product details fetched. {failed} {} could not be downloaded: what they are for \
                 still sells, and shows no icon.",
                plural(failed, "icon", "icons")
            )),
        }
        true
    }

    fn take_details(&mut self, (goods, id): Sold, details: Details) {
        if !self.shop.may.contains(&(goods, id)) {
            return;
        }
        self.set_purchases(|purchases| {
            let items = purchases.items_mut(goods).iter_mut();
            for item in items.filter(|item| item.id == id) {
                *item = Item {
                    id,
                    name: details.name.chars().take(MOST_SALE_NAME).collect(),
                    description: details.description.clone(),
                    robux: details.robux,
                    icon: details.icon,
                    fetched: true,
                };
            }
        });
    }

    /// What stops the step, and the stage it is of: what was given that will not do, what a
    /// hosted game needs of the provider and has not or the provider refuses, and a relay
    /// that the single-player game sells through and that is not there as the project has
    /// it. A price not given stops nothing: that item is not for sale.
    pub(super) fn purchases_fault(&self) -> Option<(Option<Stage>, String)> {
        let purchases = &self.project.purchases;
        let provider = purchases.provider();
        let uses = self.sells_in();
        let alone = uses.contains(&Use::Alone) && provider.serves(Use::Alone).is_ok();
        let hosted = uses.contains(&Use::Hosted);
        let wrong = |fields: Vec<&'static Field>, told: &Settings| {
            fields.into_iter().find_map(|field| {
                let why = (field.check)(field.given(told)?).err()?;
                Some(format!("The {} {why}.", field.label))
            })
        };
        let of = |stage, why: String| (Some(stage), why);
        if let Some(why) = wrong(purchases.fields(&uses).collect(), purchases.settings()) {
            return Some(of(Stage::Provider, why));
        }
        let relay = &purchases.relay;
        let fields = relay.host().fields().iter().filter(|_| alone);
        if let Some(why) = wrong(fields.collect(), &relay.told) {
            return Some(of(Stage::Host, why));
        }
        let missing = match hosted {
            true => purchases.missing_fields(&[Use::Hosted]),
            false => Vec::new(),
        };
        if let Some(field) = missing.first() {
            let why = format!("Give the {}: no one can pay without it.", field.label);
            return Some(of(Stage::Provider, why));
        }
        if let Err(why) = check_currency(provider, &purchases.sales.currency) {
            return Some((None, capitalise(&why)));
        }
        if let Err(why) = check_worth(purchases.sales.robux) {
            return Some((None, capitalise(why)));
        }
        if alone {
            // A relay as it should be was tried, and the provider knew the developer by it.
            return self.relay_fault().map(|why| of(Stage::Relay, why));
        }
        if !hosted {
            return None;
        }
        let title = provider.title();
        let why = match self.stands(Stage::Provider) {
            // One that is the service's own does not hold the developer up.
            Stands::Wrong(fault) if !fault.passes => fault.why,
            Stands::Given if !self.is_trusted() => format!(
                "Check the {title} account first: choose \"Check with {title}\", as no one can pay \
                 if {title} does not know it."
            ),
            _ => return None,
        };
        Some(of(Stage::Provider, why))
    }

    /// What is to be done about the relay before the single-player game can sell.
    fn relay_fault(&self) -> Option<String> {
        let stands = self.project.purchases.relay_stands(self.project.game_id);
        if stands == Standing::Current {
            return None;
        }
        if matches!(self.setting_up(), Some((Stage::Relay, ..))) {
            return Some("The relay is being deployed: go on when it is done.".to_owned());
        }
        const OR: &str = "or choose to sell nothing in the single-player game.";
        Some(match (self.stands(Stage::Relay), stands) {
            (Stands::Wrong(fault), _) => {
                format!("{} Deploy the relay again, {OR}", fault.why)
            }
            (_, Standing::OutOfDate) => format!(
                "The relay is out of date: what you sell or a setting has changed since. Deploy it \
                 again, {OR}"
            ),
            _ => format!("Deploy the relay, {OR}"),
        })
    }
}

pub(crate) fn name_of(goods: Goods) -> &'static str {
    match goods {
        Goods::Product => "developer product",
        Goods::Pass => "game pass",
    }
}
