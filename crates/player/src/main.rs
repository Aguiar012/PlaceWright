//! `placewright-player <place>`: open a place in a window.
//! `placewright-player --join <coordinator>`: join a game served elsewhere.
//! `placewright-player`: play the game whose pack is attached to it or beside it, or,
//! with a join file beside it, join the hosted game it names.
//! `--host`: take in friends on the local network too.
//!
//! Wires the roles, joins the place through them and connects a client to the game
//! server the coordinator answers with: one the launcher started on a thread of its
//! own, or, joining, one a coordinator elsewhere started. Then each frame takes what
//! the server sent, runs the client's simulation steps that are due, reads the parts
//! out of the client's tree and draws them. When the window closes, the client's
//! connection closes, and the run waits for the coordinator to hear that it left.

// A packaged game is opened from its icon, so a release build for Windows is a
// window program, which opens no console; `cargo run` builds with debug assertions,
// as a console program, so its output shows where it was started. A release build
// started from a console writes to it all the same: see `notice::attach_console`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod dev;
mod machine;
mod screens;
mod session;
mod startup;
#[cfg(test)]
mod tests;
mod window;

// The game server and what both sides share, from the crate the server executable
// is built from, under the names the rest of the player uses.
use placewright_server::{face, hearing, host, server, teleports};
// The client, which the browser client runs too.
use placewright_client as client;

use std::panic::AssertUnwindSafe;
use std::process::ExitCode;

use machine::log;
use screens::notice;
use startup::options::{parse, USAGE};
use startup::run::{run, Failure};

/// Scripts take and give back memory with every call, and Luau's own comes from here too.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    notice::attach_console();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let options = match parse(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("placewright-player: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    log::start();
    // A game started with no arguments was opened by a player, who may see no console:
    // words the window could not show are shown in a box.
    let show = |words: &str| {
        if args.is_empty() {
            let (caption, text) = log::told(words);
            notice::show(&caption, &text);
        }
    };
    // What a panic said is in the log by now, and printed.
    let Ok(ran) = std::panic::catch_unwind(AssertUnwindSafe(|| run(&options))) else {
        let said = log::panicked().unwrap_or_default();
        show(&format!("Something in the game went wrong: {said}"));
        return ExitCode::from(101);
    };
    match ran {
        Ok(()) => {
            log::note("closed");
            ExitCode::SUCCESS
        }
        Err(Failure {
            words,
            shown,
            played,
        }) => {
            // The window has said it, and the log has it, where it was shown.
            if shown {
                log::note("closed at a fault");
            } else {
                log::say(&words);
            }
            // A game that was played says nothing as it closes, whatever its scripts did.
            if !shown && !played {
                show(&words);
            }
            ExitCode::FAILURE
        }
    }
}
