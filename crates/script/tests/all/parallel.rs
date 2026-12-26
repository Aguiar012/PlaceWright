//! Parallel Luau: actors, the parallel phase, what may be used in it, and messages.

use crate::support::{World, FAILS};
use placewright_core::InstanceId;
use placewright_script::OutputLevel;

/// Runs each source as a script under an actor of its own, named `A`, `B` and so on, and
/// gives what they printed in `steps` steps. Fails on any error.
#[track_caller]
fn in_actors(world: &World, sources: &[&str], steps: usize) -> Vec<String> {
    let scripts = world.service("ServerScriptService");
    for (source, name) in sources.iter().zip(["A", "B", "C"]) {
        let actor = world.add("Actor", name, scripts);
        world.add_script("Script", "Main", actor, source);
    }
    ran(world, steps)
}

#[track_caller]
fn ran(world: &World, steps: usize) -> Vec<String> {
    world.runtime.start_scripts();
    world.steps(steps);
    let output = world.output.borrow();
    let errors: Vec<_> = output
        .iter()
        .filter(|(level, _)| *level != OutputLevel::Print)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    output.iter().map(|(_, text)| text.clone()).collect()
}

fn actor(world: &World, name: &str) -> InstanceId {
    let scripts = world.service("ServerScriptService");
    world.add("Actor", name, scripts)
}

#[test]
fn each_actor_has_its_own_globals_and_modules() {
    let world = World::real();
    let storage = world.service("ReplicatedStorage");
    world.add_script(
        "ModuleScript",
        "Counter",
        storage,
        "local count = 0
        print('loaded')
        return function() count += 1 return count end",
    );
    let source = "
        local count = require(game.ReplicatedStorage.Counter)
        _G.seen = (_G.seen or 0) + 1
        shared.seen = (shared.seen or 0) + 1
        print(count(), _G.seen, shared.seen)";
    let (first, second) = (actor(&world, "First"), actor(&world, "Second"));
    let scripts = world.service("ServerScriptService");
    for parent in [first, first, second, scripts] {
        world.add_script("Script", "Main", parent, source);
    }
    let mut said = ran(&world, 1);
    said.sort();
    assert_eq!(
        said,
        ["1 1 1", "1 1 1", "1 1 1", "2 2 2", "loaded", "loaded", "loaded"]
    );
}

#[test]
fn a_script_is_of_its_closest_actor() {
    let world = World::real();
    let outer = actor(&world, "Outer");
    world.add_script("Script", "Out", outer, "_G.here = true print(_G.here)");
    let inner = world.add("Actor", "Inner", outer);
    world.add_script("Script", "In", inner, "print(_G.here, script:GetActor())");
    assert_eq!(ran(&world, 1), ["true", "nil Inner"]);
}

#[test]
fn an_actor_that_is_made_again_starts_afresh() {
    let world = World::real();
    let scripts = world.service("ServerScriptService");
    let of = world.add("Actor", "Again", scripts);
    world.add_script("Script", "Main", of, "print(_G.ran) _G.ran = true");
    world.add_script(
        "Script",
        "Maker",
        scripts,
        "local again = script.Parent.Again
        local copy = again:Clone()
        task.wait()
        again:Destroy()
        task.wait()
        copy.Parent = script.Parent",
    );
    assert_eq!(ran(&world, 4), ["nil", "nil"]);
}

#[test]
fn a_script_goes_into_the_parallel_phase_and_back() {
    let world = World::real();
    let source = "
        local part = Instance.new('Part')
        local function phase()
            return if pcall(function() part.Name = 'x' end) then 'serial' else 'parallel'
        end
        task.defer(function() print(script.Parent.Name, 'deferred', phase()) end)
        print(script.Parent.Name, 1, phase())
        task.synchronize()
        print(script.Parent.Name, 2, phase())
        task.desynchronize()
        print(script.Parent.Name, 3, phase())
        task.desynchronize()
        print(script.Parent.Name, 4, phase())
        task.synchronize()
        print(script.Parent.Name, 5, phase())";
    assert_eq!(
        in_actors(&world, &[source, source], 0),
        [
            "A 1 serial",
            "A 2 serial",
            "B 1 serial",
            "B 2 serial",
            "A deferred serial",
            "B deferred serial",
            "A 3 parallel",
            "A 4 parallel",
            "B 3 parallel",
            "B 4 parallel",
            "A 5 serial",
            "B 5 serial",
        ]
    );
}

#[test]
fn what_waits_resumes_in_the_phase_it_was_in() {
    let world = World::real();
    let source = "
        local part = Instance.new('Part')
        local heartbeat = game:GetService('RunService').Heartbeat
        local function phase(name)
            print(name, not pcall(function() part.Name = 'x' end))
        end
        task.desynchronize()
        task.spawn(phase, 'spawn')
        task.defer(phase, 'defer')
        task.delay(0, phase, 'delay')
        coroutine.wrap(function() task.wait() phase('wrapped') end)()
        local waited = task.wait()
        phase('wait')
        assert(waited > 0)
        assert(heartbeat:Wait() > 0)
        phase('signal')
        task.synchronize()
        task.wait()
        phase('serial')";
    let mut said = in_actors(&world, &[source], 4);
    assert_eq!(said.pop().as_deref(), Some("serial false"));
    assert_eq!(said.len(), 6);
    assert!(said.iter().all(|line| line.ends_with("true")), "{said:?}");
}

#[test]
fn only_a_script_of_an_actor_changes_phase() {
    let world = World::real();
    let storage = world.service("ReplicatedStorage");
    world.add_script(
        "ModuleScript",
        "Module",
        storage,
        "return function()
            task.desynchronize()
            task.synchronize()
            game:GetService('RunService').Heartbeat:ConnectParallel(function() end)
            return true
        end",
    );
    world.printed(FAILS);
    world.printed(
        "local words = 'should only be called from a script that is a descendant of an Actor'
        shared.fails('task.desynchronize() ' .. words, task.desynchronize)
        shared.fails('task.synchronize() ' .. words, task.synchronize)
        local heartbeat = game:GetService('RunService').Heartbeat
        shared.fails('descendant of an Actor', heartbeat.ConnectParallel, heartbeat, print)
        shared.fails(words, require(game.ReplicatedStorage.Module))",
    );
    let source = "print(require(game.ReplicatedStorage.Module)())";
    assert_eq!(in_actors(&world, &[source], 1), ["true"]);
}

#[test]
fn a_parallel_phase_uses_only_what_is_safe() {
    let world = World::real();
    let module = world.service("ReplicatedStorage");
    world.add_script("ModuleScript", "Module", module, "return 1");
    let source = "
        local function fails(words, f, ...)
            local ok, message = pcall(f, ...)
            assert(not ok, 'it should fail with: ' .. words)
            assert(string.find(message, words, 1, true), message)
        end
        local part = Instance.new('Part')
        part:SetAttribute('Level', 3)
        part.Parent = workspace
        local frame = Instance.new('Frame')
        local remote = Instance.new('BindableFunction')
        local touched = part.Touched
        task.desynchronize()

        assert(part.Size.X == 4 and part.Name == 'Part' and part.Parent == workspace)
        assert(part:GetAttribute('Level') == 3 and part:IsA('BasePart'))
        assert(workspace:FindFirstChild('Part') == part and part:GetPivot() == part.CFrame)
        assert(workspace:Raycast(Vector3.new(0, 50, 0), Vector3.new(0, 1, 0)) == nil)

        fails('Property BasePart.CFrame is not safe to write in parallel', function()
            part.CFrame = CFrame.new()
        end)
        fails('Property Instance.Parent is not safe to write in parallel', function()
            part.Parent = nil
        end)
        fails('Property Instance.Parent is not safe to write in parallel', function()
            Instance.new('Part', workspace)
        end)
        fails('Callback BindableFunction.OnInvoke is not safe to write', function()
            remote.OnInvoke = print
        end)
        fails('Property GuiBase2d.AbsoluteSize is not safe to read in parallel', function()
            return frame.AbsoluteSize
        end)
        fails('Event BasePart.Touched is not safe to access in parallel', function()
            return part.Touched
        end)
        fails('Function PVInstance.PivotTo is not safe to call', part.PivotTo, part, part.CFrame)
        fails('Function Instance.Destroy is not safe to call', part.Destroy, part)
        fails('Function Instance.WaitForChild is not safe', part.WaitForChild, part, 'x')
        fails('Function ServiceProvider.GetService is not safe', game.GetService, game, 'Teams')
        fails('require is not safe to call in parallel', require, game.ReplicatedStorage.Module)
        fails('is not a valid member of Part', function() return part.Nope end)
        fails('is not a valid member of Part', function() part.Nope = 1 end)
        assert(typeof(Instance.new('Part')) == 'Instance')
        touched:Connect(print):Disconnect()
        local ok, message = pcall(function() part.Name = 'x' end)
        assert(string.find(message, 'Main:%d+: Property'), message)
        task.synchronize()
        part.Name = 'Changed'
        part:Destroy()
        print('done')";
    assert_eq!(in_actors(&world, &[source], 2), ["done"]);
}

#[test]
fn an_error_in_a_parallel_phase_ends_that_thread_alone() {
    let world = World::real();
    let one = actor(&world, "One");
    world.add_script(
        "Script",
        "Bad",
        one,
        "task.desynchronize() workspace.Name = 'x'",
    );
    world.add_script(
        "Script",
        "Good",
        one,
        "task.desynchronize() print('fine') task.synchronize() workspace.Gravity = 5",
    );
    world.runtime.start_scripts();
    let output = world.output.borrow();
    let [(OutputLevel::Error, error), (OutputLevel::Print, fine)] = &output[..] else {
        panic!("{output:?}");
    };
    assert!(error.contains("Bad:1: Property Instance.Name is not safe to write"));
    assert_eq!(fine, "fine");
}

#[test]
fn a_parallel_connection_runs_after_the_serial_ones() {
    let source = "
        local event = Instance.new('BindableEvent')
        local part = Instance.new('Part')
        local gone
        local kept = event.Event:ConnectParallel(function(given)
            print('parallel', given.name, not pcall(function() part.Name = 'x' end))
            task.synchronize()
            part.Name = given.name
            print('then', part.Name)
        end)
        gone = event.Event:ConnectParallel(function() print('never') end)
        event.Event:Connect(function(given)
            print('serial', given.name)
            gone:Disconnect()
        end)
        event:Fire({ name = 'one' })
        assert(typeof(kept) == 'RBXScriptConnection' and kept.Connected)
        task.wait()
        kept:Disconnect()
        event:Fire({ name = 'two' })";
    for behavior in ["Deferred", "Immediate"] {
        let world = World::real_with(behavior);
        assert_eq!(
            in_actors(&world, &[source], 3),
            ["serial one", "parallel one true", "then one", "serial two"],
            "{behavior}"
        );
    }
}

#[test]
fn what_a_parallel_phase_fires_is_heard_in_serial() {
    let source = "
        local event = Instance.new('BindableEvent')
        local part = Instance.new('Part')
        event.Event:Connect(function() part.Name = 'heard' print(part.Name) end)
        task.desynchronize()
        event:Fire()
        print('fired', part.Name)";
    for behavior in ["Deferred", "Immediate"] {
        let world = World::real_with(behavior);
        let said = in_actors(&world, &[source], 1);
        assert_eq!(said, ["fired Part", "heard"], "{behavior}");
    }
}

#[test]
fn a_cancelled_or_stopped_thread_is_not_resumed() {
    let world = World::real();
    let source = "
        local thread = task.spawn(function() task.desynchronize() print('never') end)
        task.cancel(thread)
        task.desynchronize()
        local later = task.defer(print, 'never')
        task.cancel(later)
        task.synchronize()
        local event = Instance.new('BindableEvent')
        event.Event:ConnectParallel(function() print('never') end)
        event:Fire()
        task.spawn(function() task.desynchronize() print('never') end)
        print('done')
        script:Destroy()";
    assert_eq!(in_actors(&world, &[source], 2), ["done"]);
}

#[test]
fn a_thread_that_never_rests_does_not_hold_the_step() {
    let world = World::real();
    let source = "
        local turns = 0
        task.delay(0.01, function() print('went on', turns > 5) end)
        while turns < 100 do
            task.desynchronize()
            turns += 1
            task.synchronize()
        end
        print('ended')";
    assert_eq!(in_actors(&world, &[source], 10), ["went on true", "ended"]);
}

#[test]
fn messages_reach_what_is_bound_to_their_topic() {
    let world = World::real();
    let receiver = "
        local actor = script:GetActor()
        local part = Instance.new('Part')
        local function hear(name)
            return function(...)
                print(name, not pcall(function() part.Name = 'x' end), ...)
            end
        end
        actor:BindToMessageParallel('Greeting', hear('parallel'))
        local serial = actor:BindToMessage('Greeting', hear('serial'))
        actor:BindToMessage('Other', function(given, shared, f)
            given[1] = 'changed'
            shared.answer = 42
            print(#given, f, select('#', given, shared, f))
            serial:Disconnect()
            assert(not serial.Connected)
        end)";
    let sender = "
        local to = script.Parent.Parent.A
        local list, shared = { 'as it was' }, SharedTable.new()
        to:SendMessage('Greeting', 'hello', nil, 5)
        to:SendMessage('Nobody', 1)
        print('sent')
        to:SendMessage('Other', list, shared, print)
        task.wait()
        print(list[1], shared.answer)
        task.desynchronize()
        to:SendMessage('Greeting', 'again')
        print('sent too')";
    assert_eq!(
        in_actors(&world, &[receiver, sender], 3),
        [
            "sent",
            "serial false hello nil 5",
            "1 nil 3",
            "parallel true hello nil 5",
            "as it was 42",
            "sent too",
            "parallel true again",
        ]
    );
}

#[test]
fn only_what_is_within_an_actor_binds_to_its_messages() {
    let world = World::real();
    let outer = actor(&world, "Outer");
    let inner = world.add("Actor", "Inner", outer);
    actor(&world, "Other");
    world.add_script(
        "Script",
        "Main",
        inner,
        "local outer = script.Parent.Parent
        outer:BindToMessage('x', function() print('outer') end)
        local other = outer.Parent.Other
        print(pcall(other.BindToMessage, other, 'x', print))
        print((pcall(outer.BindToMessage, outer, 'x', 5)))
        outer:SendMessage('x')",
    );
    let said = ran(&world, 1);
    assert_eq!(
        said,
        [
            "false The script must be a descendant of the Actor to bind to its messages",
            "false",
            "outer",
        ]
    );
}

/// The pattern of the public guide: a script that clones itself into the actors it makes
/// and then sends them work.
#[test]
fn workers_that_were_just_made_hear_their_first_messages() {
    let world = World::real();
    let scripts = world.service("ServerScriptService");
    world.add_script(
        "Script",
        "Generator",
        scripts,
        "local actor = script:GetActor()
        if actor == nil then
            local workers = {}
            for i = 1, 4 do
                local actor = Instance.new('Actor')
                script:Clone().Parent = actor
                table.insert(workers, actor)
            end
            for _, actor in workers do
                actor.Parent = script
            end
            task.defer(function()
                for i, worker in workers do
                    worker:SendMessage('Work', i)
                end
            end)
            return
        end
        actor:BindToMessageParallel('Work', function(i)
            local result = i * i
            task.synchronize()
            Instance.new('Folder', workspace).Name = 'Result' .. result
            print(result)
        end)",
    );
    assert_eq!(ran(&world, 2), ["1", "4", "9", "16"]);
}

#[test]
fn a_bindable_function_answers_another_actor() {
    let answers = "
        _G.mine = 'of A'
        game.ReplicatedStorage.Ask.OnInvoke = function(question, f)
            task.desynchronize()
            local ok = pcall(function() script.Name = 'x' end)
            task.synchronize()
            if question == 'fail' then error('no answer') end
            return _G.mine, ok, f, { question }, print
        end";
    let asks = "
        local ask = game.ReplicatedStorage.Ask
        local mine, ok, f, list, g = ask:Invoke('why', print)
        print(mine, ok, f, list[1], g)
        local fine, message = pcall(ask.Invoke, ask, 'fail')
        print(fine, string.find(message, 'no answer') ~= nil)";
    // Whichever comes first.
    for sources in [[answers, asks], [asks, answers]] {
        let world = World::real();
        let storage = world.service("ReplicatedStorage");
        world.add("BindableFunction", "Ask", storage);
        assert_eq!(
            in_actors(&world, &sources, 5),
            ["of A false nil why nil", "false true"]
        );
    }
}

#[test]
fn run_service_calls_what_is_parallel_within_its_moment() {
    let world = World::real();
    let source = "
        local RunService = game:GetService('RunService')
        local part = Instance.new('Part')
        local steps = 0
        local function phase()
            return if pcall(function() part.Name = 'x' end) then 'serial' else 'parallel'
        end
        local bound
        bound = RunService:BindToSimulationParallel(function(dt)
            steps += 1
            print('second', phase(), dt > 0)
            task.synchronize()
            print('synchronized', phase())
            task.desynchronize()
            print('back', phase())
            task.synchronize()
            bound:Disconnect()
        end, nil, 20)
        local first
        first = RunService:BindToSimulationParallel(function()
            print('first', phase())
            task.synchronize()
            first:Disconnect()
        end, nil, 10)
        local serial
        serial = RunService:BindToSimulation(function()
            print('serial', phase())
            serial:Disconnect()
        end, nil, 30)
        RunService.PostSimulation:Once(function() print('after') end)";
    assert_eq!(
        in_actors(&world, &[source], 2),
        [
            "serial serial",
            "first parallel",
            "second parallel true",
            "synchronized serial",
            "back parallel",
            "after",
        ]
    );
}
