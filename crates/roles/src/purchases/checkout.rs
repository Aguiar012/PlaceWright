//! A game server's way to whoever takes the players' money.

use super::ledger::OrderId;
use super::money::Money;

/// What a payment provider is told of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bill {
    pub order: OrderId,
    /// What is bought, in the words of the game.
    pub name: String,
    pub amount: Money,
}

/// How a payment begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Begun {
    /// The player pays at this address. That the money came is told to the coordinator,
    /// which writes it in the order.
    Page(String),
    /// There is nothing to pay: the order is paid as soon as it is made.
    Paid,
}

/// Begins payments with the provider the game chose. It says nothing of whether a player
/// has paid: that is in the order alone.
pub trait Checkout {
    /// A part of an order's id that no other order has.
    fn unique(&mut self) -> String;

    /// Begins the payment of an order that is written down.
    fn begin(&mut self, bill: &Bill) -> Result<Begun, String>;

    /// Whether nobody is charged, which the player is told.
    fn is_test(&self) -> bool {
        false
    }
}
