//! Whether a game sells anything, as its scripts say, and how its project says players
//! pay. Every id is made up.

use std::collections::BTreeSet;

use crate::common;

use common::tree::{item, place_text, script};
use placewright_packager::project::{self, Project};
use placewright_packager::purchases::{self, Evidence};
use placewright_packager::{inspect, outputs};

fn found(test: &str, source: &str) -> Evidence {
    let source = format!("local Market = game:GetService(\"MarketplaceService\")\n{source}");
    let main = script("Script", "Main", &source);
    let services = [item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )];
    let path = common::folder("purchases", test).join("Shop.rbxlx");
    std::fs::write(&path, place_text(&services)).unwrap();
    inspect(&path).unwrap().1.purchases
}

/// What a script says, as `uses | products | passes | untold`.
fn said(source: &str) -> String {
    let found = found("said", source);
    let names = |uses: &[String]| {
        let names = uses.iter().map(|used| used.rsplit(": ").next().unwrap());
        names.collect::<Vec<_>>().join(" ")
    };
    format!(
        "{} | {:?} | {:?} | {}",
        names(&found.uses),
        found.products.keys().collect::<BTreeSet<_>>(),
        found.passes.keys().collect::<BTreeSet<_>>(),
        names(&found.untold)
    )
}

#[test]
fn a_game_that_sells_is_told_from_one_that_does_not() {
    for (source, expected) in [
        ("print(Market:GetProductInfo(5).Name)", " | {} | {} | "),
        (
            "print(Market:GetProductInfo(5, Enum.InfoType.Asset).Name)",
            " | {} | {} | ",
        ),
        ("shop:PromptPurchase(player, 5)", " | {} | {} | "),
        ("print('PromptProductPurchase')", " | {} | {} | "),
        (
            "Market:PromptProductPurchase(player, 71)",
            "PromptProductPurchase | {71} | {} | ",
        ),
        (
            "Market:PromptGamePassPurchase(player, 81)",
            "PromptGamePassPurchase | {} | {81} | ",
        ),
        (
            "Market:PromptPurchase(player, 5)",
            "PromptPurchase | {} | {} | ",
        ),
        (
            "local owned = Market:UserOwnsGamePassAsync(player.UserId, 81)",
            "UserOwnsGamePassAsync | {} | {81} | ",
        ),
        (
            "pcall(Market.UserOwnsGamePassAsync, Market, 1, 81)",
            "UserOwnsGamePassAsync | {} | {81} | ",
        ),
        (
            "Market.UserOwnsGamePassAsync(Market, 1, 81)",
            "UserOwnsGamePassAsync | {} | {81} | ",
        ),
        (
            "print(Market:GetProductInfo(71, Enum.InfoType.Product).Name)",
            "GetProductInfo | {71} | {} | ",
        ),
        (
            "print(Market:GetProductInfoAsync(81, Enum.InfoType.GamePass).Name)",
            "GetProductInfoAsync | {} | {81} | ",
        ),
        (
            "Market.ProcessReceipt = function(receipt) end",
            "ProcessReceipt | {} | {} | ",
        ),
        (
            "function Market.ProcessReceipt(receipt) end",
            "ProcessReceipt | {} | {} | ",
        ),
        (
            "Market.PromptGamePassPurchaseFinished:Connect(print)",
            "PromptGamePassPurchaseFinished | {} | {} | ",
        ),
        (
            "local ids = { Coins = 71, Gems = 72 }\n\
             local function buy(id) Market:PromptProductPurchase(player, id) end\n\
             buy(ids.Coins) buy(ids.Gems)",
            "PromptProductPurchase | {71, 72} | {} | ",
        ),
        (
            // What `ProcessReceipt` gives for, by table and by comparison.
            "local gives = {}\ngives[71] = function() end\n\
             Market.ProcessReceipt = function(receipt)\n\
             if receipt.ProductId == 72 then return end\n\
             local id = receipt.ProductId\nreturn gives[id]() end",
            "ProcessReceipt | {71, 72} | {} | ",
        ),
        (
            // Sent to the server by a client, so found by its name alone.
            "local Shop = { Products = { Coins = 1234567, Icon = 7654321 },\n\
             Passes = { { Id = 2345678, Price = 9999999 } }, Best = 8888888 }\n\
             event.OnServerEvent:Connect(function(player, id)\n\
             Market:PromptProductPurchase(player, id) end)",
            "PromptProductPurchase | {1234567} | {2345678} | PromptProductPurchase",
        ),
        (
            "local pad = workspace.Pad\n\
             Market:PromptGamePassPurchase(player, pad:GetAttribute('Sells'))",
            "PromptGamePassPurchase | {} | {} | PromptGamePassPurchase",
        ),
        (
            "Market:PromptProductPurchase(player, tonumber(io.read()))",
            "PromptProductPurchase | {} | {} | PromptProductPurchase",
        ),
    ] {
        assert_eq!(said(source), expected, "{source}");
    }
}

const PLACE: &str = "[game]\nname = \"Shop\"\n\n[[places]]\nfile = \"Shop.rbxlx\"\n";

fn parse(more: &str) -> Result<Project, String> {
    let path = std::path::Path::new("placewright.toml");
    project::parse(path, &format!("{PLACE}{more}")).map_err(|error| error.to_string())
}

const FULL: &str = r#"
[purchases]
provider = "paypal"
currency = "EUR"   # where we are
robux = 0.0125
experience = 4321
skipped-products = [73] # an old one

[purchases.paypal]
email = "shop@example.com"

[[purchases.products]]
# what most players buy
id = 71
name = "100 coins"
robux = 300
icon = 555
fetched = true

[[purchases.passes]]
id = 81
name = "Gold"
description = "It shines."
"#;

#[test]
fn how_players_pay_is_read_and_written_back() {
    let usual = parse("").unwrap();
    assert_eq!(usual.purchases, project::Purchases::default());
    assert_eq!(usual.purchases.sales.currency, "USD");
    assert_eq!(usual.purchases.sales.robux, 0.01);
    assert_eq!(usual.purchases.provider().name(), "paypal");
    assert_eq!(usual.purchases.missing_field().unwrap().key, "email");
    assert!(!usual.to_toml().contains("purchases"));

    let mut full = parse(FULL).unwrap();
    assert!(full.notes.is_empty(), "{:?}", full.notes);
    assert_eq!(full.to_toml(), format!("{PLACE}{FULL}"));
    assert!(full.purchases.missing_field().is_none());
    let sales = &mut full.purchases.sales;
    let price = sales.products[0].price(sales).unwrap();
    assert_eq!(price.to_string(), "€3.75");
    assert_eq!(sales.passes[0].robux, None);

    sales.robux = 0.02;
    sales.passes.clear();
    let mut coins = sales.products[0].clone();
    coins.id = 72;
    sales.products.push(coins);
    let text = full.to_toml();
    assert!(text.contains("# what most players buy") && text.contains("# where we are"));
    assert!(!text.contains("passes"), "{text}");
    let again = project::parse(&full.path, &text).unwrap();
    assert_eq!(again.purchases, full.purchases);

    let mut new = Project::new("placewright.toml".into(), "Shop".to_owned());
    new.places = full.places.clone();
    new.purchases = full.purchases.clone();
    let again = project::parse(&new.path, &new.to_toml()).unwrap();
    assert_eq!(again.purchases, full.purchases);
}

#[test]
fn what_is_wrong_in_it_is_said_with_its_line() {
    for (from, to, line, says) in [
        (
            "\"paypal\"\n",
            "\"pigeon\"\n",
            8,
            "must be one of these: paypal",
        ),
        ("\"EUR\"", "\"GOLD\"", 9, "one PayPal takes, by its code"),
        ("0.0125", "0", 10, "what one Robux is worth"),
        (
            "shop@example.com",
            "shop",
            15,
            "paypal.email must be an email address",
        ),
        ("id = 71\n", "", 17, "this has no id"),
        ("robux = 300", "robux = \"300\"", 21, "whole number"),
    ] {
        let why = parse(&FULL.replace(from, to)).unwrap_err();
        assert!(why.contains(says), "{why}");
        assert!(
            why.starts_with(&format!("placewright.toml:{line}:")),
            "{why}"
        );
    }
    let odd = parse(&FULL.replace("[purchases.paypal]\n", "[purchases.paypal]\nphone = 1\n"));
    assert_eq!(odd.unwrap().notes[0].field, "purchases.paypal.phone");
}

#[test]
fn a_build_gives_the_payments_to_the_server_alone() {
    let source = "game:GetService(\"MarketplaceService\"):PromptProductPurchase(who, 71)";
    let main = script("Script", "Main", source);
    let place = place_text(&[item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )]);
    let folder = common::folder("purchases", "build");
    let outputs_of = |more: &str| {
        format!(
            "[outputs]\nstandalone = false\nserver = true\nclient = true\n\
             coordinator = \"https://play.example.com:50000\"\n{more}"
        )
    };
    let project = common::project_in(&folder, &place, "", &outputs_of(FULL));
    let built = common::bake(&project);
    let details = |pack, side| {
        let bytes = common::load(pack, side, placewright_pack::ids::DETAILS);
        String::from_utf8(bytes).unwrap()
    };
    for (pack, side) in [
        (&built.client, placewright_pack::Side::Client),
        (&built.server, placewright_pack::Side::Server),
    ] {
        let text = details(pack, side);
        assert!(
            text.contains("\"100 coins\"") && text.contains("\"EUR\""),
            "{text}"
        );
        assert!(!text.contains("shop@example.com"));
    }
    let config = outputs::server_config(&project, &built.server, false);
    assert!(
        config.contains("\npayments = \"payments.toml\""),
        "{config}"
    );
    let found = purchases::of_project(&built.places);
    assert_eq!(purchases::missing(&project, &found), Vec::<String>::new());

    let project = common::project_in(&folder, &place, "", &outputs_of(""));
    let config = outputs::server_config(&project, &built.server, false);
    assert!(config.contains("\n# payments = "), "{config}");
    let missing = purchases::missing(&project, &found);
    assert!(
        missing[0].contains("[purchases.paypal] has email"),
        "{missing:?}"
    );
    assert!(
        missing[1].contains("product 71 has no price"),
        "{missing:?}"
    );
}

/// The place in `fixtures/places/18-purchases` writes no id where it is used.
#[test]
fn the_fixture_places_ids_are_found_in_its_tables_and_attributes() {
    let path = placewright_testkit::places::path("18-purchases/Purchases.rbxlx");
    let found = inspect(&path).unwrap().1.purchases;
    let of = |ids: &purchases::Ids| ids.keys().copied().collect::<Vec<_>>();
    assert_eq!(of(&found.products), [1810000001, 1810000002, 1810000003]);
    assert_eq!(of(&found.passes), [1820000001, 1820000002]);
}
