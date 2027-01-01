//! The server executable started with no command, as a double-click starts it. With
//! `server.toml` beside it, it does what that folder is for: the command the file's
//! `command` names, `run` without one, with the file's settings. Once it serves it
//! says in plain words where players join and how to stop it. If it cannot start it
//! says why and, when a person is at its window, waits for Enter, so the window stays
//! open to be read. With no `server.toml` it prints its usage, as before.

use std::io::{BufRead, IsTerminal};
use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Condvar, Mutex};

use placewright_server::lock;

use crate::commands::run::{self, Command};

/// What the banner says, known once the start has read `server.toml`.
struct Started {
    command: Command,
    game: Option<String>,
    server_host: Option<String>,
    /// Whether the banner has colours. Standard error is asked once, before the log takes
    /// it: it is a pipe from then on.
    colour: bool,
}

static STARTED: Mutex<Option<Started>> = Mutex::new(None);

/// Starts the command `server.toml` beside this program names; with none there,
/// prints `usage`.
pub fn start(usage: &str) -> ExitCode {
    let config = std::env::current_exe()
        .ok()
        .map(|program| program.with_file_name(run::CONFIG_FILE))
        .filter(|config| config.is_file());
    let Some(config) = config else {
        eprintln!("placewright-server: no command given\n\n{usage}");
        return ExitCode::from(2);
    };
    match serve(&config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("placewright-server: {error}");
            eprintln!(
                "\nThe server did not start. Its settings are in `{}`.",
                config.display()
            );
            wait_for_enter();
            ExitCode::from(1)
        }
    }
}

fn serve(config: &Path) -> Result<(), String> {
    let started = Started {
        colour: takes_colour(),
        ..read(config)?
    };
    let command = started.command;
    *lock(&STARTED) = Some(started);
    let options = run::parse(command, &[])?;
    run::start(options)
}

/// The program starts again with what `config` says now, which the banner is to say too, if
/// this process was started with no command.
pub fn again(config: &Path) {
    let mut started = lock(&STARTED);
    if let Some(started) = &mut *started {
        if let Ok(now) = read(config) {
            *started = Started {
                command: started.command,
                colour: started.colour,
                ..now
            };
        }
    }
}

/// The fields of `server.toml` the start and its banner need: `command`, and the
/// game's name from the pack `pack` names.
fn read(config: &Path) -> Result<Started, String> {
    let shown = config.display();
    let document = run::read_config(config)?;
    let command = match document.get("command") {
        None => Command::Run,
        Some(item) => item.as_str().and_then(Command::named).ok_or_else(|| {
            format!("`{shown}`: `command` must be \"run\", \"coordinator\" or \"agent\"")
        })?,
    };
    let folder = config.parent().unwrap_or(Path::new(""));
    let game = document
        .get("pack")
        .and_then(|item| item.as_str())
        .and_then(|pack| crate::commands::pack::game_of(&folder.join(pack)));
    let server_host = document
        .get("server-host")
        .and_then(|item| item.as_str())
        .map(str::to_owned);
    Ok(Started {
        command,
        game,
        server_host,
        colour: false,
    })
}

/// Whether standard error shows colours: a terminal does, unless `NO_COLOR` is set, and
/// anything does that `CLICOLOR_FORCE` says to, such as a service's log.
fn takes_colour() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty() && value != "0");
    if set("CLICOLOR_FORCE") {
        return true;
    }
    let is_dumb = std::env::var_os("TERM").is_some_and(|name| name == "dumb");
    !set("NO_COLOR") && !is_dumb && placewright_native::stderr::shows_colour()
}

/// What the banner says of the admin panel.
pub enum AdminPanel {
    /// Turned off, by `admin-panel` or its flag.
    Off,
    /// The port it has by default is another program's.
    Taken,
    At {
        listen: SocketAddr,
        /// Where its page is opened, if not where it listens.
        origin: Option<String>,
        /// Whether it has a password, without which nothing listens.
        is_open: bool,
    },
}

impl AdminPanel {
    /// Where it is and who reaches it, or how to have it. `host` is this machine's for
    /// others.
    fn said(&self, host: &str) -> Vec<String> {
        let lines = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect();
        let (listen, origin, is_open) = match self {
            AdminPanel::Off => {
                return lines(&[
                    "Turned off. To have it, set in server.toml:",
                    "  admin-panel = true",
                ])
            }
            AdminPanel::Taken => {
                return lines(&[
                    "Not open: another program has its port. Give it another in server.toml:",
                    "  admin-listen = \"127.0.0.1:<port>\"",
                ])
            }
            AdminPanel::At {
                listen,
                origin,
                is_open,
            } => (listen, origin, is_open),
        };
        let port = listen.port();
        let page = match origin {
            Some(origin) => format!("{origin}/admin/"),
            None if listen.ip().is_loopback() => format!("http://localhost:{port}"),
            None if listen.ip().is_unspecified() => format!("https://{host}:{port}"),
            None => format!("https://{listen}"),
        };
        let only_here = origin.is_none() && listen.ip().is_loopback();
        if *is_open {
            let who = only_here.then(|| "Only this machine can reach it.".to_owned());
            return [page].into_iter().chain(who).collect();
        }
        let program = std::env::current_exe().ok();
        let program = program.as_deref().and_then(Path::file_name);
        let program = program.map_or("placewright-server".into(), |name| name.to_string_lossy());
        vec![
            "Closed until it has a password. Set one with:".to_owned(),
            format!(
                "  .{}{program} admin set-password",
                std::path::MAIN_SEPARATOR
            ),
            format!(
                "Then open {page}{}",
                if only_here { " on this machine." } else { "" }
            ),
        ]
    }
}

/// What a coordinator that has started says of itself in the banner.
pub struct Serving<'a> {
    /// Where its API listens.
    pub url: &'a str,
    /// Where a proxy, or another site, has the game's page.
    pub pages: &'a [String],
    /// The ways players log in.
    pub logins: &'a str,
    /// The ports of this machine's game servers, if they were given any.
    pub ports: Option<String>,
    pub admin: AdminPanel,
}

/// Whether the banner is to come, which says what the log's first lines would.
pub fn has_banner() -> bool {
    lock(&STARTED).is_some()
}

/// Says, once the coordinator serves, where players join, where its admin panel is and how
/// to stop it, if this process was started with no command.
pub fn serving(now: &Serving) {
    let started = lock(&STARTED);
    let Some(started) = &*started else {
        return;
    };
    let (scheme, bound) = now.url.split_once("://").unwrap_or(("https", now.url));
    let Ok(bound) = bound.parse::<SocketAddr>() else {
        return;
    };
    let runs_servers = started.command == Command::Run;
    let port = bound.port();
    let host = match (&started.server_host, bound.ip().is_unspecified()) {
        (Some(host), true) => host.clone(),
        (None, true) => "<your-address>".to_owned(),
        (_, false) => bound.ip().to_string(),
    };
    let join = match (bound.ip().is_loopback(), now.pages) {
        (true, []) => {
            let mut lines = vec![
                now.url.to_owned(),
                "Only this machine can reach it. For players on others, set in server.toml:"
                    .to_owned(),
                format!("  listen = \"0.0.0.0:{port}\""),
            ];
            if runs_servers {
                lines.push("  server-bind = \"0.0.0.0\"".to_owned());
                lines.push("  server-host = \"<your-address>\"".to_owned());
            }
            lines
        }
        // A proxy on this machine is in front.
        (true, pages) => {
            let mut lines = pages.to_vec();
            lines.push(format!("Through a proxy on this machine, to {bound}."));
            lines
        }
        (false, _) => vec![
            format!("{scheme}://{host}:{port}"),
            format!("The firewall must let in TCP port {port}, and the game servers' UDP ports."),
        ],
    };
    let servers = match &now.ports {
        _ if !runs_servers => "On the machines that join this one".to_owned(),
        Some(ports) => format!("UDP ports {ports}"),
        None => "UDP ports the system chooses".to_owned(),
    };
    let game = started.game.as_deref().unwrap_or("The game");
    banner(
        started.colour,
        &format!("{game} is running"),
        &[
            ("Players join", join),
            ("Log in with", vec![now.logins.to_owned()]),
            ("Game servers", vec![servers]),
            ("Admin panel", now.admin.said(&host)),
        ],
    );
}

/// Says, once an agent started with no command serves, what it is for and how to stop
/// it.
pub fn joining(coordinator: &str) {
    let Some(colour) = lock(&STARTED).as_ref().map(|started| started.colour) else {
        return;
    };
    banner(
        colour,
        "This machine runs game servers",
        &[("Coordinator", vec![coordinator.to_owned()])],
    );
}

/// How wide the names of a banner's rows are, with the space after them.
const NAMES: usize = 16;

/// The terminal's codes for how a text looks.
const TITLE: &str = "1;32";
const NAME: &str = "1";
const ADDRESS: &str = "1;36";
const ATTENTION: &str = "33";
const NOTE: &str = "2";

/// A title, and under it a row for each name with its lines beside it.
fn banner(colour: bool, title: &str, rows: &[(&str, Vec<String>)]) {
    eprintln!("{}", banner_text(colour, title, rows));
}

fn banner_text(colour: bool, title: &str, rows: &[(&str, Vec<String>)]) -> String {
    let painted = |look: &str, text: &str| match (colour, look) {
        (false, _) | (_, "") => text.to_owned(),
        _ => format!("\x1b[{look}m{text}\x1b[0m"),
    };
    let rule = "-".repeat(title.chars().count());
    let mut text = format!(
        "\n  {}\n  {}\n\n",
        painted(TITLE, title),
        painted(TITLE, &rule)
    );
    for (name, lines) in rows {
        for (at, line) in lines.iter().enumerate() {
            let name = if at == 0 { name } else { "" };
            let space = " ".repeat(NAMES - name.len());
            let name = match name {
                "" => space,
                name => painted(NAME, name) + &space,
            };
            let line = match look(at, line) {
                // To be typed as it is, addresses and all.
                ATTENTION => painted(ATTENTION, line),
                look => pieces(line)
                    .into_iter()
                    .map(|(is_address, piece)| {
                        painted(if is_address { ADDRESS } else { look }, piece)
                    })
                    .collect(),
            };
            text.push_str(&format!("  {name}{line}\n"));
        }
        text.push('\n');
    }
    text.push_str("  Close this window or press Ctrl+C to stop.\n");
    text
}

/// How a row's line looks but for its addresses. One set in is a setting or a command to
/// type; a first line that leads to one says that something is not on; the lines after the
/// first are notes.
fn look(at: usize, line: &str) -> &'static str {
    if line.starts_with("  ") || (at == 0 && line.ends_with(':')) {
        ATTENTION
    } else if at > 0 && !line.starts_with("http") {
        NOTE
    } else {
        ""
    }
}

/// The line in pieces, each an address, which is a link, an address with a port or a port,
/// or all that is between two of them.
fn pieces(line: &str) -> Vec<(bool, &str)> {
    let mut pieces = Vec::new();
    // Where what is not yet in a piece begins, and where the word does.
    let (mut from, mut at) = (0, 0);
    for word in line.split_inclusive(' ') {
        let is_address = word.starts_with("http://")
            || word.starts_with("https://")
            || word.starts_with(|first: char| first.is_ascii_digit());
        if is_address {
            let end = at + word.trim_end_matches([' ', '.', ',']).len();
            pieces.extend([(false, &line[from..at]), (true, &line[at..end])]);
            from = end;
        }
        at += word.len();
    }
    pieces.push((false, &line[from..]));
    pieces.retain(|(_, piece)| !piece.is_empty());
    pieces
}

/// Whether the stop's thread reads standard input, and how many lines it has read
/// that were not `stop`: once it reads, the wait for Enter hears Enter through it.
struct Input {
    taken: bool,
    lines: u64,
}

static INPUT: Mutex<Input> = Mutex::new(Input {
    taken: false,
    lines: 0,
});
static HEARD: Condvar = Condvar::new();

/// Standard input is read by the stop's thread from now on.
pub fn input_taken() {
    lock(&INPUT).taken = true;
}

/// The stop's thread read a line that was not `stop`.
pub fn line_heard() {
    lock(&INPUT).lines += 1;
    HEARD.notify_all();
}

/// Waits for Enter when a person is at the window: standard input is a terminal.
/// Piped input, as tests, launchers and services give, is never waited on.
fn wait_for_enter() {
    if !std::io::stdin().is_terminal() {
        return;
    }
    eprintln!("Press Enter to close this window.");
    let mut input = lock(&INPUT);
    if input.taken {
        let seen = input.lines;
        while input.lines == seen {
            input = HEARD.wait(input).unwrap_or_else(|p| p.into_inner());
        }
    } else {
        drop(input);
        let _ = std::io::stdin().lock().read_line(&mut String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_banner_in_colour_has_its_addresses_stand_out_and_says_the_same() {
        let rows = [
            (
                "Players join",
                vec![
                    "https://play.example.com".to_owned(),
                    "Through a proxy on this machine, to 127.0.0.1:8001.".to_owned(),
                ],
            ),
            ("Game servers", vec!["UDP ports 50001-50004".to_owned()]),
            (
                "Admin panel",
                vec![
                    "Turned off. To have it, set in server.toml:".to_owned(),
                    "  admin-panel = true".to_owned(),
                ],
            ),
        ];
        let plain = banner_text(false, "Game is running", &rows);
        assert!(!plain.contains('\x1b'), "{plain}");
        let painted = banner_text(true, "Game is running", &rows);
        for address in ["https://play.example.com", "127.0.0.1:8001", "50001-50004"] {
            let expected = format!("\x1b[{ADDRESS}m{address}\x1b[0m");
            assert!(painted.contains(&expected), "{address}: {painted:?}");
        }
        let setting = format!("\x1b[{ATTENTION}m  admin-panel = true\x1b[0m");
        assert!(painted.contains(&setting), "{painted:?}");
        let mut bare = painted;
        for look in [TITLE, NAME, ADDRESS, ATTENTION, NOTE, "0"] {
            bare = bare.replace(&format!("\x1b[{look}m"), "");
        }
        assert_eq!(bare, plain);
    }
}
