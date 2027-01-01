//! What a place's scripts keep of players and send elsewhere, as far as their source tells.

use std::collections::BTreeSet;

use placewright_roles::PlayerKeys;

use crate::purchases::is_service;
use crate::scripts::follow::{At, Follower};
use crate::scripts::luau::Node;

/// What the scripts of a place keep and send.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keeps {
    /// Whether they use the data store, in which a game saves.
    pub saves: bool,
    /// Whether they use the memory store, which keeps things for a while.
    pub memory: bool,
    /// Where they send requests over the web, as `Full.Name:line: PostAsync`.
    pub asks: Vec<String>,
    /// The hosts of the addresses written in a game that does.
    pub hosts: BTreeSet<String>,
    /// The keys of the data stores that are about one player.
    pub player_keys: BTreeSet<PlayerKeys>,
    /// Where they use a data store with a key that cannot be told, which may be about one
    /// player, as `Full.Name:line: SetAsync`.
    pub untold_keys: Vec<String>,
}

impl Keeps {
    /// What all of a game's places do together.
    pub fn of_all<'a>(all: impl IntoIterator<Item = &'a Keeps>) -> Keeps {
        let mut sum = Keeps::default();
        for one in all {
            sum.saves |= one.saves;
            sum.memory |= one.memory;
            sum.asks.extend(one.asks.iter().cloned());
            sum.hosts.extend(one.hosts.iter().cloned());
            sum.player_keys.extend(one.player_keys.iter().cloned());
            sum.untold_keys.extend(one.untold_keys.iter().cloned());
        }
        sum
    }
}

/// The calls of `HttpService` that go out, with whether no other service has one of the name.
const CALLS: [(&str, bool); 3] = [
    ("RequestAsync", true),
    ("PostAsync", true),
    ("GetAsync", false),
];

/// Reads the scripts of a place.
pub fn scan(follow: &mut Follower<'_>) -> Keeps {
    let mut keeps = Keeps::default();
    let scripts = follow.scripts;
    for (script, one) in scripts.iter().enumerate() {
        for expr in 0..one.tree.exprs.len() {
            let at = At { script, expr };
            let (on, name) = match one.tree.node(expr) {
                Node::Text("DataStoreService") => {
                    keeps.saves = true;
                    continue;
                }
                Node::Text("MemoryStoreService") => {
                    keeps.memory = true;
                    continue;
                }
                Node::Text(text) => {
                    keeps.hosts.extend(host_of(text));
                    continue;
                }
                Node::Method(on, name, _) => (*on, *name),
                Node::Index(on, key) => match one.tree.text(*key) {
                    Some(name) => (*on, name),
                    None => continue,
                },
                _ => continue,
            };
            let Some((_, is_its_own)) = CALLS.iter().find(|(call, _)| *call == name) else {
                continue;
            };
            let on = At { script, expr: on };
            if *is_its_own || is_service(follow, on, "HttpService", &["http"]) {
                let line = follow.line(at);
                keeps.asks.push(format!("{}:{line}: {name}", one.name));
            }
        }
    }
    if keeps.asks.is_empty() {
        keeps.hosts.clear();
    }
    keeps
}

/// The host of an address in a text that begins with one.
fn host_of(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#', ':']).next()?;
    let is_part = |part: &str| {
        let good = |c: char| c.is_ascii_alphanumeric() || c == '-';
        !part.is_empty() && part.chars().all(good)
    };
    let looks_like_address = host.contains('.') && host.split('.').all(is_part);
    looks_like_address.then(|| host.to_ascii_lowercase())
}
