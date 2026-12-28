//! The table `[purchases]`: how players pay, what a Robux is worth, and what the game
//! sells. What a provider needs of the developer is the provider's own to say, in
//! `placewright_payments`; here its settings are checked and kept as it declares them.

use std::fmt;

use placewright_payments::{
    env_var, provider, providers, Field, Item as Sale, Provider, Relay as Reached, Sales, Settings,
    Use, DEFAULT_PROVIDER,
};
use placewright_roles::{Goods, Money};
use toml_edit::{ArrayOfTables, Item, Table, TableLike};

use super::relay::{self, Relay};
use super::{put, put_ids, put_text, Checker, Note, ProjectError, LARGEST_ID};

/// The most Robux a product or a pass may cost, as on Roblox.
pub const MOST_ROBUX: u64 = 1_000_000_000;

/// The longest name of what is sold, in characters.
pub const MOST_SALE_NAME: usize = 100;

const FIELDS: [(&str, bool); 10] = [
    ("provider", true),
    ("currency", true),
    ("robux", true),
    ("experience", true),
    ("standalone", true),
    ("skipped-products", true),
    ("skipped-passes", true),
    ("products", true),
    ("passes", true),
    ("relay", true),
];
const SALE_FIELDS: [(&str, bool); 6] = [
    ("id", true),
    ("name", true),
    ("description", true),
    ("robux", true),
    ("icon", true),
    ("fetched", true),
];

/// How a game's players buy what it sells.
#[derive(Clone, Debug, PartialEq)]
pub struct Purchases {
    /// The provider that takes their money.
    provider: Chosen,
    /// What the provider was told, by [`Field::key`]; one not given is not in it. Its
    /// secrets are here only while the program runs: the file never has them.
    pub settings: Told,
    pub sales: Sales,
    /// The game's id on Roblox, which its products and passes are looked up by.
    pub experience: Option<u64>,
    /// The products and the passes the scripts name that the developer took off the list.
    pub skipped_products: Vec<u64>,
    pub skipped_passes: Vec<u64>,
    /// Whether a game played on the player's own machine sells anything. One that does not
    /// needs no relay.
    pub sells_alone: bool,
    /// What a game played on the player's own machine sells through.
    pub relay: Relay,
}

/// A provider, which is the one of its name.
#[derive(Clone, Copy)]
struct Chosen(&'static dyn Provider);

impl PartialEq for Chosen {
    fn eq(&self, other: &Chosen) -> bool {
        self.0.name() == other.0.name()
    }
}

impl fmt::Debug for Chosen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.name())
    }
}

/// What a provider was told, printed by its keys alone, as some of it is secret.
#[derive(Clone, Default, PartialEq)]
pub struct Told(pub Settings);

impl std::ops::Deref for Told {
    type Target = Settings;
    fn deref(&self) -> &Settings {
        &self.0
    }
}

impl std::ops::DerefMut for Told {
    fn deref_mut(&mut self) -> &mut Settings {
        &mut self.0
    }
}

impl fmt::Debug for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Default for Purchases {
    fn default() -> Purchases {
        Purchases {
            provider: Chosen(provider(DEFAULT_PROVIDER).unwrap_or(providers()[0])),
            settings: Told::default(),
            sales: Sales::default(),
            experience: None,
            skipped_products: Vec::new(),
            skipped_passes: Vec::new(),
            sells_alone: true,
            relay: Relay::default(),
        }
    }
}

impl Purchases {
    /// Those of a project's ways of playing that the game sells in.
    pub fn sells_in(&self, mut uses: Vec<Use>) -> Vec<Use> {
        uses.retain(|how| *how != Use::Alone || self.sells_alone);
        uses
    }

    /// The relay that a game played alone is built with.
    pub fn relay_used(&self) -> Option<&Reached> {
        self.relay.at.as_ref().filter(|_| self.sells_alone)
    }

    pub fn provider(&self) -> &'static dyn Provider {
        self.provider.0
    }

    /// Chooses another provider, with none of its settings given yet.
    pub fn set_provider(&mut self, chosen: &'static dyn Provider) {
        let chosen = Chosen(chosen);
        if self.provider != chosen {
            self.provider = chosen;
            self.settings.clear();
        }
    }

    /// The products, or the passes, on the list.
    pub fn items(&self, goods: Goods) -> &Vec<Sale> {
        match goods {
            Goods::Product => &self.sales.products,
            Goods::Pass => &self.sales.passes,
        }
    }

    pub fn items_mut(&mut self, goods: Goods) -> &mut Vec<Sale> {
        match goods {
            Goods::Product => &mut self.sales.products,
            Goods::Pass => &mut self.sales.passes,
        }
    }

    /// The ids taken off the list.
    pub fn skipped_mut(&mut self, goods: Goods) -> &mut Vec<u64> {
        match goods {
            Goods::Product => &mut self.skipped_products,
            Goods::Pass => &mut self.skipped_passes,
        }
    }

    pub fn skipped(&self, goods: Goods) -> &[u64] {
        match goods {
            Goods::Product => &self.skipped_products,
            Goods::Pass => &self.skipped_passes,
        }
    }

    /// What the provider needs for a game played in these ways.
    pub fn fields(&self, uses: &[Use]) -> impl Iterator<Item = &'static Field> {
        let uses = uses.to_vec();
        let fields = self.provider().fields().iter();
        fields.filter(move |field| field.is_for(&uses))
    }

    /// Those of [`fields`](Self::fields) that are not given, or will not do.
    pub fn missing_fields(&self, uses: &[Use]) -> Vec<&'static Field> {
        let fails = |field: &&'static Field| {
            let given = field.given(&self.settings);
            given.is_none_or(|given| (field.check)(given).is_err())
        };
        self.fields(uses).filter(fails).collect()
    }

    /// Takes each secret that is not given yet from `var`, by the name [`env_var`] gives:
    /// the project file never has them.
    pub fn take_secrets(&mut self, var: impl Fn(&str) -> Option<String>) {
        let provider = self.provider();
        for field in provider.fields().iter().filter(|field| field.secret) {
            if self.settings.contains_key(field.key) {
                continue;
            }
            let given = var(&env_var(provider, field)).map(|given| given.trim().to_owned());
            if let Some(given) = given.filter(|given| !given.is_empty()) {
                self.settings.insert(field.key.to_owned(), given);
            }
        }
    }
}

/// Whether a provider takes a currency: why not, if it does not.
pub fn check_currency(provider: &dyn Provider, currency: &str) -> Result<(), String> {
    let taken = |code: &&str| provider.takes(code);
    if Money::currencies().any(|code| code == currency && taken(&code)) {
        return Ok(());
    }
    let all: Vec<_> = Money::currencies().filter(taken).collect();
    Err(format!(
        "purchases.currency must be one {} takes, by its code: {}",
        provider.title(),
        all.join(", ")
    ))
}

/// Whether one Robux may be worth so much: why not, if it may not.
pub fn check_worth(robux: f64) -> Result<(), &'static str> {
    if robux.is_finite() && robux > 0.0 && robux <= 1_000_000.0 {
        return Ok(());
    }
    Err("purchases.robux must be what one Robux is worth, a number above 0, as robux = 0.01")
}

impl Checker<'_> {
    pub(super) fn purchases(
        &self,
        root: &dyn TableLike,
        notes: &mut Vec<Note>,
    ) -> Result<Purchases, ProjectError> {
        let mut purchases = Purchases::default();
        let within = "purchases";
        let Some(table) = self.table(root, within, false)? else {
            return Ok(purchases);
        };
        // Each provider has a table of its own.
        let mut known = FIELDS.to_vec();
        known.extend(providers().iter().map(|one| (one.name(), true)));
        self.note_fields(table, "purchases.", &known, notes);
        let names: Vec<_> = providers().iter().map(|one| one.name()).collect();
        let how = format!(
            "one of these: {}, as provider = \"{DEFAULT_PROVIDER}\"",
            names.join(", ")
        );
        if let Some(name) = self.string(table, within, "provider", &how)? {
            let Some(chosen) = provider(&name) else {
                let why = format!("purchases.provider must be {how}");
                return Err(self.error(self.value_line(table, "provider"), &why));
            };
            purchases.set_provider(chosen);
        }
        let chosen = purchases.provider();
        let own = format!("{within}.{}", chosen.name());
        if let Some(settings) = self.table(table, chosen.name(), false)? {
            let fields: Vec<_> = chosen.fields().iter().map(|one| (one.key, true)).collect();
            self.note_fields(settings, &format!("{own}."), &fields, notes);
            for field in chosen.fields() {
                if field.secret && settings.contains_key(field.key) {
                    let why = format!(
                        "{own}.{} may not be in this file, which others may come to have. Take \
                         it out, and give it in the wizard, or as {} when you build",
                        field.key,
                        env_var(chosen, field)
                    );
                    return Err(self.error(self.value_line(settings, field.key), &why));
                }
                let how = format!("{} = \"{}\"", field.key, field.hint);
                let given = self.string(settings, &own, field.key, &how)?;
                let Some(given) = given.filter(|given| !given.is_empty()) else {
                    continue;
                };
                if let Err(why) = (field.check)(&given) {
                    let why = format!("{own}.{} {why}", field.key);
                    return Err(self.error(self.value_line(settings, field.key), &why));
                }
                purchases.settings.insert(field.key.to_owned(), given);
            }
        }
        let sales = &mut purchases.sales;
        let how = "a currency's code, as currency = \"USD\"";
        if let Some(currency) = self.string(table, within, "currency", how)? {
            check_currency(chosen, &currency)
                .map_err(|why| self.error(self.value_line(table, "currency"), &why))?;
            sales.currency = currency;
        }
        if let Some(item) = table.get("robux") {
            let whole = item.as_integer().map(|whole| whole as f64);
            let worth = item.as_float().or(whole).unwrap_or(0.0);
            check_worth(worth).map_err(|why| self.error(self.value_line(table, "robux"), why))?;
            sales.robux = worth;
        }
        sales.products = self.sales(table, "products", notes)?;
        sales.passes = self.sales(table, "passes", notes)?;
        purchases.experience = self.integer(table, within, "experience", 1, LARGEST_ID)?;
        purchases.skipped_products = self.ids(table, within, "skipped-products")?;
        purchases.skipped_passes = self.ids(table, within, "skipped-passes")?;
        purchases.sells_alone = self.boolean(table, within, "standalone")?.unwrap_or(true);
        purchases.relay = self.relay(table, notes)?;
        Ok(purchases)
    }

    /// The `[[purchases.products]]` or `[[purchases.passes]]` entries.
    fn sales(
        &self,
        table: &dyn TableLike,
        list: &str,
        notes: &mut Vec<Note>,
    ) -> Result<Vec<Sale>, ProjectError> {
        let within = format!("purchases.{list}");
        let Some(item) = table.get(list) else {
            return Ok(Vec::new());
        };
        let Some(array) = item.as_array_of_tables() else {
            let why = format!(
                "{within} must be a list of tables, each written [[{within}]] on a line of its own"
            );
            return Err(self.error(self.value_line(table, list), &why));
        };
        let mut sales: Vec<Sale> = Vec::new();
        for one in array {
            self.note_fields(one, &format!("{within}."), &SALE_FIELDS, notes);
            let id = self.integer(one, &within, "id", 1, LARGEST_ID)?;
            let id = id.ok_or_else(|| {
                let why = "this has no id. Give it the one the game's scripts sell it by, as \
                           id = 123456";
                self.error(self.line(one.span()), why)
            })?;
            if sales.iter().any(|sale| sale.id == id) {
                let why = format!("two of [[{within}]] have the id {id}. Keep one of them");
                return Err(self.error(self.value_line(one, "id"), &why));
            }
            let text = |field: &str| {
                let how = format!("{field} = \"100 coins\"");
                self.string(one, &within, field, &how)
                    .map(Option::unwrap_or_default)
            };
            let name = text("name")?;
            if name.chars().count() > MOST_SALE_NAME {
                let why = format!("{within}.name may have {MOST_SALE_NAME} characters at most");
                return Err(self.error(self.value_line(one, "name"), &why));
            }
            sales.push(Sale {
                id,
                name,
                description: text("description")?,
                robux: self.integer(one, &within, "robux", 1, MOST_ROBUX)?,
                icon: self.integer(one, &within, "icon", 1, LARGEST_ID)?,
                fetched: self.boolean(one, &within, "fetched")?.unwrap_or_default(),
            });
        }
        Ok(sales)
    }
}

/// Writes the table, if it says anything or was there.
pub(super) fn write(root: &mut Table, purchases: &Purchases) {
    let usual = Purchases::default();
    // A secret given is not said here, so it is no reason for a table.
    let mut open = purchases.clone();
    let secret = |fields: &[Field], key: &str| {
        let mut fields = fields.iter();
        fields.any(|field| field.secret && field.key == key)
    };
    let (own, host) = (
        purchases.provider().fields(),
        purchases.relay.host().fields(),
    );
    open.settings.retain(|key, _| !secret(own, key));
    open.relay.told.retain(|key, _| !secret(host, key));
    if !root.contains_key("purchases") && open == usual {
        return;
    }
    let table = root.entry("purchases").or_insert_with(toml_edit::table);
    let Some(table) = table.as_table_like_mut() else {
        return;
    };
    let name = purchases.provider().name();
    // Always said, so that the file reads by itself.
    put(table, "provider", false, name.into());
    let sales = &purchases.sales;
    put(table, "currency", false, sales.currency.as_str().into());
    put(table, "robux", false, sales.robux.into());
    match purchases.experience {
        Some(id) => put(table, "experience", false, (id as i64).into()),
        None => drop(table.remove("experience")),
    }
    // Said only where it is not so, or was said before.
    if !purchases.sells_alone || table.contains_key("standalone") {
        put(table, "standalone", false, purchases.sells_alone.into());
    }
    put_ids(table, "skipped-products", &purchases.skipped_products);
    put_ids(table, "skipped-passes", &purchases.skipped_passes);
    let fields = || purchases.provider().fields().iter().filter(|f| !f.secret);
    if table.contains_key(name) || fields().any(|f| purchases.settings.contains_key(f.key)) {
        let own = table.entry(name).or_insert_with(toml_edit::table);
        if let Some(own) = own.as_table_like_mut() {
            for field in fields() {
                let given = purchases.settings.get(field.key);
                put_text(own, field.key, given.map(String::as_str));
            }
        }
    }
    relay::write(table, &purchases.relay);
    write_sales(table, "products", &sales.products);
    write_sales(table, "passes", &sales.passes);
}

fn write_sales(table: &mut dyn TableLike, list: &str, sales: &[Sale]) {
    if sales.is_empty() {
        table.remove(list);
        return;
    }
    let array = table
        .entry(list)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    let Some(array) = array.as_array_of_tables_mut() else {
        return;
    };
    let id_of = |one: &Table| {
        let id = one.get("id").and_then(Item::as_integer);
        id.and_then(|id| u64::try_from(id).ok())
    };
    // One still sold keeps the comments in it.
    array.retain(|one| sales.iter().any(|sale| id_of(one) == Some(sale.id)));
    for sale in sales {
        let at = array.iter().position(|one| id_of(one) == Some(sale.id));
        let at = at.unwrap_or_else(|| {
            array.push(Table::new());
            array.len() - 1
        });
        let Some(one) = array.get_mut(at) else {
            continue;
        };
        put(one, "id", false, (sale.id as i64).into());
        let some = |text: &'_ str| (!text.is_empty()).then(|| text.to_owned());
        put_text(one, "name", some(&sale.name).as_deref());
        put_text(one, "description", some(&sale.description).as_deref());
        match sale.robux {
            Some(robux) => put(one, "robux", false, (robux as i64).into()),
            None => drop(one.remove("robux")),
        }
        match sale.icon {
            Some(icon) => put(one, "icon", false, (icon as i64).into()),
            None => drop(one.remove("icon")),
        }
        if sale.fetched {
            put(one, "fetched", false, true.into());
        } else {
            one.remove("fetched");
        }
    }
}
