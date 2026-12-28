//! PayPal, with nothing but the email address of the developer's account.
//!
//! The player pays on the page of a payment button (`_xclick`), whose address says who is
//! paid, how much and for which order. PayPal then posts an Instant Payment Notification to
//! the coordinator. The notification is sent back to PayPal as it came, and PayPal says
//! whether it is its own; only then is it believed, and only if it is paid to this email.
//! Both are in PayPal's public documentation.

use placewright_roles::{Begun, Bill, Money, OrderId};
use url::form_urlencoded::{parse, Serializer};

use crate::{Asks, Confirmed, Field, Provider, Settings, Unsure};

/// The page a player pays on.
const PAGE: &str = "https://www.paypal.com/cgi-bin/webscr";

/// Where PayPal says whether a notification is its own.
const VERIFY: &str = "https://ipnpb.paypal.com/cgi-bin/webscr";

/// The most characters the name of what is bought may have.
const MOST_NAME: usize = 127;

const EMAIL: &str = "email";

pub(crate) struct PayPal;

fn check_email(text: &str) -> Result<(), String> {
    let plain = |part: &str| {
        !part.is_empty() && !part.contains(|c: char| c.is_whitespace() || c.is_control())
    };
    let good = text.split_once('@').is_some_and(|(name, host)| {
        let dotted = host.split('.').count() > 1 && host.split('.').all(plain);
        plain(name) && dotted && !host.contains('@')
    });
    match good {
        true => Ok(()),
        false => Err("must be an email address, as you@example.com".to_owned()),
    }
}

/// The first value a form has under a name.
fn value(body: &str, name: &str) -> String {
    let mut all = parse(body.as_bytes());
    let found = all.find(|(key, _)| key == name);
    found.map_or_else(String::new, |(_, value)| value.into_owned())
}

impl Provider for PayPal {
    fn name(&self) -> &'static str {
        "paypal"
    }

    fn title(&self) -> &'static str {
        "PayPal"
    }

    fn fields(&self) -> &'static [Field] {
        &[Field {
            key: EMAIL,
            label: "PayPal email",
            hint: "you@example.com",
            help: "The email address of the PayPal account that players pay. They see it when \
                   they pay.",
            check: check_email,
        }]
    }

    fn takes(&self, currency: &str) -> bool {
        // Those of the engine's list are PayPal's; the yuan only between accounts in China.
        Money::currencies().any(|known| known == currency) && currency != "CNY"
    }

    fn begin(&self, settings: &Settings, bill: &Bill, notify: &str) -> Result<Begun, String> {
        let email = settings.get(EMAIL).filter(|email| !email.is_empty());
        let email = email.ok_or("no PayPal email address is given")?;
        let name: String = bill.name.chars().take(MOST_NAME).collect();
        let form = Serializer::new(String::new())
            .append_pair("cmd", "_xclick")
            .append_pair("business", email)
            .append_pair("item_name", &name)
            .append_pair("amount", &bill.amount.amount())
            .append_pair("currency_code", bill.amount.currency())
            .append_pair("custom", &bill.order.to_string())
            // Nothing is sent by post, and there is nobody to write a note to.
            .append_pair("no_shipping", "1")
            .append_pair("no_note", "1")
            .append_pair("charset", "utf-8")
            .append_pair("notify_url", notify)
            .finish();
        Ok(Begun::Page(format!("{PAGE}?{form}")))
    }

    fn names(&self, body: &str) -> Option<OrderId> {
        OrderId::parse(&value(body, "custom"))
    }

    fn confirm(
        &self,
        settings: &Settings,
        body: &str,
        asks: &dyn Asks,
    ) -> Result<Confirmed, Unsure> {
        let nothing = |why: String| Ok(Confirmed::Nothing(why));
        // It is to be sent back with nothing of it changed.
        let answer = asks.post(VERIFY, &format!("cmd=_notify-validate&{body}"));
        match answer.map_err(Unsure)?.trim() {
            "VERIFIED" => {}
            "INVALID" => return nothing("PayPal says it did not send it".to_owned()),
            _ => return Err(Unsure("PayPal answered neither yes nor no".to_owned())),
        }
        let of = |name: &str| value(body, name);
        let email = settings.get(EMAIL).map_or("", String::as_str);
        // The account may have several addresses: `receiver_email` is the first of them.
        let ours = ["business", "receiver_email"]
            .iter()
            .any(|name| !email.is_empty() && of(name).eq_ignore_ascii_case(email));
        if !ours {
            return nothing("it is of a payment to someone else".to_owned());
        }
        let status = of("payment_status");
        if status != "Completed" {
            return nothing(format!("the payment is `{status}`, not `Completed`"));
        }
        let amount = Money::parse(&of("mc_gross"), &of("mc_currency"));
        match (self.names(body), amount) {
            (Some(order), Some(amount)) => Ok(Confirmed::Paid {
                order,
                amount,
                payment: of("txn_id"),
            }),
            _ => nothing("it names no order, or no amount".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use placewright_roles::GameId;

    use super::*;

    /// Stands for PayPal's server: it says one thing and keeps what it was asked.
    struct Says(Result<&'static str, &'static str>, Mutex<Vec<String>>);

    impl Asks for Says {
        fn post(&self, address: &str, form: &str) -> Result<String, String> {
            let mut asked = self.1.lock().unwrap();
            asked.push(format!("{address} {form}"));
            self.0.map(str::to_owned).map_err(str::to_owned)
        }
    }

    fn settings() -> Settings {
        Settings::from([(EMAIL.to_owned(), "shop@example.com".to_owned())])
    }

    fn order() -> OrderId {
        OrderId {
            game: GameId(9),
            user: 42,
            unique: "ab".to_owned(),
        }
    }

    #[test]
    fn a_player_is_sent_to_a_page_with_the_whole_order() {
        let bill = Bill {
            order: order(),
            name: "100 coins & a hat".to_owned(),
            amount: Money::new(300, "USD").unwrap(),
        };
        let notify = "https://play.example.com/v1/payments/paypal";
        let Ok(Begun::Page(page)) = PayPal.begin(&settings(), &bill, notify) else {
            panic!("there is a page");
        };
        let (at, form) = page.split_once('?').unwrap();
        assert_eq!(at, PAGE);
        for (name, wanted) in [
            ("cmd", "_xclick"),
            ("business", "shop@example.com"),
            ("item_name", "100 coins & a hat"),
            ("amount", "3.00"),
            ("currency_code", "USD"),
            ("custom", "9/42/ab"),
            ("notify_url", notify),
        ] {
            assert_eq!(value(form, name), wanted, "{name}");
        }
        assert!(PayPal.begin(&Settings::new(), &bill, notify).is_err());
    }

    const PAID: &str = "mc_gross=3.00&payment_status=Completed&business=Shop%40Example.com&\
                        receiver_email=other%40example.com&mc_currency=USD&custom=9%2F42%2Fab&\
                        txn_id=61E&payer_email=a%40b.example";

    fn confirm(says: Result<&'static str, &'static str>, body: &str) -> Result<Confirmed, Unsure> {
        PayPal.confirm(&settings(), body, &Says(says, Mutex::default()))
    }

    #[test]
    fn only_what_paypal_owns_to_is_a_payment() {
        let paypal = Says(Ok("VERIFIED"), Mutex::default());
        assert_eq!(
            PayPal.confirm(&settings(), PAID, &paypal),
            Ok(Confirmed::Paid {
                order: order(),
                amount: Money::new(300, "USD").unwrap(),
                payment: "61E".to_owned(),
            })
        );
        let asked = paypal.1.lock().unwrap();
        assert_eq!(*asked, [format!("{VERIFY} cmd=_notify-validate&{PAID}")]);
        let nothing =
            |body: &str| matches!(confirm(Ok("VERIFIED"), body), Ok(Confirmed::Nothing(_)));
        assert!(matches!(
            confirm(Ok("INVALID"), PAID),
            Ok(Confirmed::Nothing(_))
        ));
        assert!(nothing(&PAID.replace("Completed", "Pending")));
        assert!(nothing(&PAID.replace("Completed", "Refunded")));
        assert!(nothing(&PAID.replace("Shop%40", "Thief%40")));
        assert!(nothing(&PAID.replace("mc_gross=3.00", "mc_gross=-3.00")));
        assert!(nothing(&PAID.replace("custom", "other")));
        // Not known yet: PayPal sends it again.
        assert!(confirm(Err("no route"), PAID).is_err());
        assert!(confirm(Ok("<html>busy</html>"), PAID).is_err());
    }

    #[test]
    fn an_email_address_is_told_from_what_is_none() {
        for good in ["a@b.example", "a.b+c@d-e.example.org"] {
            assert_eq!(check_email(good), Ok(()), "{good}");
        }
        for wrong in [
            "",
            "a",
            "a@b",
            "@b.example",
            "a b@c.example",
            "a@b..example",
            "a@b@c.example",
        ] {
            assert!(check_email(wrong).is_err(), "{wrong}");
        }
    }
}
