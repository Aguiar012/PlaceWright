//! The table `[purchases.relay]`: the host of the relay a game played on the player's own
//! machine sells through, and what was put there last.

use std::fmt;

use placewright_payments::hosts::{deploy, Job};
use placewright_payments::relay::{make_key, relay_name, Package};
use placewright_payments::{host, hosts, Fault, Host, Relay as Reached};
use toml_edit::TableLike;

use super::purchases::{Purchases, Told};
use super::{put, put_text, Checker, Note, ProjectError};

const WITHIN: &str = "purchases.relay";

const FIELDS: [(&str, bool); 5] = [
    ("host", true),
    ("name", true),
    ("address", true),
    ("key", true),
    ("version", true),
];

/// The relay of a game.
#[derive(Clone)]
pub struct Relay {
    host: &'static dyn Host,
    /// What the host was told, by its fields' keys. Its token is here only while the
    /// program runs: the file never has it.
    pub told: Told,
    /// What it is called on the host, from its first deployment on.
    pub name: Option<String>,
    /// Where the games built with this project find it, and the public half of its key.
    pub at: Option<Reached>,
    /// The version of what is there, unless it must be put there again whatever it is.
    pub version: Option<String>,
}

/// How a relay stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// There is none.
    None,
    /// One is there that has other items, prices or settings than the project.
    OutOfDate,
    Current,
}

impl Default for Relay {
    fn default() -> Relay {
        Relay {
            host: hosts()[0],
            told: Told::default(),
            name: None,
            at: None,
            version: None,
        }
    }
}

impl PartialEq for Relay {
    fn eq(&self, other: &Relay) -> bool {
        self.host.name() == other.host.name()
            && self.told == other.told
            && self.name == other.name
            && self.at == other.at
            && self.version == other.version
    }
}

impl fmt::Debug for Relay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Relay")
            .field("host", &self.host.name())
            .field("told", &self.told)
            .field("name", &self.name)
            .field("at", &self.at)
            .field("version", &self.version)
            .finish()
    }
}

impl Relay {
    pub fn host(&self) -> &'static dyn Host {
        self.host
    }

    /// Chooses another host, where nothing has been put yet.
    pub fn set_host(&mut self, chosen: &'static dyn Host) {
        if self.host.name() != chosen.name() {
            *self = Relay {
                host: chosen,
                ..Relay::default()
            };
        }
    }
}

/// A deployment with all it needs, so that it can be done away from the project.
pub struct Deployment {
    host: &'static dyn Host,
    told: Told,
    package: Package,
    /// The public half of the relay's key.
    key: String,
}

/// What a deployment ends with, for [`Relay::is_at`].
pub struct Deployed {
    at: Reached,
    version: String,
}

impl Deployment {
    /// Puts the relay there and tries it. A new relay's private key goes to its host here
    /// and is then forgotten.
    pub fn run(&self, job: &Job<'_>) -> Result<Deployed, Fault> {
        let address = deploy(self.host, &self.told, &self.package, &self.key, job)?;
        Ok(Deployed {
            at: Reached::new(&address, &self.key)
                .map_err(|why| Fault::new("Relay has a wrong address", format!("{why}.")))?,
            version: self.package.version.clone(),
        })
    }
}

impl Relay {
    /// Notes what was deployed.
    pub fn is_at(&mut self, deployed: Deployed) {
        self.at = Some(deployed.at);
        self.version = Some(deployed.version);
    }
}

impl Purchases {
    /// What it takes to deploy the relay of the game of that name and id. One that has none
    /// yet is given its name and a new key; a name is kept from then on, so that one that
    /// failed half way is put in the same place the next time.
    pub fn deployment(&mut self, game: &str, id: u64) -> Result<Deployment, String> {
        let (key, private) = match &self.relay.at {
            Some(at) => (at.key().to_owned(), None),
            None => {
                let (key, private) = make_key()?;
                (key, Some(private))
            }
        };
        let name = self.relay.name.get_or_insert_with(|| relay_name(game));
        let name = name.clone();
        let package = self.relay_package(id, &name, private);
        let package = package.ok_or("this provider has no relay")?;
        Ok(Deployment {
            host: self.relay.host,
            told: self.relay.told.clone(),
            package,
            key,
        })
    }

    /// The relay as this project would have it now, under `name`, for a game of that id.
    /// `None` for a provider that has none.
    pub fn relay_package(&self, game: u64, name: &str, new_key: Option<String>) -> Option<Package> {
        let paid = self.relayed()?;
        Package::new(
            name,
            self.relay.host,
            paid.provider(),
            &paid.settings,
            &self.sales,
            game,
            new_key,
        )
    }

    /// How what is on the host stands to what the project says.
    pub fn relay_stands(&self, game: u64) -> Standing {
        if self.relay.at.is_none() {
            return Standing::None;
        }
        let now = self.relay_package(game, "", None);
        match now.is_some_and(|now| Some(now.version) == self.relay.version) {
            true => Standing::Current,
            false => Standing::OutOfDate,
        }
    }
}

impl Checker<'_> {
    pub(super) fn relay(
        &self,
        purchases: &dyn TableLike,
        notes: &mut Vec<Note>,
    ) -> Result<Relay, ProjectError> {
        let mut relay = Relay::default();
        let Some(table) = self.table(purchases, "relay", false)? else {
            return Ok(relay);
        };
        let mut known = FIELDS.to_vec();
        known.extend(hosts().iter().map(|one| (one.name(), true)));
        self.note_fields(table, &format!("{WITHIN}."), &known, notes);
        let names: Vec<_> = hosts().iter().map(|one| one.name()).collect();
        let how = format!(
            "one of these: {}, as host = \"{}\"",
            names.join(", "),
            names[0]
        );
        if let Some(name) = self.string(table, WITHIN, "host", &how)? {
            let Some(chosen) = host(&name) else {
                let why = format!("{WITHIN}.host must be {how}");
                return Err(self.error(self.value_line(table, "host"), &why));
            };
            relay.set_host(chosen);
        }
        let chosen = relay.host;
        if let Some(settings) = self.table(table, chosen.name(), false)? {
            let own = format!("{WITHIN}.{}", chosen.name());
            let fields: Vec<_> = chosen.fields().iter().map(|one| (one.key, true)).collect();
            self.note_fields(settings, &format!("{own}."), &fields, notes);
            for field in chosen.fields() {
                if field.secret && settings.contains_key(field.key) {
                    let why = format!(
                        "{own}.{} may not be in this file, which others may come to have. Take \
                         it out, and give it in the wizard",
                        field.key
                    );
                    return Err(self.error(self.value_line(settings, field.key), &why));
                }
                let how = format!("{} = \"{}\"", field.key, field.hint);
                let given = self.string(settings, &own, field.key, &how)?;
                let Some(given) = given.filter(|given| !given.is_empty()) else {
                    continue;
                };
                if let Err(why) = (field.check)(&given) {
                    let why = format!("{own}.{} {why}", field.key);
                    return Err(self.error(self.value_line(settings, field.key), &why));
                }
                relay.told.insert(field.key.to_owned(), given);
            }
        }
        let how = "as the wizard wrote it when it deployed the relay";
        relay.name = self.string(table, WITHIN, "name", how)?;
        relay.version = self.string(table, WITHIN, "version", how)?;
        let address = self.string(table, WITHIN, "address", how)?;
        let key = self.string(table, WITHIN, "key", how)?;
        if let (Some(address), Some(key)) = (address, key) {
            let at = Reached::new(&address, &key).map_err(|why| {
                let why = format!("{WITHIN}: {why}. Deploy the relay again, in the wizard");
                self.error(self.value_line(table, "address"), &why)
            })?;
            relay.at = Some(at);
        }
        Ok(relay)
    }
}

/// Writes the table, if it says anything or was there.
pub(super) fn write(purchases: &mut dyn TableLike, relay: &Relay) {
    let open = || relay.host.fields().iter().filter(|field| !field.secret);
    let says = relay.name.is_some()
        || relay.host.name() != hosts()[0].name()
        || open().any(|field| relay.told.contains_key(field.key));
    if !says && !purchases.contains_key("relay") {
        return;
    }
    let table = purchases.entry("relay").or_insert_with(toml_edit::table);
    let Some(table) = table.as_table_like_mut() else {
        return;
    };
    let host = relay.host.name();
    put(table, "host", false, host.into());
    put_text(table, "name", relay.name.as_deref());
    put_text(table, "address", relay.at.as_ref().map(Reached::address));
    put_text(table, "key", relay.at.as_ref().map(Reached::key));
    put_text(table, "version", relay.version.as_deref());
    if table.contains_key(host) || open().any(|field| relay.told.contains_key(field.key)) {
        let own = table.entry(host).or_insert_with(toml_edit::table);
        if let Some(own) = own.as_table_like_mut() {
            for field in open() {
                let given = relay.told.get(field.key);
                put_text(own, field.key, given.map(String::as_str));
            }
        }
    }
}
