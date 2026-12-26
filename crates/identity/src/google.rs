//! Google's sign-in page, which is OpenID Connect: it leads to an ID token, signed by
//! Google, that says who signed in, to which game and in answer to which challenge.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use placewright_login::pages::write_query;
use placewright_pack::Logins;
use placewright_roles::{hex, Challenge, Credential, LoginError, LoginRefusal, Secret};
use ring::signature::{RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256};
use serde_json::Value;

use crate::accounts::{name_of, Proved};
use crate::outside::Outside;

const TOKENS: &str = "https://oauth2.googleapis.com/token";
const KEYS: &str = "https://www.googleapis.com/oauth2/v3/certs";
const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];

/// How long keys are used before they are asked for again, and how soon they may be when
/// a token names one that is not among them, in milliseconds.
const KEYS_LIFETIME_MS: u64 = 6 * 3_600_000;
const KEYS_AGAIN_MS: u64 = 60_000;

/// Google's published keys, by id: each a modulus and an exponent.
#[derive(Default)]
pub(crate) struct Keys(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    keys: HashMap<String, (Vec<u8>, Vec<u8>)>,
    asked_ms: Option<u64>,
}

fn unproven() -> LoginError {
    LoginError::Refused(LoginRefusal::Unproven)
}

fn decoded(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

impl Keys {
    fn key(
        &self,
        id: &str,
        now_ms: u64,
        outside: &dyn Outside,
    ) -> Result<(Vec<u8>, Vec<u8>), LoginError> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let age = kept.asked_ms.map(|asked| now_ms.saturating_sub(asked));
        let known = kept.keys.contains_key(id);
        let ask = age.is_none_or(|age| age >= KEYS_LIFETIME_MS || !known && age >= KEYS_AGAIN_MS);
        if ask {
            let text = outside
                .get(KEYS)
                .map_err(|why| LoginError::Failed(format!("Google did not answer: {why}")))?;
            let list: Value = serde_json::from_str(&text).unwrap_or_default();
            let read = |key: &Value| {
                let part = |name: &str| decoded(key[name].as_str()?);
                Some((key["kid"].as_str()?.to_owned(), (part("n")?, part("e")?)))
            };
            let keys = list["keys"].as_array().into_iter().flatten();
            kept.keys = keys.filter_map(read).collect();
            kept.asked_ms = Some(now_ms);
        }
        kept.keys.get(id).cloned().ok_or_else(unproven)
    }
}

/// Gives a code up for the ID token it stands for.
pub(crate) fn trade(
    logins: &Logins,
    code: &Secret,
    verifier: &Secret,
    redirect: &str,
    outside: &dyn Outside,
) -> Result<Secret, LoginError> {
    let client = logins.google_client.as_deref().unwrap_or_default();
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("client_id", client),
        ("code", &code.0),
        ("code_verifier", &verifier.0),
        ("redirect_uri", redirect),
    ];
    if let Some(secret) = &logins.google_secret {
        form.push(("client_secret", secret));
    }
    let answer = outside
        .post(TOKENS, &write_query(&form))
        .map_err(|why| LoginError::Failed(format!("Google did not take the login: {why}")))?;
    let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
    let token = answer["id_token"].as_str().ok_or_else(unproven)?;
    Ok(Secret(token.to_owned()))
}

/// Who an ID token proves signed in: that Google signed it, for the client id `client`,
/// in answer to `challenge`, and that its time is not up.
pub(crate) fn verify(
    token: &Secret,
    client: Option<&str>,
    challenge: &Challenge,
    now_ms: u64,
    keys: &Keys,
    outside: &dyn Outside,
) -> Result<Proved, LoginError> {
    let (signed, signature) = token.0.rsplit_once('.').ok_or_else(unproven)?;
    let (head, claims) = signed.split_once('.').ok_or_else(unproven)?;
    let json = |text: &str| -> Option<Value> { serde_json::from_slice(&decoded(text)?).ok() };
    let head = json(head).ok_or_else(unproven)?;
    let claims = json(claims).ok_or_else(unproven)?;
    let signature = decoded(signature).ok_or_else(unproven)?;
    let now = now_ms / 1000;
    let (issuer, subject) = (claims["iss"].as_str(), claims["sub"].as_str());
    let sound = head["alg"] == "RS256"
        && issuer.is_some_and(|issuer| ISSUERS.contains(&issuer))
        && client.is_some_and(|client| claims["aud"] == client)
        && claims["exp"].as_u64().is_some_and(|until| now < until)
        && claims["nonce"] == hex::encode(&challenge.0)
        && subject.is_some_and(|subject| (1..=255).contains(&subject.len()));
    let (true, Some(key), Some(subject)) = (sound, head["kid"].as_str(), subject) else {
        return Err(unproven());
    };
    let (n, e) = keys.key(key, now_ms, outside)?;
    RsaPublicKeyComponents { n, e }
        .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &signature)
        .map_err(|_| unproven())?;
    Ok(Proved {
        credential: Credential::Google(subject.to_owned()),
        name: claims["name"].as_str().and_then(name_of),
    })
}
