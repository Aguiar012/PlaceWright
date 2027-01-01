//! Cloudflare Workers, by Cloudflare's public API, version 4.
//!
//! A relay is a Worker: its files and its secrets go up in one request, and it is served
//! from the account's own part of `workers.dev`.

use serde_json::{json, Value};

use super::{api, check_word, Host, Job};
use crate::asks::{is_plain, Asks, Method, Reply, Request};
use crate::guide::Step;
use crate::relay::{relay_name, Package};
use crate::{Fault, Field, Settings, Use};

const API: &str = "https://api.cloudflare.com/client/v4";
/// Its name in a sentence.
const CALLED: &str = "Cloudflare";
const TOKEN: &str = "token";
const ACCOUNT: &str = "account";

/// What the Workers runtime is asked to be: it behaves so from then on.
const RUNTIME_OF: &str = "2026-11-01";

/// The one permission a token needs, as Cloudflare's own pages name it.
macro_rules! permission {
    () => {
        "`Workers Scripts: Edit`"
    };
}

/// Stands between the parts of an upload.
const BOUNDARY: &str = "placewright-relay-part-7d1f0a93c2";

pub(super) struct Cloudflare;

fn text<'a>(value: &'a Value, at: &str) -> &'a str {
    value.pointer(at).and_then(Value::as_str).unwrap_or("")
}

/// What is wrong, in Cloudflare's words.
fn wrong(reply: &Reply, said: &Value) -> Fault {
    let what = text(said, "/errors/0/message");
    let (short, hint) = match reply.status {
        401 | 403 => (
            concat!("Token lacks ", permission!()).to_owned(),
            concat!(
                " Make a token that has the permission ",
                permission!(),
                " for this account."
            ),
        ),
        status => (format!("Cloudflare answered {status}"), ""),
    };
    let code = said["errors"][0]["code"].as_i64();
    let code = code
        .map(|code| format!(" (code {code})"))
        .unwrap_or_default();
    let what = what.trim_end_matches('.');
    let why = format!("Cloudflare answered {}: {what}{code}.{hint}", reply.status);
    Fault::new(short, why)
}

fn is_good(reply: &Reply, said: &Value) -> bool {
    (200..300).contains(&reply.status) && said["success"] == json!(true)
}

fn token(told: &Settings) -> &str {
    told.get(TOKEN).map_or("", String::as_str)
}

impl Cloudflare {
    /// Whether the token is good.
    fn verify(&self, token: &str, asks: &dyn Asks) -> Result<(), Fault> {
        let address = format!("{API}/user/tokens/verify");
        let (reply, said) = api(CALLED, asks, token, Method::Get, address, None)?;
        if matches!(reply.status, 400 | 401 | 403) {
            return Err(Fault::new(
                "Token refused",
                "Cloudflare does not know this token. Copy it again, or make a new one: it is \
                 shown once.",
            ));
        }
        if !is_good(&reply, &said) {
            return Err(wrong(&reply, &said));
        }
        match text(&said, "/result/status") {
            "active" => Ok(()),
            other => Err(Fault::new(
                format!("Token is {other}"),
                format!("Cloudflare says the token is {other}. Make a new one."),
            )),
        }
    }

    /// The account the relay goes in: the one given, or the token's only one.
    fn account(&self, told: &Settings, asks: &dyn Asks) -> Result<(String, String), Fault> {
        let address = format!("{API}/accounts?per_page=50");
        let (reply, said) = api(CALLED, asks, token(told), Method::Get, address, None)?;
        if !is_good(&reply, &said) {
            return Err(wrong(&reply, &said));
        }
        let all = said["result"].as_array().cloned().unwrap_or_default();
        let all: Vec<_> = all
            .iter()
            .map(|one| (text(one, "/id").to_owned(), text(one, "/name").to_owned()))
            .filter(|(id, _)| is_plain(id))
            .collect();
        let list = || {
            let one = |(id, name): &(String, String)| format!("{name} (`{id}`)");
            all.iter().map(one).collect::<Vec<_>>().join(", ")
        };
        match (told.get(ACCOUNT), &all[..]) {
            (_, []) => Err(Fault::new(
                "Token is for no account",
                concat!(
                    "Cloudflare shows this token no account. Make one with the permission ",
                    permission!(),
                    " for your account."
                ),
            )),
            (Some(given), _) => {
                let found = all.iter().find(|(id, _)| id == given).cloned();
                found.ok_or_else(|| {
                    Fault::new(
                        "Token is for another account",
                        format!(
                            "The token is not for the account `{given}`, but for {}.",
                            list()
                        ),
                    )
                })
            }
            (None, [only]) => Ok(only.clone()),
            (None, more) => Err(Fault::new(
                format!("Token is for {} accounts", more.len()),
                format!(
                    "The token is for more than one account: {}. Give the id of the one to use.",
                    list()
                ),
            )),
        }
    }

    /// The account's own name on workers.dev, which a new account does not have yet.
    fn subdomain(&self, token: &str, account: &str, asks: &dyn Asks) -> Result<String, Fault> {
        let address = format!("{API}/accounts/{account}/workers/subdomain");
        let (reply, said) = api(CALLED, asks, token, Method::Get, address.clone(), None)?;
        let found = text(&said, "/result/subdomain");
        if is_good(&reply, &said) && is_plain(found) {
            return Ok(found.to_owned());
        }
        if !is_good(&reply, &said) && reply.status != 404 {
            return Err(wrong(&reply, &said));
        }
        let wants = json!({ "subdomain": relay_name("games") });
        let (reply, said) = api(CALLED, asks, token, Method::Put, address, Some(&wants))?;
        let made = text(&said, "/result/subdomain");
        match is_good(&reply, &said) && is_plain(made) {
            true => Ok(made.to_owned()),
            false => Err(wrong(&reply, &said)),
        }
    }
}

/// The upload of a Worker, as `multipart/form-data`: what it is, then each file.
fn upload(package: &Package) -> String {
    let secrets = package.secrets.iter().map(|(name, value)| match value {
        Some(value) => json!({ "type": "secret_text", "name": name, "text": value }),
        None => json!({ "type": "inherit", "name": name }),
    });
    let about = json!({
        "main_module": package.main,
        "compatibility_date": RUNTIME_OF,
        "bindings": secrets.collect::<Vec<_>>(),
    });
    let part = |name: &str, more: &str, kind: &str, text: &str| {
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"{more}\r\n\
             Content-Type: {kind}\r\n\r\n{text}\r\n"
        )
    };
    let mut body = part("metadata", "", "application/json", &about.to_string());
    for (name, text) in &package.files {
        let file = format!("; filename=\"{name}\"");
        body.push_str(&part(name, &file, "application/javascript+module", text));
    }
    body.push_str(&format!("--{BOUNDARY}--\r\n"));
    body
}

impl Host for Cloudflare {
    fn name(&self) -> &'static str {
        "cloudflare"
    }

    fn title(&self) -> &'static str {
        "Cloudflare Workers"
    }

    fn terms(&self) -> &'static str {
        "It needs no domain of your own, and is free for up to 100,000 requests a day, which is \
         about a thousand purchases. Past that nothing can be bought until midnight UTC."
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field {
                key: TOKEN,
                label: "Cloudflare token",
                hint: "cfut_AbCd1234",
                help: "An API token of your Cloudflare account with the permission `Workers \
                       Scripts: Edit` and no other. It is used to put the relay there, and no \
                       build has it.",
                choices: &[],
                needed: &[Use::Alone],
                secret: true,
                check: check_word,
            },
            Field {
                key: ACCOUNT,
                label: "Cloudflare account ID",
                hint: "0123456789abcdef0123456789abcdef",
                help: "Leave it empty: the check finds it. Only a token for more than one \
                       account needs it, and Workers & Pages shows it under Account Details.",
                choices: &[],
                needed: &[],
                secret: false,
                check: |text| match is_plain(text) {
                    true => Ok(()),
                    false => Err("must be the letters and digits Cloudflare shows".to_owned()),
                },
            },
        ]
    }

    fn guide(&self) -> &'static [Step] {
        const STEPS: &[Step] = &[
            Step::on(
                "Sign up with Cloudflare, or log in.",
                "Open Cloudflare",
                "https://dash.cloudflare.com/sign-up",
            ),
            // Cloudflare's own way to fill the page in: the permission is chosen already.
            Step::on(
                "Make an API token with the permission `Workers Scripts: Edit`, which this page \
                 has filled in: go on to the summary and choose `Create token`.",
                "Make the token",
                "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key\
                 %22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%5D&accountId=*&zoneId=\
                 all&name=PlaceWright%20relay",
            ),
            Step::plain("Copy the token into the box below: it is shown once."),
        ];
        STEPS
    }

    fn main(&self) -> (&'static str, &'static str) {
        ("cloudflare.mjs", include_str!("../../relay/cloudflare.mjs"))
    }

    fn check(&self, told: &mut Settings, asks: &dyn Asks) -> Result<String, Fault> {
        self.verify(token(told), asks)?;
        let (account, name) = self.account(told, asks)?;
        // Only one that may see Workers can read this. An account that never had a Worker
        // has none yet.
        let address = format!("{API}/accounts/{account}/workers/subdomain");
        let (reply, said) = api(CALLED, asks, token(told), Method::Get, address, None)?;
        if !is_good(&reply, &said) && reply.status != 404 {
            return Err(wrong(&reply, &said));
        }
        told.insert(ACCOUNT.to_owned(), account);
        Ok(format!(
            "Cloudflare takes the token, for the account {name}."
        ))
    }

    fn put(&self, told: &Settings, package: &Package, job: &Job<'_>) -> Result<String, Fault> {
        let token = token(told);
        job.say("Checking the Cloudflare token", 0.0)?;
        self.verify(token, job.asks)?;
        let (account, _) = self.account(told, job.asks)?;
        job.say("Finding your address on workers.dev", 0.2)?;
        let subdomain = self.subdomain(token, &account, job.asks)?;
        job.say("Sending the relay with its secrets and prices", 0.4)?;
        let script = format!("{API}/accounts/{account}/workers/scripts/{}", package.name);
        let asked = job.asks.ask(&Request {
            method: Method::Put,
            address: script.clone(),
            headers: vec![
                ("Authorization", format!("Bearer {token}")),
                (
                    "Content-Type",
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                ),
            ],
            body: upload(package),
        });
        let reply = asked.map_err(|why| Fault::not_reached(CALLED, &why))?;
        let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
        if !is_good(&reply, &said) {
            let mut why = wrong(&reply, &said);
            // What is inherited must be there.
            if package.secrets.iter().any(|(_, value)| value.is_none())
                && !matches!(reply.status, 401 | 403 | 500..)
            {
                "Relay not found there".clone_into(&mut why.short);
                why.why.push_str(
                    " If the relay was taken down at Cloudflare, make a new key for it here.",
                );
            }
            return Err(why);
        }
        job.say("Opening its address", 0.6)?;
        let open = json!({ "enabled": true, "previews_enabled": false });
        let (reply, said) = api(
            CALLED,
            job.asks,
            token,
            Method::Post,
            format!("{script}/subdomain"),
            Some(&open),
        )?;
        if !is_good(&reply, &said) {
            return Err(wrong(&reply, &said));
        }
        Ok(format!("https://{}.{subdomain}.workers.dev", package.name))
    }
}
