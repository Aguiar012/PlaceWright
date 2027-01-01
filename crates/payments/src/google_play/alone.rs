//! The purchases of a game played alone. Nobody is there who may ask Google, so what is
//! believed is the signature Google puts on each purchase, by the public half of a key that
//! Google keeps for the app. Consuming the purchase is then the app's to do.
//!
//! <https://developer.android.com/reference/com/android/billingclient/api/Purchase>

use std::time::{SystemTime, UNIX_EPOCH};

use base64::prelude::{Engine, BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use placewright_roles::{Begun, Bill, Looked, Order, OrderId};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY};
use serde_json::Value;

use super::{apps, begin, too_many, Tags, LICENCE_KEY};
use crate::{Settings, Teller};

/// How long a purchase that is paid later is waited for. Nobody tells a game played alone
/// that one will never be.
const PENDING_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// What a device hands in for a purchase, in every game: the purchase's token, what Google
/// says of the purchase (`getOriginalJson()`) and Google's signature on that
/// (`getSignature()`). A server asks Google by the first, and a game played alone goes by the
/// other two.
pub fn handed(token: &str, json: &str, signature: &str) -> String {
    let json = BASE64_URL_SAFE_NO_PAD.encode(json);
    format!("{token},{json},{signature}")
}

/// The token in what was handed in, if it can be one: it becomes a part of an address.
pub(super) fn token_of(handed: &str) -> Option<&str> {
    let token = handed.split(',').next()?;
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    let is_token = token.bytes().all(plain) && token.bytes().any(|b| b.is_ascii_alphanumeric());
    is_token.then_some(token)
}

/// The public keys of the game's apps.
pub(super) struct Licences(Vec<Vec<u8>>);

impl Licences {
    /// Reads them as Play Console shows them, with commas between several.
    pub fn read(text: &str) -> Result<Licences, String> {
        let keys = text.split(',').map(|key| {
            let key: String = key.split_whitespace().collect();
            BASE64_STANDARD
                .decode(key)
                .ok()
                .and_then(|der| rsa_of(&der))
        });
        keys.collect::<Option<_>>().map(Licences).ok_or_else(|| {
            "must be the key as Play Console shows it under Licensing, the whole of it, or \
             several with commas between them"
                .to_owned()
        })
    }

    fn signed(&self, json: &[u8], signature: &[u8]) -> bool {
        self.0.iter().any(|key| {
            let key = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY, key);
            key.verify(json, signature).is_ok()
        })
    }
}

/// The next value of some DER: its tag, what is in it, and what comes after it.
fn value(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, der) = der.split_first()?;
    let (&first, der) = der.split_first()?;
    let (length, der) = match first {
        0..=0x7f => (usize::from(first), der),
        0x81 | 0x82 => {
            let (length, der) = der.split_at_checked(usize::from(first & 0x7f))?;
            let length = length
                .iter()
                .fold(0, |all, byte| all << 8 | usize::from(*byte));
            (length, der)
        }
        _ => return None,
    };
    let (inside, after) = der.split_at_checked(length)?;
    Some((tag, inside, after))
}

/// The RSA key in a `SubjectPublicKeyInfo`, as `ring` takes one.
pub(super) fn rsa_of(der: &[u8]) -> Option<Vec<u8>> {
    /// `rsaEncryption`, 1.2.840.113549.1.1.1.
    const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
    let (0x30, info, []) = value(der)? else {
        return None;
    };
    let (0x30, algorithm, key) = value(info)? else {
        return None;
    };
    let (0x06, RSA, _) = value(algorithm)? else {
        return None;
    };
    let (0x03, [0, key @ ..], []) = value(key)? else {
        return None;
    };
    // Two numbers, the first of 2048 bits at least: `ring` takes no shorter key.
    let (0x30, numbers, []) = value(key)? else {
        return None;
    };
    let (0x02, modulus, _) = value(numbers)? else {
        return None;
    };
    (modulus.len() >= 256).then(|| key.to_vec())
}

pub(super) struct Alone {
    apps: Vec<String>,
    licences: Licences,
}

impl Alone {
    pub fn new(settings: &Settings) -> Result<Alone, String> {
        let key = settings.get(LICENCE_KEY).map_or("", String::as_str);
        Ok(Alone {
            apps: apps(settings),
            licences: Licences::read(key).map_err(|why| format!("the licence key {why}"))?,
        })
    }

    pub(super) fn stands(
        &self,
        id: &OrderId,
        order: &Order,
        now_ms: u64,
    ) -> Result<Looked, Looked> {
        let not = |why: &str| Looked::NotIts(why.to_owned());
        let handed = order.token.as_deref().unwrap_or_default();
        let mut parts = handed.splitn(3, ',').skip(1);
        let (Some(token), Some(json), Some(signature)) =
            (token_of(handed), parts.next(), parts.next())
        else {
            return Err(not("it is no purchase of Google Play's"));
        };
        let json = BASE64_URL_SAFE_NO_PAD.decode(json).unwrap_or_default();
        let signature = BASE64_STANDARD.decode(signature).unwrap_or_default();
        let said: Value = serde_json::from_slice(&json).unwrap_or_default();
        let text = |name: &str| said[name].as_str().unwrap_or_default();
        if !self.apps.iter().any(|app| app == text("packageName")) {
            return Err(not("the purchase is of another app"));
        }
        let tags = Tags {
            product: text("productId"),
            account: text("obfuscatedAccountId"),
            order: text("obfuscatedProfileId"),
        };
        tags.are_of(id, order.begun.as_deref().unwrap_or_default())
            .map_err(Looked::NotIts)?;
        match said["purchaseState"].as_i64() {
            None | Some(0) => {}
            Some(1) => return Err(Looked::Over("the purchase was cancelled".to_owned())),
            // Paid later. Nothing is given for it, so it needs no signature.
            _ if now_ms.saturating_sub(order.made_ms) > PENDING_MS => {
                return Err(Looked::Over("the purchase was never paid".to_owned()));
            }
            _ => return Err(Looked::Coming),
        }
        if !self.licences.signed(&json, &signature) {
            return Err(not("the purchase is not signed by Google for this app"));
        }
        if text("purchaseToken") != token {
            return Err(not("the token is of another purchase"));
        }
        let quantity = said["quantity"].as_u64().unwrap_or(1);
        if quantity > 1 {
            return Err(Looked::Over(too_many(quantity)));
        }
        Ok(Looked::ToFinish {
            receipt: match text("orderId") {
                "" => "Google Play".to_owned(),
                order => order.to_owned(),
            },
        })
    }
}

impl Teller for Alone {
    fn begin(&mut self, bill: &Bill) -> Result<Begun, String> {
        begin(bill)
    }

    fn look(&mut self, id: &OrderId, order: &Order) -> Looked {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(0));
        let stands = self.stands(id, order, now);
        stands.unwrap_or_else(|stands| stands)
    }
}
