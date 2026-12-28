//! The orders of a game's players and what they own, as they are kept in the game's data
//! store, where the game server that makes an order and the coordinator that hears of its
//! payment both reach them.
//!
//! An order is written before its payment begins. Whoever hears from the provider marks it
//! paid; the game server gives what it is for and then removes it. So what was paid for
//! and not given is there, whatever stops in between.

use std::fmt;

use super::money::Money;
use crate::{DataKey, GameId};

/// The store they are kept in. Its name is longer than a script may give one, so no script
/// can open it.
pub const LEDGER: &str = "placewright: what the players of this game have ordered and own";

const ORDERS: &str = "orders";
const PASSES: &str = "passes";

/// How long an order nobody has paid for is kept: 30 days, in milliseconds.
pub const UNPAID_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Names an order among all those of every game: `game/user/unique`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrderId {
    pub game: GameId,
    pub user: i64,
    pub unique: String,
}

impl fmt::Display for OrderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}/{}", self.game.0, self.user, self.unique)
    }
}

impl OrderId {
    /// Reads an id as it is written.
    pub fn parse(text: &str) -> Option<OrderId> {
        let mut parts = text.split('/');
        let game = GameId(parts.next()?.parse().ok()?);
        let user = parts.next()?.parse().ok()?;
        let unique = parts.next().filter(|unique| !unique.is_empty())?;
        let plain = unique.len() <= 64 && unique.bytes().all(|b| b.is_ascii_alphanumeric());
        (plain && parts.next().is_none()).then(|| OrderId {
            game,
            user,
            unique: unique.to_owned(),
        })
    }

    /// The id of the order a key of [`orders_of`] lists.
    pub fn of_key(game: GameId, key: &str) -> Option<OrderId> {
        OrderId::parse(&format!("{}/{key}", game.0))
    }

    /// Where the order is kept.
    pub fn key(&self) -> DataKey {
        let key = format!("{}/{}", self.user, self.unique);
        DataKey::new(self.game, LEDGER, ORDERS, key)
    }
}

/// The scope the orders are in, and how the keys of one user's begin.
pub fn orders_of(user: i64) -> (&'static str, String) {
    (ORDERS, format!("{user}/"))
}

/// Where it is kept that a user owns a pass.
pub fn pass_key(game: GameId, user: i64, pass: i64) -> DataKey {
    DataKey::new(game, LEDGER, PASSES, format!("{user}/{pass}"))
}

/// What is sold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Goods {
    /// A developer product, which may be bought again and again.
    Product,
    /// A game pass, which is owned from then on.
    Pass,
}

/// One order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub goods: Goods,
    /// The id of the product or the pass.
    pub item: i64,
    /// Its price as the game's scripts know it.
    pub robux: u64,
    /// What the player is asked to pay.
    pub amount: Money,
    /// The place it was ordered in.
    pub place: u64,
    pub made_ms: u64,
    /// The provider's name for the payment, once it has come.
    pub paid: Option<String>,
}

impl Order {
    /// The order as it is kept.
    pub fn write(&self) -> Vec<u8> {
        let goods = match self.goods {
            Goods::Product => "product",
            Goods::Pass => "pass",
        };
        let paid = self.paid.as_ref();
        let paid = paid.map(|payment| payment.replace(char::is_control, " "));
        let mut text = format!(
            "1\t{goods}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.item,
            self.robux,
            self.amount.parts,
            self.amount.currency(),
            self.place,
            self.made_ms,
        );
        if let Some(paid) = paid {
            text += "\t";
            text += &paid;
        }
        text.into_bytes()
    }

    /// Reads one that is kept.
    pub fn read(bytes: &[u8]) -> Option<Order> {
        let mut parts = std::str::from_utf8(bytes).ok()?.split('\t');
        if parts.next()? != "1" {
            return None;
        }
        let goods = match parts.next()? {
            "product" => Goods::Product,
            "pass" => Goods::Pass,
            _ => return None,
        };
        let item = parts.next()?.parse().ok()?;
        let robux = parts.next()?.parse().ok()?;
        let amount = parts.next()?.parse().ok()?;
        Some(Order {
            goods,
            item,
            robux,
            amount: Money::new(amount, parts.next()?)?,
            place: parts.next()?.parse().ok()?,
            made_ms: parts.next()?.parse().ok()?,
            paid: parts.next().map(str::to_owned),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_is_read_as_it_was_written() {
        let mut order = Order {
            goods: Goods::Product,
            item: 71,
            robux: 300,
            amount: Money::new(300, "USD").unwrap(),
            place: 1,
            made_ms: 5,
            paid: None,
        };
        assert_eq!(Order::read(&order.write()), Some(order.clone()));
        order.goods = Goods::Pass;
        order.paid = Some("9AB\t1".to_owned());
        let read = Order::read(&order.write()).unwrap();
        assert_eq!(read.paid.as_deref(), Some("9AB 1"));
        assert_eq!(Order::read(b"2\tpass"), None);
        assert_eq!(Order::read(b""), None);
    }

    #[test]
    fn an_order_is_found_by_its_id_alone() {
        let id = OrderId {
            game: GameId(9),
            user: -4,
            unique: "ab12".to_owned(),
        };
        assert_eq!(OrderId::parse(&id.to_string()), Some(id.clone()));
        let (scope, prefix) = orders_of(-4);
        let key = id.key();
        assert_eq!(key.scope, scope);
        assert!(key.key.starts_with(&prefix));
        assert_eq!(OrderId::of_key(GameId(9), &key.key), Some(id));
        for wrong in ["", "9/4", "9/4/", "9/4/a/b", "9/x/a", "9/4/a-b", "9/4/../a"] {
            assert_eq!(OrderId::parse(wrong), None, "{wrong}");
        }
        // More than a script may name a store.
        assert!(LEDGER.chars().count() > 50);
    }
}
