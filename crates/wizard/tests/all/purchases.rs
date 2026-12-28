//! The Purchases step: what the scan finds, what looking up brings and what the developer
//! says instead, and what the payment provider is told for the outputs chosen, with a fake
//! in the service's place. No test reaches the network.

use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use placewright_packager::project;
use placewright_payments::fake::Fake;
use placewright_roles::Goods;
use placewright_testkit::places;
use placewright_wizard::{LookUp, Notice, Standalone, Step, Wizard};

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
    assert_eq!(wizard.problem(Step::Purchases), None);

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

fn at_purchases(wizard: Wizard) -> egui_kittest::Harness<'static, State> {
    let mut wizard = wizard;
    wizard.go(Step::Purchases);
    assert_eq!(wizard.step(), Step::Purchases);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.run();
    harness
}

/// The project of the fixture place, hosted.
fn fixture() -> Wizard {
    let file = places::path(FIXTURE).with_file_name("placewright.toml");
    let mut wizard = Wizard::new();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed(), "the fixture lists all it sells");
    wizard.set_server(true);
    wizard
}

fn has(harness: &egui_kittest::Harness<'_, State>, words: &str) -> bool {
    harness.query_all_by_label_contains(words).next().is_some()
}

#[test]
fn the_step_is_there_for_a_game_that_sells_alone() {
    let folder = common::folder("purchases-shown");
    let (mut wizard, _) = wizard_on(&folder, "print('nothing is sold')");
    assert!(!wizard.steps().contains(&Step::Purchases));
    assert!(!wizard.can_reach(Step::Purchases));
    wizard.go(Step::Purchases);
    assert_eq!(wizard.step(), Step::Places);
    wizard.go(Step::Game);
    wizard.next();
    assert_eq!(wizard.step(), Step::Build);
    let harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    button(&harness, "6. Build");
    assert!(!has(&harness, "Purchases"));

    let (mut wizard, _) = wizard_on(&common::folder("purchases-sells"), SHOP);
    wizard.go(Step::Game);
    wizard.next();
    assert_eq!(wizard.step(), Step::Purchases);
    wizard.next();
    assert_eq!(wizard.step(), Step::Build);
    wizard.back();
    let harness = at_purchases(wizard);
    button(&harness, "6. Purchases");
    button(&harness, "7. Build");
}

#[test]
fn the_step_shows_what_is_sold_in_real_money_and_warns_of_guests() {
    let mut wizard = fixture();
    wizard.set_provider_field("secret", "a-made-up-secret");
    let mut harness = at_purchases(wizard);
    for (count, what) in [("3", "products"), ("4", "priced"), ("1", "without a price")] {
        harness.get_by_label(count);
        harness.get_by_label(what);
    }
    harness.get_by_label("300 Robux is shown as $3.00");
    // Seen with no scrolling.
    let warning = harness.get_by_label_contains("purchases can be lost");
    assert!(warning.rect().bottom() < 400.0, "{:?}", warning.rect());
    picture(&mut harness, "6-purchases");
    harness.set_size([900.0, 1500.0].into());
    harness.run();
    picture(&mut harness, "6-purchases-all");
    harness.get_by_label("Developer products: 3");
    harness.get_by_label("Game passes: 2");
    harness.get_by_label("$3.00");
    harness.get_by_label("$12.50");

    let (wizard, _) = harness.state_mut();
    let mut logins = wizard.project().logins.clone();
    logins.guest = false;
    logins.steam = true;
    wizard.set_logins(logins);
    wizard.set_robux_value("EUR", 0.02);
    harness.run();
    assert!(!has(&harness, "purchases can be lost"));
    harness.get_by_label("€6.00");
}

/// Chooses the outputs: the single-player game, the hosted one, or both.
fn choose(wizard: &mut Wizard, alone: bool, hosted: bool) {
    // One is always chosen.
    wizard.set_server(true);
    wizard.set_standalone(match alone {
        true => Standalone::Beside,
        false => Standalone::Off,
    });
    wizard.set_server(hosted);
}

#[test]
fn what_is_asked_goes_by_the_outputs_and_what_was_typed_is_kept() {
    let mut harness = at_purchases(fixture());
    let secret = "a-made-up-secret";
    let needs_server = "PayPal needs a server";
    let guests = "purchases can be lost";

    // Nothing is asked for a game PayPal cannot sell in, and nothing stops it.
    choose(&mut harness.state_mut().0, true, false);
    harness.run();
    let asked = |harness: &egui_kittest::Harness<'_, State>| {
        ["PayPal mode", "PayPal client id", "PayPal secret"].map(|label| has(harness, label))
    };
    assert_eq!(asked(&harness), [false; 3]);
    assert!(has(&harness, needs_server) && !has(&harness, guests));
    assert_eq!(harness.state().0.problem(Step::Purchases), None);
    picture(&mut harness, "6-purchases-single-player");

    // Hosted alone, and both.
    for alone in [false, true] {
        choose(&mut harness.state_mut().0, alone, true);
        harness.run();
        assert_eq!(asked(&harness), [true; 3], "single-player: {alone}");
        assert_eq!(has(&harness, needs_server), alone);
        assert!(has(&harness, guests));
        let problem = harness.state().0.problem(Step::Purchases).unwrap();
        assert!(problem.starts_with("Give the PayPal secret"), "{problem}");
        assert!(!harness.state().0.can_reach(Step::Build));
    }
    let field = labelled(&harness, Role::PasswordInput, "PayPal secret");
    field.focus();
    field.type_text(secret);
    harness.run();
    let (wizard, _) = harness.state_mut();
    assert_eq!(wizard.problem(Step::Purchases), None);
    assert!(wizard.can_reach(Step::Build));

    // Nothing typed is lost as the outputs change.
    let before = wizard.project().purchases.clone();
    for (alone, hosted) in [(true, false), (false, true), (true, true)] {
        choose(wizard, alone, hosted);
        assert_eq!(wizard.project().purchases, before);
        assert_eq!(wizard.problem(Step::Purchases), None);
    }

    // The provider's own word on what will not do.
    wizard.set_provider_field("client-id", "two words");
    let problem = wizard.problem(Step::Purchases).unwrap();
    assert!(problem.starts_with("The PayPal client id"), "{problem}");
    choose(wizard, true, false);
    wizard.set_provider_field("client-id", "");
    assert_eq!(wizard.problem(Step::Purchases), None);
    choose(wizard, true, true);
    let problem = wizard.problem(Step::Purchases).unwrap();
    assert!(
        problem.starts_with("Give the PayPal client id"),
        "{problem}"
    );
}

/// A provider that serves both ways of playing is asked about as it declares itself.
#[test]
fn another_providers_fields_are_asked_for_with_no_word_of_the_first() {
    let folder = common::folder("purchases-fake");
    let (mut wizard, _) = wizard_on(&folder, SHOP);
    wizard.set_provider(&Fake);
    let mut harness = at_purchases(wizard);
    for (alone, hosted, expected, needs) in [
        (true, false, [true, false], "Give the Fake account"),
        (false, true, [true, true], "Give the Fake account"),
        (true, true, [true, true], "Give the Fake account"),
    ] {
        choose(&mut harness.state_mut().0, alone, hosted);
        harness.run();
        let asked = ["Fake account", "Fake secret"].map(|label| {
            let role = match label {
                "Fake secret" => Role::PasswordInput,
                _ => Role::TextInput,
            };
            harness.query_by_role_and_label(role, label).is_some()
        });
        assert_eq!(asked, expected);
        assert!(!has(&harness, "PayPal"));
        let problem = harness.state().0.problem(Step::Purchases).unwrap();
        assert!(problem.starts_with(needs), "{problem}");
    }
    let (wizard, _) = harness.state_mut();
    wizard.set_provider_field("account", "us");
    let problem = wizard.problem(Step::Purchases).unwrap();
    assert!(problem.starts_with("Give the Fake secret"), "{problem}");
    choose(wizard, true, false);
    assert_eq!(wizard.problem(Step::Purchases), None);
}

#[test]
fn a_secret_is_remembered_for_its_app_and_is_never_in_the_project_file() {
    let folder = common::folder("purchases-secret");
    let (mut wizard, _) = wizard_on(&folder, SHOP);
    let file = folder.join(project::FILE_NAME);
    let secret = |wizard: &Wizard| {
        let settings = &wizard.project().purchases.settings;
        settings.get("secret").cloned().unwrap_or_default()
    };
    // Typed before the client id it is of.
    wizard.set_provider_field("secret", "the-first-secret");
    wizard.save_as(&file).unwrap();
    wizard.set_provider_field("client-id", "first");
    assert_eq!(secret(&wizard), "the-first-secret");
    wizard.save().unwrap();
    assert_eq!(secret(&wizard), "the-first-secret");
    assert!(!wizard.changed());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("client-id = \"first\"") && !text.contains("secret"),
        "{text}"
    );

    // Another app has another, and each comes back with its client id.
    wizard.set_provider_field("client-id", "second");
    assert_eq!(secret(&wizard), "");
    wizard.set_provider_field("secret", "the-second-secret");
    wizard.save().unwrap();
    wizard.set_provider_field("client-id", "first");
    assert_eq!(secret(&wizard), "the-first-secret");
    wizard.start_new();
    assert_eq!(secret(&wizard), "");
    wizard.open(&file).unwrap();
    assert_eq!(secret(&wizard), "the-second-secret");
    assert!(!wizard.changed());

    // One taken away is forgotten.
    wizard.set_provider_field("secret", "");
    wizard.save().unwrap();
    wizard.open(&file).unwrap();
    assert_eq!(secret(&wizard), "");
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
    wizard.set_server(true);
    let mut harness = at_purchases(wizard);
    harness.set_size([900.0, 1500.0].into());
    harness.run();
    button(&harness, "Fetch 3 items").click();
    // The window asks to be drawn again while it goes on, so it is drawn a frame at a time.
    harness.step();
    harness.step();
    harness.get_by_label("Fetching product details: 0 of 3");
    picture(&mut harness, "6-purchases-fetching");

    // Nothing has come, and every frame is drawn at once and hears the developer.
    let field = labelled(&harness, Role::TextInput, "PayPal client id");
    field.focus();
    field.type_text("our-app");
    for _ in 0..10 {
        let began = Instant::now();
        harness.step();
        assert!(began.elapsed() < Duration::from_secs(2), "a frame waited");
    }
    let (wizard, _) = harness.state_mut();
    assert_eq!(wizard.looking_up(), Some((0, 3)));
    let settings = &wizard.project().purchases.settings;
    assert_eq!(settings["client-id"], "our-app");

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
