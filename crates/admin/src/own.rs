//! Which `Host` and `Origin` are the panel's own. The first stops a name that somebody
//! points at this machine's own address, the second another site's page.

use std::net::{IpAddr, SocketAddr};

use crate::address::of_this_machine;

/// Where the panel is opened.
#[derive(Clone, Debug)]
pub(crate) struct Own {
    /// Whether it listens on this machine's own address alone.
    here_alone: bool,
    /// What its own listener speaks.
    scheme: &'static str,
    /// The origin a proxy serves it at, or its own name.
    public: Option<String>,
}

/// Reads `admin-origin`. A password is not to cross a network in the clear, so it is HTTPS
/// for any host but this machine.
pub fn own_origin(text: &str) -> Result<String, String> {
    let origin = placewright_http::cors::origin(text)?;
    let (scheme, authority) = origin.split_once("://").unwrap_or_default();
    let here = matches!(literal(authority), Some(None))
        || matches!(literal(authority), Some(Some(ip)) if of_this_machine(ip));
    if scheme != "https" && !here {
        return Err(format!(
            "the admin panel's `{origin}` would send its password in the clear: give an \
             https:// origin"
        ));
    }
    Ok(without_default_port(&origin).to_owned())
}

/// The host of an authority that is an address, or `localhost`, which is `Some(None)`:
/// what no name server can point elsewhere.
fn literal(authority: &str) -> Option<Option<IpAddr>> {
    if let Ok(at) = authority.parse::<SocketAddr>() {
        return Some(Some(at.ip()));
    }
    let bare = authority.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Some(Some(ip));
    }
    let (host, port) = authority.split_once(':').unwrap_or((authority, "0"));
    (host == "localhost" && port.parse::<u16>().is_ok()).then_some(None)
}

fn without_default_port(origin: &str) -> &str {
    let port = if origin.starts_with("https:") {
        ":443"
    } else {
        ":80"
    };
    origin.strip_suffix(port).unwrap_or(origin)
}

impl Own {
    pub(crate) fn new(listen: IpAddr, https: bool, public: Option<String>) -> Own {
        Own {
            here_alone: of_this_machine(listen),
            scheme: if https { "https" } else { "http" },
            public,
        }
    }

    /// The same listener, with another public origin.
    pub(crate) fn opened_at(&self, public: Option<String>) -> Own {
        Own {
            public,
            ..self.clone()
        }
    }

    /// Whether a `Host` that is an address, or `localhost`, is the panel's listener. Any
    /// port will do, as an SSH tunnel may end at another than the panel's: it is names
    /// that can be pointed here.
    fn is_listener(&self, host: &str) -> bool {
        match literal(host) {
            Some(Some(ip)) => of_this_machine(ip) || !self.here_alone,
            Some(None) => true,
            None => false,
        }
    }

    /// Whether a request's `Host` is the panel's.
    pub(crate) fn has_host(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        let public = self.public.as_deref().is_some_and(|public| {
            let scheme = public
                .split_once("://")
                .map_or("https", |(scheme, _)| scheme);
            without_default_port(&format!("{scheme}://{host}")) == public
        });
        public || self.is_listener(&host)
    }

    /// Whether a request to `host` comes from the panel's own page.
    pub(crate) fn has_origin(&self, origin: &str, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        self.public.as_deref() == Some(origin)
            || self.is_listener(&host)
                && without_default_port(&format!("{}://{host}", self.scheme)) == origin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(public: Option<&str>) -> Own {
        let public = public.map(|text| own_origin(text).unwrap());
        Own::new([127, 0, 0, 1].into(), false, public)
    }

    #[test]
    fn a_name_pointed_at_this_machine_is_not_the_panels() {
        let own = here(None);
        for host in [
            "127.0.0.1:50443",
            "localhost:50443",
            "LOCALHOST:6000",
            "[::1]:50443",
        ] {
            assert!(own.has_host(host), "{host}");
        }
        for host in [
            "evil.example:50443",
            "localhost.evil.example",
            "192.0.2.1:50443",
            "localhost:x",
            "",
        ] {
            assert!(!own.has_host(host), "{host}");
        }
    }

    #[test]
    fn only_the_panels_own_page_may_change_things() {
        let own = here(None);
        let host = "localhost:50443";
        assert!(own.has_origin("http://localhost:50443", host));
        for origin in [
            "http://localhost:3000",
            "http://127.0.0.1:50443",
            "https://localhost:50443",
            "https://evil.example",
            "null",
            "",
        ] {
            assert!(!own.has_origin(origin, host), "{origin}");
        }
    }

    #[test]
    fn behind_a_proxy_the_public_origin_and_a_tunnel_are_both_the_panels() {
        let own = here(Some("https://Play.example.com:443"));
        let public = "https://play.example.com";
        for host in [
            "play.example.com",
            "play.example.com:443",
            "127.0.0.1:50443",
        ] {
            assert!(own.has_host(host), "{host}");
            assert!(own.has_origin(public, host), "{host}");
        }
        assert!(own.has_origin("http://127.0.0.1:50443", "127.0.0.1:50443"));
        assert!(!own.has_host("other.example.com"));
        assert!(!own.has_origin("http://play.example.com", "play.example.com"));
        let ported = here(Some("https://play.example.com:8443"));
        assert!(ported.has_host("play.example.com:8443"));
        assert!(!ported.has_host("play.example.com"));
    }

    #[test]
    fn opened_to_the_network_it_is_any_address_and_no_name() {
        let own = Own::new([0, 0, 0, 0].into(), true, None);
        let host = "203.0.113.5:50443";
        assert!(own.has_host(host) && own.has_origin("https://203.0.113.5:50443", host));
        assert!(!own.has_origin("http://203.0.113.5:50443", host));
        assert!(!own.has_host("play.example.com:50443"));
    }

    #[test]
    fn a_public_origin_is_https() {
        assert!(own_origin("http://play.example.com").is_err());
        assert!(own_origin("https://play.example.com/admin").is_err());
        assert_eq!(
            own_origin("http://localhost:80"),
            Ok("http://localhost".into())
        );
    }
}
