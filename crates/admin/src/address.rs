//! Addresses: whose a request is, what of one is counted, and which are allowed.

use std::fmt;
use std::net::IpAddr;

use axum::http::HeaderMap;

/// Whether an address is this machine's own, which no other can reach or come from.
pub(crate) fn of_this_machine(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// An address as attempts are counted by: one customer of a provider has a whole /64 of
/// IPv6.
pub(crate) fn network(ip: IpAddr) -> IpAddr {
    masked(ip.to_canonical(), 64)
}

/// The address a request is from: the other end of its connection or, when that is a proxy
/// on this machine, the last that `X-Forwarded-For` lists, which is the one the proxy
/// added itself. What comes before it is the client's own word, and so is the whole header
/// from anywhere else.
pub(crate) fn of_request(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    let peer = peer.to_canonical();
    if !of_this_machine(peer) {
        return peer;
    }
    let forwarded = || {
        let last = headers.get_all("x-forwarded-for").iter().next_back()?;
        let last = last.to_str().ok()?.rsplit(',').next()?.trim();
        Some(last.parse::<IpAddr>().ok()?.to_canonical())
    };
    forwarded().unwrap_or(peer)
}

/// The first `bits` of an address, for IPv6; every bit of IPv4 but what `bits` of 32 leave.
fn masked(ip: IpAddr, bits: u32) -> IpAddr {
    match ip {
        IpAddr::V4(v4) if bits < 32 => {
            let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
            IpAddr::V4((u32::from(v4) & mask).into())
        }
        IpAddr::V6(v6) if bits < 128 => {
            let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
            IpAddr::V6((u128::from(v6) & mask).into())
        }
        whole => whole,
    }
}

/// A range of addresses, such as `203.0.113.0/24`; one address is a range of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Range {
    first: IpAddr,
    bits: u32,
}

impl Range {
    fn parse(text: &str) -> Option<Range> {
        let (ip, bits) = match text.split_once('/') {
            Some((ip, bits)) => (ip, Some(bits)),
            None => (text, None),
        };
        let ip = ip.parse::<IpAddr>().ok()?;
        let most = if ip.is_ipv4() { 32 } else { 128 };
        let bits = match bits {
            Some(bits) => bits.parse().ok().filter(|bits| *bits <= most)?,
            None => most,
        };
        let first = masked(ip, bits);
        Some(Range { first, bits })
    }

    fn holds(&self, ip: IpAddr) -> bool {
        ip.is_ipv4() == self.first.is_ipv4() && masked(ip, self.bits) == self.first
    }
}

/// The addresses the panel may be used from; none listed is any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Allowed(Vec<Range>);

impl Allowed {
    /// Reads a list with commas or spaces between. An error says which is no address.
    pub(crate) fn parse(text: &str) -> Result<Allowed, String> {
        let words = text.split([',', ' ', '\n', '\r', '\t', ';']);
        let ranges = words.filter(|word| !word.is_empty()).map(|word| {
            Range::parse(word).ok_or_else(|| {
                format!(
                    "{word:?} is no address. Give one such as 203.0.113.24, or a range such as \
                     203.0.113.0/24"
                )
            })
        });
        ranges.collect::<Result<_, _>>().map(Allowed)
    }

    pub(crate) fn holds(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.0.is_empty() || self.0.iter().any(|range| range.holds(ip))
    }
}

impl fmt::Display for Allowed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, range) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}", range.first)?;
            if range.bits != if range.first.is_ipv4() { 32 } else { 128 } {
                write!(f, "/{}", range.bits)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn an_ipv6_address_is_counted_as_its_64() {
        assert_eq!(network(ip("2001:db8::1")), network(ip("2001:db8::ffff:1")));
        assert_ne!(network(ip("2001:db8::1")), network(ip("2001:db8:0:1::1")));
        assert_ne!(network(ip("192.0.2.1")), network(ip("192.0.2.2")));
        assert_eq!(network(ip("::ffff:192.0.2.1")), ip("192.0.2.1"));
    }

    #[test]
    fn a_proxys_word_is_taken_from_this_machine_alone() {
        let mut headers = HeaderMap::new();
        let said = "9.9.9.9, 203.0.113.7".parse().unwrap();
        headers.insert("x-forwarded-for", said);
        let here = ip("127.0.0.1");
        assert_eq!(of_request(here, &headers), ip("203.0.113.7"));
        assert_eq!(of_request(ip("192.0.2.1"), &headers), ip("192.0.2.1"));
        assert_eq!(of_request(here, &HeaderMap::new()), here);
        headers.append("x-forwarded-for", "203.0.113.8".parse().unwrap());
        assert_eq!(of_request(here, &headers), ip("203.0.113.8"));
    }

    #[test]
    fn a_list_holds_its_ranges_and_an_empty_one_all() {
        let list = Allowed::parse("203.0.113.9/24, 2001:db8::/32 192.0.2.1").unwrap();
        assert_eq!(list.to_string(), "203.0.113.0/24, 2001:db8::/32, 192.0.2.1");
        for inside in [
            "203.0.113.200",
            "2001:db8:5::1",
            "192.0.2.1",
            "::ffff:192.0.2.1",
        ] {
            assert!(list.holds(ip(inside)), "{inside}");
        }
        for outside in ["203.0.114.1", "2001:db9::1", "192.0.2.2", "127.0.0.1"] {
            assert!(!list.holds(ip(outside)), "{outside}");
        }
        assert!(Allowed::parse(" ").unwrap().holds(ip("192.0.2.1")));
        assert!(Allowed::parse("0.0.0.0/0").unwrap().holds(ip("192.0.2.1")));
        for wrong in ["here", "1.2.3.4/33", "1.2.3", "1.2.3.4/x", "::/129"] {
            assert!(Allowed::parse(wrong).is_err(), "{wrong}");
        }
    }
}
