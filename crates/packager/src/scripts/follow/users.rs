//! The keys a game keeps about one player: a follower that is told to gives the number of a
//! player, which only running the game would tell, as the text that stands for it in a
//! [`PlayerKeys`](placewright_roles::PlayerKeys), and a data store as its name and scope.

use std::rc::Rc;

use placewright_roles::USER_ID;

use crate::scripts::follow::seen::{Seen, Val, Why};
use crate::scripts::follow::{At, Env, Follower, MOST_TEXTS};
use crate::scripts::luau::{ExprId, Node};

/// The names, in small letters, of what holds a player's number.
const NAMES: [&str; 6] = [
    "userid",
    "playeruserid",
    "playerid",
    "plruserid",
    "plrid",
    "uid",
];

/// The scope of a store that is asked for without one.
const USUAL_SCOPE: &str = "global";

/// The name and scope of the store that `GetGlobalDataStore` gives.
const GLOBAL: (&str, &str) = ("", "u");

impl Follower<'_> {
    /// From here on, tells the numbers of players and the data stores. What was followed
    /// before is forgotten, as its answers are others.
    pub fn tell_users(&mut self) {
        self.tells_users = true;
        self.known.clear();
        self.known_near.clear();
        self.known_fields.clear();
        self.known_sites.clear();
    }

    /// Puts the text that stands for a player's number in place of why a variable or field
    /// named as one cannot be told.
    pub(super) fn tell_user(&self, at: At, seen: &mut Seen) {
        if seen.why.is_empty() {
            return;
        }
        let tree = self.tree(at);
        let name = match tree.node(at.expr) {
            Node::Name(bind) => tree.bindings[*bind].name,
            Node::Index(_, key) => tree.text(*key).unwrap_or_default(),
            _ => return,
        };
        if NAMES.contains(&name.to_ascii_lowercase().as_str()) {
            seen.why.clear();
            seen.vals.insert(Val::Text(USER_ID.into(), Some(at)));
        }
    }

    /// What the methods give that make a data store, or ask for a player's number.
    pub(super) fn store_or_user(
        &mut self,
        name: &str,
        args: &[ExprId],
        on: At,
        env: &Env,
    ) -> Option<Seen> {
        let (stores, scopes) = match name {
            "GetUserIdFromNameAsync" => return Some(Seen::val(Val::Text(USER_ID.into(), None))),
            "GetGlobalDataStore" => (vec![Some(GLOBAL.0.into())], vec![Some(GLOBAL.1.into())]),
            "GetDataStore" | "GetOrderedDataStore" => {
                let mut texts = |n: usize, usual: Option<&str>| -> Vec<Option<Rc<str>>> {
                    let Some(&expr) = args.get(n) else {
                        return vec![usual.map(Into::into)];
                    };
                    let at = At { expr, ..on };
                    if matches!(self.node(at), Node::Plain) {
                        return vec![usual.map(Into::into)];
                    }
                    let seen = self.eval(at, env);
                    let mut all: Vec<_> = seen.vals.iter().filter_map(text).map(Some).collect();
                    if all.is_empty() || !seen.why.is_empty() {
                        all.push(None);
                    }
                    all
                };
                (texts(0, None), texts(1, Some(USUAL_SCOPE)))
            }
            _ => return None,
        };
        let mut seen = Seen::default();
        for store in &stores {
            for scope in &scopes {
                seen.vals.insert(Val::Store(store.clone(), scope.clone()));
            }
        }
        Some(seen)
    }

    /// `string.format` with every mark filled in.
    pub(super) fn formatted_whole(&mut self, text: &str, args: &[At], env: &Env) -> Seen {
        let mut whole = vec![String::new()];
        let mut args = args.iter();
        let mut rest = text;
        while let Some(at) = rest.find('%') {
            for one in &mut whole {
                one.push_str(&rest[..at]);
            }
            let mark = rest[at + 1..].chars().next();
            rest = rest.get(at + 2..).unwrap_or_default();
            let given: Vec<Rc<str>> = match mark {
                Some('%') => vec!["%".into()],
                // A mark with a width changes what it is given: what comes of it is not told.
                Some('d' | 'i' | 's' | 'u' | '*') => {
                    let Some(&arg) = args.next() else {
                        return Seen::why(Why::Parts);
                    };
                    let seen = self.eval(arg, env);
                    match seen.texts() {
                        Some(texts) => texts,
                        None => return Seen::why(Why::Parts),
                    }
                }
                _ => return Seen::why(Why::Parts),
            };
            if whole.len() * given.len() > MOST_TEXTS {
                return Seen::why(Why::Parts);
            }
            whole = whole
                .iter()
                .flat_map(|start| given.iter().map(move |more| format!("{start}{more}")))
                .collect();
        }
        let mut seen = Seen::default();
        for mut one in whole {
            one.push_str(rest);
            seen.vals.insert(Val::Text(one.into(), None));
        }
        seen
    }
}

/// A value as a key or a name takes it.
fn text(val: &Val) -> Option<Rc<str>> {
    match val {
        Val::Text(text, _) | Val::Number { text, .. } => Some(text.clone()),
        _ => None,
    }
}
