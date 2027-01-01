//! The fields that may be changed from the panel. A field that is not here is refused,
//! whoever asks: what holds a secret, names a file or a folder of the machine, or opens it to
//! the game's scripts is changed on the machine.

use serde::Serialize;

use super::Config;

/// What a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Kind {
    Number,
    Switch,
    Text,
    /// One text or several.
    List,
    /// The ways players log in.
    Ways,
    /// A text that is written and never shown.
    Secret,
}

/// When a change is taken up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Effect {
    AtOnce,
    NewServers,
    Restart,
}

/// Which command has the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Both,
    /// `run`, whose game servers are on this machine.
    Run,
    /// `coordinator`, whose are not.
    Coordinator,
}

pub(crate) struct Field {
    pub name: &'static str,
    pub title: &'static str,
    /// What it is, in plain words.
    pub note: &'static str,
    pub kind: Kind,
    pub effect: Effect,
    /// Whether it is how this panel is reached, so that the password is asked for again.
    pub guarded: bool,
    of: Of,
}

const fn of(
    name: &'static str,
    title: &'static str,
    note: &'static str,
    kind: Kind,
    effect: Effect,
) -> Field {
    Field {
        name,
        title,
        note,
        kind,
        effect,
        guarded: false,
        of: Of::Both,
    }
}

const fn only(of: Of, field: Field) -> Field {
    Field { of, ..field }
}

const fn guarded(field: Field) -> Field {
    Field {
        guarded: true,
        ..field
    }
}

pub(crate) struct Group {
    pub title: &'static str,
    pub fields: &'static [Field],
}

use Effect::{AtOnce, NewServers, Restart};
use Kind::{List, Number, Secret, Switch, Text, Ways};

pub(crate) const GROUPS: &[Group] = &[
    Group {
        title: "Players and servers",
        fields: &[
            of(
                "max-players",
                "Players to a server",
                "The most each game server takes",
                Number,
                NewServers,
            ),
            of(
                "ready-server",
                "Keep a server ready",
                "The first player waits for none to start",
                Switch,
                Restart,
            ),
            of(
                "keep-empty-servers",
                "Keep empty servers",
                "Servers go on running with nobody in them",
                Switch,
                Restart,
            ),
            of(
                "chat",
                "Chat",
                "Whether players can write to each other",
                Switch,
                Restart,
            ),
            only(
                Of::Coordinator,
                of(
                    "agent-timeout",
                    "Seconds to wait for a machine",
                    "A machine not heard from for this long is dropped, from 1 to 10",
                    Number,
                    Restart,
                ),
            ),
        ],
    },
    Group {
        title: "Logging in",
        fields: &[
            of(
                "login",
                "Ways to log in",
                "What players are offered. Keep at least one",
                Ways,
                Restart,
            ),
            of(
                "google-client",
                "Google client id",
                "From the Google Cloud console",
                Text,
                Restart,
            ),
            of(
                "google-client-secret",
                "Google client secret",
                "Never shown here. You can only replace it",
                Secret,
                Restart,
            ),
            of(
                "google-web-client",
                "Google web client id",
                "For players in a browser and on Android",
                Text,
                Restart,
            ),
        ],
    },
    Group {
        title: "Address",
        fields: &[
            of(
                "listen",
                "Listens on",
                "Players join here. This panel has its own port, below",
                Text,
                Restart,
            ),
            of(
                "page-origin",
                "Browser page",
                "Where players open the game in a browser",
                List,
                Restart,
            ),
            of(
                "allow-origin",
                "Other pages allowed",
                "Pages elsewhere that may let players join, with commas between",
                List,
                Restart,
            ),
            of(
                "plain-http",
                "Behind a proxy",
                "The proxy does HTTPS, and this server plain HTTP",
                Switch,
                Restart,
            ),
            of(
                "no-quic-warning",
                "Hide the QUIC warning",
                "For a server behind a proxy that carries no UDP",
                Switch,
                AtOnce,
            ),
            only(
                Of::Run,
                of(
                    "server-host",
                    "Game servers’ host",
                    "The name or address players reach the game servers by",
                    Text,
                    Restart,
                ),
            ),
            only(
                Of::Run,
                of(
                    "server-ports",
                    "Game servers’ ports",
                    "UDP, such as 50001-50020. The firewall must let them in",
                    Text,
                    Restart,
                ),
            ),
            only(
                Of::Run,
                of(
                    "server-bind",
                    "Game servers listen on",
                    "0.0.0.0 for players on other machines",
                    Text,
                    Restart,
                ),
            ),
        ],
    },
    Group {
        title: "This panel",
        fields: &[
            guarded(of(
                "admin-listen",
                "Listens on",
                "127.0.0.1 lets in this machine, a proxy on it, and an SSH tunnel to it",
                Text,
                Restart,
            )),
            guarded(of(
                "admin-origin",
                "Public address",
                "Where a proxy serves this panel, as https://play.example.com",
                Text,
                Restart,
            )),
        ],
    },
];

impl Field {
    /// Whether the command that runs has it.
    pub(crate) fn is_of(&self, config: &Config) -> bool {
        match self.of {
            Of::Both => true,
            Of::Run => !config.coordinator_alone,
            Of::Coordinator => config.coordinator_alone,
        }
    }
}

/// The field of that name, if it may be changed from the panel.
pub(crate) fn field(name: &str, config: &Config) -> Option<&'static Field> {
    let mut all = GROUPS.iter().flat_map(|group| group.fields);
    all.find(|field| field.name == name && field.is_of(config))
}

#[cfg(test)]
mod tests {
    use super::{Of, GROUPS};
    use serde_json::{json, Value};

    /// The demo of the page shows the settings of a coordinator, in the same words.
    #[test]
    fn the_demo_has_the_same_fields() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/demo/fields.js");
        let demo = std::fs::read_to_string(path).unwrap();
        let (_, demo) = demo.split_once("export default ").unwrap();
        let demo: Value = serde_json::from_str(demo.trim().trim_end_matches(';')).unwrap();
        for (group, shown) in GROUPS.iter().zip(demo.as_array().unwrap()) {
            let fields = group.fields.iter().filter(|field| field.of != Of::Run);
            let fields: Value = fields
                .map(|field| {
                    json!({
                        "name": field.name,
                        "title": field.title,
                        "note": field.note,
                        "kind": field.kind,
                        "effect": field.effect,
                        "guarded": field.guarded,
                    })
                })
                .collect();
            assert_eq!(*shown, json!({ "title": group.title, "fields": fields }));
        }
        assert_eq!(demo.as_array().unwrap().len(), GROUPS.len());
    }
}
