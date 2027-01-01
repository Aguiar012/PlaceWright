//! The Purchases step, for a game whose scripts sell something: who takes the players'
//! money, what a Robux is worth, and the list of what is sold.

use eframe::egui::{self, Ui};
use placewright_download::why_not;
use placewright_packager::project::{Paid, MOST_ROBUX, MOST_SALE_NAME};
use placewright_payments::Use;
use placewright_roles::{Goods, Money};

use super::android::to_android;
use super::setup::NAMES;
use super::Dialogs;
use crate::state::{icon_words, plural, LookUp, Wizard};
use crate::style;

/// How many rows are shown before the rest are asked for.
const SHOWN: usize = 100;

pub(super) fn show(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    style::page_title(ui, "Purchases");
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
    for warning in wizard.purchase_warnings() {
        style::warning_text(ui, &warning);
    }
    if wizard.project().logins.guest && uses.contains(&Use::Hosted) {
        let warning = style::warning_text(
            ui,
            "Guest Key is on, so purchases can be lost. Turn it off under Login in the Game step.",
        );
        style::hover(
            warning,
            "A guest who loses the key on their computer, or plays on another, loses what they \
             paid for.",
        );
    }
    style::space_group(ui);
    style::card(ui, |ui| {
        style::card_title(ui, "Payment");
        super::setup::paid_through(ui, wizard);
        worth(ui, wizard);
        if uses.contains(&Use::Alone) {
            super::setup::alone(ui, wizard);
        }
        if wizard.sells_through_play() {
            to_android(ui, wizard, "Google Play is set up in the Android step.");
        }
        let stages = wizard.stages();
        if !stages.is_empty() {
            ui.separator();
        }
        super::setup::show(ui, wizard, dialogs, stages);
    });
    style::space_group(ui);
    for (goods, title) in [
        (Goods::Product, "Developer products"),
        (Goods::Pass, "Game passes"),
    ] {
        list(ui, wizard, goods, title);
    }
    style::card(ui, |ui| add(ui, wizard));
}

/// What one Robux is worth, and in what.
fn worth(ui: &mut Ui, wizard: &mut Wizard) {
    let help = "What a player pays for each Robux of a price. At 0.01 in USD, what the game \
                sells for 300 Robux costs $3.00. In a game from Google Play players are shown \
                and pay Google Play's own prices.";
    let purchases = &wizard.project().purchases;
    let through: Vec<_> = purchases.through().iter().map(Paid::provider).collect();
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
                for code in
                    Money::currencies().filter(|code| through.iter().all(|one| one.takes(code)))
                {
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
        Some(LookUp::Failed(why)) => {
            let why = why_not(goods, &why);
            style::error_text(ui, &format!("Not fetched: {why}"));
        }
        _ => {}
    }
    if let Some(why) = item.icon.and_then(|icon| wizard.icon_failure(icon)) {
        let why = icon_words(why);
        style::muted(
            ui,
            &format!("Icon not downloaded: {why}. The item still sells, and shows no icon."),
        );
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
