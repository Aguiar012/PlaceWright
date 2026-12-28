//! Whether a game sells anything, as its scripts say, and how its project says players
//! pay. Every id is made up.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::common;

use common::tree::{item, place_text, script};
use placewright_pack::Side;
use placewright_packager::project::{self, Project};
use placewright_packager::purchases::{self, Evidence};
use placewright_packager::{inspect, outputs};
use placewright_payments::Use;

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
mode = "sandbox"
client-id = "our-app"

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

/// The fields a game played so still needs.
fn keys(purchases: &project::Purchases, uses: &[Use]) -> Vec<&'static str> {
    let missing = purchases.missing_fields(uses);
    missing.iter().map(|field| field.key).collect()
}

#[test]
fn how_players_pay_is_read_and_written_back() {
    let usual = parse("").unwrap();
    assert_eq!(usual.purchases, project::Purchases::default());
    assert_eq!(usual.purchases.sales.currency, "USD");
    assert_eq!(usual.purchases.sales.robux, 0.01);
    assert_eq!(usual.purchases.provider().name(), "paypal");
    assert_eq!(
        keys(&usual.purchases, &[Use::Hosted]),
        ["client-id", "secret"]
    );
    assert_eq!(keys(&usual.purchases, &[Use::Alone]), [""; 0]);
    assert!(!usual.to_toml().contains("purchases"));

    let mut full = parse(FULL).unwrap();
    assert!(full.notes.is_empty(), "{:?}", full.notes);
    assert_eq!(full.to_toml(), format!("{PLACE}{FULL}"));
    assert_eq!(keys(&full.purchases, &[Use::Hosted]), ["secret"]);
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
            "\"sandbox\"",
            "\"moon\"",
            15,
            "paypal.mode must be live or sandbox",
        ),
        (
            "client-id = \"our-app\"",
            "secret = \"our-secret\"",
            16,
            "PLACEWRIGHT_PAYPAL_SECRET",
        ),
        ("id = 71\n", "", 18, "this has no id"),
        ("robux = 300", "robux = \"300\"", 22, "whole number"),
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

const SECRET: &str = "a-secret-no-player-may-have";

fn secret(name: &str) -> Option<String> {
    (name == "PLACEWRIGHT_PAYPAL_SECRET").then(|| SECRET.to_owned())
}

/// A project whose one script sells product 71.
fn selling(folder: &Path, outputs: &str, more: &str) -> Project {
    let source = "game:GetService(\"MarketplaceService\"):PromptProductPurchase(who, 71)";
    let main = script("Script", "Main", source);
    let services = [item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )];
    let more = format!("[outputs]\n{outputs}\n{more}");
    common::project_in(folder, &place_text(&services), "", &more)
}

#[test]
fn what_is_still_needed_goes_by_the_outputs() {
    let folder = common::folder("purchases", "needed");
    let hosted = "standalone = false\nserver = true";
    let both = "standalone = true\nserver = true";
    let alone = "standalone = true";
    let priced = FULL;
    let unpriced = "";
    let id = "until [purchases.paypal] has client-id";
    let word = "until the PayPal secret is given, in the wizard or as PLACEWRIGHT_PAYPAL_SECRET";
    let price = "product 71 has no price";
    let server = "PayPal needs a server";
    for (outputs, more, expected) in [
        (hosted, unpriced, vec![id, word, price]),
        (hosted, priced, vec![word]),
        (both, priced, vec![word, server]),
        (alone, unpriced, vec![server, price]),
        (alone, priced, vec![server]),
    ] {
        let mut project = selling(&folder, outputs, more);
        let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
        let found = purchases::of_project(&[report]);
        let missing = purchases::missing(&project, &found);
        let as_expected = missing.iter().zip(&expected).all(|(a, b)| a.contains(b));
        assert!(
            missing.len() == expected.len() && as_expected,
            "{missing:?}"
        );
        project.purchases.take_secrets(secret);
        let missing = purchases::missing(&project, &found);
        assert!(!missing.iter().any(|one| one.contains(word)), "{missing:?}");
    }
}

/// Every file under a folder.
fn files(folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(files(&path));
        } else {
            all.push(path);
        }
    }
    all
}

#[test]
fn the_secret_is_in_the_files_of_the_game_servers_alone() {
    for (hosting, holders) in [
        ("run", ["server/payments.toml"]),
        ("agents", ["server/host/payments.toml"]),
    ] {
        let folder = common::folder("purchases", hosting);
        let outputs_of = format!(
            "standalone = true\nserver = true\nclient = true\nbrowser = true\n\
             hosting = \"{hosting}\"\ncoordinator = \"https://play.example.com:50000\""
        );
        let mut project = selling(&folder, &outputs_of, FULL);
        project.purchases.take_secrets(secret);
        assert!(!format!("{project:?}").contains(SECRET));
        std::fs::write(&project.path, project.to_toml()).unwrap();
        let built = common::bake(&project);
        let runtimes = crate::outputs::runtimes(&folder, &crate::outputs::ALL, true);
        let out = folder.join("build");
        let written = outputs::write(&project, &built, &runtimes, &out).unwrap();
        assert_eq!(written.skipped.len(), 1, "{:?}", written.skipped);

        let holds = |bytes: &[u8]| {
            let mut parts = bytes.windows(SECRET.len());
            parts.any(|part| part == SECRET.as_bytes())
        };
        let mut held = Vec::new();
        for path in files(&folder) {
            let bytes = std::fs::read(&path).unwrap();
            let name = path.strip_prefix(&out).unwrap_or(&path);
            let name = name.to_string_lossy().replace('\\', "/");
            if holds(&bytes) {
                held.push(name);
            } else if name.ends_with(".zip") {
                // A zip's names are not squeezed: only the game servers' has the file.
                let file = b"/payments.toml";
                let has = bytes.windows(file.len()).any(|part| part == file);
                let expected = match hosting {
                    "run" => "Game server.zip",
                    _ => "Game host.zip",
                };
                assert_eq!(has, name.ends_with(&expected["Game".len()..]), "{name}");
            }
        }
        assert_eq!(held, holders);
        // What the packs hold squeezed.
        for (pack, side) in [
            (&built.game, Side::Client),
            (&built.game, Side::Server),
            (&built.client, Side::Client),
            (built.browser(), Side::Client),
            (&built.server, Side::Server),
        ] {
            assert!(!common::load_all(pack, side).iter().any(|one| holds(one)));
        }

        let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
        let on = "\npayments = \"payments.toml\"";
        if hosting == "run" {
            assert!(read("server/server.toml").contains(on));
        } else {
            assert!(read("server/host/server.toml").contains(on));
            assert!(!read("server/coordinator/server.toml").contains("payments"));
        }
    }
}

#[test]
fn a_secret_that_was_not_given_is_a_line_to_fill_in() {
    let folder = common::folder("purchases", "no-secret");
    let project = selling(&folder, "standalone = false\nserver = true", FULL);
    let built = common::bake(&project);
    let config = outputs::server_config(&project, &built.server, false);
    assert!(config.contains("\n# payments = "), "{config}");
    let runtimes = crate::outputs::runtimes(&folder, &crate::outputs::ALL, false);
    let out = folder.join("build");
    outputs::write(&project, &built, &runtimes, &out).unwrap();
    let text = std::fs::read_to_string(out.join("server/payments.toml")).unwrap();
    assert!(text.contains("client-id = \"our-app\""), "{text}");
    assert!(text.contains("# secret = \"\""), "{text}");

    let details = common::load(&built.server, Side::Server, placewright_pack::ids::DETAILS);
    let details = String::from_utf8(details).unwrap();
    assert!(details.contains("\"100 coins\"") && details.contains("\"EUR\""));
    assert!(!details.contains("our-app"), "{details}");
}

/// The place in `fixtures/places/18-purchases` writes no id where it is used.
#[test]
fn the_fixture_places_ids_are_found_in_its_tables_and_attributes() {
    let path = placewright_testkit::places::path("18-purchases/Purchases.rbxlx");
    let found = inspect(&path).unwrap().1.purchases;
    let of = |ids: &purchases::Ids| ids.keys().copied().collect::<Vec<_>>();
    assert_eq!(of(&found.products), [3754210372, 3754210613, 3754210925]);
    assert_eq!(of(&found.passes), [2134157908, 2134460523]);
}
