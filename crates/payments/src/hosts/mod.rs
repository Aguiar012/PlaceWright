//! Where a relay runs: services that run a small program for nothing or little, and let it be
//! put there with a token of the developer's.
//!
//! A [`Host`] is one of them, each in a module of its own: what it needs of the developer and
//! how they get it, whether it knows them, and putting a relay there by its public API. To
//! add one: a module here, a file beside `relay.mjs` that starts the relay on it, and a line
//! in [`hosts`].

mod cloudflare;
mod deno;
pub mod stand_in;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::asks::{Asks, Method, Reply, Request};
use crate::guide::Step;
use crate::relay::{try_out, Package};
use crate::{Fault, Field, Settings};

/// A service a relay can run on.
pub trait Host: Send + Sync {
    /// Its name in the project file, of small letters.
    fn name(&self) -> &'static str;

    /// Its name as people know it.
    fn title(&self) -> &'static str;

    /// What using it costs, and how much it gives for that, as a sentence.
    fn terms(&self) -> &'static str;

    /// What it needs of the developer. The one that is secret is the token.
    fn fields(&self) -> &'static [Field];

    /// How a developer gets what the fields ask for.
    fn guide(&self) -> &'static [Step];

    /// The file it starts a relay by: its name and what it says.
    fn main(&self) -> (&'static str, &'static str);

    /// Asks it whether it takes the token: what is so, or what is wrong, in plain words.
    /// What it finds out that a field asks for goes in `told`.
    fn check(&self, told: &mut Settings, asks: &dyn Asks) -> Result<String, Fault>;

    /// Puts a relay there, or a newer one in its place, and gives its address.
    fn put(&self, told: &Settings, package: &Package, job: &Job<'_>) -> Result<String, Fault>;
}

/// What a deployment works with, and the sending of a list to a store. It waits, so it is on a thread that may.
pub struct Job<'a> {
    pub asks: &'a dyn Asks,
    /// Set to stop it between two requests.
    pub stop: &'a AtomicBool,
    /// Told what is being done, and how much of the whole is, from 0 to 1.
    pub say: &'a dyn Fn(&str, f32),
    /// How long to wait before asking again.
    pub wait: Duration,
}

/// What a deployment that was stopped ends with.
fn stopped() -> Fault {
    Fault::new(
        "Stopped",
        "Stopped. The relay may be half set up: deploy again to finish it.",
    )
}

impl Job<'_> {
    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn say(&self, what: &str, done: f32) -> Result<(), Fault> {
        if self.is_stopped() {
            return Err(stopped());
        }
        (self.say)(what, done);
        Ok(())
    }

    /// Waits before something is asked again.
    pub(crate) fn pause(&self) -> Result<(), Fault> {
        let until = Instant::now() + self.wait;
        loop {
            if self.is_stopped() {
                return Err(stopped());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }
}

/// Puts a relay on a host and tries it: gives its address once it takes payments. `key` is
/// the public half of what it signs with.
pub fn deploy(
    host: &dyn Host,
    told: &Settings,
    package: &Package,
    key: &str,
    job: &Job<'_>,
) -> Result<String, Fault> {
    let address = host.put(told, package, job)?;
    job.say("Trying the relay", 0.8)?;
    try_out(&address, &package.version, key, job)?;
    Ok(address)
}

/// The hosts a developer may choose, the first being what is chosen for them.
pub fn hosts() -> &'static [&'static dyn Host] {
    &[&cloudflare::Cloudflare, &deno::Deno]
}

/// The host of that name.
pub fn host(name: &str) -> Option<&'static dyn Host> {
    hosts().iter().copied().find(|host| host.name() == name)
}

/// Whether a text can be a token, or the like.
fn check_word(text: &str) -> Result<(), String> {
    match text.len() <= 300 && text.bytes().all(|byte| byte.is_ascii_graphic()) {
        true => Ok(()),
        false => Err("must be one word, as it was shown to you".to_owned()),
    }
}

/// Asks the API of the host called `title`, with the developer's token, sending JSON if there is any.
fn api(
    title: &str,
    asks: &dyn Asks,
    token: &str,
    method: Method,
    address: String,
    body: Option<&Value>,
) -> Result<(Reply, Value), Fault> {
    let mut headers = vec![("Authorization", format!("Bearer {token}"))];
    if body.is_some() {
        headers.push(("Content-Type", "application/json".to_owned()));
    }
    let asked = asks.ask(&Request {
        method,
        address,
        headers,
        body: body.map(Value::to_string).unwrap_or_default(),
    });
    let reply = asked.map_err(|why| Fault::not_reached(title, &why))?;
    let said = serde_json::from_str(&reply.body).unwrap_or_default();
    Ok((reply, said))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::stand_in::Servers;
    use super::*;
    use crate::relay::{make_key, Relay};
    use crate::{provider, Item, Sales};

    fn sales(robux: u64) -> Sales {
        let coins = Item {
            id: 71,
            name: "100 coins".to_owned(),
            robux: Some(robux),
            ..Item::default()
        };
        Sales {
            products: vec![coins],
            ..Sales::default()
        }
    }

    fn package(host: &dyn Host, robux: u64, key: Option<String>) -> Package {
        let paypal = provider("paypal").unwrap();
        let settings = crate::stand_in::settings();
        Package::new(
            "game-ab12cd",
            host,
            paypal,
            &settings,
            &sales(robux),
            9,
            key,
        )
        .unwrap()
    }

    fn token(host: &dyn Host) -> Settings {
        Settings::from([("token".to_owned(), stand_in::token(host.name()).to_owned())])
    }

    /// Deploys, and gives what was said meanwhile.
    fn run(
        host: &dyn Host,
        servers: &Servers,
        package: &Package,
        key: &str,
    ) -> (Result<String, Fault>, Vec<String>) {
        let said = Mutex::new(Vec::new());
        let done = Mutex::new(0.0);
        let job = Job {
            asks: servers,
            stop: &AtomicBool::new(false),
            say: &|what, so_far| {
                assert!((0.0..=1.0).contains(&so_far) && so_far >= *done.lock().unwrap());
                *done.lock().unwrap() = so_far;
                said.lock().unwrap().push(what.to_owned());
            },
            wait: Duration::ZERO,
        };
        let result = deploy(host, &token(host), package, key, &job);
        (result, said.into_inner().unwrap())
    }

    #[test]
    fn every_host_can_be_chosen_by_its_name() {
        for one in hosts() {
            assert_eq!(host(one.name()).map(Host::name), Some(one.name()));
            assert_eq!(one.fields().iter().filter(|field| field.secret).count(), 1);
            for field in one.fields() {
                assert!((field.check)(field.hint).is_ok(), "{}", field.hint);
            }
            for step in one.guide() {
                assert!(step
                    .page
                    .is_none_or(|(_, page)| page.starts_with("https://")));
            }
        }
        assert!(host("nowhere").is_none());
    }

    #[test]
    fn a_relay_is_put_on_each_host_and_a_newer_one_in_its_place() {
        for host in hosts() {
            let servers = Servers::default();
            let mut told = token(*host);
            host.check(&mut told, &servers).unwrap();

            let (public, private) = make_key().unwrap();
            let first = package(*host, 300, Some(private.clone()));
            let (address, said) = run(*host, &servers, &first, &public);
            let address = address.unwrap();
            assert!(address.contains("game-ab12cd"), "{address}");
            assert!(Relay::new(&address, &public).is_ok());
            assert!(said.len() >= 4, "{said:?}");
            let there = servers.relay(&address).unwrap();
            assert_eq!(there.version, first.version);
            assert_eq!(there.secrets["RECEIPT_KEY"], private);
            assert_eq!(there.secrets["PAYPAL_SECRET"], "our-secret");
            assert!(
                !there.files.contains("our-secret"),
                "a secret is no part of the code"
            );

            // Dearer now. The key is not known here any more, and stays there.
            let second = package(*host, 400, None);
            assert_eq!(run(*host, &servers, &second, &public).0.unwrap(), address);
            let there = servers.relay(&address).unwrap();
            assert_eq!(there.version, second.version);
            assert_eq!(there.secrets["RECEIPT_KEY"], private);

            // Taken down by hand, there is no key to keep.
            servers.forget_relays();
            let why = run(*host, &servers, &second, &public).0.unwrap_err();
            assert!(why.why.contains("new key"), "{}: {why:?}", host.name());
            assert_eq!(why.short, "Relay not found there");
        }
    }

    #[test]
    fn what_goes_wrong_is_said_in_plain_words() {
        for host in hosts() {
            let title = host.title().split(' ').next().unwrap();
            let (public, private) = make_key().unwrap();
            let relay = package(*host, 300, Some(private));
            let servers = Servers::default();
            let mut wrong = Settings::from([("token".to_owned(), "not-it".to_owned())]);
            let why = host.check(&mut wrong, &servers).unwrap_err();
            assert_eq!(why.short, "Token refused");
            assert!(why.why.contains(title), "{why:?}");
            assert!(!why.why.contains("not-it"));

            servers.break_down(true);
            let why = host.check(&mut token(*host), &servers).unwrap_err();
            assert_eq!(why.short, format!("{title} answered 503"));
            assert!(run(*host, &servers, &relay, &public).0.is_err());
            servers.break_down(false);

            // Up, but PayPal does not know the developer.
            servers.know_paypal(false);
            let why = run(*host, &servers, &relay, &public).0.unwrap_err();
            assert_eq!(why.short, "Relay cannot take payments");
            servers.know_paypal(true);

            // Its address takes a while, or never works.
            servers.sleep_for(5);
            assert!(run(*host, &servers, &relay, &public).0.is_ok());
            servers.sleep_for(1000);
            let why = run(*host, &servers, &relay, &public).0.unwrap_err();
            assert_eq!(why.short, "Relay does not answer");

            let told_to_stop = Job {
                asks: &servers,
                stop: &AtomicBool::new(true),
                say: &|_, _| {},
                wait: Duration::ZERO,
            };
            let why = deploy(*host, &token(*host), &relay, &public, &told_to_stop).unwrap_err();
            assert_eq!(why, stopped());
        }
    }

    #[test]
    fn a_token_for_two_accounts_needs_the_one_to_use() {
        let servers = Servers::default();
        let cloudflare = host("cloudflare").unwrap();
        servers.add_account("acc2", "Another");
        let mut told = token(cloudflare);
        let why = cloudflare.check(&mut told, &servers).unwrap_err();
        assert_eq!(why.short, "Token is for 2 accounts");
        assert!(
            why.why.contains("`acc1`") && why.why.contains("Another"),
            "{why:?}"
        );
        told.insert("account".to_owned(), "acc2".to_owned());
        cloudflare.check(&mut told, &servers).unwrap();
        told.insert("account".to_owned(), "acc3".to_owned());
        assert!(cloudflare.check(&mut told, &servers).is_err());
    }
}
