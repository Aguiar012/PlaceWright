//! What a store asks of a game, from its project file to what is in its server's folder.

use placewright_packager::outputs;
use placewright_packager::project::shortened;
use placewright_packager::store_page::{self, policy, Uses};
use placewright_packager::{inspect, Project};

use crate::common;
use crate::common::tree::{item, place_text, script};
use crate::outputs::{runtimes, ALL};

const PAGE: &str = "\n[store-page]\ntitle = \"Kart Town\" # shorter\nshort = \"Race.\"\n\
    developer = \"Studio\"\ncontact = \"help@example.com\"\nsends = \"Scores.\"\nodd = 1\n";

fn project_of(name: &str, source: &str, more: &str) -> Project {
    let folder = common::folder("store-page", name);
    let main = script("Script", "Main", source);
    let services = [item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )];
    common::project_in(&folder, &place_text(&services), "", more)
}

fn uses(project: &Project) -> Uses {
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    Uses::of(project, &[report])
}

#[test]
fn the_table_is_read_and_written_as_it_was() {
    let more = format!("[outputs]\nstandalone = true\n{PAGE}");
    let mut project = project_of("table", "", &more);
    assert_eq!(project.store_title(), "Kart Town");
    assert_eq!(project.store_page.sends.as_deref(), Some("Scores."));
    let notes: Vec<_> = project
        .notes
        .iter()
        .map(|note| note.field.as_str())
        .collect();
    assert_eq!(notes, ["store-page.odd"]);
    let text = std::fs::read_to_string(&project.path).unwrap();
    assert_eq!(project.to_toml(), text);
    project.store_page.title = None;
    project.store_page.website = Some("https://example.com".to_owned());
    let text = project.to_toml();
    assert!(!text.contains("Kart Town") && text.contains("website = \"https://example.com\""));
    assert_eq!(project.store_title(), "Test");

    let wrongs = store_page::wrongs(&project);
    let has = |words: &str| wrongs.iter().any(|one| one.contains(words));
    assert!(has("full description is empty") && has("no icon") && has("0 screenshots"));
    assert!(!has("mail") && !has("name"), "{wrongs:?}");
}

#[test]
fn a_name_is_never_longer_than_a_store_takes() {
    for (name, wanted) in [
        (
            "Baseplate - PlaceWright Demo",
            "Baseplate - PlaceWright Demo",
        ),
        (
            "Car Driving - PlaceWright Demo",
            "Car Driving - PlaceWright Demo",
        ),
        (
            "Car Driving - PlaceWright Demo 2",
            "Car Driving - PlaceWright Demo",
        ),
        (
            "The Great Coastal Driving - Online",
            "The Great Coastal Driving",
        ),
        (&"W".repeat(40), &"W".repeat(30)),
        (&"車".repeat(40), &"車".repeat(30)),
    ] {
        assert_eq!(shortened(name), wanted);
    }
}

#[test]
fn what_the_scripts_keep_and_send_is_found() {
    let more = "[outputs]\nstandalone = true\n";
    for (source, saves, hosts) in [
        ("print('https://example.com/a')", false, None),
        (
            "game:GetService('DataStoreService'):GetDataStore('a'):GetAsync('b')",
            true,
            None,
        ),
        (
            "local Http = game:GetService('HttpService')\n\
             Http:PostAsync('https://Scores.example.com:80/a', '')",
            false,
            Some("scores.example.com"),
        ),
        (
            "local web = game:GetService('HttpService')\nlocal at = 'http://example.org'\n\
             pcall(web.GetAsync, web, at)",
            false,
            Some("example.org"),
        ),
    ] {
        let uses = uses(&project_of("keeps", source, more));
        assert_eq!(uses.saves, saves, "{source}");
        assert_eq!(uses.asks, hosts.is_some(), "{source}");
        let found: Vec<_> = uses.hosts.iter().map(String::as_str).collect();
        assert_eq!(found, Vec::from_iter(hosts), "{source}");
    }
}

/// A hosted game's server shows its policy, where the project has one.
#[test]
fn the_server_has_the_policy() {
    let more = format!(
        "[outputs]\nstandalone = false\nserver = true\n\
         coordinator = \"https://play.example.com:50000\"\n{PAGE}"
    );
    let project = project_of("server", "", &more);
    let runtimes = runtimes(project.folder(), &ALL, false);
    let built = common::bake(&project);
    let out = project.folder().join("out");
    let server = out.join("server");
    for has_policy in [false, true] {
        if has_policy {
            policy::write(&project.store_folder(), &uses(&project), 0).unwrap();
        }
        outputs::write(&project, &built, &runtimes, &out).unwrap();
        let config = std::fs::read_to_string(server.join("server.toml")).unwrap();
        let line = "\nprivacy-policy = \"privacy-policy.html\"";
        assert_eq!(config.contains(line), has_policy, "{config}");
        assert_eq!(server.join(outputs::POLICY_FILE).is_file(), has_policy);
    }
}

/// The game's menu opens the policy, once it has an address that a browser opens safely. The
/// copies players have are of the same build still.
#[test]
fn the_game_knows_the_address_of_its_policy() {
    let mut builds = std::collections::BTreeSet::new();
    for (address, wanted) in [
        (
            "https://example.com/policy",
            Some("https://example.com/policy"),
        ),
        ("not yet", None),
    ] {
        let more = format!(
            "{}privacy-policy = \"{address}\"\n\n[[player-data]]\nstore = \"{}{{UserId}}\"\n",
            PAGE.replace("help@", &format!("{wanted:?}@").replace('"', "")),
            builds.len()
        );
        let built = common::bake(&project_of("address", "", &more));
        assert_eq!(built.game.index.privacy_policy.as_deref(), wanted);
        builds.insert(built.game.index.build);
    }
    assert_eq!(builds.len(), 1, "{builds:?}");
}
