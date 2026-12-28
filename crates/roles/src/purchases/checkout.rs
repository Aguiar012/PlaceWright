//! A game server's way to whoever takes the players' money. It is asked, and polled for
//! the answers: the provider is somewhere on the internet.

use super::ledger::{Goods, Order, OrderId};
use super::money::Money;

/// What a payment provider is told of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bill {
    pub order: OrderId,
    pub goods: Goods,
    /// The id of the product or the pass.
    pub item: i64,
    /// What is bought, in the words of the game.
    pub name: String,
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
        amount: Money,
        /// The provider's name for what was taken.
        receipt: String,
    },
    /// It will never be paid, and nothing was taken: why, for the log.
    Over(String),
    /// The provider could not be asked now: why, for the log.
    Unknown(String),
}

/// An answer of the provider's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Begun(OrderId, Result<Begun, String>),
    Looked(OrderId, Looked),
}

/// Has the provider the game chose begin payments, and take them once players agree. Each
/// call is answered by [`poll`](Self::poll), later.
pub trait Checkout {
    /// A part of an order's id that no other order has.
    fn unique(&mut self) -> String;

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
