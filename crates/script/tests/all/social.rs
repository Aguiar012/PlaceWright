//! What the calls that ask Roblox's platform about people answer in a game that has none:
//! what Roblox answers for a player with no friends and no groups.

use crate::support::{World, FAILS};

fn world() -> World {
    let world = World::real();
    world.printed(FAILS);
    world.printed(
        "_G.Players = game:GetService('Players') _G.Groups = game:GetService('GroupService')",
    );
    world
}

#[test]
fn a_player_has_no_friends_and_was_never_banned() {
    world().prints_in(
        8,
        r#"
        local Players = _G.Players
        for class, pages in {
            FriendPages = Players:GetFriendsAsync(1),
            BanHistoryPages = Players:GetBanHistoryAsync(1),
        } do
            assert(pages:IsA(class) and pages.IsFinished and #pages:GetCurrentPage() == 0)
            shared.fails("No pages to advance to.", pages.AdvanceToNextPageAsync, pages)
        end
        assert(next(Players:GetProfileConfigurationFromUserIdAsync(1)) == nil)
        assert(Players:UnbanAsync({ UserIds = { 1 }, ApplyToUniverse = true }) == nil)
        print("done")
        "#,
        &["done"],
    );
}

#[test]
fn a_ban_that_nothing_would_keep_to_fails() {
    world().prints(
        r#"
        shared.fails("no platform to keep a player out", function()
            _G.Players:BanAsync({ UserIds = { 1 }, Duration = -1, DisplayReason = "", PrivateReason = "" })
        end)
        print("done")
        "#,
        &["done"],
    );
}

#[test]
fn what_is_the_servers_alone_fails_on_a_client() {
    let world = world();
    world.runtime.follow_server();
    world.prints_in(
        4,
        r#"
        for _, name in {
            "BanAsync", "UnbanAsync", "GetBanHistoryAsync", "GetProfileConfigurationFromUserIdAsync",
        } do
            shared.fails(name .. " can only be called from the server", function()
                _G.Players[name](_G.Players, 1)
            end)
        end
        print(#_G.Players:GetFriendsAsync(1):GetCurrentPage(), #_G.Groups:GetGroupsAsync(1))
        "#,
        &["0 0"],
    );
}

#[test]
fn a_player_is_in_no_group_whichever_way_it_is_asked() {
    let world = world();
    world.printed("_G.Players.CharacterAutoLoads = false");
    let user = placewright_script::User {
        name: "Ada".to_owned(),
        display_name: "Ada".to_owned(),
        user_id: 1,
    };
    world.runtime.add_local_player(&user).unwrap();
    world.prints_in(
        12,
        r#"
        local Groups, ada = _G.Groups, _G.Players.Ada
        assert(#Groups:GetGroupsAsync(ada.UserId) == 0)
        local held = Groups:GetRolesInGroupAsync(ada.UserId, 7)
        assert(held.IsMember == false and #held.Roles == 0)
        for _, ending in { "", "Async" } do
            assert(ada["IsInGroup" .. ending](ada, 7) == false)
            assert(ada["GetRankInGroup" .. ending](ada, 7) == 0)
            assert(ada["GetRoleInGroup" .. ending](ada, 7) == "Guest")
        end
        for _, name in { "GetAlliesAsync", "GetEnemiesAsync" } do
            local pages = Groups[name](Groups, 7)
            assert(pages:IsA("StandardPages") and pages.IsFinished and #pages:GetCurrentPage() == 0)
        end
        assert(Groups:PromptJoinAsync(7) == Enum.GroupMembershipStatus.None)
        shared.fails("there is no group with the id 7", Groups.GetGroupInfoAsync, Groups, 7)
        print("done")
        "#,
        &["done"],
    );
}
