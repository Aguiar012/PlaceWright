//! How a game's pack says people look: its outfits, its users and everyone. The host
//! brings the list, which `placewright_native::details` writes.

use std::collections::BTreeMap;
use std::fmt;

use placewright_core::{DataModel, InstanceId};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::{Map, Value as Json};

use super::choice::{Choice, Offer, CHOICE};
use super::look;

/// What the pack says, and the descriptions made of it so far.
#[derive(Debug, Default)]
pub(crate) struct Offered {
    /// Whether the host is still to bring it.
    pub(crate) coming: bool,
    list: Map<String, Json>,
    /// What players may choose, if they do.
    pub(crate) offer: Option<Offer>,
    made: BTreeMap<(&'static str, i64), InstanceId>,
}

/// The parts of the list, each by id.
const OUTFITS: &str = "Outfits";
const USERS: &str = "Users";

/// The part that says how everyone looks of whom nothing else is known.
const EVERYONE: &str = "Everyone";

/// The parts that say nothing of how people look. A game's assets are most of the list.
const OTHERS: [&str; 3] = ["Assets", "Bundles", "Places"];

/// The list without [`OTHERS`].
struct Looks(Map<String, Json>);

impl<'de> Deserialize<'de> for Looks {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Looks, D::Error> {
        struct Reading;
        impl<'de> Visitor<'de> for Reading {
            type Value = Looks;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("the list of a game's pack")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Looks, A::Error> {
                let mut looks = Map::new();
                while let Some(part) = map.next_key::<String>()? {
                    if OTHERS.contains(&&*part) {
                        map.next_value::<IgnoredAny>()?;
                    } else {
                        looks.insert(part, map.next_value()?);
                    }
                }
                Ok(Looks(looks))
            }
        }
        from.deserialize_map(Reading)
    }
}

impl Offered {
    pub(crate) fn read(list: &[u8]) -> Offered {
        let looks = serde_json::from_slice(list).map(|Looks(looks)| looks);
        let mut looks = looks.unwrap_or_default();
        if looks.contains_key(CHOICE) {
            // What may be chosen has the names of its assets.
            looks = serde_json::from_slice(list).unwrap_or_default();
        }
        Offered {
            offer: Offer::read(&looks),
            list: looks,
            ..Offered::default()
        }
    }

    /// The description of an outfit. It stays as it is: what is given out is a copy.
    pub(crate) fn outfit(&mut self, model: &mut DataModel, id: i64) -> Option<InstanceId> {
        self.get(model, OUTFITS, id)
    }

    /// The description of a user, or else of everyone.
    pub(crate) fn of_user(&mut self, model: &mut DataModel, user: i64) -> Option<InstanceId> {
        let own = self.get(model, USERS, user);
        own.or_else(|| self.get(model, EVERYONE, 0))
    }

    /// The description that what a player chose makes, as far as it is offered. `None` if
    /// it chose nothing.
    pub(crate) fn chosen(&self, model: &mut DataModel, text: &str) -> Option<InstanceId> {
        let offer = self.offer.as_ref()?;
        let choice = Choice::read(text, offer);
        if choice == Choice::default() {
            return None;
        }
        look::read(model, &choice.look(offer, self.list.get(EVERYONE))).ok()
    }

    fn get(&mut self, model: &mut DataModel, part: &'static str, id: i64) -> Option<InstanceId> {
        if let Some(made) = self.made.get(&(part, id)) {
            return Some(*made);
        }
        let mut told = self.list.get(part)?;
        if part != EVERYONE {
            told = told.get(id.to_string())?;
        }
        let made = look::read(model, told.as_object()?).ok()?;
        self.made.insert((part, id), made);
        Some(made)
    }
}
