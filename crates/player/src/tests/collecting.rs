//! That neither side keeps what the server destroys, however long that goes on.

use placewright_script::Runtime;

use super::*;

const KIT: &str = r#"
local f = Instance.new("Model")
local function new(class, parent, props)
    local i = Instance.new(class)
    for k, v in props or {} do i[k] = v end
    i.Parent = parent
    return i
end
for i = 1, 3 do
    local a = new("Part", f, {Name = "A", Position = Vector3.new(i * 8, 20, 10)})
    local b = new("Part", f, {Name = "B", Position = Vector3.new(i * 8, 24, 10)})
    new("WeldConstraint", a, {Part0 = a, Part1 = b})
    new("WeldConstraint", a, {Part0 = a, Part1 = workspace.Stays})
    new("Sound", a) new("PointLight", a) new("ProximityPrompt", b)
    new("ObjectValue", a, {Value = b}) new("ObjectValue", b, {Value = workspace.Stays})
    new("TextLabel", new("BillboardGui", b, {Adornee = a}))
    new("RemoteEvent", a)
    f.PrimaryPart = a
end
new("Humanoid", f)
shared.go = true
while shared.go do
    local c = f:Clone()
    c.Parent = workspace
    c.A.RemoteEvent:FireAllClients(c.A, {c.B})
    game:GetService("TweenService"):Create(c.B, TweenInfo.new(0.05), {Transparency = 1}):Play()
    for i = 1, 6 do task.wait() end
    c:Destroy()
end
"#;

/// How many instances the server has, and the client.
fn counts(pair: &Pair) -> [usize; 2] {
    let of = |runtime: &Runtime| runtime.model().borrow().instance_count();
    [of(pair.server.runtime()), of(&pair.client.runtime)]
}

/// A client and its server, where a part `Stays`.
fn with_stays(streams: bool) -> Pair {
    let mut model = place();
    let workspace = model.service("Workspace").unwrap();
    let stays = tree::named(&mut model, "Part", "Stays", workspace);
    model.set(stays, "Anchored", Value::Bool(true)).unwrap();
    if streams {
        for (name, value) in [
            ("StreamingEnabled", Value::Bool(true)),
            ("StreamingMinRadius", Value::Number(64.0)),
            ("StreamingTargetRadius", Value::Number(128.0)),
        ] {
            model.set_unchecked(workspace, name, value).unwrap();
        }
    }
    let mut pair = Pair::on(model);
    pair.enter();
    pair.whole_frames(60);
    pair
}

/// Has the server stop destroying, and both sides come back to about what they had.
fn stops(pair: &mut Pair, before: [usize; 2]) {
    pair.server.run_source("stop", "shared.go = false");
    // Long enough for Luau to be made to look once more though nothing else is destroyed.
    pair.whole_frames(3600);
    let after = counts(pair);
    // The last one a client held may wait for Luau, and there are few of those.
    for side in 0..2 {
        assert!(after[side] <= before[side] + 80, "{before:?} {after:?}");
    }
}

fn levels_off(streams: bool) {
    let mut pair = with_stays(streams);
    let before = counts(&pair);
    pair.server.run_source("kit", KIT);
    pair.whole_frames(900);
    let early = counts(&pair);
    pair.whole_frames(1200);
    let late = counts(&pair);
    for side in 0..2 {
        assert!(early[side] > before[side] + 100, "{before:?} {early:?}");
        assert!(late[side] < early[side] * 5 / 4, "{early:?} {late:?}");
    }
    stops(&mut pair, before);
}

/// Wherever Luau's collector is by then.
#[test]
fn what_was_destroyed_goes_whenever_a_game_falls_quiet() {
    for frames in [2100, 2400, 2625, 2925] {
        let mut pair = with_stays(false);
        let before = counts(&pair);
        pair.server.run_source("kit", KIT);
        pair.whole_frames(frames);
        stops(&mut pair, before);
    }
}

#[test]
fn a_joined_client_and_its_server_level_off() {
    levels_off(false);
}

#[test]
fn a_client_of_a_place_that_streams_and_its_server_level_off() {
    levels_off(true);
}

#[test]
fn what_a_waiting_remote_event_names_stays_until_it_is_heard() {
    let mut pair = Pair::on(place());
    pair.enter();
    pair.server.run_source(
        "send",
        "local e = Instance.new('RemoteEvent') e.Name = 'Told' e.Parent = workspace
        local p = Instance.new('Part') p.Name = 'Sent' p.Anchored = true p.Parent = workspace
        task.wait(1) e:FireAllClients(p, { p }) task.wait(1) p:Destroy()",
    );
    pair.whole_frames(1500);
    let heard = "workspace.Told.OnClientEvent:Connect(function(p, list)
            workspace:SetAttribute('Heard', p.Name .. ' ' .. list[1].Name)
        end)";
    pair.client.runtime.run_source("hear", heard);
    pair.whole_frames(5);
    pair.client.runtime.run_source(
        "check",
        "assert(workspace:GetAttribute('Heard') == 'Sent Sent') workspace.Name = 'Right'",
    );
    let model = pair.client.runtime.model().borrow();
    let workspace = model.service("Workspace").unwrap();
    assert_eq!(&*model.name(workspace).unwrap(), "Right");
}

/// Things made and dropped, and a model that was in the game and is taken out, for ever.
const DROPPED: &str = r#"
local f = Instance.new("Model")
for i = 1, 5 do
    local p = Instance.new("Part") p.Anchored = true p.Parent = f
    Instance.new("Decal", p) Instance.new("RemoteEvent", p)
    f.PrimaryPart = p
end
shared.go = true
while shared.go do
    f:Clone()
    local c = f:Clone()
    c.Parent = workspace
    if game:GetService("RunService"):IsServer() then
        c.Part.RemoteEvent:FireAllClients(c.PrimaryPart)
    end
    for i = 1, 4 do task.wait() end
    c.Parent = nil
end
"#;

fn dropped_levels_off(on_server: bool) {
    let mut pair = Pair::on(place());
    pair.enter();
    pair.whole_frames(60);
    let runs = |pair: &mut Pair, source: &str| match on_server {
        true => pair.server.run_source("drop", source),
        false => pair.client.runtime.run_source("drop", source),
    };
    let before = counts(&pair);
    let side = usize::from(!on_server);
    runs(&mut pair, DROPPED);
    // It goes up until the scripts' own collector has run, then down: its height is what counts.
    let height = |pair: &mut Pair| {
        (0..24).fold([0, 0], |most: [usize; 2], _| {
            pair.whole_frames(100);
            let now = counts(pair);
            [most[0].max(now[0]), most[1].max(now[1])]
        })
    };
    let early = height(&mut pair);
    let late = height(&mut pair);
    assert!(early[side] > before[side] + 1000, "{before:?} {early:?}");
    for side in 0..2 {
        assert!(late[side] <= early[side] * 5 / 4, "{early:?} {late:?}");
    }
}

#[test]
fn what_a_server_takes_out_and_drops_levels_off_on_both_sides() {
    dropped_levels_off(true);
}

#[test]
fn what_a_client_makes_and_drops_levels_off() {
    dropped_levels_off(false);
}

#[test]
fn a_client_keeps_what_the_server_has_though_a_script_took_it_out() {
    let mut model = place();
    let workspace = model.service("Workspace").unwrap();
    let folder = tree::named(&mut model, "Folder", "F", workspace);
    tree::named(&mut model, "Folder", "Inner", folder);
    let mut pair = Pair::on(model);
    pair.enter();
    pair.whole_frames(60);
    let drops = "local f = workspace.F
        local own = Instance.new('Folder') own.Name = 'Own' own.Parent = f
        f.Parent = nil
        for i = 1, 200 do Instance.new('Part') end";
    pair.client.runtime.run_source("drop", drops);
    pair.whole_frames(2000);
    let moves = "workspace.F.Inner.Name = 'Renamed' local n = Instance.new('Folder') n.Name = 'New'
        n.Parent = workspace workspace.F.Parent = n";
    pair.server.run_source("move", moves);
    pair.whole_frames(30);
    let found = {
        let model = pair.client.runtime.model().borrow();
        let workspace = model.service("Workspace").unwrap();
        let child = |id, name: &str| model.find_first_child(id, name).unwrap();
        let folder = child(workspace, "New").and_then(|new| child(new, "F"));
        folder.map(|f| (child(f, "Renamed").is_some(), child(f, "Own").is_some()))
    };
    assert_eq!(found, Some((true, true)));
}

#[test]
fn what_a_server_holds_with_no_parent_comes_back_to_the_client() {
    let mut pair = Pair::on(place());
    pair.enter();
    let source = "local m = Instance.new('Model') m.Name = 'M' m.Parent = workspace
        local p = Instance.new('Part') p.Name = 'P' p.Anchored = true p.Parent = m
        m = nil task.wait(1) p.Parent.Parent = nil
        for i = 1, 200 do Instance.new('Part') end
        task.wait(30) p.Parent.Parent = workspace";
    pair.server.run_source("hold", source);
    let there = |pair: &Pair| {
        let model = pair.client.runtime.model().borrow();
        let workspace = model.service("Workspace").unwrap();
        let found = model.find_first_child(workspace, "M").unwrap();
        found.is_some_and(|m| model.find_first_child(m, "P").unwrap().is_some())
    };
    pair.whole_frames(30);
    assert!(there(&pair));
    pair.whole_frames(300);
    assert!(!there(&pair));
    pair.whole_frames(1700);
    assert!(there(&pair));
}

#[test]
fn a_focus_a_player_was_given_stays() {
    let mut pair = Pair::on(place());
    pair.enter();
    let source = "local p = Instance.new('Part') p.Name = 'Focus'
        game.Players:GetPlayers()[1]:AddReplicationFocus(p)
        for i = 1, 200 do local q = Instance.new('Part') q.Name = 'Other' end";
    pair.server.run_source("focus", source);
    pair.whole_frames(2000);
    let model = pair.server.runtime().model().borrow();
    let named = |name: &str| {
        let all = model.instances_of("Part");
        all.filter(|id| &*model.name(*id).unwrap() == name).count()
    };
    assert_eq!((named("Focus"), named("Other")), (1, 0));
}
