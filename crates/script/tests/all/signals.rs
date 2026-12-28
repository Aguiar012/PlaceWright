//! Signals, connections and the two delivery modes.

use std::rc::Rc;

use crate::support::World;
use placewright_core::DataModel;
use placewright_script::OutputLevel;

const LISTEN: &str = r#"
    local part = workspace.Part
    part.Changed:Connect(function(property)
        print("changed", property, part.Transparency)
    end)
    part:GetPropertyChangedSignal("Transparency"):Connect(function(...)
        print("signal", select('#', ...), part.Transparency)
    end)
    print("before")
    part.Transparency = 0.5
    print("after")
"#;

#[test]
fn deferred_listeners_run_at_the_resumption_point() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    // Connect the listeners; the rest of this test watches when they run.
    w.run(
        LISTEN
            .replace("part.Transparency = 0.5", "part.Transparency = 0.25")
            .as_str(),
    );
    w.clear();
    w.run(
        r#"
        task.spawn(function()
            print("before")
            workspace.Part.Transparency = 0.5
            print("after")
            task.wait()
            print("next step")
        end)
        print("end of chunk")
        "#,
    );
    // The listeners ran at the resumption point after the chunk, not inside the set.
    assert_eq!(
        w.lines(),
        [
            "before",
            "after",
            "end of chunk",
            "changed Transparency 0.5",
            "signal 0 0.5"
        ]
    );
    w.steps(1);
    assert_eq!(w.lines().len(), 6);
    w.steps(3);
    assert_eq!(w.lines().len(), 6);
    w.clear();
    // Inside a step: a set in phase 2 is delivered in the same step, after the
    // threads that were due.
    w.run(
        r#"
        task.delay(0, function()
            workspace.Part.Transparency = 0.75
            print("set")
        end)
        task.delay(0, function() print("also due") end)
        "#,
    );
    w.steps(1);
    assert_eq!(
        w.lines(),
        [
            "set",
            "also due",
            "changed Transparency 0.75",
            "signal 0 0.75"
        ]
    );
    assert_eq!(w.lines().len(), 4);
    w.assert_no_errors();
}

#[test]
fn ancestry_deferred_is_deferred() {
    let w = World::with_behavior("AncestryDeferred");
    w.add("Part", "Part", w.service("Workspace"));
    w.run(LISTEN);
    assert_eq!(
        w.lines(),
        [
            "before",
            "after",
            "changed Transparency 0.5",
            "signal 0 0.5"
        ]
    );
}

/// As observed in Studio in a place that does not set the property, with a child, a
/// `BindableEvent` and an attribute.
#[test]
fn a_place_that_does_not_say_has_events_heard_at_once() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    model.create_service("Workspace").unwrap();
    let unset = World::on(model);
    for w in [unset, World::real_with("Default")] {
        w.run(
            r#"
            local folder = Instance.new("Folder", workspace)
            folder.ChildAdded:Connect(function(child) print("child", child.Name) end)
            Instance.new("Part", folder)
            print("after child")
            local event = Instance.new("BindableEvent")
            event.Event:Connect(function(word) print("event", word) end)
            event:Fire("hi")
            print("after event")
            folder:GetAttributeChangedSignal("A"):Connect(function() print("attribute") end)
            folder:SetAttribute("A", 1)
            print("after attribute")
            "#,
        );
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "child Part",
                "after child",
                "event hi",
                "after event",
                "attribute",
                "after attribute"
            ]
        );
    }
}

const LEAVING: &str = r#"
    local box = Instance.new("Folder", workspace)
    box.Name = "Box"
    local part = Instance.new("Part", box)
    local inner = Instance.new("Folder", part)
    inner.Name = "Inner"
    box.DescendantRemoving:Connect(function(i) print("removing", i:GetFullName()) end)
    box.ChildRemoved:Connect(function(i) print("removed", i:GetFullName()) end)
    part.Destroying:Connect(function()
        print("destroying", part:GetFullName(), #part:GetChildren())
        task.wait()
        print("later", part:GetFullName(), #part:GetChildren())
    end)
    inner.Destroying:Connect(function() print("inner", inner:GetFullName()) end)
"#;

/// Roblox's reference: `DescendantRemoving` "fires immediately before the parent changes",
/// and `Destroying`, where signals are immediate, "immediately before the Instance or one
/// of its ancestors is destroyed".
#[test]
fn what_leaves_is_heard_of_first_where_events_are_heard_at_once() {
    let w = World::real_with("Immediate");
    w.run(&format!("{LEAVING} part.Parent = workspace print('moved')"));
    assert_eq!(
        w.lines(),
        [
            "removing Workspace.Box.Part",
            "removing Workspace.Box.Part.Inner",
            "removed Workspace.Part",
            "moved"
        ]
    );
    for change in [
        "part:Destroy()",
        "box:ClearAllChildren()",
        "game:GetService('Debris'):AddItem(part, 0) task.wait()",
    ] {
        let w = World::real_with("Immediate");
        w.run(&format!("{LEAVING} {change} print('gone')"));
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "destroying Workspace.Box.Part 1",
                "inner Workspace.Box.Part.Inner",
                "removing Workspace.Box.Part",
                "removing Workspace.Box.Part.Inner",
                "removed Part",
                "gone",
                "later Part 0"
            ],
            "{change}"
        );
    }
    // Deferred, it has left by the time it is heard of.
    let w = World::real();
    w.run(&format!("{LEAVING} part:Destroy()"));
    w.steps(2);
    assert!(w.lines().contains(&"destroying Part 0".to_owned()));
}

#[test]
fn a_listener_may_destroy_what_it_hears_is_leaving() {
    let w = World::real_with("Immediate");
    w.run(
        r#"
        local box = Instance.new("Folder", workspace)
        local part = Instance.new("Part", box)
        box.DescendantRemoving:Connect(function(i) print("removing") i:Destroy() end)
        part.Destroying:Connect(function() print("destroying") part:Destroy() end)
        part:Destroy()
        print(part.Parent, #box:GetChildren())
        local other = Instance.new("Part", box)
        other.Parent = nil
        print(other.Parent, pcall(function() other.Parent = box end))
        "#,
    );
    let lines = w.lines();
    assert_eq!(lines[..4], ["destroying", "removing", "nil 0", "removing"]);
    assert!(lines[4].starts_with("nil false"), "{lines:?}");
    w.assert_no_errors();
}

/// A script hears that it is destroyed itself, though it was connected after the runtime.
#[test]
fn a_script_hears_that_it_is_destroyed_where_events_are_heard_at_once() {
    for (behavior, heard) in [("Immediate", &["gone Own"][..]), ("Deferred", &[])] {
        let w = World::real_with(behavior);
        let source = "script.Destroying:Connect(function()
            Instance.new('Folder', workspace)
            print('gone', script.Name)
        end)";
        w.add_script("Script", "Own", w.service("ServerScriptService"), source);
        w.runtime.start_scripts();
        w.run("game.ServerScriptService.Own:Destroy()");
        w.assert_no_errors();
        assert_eq!(w.lines(), heard, "{behavior}");
    }
}

#[test]
fn immediate_listeners_run_before_the_setter_returns() {
    let w = World::immediate();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(LISTEN);
    assert_eq!(
        w.lines(),
        [
            "before",
            "changed Transparency 0.5",
            "signal 0 0.5",
            "after"
        ]
    );
    w.steps(2);
    assert_eq!(w.lines().len(), 4);
    w.assert_no_errors();
}

#[test]
fn setting_an_equal_value_fires_nothing() {
    let w = World::immediate();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        part.Changed:Connect(function(property) print("changed", property) end)
        part.Transparency = 0
        part.Name = "Part"
        part.Parent = workspace
        print("done")
        "#,
    );
    assert_eq!(w.lines(), ["done"]);
}

#[test]
fn child_added_passes_the_instance() {
    for w in [World::new(), World::immediate()] {
        w.run(
            r#"
            local made
            workspace.ChildAdded:Connect(function(child)
                print("added", child.Name, child == made, typeof(child))
            end)
            workspace.DescendantAdded:Connect(function(child) print("descendant", child.Name) end)
            workspace.ChildRemoved:Connect(function(child) print("removed", child.Name) end)
            made = Instance.new("Folder")
            made.Name = "Made"
            made.Parent = workspace
            task.wait()
            made.Parent = nil
            "#,
        );
        w.steps(2);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "descendant Made",
                "added Made true Instance",
                "removed Made"
            ]
        );
    }
}

#[test]
fn once_fires_once() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local connection = part.Changed:Once(function(property) print("once", property) end)
            print(connection.Connected)
            part.Transparency = 0.1
            part.Transparency = 0.2
            task.wait()
            part.Transparency = 0.3
            task.wait()
            print(connection.Connected)
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(w.lines(), ["true", "once Transparency", "false"]);
    }
}

#[test]
fn disconnect_stops_delivery() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local connection = part.Changed:Connect(function() print("first") end)
            part.Changed:Connect(function() print("second") end)
            print(connection.Connected, typeof(connection))
            part.Transparency = 0.1
            task.wait()
            connection:Disconnect()
            connection:Disconnect()
            print(connection.Connected)
            part.Transparency = 0.2
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "true RBXScriptConnection",
                "first",
                "second",
                "false",
                "second"
            ]
        );
    }
}

#[test]
fn a_disconnect_before_the_resumption_point_drops_the_queued_call() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        local connection = part.Changed:Connect(function() print("never") end)
        part.Transparency = 0.1
        connection:Disconnect()
        "#,
    );
    w.steps(2);
    assert_eq!(w.lines(), Vec::<String>::new());
}

#[test]
fn a_listener_can_disconnect_itself_and_others() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local own, other
            own = part.Changed:Connect(function(property)
                print("own", property)
                own:Disconnect()
                other:Disconnect()
            end)
            other = part.Changed:Connect(function() print("other") end)
            part.Transparency = 0.1
            task.wait()
            part.Transparency = 0.2
            task.wait()
            print(own.Connected, other.Connected)
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        // The second listener was queued for the same event, but it was disconnected
        // before its turn came.
        assert_eq!(w.lines(), ["own Transparency", "false false"]);
    }
}

#[test]
fn wait_resumes_with_the_arguments() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            task.spawn(function()
                print("waiting")
                print("resumed", part.Changed:Wait())
                local child = part.ChildAdded:Wait()
                print("child", child.Name, child.Parent == part)
            end)
            print("setting")
            part.Transparency = 0.5
            task.wait()
            part.Transparency = 0.6
            Instance.new("Folder", part)
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "waiting",
                "setting",
                "resumed Transparency",
                "child Folder true"
            ]
        );
    }
}

#[test]
fn signals_are_values() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        print(typeof(part.Changed), part.Changed == part.Changed, part.Changed == part.ChildAdded)
        print(part.Changed == workspace.Changed)
        print(pcall(function() return part.Changed.Fire end))
        print(pcall(function() return part:GetPropertyChangedSignal("Nope") end))
        print(pcall(function() return part.Changed:Connect(5) end))
        print(pcall(function() return part.Heartbeat end))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "RBXScriptSignal true false",
            "false",
            "false test:5: Fire is not a valid member of RBXScriptSignal",
            "false test:6: Nope is not a valid property name.",
            "false test:7: invalid argument #2 to 'Connect' (function expected, got number)",
            "false test:8: Heartbeat is not a valid member of Part \"Workspace.Part\"",
        ]
    );
}

#[test]
fn destroy_fires_destroying_and_ends_connections() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local connection = part.Changed:Connect(function(property) print("changed", property) end)
            part.Destroying:Connect(function() print("destroying") end)
            part:Destroy()
            task.wait()
            print(connection.Connected, part.Parent)
            "#,
        );
        w.steps(2);
        w.assert_no_errors();
        assert_eq!(w.lines(), ["destroying", "changed Parent", "false nil"]);
    }
}

#[test]
fn a_listener_can_yield() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        workspace.Part.Changed:Connect(function(property)
            print("start", property)
            task.wait()
            print("end", property)
        end)
        workspace.Part.Transparency = 1
        workspace.Part.Anchored = true
        "#,
    );
    w.steps(2);
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "start Transparency",
            "start Anchored",
            "end Transparency",
            "end Anchored"
        ]
    );
}

const PING_PONG: &str = r#"
    local part = workspace.Part
    local count = 0
    part.Changed:Connect(function()
        count += 1
        part.Transparency = count
    end)
    part.Transparency = -1
    task.wait()
    print("survived", count)
"#;

#[test]
fn deferred_listeners_that_keep_firing_are_cut_off() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(PING_PONG);
    // The listener runs 80 times; the event it fires then is dropped.
    assert_eq!(
        w.errors(),
        ["Maximum event re-entrancy depth exceeded for Part.Changed when calling anonymous function on line 4 in test"]
    );
    w.steps(1);
    assert_eq!(w.of(OutputLevel::Print), ["survived 80"]);
    w.steps(5);
    assert_eq!(w.errors().len(), 1);
}

#[test]
fn immediate_listeners_that_keep_firing_are_cut_off() {
    let w = World::immediate();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(PING_PONG);
    w.steps(2);
    let errors = w.errors();
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .all(|e| e.starts_with("Maximum event re-entrancy depth exceeded for Part.Changed")),
        "{errors:?}"
    );
    let prints = w.of(OutputLevel::Print);
    // Each call is made inside the last, up to the depth Roblox documents.
    assert_eq!(prints, ["survived 10"]);
}

#[test]
fn a_named_listener_dropped_at_the_limit_is_named_in_the_error() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        local count = 0
        local function again()
            count += 1
            part.Transparency = count
        end
        part:GetPropertyChangedSignal("Transparency"):Connect(again)
        part.Transparency = -1
        "#,
    );
    assert_eq!(
        w.errors(),
        ["Maximum event re-entrancy depth exceeded for Part.TransparencyChanged when calling again in test"]
    );
}
