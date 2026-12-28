//! The provider a game chose, with its settings, as a hosted game has it: read from a file
//! beside the server's own settings, which no client is ever given.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::mpsc::{channel, Receiver, Sender};

use placewright_roles::{hex, Begun, Bill, Checkout, Heard, Order, OrderId};
use toml_edit::{DocumentMut, Item};

use crate::{env_var, provider, Asks, Provider, Settings, Teller, Use};

/// The provider and its settings.
#[derive(Clone)]
pub struct Till {
    provider: &'static dyn Provider,
    settings: Settings,
}

impl Till {
    pub fn new(provider: &'static dyn Provider, settings: Settings) -> Till {
        Till { provider, settings }
    }

    pub fn provider(&self) -> &'static dyn Provider {
        self.provider
    }

    /// Reads a file: the provider's name, and a table of that name with its settings. A
    /// secret that is not in it is looked for with `var`, by the name [`env_var`] gives.
    pub fn read(text: &str, var: impl Fn(&str) -> Option<String>) -> Result<Till, String> {
        let document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
            format!("it is not TOML: {}", error.message())
        })?;
        let text = |item: Option<&Item>| item.and_then(Item::as_str).map(str::to_owned);
        let name = text(document.get("provider")).ok_or("it names no `provider`")?;
        let provider =
            provider(&name).ok_or_else(|| format!("there is no payment provider `{name}`"))?;
        let mut settings = Settings::new();
        for field in provider
            .fields()
            .iter()
            .filter(|f| f.is_for(&[Use::Hosted]))
        {
            let given = document.get(&name).and_then(|table| table.get(field.key));
            let given = text(given).filter(|given| !given.is_empty());
            let given = match field.secret {
                true => given.or_else(|| var(&env_var(provider, field))),
                false => given,
            };
            if let Some(given) = given {
                settings.insert(field.key.to_owned(), given);
            }
            let Some(given) = field.given(&settings) else {
                let or = match field.secret {
                    true => format!(", and nor does {}", env_var(provider, field)),
                    false => String::new(),
                };
                return Err(format!("`{name}.{}` says nothing{or}", field.key));
            };
            (field.check)(given).map_err(|why| format!("`{name}.{}` {why}", field.key))?;
        }
        Ok(Till::new(provider, settings))
    }

    /// The file [`read`](Self::read) reads. A secret that is not given is a line to fill in.
    pub fn write(&self) -> String {
        let name = self.provider.name();
        let quoted = |text: &str| toml_edit::Value::from(text).to_string();
        let mut text = format!("provider = {}\n\n[{name}]\n", quoted(name));
        for field in self.provider.fields() {
            if !field.is_for(&[Use::Hosted]) {
                continue;
            }
            let _ = match field.given(&self.settings) {
                Some(given) => writeln!(text, "{} = {}", field.key, quoted(given)),
                None => writeln!(
                    text,
                    "# {} = \"\"   # fill in, or give it in {}",
                    field.key,
                    env_var(self.provider, field)
                ),
            };
        }
        text
    }

    /// Goes to work.
    pub fn open(&self, asks: Box<dyn Asks>) -> Result<Cashier, String> {
        Cashier::start(self.provider.open(&self.settings, asks))
    }
}

impl Cashier {
    /// Puts one to work on a thread of its own, which waits for the provider. The thread
    /// ends with what is returned.
    pub fn start(mut teller: Box<dyn Teller>) -> Result<Cashier, String> {
        let (asked, work) = channel::<Work>();
        let (said, heard) = channel();
        let run = move || {
            while let Ok(work) = work.recv() {
                let answer = match work {
                    Work::Begin(bill) => {
                        let begun = teller.begin(&bill);
                        Heard::Begun(bill.order, begun)
                    }
                    Work::Look(id, order) => {
                        let looked = teller.look(&id, &order);
                        Heard::Looked(id, looked)
                    }
                };
                if said.send(answer).is_err() {
                    return;
                }
            }
        };
        std::thread::Builder::new()
            .name("payments".to_owned())
            .spawn(run)
            .map_err(|error| format!("cannot start the payments' thread: {error}"))?;
        Ok(Cashier { asked, heard })
    }
}

enum Work {
    Begin(Bill),
    Look(OrderId, Order),
}

/// A payment provider, or the relay to one, at work for a game server.
pub struct Cashier {
    asked: Sender<Work>,
    heard: Receiver<Heard>,
}

/// A part of an order's id: 128 random bits.
fn unique() -> String {
    let mut bytes = [0; 16];
    // The system's own source, which does not fail on a machine that runs.
    let _ = getrandom::fill(&mut bytes);
    hex::encode(&bytes)
}

impl Checkout for Cashier {
    fn unique(&mut self) -> String {
        unique()
    }

    fn begin(&mut self, bill: &Bill) {
        let _ = self.asked.send(Work::Begin(bill.clone()));
    }

    fn look(&mut self, id: &OrderId, order: &Order) {
        let work = Work::Look(id.clone(), order.clone());
        let _ = self.asked.send(work);
    }

    fn poll(&mut self) -> Vec<Heard> {
        self.heard.try_iter().collect()
    }
}

/// Purchases nobody is charged for, for a place played from its file, as Studio has them.
#[derive(Default)]
pub struct Practice(VecDeque<Heard>);

impl Checkout for Practice {
    fn unique(&mut self) -> String {
        unique()
    }

    fn begin(&mut self, bill: &Bill) {
        let begun = Heard::Begun(bill.order.clone(), Ok(Begun::Paid));
        self.0.push_back(begun);
    }

    fn look(&mut self, id: &OrderId, _: &Order) {
        let looked = placewright_roles::Looked::Waiting;
        self.0.push_back(Heard::Looked(id.clone(), looked));
    }

    fn poll(&mut self) -> Vec<Heard> {
        self.0.drain(..).collect()
    }

    fn is_test(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_in::settings;

    #[test]
    fn a_till_is_read_as_it_was_written_and_a_secret_may_be_elsewhere() {
        let paypal = provider("paypal").unwrap();
        let none = |_: &str| None;
        let till = Till::new(paypal, settings());
        let read = Till::read(&till.write(), none).unwrap();
        assert_eq!(read.settings, settings());

        let mut open = settings();
        let secret = open.remove("secret").unwrap();
        let text = Till::new(paypal, open).write();
        assert!(!text.contains(&secret), "{text}");
        let why = Till::read(&text, none).err().unwrap();
        assert!(why.contains("PLACEWRIGHT_PAYPAL_SECRET"), "{why}");
        let var = |name: &str| (name == "PLACEWRIGHT_PAYPAL_SECRET").then(|| secret.clone());
        assert_eq!(Till::read(&text, var).unwrap().settings, settings());

        let odd = till.write().replace("sandbox", "moon");
        let why = Till::read(&odd, none).err().unwrap();
        assert!(why.contains("must be live or sandbox"), "{why}");
        assert!(Till::read("provider = \"pigeon\"", none).is_err());
    }
}
