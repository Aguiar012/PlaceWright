//! A game server's way to whoever takes the players' money, which may be another for each
//! player. It is asked, and polled for the answers: the providers are somewhere on the
//! internet.

use super::ledger::{Goods, Order, OrderId};
use super::money::Money;
use super::platform::Platform;

/// How a player can pay for something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The name of the provider the player pays through.
    pub through: String,
    /// For a provider that sells by a store of the player's device, the store's own name for
    /// the product: the price is then the store's, and only the device can tell it.
    pub product: Option<String>,
}

/// What a payment provider is told of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bill {
    /// The provider it is paid through, by [`Offer::through`].
    pub through: String,
    pub order: OrderId,
    pub goods: Goods,
    /// The id of the product or the pass.
    pub item: i64,
    /// What is bought, in the words of the game.
    pub name: String,
    /// What it comes to by the game's own list. A store of the player's device asks its own
    /// price.
    pub amount: Money,
    /// The address the player's browser goes to once they are done on the provider's page,
    /// if there is one.
    pub back: Option<String>,
}

/// How a payment begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Begun {
    Page {
        /// Where the player pays.
        address: String,
        /// The provider's own name for the payment, to ask after it by.
        payment: String,
    },
    /// The player pays in the store of their device, which is asked for the product. What
    /// the device then hands in is [`Order::token`].
    Store {
        /// The store's own name for the product.
        product: String,
        /// What the store is told of who buys, with no word of who they are: it is kept with
        /// the purchase, beside the order's own [`unique`](OrderId::unique).
        account: String,
    },
    /// There is nothing to pay: the order is paid as soon as it is made.
    Paid,
}

/// How a payment that has begun stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Looked {
    /// The player has not agreed to pay, and still may.
    Waiting,
    /// The player has paid, and the money is not with the developer yet.
    Coming,
    /// The money is the developer's.
    Paid {
        /// How much; `None` from a store that asks its own price.
        amount: Option<Money>,
        /// The provider's name for what was taken.
        receipt: String,
        /// Whether the provider says that no real money was, as the player is one who tests.
        is_test: bool,
    },
    /// The player has paid in the store of their device, and there is no server that may finish
    /// the purchase with the store: the device has to. Once it says that it has, this is as
    /// paid. A game played alone is the only one that goes by the device's word so far.
    ToFinish { receipt: String },
    /// It will never be paid, and nothing was taken: why, for the log.
    Over(String),
    /// What the player's device handed in is no purchase of this order, such as one of another
    /// player's or one that was used before: why, for the log. The order waits for its own.
    NotIts(String),
    /// The provider could not be asked now: why, for the log.
    Unknown(String),
}

/// An answer of the provider's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Begun(OrderId, Result<Begun, String>),
    Looked(OrderId, Looked),
}

/// Has the providers the game chose begin payments, and take them once players agree. Each
/// call is answered by [`poll`](Self::poll), later.
pub trait Checkout {
    /// A part of an order's id that no other order has.
    fn unique(&mut self) -> String;

    /// How a player on this platform can pay for something; `None` where nothing can be
    /// bought.
    fn offer(&self, platform: Platform, goods: Goods, item: i64) -> Option<Offer>;

    /// Begins the payment of an order that is written down. The same order begun twice is
    /// one payment.
    fn begin(&mut self, bill: &Bill);

    /// Asks how the payment of an order that has begun stands, and takes the money if the
    /// player has agreed. It is taken once, however often this is asked.
    fn look(&mut self, id: &OrderId, order: &Order);

    /// The answers that have come.
    fn poll(&mut self) -> Vec<Heard>;

    /// Whether nobody is charged, which the player is told.
    fn is_test(&self) -> bool {
        false
    }
}
