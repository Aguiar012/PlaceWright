//! What the admin panel is told of the settings: what each is now, what it is without a line
//! of its own, and whether a config file would do. It is read by the code a start reads it
//! with.

use std::path::Path;

use placewright_admin::{Check, Config, ConfigFile, Live, OnMachine, Restarted};
use placewright_roles::build;
use serde_json::{json, Map, Value};

use super::{
    files, listen_at, logins, parse_with, Command, ConfigText, Options, ADMIN_LISTEN,
    AGENT_TIMEOUT, MAX_PLAYERS, NO_ADMIN_PANEL,
};
use crate::commands::pack::{self, Places};
use crate::commands::place::read_till;

/// The settings as the panel shows and changes them.
pub(super) fn config(
    options: &Options,
    places: &Places,
    restarted: Option<Restarted>,
) -> Result<Config, String> {
    Ok(Config {
        file: options.config.as_ref().map(|config| ConfigFile {
            path: config.path.clone(),
            text: config.text.clone(),
        }),
        flags: flags(&options.given),
        coordinator_alone: options.command == Command::Coordinator,
        running: running(options),
        defaults: defaults(options, places),
        machine: on_machine(options),
        check: check(options),
        restarted,
    })
}

/// The fields a command line gives.
fn flags(given: &[String]) -> Vec<String> {
    let flags = given.iter().filter_map(|arg| match arg.as_str() {
        NO_ADMIN_PANEL => Some("admin-panel"),
        other => other.strip_prefix("--"),
    });
    flags.map(str::to_owned).collect()
}

/// A JSON object as its map.
fn map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn ways(text: &str) -> Vec<&str> {
    let ways = text.split(',').map(str::trim);
    ways.filter(|way| !way.is_empty()).collect()
}

/// What each field that may be changed is now.
fn running(options: &Options) -> Map<String, Value> {
    map(json!({
        "max-players": options.max_players,
        "ready-server": options.ready_server,
        "keep-empty-servers": options.keep_empty,
        "chat": options.chat,
        "agent-timeout": options.agent_timeout.as_secs(),
        "login": options.login.as_deref().map(ways),
        "google-client": options.google_client,
        // Whether there is one.
        "google-client-secret": options.google_secret.is_some(),
        "google-web-client": options.google_web_client,
        "listen": options.listen,
        "page-origin": options.page_origins,
        "allow-origin": options.allowed_origins,
        "plain-http": options.plain_http,
        "no-quic-warning": options.no_quic_warning,
        "server-host": options.server_host,
        "server-ports": options.server_ports.map(|range| range.to_string()),
        "server-bind": options.server_bind.to_string(),
        "admin-listen": options.admin_listen.map(|at| at.to_string()),
        "admin-origin": options.admin_origin,
    }))
}

/// What each is without a line in the file: the game's own where it was built with one.
fn defaults(options: &Options, places: &Places) -> Map<String, Value> {
    let mut most: Vec<usize> = places
        .all
        .iter()
        .map(|(_, most)| most.unwrap_or(MAX_PLAYERS))
        .collect();
    most.dedup();
    let pack = options.place.as_deref().map(Path::new);
    map(json!({
        // Places of several sizes have no one number.
        "max-players": if let [most] = most[..] { json!(most) } else { Value::Null },
        "chat": pack.is_none_or(pack::has_chat),
        "agent-timeout": AGENT_TIMEOUT.as_secs(),
        "login": places.logins.words(),
        "google-client": places.logins.google_client,
        "google-web-client": places.logins.google_web_client,
        "listen": "127.0.0.1:0",
        "server-bind": "127.0.0.1",
        "admin-listen": ADMIN_LISTEN,
    }))
}

const A_PASSWORD: &str = "It may hold a password";
const A_SECRET: &str = "Holds a secret";
const A_FILE: &str = "A file on the server";
const A_FOLDER: &str = "A folder on the server";
const OPENS: &str = "It makes the server less safe";

/// What is changed on this machine alone, in words that hold no secret.
fn on_machine(options: &Options) -> Vec<OnMachine> {
    let coordinator = options.command == Command::Coordinator;
    let name = |path: &String| {
        let name = Path::new(path).file_name();
        name.map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned())
    };
    let or = |value: Option<String>, none: &str| value.unwrap_or_else(|| none.to_owned());
    let set = |given: &Option<String>, what: &str| given.as_ref().map(|_| what.to_owned());
    let mut rows = vec![
        OnMachine {
            name: "users-url",
            value: or(set(&options.users_url, "Postgres"), "In the save folder"),
            why: A_PASSWORD,
        },
        OnMachine {
            name: "certificate",
            value: or(
                options.certificate.as_ref().map(|(file, _)| name(file)),
                match options.plain_http {
                    true => "None: a proxy has it",
                    false => "The game key’s own",
                },
            ),
            why: A_FILE,
        },
        OnMachine {
            name: "private-key",
            value: or(
                options.certificate.as_ref().map(|(_, key)| name(key)),
                "None",
            ),
            why: A_SECRET,
        },
        OnMachine {
            name: "game-key",
            value: or(options.game_key.clone(), "In the save folder"),
            why: A_SECRET,
        },
        OnMachine {
            name: "save",
            value: or(options.save.clone(), "The user’s own folder"),
            why: A_FOLDER,
        },
        OnMachine {
            name: "admin-panel",
            value: "On".to_owned(),
            why: "Turned off, it could not be turned on from here",
        },
    ];
    if coordinator {
        rows.push(OnMachine {
            name: "agent-secret",
            value: or(
                options.agent_secret.as_ref().map(name),
                "In the save folder",
            ),
            why: A_SECRET,
        });
        rows.push(OnMachine {
            name: "data-url",
            value: or(set(&options.data_url, "Postgres"), "None"),
            why: A_PASSWORD,
        });
        for name in ["server-ports", "redis-url", "payments", "secrets"] {
            rows.push(OnMachine {
                name,
                value: "On each machine of game servers".to_owned(),
                why: "Each machine has its own file",
            });
        }
    } else {
        // One that could not be read would have stopped the start.
        let pays = options
            .payments
            .as_deref()
            .and_then(|file| read_till(file).ok());
        rows.extend([
            OnMachine {
                name: "data-url",
                value: or(set(&options.data_url, "Postgres"), "In the save folder"),
                why: A_PASSWORD,
            },
            OnMachine {
                name: "redis-url",
                value: or(set(&options.redis_url, "Redis"), "None"),
                why: A_PASSWORD,
            },
            OnMachine {
                name: "payments",
                value: or(pays.map(|till| till.titles()), "None"),
                why: A_SECRET,
            },
            OnMachine {
                name: "secrets",
                value: or(options.outside.secrets.as_ref().map(name), "None"),
                why: A_SECRET,
            },
        ]);
        if options.outside.filter.is_some() {
            rows.push(OnMachine {
                name: "text-filter",
                value: "Your own".to_owned(),
                why: "It may hold a key",
            });
        }
        if options.outside.private {
            rows.push(OnMachine {
                name: "http-allow-private",
                value: "On".to_owned(),
                why: OPENS,
            });
        }
    }
    if options.plain_http_on_network {
        rows.push(OnMachine {
            name: "allow-plain-http-on-network",
            value: "On".to_owned(),
            why: OPENS,
        });
    }
    for (field, given) in [("pack", &options.place), ("web-root", &options.web_root)] {
        if let Some(given) = given {
            rows.push(OnMachine {
                name: field,
                value: name(given),
                why: A_FOLDER,
            });
        }
    }
    if let Some(given) = &options.privacy_policy {
        rows.push(OnMachine {
            name: "privacy-policy",
            value: name(given),
            why: A_FILE,
        });
    }
    rows
}

/// Reads a text as the config file's, and looks at all that a start would before it takes
/// anything.
fn check(options: &Options) -> Check {
    let (command, given) = (options.command, options.given.clone());
    let path = options.config.as_ref().map(|config| config.path.clone());
    std::sync::Arc::new(move |text| {
        let path = path.clone().ok_or("there is no config file")?;
        let text = text.to_owned();
        let options = parse_with(command, &given, ConfigText { path, text })?;
        would_start(&options)?;
        Ok(Live {
            max_players: options.max_players,
            no_quic_warning: options.no_quic_warning,
        })
    })
}

fn would_start(options: &Options) -> Result<(), String> {
    listen_at(options)?;
    files(options)?;
    let pack = options.place.as_deref().map(Path::new);
    // What the process says its build is stays for as long as it runs.
    if pack
        .and_then(pack::build_in)
        .is_some_and(|build| build != build::id())
    {
        return Err(
            "the game's files are of another build than the one that runs. Stop the program and \
             start it again on the server"
                .to_owned(),
        );
    }
    let places = pack::places(pack, options.game, options.place_id)?;
    logins(options, &places.logins)?;
    if options.no_admin_panel {
        return Err(
            "it has admin-panel = false, and this panel would not come back. To turn it off, \
             restart the program on the server"
                .to_owned(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRETS: [&str; 4] = [
        "postgres://u:hunter2@db/x",
        "hunter3",
        "redis://:hunter4@r:1",
        "k=hunter5",
    ];

    #[test]
    fn nothing_told_to_the_panel_is_a_secret() {
        let [data, google, redis, filter] = SECRETS;
        let filter = format!("https://filter.example/?{filter}");
        for command in [Command::Run, Command::Coordinator] {
            let mut args = vec![
                "place.rbxlx",
                "--users-url",
                data,
                "--google-client-secret",
                google,
                "--data-url",
                data,
            ];
            if command == Command::Run {
                args.extend(["--redis-url", redis, "--text-filter", &filter]);
            }
            let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
            let options = super::super::parse(command, &args).unwrap();
            let places = pack::places(None, None, None).unwrap();
            let config = config(&options, &places, None).unwrap();
            let told = json!([
                config.running,
                config.defaults,
                config.machine,
                config.flags
            ]);
            assert!(!told.to_string().contains("hunter"), "{told}");
            assert_eq!(config.running["google-client-secret"], true);
            assert!(config.flags.contains(&"google-client-secret".to_owned()));
        }
    }

    #[test]
    fn a_flag_that_turns_the_panel_off_is_its_fields() {
        assert_eq!(flags(&["a".into(), NO_ADMIN_PANEL.into()]), ["admin-panel"]);
    }
}
