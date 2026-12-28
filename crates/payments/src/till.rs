//! The provider a game chose, with its settings, as a running game has it: read from a
//! file beside the server's own settings, which no client is ever given.

use placewright_roles::{hex, Begun, Bill, Checkout};
use toml_edit::{DocumentMut, Item, Table};

use crate::{provider, Provider, Settings};

/// The paths of the coordinator's that providers send their notifications to, each ending
/// in the provider's name.
pub const NOTIFY: &str = "/v1/payments/";

/// The path one provider sends its notifications to.
pub fn notify_path(provider: &str) -> String {
    format!("{NOTIFY}{provider}")
}

/// The provider, its settings, and the address its notifications reach the coordinator at.
#[derive(Clone)]
pub struct Till {
    provider: &'static dyn Provider,
    settings: Settings,
    /// As `https://play.example.com`, with no slash at its end.
    address: String,
}

impl Till {
    pub fn new(provider: &'static dyn Provider, settings: Settings, address: &str) -> Till {
        Till {
            provider,
            settings,
            address: address.trim_end_matches('/').to_owned(),
        }
    }

    pub fn provider(&self) -> &'static dyn Provider {
        self.provider
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Reads a file: the provider's name, `address`, and a table of the provider's name
    /// with its settings.
    pub fn read(text: &str) -> Result<Till, String> {
        let document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
            format!("it is not TOML: {}", error.message())
        })?;
        let text = |item: Option<&Item>| item.and_then(Item::as_str).map(str::to_owned);
        let name = text(document.get("provider")).ok_or("it names no `provider`")?;
        let provider =
            provider(&name).ok_or_else(|| format!("there is no payment provider `{name}`"))?;
        let address = text(document.get("address")).unwrap_or_default();
        let is_reached = address
            .split_once("://")
            .is_some_and(|(scheme, host)| matches!(scheme, "http" | "https") && !host.is_empty());
        if !is_reached {
            return Err(format!(
                "`address` must be where {} reaches the coordinator, as \
                 https://play.example.com",
                provider.title()
            ));
        }
        let mut settings = Settings::new();
        for field in provider.fields() {
            let given = document.get(&name).and_then(|table| table.get(field.key));
            let given = text(given).unwrap_or_default();
            (field.check)(&given).map_err(|why| format!("`{name}.{}` {why}", field.key))?;
            settings.insert(field.key.to_owned(), given);
        }
        Ok(Till::new(provider, settings, &address))
    }

    /// The file [`read`](Self::read) reads.
    pub fn write(&self) -> String {
        let mut document = DocumentMut::new();
        document["provider"] = toml_edit::value(self.provider.name());
        document["address"] = toml_edit::value(&self.address);
        let mut table = Table::new();
        for (key, value) in &self.settings {
            table[key.as_str()] = toml_edit::value(value);
        }
        document[self.provider.name()] = Item::Table(table);
        document.to_string()
    }
}

/// A part of an order's id: 128 random bits.
fn unique() -> String {
    let mut bytes = [0; 16];
    // The system's own source, which does not fail on a machine that runs.
    let _ = getrandom::fill(&mut bytes);
    hex::encode(&bytes)
}

impl Checkout for Till {
    fn unique(&mut self) -> String {
        unique()
    }

    fn begin(&mut self, bill: &Bill) -> Result<Begun, String> {
        let notify = format!("{}{}", self.address, notify_path(self.provider.name()));
        self.provider.begin(&self.settings, bill, &notify)
    }
}

/// Purchases nobody is charged for, for a place played from its file, as Studio has them.
pub struct Practice;

impl Checkout for Practice {
    fn unique(&mut self) -> String {
        unique()
    }

    fn begin(&mut self, _: &Bill) -> Result<Begun, String> {
        Ok(Begun::Paid)
    }

    fn is_test(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_till_is_read_as_it_was_written() {
        let settings = Settings::from([("email".to_owned(), "a@b.example".to_owned())]);
        let provider = provider("paypal").unwrap();
        let till = Till::new(provider, settings, "https://play.example.com/");
        let read = Till::read(&till.write()).unwrap();
        assert_eq!(read.provider().name(), "paypal");
        assert_eq!(read.settings(), till.settings());
        assert_eq!(read.address, "https://play.example.com");
        for (from, to, says) in [
            ("paypal", "other", "no payment provider `other`"),
            ("a@b.example", "a", "`paypal.email` must be an email"),
            ("https://play.example.com", "", "`address` must be"),
            ("provider", "it", "names no `provider`"),
        ] {
            let why = Till::read(&till.write().replace(from, to)).err().unwrap();
            assert!(why.contains(says), "{why}");
        }
        assert_ne!(unique(), unique());
        assert_eq!(unique().len(), 32);
    }
}
