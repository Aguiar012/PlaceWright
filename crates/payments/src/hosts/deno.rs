//! Deno Deploy, by its public API, version 2.
//!
//! A relay is an app of the developer's organization: its secrets are the app's environment
//! variables, and its files a revision of it, which Deno builds and then serves.

use serde_json::{json, Map, Value};

use super::{api, check_word, Host, Job};
use crate::asks::{is_plain, Asks, Method, Reply};
use crate::guide::Step;
use crate::relay::Package;
use crate::{Fault, Field, Settings, Use};

const API: &str = "https://api.deno.com/v2";
/// Its name in a sentence.
const CALLED: &str = "Deno Deploy";
const TOKEN: &str = "token";

/// How often a build is asked after at most.
const TURNS: u32 = 150;

pub(super) struct Deno;

fn text<'a>(value: &'a Value, at: &str) -> &'a str {
    value.pointer(at).and_then(Value::as_str).unwrap_or("")
}

/// What is wrong, in Deno's words.
fn wrong(reply: &Reply, said: &Value) -> Fault {
    if matches!(reply.status, 401 | 403) {
        return Fault::new(
            "Token refused",
            "Deno Deploy does not take this token. Copy it again, or make a new one: it must be \
             a token of the organization, which starts with `ddo_`.",
        );
    }
    let what = text(said, "/error/message").trim_end_matches('.');
    let answered = format!("Deno answered {}", reply.status);
    Fault::new(&answered, format!("{answered}: {what}. Try again later."))
}

fn is_good(reply: &Reply) -> bool {
    (200..300).contains(&reply.status)
}

fn token(told: &Settings) -> &str {
    told.get(TOKEN).map_or("", String::as_str)
}

impl Host for Deno {
    fn name(&self) -> &'static str {
        "deno"
    }

    fn title(&self) -> &'static str {
        "Deno Deploy"
    }

    fn terms(&self) -> &'static str {
        "It is free for up to 1,000,000 requests a month, which is about ten thousand purchases."
    }

    fn fields(&self) -> &'static [Field] {
        &[Field {
            key: TOKEN,
            label: "Deno Deploy token",
            hint: "ddo_AbCd1234",
            help: "An access token of your Deno Deploy organization. Deno has none that may do \
                   less than all, so an organization for your games alone is safest. It is used \
                   to put the relay there, and no build has it.",
            choices: &[],
            needed: &[Use::Alone],
            secret: true,
            check: check_word,
        }]
    }

    fn guide(&self) -> &'static [Step] {
        const STEPS: &[Step] = &[
            Step::on(
                "Sign in to Deno Deploy with a GitHub or a Google account, and create an \
                 organization. Its name becomes a part of the relay's address.",
                "Open Deno Deploy",
                "https://console.deno.com",
            ),
            Step::plain(
                "In the organization's own `Settings`, and not your account's, find its access \
                 tokens and make a new one.",
            ),
            Step::plain("Copy the token, which starts with `ddo_`, into the box below."),
        ];
        STEPS
    }

    fn main(&self) -> (&'static str, &'static str) {
        ("deno.mjs", include_str!("../../relay/deno.mjs"))
    }

    fn check(&self, told: &mut Settings, asks: &dyn Asks) -> Result<String, Fault> {
        let address = format!("{API}/apps?limit=1");
        let (reply, said) = api(CALLED, asks, token(told), Method::Get, address, None)?;
        match is_good(&reply) {
            true => Ok("Deno Deploy takes the token.".to_owned()),
            false => Err(wrong(&reply, &said)),
        }
    }

    fn put(&self, told: &Settings, package: &Package, job: &Job<'_>) -> Result<String, Fault> {
        let ask = |method, path: &str, body: Option<&Value>| {
            api(
                CALLED,
                job.asks,
                token(told),
                method,
                format!("{API}{path}"),
                body,
            )
        };
        job.say("Looking for the relay at Deno Deploy", 0.0)?;
        let app = format!("/apps/{}", package.name);
        let (reply, said) = ask(Method::Get, &app, None)?;
        let is_there = match reply.status {
            200 => true,
            404 => false,
            _ => return Err(wrong(&reply, &said)),
        };
        if !is_there && package.secrets.iter().any(|(_, value)| value.is_none()) {
            return Err(Fault::new(
                "Relay not found there",
                "The relay is not at Deno Deploy any more, or the token is another \
                 organization's. If it was taken down, make a new key for it here.",
            ));
        }
        job.say("Giving it its secrets", 0.15)?;
        let secrets = package.secrets.iter().filter_map(|(name, value)| {
            let value = value.as_ref()?;
            Some(json!({ "key": name, "value": value, "secret": true }))
        });
        let config = json!({ "runtime": { "type": "dynamic", "entrypoint": package.main } });
        let mut wants = json!({ "env_vars": secrets.collect::<Vec<_>>(), "config": config });
        let (reply, said) = if is_there {
            ask(Method::Patch, &app, Some(&wants))?
        } else {
            wants["slug"] = json!(package.name);
            ask(Method::Post, "/apps", Some(&wants))?
        };
        if !is_good(&reply) {
            return Err(wrong(&reply, &said));
        }
        job.say("Sending the relay with its prices", 0.3)?;
        let file = |text: &str| json!({ "kind": "file", "encoding": "utf-8", "content": text });
        let files = package.files.iter();
        let files: Map<_, _> = files
            .map(|(name, text)| ((*name).to_owned(), file(text)))
            .collect();
        let wants = json!({ "assets": files, "config": config, "production": true });
        let (reply, said) = ask(Method::Post, &format!("{app}/deploy"), Some(&wants))?;
        let revision = text(&said, "/id").to_owned();
        if !is_good(&reply) || !is_plain(&revision) {
            return Err(wrong(&reply, &said));
        }
        job.say("Waiting for Deno Deploy to build it", 0.45)?;
        let mut turn = 0;
        loop {
            let (reply, said) = ask(Method::Get, &format!("/revisions/{revision}"), None)?;
            if !is_good(&reply) {
                return Err(wrong(&reply, &said));
            }
            match text(&said, "/status") {
                "succeeded" => break,
                "failed" | "skipped" => {
                    let detail = text(&said, "/failure_detail/message");
                    let why = match detail {
                        "" => text(&said, "/failure_reason"),
                        detail => detail,
                    };
                    return Err(Fault::new(
                        "Deno could not build it",
                        format!("Deno Deploy could not build the relay: {why}."),
                    ));
                }
                _ if turn >= TURNS => {
                    return Err(Fault::new(
                        "Deno is still building it",
                        "Deno Deploy is still building the relay. Deploy again later.",
                    ))
                }
                _ => turn += 1,
            }
            job.pause()?;
        }
        job.say("Finding its address", 0.7)?;
        // Where it is served is known a few seconds after it is built.
        for turn in 0..10 {
            if turn > 0 {
                job.pause()?;
            }
            let (reply, said) = ask(
                Method::Get,
                &format!("/revisions/{revision}/timelines"),
                None,
            )?;
            if !is_good(&reply) {
                return Err(wrong(&reply, &said));
            }
            let lines = said.as_array().cloned().unwrap_or_default();
            let main = lines
                .iter()
                .find(|line| text(line, "/slug") == "production");
            let domains = main.or(lines.first()).map(|line| &line["domains"]);
            let domains = domains.and_then(Value::as_array);
            let names = domains
                .into_iter()
                .flatten()
                .map(|one| text(one, "/domain"));
            // Its own, before one the developer added.
            let mut names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
            names.sort_by_key(|name| !name.ends_with(".deno.net"));
            if let Some(name) = names.first() {
                return Ok(format!("https://{name}"));
            }
        }
        Err(Fault::new(
            "Relay has no address",
            "Deno Deploy built the relay and gives it no address. Deploy again.",
        ))
    }
}
