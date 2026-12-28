//! What stands for the hosts' own servers in tests: it answers the calls of their public APIs
//! as their documentation says they are answered, and then stands for the relay it was
//! given. Clones share what they know.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{json, Value};

use crate::asks::{Asks, Method, Reply, Request};

/// The token a host of that name takes.
pub fn token(host: &str) -> &'static str {
    match host {
        "cloudflare" => "cfut_a-made-up-token",
        _ => "ddo_a-made-up-token",
    }
}

/// A relay as a host has it.
#[derive(Clone, Default)]
pub struct Kept {
    pub version: String,
    pub secrets: BTreeMap<String, String>,
    /// All its files say.
    pub files: String,
}

#[derive(Default)]
struct State {
    /// By its name on the host; whether it can be reached is with it.
    relays: BTreeMap<String, (Kept, bool)>,
    accounts: Vec<(String, String)>,
    subdomain: Option<String>,
    asked: Vec<String>,
    broken: bool,
    paypal_denies: bool,
    /// How often a relay's address does not work yet.
    sleeps: usize,
    slow: bool,
}

#[derive(Clone)]
pub struct Servers {
    state: Arc<Mutex<State>>,
    /// PayPal, which knows the one developer of [`crate::stand_in::settings`].
    paypal: crate::stand_in::StandIn,
}

impl Default for Servers {
    fn default() -> Servers {
        let accounts = vec![("acc1".to_owned(), "Made Up Games".to_owned())];
        Servers {
            state: Arc::new(Mutex::new(State {
                accounts,
                ..State::default()
            })),
            paypal: crate::stand_in::StandIn::default(),
        }
    }
}

fn reply(status: u16, body: &Value) -> Result<Reply, String> {
    let body = body.to_string();
    Ok(Reply { status, body })
}

impl State {
    /// Takes a relay's files and what secrets it is given.
    fn keep(&mut self, name: &str, files: String, secrets: BTreeMap<String, String>) {
        let version = files.split("\"version\":\"").nth(1).unwrap_or_default();
        let version = version.split('"').next().unwrap_or_default().to_owned();
        let kept = self.relays.entry(name.to_owned()).or_default();
        kept.0.version = version;
        kept.0.files = files;
        kept.0.secrets.extend(secrets);
    }

    fn cloudflare(&mut self, request: &Request, path: &str) -> Result<Reply, String> {
        let good = |result: Value| reply(200, &json!({ "success": true, "result": result }));
        let bad = |status, code: u32, message: &str| {
            let errors = json!([{ "code": code, "message": message }]);
            reply(status, &json!({ "success": false, "errors": errors }))
        };
        if !authorized(request, token("cloudflare")) {
            return bad(401, 1000, "Invalid API Token");
        }
        let parts: Vec<_> = path.split(['/', '?']).skip(1).collect();
        match (request.method, &parts[..]) {
            (Method::Get, ["user", "tokens", "verify"]) => good(json!({ "status": "active" })),
            (Method::Get, ["accounts", _]) => {
                let one = |(id, name): &(String, String)| json!({ "id": id, "name": name });
                good(self.accounts.iter().map(one).collect())
            }
            (Method::Get, ["accounts", _, "workers", "subdomain"]) => match &self.subdomain {
                Some(name) => good(json!({ "subdomain": name })),
                None => bad(404, 10007, "workers.api.error.subdomain_not_found"),
            },
            (Method::Put, ["accounts", _, "workers", "subdomain"]) => {
                let wants: Value = serde_json::from_str(&request.body).unwrap_or_default();
                self.subdomain = wants["subdomain"].as_str().map(str::to_owned);
                good(wants)
            }
            (Method::Put, ["accounts", _, "workers", "scripts", name]) => {
                let about = request.body.split("\r\n\r\n").nth(1).unwrap_or_default();
                let about = about.split("\r\n--").next().unwrap_or_default();
                let about: Value = serde_json::from_str(about).unwrap_or_default();
                let start = about["main_module"].as_str().unwrap_or("none");
                if !request.body.contains(&format!("filename=\"{start}\"")) {
                    return bad(400, 10021, "No such module");
                }
                let mut secrets = BTreeMap::new();
                for one in about["bindings"].as_array().into_iter().flatten() {
                    let text = |at: &str| one[at].as_str().unwrap_or_default().to_owned();
                    let known = self.relays.get(*name);
                    let known =
                        known.is_some_and(|(kept, _)| kept.secrets.contains_key(&text("name")));
                    match text("type").as_str() {
                        "secret_text" => drop(secrets.insert(text("name"), text("text"))),
                        "inherit" if known => {}
                        _ => return bad(400, 10057, "There is nothing to inherit."),
                    }
                }
                // What is a secret there is no part of its files.
                let files = request.body.split("application/javascript+module").skip(1);
                self.keep(name, files.collect(), secrets);
                good(json!({ "id": name }))
            }
            (Method::Post, ["accounts", _, "workers", "scripts", name, "subdomain"]) => {
                let relay = self.relays.get_mut(*name);
                match relay.filter(|_| self.subdomain.is_some()) {
                    Some(relay) => {
                        relay.1 = true;
                        good(json!({ "enabled": true }))
                    }
                    None => bad(404, 10007, "There is no such Worker."),
                }
            }
            _ => bad(404, 7003, "No route for the URI"),
        }
    }

    fn deno(&mut self, request: &Request, path: &str) -> Result<Reply, String> {
        let bad = |status, message: &str| {
            reply(
                status,
                &json!({ "error": { "code": "NO", "message": message } }),
            )
        };
        if !authorized(request, token("deno")) {
            return bad(401, "The token is not known");
        }
        let wants: Value = serde_json::from_str(&request.body).unwrap_or_default();
        let given = || -> BTreeMap<String, String> {
            let all = wants["env_vars"].as_array().into_iter().flatten();
            all.filter(|one| one["secret"] == true)
                .filter_map(|one| Some((one["key"].as_str()?, one["value"].as_str()?)))
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect()
        };
        let parts: Vec<_> = path.split(['/', '?']).skip(1).collect();
        match (request.method, &parts[..]) {
            (Method::Get, ["apps", "limit=1"]) => reply(200, &json!([])),
            (Method::Post, ["apps"]) => {
                let name = wants["slug"].as_str().unwrap_or_default();
                let kept = self.relays.entry(name.to_owned()).or_default();
                kept.0.secrets = given();
                reply(200, &json!({ "id": "app", "slug": name }))
            }
            (method, ["apps", name, rest @ ..]) => {
                let Some(kept) = self.relays.get_mut(*name) else {
                    return bad(404, "There is no such app");
                };
                match (method, rest) {
                    (Method::Get, []) => reply(200, &json!({ "id": "app", "slug": name })),
                    (Method::Patch, []) => {
                        kept.0.secrets.extend(given());
                        reply(200, &json!({ "id": "app", "slug": name }))
                    }
                    (Method::Post, ["deploy"]) => {
                        let files = wants["assets"].as_object().into_iter().flatten();
                        let files = files.filter_map(|(_, file)| file["content"].as_str());
                        let files: String = files.collect();
                        self.keep(name, files, BTreeMap::new());
                        reply(
                            202,
                            &json!({ "id": format!("rev-{name}"), "status": "queued" }),
                        )
                    }
                    _ => bad(404, "There is nothing here"),
                }
            }
            (Method::Get, ["revisions", revision, rest @ ..]) => {
                let name = revision.trim_start_matches("rev-");
                let Some(kept) = self.relays.get_mut(name) else {
                    return bad(404, "There is no such revision");
                };
                if rest == ["timelines"] {
                    let domain = json!({ "domain": format!("{name}.made-up.deno.net") });
                    return reply(200, &json!([{ "slug": "production", "domains": [domain] }]));
                }
                // Built by the second time it is asked after.
                let status = if kept.1 { "succeeded" } else { "building" };
                kept.1 = true;
                reply(200, &json!({ "id": revision, "status": status }))
            }
            _ => bad(404, "There is nothing here"),
        }
    }

    /// What a relay says of itself.
    fn relay(&mut self, address: &str) -> Result<Reply, String> {
        let name = address.split('.').next().unwrap_or_default();
        if self.sleeps > 0 {
            self.sleeps -= 1;
            return Err("the name is not known".to_owned());
        }
        let Some((kept, true)) = self.relays.get(name) else {
            return Err("the name is not known".to_owned());
        };
        let key = kept.secrets.get("RECEIPT_KEY").map(String::as_str);
        let key: Value = serde_json::from_str(key.unwrap_or_default()).unwrap_or_default();
        let mut said = json!({
            "relay": 1, "version": kept.version, "key": key["x"], "ready": !self.paypal_denies,
        });
        if self.paypal_denies {
            said["why"] = json!("PayPal does not know the client id with this secret");
        }
        reply(200, &said)
    }
}

fn authorized(request: &Request, token: &str) -> bool {
    let bearer = format!("Bearer {token}");
    let mut headers = request.headers.iter();
    headers.any(|(name, value)| *name == "Authorization" && *value == bearer)
}

impl Servers {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The relay at an address, if one was put there.
    pub fn relay(&self, address: &str) -> Option<Kept> {
        let host = address.strip_prefix("https://")?;
        let state = self.state();
        let (kept, open) = state.relays.get(host.split('.').next()?)?;
        open.then(|| kept.clone())
    }

    /// Someone takes every relay down.
    pub fn forget_relays(&self) {
        self.state().relays.clear();
    }

    pub fn add_account(&self, id: &str, name: &str) {
        let account = (id.to_owned(), name.to_owned());
        self.state().accounts.push(account);
    }

    pub fn break_down(&self, broken: bool) {
        self.state().broken = broken;
    }

    /// Whether PayPal knows the developer a relay asks for.
    pub fn know_paypal(&self, knows: bool) {
        self.state().paypal_denies = !knows;
    }

    /// How often a relay's address does not work from now on, before it does.
    pub fn sleep_for(&self, times: usize) {
        self.state().sleeps = times;
    }

    /// While set, every answer waits.
    pub fn hold(&self, slow: bool) {
        self.state().slow = slow;
    }

    /// The addresses asked so far.
    pub fn asked(&self) -> Vec<String> {
        self.state().asked.clone()
    }
}

impl Asks for Servers {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        self.state().asked.push(request.address.clone());
        while self.state().slow {
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut state = self.state();
        if state.broken {
            return reply(503, &json!({}));
        }
        let address = request.address.strip_prefix("https://").unwrap_or_default();
        if let Some(path) = address.strip_prefix("api.cloudflare.com/client/v4") {
            state.cloudflare(request, path)
        } else if let Some(path) = address.strip_prefix("api.deno.com/v2") {
            state.deno(request, path)
        } else if address.contains("paypal.com/") {
            self.paypal.ask(request)
        } else {
            state.relay(address)
        }
    }
}
