//! The ways to log in to a game.

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};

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

    /// Why a player could not log in with Steam from a page at this address, in words for
    /// whoever chose it. `None` if they could, or Steam is no way to log in.
    ///
    /// Steam's site answers "Access Denied" to a login that would come back to the player's
    /// own machine at the port its scheme has by default. Any other port of that machine
    /// does, and any port of another, as one on the same network.
    pub fn steam_refuses(&self, page: &str) -> Option<String> {
        let (scheme, rest) = page.trim().split_once("://")?;
        let authority = rest.split(['/', '?', '#']).next()?;
        let default = if scheme.eq_ignore_ascii_case("https") {
            "443"
        } else {
            "80"
        };
        // The colons of an IPv6 address are in its brackets.
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => (host, port),
            _ => (authority, default),
        };
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        (self.steam && port == default && is_this_machine(bare)).then(|| {
            format!(
                "Steam Login will not work in a browser at `{page}`: Steam refuses to send a \
                 player back to this machine at port {default}. Use another port, such as \
                 `{scheme}://{host}:8080`"
            )
        })
    }

    /// These with no secret, for what leaves the developer's hands.
    pub fn told(&self) -> Logins {
        Logins {
            google_secret: None,
            ..self.clone()
        }
    }
}

/// Whether a host, an IPv6 one with no brackets, is the machine's own: `localhost`,
/// `127.x` or `::1`.
pub fn is_this_machine(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| match ip {
            IpAddr::V4(ip) => ip.octets()[0] == 127,
            IpAddr::V6(ip) => ip == Ipv6Addr::LOCALHOST,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Steam's site answered each when it was asked.
    #[test]
    fn steam_refuses_this_machine_at_the_default_port_alone() {
        let steam = Logins {
            steam: true,
            ..Logins::default()
        };
        for page in [
            "http://127.0.0.1",
            "http://127.0.0.1/",
            "http://127.0.0.1:80",
            "http://127.1.2.3",
            "http://localhost",
            "http://LOCALHOST",
            "http://[::1]",
            "https://localhost",
            "https://127.0.0.1:443",
        ] {
            let why = steam.steam_refuses(page).expect(page);
            assert!(why.contains(page) && why.contains(":8080`"), "{why}");
            assert_eq!(Logins::default().steam_refuses(page), None);
        }
        for page in [
            "http://127.0.0.1:8080",
            "http://localhost:81",
            "http://[::1]:8080",
            "https://localhost:50000",
            "http://192.168.1.5",
            "http://10.0.0.5:80",
            "https://play.example.com",
            "",
        ] {
            assert_eq!(steam.steam_refuses(page), None, "{page}");
        }
    }
}
