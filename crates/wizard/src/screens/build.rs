//! The Build step: where the runtimes and the outputs are, how small the game is made, each
//! kind of its content folded shut, how far the build is and how it ended, its log, folded shut, and the report. The page fits the window: the log and
//! the report scroll by themselves in what room is left.

use std::path::Path;
use std::time::Duration;

use eframe::egui::Ui;
use placewright_packager::outputs::Runtimes;
use placewright_packager::{Compress, Compression};

use super::Dialogs;
use crate::build::{Ended, Report, Stage, Track, REPORT_FILE};
use crate::state::{plural, Wizard};
use crate::style::{self, Tone};

/// How wide the names of the page's settings are.
const NAMES: f32 = 110.0;
/// The most that the log is tall once the build is over, with the report below it.
const LOG: f32 = 55.0;
/// The least that the log or the report is tall.
const LEAST: f32 = 30.0;
/// What is between the log and the report's lines: two cards' edges and the report's title.
const TO_REPORT: f32 = 90.0;
/// What is left free below a part that fills the page: its card's edge.
const CARD_EDGE: f32 = 18.0;

/// Draws the step in a page `room` tall.
pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, room: f32) {
    // The page may be scrolled, in a window made small, so what is left is counted from
    // where the page starts.
    let bottom = ui.cursor().top() + room;
    let left = |ui: &Ui| (bottom - ui.cursor().top() - CARD_EDGE).max(LEAST);
    style::page_title(ui, "Build");
    style::space_group(ui);
    style::card(ui, |ui| folders(ui, wizard, dialogs));
    style::space_group(ui);
    style::card(ui, |ui| compression(ui, wizard));
    style::space_group(ui);
    let ended = wizard.build_ended().cloned();
    style::card(ui, |ui| {
        match (wizard.build_track(), &ended) {
            (Some(track), _) => building(ui, track),
            (None, Some(ended)) => how_it_ended(ui, ended, dialogs),
            (None, None) => not_built(ui, wizard),
        }
        let is_made = matches!(&ended, Some(ended) if ended.result.is_ok());
        if is_made && wizard.is_on_android() && !wizard.is_building() {
            if wizard.cannot_upload().is_none() {
                let able = wizard.setting_up().is_none();
                let help = "Sends it to Google Play and releases it to the testers you named \
                            there. Nobody else gets it.";
                let upload = style::primary_button(ui, "Upload to your testers", able);
                if style::hover(upload, help).clicked() {
                    wizard.upload_from_build();
                }
            }
            if let Some(note) = wizard.unconfirmed_on_android() {
                style::warning_text(ui, &note);
            }
            let left = wizard.android_left();
            super::android::to_android(ui, wizard, &format!("Android. {left}"));
        }
        if !wizard.build_log().is_empty() {
            let made = matches!(&ended, Some(ended) if ended.result.is_ok());
            style::fold(ui, "Show every line of the build", |ui| {
                // With a report below, the two share what is left where it is little.
                let shared = ((left(ui) - TO_REPORT) / 2.0).clamp(LEAST, LOG);
                let height = if made { shared } else { left(ui) };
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
}

/// The title of the part that says how small the game is made.
const COMPRESSION_FOLD: &str = "Compression";

/// What the level of all three kinds is called when they are not at one.
const CUSTOM: &str = "Custom";

/// What the levels are called, in the order of [`Compression::ALL`].
const LEVELS: [&str; 4] = ["None", "Minimal", "Medium", "High"];

/// A kind of content that is made smaller by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    Images,
    Sound,
    Meshes,
}

impl Content {
    const ALL: [Content; 3] = [Content::Images, Content::Sound, Content::Meshes];

    fn name(self) -> &'static str {
        match self {
            Content::Images => "Images",
            Content::Sound => "Sound",
            Content::Meshes => "Meshes",
        }
    }

    fn level(self, of: Compress) -> Compression {
        match self {
            Content::Images => of.images,
            Content::Sound => of.sound,
            Content::Meshes => of.meshes,
        }
    }

    fn set(self, of: &mut Compress, level: Compression) {
        match self {
            Content::Images => of.images = level,
            Content::Sound => of.sound = level,
            Content::Meshes => of.meshes = level,
        }
    }

    /// What a level does to this kind, and what it does to the time a build takes. The
    /// sizes are those of a game of 2,300 images, 1,500 meshes and 84 sounds.
    fn help(self, level: Compression) -> String {
        let (does, time) = match (self, level) {
            (Content::Images, Compression::None) => (
                "Every image keeps its full size, in the best quality a graphics card \
                 holds. Images look as they do in Studio, and are at their largest: 865 MB \
                 for a game of 2,300.",
                "the most of the four: about a minute and a half for those 2,300 images \
                 on a computer of 16 threads.",
            ),
            (Content::Images, Compression::Minimal) => (
                "Images with no transparency are stored in half the space wherever that \
                 comes as close to the original as the best quality must; the rest are left \
                 as they are. Images look the same, and take about a fifth less room.",
                "about three quarters of that of None.",
            ),
            (Content::Images, Compression::Medium) => (
                "Every image with no transparency is stored in half the space, at its full \
                 size. Images stay sharp; smooth colours may show faint bands. They take \
                 about a quarter less room than with None.",
                "about two thirds of that of None.",
            ),
            (Content::Images, Compression::High) => (
                "Images over 256 pixels a side are stored at half their width and height, \
                 and every image with no transparency in half the space again. Images look \
                 softer up close, and smooth colours may show bands. They take about a \
                 fifth of the room.",
                "the least, about a third of that of None.",
            ),
            (Content::Sound, Compression::None) => (
                "Every sound is packed as its file is. Nothing is lost.",
                "none.",
            ),
            (Content::Sound, Compression::Minimal) => (
                "WAV and FLAC sounds are written as Ogg Vorbis at about 192 kbps, which few \
                 can tell from the original. MP3 and Ogg sounds are left as they are, so \
                 nothing loses quality twice. A game whose sounds are MP3 or Ogg already \
                 gains nothing.",
                "a second or two for each minute of WAV or FLAC sound.",
            ),
            (Content::Sound, Compression::Medium) => (
                "Every sound of more than about 112 kbps is written as Ogg Vorbis at about \
                 96 kbps. Music keeps its body; a careful listener may hear less air in \
                 cymbals and other high sounds. Sounds take about two fifths less room.",
                "a second or two for each minute of sound.",
            ),
            (Content::Sound, Compression::High) => (
                "Every sound of more than about 72 kbps is written as Ogg Vorbis at about \
                 64 kbps and no more than 32 kHz, and a sound that only plays from a part \
                 or an attachment in the world as one channel. Sounds are audibly duller, and take about three fifths less room.",
                "a second or two for each minute of sound.",
            ),
            (Content::Meshes, Compression::None) => (
                "Every mesh keeps the full numbers of its file. Nothing is lost.",
                "none.",
            ),
            (Content::Meshes, Compression::Minimal) => (
                "Each corner of a mesh is stored in 16 bits an axis, and its normal in 3 \
                 bytes: a corner moves by less than a 65,000th of the mesh's size. Meshes \
                 look the same, and take about half the room.",
                "none to speak of.",
            ),
            (Content::Meshes, Compression::Medium) => (
                "Each corner of a mesh is stored in 14 bits an axis, and its normal in 2 \
                 bytes: a corner moves by up to a 16,000th of the mesh's size. Smooth, \
                 shiny curves may be shaded a little less evenly. Meshes take a little \
                 less room than with Minimal.",
                "none to speak of.",
            ),
            (Content::Meshes, Compression::High) => (
                "Each corner of a mesh is stored in 12 bits an axis, and its normal in 2 \
                 bytes: a corner moves by up to a 4,000th of the mesh's size, which may \
                 show as a small wobble or a thin gap on a large mesh. The number of \
                 triangles never changes, and nor does what a mesh collides as.",
                "none to speak of.",
            ),
        };
        let kept = match self {
            Content::Images => "image",
            Content::Sound => "sound",
            Content::Meshes => "mesh",
        };
        format!(
            "{does}\n\nAdded build time: {time} Each {kept} is made once and kept for the \
             next build, so only the first build and what changed take the time. Changing \
             this makes every {kept} again."
        )
    }
}

/// What a level of all three kinds does, or what it means that they are not at one.
fn all_help(level: Option<Compression>) -> &'static str {
    match level {
        Option::None => {
            "Images, sound and meshes are made smaller by different amounts. Open this \
             part to see and change each; its own mark says what it does and what it adds \
             to a build's time."
        }
        Some(Compression::None) => {
            "Nothing is lost: images at their full size in the best quality a graphics \
             card holds, and sounds and meshes as their files are. The game is at its \
             largest, 1.1 GB for a game of 2,300 images, 1,500 meshes and 84 sounds, and \
             takes longest to build: that game in about 130 seconds, where nothing is kept \
             from an earlier build."
        }
        Some(Compression::Minimal) => {
            "Nothing a player would notice is lost: images are stored in half the space \
             where that looks the same, WAV and FLAC sounds become Ogg Vorbis at about 192 \
             kbps, and meshes are stored in fewer bits. The game takes about 0.9 GB \
             where None takes 1.1 GB, and builds in about 110 seconds where None takes 130."
        }
        Some(Compression::Medium) => {
            "A little is lost that can be found by looking or listening for it: faint \
             bands in smooth colours, sounds at about 96 kbps, and smooth meshes shaded a \
             little less evenly. The game takes about 0.8 GB where None takes \
             1.1 GB, and builds in about 100 seconds where None takes 130."
        }
        Some(Compression::High) => {
            "The smallest game, with loss that shows: images at half their width and \
             height, sounds at about 64 kbps, and meshes whose corners may shift a little. \
             The game takes about 0.3 GB where None takes 1.1 GB, and builds in about 100 \
             seconds where None takes 130."
        }
    }
}

/// How small the game is made, in a card of its own: one box for all of its content, and
/// folded under it one for each kind. The mark beside a box says what its level does and costs a build.
fn compression(ui: &mut Ui, wizard: &mut Wizard) {
    let can_change = !wizard.is_building();
    let chosen = wizard.project().compression;
    let mut now = chosen;
    let level_at = |level: Compression| Compression::ALL.iter().position(|one| *one == level);
    let head = |ui: &mut Ui| {
        let names: Vec<&str> = LEVELS.into_iter().chain([CUSTOM]).collect();
        let same = chosen.same();
        let at = same.and_then(level_at).unwrap_or(LEVELS.len());
        let picked = style::select(ui, COMPRESSION_FOLD, can_change, at, &names);
        style::help_mark(ui, all_help(same));
        match picked.map(|at| Compression::ALL.get(at)) {
            Some(Some(level)) => now = Compress::all(*level),
            // Custom is made of the kinds' own boxes, which it opens.
            Some(Option::None) => return true,
            Option::None => {}
        }
        false
    };
    let mut each = chosen;
    style::fold_with(ui, COMPRESSION_FOLD, NAMES, head, |ui| {
        for content in Content::ALL {
            let level = content.level(chosen);
            let help = content.help(level);
            style::setting(ui, content.name(), NAMES - 18.0, &help, |ui, _| {
                let at = level_at(level).unwrap_or_default();
                let picked = style::select(ui, content.name(), can_change, at, &LEVELS);
                if let Some(level) = picked.and_then(|at| Compression::ALL.get(at)) {
                    content.set(&mut each, *level);
                }
            });
        }
    });
    if now == chosen {
        now = each;
    }
    wizard.set_compression(now);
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
        // The lines that are of no fault; every other is of something that is not in.
        let counts = ["assets: ", "ready to load: ", "no icon: "];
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
