//! What Roblox's own platform answers about people, answered by a game that has none.
//!
//! The players in the place are known by name and by id, and nobody else is. Nobody has
//! friends, groups or a membership, and nobody is banned, so a question about those is
//! answered as Roblox answers it for such a player, with nothing in it. What Roblox itself
//! raises an error for, a user or a group that does not exist, is an error here, and so is
//! a ban, which nothing here would keep to.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use placewright_players::Ping;

use super::players::{players_of, with_id};
use super::Methods;
use crate::remote::decides;
use crate::remote::session::local_player;
use crate::runtime::call::{cannot_cast, fail, or_fail, Args};
use crate::runtime::services::{settle, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::stores::pages::{show, Page, Target};
use crate::values::from_lua;

pub(super) const PLAYERS_METHODS: Methods = (
    "Players",
    &[
        ("GetNameFromUserIdAsync", name_of),
        ("GetUserIdFromNameAsync", id_of),
        ("GetUserThumbnailAsync", no_picture),
    ],
);

const PLAYERS: &str = "Players";
const GROUPS: &str = "GroupService";

/// Those that yield, as each does that asks the platform.
pub(crate) const ASKING: &[ServiceMethod] = &[
    (PLAYERS, "GetFriendsAsync", Does::Waits(friends)),
    (
        PLAYERS,
        "GetProfileConfigurationFromUserIdAsync",
        Does::Waits(profile),
    ),
    (PLAYERS, "BanAsync", Does::Waits(ban)),
    (PLAYERS, "UnbanAsync", Does::Waits(unban)),
    (PLAYERS, "GetBanHistoryAsync", Does::Waits(ban_history)),
    (GROUPS, "GetGroupsAsync", Does::Waits(groups_of)),
    (GROUPS, "GetRolesInGroupAsync", Does::Waits(roles)),
    (GROUPS, "GetGroupInfoAsync", Does::Waits(group_info)),
    (GROUPS, "GetAlliesAsync", Does::Waits(related_groups)),
    (GROUPS, "GetEnemiesAsync", Does::Waits(related_groups)),
    (GROUPS, "PromptJoinAsync", Does::Waits(prompt_join)),
];

pub(super) const PLAYER_METHODS: Methods = (
    "Player",
    &[
        ("IsFriendsWith", no),
        ("isFriendsWith", no),
        ("IsFriendsWithAsync", no),
        ("IsBestFriendsWith", no),
        ("IsInGroup", no),
        ("IsInGroupAsync", no),
        ("IsVerified", no),
        ("GetRankInGroup", no_rank),
        ("GetRankInGroupAsync", no_rank),
        ("GetRoleInGroup", guest),
        ("GetRoleInGroupAsync", guest),
        ("GetFriendsOnline", nobody),
        ("GetFriendsOnlineAsync", nobody),
        ("GetFriendsInServerAsync", nobody),
        ("GetFriendsInUniverseAsync", nobody),
        ("GetFriendsWhoPlayedAsync", nobody),
        ("WaitForDataReady", yes),
        ("waitForDataReady", yes),
        ("GetNetworkPing", ping),
        ("PromptAgeCheck", nothing_shown),
    ],
);

pub(super) const STARTER_METHODS: Methods = (
    "StarterPlayer",
    &[
        ("GetLoadCharacterLayeredClothing", layered),
        ("SetLoadCharacterLayeredClothing", set_layered),
    ],
);

const LAYERED: &str = "LoadCharacterLayeredClothing";

type Answer = mlua::Result<MultiValue>;

/// Pages of a class with nothing in them.
fn no_pages(
    lua: &Lua,
    shared: &Rc<Shared>,
    thread: Thread,
    class: &'static str,
) -> mlua::Result<()> {
    let page = Page {
        items: lua.create_table()?,
        cursor: String::new(),
        next: None,
    };
    show(shared, lua, thread, Target::New(class), Ok(page));
    Ok(())
}

fn servers_alone(shared: &Shared, name: &str) -> mlua::Result<()> {
    if decides(shared) {
        return Ok(());
    }
    fail(format!("{name} can only be called from the server"))
}

fn friends(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    args.cast_number(1)?;
    no_pages(lua, shared, thread, "FriendPages")
}

/// Nobody has chosen a background or a frame, and each may be missing, as documented.
fn profile(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    servers_alone(shared, "GetProfileConfigurationFromUserIdAsync")?;
    args.cast_number(1)?;
    let nothing = LuaValue::Table(lua.create_table()?);
    settle(shared, lua, thread, Ok(vec![nothing]));
    Ok(())
}

/// A game told that a player is banned would count on their staying out, which nothing
/// here sees to.
fn ban(_: &Lua, shared: &Rc<Shared>, _: InstanceId, _: &Args, _: Thread) -> mlua::Result<()> {
    servers_alone(shared, "BanAsync")?;
    fail("this game has no platform to keep a player out: keep a list of its own, and Kick")
}

/// Nobody is banned, so whoever is named is not from here on either.
fn unban(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    servers_alone(shared, "UnbanAsync")?;
    if !args.get(1).is_table() {
        return cannot_cast(args.get(1), "Dictionary");
    }
    settle(shared, lua, thread, Ok(Vec::new()));
    Ok(())
}

fn ban_history(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    servers_alone(shared, "GetBanHistoryAsync")?;
    args.cast_number(1)?;
    no_pages(lua, shared, thread, "BanHistoryPages")
}

fn groups_of(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    args.cast_number(1)?;
    let none = LuaValue::Table(lua.create_table()?);
    settle(shared, lua, thread, Ok(vec![none]));
    Ok(())
}

fn roles(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    args.cast_number(1)?;
    args.cast_number(2)?;
    let told = lua.create_table()?;
    told.raw_set("IsMember", false)?;
    told.raw_set("Roles", lua.create_table()?)?;
    settle(shared, lua, thread, Ok(vec![LuaValue::Table(told)]));
    Ok(())
}

/// There is no group to tell of.
fn group_info(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args, _: Thread) -> mlua::Result<()> {
    let group = args.cast_number(1)? as i64;
    fail(format!("there is no group with the id {group}"))
}

fn related_groups(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    args.cast_number(1)?;
    no_pages(lua, shared, thread, "StandardPages")
}

/// Nothing is shown, and the player has not joined: what Roblox gives for one who may not.
fn prompt_join(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    args.cast_number(1)?;
    let none = shared.to_lua(lua, &Value::enum_item("GroupMembershipStatus", 0))?;
    settle(shared, lua, thread, Ok(vec![none]));
    Ok(())
}

fn no(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    false.into_lua_multi(lua)
}

fn yes(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    true.into_lua_multi(lua)
}

fn no_rank(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    0.into_lua_multi(lua)
}

fn guest(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    "Guest".into_lua_multi(lua)
}

fn nobody(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    lua.create_table()?.into_lua_multi(lua)
}

/// The round trip the host measured, in seconds; none for a player on this machine. A
/// client knows its own alone.
fn ping(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    if !decides(shared) && local_player(shared) != Some(id) {
        return fail("GetNetworkPing can only be called on the local player from a client");
    }
    let model = shared.model.borrow();
    let ping = model.attached::<Ping>(id);
    ping.map_or(0.0, |ping| ping.0.get()).into_lua_multi(lua)
}

/// There is no check of anybody's age, and the whole place is always there: nothing is
/// streamed that a focus could change.
fn nothing_shown(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    super::nothing()
}

fn layered(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let now = shared.model.borrow().get(id, LAYERED);
    let now = now.unwrap_or_else(|_| Value::enum_item(LAYERED, 0));
    shared.to_lua(lua, &now)?.into_lua_multi(lua)
}

fn set_layered(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let Ok(mode) = from_lua(args.get(1)) else {
        return cannot_cast(args.get(1), LAYERED);
    };
    or_fail(shared.model.borrow_mut().set(id, LAYERED, mode))?;
    super::nothing()
}

/// No picture, and not ready.
fn no_picture(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    ("", false).into_lua_multi(lua)
}

fn name_of(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let user = args.cast_number(1)? as i64;
    let model = shared.model.borrow();
    match with_id(&model, user).and_then(|player| model.name(player).ok()) {
        Some(name) => name.to_string().into_lua_multi(lua),
        None => fail(format!("no player here has the user id {user}")),
    }
}

fn id_of(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let model = shared.model.borrow();
    let named = |player: &InstanceId| {
        let own = model.name(*player);
        own.is_ok_and(|own| own.eq_ignore_ascii_case(&name))
    };
    match players_of(&model, id).iter().find(|player| named(player)) {
        Some(player) => model.read(*player).whole("UserId", 0).into_lua_multi(lua),
        None => fail(format!("no player here is named {name}")),
    }
}
