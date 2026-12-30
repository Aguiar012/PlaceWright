//! The ways to log in to a game.

use std::fmt;

/// The ways a player may log in to the game, as its developer or its host chose, and what
/// Google knows the game by.
#[derive(Clone, PartialEq, Eq)]
pub struct Logins {
    /// As a guest, by a key made on the player's machine.
    pub guest: bool,
    /// With a Steam account.
    pub steam: bool,
    /// With a Google account.
    pub google: bool,
    /// With an email and a password.
    pub email: bool,
    /// The Google OAuth client id of the game's programs, of the desktop kind.
    pub google_client: Option<String>,
    /// The secret Google gives with that client id. No client is told it.
    pub google_secret: Option<String>,
    /// The Google OAuth client id of the game's page, of the web kind.
    pub google_web_client: Option<String>,
}

impl Default for Logins {
    /// Guests alone.
    fn default() -> Self {
        Logins {
            guest: true,
            steam: false,
            google: false,
            email: false,
            google_client: None,
            google_secret: None,
            google_web_client: None,
        }
    }
}

impl fmt::Debug for Logins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Logins({})", self.words().join(" "))
    }
}

impl Logins {
    /// The ways chosen, by name.
    pub fn words(&self) -> Vec<&'static str> {
        [
            (self.guest, "guest"),
            (self.steam, "steam"),
            (self.google, "google"),
            (self.email, "email"),
        ]
        .into_iter()
        .filter_map(|(chosen, word)| chosen.then_some(word))
        .collect()
    }

    /// Chooses the ways named, and no other. An error is a word that names none.
    pub fn set_ways<'a>(
        &mut self,
        words: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), &'a str> {
        (self.guest, self.steam, self.google, self.email) = (false, false, false, false);
        for word in words {
            match word {
                "guest" => self.guest = true,
                "steam" => self.steam = true,
                "google" => self.google = true,
                "email" => self.email = true,
                other => return Err(other),
            }
        }
        Ok(())
    }

    /// Whether the player is asked how to log in: when there is any way but as a guest.
    pub fn has_screen(&self) -> bool {
        self.steam || self.google || self.email
    }

    /// These as a page offers them: with Google only if it knows the page.
    pub fn on_a_page(&self) -> Logins {
        Logins {
            google: self.google && self.google_web_client.is_some(),
            ..self.clone()
        }
    }

    /// These with no secret, for what leaves the developer's hands.
    pub fn told(&self) -> Logins {
        Logins {
            google_secret: None,
            ..self.clone()
        }
    }
}
