//! The script API of `Players` and `Player`.
//!
//! The work itself is the server's, in `placewright_players`: the runtime holds one
//! [`Server`](placewright_players::Server), the methods here call into it, and each
//! step runs it once the simulation has moved the characters.

use mlua::{IntoLuaMulti, Lua, MultiValue};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::value::vector::{length, sub};
use placewright_core::{DataModel, InstanceId};
use placewright_players::Server;

use super::{list, nothing, optional, Methods};
use crate::runtime::call::{fail, Args};
use crate::runtime::signal::change_foretold;
use crate::runtime::Shared;

const PLAYERS: &str = "Players";
const PLAYER: &str = "Player";

pub(super) const PLAYERS_METHODS: Methods = (
    PLAYERS,
    &[
        ("GetPlayers", get_players),
        ("getPlayers", get_players),
        ("players", get_players),
        ("GetPlayerFromCharacter", from_character),
        ("playerFromCharacter", from_character),
        ("GetPlayerByUserId", by_user_id),
    ],
);

pub(super) const PLAYER_METHODS: Methods = (
    PLAYER,
    &[
        ("LoadCharacter", load_character),
        ("LoadCharacterAsync", load_character),
        ("DistanceFromCharacter", distance),
        ("Move", walk),
        ("HasAppearanceLoaded", has_character),
    ],
);

/// The signals the server fires on `Players`, and those that nothing here gives cause
/// for, listed so that a script can connect to them.
pub(crate) const PLAYERS_SIGNALS: &[&str] = &[
    "PlayerAdded",
    "PlayerRemoving",
    "PlayerMembershipChanged",
    "UserSubscriptionStatusChanged",
];

/// The same of a `Player`.
pub(crate) const PLAYER_SIGNALS: &[&str] = &[
    "CharacterAdded",
    "CharacterRemoving",
    "CharacterAppearanceLoaded",
    "Chatted",
    "Idled",
    "OnTeleport",
];

/// The `Player` children of `Players`, in the order they joined.
pub(super) fn players_of(model: &DataModel, service: InstanceId) -> Vec<InstanceId> {
    let mut players = model.children(service).unwrap_or_default();
    players.retain(|id| model.is_a(*id, PLAYER).unwrap_or(false));
    players
}

/// Takes the characters of these players away with `change`, which gives them new ones or
/// has the players leave. Where events are heard at once, scripts hear of it while the
/// characters are still there.
pub(crate) fn taking_characters<T>(
    shared: &Shared,
    players: &[InstanceId],
    change: impl FnOnce() -> T,
) -> T {
    if players.is_empty() {
        return change();
    }
    let foretell = |model: &mut DataModel| Server::foretell_characters_gone(model, players);
    change_foretold(shared, foretell, change)
}

/// The server's step: health, death and respawning. The runtime calls it in each
/// step once the simulation has run and the jointed parts are placed.
pub(crate) fn step(shared: &Shared, dt: f64) {
    let world = shared.world.host();
    let due = {
        let mut server = shared.players.borrow_mut();
        server.about_to_respawn(&mut shared.model.borrow_mut(), dt)
    };
    taking_characters(shared, &due, || {
        let mut server = shared.players.borrow_mut();
        server.step(&mut shared.model.borrow_mut(), dt, world.as_deref());
    });
    super::looks::warn(shared);
}

fn get_players(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let players = players_of(&shared.model.borrow(), id);
    list(lua, shared, &players)
}

fn from_character(
    lua: &Lua,
    shared: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let character = args.optional_instance(1)?;
    let owner = character.and_then(|character| {
        placewright_core::players::player_of(&shared.model.borrow(), character)
    });
    optional(lua, shared, owner)
}

/// The player in the place with that `UserId`.
pub(crate) fn with_id(model: &DataModel, user: i64) -> Option<InstanceId> {
    let service = model.service(PLAYERS)?;
    let mut players = players_of(model, service).into_iter();
    players.find(|player| model.read(*player).whole("UserId", 0) == user)
}

fn by_user_id(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let user = args.cast_number(1)? as i64;
    let player = with_id(&shared.model.borrow(), user);
    optional(lua, shared, player)
}

/// The player, if a new character may be loaded for it here, which takes the old one away.
pub(super) fn gives_way(shared: &Shared, player: InstanceId) -> Vec<InstanceId> {
    let follows = shared.players.borrow().follows();
    let here = shared.model.borrow().is_destroyed(player) == Ok(false);
    if here && !follows {
        vec![player]
    } else {
        Vec::new()
    }
}

fn load_character(
    _: &Lua,
    shared: &Shared,
    player: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let loaded = taking_characters(shared, &gives_way(shared, player), || {
        let mut server = shared.players.borrow_mut();
        server.load_character(&mut shared.model.borrow_mut(), player)
    });
    match loaded {
        Ok(_) => nothing(),
        Err(error) => fail(format!("LoadCharacter failed: {error}")),
    }
}

fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    let character = model.read(player).instance("Character")?;
    matches!(model.parent(character), Ok(Some(_))).then_some(character)
}

/// How far a point is from the head of the player's character; zero with no character.
fn distance(
    lua: &Lua,
    shared: &Shared,
    player: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    let model = shared.model.borrow();
    let head = character_of(&model, player)
        .and_then(|character| model.find_first_child(character, "Head").ok()?)
        .and_then(|head| model.read(head).cframe("CFrame"));
    head.map_or(0.0, |head| length(sub(point, head.position)))
        .into_lua_multi(lua)
}

/// `Player:Move`: as its character's `Humanoid:Move`.
fn walk(lua: &Lua, shared: &Shared, player: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let humanoid = {
        let model = shared.model.borrow();
        character_of(&model, player)
            .and_then(|character| model.find_first_child_of_class(character, HUMANOID).ok()?)
    };
    match humanoid {
        Some(humanoid) => super::humanoid::walk(lua, shared, humanoid, args),
        None => nothing(),
    }
}

fn has_character(
    lua: &Lua,
    shared: &Shared,
    player: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    character_of(&shared.model.borrow(), player)
        .is_some()
        .into_lua_multi(lua)
}
