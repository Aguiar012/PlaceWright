//! A provider that takes no money, for tests: no game can choose it, as it is not in the
//! list. Its page is nowhere, and its notifications are made with [`notification`].

use placewright_roles::{Begun, Bill, Money, OrderId};
use url::form_urlencoded::{parse, Serializer};

use crate::{Asks, Confirmed, Field, Provider, Settings, Unsure};

/// What stands for its servers, which say yes to the notifications of [`notification`].
pub const SERVER: &str = "https://fake.invalid";

pub struct Fake;

/// What the provider sends when so much has been paid for an order.
pub fn notification(order: &str, amount: &str, currency: &str) -> String {
    Serializer::new(String::new())
        .append_pair("order", order)
        .append_pair("amount", amount)
        .append_pair("currency", currency)
        .append_pair("signed", "fake")
        .finish()
}

/// Its servers: they own to whatever [`notification`] makes.
pub struct FakeServer;

impl Asks for FakeServer {
    fn post(&self, address: &str, form: &str) -> Result<String, String> {
        if address != SERVER {
            return Err(format!("nothing is at {address}"));
        }
        Ok(if form.ends_with("signed=fake") {
            "yes"
        } else {
            "no"
        }
        .to_owned())
    }
}

fn value(body: &str, name: &str) -> String {
    let mut all = parse(body.as_bytes());
    let found = all.find(|(key, _)| key == name);
    found.map_or_else(String::new, |(_, value)| value.into_owned())
}

impl Provider for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn title(&self) -> &'static str {
        "Fake"
    }

    fn fields(&self) -> &'static [Field] {
        &[Field {
            key: "account",
            label: "Account",
            hint: "anyone",
            help: "Whose account it is.",
            check: |_| Ok(()),
        }]
    }

    fn takes(&self, currency: &str) -> bool {
        currency == "USD"
    }

    fn begin(&self, _: &Settings, bill: &Bill, notify: &str) -> Result<Begun, String> {
        let form = Serializer::new(String::new())
            .append_pair("order", &bill.order.to_string())
            .append_pair("name", &bill.name)
            .append_pair("amount", &bill.amount.amount())
            .append_pair("notify", notify)
            .finish();
        Ok(Begun::Page(format!("{SERVER}/pay?{form}")))
    }

    fn names(&self, body: &str) -> Option<OrderId> {
        OrderId::parse(&value(body, "order"))
    }

    fn confirm(&self, _: &Settings, body: &str, asks: &dyn Asks) -> Result<Confirmed, Unsure> {
        if asks.post(SERVER, body).map_err(Unsure)? != "yes" {
            return Ok(Confirmed::Nothing("it is not the provider's".to_owned()));
        }
        let amount = Money::parse(&value(body, "amount"), &value(body, "currency"));
        match (self.names(body), amount) {
            (Some(order), Some(amount)) => Ok(Confirmed::Paid {
                order,
                amount,
                payment: "fake".to_owned(),
            }),
            _ => Ok(Confirmed::Nothing("it says nothing".to_owned())),
        }
    }
}
