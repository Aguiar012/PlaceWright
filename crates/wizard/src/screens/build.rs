//! The Build step: where the runtimes and the outputs are, how small the images are made,
//! folded shut, how far the build is and how it ended, its log, folded shut, and the report. The page fits the window: the log and
//! the report scroll by themselves in what room is left.

use std::path::Path;
use std::time::Duration;

use eframe::egui::Ui;
use placewright_packager::outputs::Runtimes;
use placewright_packager::Compression;

use super::Dialogs;
use crate::build::{Ended, Report, Stage, Track, REPORT_FILE};
use crate::state::{plural, Wizard};
use crate::style::{self, Tone};

/// How wide the names of the page's settings are.
const NAMES: f32 = 110.0;
/// How tall the log is once the build is over, with the report below it, and the least
/// that the log or the report is.
const LOG: f32 = 55.0;
/// What is left free below a part that fills the page: its card's edge.
const CARD_EDGE: f32 = 18.0;

/// Draws the step in a page `room` tall.
pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, room: f32) {
    // The page may be scrolled, in a window made small, so what is left is counted from
    // where the page starts.
    let bottom = ui.cursor().top() + room;
    let left = |ui: &Ui| (bottom - ui.cursor().top() - CARD_EDGE).max(LOG);
    style::page_title(ui, "Build");
    style::space_group(ui);
    style::card(ui, |ui| folders(ui, wizard, dialogs));
    style::space_group(ui);
    let ended = wizard.build_ended().cloned();
    style::card(ui, |ui| {
        match (wizard.build_track(), &ended) {
            (Some(track), _) => building(ui, track),
            (None, Some(ended)) => how_it_ended(ui, ended, dialogs),
            (None, None) => not_built(ui, wizard),
        }
        if !wizard.build_log().is_empty() {
            let made = matches!(&ended, Some(ended) if ended.result.is_ok());
            style::fold(ui, "Show every line of the build", |ui| {
                let height = if made { LOG } else { left(ui) };
                style::log(ui, "build log", height, wizard.build_log());
            });
        }
    });
    if let Some(Ended {
        result: Ok(made),
        file: kept,
        ..
    }) = &ended
    {
        style::space_group(ui);
        style::card(ui, |ui| {
            style::ends(
                ui,
                |ui| report_head(ui, made),
                |ui| {
                    if let Ok(file) = &kept {
                        style::muted(ui, &format!("Kept as {REPORT_FILE}"))
                            .on_hover_text(file.display().to_string());
                    }
                },
            );
            let height = left(ui);
            style::scroll_box(ui, "build report", height, |ui| report(ui, made));
        });
    }
}

/// The runtimes folder and what it holds, and the output folder.
fn folders(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let can_change = !wizard.is_building();
    let runtimes = Runtimes {
        folder: wizard.runtimes().to_owned(),
    };
    let (programs, web) = runtimes.present();
    let help = "The folder of PlaceWright's own programs, which the game's are made from. \
                They come with PlaceWright.";
    style::setting(ui, "Runtimes", NAMES, help, |ui, _| {
        if style::secondary_button(ui, "Change...", can_change).clicked() {
            if let Some(folder) = dialogs.pick_runtimes() {
                wizard.set_runtimes(&folder);
            }
        }
        let folder = runtimes.folder.display().to_string();
        if programs.is_empty() && !web {
            style::error_text(ui, "Empty: nothing can be made.").on_hover_text(folder);
        } else {
            let mut held = programs;
            held.extend(web.then(|| "the browser client".to_owned()));
            let held = held.join("\n");
            style::path_line(ui, &runtimes.folder).on_hover_text(format!("It holds:\n{held}"));
        }
    });
    let help = "Where the game's files go. What an earlier build made there is replaced.";
    style::setting(ui, "Output folder", NAMES, help, |ui, _| {
        if style::secondary_button(ui, "Change...", can_change).clicked() {
            if let Some(folder) = dialogs.pick_out() {
                wizard.set_out_folder(&folder);
            }
        }
        style::path_line(ui, &wizard.out_folder());
    });
    style::fold(ui, COMPRESSION_FOLD, |ui| {
        compression(ui, wizard, can_change)
    });
}

/// The title of the part that says how small the images are made.
const COMPRESSION_FOLD: &str = "Compression";

/// What every choice says of the time it costs, after its own.
const KEPT: &str = "Each image is packed once and kept for the next build, so only the first \
                    build and images that changed take the time. Changing this choice packs \
                    every image again.";

/// What each choice of compression is called, what it does to the game, and what it does to
/// the time a build takes. The sizes and times are those of a game of 2,300 images.
fn compression_choice(compression: Compression) -> (&'static str, String) {
    let (name, does, time) = match compression {
        Compression::None => (
            "No compression",
            "Every image keeps its full size, in the best quality a graphics card holds. The \
             game looks as it does in Studio, and is at its largest.",
            "the longest of the three. A game of 2,300 images takes about 2 minutes.",
        ),
        Compression::Minimal => (
            "Minimal compression",
            "Images with no transparency are stored in half the space wherever that comes as \
             close to the original as the best quality must; the rest are left as they are. \
             The game looks the same, and its images take about a fifth less room.",
            "no longer than with no compression, and often shorter.",
        ),
        Compression::High => (
            "High compression",
            "Images over 256 pixels a side are stored at half their width and height, and \
             every image with no transparency in half the space again. Images look softer up \
             close, and smooth colours may show bands. The game's images take about a fifth \
             of the room.",
            "the shortest, about a third of the time of no compression.",
        ),
    };
    (name, format!("{does}\n\nBuild time: {time} {KEPT}"))
}

/// How small the game's images are made: one choice a line, each with what it means.
fn compression(ui: &mut Ui, wizard: &mut Wizard, can_change: bool) {
    let chosen = wizard.project().compression;
    for one in Compression::ALL {
        let (name, help) = compression_choice(one);
        ui.horizontal(|ui| {
            let choice = ui.add_enabled(
                can_change,
                eframe::egui::RadioButton::new(chosen == one, name),
            );
            if choice.on_hover_text(&help).clicked() {
                wizard.set_compression(one);
            }
            style::help_mark(ui, &help);
        });
    }
}

/// What Build would make.
fn not_built(ui: &mut Ui, wizard: &Wizard) {
    style::card_title(ui, "Ready to build");
    style::muted(
        ui,
        "Build, below, saves the project and makes what the Outputs step asks for:",
    );
    style::space_group(ui);
    let systems = |(windows, linux): (bool, bool)| {
        let named = [(windows, "Windows"), (linux, "Linux")];
        let named = named.into_iter().filter(|(on, _)| *on);
        named.map(|(_, name)| name).collect::<Vec<_>>()
    };
    let mut client = systems(wizard.client_platforms());
    client.extend(wizard.project().outputs.browser.then_some("Browser"));
    for (name, systems) in [
        ("Single-player game", systems(wizard.standalone_platforms())),
        ("Server", systems(wizard.server_platforms())),
        ("Client", client),
    ] {
        if !systems.is_empty() {
            style::report_line(ui, Tone::Plain, name, &systems.join(", "));
        }
    }
}

/// How far the running build is, and what it does now.
fn building(ui: &mut Ui, track: &Track) {
    let (title, at) = match track.stage() {
        None => ("Starting", 0),
        Some(Stage::Runtimes) => ("Building the runtimes", 0),
        Some(Stage::Game(_)) => ("Packing the game", 1),
        Some(Stage::Outputs(_)) => ("Making the outputs", 2),
    };
    // Only a source checkout has runtimes to build.
    let names = ["Runtimes", "Game", "Outputs"];
    let first = usize::from(!track.refreshed_runtimes());
    style::ends(
        ui,
        |ui| {
            style::card_title(ui, title);
        },
        |ui| style::stages(ui, &names[first..], at.max(first) - first),
    );
    style::space_group(ui);
    style::wide_progress(ui, track.done());
    let how_far = match (track.done(), track.left()) {
        (None, _) => format!("{} so far", exactly(track.elapsed())),
        (Some(done), None) => format!("{:.0}%", (done * 100.0).floor()),
        (Some(done), Some(left)) => format!("{:.0}%, {} left", (done * 100.0).floor(), about(left)),
    };
    style::ends(
        ui,
        |ui| {
            style::one_line(ui, &sentence(track.doing()));
        },
        |ui| {
            style::muted(ui, &how_far);
        },
    );
    if track.stage() == Some(Stage::Runtimes) {
        style::muted(
            ui,
            "The first time takes several minutes. After that only what changed is built.",
        );
    }
}

/// How the build ended, and what to do next.
fn how_it_ended(ui: &mut Ui, ended: &Ended, dialogs: &mut dyn Dialogs) {
    let (tone, title) = match &ended.result {
        Err(_) => (Tone::Failed, "The build failed".to_owned()),
        Ok(report) if report.made.is_empty() => (Tone::Failed, "Nothing was built".to_owned()),
        Ok(report) if !report.skipped.is_empty() => (
            Tone::Partly,
            format!("Built in {}, but not all of it", exactly(ended.took)),
        ),
        Ok(_) => (Tone::Done, format!("Built in {}", exactly(ended.took))),
    };
    let folder = match &ended.result {
        Ok(report) if !report.made.is_empty() => Some(&report.out),
        _ => None,
    };
    style::ends(
        ui,
        |ui| {
            style::headline(ui, tone, &title);
        },
        |ui| {
            if let Some(folder) = folder {
                if style::primary_button(ui, "Open output folder", true).clicked() {
                    dialogs.open_folder(folder);
                }
            }
        },
    );
    match &ended.result {
        Err(why) => {
            style::space_group(ui);
            style::scroll_past(ui, "why it failed", LOG, |ui| {
                style::error_text(ui, &sentence(why));
            });
        }
        Ok(report) if report.made.is_empty() => {
            style::muted(
                ui,
                "The runtimes it needs are not in the runtimes folder. Choose the one that came \
                 with PlaceWright, and build again.",
            );
        }
        Ok(_) => {}
    }
    match &ended.file {
        // The report's own title says so.
        Ok(_) if ended.result.is_ok() => {}
        Ok(file) => {
            let said = format!("This is kept in {REPORT_FILE}, in the output folder.");
            style::muted(ui, &said).on_hover_text(file.display().to_string());
        }
        Err(why) => {
            style::warning_text(ui, &format!("The report is not kept: {why}"));
        }
    }
}

/// The report's title, and how much was made, was skipped and is missing.
fn report_head(ui: &mut Ui, report: &Report) {
    style::card_title(ui, "Report");
    ui.add_space(12.0);
    let (made, skipped) = (report.made.len(), report.skipped.len());
    style::stat(ui, made, "made", Some(made > 0));
    style::stat(ui, skipped, "skipped", (skipped > 0).then_some(false));
    let what = plural(report.missing, "asset missing", "assets missing");
    let missing = (report.missing > 0).then_some(false);
    style::stat(ui, report.missing, what, missing);
}

/// The most of the report's other lines that are shown: a large game may miss thousands
/// of assets, and the report's file has them all.
const NOTES: usize = 200;

/// What was skipped, what was made, then the rest: the assets with no file and such.
fn report(ui: &mut Ui, report: &Report) {
    for why in &report.skipped {
        style::report_line(ui, Tone::Failed, "Skipped", why);
    }
    for (path, what) in &report.made {
        style::report_line(ui, Tone::Done, &from_folder(path, &report.out), what);
    }
    let notes = report.notes();
    for line in &notes[..notes.len().min(NOTES)] {
        // The lines that count what went in; every other is of something that did not.
        let counts = ["assets: ", "ready to load: "];
        let good = counts.iter().any(|start| line.starts_with(start));
        let tone = if good { Tone::Plain } else { Tone::Partly };
        style::report_line(ui, tone, "", line);
    }
    if let Some(more) = notes.len().checked_sub(NOTES).filter(|more| *more > 0) {
        style::muted(ui, &format!("{more} more are in {REPORT_FILE}."));
    }
    style::muted(ui, &format!("Build {}", report.build));
}

/// The build's words with a capital, as they stand by themselves.
fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// A path from the output folder, if it is in it.
fn from_folder(path: &Path, out: &Path) -> String {
    let short = path.strip_prefix(out).unwrap_or(path);
    short.display().to_string()
}

/// A time as a clock would tell it: `8 s`, `3 min 5 s`.
fn exactly(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds / 60 {
        0 => format!("{} s", seconds.max(1)),
        minutes => format!("{minutes} min {} s", seconds % 60),
    }
}

/// A time that is an estimate, in round numbers.
fn about(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds {
        0..55 => format!("about {} s", (seconds / 5 + 1) * 5),
        55..90 => "about a minute".to_owned(),
        _ => format!("about {} min", (seconds + 30) / 60),
    }
}
