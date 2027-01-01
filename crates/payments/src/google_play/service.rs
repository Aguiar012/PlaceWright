//! Asking Google as a service account of the developer's: its key signs a word that Google
//! gives an access token for, which every call then carries.
//!
//! <https://developers.google.com/identity/protocols/oauth2/service-account>

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::prelude::{Engine, BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use serde_json::{json, Value};

use super::SERVICE_ACCOUNT;
use crate::asks::{Asks, Method, Reply, Request};
use crate::{Fault, Settings};

pub(super) const TOKENS: &str = "https://oauth2.googleapis.com/token";
pub(super) const SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";
pub(super) const GRANT: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";
pub(super) const API: &str =
    "https://androidpublisher.googleapis.com/androidpublisher/v3/applications/";

/// How long the word that is signed is good, in seconds: Google takes an hour at most.
const WORD_LASTS: u64 = 3600;

/// A service account, by the key file Google gives for it.
pub(super) struct Account {
    pub email: String,
    key_id: String,
    key: RsaKeyPair,
}

impl Account {
    /// Reads the file's text. Why it will not do says nothing of what is in it.
    pub fn read(text: &str) -> Result<Account, String> {
        let wrong = |why: &str| {
            format!("must be the whole text of the JSON file of a service account's key: {why}")
        };
        let said: Value =
            serde_json::from_str(text).map_err(|_| wrong("this is not JSON, or not all of it"))?;
        let of = |name: &str| said[name].as_str().unwrap_or_default();
        if of("type") != "service_account" {
            return Err(wrong("this is the JSON of something else"));
        }
        let email = of("client_email");
        if !email.contains('@') || !email.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(wrong("this names no account"));
        }
        let key = of("private_key").trim();
        let key = key
            .strip_prefix("-----BEGIN PRIVATE KEY-----")
            .and_then(|key| key.strip_suffix("-----END PRIVATE KEY-----"));
        let key: String = key.unwrap_or_default().split_whitespace().collect();
        let key = BASE64_STANDARD.decode(key).unwrap_or_default();
        let key = RsaKeyPair::from_pkcs8(&key).map_err(|_| wrong("the key in it is damaged"))?;
        Ok(Account {
            email: email.to_owned(),
            key_id: of("private_key_id").to_owned(),
            key,
        })
    }

    /// What of the file's text is used, still JSON, with no space or line in it: short
    /// enough for what remembers secrets, of which Windows' takes 2560 bytes.
    pub fn short(text: &str) -> Result<String, String> {
        Account::read(text)?;
        let said: Value = serde_json::from_str(text).unwrap_or_default();
        let used = ["type", "private_key_id", "private_key", "client_email"];
        let used = used.into_iter().filter(|name| !said[*name].is_null());
        let kept: serde_json::Map<_, _> = used
            .map(|name| (name.to_owned(), said[name].clone()))
            .collect();
        // A space is only ever within one of the texts.
        Ok(Value::from(kept).to_string().replace(' ', "\\u0020"))
    }

    /// The signed word that asks for a token.
    fn word(&self, now: u64) -> Result<String, String> {
        let mut head = json!({ "alg": "RS256", "typ": "JWT" });
        if !self.key_id.is_empty() {
            head["kid"] = json!(self.key_id);
        }
        let claims = json!({
            "iss": self.email, "scope": SCOPE, "aud": TOKENS,
            "iat": now, "exp": now + WORD_LASTS,
        });
        let [head, claims] =
            [head, claims].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part.to_string()));
        let word = format!("{head}.{claims}");
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                word.as_bytes(),
                &mut signature,
            )
            .map_err(|_| "the service account's key signs nothing".to_owned())?;
        Ok(format!(
            "{word}.{}",
            BASE64_URL_SAFE_NO_PAD.encode(signature)
        ))
    }
}

/// Google's servers, asked as the developer's service account.
pub(super) struct Google<A> {
    account: Account,
    asks: A,
    /// What the calls are made with, and until when it is good.
    token: Option<(String, Instant)>,
}

/// What an answer says, or nothing.
pub(super) fn said(reply: &Reply) -> Value {
    serde_json::from_str(&reply.body).unwrap_or_default()
}

/// Google's own name for what is wrong: the closest one it gives.
pub(super) fn reason(reply: &Reply) -> String {
    let said = said(reply);
    let error = &said["error"];
    let details = error["details"].as_array().into_iter().flatten();
    let mut reasons = details.filter_map(|one| one["reason"].as_str());
    let reason = reasons
        .next()
        .or_else(|| error["errors"][0]["reason"].as_str())
        .or_else(|| error["status"].as_str());
    reason.unwrap_or_default().to_owned()
}

/// What Google says is wrong, in its own words.
pub(super) fn message(reply: &Reply) -> String {
    let said = said(reply);
    let message = said["error"]["message"].as_str().unwrap_or_default();
    message.chars().take(300).collect()
}

/// Whether an answer says that Google Play has no such app.
pub(super) fn is_no_app(reply: &Reply) -> bool {
    reply.status == 404
        && (reason(reply) == "applicationNotFound" || message(reply).contains("ackage not found"))
}

impl<A: Asks> Google<A> {
    pub fn new(settings: &Settings, asks: A) -> Result<Google<A>, Fault> {
        let key = settings.get(SERVICE_ACCOUNT).map_or("", String::as_str);
        let account = Account::read(key).map_err(|why| {
            Fault::new(
                "Service account key not valid",
                format!("The Google service account key {why}."),
            )
        })?;
        Ok(Google {
            account,
            asks,
            token: None,
        })
    }

    fn token(&mut self) -> Result<String, Fault> {
        if let Some((token, until)) = &self.token {
            if *until > Instant::now() {
                return Ok(token.clone());
            }
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let word = self.account.word(now.map_or(0, |now| now.as_secs()));
        let word = word.map_err(|why| Fault::new("Service account key not valid", why))?;
        let asked = self.asks.ask(&Request {
            method: Method::Post,
            address: TOKENS.to_owned(),
            headers: vec![(
                "Content-Type",
                "application/x-www-form-urlencoded".to_owned(),
            )],
            body: format!("grant_type={}&assertion={word}", GRANT.replace(':', "%3A")),
        });
        let reply = asked.map_err(|why| Fault::not_reached("Google", &why))?;
        let said = said(&reply);
        if matches!(reply.status, 400 | 401 | 403) {
            let name = said["error"].as_str().unwrap_or("nothing more");
            return Err(Fault::new(
                "Service account key refused",
                format!(
                    "Google does not take the key of `{}`: it says `{name}`. The key may have been \
                     deleted or turned off in Google Cloud, or the clock of this machine may be \
                     wrong. Make another key there and give its file.",
                    self.account.email
                ),
            ));
        }
        let token = said["access_token"].as_str().unwrap_or_default();
        let is_token = !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic());
        if reply.status != 200 || !is_token {
            return Err(Fault::passing(
                format!("Google answered {}", reply.status),
                "Google gave no access token. Try again later.",
            ));
        }
        let seconds = said["expires_in"].as_u64().unwrap_or(0);
        let until = Instant::now() + Duration::from_secs(seconds.saturating_sub(60).min(3600));
        self.token = Some((token.to_owned(), until));
        Ok(token.to_owned())
    }

    /// Makes a call on an app of the developer's. `path` is what comes after the app's id.
    pub fn call(
        &mut self,
        method: Method,
        app: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Reply, Fault> {
        let mut retried = false;
        loop {
            let mut headers = vec![("Authorization", format!("Bearer {}", self.token()?))];
            if body.is_some() {
                headers.push(("Content-Type", "application/json".to_owned()));
            }
            let asked = self.asks.ask(&Request {
                method,
                address: format!("{API}{app}/{path}"),
                headers,
                body: body.map(Value::to_string).unwrap_or_default(),
            });
            let reply = asked.map_err(|why| Fault::not_reached("Google Play", &why))?;
            // A token Google no longer takes is asked for anew, once. An account that may not
            // do a thing is refused with the same status.
            if reply.status == 401 && !retried {
                retried = true;
                self.token = None;
                continue;
            }
            return Ok(reply);
        }
    }

    /// What an answer that is no success says is wrong. `may` is the permission in Play
    /// Console that the call needs.
    pub fn fault(&self, reply: &Reply, app: &str, may: &str) -> Fault {
        let (reason, email) = (reason(reply), &self.account.email);
        let lower = reason.to_ascii_lowercase();
        let answered = format!("Google Play answered {}", reply.status);
        if reply.status == 429 || lower.contains("limitexceeded") || lower.contains("quota") {
            return Fault::passing(
                "Google Play was asked too often",
                format!("{answered} `{reason}`: it was asked too often. Try again later."),
            );
        }
        match reply.status {
            401 | 403 if reason == "SERVICE_DISABLED" || reason == "accessNotConfigured" => {
                Fault::new(
                    "Google Play's API not turned on",
                    format!(
                        "The Google Cloud project of `{email}` has not turned on the Google Play \
                         Android Developer API. Choose Enable on its page, and wait a few minutes."
                    ),
                )
            }
            401 | 403 => Fault::new(
                format!("No access to `{app}`"),
                format!(
                    "Google Play does not let `{email}` do this in `{app}`. In Play Console, under \
                     Users and permissions, invite that address and give it \"{may}\" for the \
                     app. It can take a day until Google goes by it."
                ),
            ),
            404 if is_no_app(reply) => Fault::new(
                format!("`{app}` not found"),
                format!(
                    "Google Play has no app `{app}`. Compare the id with Play Console's, and \
                     upload the game's bundle to a testing track there first."
                ),
            ),
            500.. => Fault::passing(
                answered.clone(),
                format!("{answered} `{reason}`. Try again later."),
            ),
            _ => Fault::new(
                answered.clone(),
                format!("{answered} `{reason}`: {}", message(reply)),
            ),
        }
    }

    /// Whether the account may see what was bought in an app. The purchases that were taken
    /// back are asked for, as that needs no purchase to ask by.
    pub fn sees_purchases(&mut self, app: &str) -> Result<(), Fault> {
        let reply = self.call(
            Method::Get,
            app,
            "purchases/voidedpurchases?maxResults=1",
            None,
        )?;
        match reply.status {
            200 => Ok(()),
            _ => {
                let may = "View financial data, orders, and cancellation survey responses";
                Err(self.fault(&reply, app, may))
            }
        }
    }
}
