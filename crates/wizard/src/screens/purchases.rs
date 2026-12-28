//! The Purchases step, for a game whose scripts sell something: who takes the players'
//! money, what a Robux is worth, and the list of what is sold.

use eframe::egui::{self, Ui};
use placewright_packager::project::{MOST_ROBUX, MOST_SALE_NAME};
use placewright_payments::{providers, Use};
use placewright_roles::{Goods, Money};

use crate::state::{plural, LookUp, Wizard};
use crate::style;

/// How wide the names of the section's settings are, and its fields.
const NAMES: f32 = 140.0;
const FIELD: f32 = 320.0;

/// How many rows are shown before the rest are asked for.
const SHOWN: usize = 100;

pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard) {
    style::page_title(ui, "Purchases");
    style::muted(
        ui,
        "What your game sells for Robux. Its players see every price in real money, and pay in it.",
    );
    style::space_group(ui);
    let sales = &wizard.project().purchases.sales;
    let (products, passes) = (sales.products.len(), sales.passes.len());
    let all = sales.products.iter().chain(&sales.passes);
    let priced = all.filter(|item| item.robux.is_some()).count();
    let unpriced = products + passes - priced;
    ui.horizontal(|ui| {
        style::stat(ui, products, plural(products, "product", "products"), None);
        style::stat(ui, passes, plural(passes, "pass", "passes"), None);
        style::stat(ui, priced, "priced", (priced > 0).then_some(true));
        let bad = (unpriced > 0).then_some(false);
        style::stat(ui, unpriced, "without a price", bad);
    });
    let uses = wizard.project().outputs.uses();
    for how in &uses {
        if let Err(why) = wizard.project().purchases.provider().serves(*how) {
            style::warning_text(ui, why);
        }
    }
    if wizard.project().logins.guest && uses.contains(&Use::Hosted) {
        style::warning_text(
            ui,
            "Guest Key is on, so purchases can be lost: a guest who loses the key on their \
             computer, or plays on another, loses what they paid for. Turn it off under Login in \
             the Game step to prevent this.",
        );
    }
    style::space_group(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Payment");
        provider(ui, wizard, &uses);
        worth(ui, wizard);
        if wizard.project().purchases.fields(&uses).next().is_some() {
            guide(ui, wizard);
        }
    });
    style::space_group(ui);
    look_up(ui, wizard);
    for (goods, title) in [
        (Goods::Product, "Developer products"),
        (Goods::Pass, "Game passes"),
    ] {
        list(ui, wizard, goods, title);
    }
    style::card(ui, |ui| add(ui, wizard));
}

/// Who takes the money, and what they need to be told for the outputs chosen: each field
/// as the provider itself declares it. What was typed for an output no longer chosen is
/// kept, and not shown.
fn provider(ui: &mut Ui, wizard: &mut Wizard, uses: &[Use]) {
    let chosen = wizard.project().purchases.provider();
    let help = "Who takes your players' money and passes it on to you.";
    style::setting(ui, "Paid through", NAMES, help, |ui, label| {
        if providers().len() == 1 {
            ui.label(chosen.title());
            return;
        }
        let mut name = chosen.name();
        egui::ComboBox::from_id_salt("provider")
            .selected_text(chosen.title())
            .show_ui(ui, |ui| {
                for one in providers() {
                    ui.selectable_value(&mut name, one.name(), one.title());
                }
            })
            .response
            .labelled_by(label.id);
        if let Some(one) = providers().iter().find(|one| one.name() == name) {
            wizard.set_provider(*one);
        }
    });
    let fields: Vec<_> = wizard.project().purchases.fields(uses).collect();
    for field in fields {
        style::setting(ui, field.label, NAMES, field.help, |ui, label| {
            let settings = &wizard.project().purchases.settings;
            let mut given = settings.get(field.key).cloned().unwrap_or_default();
            if !field.choices.is_empty() {
                let mut picked = field.given(settings).unwrap_or_default();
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
                if picked != before {
                    let picked = picked.to_owned();
                    wizard.set_provider_field(field.key, &picked);
                }
                return;
            }
            let edit = egui::TextEdit::singleline(&mut given)
                .password(field.secret)
                .hint_text(field.hint)
                .desired_width(FIELD);
            let edit = ui.add(edit).labelled_by(label.id);
            if edit.on_hover_text(field.help).changed() {
                wizard.set_provider_field(field.key, &given);
            }
            if given.is_empty() {
                style::warning_text(ui, "Needed to sell");
            }
        });
    }
}

/// How to get what the provider needs, in its own words.
fn guide(ui: &mut Ui, wizard: &Wizard) {
    let provider = wizard.project().purchases.provider();
    let title = format!("How to get these from {}", provider.title());
    style::fold(ui, &title, |ui| {
        for (at, step) in provider.guide().iter().enumerate() {
            ui.label(format!("{}. {step}", at + 1));
        }
        if provider.fields().iter().any(|field| field.secret) {
            let place = wizard.secret_place();
            style::muted(
                ui,
                &format!(
                    "A secret is kept {place}, never in the project file. A build puts it in \
                     the game servers' folder alone, and in nothing a player is given."
                ),
            );
        }
    });
}

/// What one Robux is worth, and in what.
fn worth(ui: &mut Ui, wizard: &mut Wizard) {
    let help = "What a player pays for each Robux of a price. At 0.01 in USD, what the game \
                sells for 300 Robux costs $3.00.";
    let purchases = &wizard.project().purchases;
    let provider = purchases.provider();
    let (mut currency, mut robux) = (purchases.sales.currency.clone(), purchases.sales.robux);
    style::setting(ui, "1 Robux is worth", NAMES, help, |ui, label| {
        let amount = egui::DragValue::new(&mut robux)
            .speed(0.0005)
            .range(0.0..=1_000_000.0)
            .max_decimals(6);
        ui.add(amount).labelled_by(label.id).on_hover_text(help);
        egui::ComboBox::from_id_salt("currency")
            .selected_text(&currency)
            .width(80.0)
            .show_ui(ui, |ui| {
                for code in Money::currencies().filter(|code| provider.takes(code)) {
                    ui.selectable_value(&mut currency, code.to_owned(), code);
                }
            })
            .response
            .labelled_by(label.id);
        if let Some(price) = Money::of_robux(300, robux, &currency) {
            style::muted(ui, &format!("300 Robux is shown as {price}"));
        }
    });
    wizard.set_robux_value(&currency, robux);
}

/// Fetching what each is called and costs, with how far that is.
fn look_up(ui: &mut Ui, wizard: &mut Wizard) {
    let (new, all) = (wizard.sold_to_look_up(false), wizard.sold_to_look_up(true));
    let running = wizard.looking_up();
    if all.is_empty() && running.is_none() {
        return;
    }
    style::card(ui, |ui| {
        style::card_title(ui, "Names and prices from Roblox");
        super::keys(ui, wizard, running.is_some());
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
        style::fold(ui, "How to find the experience id", |ui| {
            ui.label("1. Open create.roblox.com and find the experience.");
            ui.label("2. Open its menu and choose Copy Universe ID.");
        });
        style::space_group(ui);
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
    });
    style::space_group(ui);
}

/// What is sold of one kind, a row for each.
fn list(ui: &mut Ui, wizard: &mut Wizard, goods: Goods, title: &str) {
    let count = wizard.project().purchases.items(goods).len();
    if count == 0 {
        return;
    }
    style::card(ui, |ui| {
        style::card_title(ui, &format!("{title}: {count}"));
        let all = ui.scope_id().with(("all", title));
        let show_all = ui.data(|data| data.get_temp(all).unwrap_or(false));
        let shown = if show_all { count } else { SHOWN };
        let items = wizard.project().purchases.items(goods);
        for item in items.iter().take(shown).cloned().collect::<Vec<_>>() {
            ui.separator();
            ui.push_id((title, item.id), |ui| row(ui, wizard, goods, item));
        }
        let more = format!("Show all {count}");
        if count > shown && style::secondary_button(ui, &more, true).clicked() {
            ui.data_mut(|data| data.insert_temp(all, true));
        }
    });
    style::space_group(ui);
}

fn row(ui: &mut Ui, wizard: &mut Wizard, goods: Goods, mut item: placewright_payments::Item) {
    let id = item.id;
    let (what, looked) = (
        match goods {
            Goods::Product => "Product",
            Goods::Pass => "Pass",
        },
        wizard.look_up_of((goods, id)).cloned(),
    );
    let mut gone = false;
    ui.horizontal(|ui| {
        let label = ui.label(format!("{what} {id}"));
        let name = egui::TextEdit::singleline(&mut item.name)
            .hint_text("Name")
            .char_limit(MOST_SALE_NAME)
            .desired_width(200.0);
        ui.add(name).labelled_by(label.id);
        let mut robux = item.robux.unwrap_or(0);
        let price = egui::DragValue::new(&mut robux)
            .range(0..=MOST_ROBUX)
            .suffix(" Robux");
        let help = "The price in Robux, as the game's scripts know it. At 0 it is not for sale.";
        ui.add(price).labelled_by(label.id).on_hover_text(help);
        item.robux = (robux > 0).then_some(robux);
        match item.price(&wizard.project().purchases.sales) {
            Some(price) => ui.strong(price.to_string()),
            None => style::warning_text(ui, "Not for sale"),
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if style::ghost_button(ui, "Remove").clicked() {
                gone = true;
            }
            let able = wizard.looking_up().is_none()
                && wizard.project().purchases.experience.is_some()
                && !wizard.assets().keys().is_empty();
            if able {
                let again = style::ghost_button(ui, "Fetch")
                    .on_hover_text("Fetch it from Roblox, in place of what is here.");
                if again.clicked() {
                    // A refusal is shown by the notice it sets.
                    let _ = wizard.look_up_sold(vec![(goods, id)]);
                }
            }
        });
    });
    ui.horizontal(|ui| {
        let about = egui::TextEdit::singleline(&mut item.description)
            .hint_text("Description")
            .desired_width(300.0);
        ui.add(about);
        let places = wizard.sold_found().ids(goods).get(&id);
        let used = match places.map(Vec::as_slice) {
            None | Some([]) => "no script names it".to_owned(),
            Some([only]) => format!("used by {only}"),
            Some([first, rest @ ..]) => format!("used by {first} and {} more", rest.len()),
        };
        let from = if item.fetched { ", from Roblox" } else { "" };
        let used = style::muted(ui, &format!("{used}{from}"));
        if let Some(places) = places {
            used.on_hover_text(places.join("\n"));
        }
    });
    match looked {
        Some(LookUp::Asking) => drop(style::muted(ui, "Fetching...")),
        Some(LookUp::Failed(why)) => drop(style::error_text(ui, &format!("Not fetched: {why}"))),
        _ => {}
    }
    if gone {
        wizard.remove_sold(goods, id);
    } else {
        wizard.set_sold(goods, item);
    }
}

/// Adding one by its id, and the lines whose ids cannot be told.
fn add(ui: &mut Ui, wizard: &mut Wizard) {
    let untold = wizard.sold_found().untold.clone();
    if !untold.is_empty() {
        let count = untold.len();
        let title = format!(
            "{count} {} an id only known as the game runs",
            plural(count, "line sells by", "lines sell by")
        );
        style::fold(ui, &title, |ui| {
            style::muted(ui, "If a product or a pass is missing above, add its id.");
            for line in &untold {
                ui.monospace(line);
            }
        });
    }
    ui.horizontal(|ui| {
        let label = ui.label("Add an id");
        let typed = wizard.typed_sold();
        let field = egui::TextEdit::singleline(&mut typed.1)
            .hint_text("123456")
            .desired_width(140.0);
        ui.add(field).labelled_by(label.id);
        ui.radio_value(&mut typed.0, Goods::Product, "Product");
        ui.radio_value(&mut typed.0, Goods::Pass, "Pass");
        if style::secondary_button(ui, "Add", true).clicked() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.add_sold();
        }
        let purchases = &wizard.project().purchases;
        let skipped = purchases.skipped_products.len() + purchases.skipped_passes.len();
        if skipped > 0 {
            let text = format!("Put back {skipped} removed");
            if style::ghost_button(ui, &text).clicked() {
                wizard.restore_sold();
            }
        }
    });
}
