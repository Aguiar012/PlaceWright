//! The login a client keeps between runs, so that a player logs in once.

use placewright_roles::{hex, EnterAs, SessionToken};

const GUEST: &str = "guest";
const SESSION: &str = "session ";

/// A kept login as text: that Guest was chosen, or a session's token. The guest's key is
/// kept apart from it, and outlives it.
pub fn to_text(entry: &EnterAs) -> String {
    match entry {
        EnterAs::Guest => GUEST.to_owned(),
        EnterAs::Session(token) => format!("{SESSION}{}", hex::encode(&token.0)),
    }
}

/// The login a text keeps; `None` for one that is not such a text.
pub fn from_text(text: &str) -> Option<EnterAs> {
    let text = text.trim_end();
    if text == GUEST {
        return Some(EnterAs::Guest);
    }
    let token = hex::decode_array(text.strip_prefix(SESSION)?)?;
    Some(EnterAs::Session(SessionToken(token)))
}

/// Where a client keeps its login: a file for a native client, the browser's storage for
/// a page. What cannot be kept or read is no error: the player logs in again.
pub trait LoginStore {
    fn load(&mut self) -> Option<EnterAs>;
    fn keep(&mut self, entry: &EnterAs) -> Result<(), String>;
    fn forget(&mut self);
}

/// A login kept in memory alone.
#[derive(Debug, Default)]
pub struct MemoryLoginStore(pub Option<EnterAs>);

impl LoginStore for MemoryLoginStore {
    fn load(&mut self) -> Option<EnterAs> {
        self.0.clone()
    }

    fn keep(&mut self, entry: &EnterAs) -> Result<(), String> {
        self.0 = Some(entry.clone());
        Ok(())
    }

    fn forget(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_login_reads_back() {
        for entry in [EnterAs::Guest, EnterAs::Session(SessionToken([9; 32]))] {
            assert_eq!(from_text(&format!("{}\n", to_text(&entry))), Some(entry));
        }
        for wrong in ["", "guests", "session", "session 00", "session zz"] {
            assert_eq!(from_text(wrong), None, "{wrong}");
        }
    }
}
