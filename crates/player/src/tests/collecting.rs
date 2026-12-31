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

fn levels_off(streams: bool) {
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
    pair.server.run_source("stop", "shared.go = false");
    pair.whole_frames(2400);
    let after = counts(&pair);
    // The last one a client held may wait for Luau, and there are few of those.
    for side in 0..2 {
        assert!(after[side] <= before[side] + 80, "{before:?} {after:?}");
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
