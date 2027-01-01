//! The restart that the admin panel asks for: the command stops as it does when it is asked
//! to, its config file is read again, and it starts in the same process. With a file it
//! cannot start with it goes back to the one before.

use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use placewright_admin::Restarted;
use placewright_native::files::read_text;

use super::{parse, parse_with, save_of, ConfigText, Options};
use crate::commands::log::Capture;

/// How long the port of the coordinator before is waited for, and how often it is tried.
const LET_GO: Duration = Duration::from_secs(5);
const TRY_EVERY: Duration = Duration::from_millis(50);

/// How a command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Stopped,
    /// To be started again.
    Restart,
}

impl End {
    /// What is said after `stopping`.
    pub(super) fn words(self) -> &'static str {
        match self {
            End::Stopped => "",
            End::Restart => ", to start again",
        }
    }
}

/// What a start is told of the one before it in this process.
#[derive(Default)]
pub(super) struct Before {
    /// What the coordinator was to listen on, and where it did.
    listened: Option<(SocketAddr, SocketAddr)>,
    /// How the restart went, if this is one.
    restarted: Option<Restarted>,
    /// The log and the save folder it is in. It goes on over a restart, so that why a start
    /// failed is in it too.
    log: Option<(PathBuf, Rc<Capture>)>,
}

impl Before {
    /// Keeps what this process and its game servers write, unless the panel that shows it is
    /// turned off. It is held until all else of the command is gone.
    pub(super) fn log(&mut self, options: &Options, save: &Path) -> Option<Rc<Capture>> {
        let wanted = !options.no_admin_panel;
        if !wanted || self.log.as_ref().is_some_and(|(at, _)| at != save) {
            // Ended before another begins: standard error is taken by one at a time.
            self.log = None;
        }
        if wanted && self.log.is_none() {
            self.log = Capture::keeping(save).map(|log| (save.to_owned(), Rc::new(log)));
        }
        self.log.as_ref().map(|(_, log)| Rc::clone(log))
    }

    /// How the restart went, if this start is one.
    pub(super) fn restarted(&self) -> Option<Restarted> {
        self.restarted.clone()
    }

    /// Listens at `listen`. After a restart the port is waited for a moment, and one that the
    /// system chose is taken again, so that whoever knew it finds the game there.
    pub(super) fn listen(&mut self, listen: SocketAddr) -> std::io::Result<TcpListener> {
        let bind = |at: SocketAddr| {
            let until = Instant::now() + LET_GO;
            loop {
                match TcpListener::bind(at) {
                    Err(_) if self.restarted.is_some() && Instant::now() < until => {
                        std::thread::sleep(TRY_EVERY);
                    }
                    bound => return bound,
                }
            }
        };
        let same = self.listened.filter(|(asked, _)| *asked == listen);
        let listener = match same {
            Some((_, at)) if at != listen => bind(at).or_else(|_| bind(listen)),
            _ => bind(listen),
        }?;
        self.listened = Some((listen, listener.local_addr()?));
        Ok(listener)
    }
}

/// Runs a command, `once` for each start, until it is asked to stop.
pub(super) fn until_stopped(
    mut options: Options,
    once: impl Fn(&Options, &mut Before) -> Result<End, String>,
) -> Result<(), String> {
    let mut before = Before::default();
    let mut end = once(&options, &mut before)?;
    while end == End::Restart {
        before.restarted = Some(Restarted { failed: None });
        let started = again(&options).and_then(|new| {
            say(&new);
            let end = once(&new, &mut before)?;
            Ok((new, end))
        });
        end = match started {
            Ok((new, end)) => {
                options = new;
                end
            }
            // A start that fails does so before it serves anyone.
            Err(why) => {
                eprintln!("error: the game could not start again: {why}");
                let failed = Some(go_back(&options, &why));
                before.restarted = Some(Restarted { failed });
                say(&options);
                once(&options, &mut before)
                    .map_err(|error| format!("{error}. Before that it could not start: {why}"))?
            }
        };
    }
    Ok(())
}

fn say(options: &Options) {
    eprintln!("placewright-server: starting again");
    if let Some(config) = &options.config {
        crate::commands::start::again(&config.path);
    }
}

/// The same command with what its config file says now.
fn again(options: &Options) -> Result<Options, String> {
    match &options.config {
        Some(ConfigText { path, .. }) => {
            let config = ConfigText {
                path: path.clone(),
                text: read_text(path)?,
            };
            parse_with(options.command, &options.given, config)
        }
        None => parse(options.command, &options.given),
    }
}

/// Puts the config file the game last started with back. Gives why it could not start with
/// the other and what became of that, for the panel to show.
fn go_back(options: &Options, why: &str) -> String {
    let why = why.trim_end_matches('.');
    let Some(config) = &options.config else {
        return format!("{why}.");
    };
    if read_text(&config.path).is_ok_and(|text| text == config.text) {
        return format!("{why}. The file is as it was at the start before.");
    }
    let put = save_of(options).map(|save| {
        let put = placewright_admin::put_back(&config.path, &save, &config.text);
        (put.kept, put.back)
    });
    let (kept, back) = put.unwrap_or_else(|error| (Err(error.clone()), Err(error)));
    let kept = match kept {
        Ok(at) => format!(" What it could not start with is in `{}`.", at.display()),
        Err(_) => String::new(),
    };
    let back = match back {
        Ok(()) => String::new(),
        Err(error) => format!(
            " `{}` could not be put back, so the next start of the program would fail: {error}.",
            config.path.display()
        ),
    };
    format!("{why}.{kept}{back}")
}
