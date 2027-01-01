//! The guided setup of what purchases need, on the Purchases step: a stage for each service,
//! which says what to do, opens the page it is done on, takes what the developer copied
//! there and asks the service whether it is right. A stage that is done folds shut, and the
//! next that is not opens.

use eframe::egui::{self, Ui};
use placewright_payments::{hosts, providers, Field, Settings, Step};

use super::Dialogs;
use crate::state::{plural, Stage, Stands, Wizard};
use crate::style;

/// How wide the names of the stages' settings are, their fields, and the stages' titles.
pub(super) const NAMES: f32 = 160.0;
const FIELD: f32 = 320.0;
const TITLES: f32 = 330.0;

/// For how long a stage is brought into view, in seconds: as it opens.
const BRINGS: f64 = 0.4;

/// How a developer lets the wizard look up what they sell.
const CATALOG: &[Step] = &[
    Step::on(
        "Create an API key on your own account, not on a group, or edit the one you have. Add \
         your experience to it with the permissions `developer-product:read` and \
         `game-pass:read`, and give it `legacy-asset:manage` for the icons.",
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

/// What says that the single-player game sells nothing.
const SELL_NOTHING: &str = "Sell nothing in the single-player game";
const ALONE_HELP: &str = "In the single-player game players pay through a relay, which you put on \
    a host below. What a player bought there is kept in their save, on their computer alone: a \
    lost save or another computer does not bring it back. A game that sells nothing needs no \
    relay, and tells a player who wants to buy that it is not for sale.";

/// Whether the single-player game sells anything.
pub(super) fn alone(ui: &mut Ui, wizard: &mut Wizard) {
    let mut sells = wizard.project().purchases.sells_alone;
    style::setting(ui, "Single-player game", NAMES, ALONE_HELP, |ui, _| {
        ui.radio_value(&mut sells, true, "Sells what is listed");
        ui.radio_value(&mut sells, false, "Sells nothing");
    });
    wizard.set_sells_alone(sells);
}

pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let stages = wizard.stages();
    let stands: Vec<_> = stages.iter().map(|stage| wizard.stands(*stage)).collect();
    // The one to do now, which opens as the one before it is done.
    let fetches = wizard.looking_up().is_some() || wizard.downloading_icons().is_some();
    let busy = wizard.setting_up().map(|(stage, ..)| stage);
    let busy = busy.or(fetches.then_some(Stage::Catalog));
    // The one Next was held up by.
    let shown = wizard.take_shown();
    let bring = ui.scope_id().with("bring into view");
    let now = ui.input(|input| input.time);
    if let Some(stage) = shown {
        ui.data_mut(|data| data.insert_temp(bring, (stage, now + BRINGS)));
    }
    let brought = ui.data(|data| data.get_temp::<(Stage, f64)>(bring));
    let brought = brought.filter(|(_, until)| now <= *until);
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
        let is_next = moved && next == Some(stage);
        let open = if is_next || busy == Some(stage) || shown == Some(stage) {
            Some(true)
        } else if done && was_done != Some(true) {
            Some(false)
        } else {
            None
        };
        let line = style::stage(
            ui,
            wizard,
            &style::StageLine {
                name: stage_name(stage),
                title: &title,
                title_width: TITLES,
                open,
            },
            |ui| head(ui, &stands),
            |ui, wizard| says(ui, wizard, stage, &stands),
            |ui, wizard| {
                if let Stands::Done(said) = &stands {
                    if !said.is_empty() {
                        style::done_text(ui, said);
                    }
                }
                match stage {
                    Stage::Provider => provider(ui, wizard, dialogs),
                    Stage::Catalog => catalog(ui, wizard, dialogs),
                    Stage::Host => host(ui, wizard, dialogs),
                    Stage::Relay => relay(ui, wizard, dialogs),
                }
            },
        );
        if brought.is_some_and(|(of, _)| of == stage) {
            // Until it has opened, as there is no room to scroll it up before that.
            line.scroll_to_me(Some(egui::Align::Min));
            ui.ctx().request_repaint();
        }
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

/// How a stage stands, on its own line: a word or two, or the name of what is wrong.
fn head(ui: &mut Ui, stands: &Stands) {
    match stands {
        Stands::ToDo => style::muted(ui, "To do"),
        Stands::Given => style::muted(ui, "Not checked"),
        Stands::Behind => style::warning_text(ui, "Out of date"),
        Stands::Done(_) => style::done_text(ui, "Done"),
        Stands::Wrong(fault) => style::error_text(ui, &fault.short),
    };
}

/// Under a stage's line: what the service is being asked, or what is wrong and what to do
/// about it.
fn says(ui: &mut Ui, wizard: &mut Wizard, stage: Stage, stands: &Stands) {
    if stage == Stage::Catalog && fetching(ui, wizard) {
        return;
    }
    let asked = wizard.setting_up().filter(|(of, ..)| *of == stage);
    let asked = asked.map(|(_, what, done, stopping)| (what.to_owned(), done, stopping));
    if let Some((what, done, stopping)) = asked {
        style::under_stage(ui, |ui| {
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
        });
        return;
    }
    match stands {
        Stands::Wrong(fault) => {
            style::under_stage(ui, |ui| drop(style::error_text(ui, &fault.why)));
        }
        Stands::Behind => style::under_stage(ui, |ui| {
            let why = "What you sell or a setting has changed since the relay was deployed. \
                       Deploy it again.";
            style::warning_text(ui, why);
        }),
        _ => {}
    }
}

/// How far fetching what is sold is, or its icons, while either goes on.
fn fetching(ui: &mut Ui, wizard: &mut Wizard) -> bool {
    let (what, (done, of), icons) = match (wizard.looking_up(), wizard.downloading_icons()) {
        (Some(run), _) => ("Fetching product details", run, false),
        (None, Some(run)) => ("Downloading the icons", run, true),
        (None, None) => return false,
    };
    style::under_stage(ui, |ui| {
        ui.horizontal(|ui| {
            if style::secondary_button(ui, "Stop", true).clicked() {
                match icons {
                    true => wizard.stop_downloading(),
                    false => wizard.stop_looking_up(),
                }
            }
            style::progress(ui, done, of, &format!("{what}: {done} of {of}"));
        });
    });
    true
}

/// The steps that lead to what is to be pasted, with a button for each page.
fn steps(ui: &mut Ui, all: &[Step], told: &Settings, dialogs: &mut dyn Dialogs) {
    for (at, step) in all.iter().filter(|step| step.is_for(told)).enumerate() {
        style::text(ui, &format!("{}. {}", at + 1, step.say));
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

/// One thing a service needs, as it declares it. `kept` says where a secret is kept. Gives
/// what was typed or chosen.
fn field(ui: &mut Ui, field: &Field, kept: &str, told: &Settings) -> Option<String> {
    let mut changed = None;
    let help = match field.secret {
        true => format!("{} {kept}", field.help),
        false => field.help.to_owned(),
    };
    style::setting(ui, field.label, NAMES, &help, |ui, label| {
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
        if style::hover(edit, &help).changed() {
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
    let uses = wizard.sells_in();
    let kept = format!(
        "It is kept {}, never in the project file.",
        wizard.secret_place()
    );
    let fields: Vec<_> = wizard.project().purchases.fields(&uses).collect();
    // A choice comes first, as the steps go by it.
    let (choices, texts): (Vec<_>, Vec<_>) =
        fields.into_iter().partition(|one| !one.choices.is_empty());
    for (at, one) in choices.iter().chain(&texts).enumerate() {
        if at == choices.len() {
            let told = wizard.project().purchases.settings().0.clone();
            let told = with_choices(&choices, told);
            steps(ui, chosen.guide(), &told, dialogs);
        }
        let told = wizard.project().purchases.settings();
        if let Some(given) = field(ui, one, &kept, told) {
            wizard.set_provider_field(one.key, &given);
        }
    }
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
    let chosen = wizard.project().purchases.relay.host();
    let idle = wizard.setting_up().is_none();
    let help = format!(
        "The single-player game has no server, so a small program of yours, the relay, holds the \
         secret and takes its payments. {} runs it on an account of yours. {}",
        chosen.title(),
        chosen.terms()
    );
    style::setting(ui, "Host", NAMES, &help, |ui, _| {
        let titles: Vec<_> = hosts().iter().map(|one| one.title()).collect();
        let at = hosts().iter().position(|one| one.name() == chosen.name());
        if let Some(at) = style::select(ui, "Host", idle, at.unwrap_or(0), &titles) {
            wizard.set_host(hosts()[at]);
        }
    });
    let chosen = wizard.project().purchases.relay.host();
    let told = wizard.project().purchases.relay.told.0.clone();
    steps(ui, chosen.guide(), &told, dialogs);
    let kept = format!(
        "It is kept {}, never in the project file.",
        wizard.token_place()
    );
    for one in chosen.fields() {
        let told = &wizard.project().purchases.relay.told;
        if let Some(given) = field(ui, one, &kept, told) {
            wizard.set_host_field(one.key, &given);
        }
    }
    check(ui, wizard, Stage::Host, chosen.title());
}

/// Putting the relay there, and what to do if it is lost.
fn relay(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let title = wizard.project().purchases.relay.host().title();
    let there = wizard.project().purchases.relay.at.is_some();
    let help = format!(
        "Saves the project, sends the relay to {title} with its secrets and your prices, and tries \
         it."
    );
    let is_done = matches!(wizard.stands(Stage::Relay), Stands::Done(_));
    let cannot = wizard.cannot_deploy();
    let able = cannot.is_none() && wizard.setting_up().is_none();
    ui.horizontal(|ui| {
        let text = if there { "Deploy again" } else { "Deploy" };
        // Nothing is left to do with one that is as it should be.
        let button = match is_done {
            true => style::secondary_button(ui, text, able),
            false => style::primary_button(ui, text, able),
        };
        if style::hover(button, &help).clicked() {
            super::save_project(wizard, dialogs);
            if wizard.saved_path().is_some() && !wizard.changed() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.deploy();
            }
        }
        if !is_done && wizard.setting_up().is_none() {
            let nothing = style::secondary_button(ui, SELL_NOTHING, true);
            if style::hover(nothing, ALONE_HELP).clicked() {
                wizard.set_sells_alone(false);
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
                "With a new key, copies of the game that players already have sell nothing until \
                 they are updated.",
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
    if running.is_some() || wizard.downloading_icons().is_some() {
        return;
    }
    let able = wizard.project().purchases.experience.is_some();
    let icons = wizard.icons_to_download(true).len();
    // The icons go beside the project's file.
    let mut save = |wizard: &mut Wizard| {
        if wizard.saved_path().is_none() {
            super::save_project(wizard, dialogs);
        }
        wizard.saved_path().is_some()
    };
    ui.horizontal(|ui| {
        if !new.is_empty() {
            let text = format!("Fetch {} {}", new.len(), plural(new.len(), "item", "items"));
            if style::primary_button(ui, &text, able).clicked() {
                save(wizard);
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_up_sold(new.clone());
            }
        }
        if icons > 0 {
            let text = format!("Download {icons} {}", plural(icons, "icon", "icons"));
            if style::secondary_button(ui, &text, true).clicked() && save(wizard) {
                // A refusal is shown by the notice it sets.
                let _ = wizard.download_icons();
            }
        }
        if all.len() > new.len() {
            let again = style::secondary_button(ui, "Fetch all again", able);
            let help = "Those you changed by hand stay as they are.";
            if again.on_hover_text(help).clicked() {
                save(wizard);
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_up_sold(all.clone());
            }
        }
    });
}
