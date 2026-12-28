//! What the game sells and how its players pay, as the Game step asks: the products and
//! passes the scripts name, what the service that keeps them says of each, and what the
//! developer says in its stead. The list is the project file's own.

use std::collections::{BTreeMap, BTreeSet};

use placewright_download::{look_up, why_not, Answer, Details, Fetching, Lookup};
use placewright_packager::place_ids::check_id;
use placewright_packager::project::{check_currency, check_worth, Purchases, MOST_SALE_NAME};
use placewright_packager::purchases::{self, Evidence};
use placewright_payments::{Item, Provider};
use placewright_roles::Goods;

use super::{capitalise, Notice, Wizard};

/// One of what the game sells: its kind and its id.
pub type Sold = (Goods, u64);

/// How looking one up stands, since the project was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookUp {
    Asking,
    Came,
    /// Why it could not be, in words.
    Failed(String),
}

/// The section's state, beside the project.
#[derive(Default)]
pub(super) struct Shop {
    found: Evidence,
    stands: BTreeMap<Sold, LookUp>,
    running: Option<Fetching<Answer>>,
    /// What the run going may write over: one edited meanwhile is the developer's.
    may: BTreeSet<Sold>,
    /// How many the run asked for, and how many of them have come or failed.
    run: (usize, usize),
    /// The id being typed, and what it is of.
    typed: Option<(Goods, String)>,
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

    /// The section for another project.
    pub(super) fn close_shop(&mut self) {
        self.shop = Shop::default();
    }

    fn set_purchases(&mut self, change: impl FnOnce(&mut Purchases)) {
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
    }

    /// What the provider is told, by its field's key; empty for nothing. What will not do
    /// is kept, and stops the step with the provider's words.
    pub fn set_provider_field(&mut self, key: &str, given: &str) {
        let given = given.trim();
        self.set_purchases(|purchases| {
            if given.is_empty() {
                purchases.settings.remove(key);
            } else {
                purchases.settings.insert(key.to_owned(), given.to_owned());
            }
        });
    }

    /// The currency players pay in, by its code, and what one Robux is worth in it.
    pub fn set_robux_value(&mut self, currency: &str, robux: f64) {
        self.set_purchases(|purchases| {
            purchases.sales.currency = currency.to_owned();
            purchases.sales.robux = robux;
        });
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
                Answer::Failed(goods, id, why) => {
                    ((goods, id), LookUp::Failed(why_not(goods, &why)))
                }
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
            let failed = |stands: &&LookUp| matches!(stands, LookUp::Failed(_));
            match stands.values().filter(failed).count() {
                0 if self.shop.run.0 < self.shop.run.1 => {}
                0 => self.done("Product details fetched.".to_owned()),
                failed => {
                    self.notice = Some(Notice::Refused(format!(
                        "{failed} of the products and passes could not be looked up: each says \
                         why. Fetch again, or type the details yourself."
                    )));
                }
            }
            // An icon is an asset like any other.
            let _ = self.look_at_assets();
        }
        self.shop.running.is_some()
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

    /// What stops the step: what is wrong in what was given. What is not given yet stops
    /// nothing, and the section says what it is.
    pub(super) fn purchases_problem(&self) -> Option<String> {
        let purchases = &self.project.purchases;
        let provider = purchases.provider();
        let wrong = provider.fields().iter().find_map(|field| {
            let given = purchases.settings.get(field.key)?;
            let why = (field.check)(given).err()?;
            Some(format!("The {} {why}.", field.label))
        });
        wrong
            .or_else(|| {
                check_currency(provider, &purchases.sales.currency)
                    .err()
                    .map(|why| capitalise(&why))
            })
            .or_else(|| {
                let why = check_worth(purchases.sales.robux).err()?;
                Some(capitalise(why))
            })
    }
}

pub(crate) fn name_of(goods: Goods) -> &'static str {
    match goods {
        Goods::Product => "developer product",
        Goods::Pass => "game pass",
    }
}
