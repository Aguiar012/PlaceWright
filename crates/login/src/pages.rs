//! A player's trip to a provider's sign-in page: the address of the page, which carries
//! a challenge of the coordinator's, and what the page sent back made a [`SignIn`].
//!
//! Steam's page is OpenID 2.0, Google's OpenID Connect. A program on the player's own
//! machine asks Google for a code, with a proof key (PKCE) that ties the code to it; a
//! page, which can keep no key from one visit to the next that a script could not read,
//! asks for the ID token itself. Nothing here is verified: the identity role does that.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use placewright_roles::{hex, Challenge, Secret, SignIn};
use sha2::{Digest, Sha256};

/// Where Steam's sign-in page is.
pub const STEAM_PAGE: &str = "https://steamcommunity.com/openid/login";
/// Where Google's sign-in page is.
pub const GOOGLE_PAGE: &str = "https://accounts.google.com/o/oauth2/v2/auth";

const OPENID: &str = "http://specs.openid.net/auth/2.0";

/// Whose page, and what is asked of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Steam,
    GoogleCode,
    GoogleToken,
}

/// One trip to a provider's page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trip {
    pub provider: Provider,
    pub challenge: Challenge,
    /// The game's OAuth client id, for Google.
    pub client: String,
    /// What a code is asked for with and given up with: 64 fresh hexadecimal digits.
    pub verifier: Secret,
    /// Where the page sends the player back to, with no query of its own.
    pub back_to: String,
}

impl Trip {
    fn state(&self) -> String {
        hex::encode(&self.challenge.0)
    }

    /// The address of the page to open.
    pub fn address(&self) -> String {
        let state = self.state();
        match self.provider {
            Provider::Steam => {
                let same = format!("{OPENID}/identifier_select");
                with_query(
                    STEAM_PAGE,
                    &[
                        ("openid.ns", OPENID),
                        ("openid.mode", "checkid_setup"),
                        (
                            "openid.return_to",
                            &format!("{}?state={state}", self.back_to),
                        ),
                        ("openid.realm", origin(&self.back_to)),
                        ("openid.identity", &same),
                        ("openid.claimed_id", &same),
                    ],
                )
            }
            Provider::GoogleCode => {
                let key = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.0.as_bytes()));
                with_query(
                    GOOGLE_PAGE,
                    &[
                        ("client_id", &self.client),
                        ("redirect_uri", &self.back_to),
                        ("response_type", "code"),
                        ("scope", "openid profile"),
                        ("state", &state),
                        ("nonce", &state),
                        ("code_challenge", &key),
                        ("code_challenge_method", "S256"),
                        ("prompt", "select_account"),
                    ],
                )
            }
            Provider::GoogleToken => with_query(
                GOOGLE_PAGE,
                &[
                    ("client_id", &self.client),
                    ("redirect_uri", &self.back_to),
                    ("response_type", "id_token"),
                    ("scope", "openid profile"),
                    ("state", &state),
                    ("nonce", &state),
                    ("prompt", "select_account"),
                ],
            ),
        }
    }

    /// Whether what a page sent back is of this trip: it carries the trip's state, which
    /// no other page knows.
    pub fn is_of(&self, fields: &[(String, String)]) -> bool {
        field(fields, "state") == Some(&self.state())
    }

    /// The sign-in of what the page sent back, or words for the player.
    pub fn sign_in(&self, fields: &[(String, String)]) -> Result<SignIn, String> {
        if !self.is_of(fields) {
            return Err("The sign-in page's answer was to another login. Try again.".to_owned());
        }
        let cancelled = || "The sign-in was not finished.".to_owned();
        let challenge = self.challenge;
        Ok(match self.provider {
            Provider::Steam => {
                if field(fields, "openid.mode") != Some("id_res") {
                    return Err(cancelled());
                }
                let of_steam = |(name, _): &&(String, String)| name.starts_with("openid.");
                SignIn::Steam {
                    challenge,
                    fields: fields.iter().filter(of_steam).cloned().collect(),
                }
            }
            Provider::GoogleCode => SignIn::GoogleCode {
                challenge,
                code: Secret(field(fields, "code").ok_or_else(cancelled)?.to_owned()),
                verifier: self.verifier.clone(),
                redirect: self.back_to.clone(),
            },
            Provider::GoogleToken => SignIn::GoogleToken {
                challenge,
                token: Secret(field(fields, "id_token").ok_or_else(cancelled)?.to_owned()),
            },
        })
    }
}

/// The value of a field.
pub fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let mut of_name = fields.iter().filter(|(given, _)| given == name);
    of_name.next().map(|(_, value)| value.as_str())
}

/// The scheme, host and port an address starts with.
pub fn origin(address: &str) -> &str {
    let host = address.find("://").map_or(0, |at| at + 3);
    let end = address[host..].find(['/', '?', '#']);
    end.map_or(address, |end| &address[..host + end])
}

/// An address with a query of these fields.
fn with_query(address: &str, fields: &[(&str, &str)]) -> String {
    format!("{address}?{}", write_query(fields))
}

/// Fields as a query or a form writes them.
pub fn write_query<N: AsRef<str>, V: AsRef<str>>(fields: &[(N, V)]) -> String {
    let mut out = String::new();
    for (name, value) in fields {
        if !out.is_empty() {
            out.push('&');
        }
        escape(name.as_ref(), &mut out);
        out.push('=');
        escape(value.as_ref(), &mut out);
    }
    out
}

fn escape(text: &str, out: &mut String) {
    use std::fmt::Write as _;
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

/// The fields of a query, or of a fragment written as one, without its `?` or `#`.
pub fn read_query(query: &str) -> Vec<(String, String)> {
    let parts = query.split('&').filter(|part| !part.is_empty());
    parts
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (unescape(name), unescape(value))
        })
        .collect()
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let coded = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok());
        match (bytes[at], coded) {
            (_, Some(byte)) => {
                out.push(byte);
                at += 2;
            }
            (b'+', _) => out.push(b' '),
            (byte, _) => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trip(provider: Provider) -> Trip {
        Trip {
            provider,
            challenge: Challenge([0xab; 32]),
            client: "id.example".to_owned(),
            verifier: Secret("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_owned()),
            back_to: "http://127.0.0.1:5000/signed-in".to_owned(),
        }
    }

    fn asked(trip: &Trip) -> Vec<(String, String)> {
        read_query(trip.address().split_once('?').unwrap().1)
    }

    #[test]
    fn each_page_is_asked_for_an_answer_that_comes_back_with_the_challenge() {
        let state = "ab".repeat(32);
        let steam = asked(&trip(Provider::Steam));
        let back = format!("http://127.0.0.1:5000/signed-in?state={state}");
        assert_eq!(field(&steam, "openid.return_to"), Some(back.as_str()));
        assert_eq!(field(&steam, "openid.realm"), Some("http://127.0.0.1:5000"));
        let code = asked(&trip(Provider::GoogleCode));
        assert_eq!(field(&code, "nonce"), Some(state.as_str()));
        // The pair in RFC 7636, appendix B.
        let key = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(field(&code, "code_challenge"), Some(key));
        let token = asked(&trip(Provider::GoogleToken));
        assert_eq!(field(&token, "response_type"), Some("id_token"));
    }

    #[test]
    fn what_a_page_sends_back_is_taken_only_with_the_state_of_its_trip() {
        let state = "ab".repeat(32);
        let steam = trip(Provider::Steam);
        let sent = read_query(&format!(
            "state={state}&openid.mode=id_res&openid.x=a%2Bb+c"
        ));
        let SignIn::Steam { fields, .. } = steam.sign_in(&sent).unwrap() else {
            panic!("not Steam's");
        };
        assert_eq!(fields.len(), 2);
        assert_eq!(field(&fields, "openid.x"), Some("a+b c"));
        assert!(steam.sign_in(&read_query("openid.mode=id_res")).is_err());
        let left = read_query(&format!("state={state}&openid.mode=cancel"));
        assert!(steam.sign_in(&left).unwrap_err().contains("not finished"));
        let google = trip(Provider::GoogleCode);
        let refused = read_query(&format!("state={state}&error=access_denied"));
        assert!(google.sign_in(&refused).is_err());
        let sent = read_query(&format!("state={state}&code=4%2F0A"));
        assert!(matches!(
            google.sign_in(&sent),
            Ok(SignIn::GoogleCode { code, .. }) if code.0 == "4/0A"
        ));
    }
}
