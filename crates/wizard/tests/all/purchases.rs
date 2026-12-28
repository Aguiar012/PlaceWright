//! The Game step's Purchases section: what the scan finds, what looking up brings and what
//! the developer says instead, with a fake in the service's place. No test reaches the
//! network.

use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use placewright_packager::project;
use placewright_roles::Goods;
use placewright_testkit::places;
use placewright_wizard::{LookUp, Notice, Step, Wizard};

use crate::common;
use crate::screens::{button, harness, labelled, picture, State, TestDialogs};

const FIXTURE: &str = "18-purchases/Purchases.rbxlx";

/// A place that sells two products and a pass, whose ids are kept in tables.
const SHOP: &str = "local Market = game:GetService('MarketplaceService')\n\
    local Products = { Coins = 71, Gems = 72 }\n\
    local pass = { Id = 81 }\n\
    local function buy(id) Market:PromptProductPurchase(player, id) end\n\
    buy(Products.Coins) buy(Products.Gems)\n\
    Market:PromptGamePassPurchase(player, pass.Id)";

fn wizard_on(folder: &std::path::Path, source: &str) -> (Wizard, std::sync::Arc<common::Fake>) {
    let fake = common::Fake::new(&[]);
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard.start_new();
    let place = common::place_with_script(folder, "Shop.rbxlx", source);
    wizard.add_place(&place).unwrap();
    (wizard, fake)
}

fn give_key(wizard: &mut Wizard) {
    wizard.typed_key().key = "made-up-secret-key-that-is-not-one-1234".to_owned();
    wizard.set_experience(Some(4321));
}

fn wait(wizard: &mut Wizard) {
    let started = Instant::now();
    while wizard.poll_sold() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// An item as `name robux`, with a mark on one that was fetched.
fn said(wizard: &Wizard, goods: Goods, id: u64) -> String {
    let items = wizard.project().purchases.items(goods);
    let item = items.iter().find(|item| item.id == id).unwrap();
    let robux = item.robux.map_or("-".to_owned(), |robux| robux.to_string());
    let mark = if item.fetched { "*" } else { "" };
    format!("{} {robux}{mark}", item.name)
}

#[test]
fn what_the_scan_finds_is_listed_and_a_hand_edit_outlasts_every_fetch() {
    let folder = common::folder("purchases-list");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    assert!(wizard.sells());
    let all = [
        (Goods::Product, 71),
        (Goods::Product, 72),
        (Goods::Pass, 81),
    ];
    assert_eq!(wizard.sold_to_look_up(false), all);

    // Nothing is asked without the experience's id or a key.
    assert!(wizard.look_up_sold(all.to_vec()).is_err());
    wizard.set_experience(Some(4321));
    assert!(wizard.look_up_sold(all.to_vec()).is_err());
    assert!(fake.take_asked().is_empty());

    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.sell(Goods::Pass, 81, "Gold", 499);
    wizard.look_up_sold(all.to_vec()).unwrap();
    wait(&mut wizard);
    assert_eq!(said(&wizard, Goods::Product, 71), "100 coins 300*");
    assert_eq!(said(&wizard, Goods::Pass, 81), "Gold 499*");
    // One that is not known stays, to be filled in by hand, and stops nothing.
    assert_eq!(said(&wizard, Goods::Product, 72), " -");
    let looked = wizard.look_up_of((Goods::Product, 72));
    assert!(matches!(looked, Some(LookUp::Failed(why)) if why.contains("no product")));
    assert!(matches!(&wizard.notice, Some(Notice::Refused(why)) if why.starts_with("1 of")));
    assert_eq!(wizard.problem(Step::Game), None);

    let edit = |wizard: &mut Wizard, id, name: &str, robux| {
        let items = wizard.project().purchases.items(Goods::Product);
        let mut item = items.iter().find(|item| item.id == id).unwrap().clone();
        item.name = name.to_owned();
        item.robux = robux;
        wizard.set_sold(Goods::Product, item);
    };
    edit(&mut wizard, 71, "Coins!", Some(250));
    edit(&mut wizard, 72, "Gems", Some(80));
    fake.sell(Goods::Product, 71, "200 coins", 600);
    fake.sell(Goods::Product, 72, "50 gems", 90);
    fake.sell(Goods::Pass, 81, "Golden", 500);
    fake.take_asked();
    let again = wizard.sold_to_look_up(true);
    wizard.look_up_sold(again).unwrap();
    wait(&mut wizard);
    assert_eq!(fake.take_asked(), [81], "what was edited is not asked for");
    assert_eq!(said(&wizard, Goods::Pass, 81), "Golden 500*");

    // Saved, opened and scanned again, with one taken off the list and one added.
    wizard.remove_sold(Goods::Pass, 81);
    *wizard.typed_sold() = (Goods::Product, "73".to_owned());
    wizard.add_sold().unwrap();
    *wizard.typed_sold() = (Goods::Product, "coins".to_owned());
    assert!(wizard.add_sold().is_err());
    let file = folder.join(project::FILE_NAME);
    wizard.save_as(&file).unwrap();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed());
    assert_eq!(said(&wizard, Goods::Product, 71), "Coins! 250");
    assert_eq!(said(&wizard, Goods::Product, 72), "Gems 80");
    assert_eq!(said(&wizard, Goods::Product, 73), " -");
    assert!(wizard.project().purchases.items(Goods::Pass).is_empty());
    wizard.restore_sold();
    assert_eq!(said(&wizard, Goods::Pass, 81), " -");
}

#[test]
fn what_is_edited_while_it_is_fetched_stays_the_developers() {
    let folder = common::folder("purchases-meanwhile");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.hold(true);
    let one = vec![(Goods::Product, 71)];
    wizard.look_up_sold(one).unwrap();
    let mut mine = wizard.project().purchases.items(Goods::Product)[0].clone();
    mine.name = "Mine".to_owned();
    wizard.set_sold(Goods::Product, mine);
    fake.hold(false);
    wait(&mut wizard);
    assert_eq!(said(&wizard, Goods::Product, 71), "Mine -");
}

fn at_game(wizard: Wizard) -> egui_kittest::Harness<'static, State> {
    let mut wizard = wizard;
    wizard.go(Step::Game);
    assert_eq!(wizard.step(), Step::Game);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([900.0, 1500.0].into());
    harness.run();
    harness
}

#[test]
fn the_section_is_there_for_a_game_that_sells_and_warns_of_guests() {
    let folder = common::folder("purchases-shown");
    let (wizard, _) = wizard_on(&folder, "print('nothing is sold')");
    let harness = at_game(wizard);
    assert!(harness.query_by_label("Purchases").is_none());
    drop(harness);

    let file = places::path(FIXTURE).with_file_name("placewright.toml");
    let mut wizard = Wizard::new();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed(), "the fixture lists all it sells");
    let mut harness = at_game(wizard);
    harness.get_by_label("Purchases");
    harness.get_by_label("Developer products: 3");
    harness.get_by_label("Game passes: 2");
    harness.get_by_label("$3.00");
    harness.get_by_label("$12.50");
    harness.get_by_label("300 Robux is shown as $3.00");
    let warns = |harness: &egui_kittest::Harness<'_, State>| {
        let warning = harness.query_by_label_contains("purchases can be lost");
        warning.is_some()
    };
    assert!(warns(&harness));
    picture(&mut harness, "6-purchases");

    // The provider's own field, and its own word on what will not do.
    let email = labelled(&harness, Role::TextInput, "PayPal email");
    assert_eq!(email.value().as_deref(), Some("shop@example.com"));
    let (wizard, _) = harness.state_mut();
    wizard.set_provider_field("email", "shop");
    let problem = wizard.problem(Step::Game).unwrap();
    assert!(problem.starts_with("The PayPal email must be"), "{problem}");
    wizard.set_provider_field("email", "");
    assert_eq!(wizard.problem(Step::Game), None);
    let mut logins = wizard.project().logins.clone();
    logins.guest = false;
    logins.steam = true;
    wizard.set_logins(logins);
    wizard.set_robux_value("EUR", 0.02);
    harness.run();
    assert!(!warns(&harness));
    harness.get_by_label("Needed to sell");
    harness.get_by_label("€6.00");
}

#[test]
fn a_slow_fetch_shows_how_far_it_is_and_the_window_goes_on() {
    let folder = common::folder("purchases-slow");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.sell(Goods::Product, 72, "50 gems", 90);
    fake.sell(Goods::Pass, 81, "Gold", 499);
    fake.hold(true);
    let mut harness = at_game(wizard);
    button(&harness, "Fetch 3 items").click();
    // The window asks to be drawn again while it goes on, so it is drawn a frame at a time.
    harness.step();
    harness.step();
    harness.get_by_label("Fetching product details: 0 of 3");
    picture(&mut harness, "6-purchases-fetching");

    // Nothing has come, and every frame is drawn at once and hears the developer.
    let email = labelled(&harness, Role::TextInput, "PayPal email");
    email.focus();
    email.type_text("me@example.com");
    for _ in 0..10 {
        let began = Instant::now();
        harness.step();
        assert!(began.elapsed() < Duration::from_secs(2), "a frame waited");
    }
    let (wizard, _) = harness.state_mut();
    assert_eq!(wizard.looking_up(), Some((0, 3)));
    let settings = &wizard.project().purchases.settings;
    assert_eq!(settings["email"], "me@example.com");

    fake.hold(false);
    let started = Instant::now();
    while harness.state().0.looking_up().is_some() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
    harness.run();
    harness.get_by_label("Product details fetched.");
    harness.get_by_label("$4.99");
    assert_eq!(fake.take_asked(), [71, 72, 81]);
}
