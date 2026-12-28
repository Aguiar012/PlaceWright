//! The guided setup of what purchases need, on the Purchases step: a stage for each service,
//! which says what to do, opens the page it is done on, takes what the developer copied
//! there and asks the service whether it is right. A stage that is done folds shut, and the
//! next that is not opens.

use eframe::egui::{self, Ui};
use placewright_payments::{hosts, providers, Field, Settings, Step, Use};

use super::Dialogs;
use crate::state::{plural, Stage, Stands, Wizard};
use crate::style;

/// How wide the names of the stages' settings are, their fields, and the stages' titles.
pub(super) const NAMES: f32 = 160.0;
const FIELD: f32 = 320.0;
const TITLES: f32 = 330.0;

/// How a developer lets the wizard look up what they sell.
const CATALOG: &[Step] = &[
    Step::on(
        "Create an API key on your own account, not on a group, or edit the one you have. Add \
         your experience to it with these two permissions: developer-product:read and \
         game-pass:read.",
        "Open your API keys",
        "https://create.roblox.com/dashboard/credentials",
    ),
    Step::plain("Copy the key into the box below. It is shown once."),
    Step::on(
        "Find the experience, open its menu, choose Copy Universe ID and paste it below.",
        "Open your experiences",
        "https://create.roblox.com/dashboard/creations",
    ),
];

pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let stages = wizard.stages();
    let stands: Vec<_> = stages.iter().map(|stage| wizard.stands(*stage)).collect();
    // The one to do now, which opens as the one before it is done.
    let busy = wizard.setting_up().map(|(stage, ..)| stage);
    let undone = |stands: &&Stands| !matches!(stands, Stands::Done(_) | Stands::Given);
    let next = stands.iter().position(|stands| undone(&stands));
    let next = next.map(|at| stages[at]);
    let memory = ui.scope_id().with("next stage");
    let last = ui.data(|data| data.get_temp::<Option<Stage>>(memory));
    let moved = last != Some(next);
    ui.data_mut(|data| data.insert_temp(memory, next));
    for (at, (stage, stands)) in stages.into_iter().zip(stands).enumerate() {
        if at > 0 {
            ui.separator();
        }
        let title = format!("{}. {}", at + 1, title(wizard, stage));
        // Told once, as it comes to be so: the developer may open any of them.
        let done = matches!(stands, Stands::Done(_));
        let known = ui.scope_id().with(("stage is done", stage));
        let was_done = ui.data(|data| data.get_temp::<bool>(known));
        ui.data_mut(|data| data.insert_temp(known, done));
        let open = if moved && next == Some(stage) || busy == Some(stage) {
            Some(true)
        } else if done && was_done != Some(true) {
            Some(false)
        } else {
            None
        };
        style::stage(
            ui,
            stage_name(stage),
            &title,
            TITLES,
            open,
            |ui| head(ui, &stands),
            |ui| {
                match stage {
                    Stage::Provider => provider(ui, wizard, dialogs),
                    Stage::Catalog => catalog(ui, wizard, dialogs),
                    Stage::Host => host(ui, wizard, dialogs),
                    Stage::Relay => relay(ui, wizard, dialogs),
                }
                says(ui, wizard, stage, &stands);
            },
        );
    }
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Provider => "provider",
        Stage::Catalog => "catalog",
        Stage::Host => "host",
        Stage::Relay => "relay",
    }
}

fn title(wizard: &Wizard, stage: Stage) -> String {
    let purchases = &wizard.project().purchases;
    match stage {
        Stage::Provider => format!("{} account", purchases.provider().title()),
        Stage::Catalog => "Names and prices from Roblox".to_owned(),
        Stage::Host => format!("Relay host: {}", purchases.relay.host().title()),
        Stage::Relay => "Deploy the relay".to_owned(),
    }
}

/// How a stage stands, in a word or two on its own line.
fn head(ui: &mut Ui, stands: &Stands) {
    match stands {
        Stands::ToDo => style::muted(ui, "To do"),
        Stands::Given => style::muted(ui, "Filled in, not checked"),
        Stands::Behind => style::warning_text(ui, "Out of date"),
        Stands::Done(_) => style::done_text(ui, "Done"),
        Stands::Wrong(_) => style::error_text(ui, "Needs a look"),
    };
}

/// What the service said, or what it is being asked.
fn says(ui: &mut Ui, wizard: &mut Wizard, stage: Stage, stands: &Stands) {
    let asked = wizard.setting_up().filter(|(of, ..)| *of == stage);
    let asked = asked.map(|(_, what, done, stopping)| (what.to_owned(), done, stopping));
    if let Some((what, done, stopping)) = asked {
        ui.horizontal(|ui| {
            if style::secondary_button(ui, "Stop", !stopping).clicked() {
                wizard.stop_setting_up();
            }
            match stopping {
                true => ui.label("Stopping after this request"),
                false => ui.label(format!("{what}...")),
            };
        });
        style::wide_progress(ui, done);
        return;
    }
    match stands {
        Stands::Done(said) if !said.is_empty() => drop(style::done_text(ui, said)),
        Stands::Wrong(why) => drop(style::error_text(ui, why)),
        Stands::Behind => drop(style::warning_text(
            ui,
            "The relay has other items, prices or settings than this project. Until it is \
             deployed again, players of new builds cannot buy what changed.",
        )),
        _ => {}
    }
}

/// The steps that lead to what is to be pasted, with a button for each page.
fn steps(ui: &mut Ui, all: &[Step], told: &Settings, dialogs: &mut dyn Dialogs) {
    for (at, step) in all.iter().filter(|step| step.is_for(told)).enumerate() {
        ui.label(format!("{}. {}", at + 1, step.say));
        if let Some((page, address)) = step.page {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                let open = style::secondary_button(ui, page, true);
                if open.on_hover_text(address).clicked() {
                    dialogs.open_page(address);
                }
            });
        }
    }
    style::space_group(ui);
}

/// One thing a service needs, as it declares it. Gives what was typed or chosen.
fn field(ui: &mut Ui, field: &Field, told: &Settings) -> Option<String> {
    let mut changed = None;
    style::setting(ui, field.label, NAMES, field.help, |ui, label| {
        if !field.choices.is_empty() {
            let mut picked = field.given(told).unwrap_or_default();
            let before = picked;
            let shown = field.choices.iter().find(|(value, _)| *value == picked);
            egui::ComboBox::from_id_salt(field.key)
                .selected_text(shown.map_or("", |(_, title)| title))
                .show_ui(ui, |ui| {
                    for (value, title) in field.choices {
                        ui.selectable_value(&mut picked, *value, *title);
                    }
                })
                .response
                .labelled_by(label.id);
            changed = (picked != before).then(|| picked.to_owned());
            return;
        }
        let mut given = told.get(field.key).cloned().unwrap_or_default();
        let edit = egui::TextEdit::singleline(&mut given)
            .password(field.secret)
            .hint_text(field.hint)
            .desired_width(FIELD);
        let edit = ui.add(edit).labelled_by(label.id);
        if edit.on_hover_text(field.help).changed() {
            changed = Some(given);
        }
    });
    changed
}

/// The button that asks the service, once there is something to ask with.
fn check(ui: &mut Ui, wizard: &mut Wizard, stage: Stage, title: &str) {
    let able = wizard.setting_up().is_none() && wizard.stands(stage) != Stands::ToDo;
    let button = style::primary_button(ui, &format!("Check with {title}"), able);
    if button.clicked() {
        // A refusal is shown by the notice it sets.
        let _ = wizard.check_stage(stage);
    }
}

/// Who takes the money, and what they need to be told for the outputs chosen: each field
/// as the provider itself declares it. What was typed for an output no longer chosen is
/// kept, and not shown.
fn provider(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let chosen = wizard.project().purchases.provider();
    if providers().len() > 1 {
        let help = "Who takes your players' money and passes it on to you.";
        style::setting(ui, "Paid through", NAMES, help, |ui, _| {
            let titles: Vec<_> = providers().iter().map(|one| one.title()).collect();
            let at = providers()
                .iter()
                .position(|one| one.name() == chosen.name());
            let at = style::select(ui, "Paid through", true, at.unwrap_or(0), &titles);
            if let Some(at) = at {
                wizard.set_provider(providers()[at]);
            }
        });
    }
    let uses = wizard.project().outputs.uses();
    let fields: Vec<_> = wizard.project().purchases.fields(&uses).collect();
    // A choice comes first, as the steps go by it.
    let (choices, texts): (Vec<_>, Vec<_>) =
        fields.into_iter().partition(|one| !one.choices.is_empty());
    for (at, one) in choices.iter().chain(&texts).enumerate() {
        if at == choices.len() {
            let told = wizard.project().purchases.settings.0.clone();
            let told = with_choices(&choices, told);
            steps(ui, chosen.guide(), &told, dialogs);
        }
        let told = &wizard.project().purchases.settings;
        if let Some(given) = field(ui, one, told) {
            wizard.set_provider_field(one.key, &given);
        }
    }
    let place = wizard.secret_place();
    let holders = match (uses.contains(&Use::Hosted), uses.contains(&Use::Alone)) {
        (true, true) => "your game servers' folder and your relay alone",
        (true, false) => "your game servers' folder alone",
        _ => "your relay alone",
    };
    style::muted(
        ui,
        &format!(
            "The secret is kept {place}, never in the project file. It goes to {holders}, and \
             to no player."
        ),
    );
    check(ui, wizard, Stage::Provider, chosen.title());
}

/// What was given, with what is chosen by default said too.
fn with_choices(choices: &[&'static Field], mut told: Settings) -> Settings {
    for field in choices {
        if let Some(given) = field.given(&told).map(str::to_owned) {
            told.insert(field.key.to_owned(), given);
        }
    }
    told
}

/// Where the relay runs, and what that needs.
fn host(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::muted(
        ui,
        "The single-player game has no server, so a small program of yours, the relay, holds the \
         secret and takes its payments. A host runs it for you.",
    );
    let chosen = wizard.project().purchases.relay.host();
    let idle = wizard.setting_up().is_none();
    let help = "The service that runs the relay, on an account of yours.";
    style::setting(ui, "Host", NAMES, help, |ui, _| {
        let titles: Vec<_> = hosts().iter().map(|one| one.title()).collect();
        let at = hosts().iter().position(|one| one.name() == chosen.name());
        if let Some(at) = style::select(ui, "Host", idle, at.unwrap_or(0), &titles) {
            wizard.set_host(hosts()[at]);
        }
    });
    let chosen = wizard.project().purchases.relay.host();
    style::muted(ui, chosen.terms());
    let told = wizard.project().purchases.relay.told.0.clone();
    steps(ui, chosen.guide(), &told, dialogs);
    for one in chosen.fields() {
        let told = &wizard.project().purchases.relay.told;
        if let Some(given) = field(ui, one, told) {
            wizard.set_host_field(one.key, &given);
        }
    }
    let place = wizard.token_place();
    style::muted(
        ui,
        &format!("The token is kept {place}, never in the project file or in a build."),
    );
    check(ui, wizard, Stage::Host, chosen.title());
}

/// Putting the relay there, and what to do if it is lost.
fn relay(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let title = wizard.project().purchases.relay.host().title();
    let there = wizard.project().purchases.relay.at.is_some();
    style::muted(
        ui,
        &format!(
            "This saves the project, then sends the relay to {title} with its secrets and your \
             prices, and tries it. Do it again whenever what you sell changes."
        ),
    );
    let cannot = wizard.cannot_deploy();
    let able = cannot.is_none() && wizard.setting_up().is_none();
    ui.horizontal(|ui| {
        let text = if there { "Deploy again" } else { "Deploy" };
        if style::primary_button(ui, text, able).clicked() {
            super::save_project(wizard, dialogs);
            if wizard.saved_path().is_some() && !wizard.changed() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.deploy();
            }
        }
        if let Some(why) = &cannot {
            style::muted(ui, why);
        }
    });
    if there {
        style::fold(ui, "If the relay was taken down or lost", |ui| {
            style::muted(
                ui,
                "The key it signs receipts with is on its host alone. With a new one, copies of \
                 the game that players have already can sell nothing until they are updated.",
            );
            if style::secondary_button(ui, "Make a new key", able).clicked() {
                wizard.renew_relay_key();
            }
        });
    }
}

/// Fetching what each is called and costs, with how far that is.
fn catalog(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let (new, all) = (wizard.sold_to_look_up(false), wizard.sold_to_look_up(true));
    let running = wizard.looking_up();
    steps(ui, CATALOG, &Settings::new(), dialogs);
    super::keys(ui, wizard, running.is_some(), false);
    let help = "The number of the experience itself, and not of its start place.";
    style::setting(ui, "Experience id", NAMES, help, |ui, label| {
        let id = wizard.project().purchases.experience;
        let mut text = id.map(|id| id.to_string()).unwrap_or_default();
        let edit = egui::TextEdit::singleline(&mut text)
            .hint_text("1234567890")
            .desired_width(160.0);
        if ui.add(edit).labelled_by(label.id).changed() {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            let id = placewright_packager::place_ids::check_id(&digits).ok();
            wizard.set_experience(id);
        }
    });
    if let Some((done, of)) = running {
        ui.horizontal(|ui| {
            if style::secondary_button(ui, "Stop", true).clicked() {
                wizard.stop_looking_up();
            }
            let text = format!("Fetching product details: {done} of {of}");
            style::progress(ui, done, of, &text);
        });
        return;
    }
    let able = wizard.project().purchases.experience.is_some();
    ui.horizontal(|ui| {
        if !new.is_empty() {
            let text = format!("Fetch {} {}", new.len(), plural(new.len(), "item", "items"));
            if style::primary_button(ui, &text, able).clicked() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_up_sold(new.clone());
            }
        }
        if all.len() > new.len() {
            let again = style::secondary_button(ui, "Fetch all again", able);
            let help = "Those you changed by hand stay as they are.";
            if again.on_hover_text(help).clicked() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_up_sold(all.clone());
            }
        }
    });
}
