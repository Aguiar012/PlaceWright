//! What a game sells, as its project file says: names and prices are kept on Roblox's
//! platform, and a place file holds none of them.

use placewright_roles::{Money, DEFAULT_CURRENCY, DEFAULT_ROBUX};
use serde_json::{json, Value as Json};
use toml_edit::TableLike;

/// A developer product or a game pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub description: String,
    /// The price as the game's scripts know it; none for one that is not for sale.
    pub robux: Option<u64>,
    /// The asset id of its icon.
    pub icon: Option<u64>,
    /// Whether this is as the wizard fetched it, and not as the developer wrote it: only
    /// such a one is replaced when the wizard fetches again.
    pub fetched: bool,
}

impl Item {
    /// What the player pays for it.
    pub fn price(&self, sales: &Sales) -> Option<Money> {
        Money::of_robux(self.robux?, sales.robux, &sales.currency)
    }
}

/// What a game sells, and what a Robux is worth in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sales {
    /// The currency's code.
    pub currency: String,
    /// The value of one Robux in it.
    pub robux: f64,
    pub products: Vec<Item>,
    pub passes: Vec<Item>,
}

impl Default for Sales {
    fn default() -> Sales {
        Sales {
            currency: DEFAULT_CURRENCY.to_owned(),
            robux: DEFAULT_ROBUX,
            products: Vec::new(),
            passes: Vec::new(),
        }
    }
}

impl Sales {
    /// Reads the `[purchases]` table of a project file, leaving out what is wrong in it:
    /// the packager is who says so.
    pub fn read(table: &dyn TableLike) -> Sales {
        let usual = Sales::default();
        let currency = table.get("currency").and_then(|item| item.as_str());
        let currency = currency.filter(|code| Money::new(0, code).is_some());
        let robux = table.get("robux").and_then(number);
        let items = |key: &str| {
            let list = table.get(key).and_then(|item| item.as_array_of_tables());
            let list = list.into_iter().flatten();
            let read = |one: &toml_edit::Table| {
                let text = |key: &str| one.get(key)?.as_str().map(str::to_owned);
                let whole = |key: &str| u64::try_from(one.get(key)?.as_integer()?).ok();
                Some(Item {
                    id: whole("id")?,
                    name: text("name").unwrap_or_default(),
                    description: text("description").unwrap_or_default(),
                    robux: whole("robux"),
                    icon: whole("icon"),
                    fetched: one.get("fetched").and_then(|item| item.as_bool()) == Some(true),
                })
            };
            list.filter_map(read).collect()
        };
        Sales {
            currency: currency.map_or(usual.currency, str::to_owned),
            robux: robux
                .filter(|robux| is_worth(*robux))
                .unwrap_or(usual.robux),
            products: items("products"),
            passes: items("passes"),
        }
    }

    /// What a pack says of it to both sides, as `MarketplaceService:GetProductInfo` gives
    /// it. Nothing of the provider is in it.
    pub fn details(&self) -> [(&'static str, Json); 3] {
        let list = |items: &[Item], pass: bool| {
            let one = |item: &Item| {
                let mut one = json!({
                    "Name": name_of(item),
                    "Description": item.description,
                    "PriceInRobux": item.robux,
                    "IsForSale": item.robux.is_some(),
                    "IconImageAssetId": item.icon.unwrap_or(0),
                    "ProductType": if pass { "Game Pass" } else { "Developer Product" },
                    "Creator": {
                        "Id": 0, "CreatorTargetId": 0, "CreatorType": "User", "Name": "",
                        "HasVerifiedBadge": false,
                    },
                });
                one[if pass { "TargetId" } else { "ProductId" }] = json!(item.id);
                (item.id.to_string(), one)
            };
            Json::Object(items.iter().map(one).collect())
        };
        let worth = json!({ "Currency": self.currency, "Robux": self.robux });
        [
            ("Products", list(&self.products, false)),
            ("Passes", list(&self.passes, true)),
            ("Purchases", worth),
        ]
    }
}

/// What an item is called: by its id, if it was given no name.
fn name_of(item: &Item) -> String {
    match item.name.trim() {
        "" => item.id.to_string(),
        name => name.to_owned(),
    }
}

/// A number, written with a point or without.
fn number(item: &toml_edit::Item) -> Option<f64> {
    let whole = item.as_integer().map(|whole| whole as f64);
    item.as_float().or(whole)
}

/// Whether one Robux may be worth so much.
fn is_worth(robux: f64) -> bool {
    robux.is_finite() && robux > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_project_sells_is_read_and_told() {
        let text = "currency = \"EUR\"\nrobux = 1\n[[products]]\nid = 7\nname = \"Coins\"\n\
                    robux = 300\nicon = 9\nfetched = true\n[[passes]]\nid = 8\n[[passes]]\nname = \"no id\"\n";
        let document: toml_edit::DocumentMut = text.parse().unwrap();
        let sales = Sales::read(document.as_table());
        assert_eq!((sales.currency.as_str(), sales.robux), ("EUR", 1.0));
        assert_eq!((sales.products.len(), sales.passes.len()), (1, 1));
        let price = sales.products[0].price(&sales).unwrap();
        assert_eq!(price.to_string(), "€300.00");
        assert_eq!(sales.passes[0].price(&sales), None);
        let [(_, products), (_, passes), (_, worth)] = sales.details();
        assert_eq!(products["7"]["PriceInRobux"], 300);
        assert_eq!(products["7"]["ProductId"], 7);
        assert_eq!(products["7"]["IconImageAssetId"], 9);
        assert!(sales.products[0].fetched && !sales.passes[0].fetched);
        assert_eq!(passes["8"]["IsForSale"], false);
        assert_eq!(passes["8"]["Name"], "8");
        assert_eq!(worth["Currency"], "EUR");
        let wrong: toml_edit::DocumentMut = "currency = \"XX\"\nrobux = -1".parse().unwrap();
        assert_eq!(Sales::read(wrong.as_table()), Sales::default());
    }
}
