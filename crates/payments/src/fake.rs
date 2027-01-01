//! A second provider, for tests: no game can choose it by name, as it is not in the list.
//! It shows that nothing outside a provider's module knows PayPal: it needs other things,
//! and one of them for a game played alone too.

use placewright_roles::{Begun, Bill, Looked, Order, OrderId, Platform};

use crate::{Asks, Fault, Field, Provider, Settings, Step, Teller, Use, PAGES};

pub struct Fake;

impl Provider for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn title(&self) -> &'static str {
        "Fake"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field {
                key: "account",
                label: "Fake account",
                hint: "anyone",
                help: "Whose account it is.",
                choices: &[],
                needed: &[Use::Hosted, Use::Alone],
                secret: false,
                check: |_| Ok(()),
            },
            Field {
                key: "word",
                label: "Fake secret",
                hint: "hush",
                help: "What nobody may know.",
                choices: &[],
                needed: &[Use::Hosted, Use::Alone],
                secret: true,
                check: |_| Ok(()),
            },
        ]
    }

    fn platforms(&self) -> &'static [Platform] {
        PAGES
    }

    fn guide(&self) -> &'static [Step] {
        const { &[Step::plain("Make them up.")] }
    }

    fn relay(&self) -> Option<&'static str> {
        Some("export const open = () => ({ check() {}, begin() {}, look() {} });\n")
    }

    fn check(&self, settings: &Settings, _: &dyn Asks) -> Result<String, Fault> {
        match settings.get("word").map(String::as_str) {
            Some("hush") => Ok("Fake knows you.".to_owned()),
            _ => Err(Fault::new("Word refused", "Fake does not know that word.")),
        }
    }

    fn serves(&self, _: Use) -> Result<(), &'static str> {
        Ok(())
    }

    fn takes(&self, currency: &str) -> bool {
        currency == "USD"
    }

    fn open(&self, _: &Settings, _: Box<dyn Asks>) -> Box<dyn Teller> {
        Box::new(Given)
    }
}

/// It charges nobody, and gives at once.
struct Given;

impl Teller for Given {
    fn begin(&mut self, _: &Bill) -> Result<Begun, String> {
        Ok(Begun::Paid)
    }

    fn look(&mut self, _: &OrderId, _: &Order) -> Looked {
        Looked::Waiting
    }
}
