//! The Android card of the Outputs step: the apps' ids, the build number, and the key that
//! signs the game.

use eframe::egui::{self, Ui};
use placewright_packager::project::Fingerprints;

use super::{Dialogs, HOSTING_NAMES};
use crate::state::{capitalise, Wizard};
use crate::style;

const ID_WIDTH: f32 = 260.0;

const KEY_HELP: &str = "Android takes an update only from the key that signed what is installed. \
    The build makes the key once and uses it ever after. Keep it private: whoever has it can sign \
    an update as you. Google Play asks for its fingerprints, and so does Google Login.";

/// What letting the key go means, said beside the tick that it waits for.
const LET_GO: &str =
    "Players who have the game can then never be given an update: they would have \
    to remove it, with their saves, and install it anew. Do this only if nobody has the game yet, \
    or the key is lost for good.";

/// The card, for a game made for Android.
pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::card_title(ui, "Android");
    let (alone, client) = wizard.android();
    let android = wizard.project().android.clone();
    let mut ids = [android.standalone_id, android.client_id].map(Option::unwrap_or_default);
    for ((made, name, example), id) in [
        (alone, "Single-player app id", "com.studio.mygame"),
        (client, "Client app id", "com.studio.mygame.online"),
    ]
    .into_iter()
    .zip(&mut ids)
    {
        if !made {
            continue;
        }
        let help = "What Android and Google Play know the app by. It can never change once the \
                    game is published. The single-player game and the client are two apps, each \
                    with its own.";
        style::setting(ui, name, HOSTING_NAMES, help, |ui, label| {
            let field = egui::TextEdit::singleline(id)
                .hint_text(example)
                .desired_width(ID_WIDTH);
            ui.add(field).labelled_by(label.id).on_hover_text(help);
        });
    }
    wizard.set_app_ids(&ids[0], &ids[1]);
    let mut build = android.build;
    let help = "A whole number that goes up with each upload: Google Play takes each once, and \
                Android installs no lower one over a higher. Players see the version, in the Game \
                step.";
    style::setting(ui, "Build number", HOSTING_NAMES, help, |ui, label| {
        let number = egui::DragValue::new(&mut build).speed(0.1);
        ui.add(number).labelled_by(label.id).on_hover_text(help);
    });
    wizard.set_build_number(build);
    key(ui, wizard, dialogs);
}

/// Where the key is and what it is known by, or what is wrong with it.
fn key(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let folder = wizard.signing_key_folder();
    style::setting(ui, "Signing key", HOSTING_NAMES, KEY_HELP, |ui, _| {
        let Some(folder) = &folder else {
            style::muted(ui, "Made by the first build, beside the project file.");
            return;
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let choose = style::secondary_button(ui, "Key is elsewhere...", true);
            let help = "Says where the key is now, if you moved its folder. Nothing is copied, \
                        and a key that is another is refused.";
            if choose.on_hover_text(help).clicked() {
                if let Some(folder) = dialogs.pick_key_folder() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.set_signing_key_folder(&folder);
                }
            }
            let is_there = folder.is_dir();
            if style::secondary_button(ui, "Open key folder", is_there).clicked() {
                dialogs.open_folder(folder);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                style::path_line(ui, folder);
            });
        });
    });
    if folder.is_none() {
        return;
    }
    match wizard.signing_key().clone() {
        Ok(None) => {
            style::muted(
                ui,
                "Not made yet: the first build for Android makes it there. Back the folder up \
                 then.",
            );
            return;
        }
        Ok(Some(prints)) => {
            style::warning_text(
                ui,
                "Back this folder up. If the key is lost or changed, players who have the game \
                 can never be given an update.",
            );
            style::fold(ui, "Fingerprints, for Google", |ui| {
                fingerprints(ui, &prints)
            });
        }
        Err(why) => {
            style::error_text(ui, &capitalise(&why));
        }
    }
    style::fold(ui, "Sign with another key", |ui| {
        another(ui, wizard, dialogs);
    });
}

fn fingerprints(ui: &mut Ui, prints: &Fingerprints) {
    for (name, print) in [("SHA-1", &prints.sha1), ("SHA-256", &prints.sha256)] {
        ui.horizontal(|ui| {
            ui.label(name);
            if style::ghost_button(ui, &format!("Copy {name}")).clicked() {
                ui.copy_text(print.clone());
            }
        });
        style::text(ui, &format!("`{print}`"));
    }
}

/// Giving the key up for another, once the developer has said that they know what it costs.
fn another(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::warning_text(ui, LET_GO);
    let memory = ui.scope_id().with("key may go");
    let mut may = ui.data(|data| data.get_temp(memory).unwrap_or(false));
    ui.checkbox(
        &mut may,
        "I know that players who have the game get no more updates",
    );
    let mut is_done = false;
    ui.horizontal(|ui| {
        if style::secondary_button(ui, "Make a new key", may).clicked() {
            wizard.start_new_signing_key();
            is_done = true;
        }
        if style::secondary_button(ui, "Choose another key...", may).clicked() {
            if let Some(folder) = dialogs.pick_key_folder() {
                is_done = wizard.use_another_signing_key(&folder).is_ok();
            }
        }
    });
    ui.data_mut(|data| data.insert_temp(memory, may && !is_done));
}
