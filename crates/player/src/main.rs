//! `placewright-player`, the program a computer runs: all of it is in the library beside
//! this, which Android loads with no program.

// A packaged game is opened from its icon, so a release build for Windows is a
// window program, which opens no console; `cargo run` builds with debug assertions,
// as a console program, so its output shows where it was started. A release build
// started from a console writes to it all the same: see `notice::attach_console`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    placewright_player::main()
}
