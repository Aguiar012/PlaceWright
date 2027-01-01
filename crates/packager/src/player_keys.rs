//! Which keys of a game's data stores are about one player, so that they are erased when the
//! player deletes their account.
//!
//! They are found where the scripts make them, as `"player-" .. player.UserId`, and the
//! developer writes down the others in the project file, as `[[player-data]]`. A key that is
//! only known as the game runs is told to the developer: nothing else can find it.

use std::collections::BTreeSet;

use placewright_roles::{PlayerKeys, USER_ID};

use crate::project::Project;
use crate::report::PlaceReport;
use crate::scripts::follow::{At, Follower, Val};
use crate::scripts::luau::{Goes, Node, Tree};
use crate::store_page::Keeps;

/// The calls of a data store that are given a key first, with whether they write.
const CALLS: [(&str, bool); 5] = [
    ("SetAsync", true),
    ("UpdateAsync", true),
    ("IncrementAsync", true),
    ("GetAsync", false),
    ("RemoveAsync", false),
];

/// What gives a memory store, whose calls have the same names. What is in one ends by itself.
const MEMORY: [&str; 2] = ["GetHashMap", "GetSortedMap"];

/// What the developer does about a key that cannot be told.
pub const WHAT_TO_DO: &str =
    "if one of these is about one player, it is not erased with their account: write its key in \
     the project file, as [[player-data]] with store = \"Coins\" and key = \"player-{UserId}\"";

/// Every key of a game that is known to be about one player, and where there may be more.
pub fn of_project(project: &Project, reports: &[PlaceReport]) -> (Vec<PlayerKeys>, Vec<String>) {
    let keeps = Keeps::of_all(reports.iter().map(|report| &report.keeps));
    let mut all = keeps.player_keys;
    all.extend(project.player_data.iter().cloned());
    (all.into_iter().collect(), keeps.untold_keys)
}

/// Keys as the developer reads them: ``the key `player-{UserId}` of the store `Coins` ``.
pub fn in_words(keys: &PlayerKeys) -> String {
    let mut words = match &keys.key {
        Some(key) => format!("the key `{key}`"),
        None => "every key".to_owned(),
    };
    words += &match keys.store.as_str() {
        "" => return words + " of the global data store",
        store => format!(" of the store `{store}`"),
    };
    if keys.scope != "global" {
        words += &format!(" in the scope `{}`", keys.scope);
    }
    words
}

/// Adds what the scripts of a place keep about one player.
pub fn scan(follow: &mut Follower<'_>, keeps: &mut Keeps) {
    follow.tell_users();
    let scripts = follow.scripts;
    for (script, one) in scripts.iter().enumerate() {
        for expr in 0..one.tree.exprs.len() {
            let Some((on, name, key)) = call(&one.tree, expr) else {
                continue;
            };
            let Some((_, writes)) = CALLS.iter().find(|(call, _)| *call == name) else {
                continue;
            };
            let at = |expr| At { script, expr };
            let (found, untold) = keys_of(follow, at(on), at(key), *writes);
            keeps.player_keys.extend(found);
            if untold {
                let line = follow.line(at(expr));
                let said = format!("{}:{line}: {name}", one.name);
                keeps.untold_keys.push(said);
            }
        }
    }
}

/// The store, the name and the key of a call: `store:SetAsync(key, value)`,
/// `store.SetAsync(store, key, value)`, or `pcall(store.SetAsync, store, key, value)`.
fn call<'t>(tree: &Tree<'t>, expr: usize) -> Option<(usize, &'t str, usize)> {
    match tree.node(expr) {
        Node::Method(on, name, args) => Some((*on, name, *args.first()?)),
        Node::Index(on, name) => {
            let Goes::Into(into) = tree.exprs[expr].goes else {
                return None;
            };
            let Node::Call(callee, args) = tree.node(into) else {
                return None;
            };
            // The first thing given is the store itself.
            let key = match args.iter().position(|&arg| arg == expr) {
                Some(at) => at + 2,
                None if *callee == expr => 1,
                None => return None,
            };
            Some((*on, tree.text(*name)?, *args.get(key)?))
        }
        _ => None,
    }
}

/// The keys about one player that a call is given, and whether there may be others.
fn keys_of(
    follow: &mut Follower<'_>,
    on: At,
    key: At,
    writes: bool,
) -> (BTreeSet<PlayerKeys>, bool) {
    let on = follow.follow(on, &None);
    let mut found = BTreeSet::new();
    let stores = on.vals.iter().filter_map(|val| match val {
        Val::Store(store, scope) => Some((store.as_deref(), scope.as_deref())),
        _ => None,
    });
    let stores: Vec<_> = stores.collect();
    if stores.is_empty() {
        // Something of another kind, or one that a module of somebody else hands about.
        let other = on.objects().next().is_some()
            || on.why.iter().any(|why| {
                matches!(why, crate::scripts::follow::Why::Result(name)
                    if MEMORY.contains(&name.as_str()))
            });
        return (found, writes && !other);
    }
    let seen = follow.follow(key, &None);
    let texts = seen.vals.iter().filter_map(|val| match val {
        Val::Text(text, _) | Val::Number { text, .. } => Some(&**text),
        _ => None,
    });
    let texts: Vec<_> = texts.collect();
    let sure = seen.why.is_empty() && !texts.is_empty();
    let mut untold = false;
    for (store, scope) in stores {
        let (Some(store), Some(scope)) = (store, scope) else {
            untold = true;
            continue;
        };
        let mut add = |key: Option<&str>| {
            let keys = PlayerKeys {
                store: store.to_owned(),
                scope: scope.to_owned(),
                key: key.map(str::to_owned),
            };
            let good = keys.check().is_ok();
            if good {
                found.insert(keys);
            }
            good
        };
        // A store of one player's own is theirs whatever its keys are.
        if store.contains(USER_ID) || scope.contains(USER_ID) {
            untold |= !add(None);
            continue;
        }
        for text in texts.iter().filter(|text| text.contains(USER_ID)) {
            untold |= !add(Some(text));
        }
        untold |= !sure;
    }
    (found, untold)
}
