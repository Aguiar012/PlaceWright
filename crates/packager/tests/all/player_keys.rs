//! The keys of the data stores that are about one player: those found in the scripts, those
//! written in the project file, and what the developer is told of the others.

use placewright_packager::player_keys::{in_words, of_project};
use placewright_packager::{inspect, Project};
use placewright_roles::PlayerKeys;

use crate::common;
use crate::common::tree::{item, place_text, script};

const SERVICE: &str = "local data = game:GetService('DataStoreService')\n";

fn project_of(name: &str, scripts: &[(&'static str, &'static str, &str)], more: &str) -> Project {
    let folder = common::folder("player-keys", name);
    let scripts = scripts
        .iter()
        .map(|(class, name, source)| script(class, name, source));
    let services = [item(
        "ServerScriptService",
        "ServerScriptService",
        scripts.collect(),
    )];
    common::project_in(&folder, &place_text(&services), "", more)
}

/// The keys found, in words, and the lines told of.
fn found(project: &Project) -> (Vec<String>, Vec<String>) {
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    let (keys, untold) = of_project(project, &[report]);
    (keys.iter().map(in_words).collect(), untold)
}

#[test]
fn keys_made_from_a_players_number_are_found() {
    for (source, wanted) in [
        (
            "local s = data:GetDataStore('Coins')\n\
             game.Players.PlayerAdded:Connect(function(player)\n\
             s:GetAsync('player-' .. player.UserId) end)",
            "the key `player-{UserId}` of the store `Coins`",
        ),
        (
            "local s = data:GetDataStore('Coins', 'v2')\n\
             local function key(p) return `p_{p.UserId}` end\n\
             game.Players.PlayerRemoving:Connect(function(player) s:SetAsync(key(player), 1) end)",
            "the key `p_{UserId}` of the store `Coins` in the scope `v2`",
        ),
        (
            "local ranks = data:GetOrderedDataStore('Ranks')\n\
             local function save(userId, n)\n\
             pcall(function() ranks:UpdateAsync(tostring(userId), f) end) end\n\
             remote.OnServerEvent:Connect(function(p, n) save(p.UserId, n) end)",
            "the key `{UserId}` of the store `Ranks`",
        ),
        (
            "local s = data:GetDataStore('Coins')\nlocal KEY = 'u/%d/coins'\n\
             pcall(s.SetAsync, s, KEY:format(player.UserId), 1)",
            "the key `u/{UserId}/coins` of the store `Coins`",
        ),
        (
            "local s = data:GetDataStore('Coins')\n\
             s.IncrementAsync(s, string.format('%s-%s', 'c', userId), 1)",
            "the key `c-{UserId}` of the store `Coins`",
        ),
        (
            "data:GetDataStore('Save' .. player.UserId):SetAsync('slot' .. n, 1)",
            "every key of the store `Save{UserId}`",
        ),
        (
            "data:GetDataStore('Save', player.UserId):SetAsync('coins', 1)",
            "every key of the store `Save` in the scope `{UserId}`",
        ),
        (
            "data:GetGlobalDataStore():SetAsync('coins-' .. player.UserId, 1)",
            "the key `coins-{UserId}` of the global data store",
        ),
    ] {
        let project = project_of(
            "found",
            &[("Script", "Main", &[SERVICE, source].concat())],
            "",
        );
        let (keys, untold) = found(&project);
        assert_eq!(keys, [wanted], "{source}");
        assert!(untold.is_empty(), "{source}: {untold:?}");
    }
}

/// A module that saves, as many games have one, is followed from who calls it.
#[test]
fn a_module_that_saves_is_followed() {
    let module = [
        SERVICE,
        "local Saves = {}\nSaves.__index = Saves\n\
         function Saves.new(player)\nlocal self = setmetatable({}, Saves)\n\
         self.key = 'save_' .. player.UserId\nself.store = data:GetDataStore('Profiles')\n\
         return self\nend\n\
         function Saves:write(value)\nself.store:SetAsync(self.key, value)\nend\nreturn Saves",
    ]
    .concat();
    let main = "local Saves = require(script.Parent.Saves)\n\
                game.Players.PlayerAdded:Connect(function(p) Saves.new(p):write(1) end)";
    let scripts = [
        ("ModuleScript", "Saves", &*module),
        ("Script", "Main", main),
    ];
    let (keys, untold) = found(&project_of("module", &scripts, ""));
    assert_eq!(keys, ["the key `save_{UserId}` of the store `Profiles`"]);
    assert!(untold.is_empty(), "{untold:?}");
}

#[test]
fn a_key_that_cannot_be_told_is_said() {
    for (source, lines) in [
        // A game's own record is nobody's, and a memory store ends by itself.
        ("data:GetDataStore('Top'):SetAsync('list', 1)", 0),
        (
            "data:GetDataStore('a')\ngame:GetService('MemoryStoreService'):GetHashMap('m')\
             :SetAsync(player.Name, 1, 60)",
            0,
        ),
        ("data:GetDataStore('Coins'):SetAsync(player.Name, 1)", 1),
        (
            "data:GetDataStore(names[i]):SetAsync('p' .. player.UserId, 1)",
            1,
        ),
        (
            "local store = require(somewhere).open()\nstore:UpdateAsync(key, f)",
            1,
        ),
        (
            "data:GetDataStore('Slots'):SetAsync(slot() .. '-' .. player.UserId, 1)",
            1,
        ),
    ] {
        let source = [SERVICE, source].concat();
        let (keys, untold) = found(&project_of("untold", &[("Script", "Main", &source)], ""));
        assert!(keys.is_empty(), "{source}: {keys:?}");
        assert_eq!(untold.len(), lines, "{source}: {untold:?}");
        assert!(untold.iter().all(|at| at.contains("Main:")), "{untold:?}");
    }
}

/// What the developer writes down and what is found both come into the server's pack.
#[test]
fn the_pack_has_the_keys_of_the_scripts_and_of_the_project() {
    let more = "[[player-data]]\nstore = \"Slots\"\nkey = \"{UserId}-one\"\n\
                [[player-data]]\nstore = \"Own{UserId}\"\nscope = \"b\"\n";
    let source = [
        SERVICE,
        "data:GetDataStore('a'):SetAsync('b' .. player.UserId, 1)",
    ]
    .concat();
    let project = project_of("pack", &[("Script", "Main", &source)], more);
    assert!(project.notes.is_empty());
    let text = std::fs::read_to_string(&project.path).unwrap();
    assert_eq!(project.to_toml(), text);
    let built = common::bake(&project);
    let own = PlayerKeys {
        store: "Own{UserId}".to_owned(),
        scope: "b".to_owned(),
        key: None,
    };
    let wanted = [
        own,
        PlayerKeys::new("Slots", "{UserId}-one"),
        PlayerKeys::new("a", "b{UserId}"),
    ];
    assert_eq!(built.server.index.player_keys, wanted);
    assert_eq!(built.game.index.player_keys, wanted);
}

#[test]
fn player_data_that_names_no_player_is_refused() {
    let folder = common::folder("player-keys", "refused");
    for (text, why) in [
        (
            "[[player-data]]\nstore = \"Coins\"\nkey = \"all\"\n",
            "{UserId}",
        ),
        ("[[player-data]]\nkey = \"{UserId}\"\n", "may not be empty"),
        ("[player-data]\nstore = \"{UserId}\"\n", "[[player-data]]"),
    ] {
        let project = common::project_in(&folder, &place_text(&[]), "", "");
        let whole = std::fs::read_to_string(&project.path).unwrap();
        std::fs::write(&project.path, format!("{whole}\n{text}")).unwrap();
        let error = placewright_packager::project::read(&project.path).unwrap_err();
        assert!(error.message.contains(why), "{}", error.message);
        assert!(error.line.is_some());
    }
}
