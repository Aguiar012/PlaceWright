//! The game's text filter: the built-in list of words, with the developer's own, or a
//! service of theirs.

use std::time::Duration;

use placewright_roles::{FilterRequest, RequestId, TextFilter, WordFilter};
use serde_json::{json, Value};
use ureq::Agent;
use url::Url;

use crate::client::{agent, Reach};
use crate::pool::Pool;

/// How long the service has to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// The most an answer of the service may hold.
const LARGEST: u64 = 1024 * 1024;

/// Asks a service of the developer's how a text may be shown. Each text is a `POST` of
/// `{"text", "from", "to", "context"}`, where `to` is null for everyone, and the service
/// answers 200 with `{"text"}`. The service may be on the developer's own network.
pub struct ServiceFilter(Pool<FilterRequest, Result<String, String>>);

impl ServiceFilter {
    /// The filter at an `http` or `https` address. It may hold a key, so it is never
    /// written out.
    pub fn new(address: &str) -> Result<ServiceFilter, String> {
        let url = Url::parse(address)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"));
        let url = url.ok_or("the text filter's address is not an http or https one")?;
        let agent = agent(Reach::Everywhere);
        Ok(ServiceFilter(Pool::new(move |request| {
            ask(&agent, url.as_str(), &request)
        })))
    }
}

impl TextFilter for ServiceFilter {
    fn request(&mut self, request: FilterRequest) -> RequestId {
        self.0.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, Result<String, String>)> {
        self.0.poll()
    }
}

fn ask(agent: &Agent, address: &str, request: &FilterRequest) -> Result<String, String> {
    let body = json!({
        "text": request.text,
        "from": request.from.0,
        "to": request.to.map(|user| user.0),
        "context": request.context.name(),
    });
    let sent = agent
        .post(address)
        .config()
        .timeout_global(Some(PATIENCE))
        .build()
        .header("content-type", "application/json")
        .send(body.to_string());
    // Its own words may hold the address.
    let mut answer = sent.map_err(|error| match error {
        ureq::Error::Timeout(_) => "the text filter took too long".to_owned(),
        _ => "the text filter could not be reached".to_owned(),
    })?;
    if answer.status().as_u16() != 200 {
        return Err(format!(
            "the text filter answered {}",
            answer.status().as_u16()
        ));
    }
    let read = answer.body_mut().with_config().limit(LARGEST).read_to_vec();
    let answer: Option<Value> = read
        .ok()
        .and_then(|read| serde_json::from_slice(&read).ok());
    match answer.as_ref().and_then(|answer| answer["text"].as_str()) {
        Some(text) => Ok(text.to_owned()),
        None => Err("the text filter answered with no text".to_owned()),
    }
}

/// The words hidden in every game that says nothing else.
const WORDS: &str = include_str!("words.txt");

/// The setting that has every text shown as it was written.
pub const NO_FILTER: &str = "none";

/// The text filter of a setting: the address of a service, or a file of words, which `read`
/// reads, beside the built-in ones. With no setting it is the built-in words, and with
/// [`NO_FILTER`] there is none.
pub fn text_filter(
    setting: Option<&str>,
    read: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Option<Box<dyn TextFilter>>, String> {
    Ok(match setting {
        None => Some(Box::new(WordFilter::new(WORDS))),
        Some(NO_FILTER) => None,
        Some(address) if address.contains("://") => Some(Box::new(ServiceFilter::new(address)?)),
        Some(file) => {
            let own = read(file)?;
            Some(Box::new(WordFilter::new(&format!("{WORDS}\n{own}"))))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is said in a game with no harm is shown as it is, and what is not is hidden.
    #[test]
    fn the_built_in_words_leave_a_games_talk_alone() {
        let filter = WordFilter::new(WORDS);
        for fine in [
            "gg, that boss fight was hardcore! total domination",
            "this map sucks, lets go to the big black castle",
            "I need an assist, pass me the glasses in the classic class",
            "Scunthorpe, Essex, Sussex and Middlesex",
            "grab the bass, a cocktail, a peacock and a shuttlecock",
            "meet at 455, seat 5, or 1337 in 10 minutes",
            "my grandma has a Maine Coon, poof it was gone",
            "I am gay, he is trans, she is a lesbian, their sexuality is theirs",
            "analysis of the title: therapist, grape, drape, scrape",
            "snatch the coin, escort the king, kill the zombie",
            "butter, button, Dickens, cucumber, document, accumulate",
            "as is, as.is, he said as much. A.S. Roma",
        ] {
            assert_eq!(filter.filter(fine), fine);
        }
        for bad in [
            "shit", "SH1T", "sh!t", "fuuuck", "f.u.c.k", "a$$", "kys", "b1tch",
        ] {
            let shown = filter.filter(bad);
            assert!(shown.chars().all(|c| c == '#'), "{bad} is shown as {shown}");
        }
    }
}
