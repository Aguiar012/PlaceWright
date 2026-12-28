//! The interface every payment provider is behind, and the list of them.

use std::collections::BTreeMap;

use placewright_roles::{Begun, Bill, Money, OrderId};

use crate::paypal::PayPal;

/// The provider of a game that names none.
pub const DEFAULT_PROVIDER: &str = "paypal";

/// What the developer gave a provider, by [`Field::key`].
pub type Settings = BTreeMap<String, String>;

/// One thing a provider needs of the developer: a text in the project file, and a box in
/// the wizard.
pub struct Field {
    /// Its key in the provider's table of the project file.
    pub key: &'static str,
    /// What the wizard calls it.
    pub label: &'static str,
    /// An example, shown in the box while it is empty.
    pub hint: &'static str,
    /// What it is for.
    pub help: &'static str,
    /// Whether a text will do, and if not why, as the end of `it ...`.
    pub check: fn(&str) -> Result<(), String>,
}

/// Asks a provider's own servers. Each call waits for its answer, on a thread that may.
pub trait Asks: Send + Sync {
    /// The answer to a form.
    fn post(&self, address: &str, form: &str) -> Result<String, String>;
}

/// What a provider's notification comes to, once the provider itself has said it is its
/// own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirmed {
    /// The money came to the developer.
    Paid {
        order: OrderId,
        amount: Money,
        /// The provider's name for the payment.
        payment: String,
    },
    /// It is true or it is false, but it says of no money that came: why, for the log.
    Nothing(String),
}

/// The provider could not be asked now, so it is to send its notification again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsure(pub String);

/// A service that takes players' money.
pub trait Provider: Send + Sync {
    /// Its name in the project file, of small letters.
    fn name(&self) -> &'static str;

    /// Its name as people know it.
    fn title(&self) -> &'static str;

    fn fields(&self) -> &'static [Field];

    /// Whether it takes a currency, by its code.
    fn takes(&self, currency: &str) -> bool;

    /// Begins the payment of an order. The provider is to tell of it at `notify`.
    fn begin(&self, settings: &Settings, bill: &Bill, notify: &str) -> Result<Begun, String>;

    /// The order a notification says it is about, before anyone has checked that it is
    /// the provider's. One that names no order waiting for its money is not looked into.
    fn names(&self, body: &str) -> Option<OrderId>;

    /// Checks with the provider that a notification is its own and is for this developer,
    /// and says what it means.
    fn confirm(
        &self,
        settings: &Settings,
        body: &str,
        asks: &dyn Asks,
    ) -> Result<Confirmed, Unsure>;
}

/// The providers a game may choose.
pub fn providers() -> &'static [&'static dyn Provider] {
    &[&PayPal]
}

/// The provider of that name.
pub fn provider(name: &str) -> Option<&'static dyn Provider> {
    let mut all = providers().iter().copied();
    all.find(|provider| provider.name() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_can_be_chosen_by_its_name() {
        assert!(provider(DEFAULT_PROVIDER).is_some());
        assert!(provider("nobody").is_none());
        for one in providers() {
            assert_eq!(provider(one.name()).map(Provider::name), Some(one.name()));
            assert!(one.name().bytes().all(|byte| byte.is_ascii_lowercase()));
            assert!(one.takes(placewright_roles::DEFAULT_CURRENCY));
            for field in one.fields() {
                assert!((field.check)(field.hint).is_ok(), "{}", field.hint);
            }
        }
    }
}
