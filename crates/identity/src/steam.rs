//! Steam's sign-in page, which is OpenID 2.0: what it sends back is an assertion, that
//! Steam itself is asked to confirm.

use placewright_login::pages::{field, origin, write_query, STEAM_PAGE};
use placewright_roles::{hex, Challenge, Credential, LoginError, LoginRefusal};

use crate::accounts::{name_of, Proved};
use crate::outside::Outside;

/// What a Steam user's claimed id starts with, before the SteamID64.
const CLAIMED: &str = "https://steamcommunity.com/openid/id/";

/// The fields Steam has to have signed for the rest to be believed.
const SIGNED: [&str; 5] = [
    "op_endpoint",
    "claimed_id",
    "identity",
    "return_to",
    "response_nonce",
];

/// Whether the player was sent back to a place of this game's: a port on their own
/// machine, where the game listens, or one of `pages`, the origins its page is served
/// from. Another site may have a player sign in to it, and then hold an assertion that
/// is good but for where it was sent.
fn came_back_here(return_to: &str, challenge: &Challenge, pages: &[String]) -> bool {
    let Some((back_to, query)) = return_to.split_once('?') else {
        return false;
    };
    let from = origin(back_to);
    let own_port = from.strip_prefix("http://127.0.0.1:");
    let own = own_port.is_some_and(|port| port.parse::<u16>().is_ok());
    query == format!("state={}", hex::encode(&challenge.0))
        && (own || pages.iter().any(|page| page == from))
}

/// Who an assertion proves signed in, once Steam has confirmed it.
pub(crate) fn verify(
    fields: &[(String, String)],
    challenge: &Challenge,
    pages: &[String],
    outside: &dyn Outside,
) -> Result<Proved, LoginError> {
    let unproven = || LoginError::Refused(LoginRefusal::Unproven);
    let names: std::collections::HashSet<_> = fields.iter().map(|(name, _)| name).collect();
    let of = |name: &str| field(fields, &format!("openid.{name}")).unwrap_or_default();
    let signed: Vec<&str> = of("signed").split(',').collect();
    let id = of("claimed_id").strip_prefix(CLAIMED).unwrap_or_default();
    let sound = names.len() == fields.len()
        && fields.iter().all(|(name, _)| name.starts_with("openid."))
        && of("mode") == "id_res"
        && of("op_endpoint") == STEAM_PAGE
        && of("identity") == of("claimed_id")
        && (1..=20).contains(&id.len())
        && id.bytes().all(|digit| digit.is_ascii_digit())
        && SIGNED.iter().all(|name| signed.contains(name))
        && came_back_here(of("return_to"), challenge, pages);
    if !sound {
        return Err(unproven());
    }
    let asked: Vec<(&str, &str)> = fields
        .iter()
        .map(|(name, value)| match name.as_str() {
            "openid.mode" => ("openid.mode", "check_authentication"),
            name => (name, value.as_str()),
        })
        .collect();
    let answer = outside
        .post(STEAM_PAGE, &write_query(&asked))
        .map_err(|why| LoginError::Failed(format!("Steam did not answer: {why}")))?;
    if !answer.lines().any(|line| line.trim() == "is_valid:true") {
        return Err(unproven());
    }
    // The profile is public, and has the name even when the rest is private. With no
    // answer the player is let in without it.
    let profile = outside.get(&format!("https://steamcommunity.com/profiles/{id}?xml=1"));
    Ok(Proved {
        credential: Credential::Steam(id.to_owned()),
        name: profile.ok().as_deref().and_then(persona),
    })
}

/// The name in a Steam profile's XML.
fn persona(profile: &str) -> Option<String> {
    let (_, rest) = profile.split_once("<steamID>")?;
    let (name, _) = rest.split_once("</steamID>")?;
    let name = name.trim();
    let bare = name
        .strip_prefix("<![CDATA[")
        .and_then(|name| name.strip_suffix("]]>"));
    name_of(bare.unwrap_or(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_read_from_a_profile() {
        let of = |inner: &str| persona(&format!("<profile><steamID>{inner}</steamID>"));
        assert_eq!(of("<![CDATA[Ada <3]]>"), Some("Ada <3".to_owned()));
        assert_eq!(of("<![CDATA[ ]]>"), None);
        assert_eq!(persona("<response><error/></response>"), None);
    }
}
