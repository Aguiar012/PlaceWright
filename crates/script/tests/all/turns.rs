//! A host's turns: script code stopped at the end of one goes on in the next, and no script
//! can tell.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_core::Signal;

use crate::support::World;

/// Work of some thousand turns of a loop, which gives a number.
const WORK: &str = r#"
    function shared.work(n)
        local sum = 0
        for i = 1, 6000 do
            sum = (sum + i * n) % 1009
        end
        return sum
    end
"#;

/// A world whose clock moves on one second every time the runtime reads it, so a turn is so
/// many looks at it long.
fn world(deferred: bool) -> World {
    world_and_clock(deferred).0
}

fn world_and_clock(deferred: bool) -> (World, Rc<Cell<f64>>) {
    let w = World::real_with(if deferred { "Deferred" } else { "Immediate" });
    let now = Rc::new(Cell::new(0.0));
    let clock = Rc::clone(&now);
    w.runtime.set_clock(move || {
        clock.set(clock.get() + 1.0);
        clock.get()
    });
    w.runtime.set_script_timeout(1e6);
    w.run(WORK);
    (w, now)
}

/// Begins turns of a length until nothing is left, and says how many that took.
fn catch_up(w: &World, turn: Option<f64>) -> usize {
    let Some(turn) = turn else {
        return 0;
    };
    let mut turns = 0;
    while !w.runtime.begin_turn(turn) {
        turns += 1;
        assert!(turns < 10_000, "it never ends");
    }
    turns
}

/// What a place prints in a few steps, in turns of a length or with none; and how many turns
/// were cut short.
fn played(turn: Option<f64>, deferred: bool, build: &dyn Fn(&World)) -> (Vec<String>, usize) {
    let w = world(deferred);
    build(&w);
    let mut cut = catch_up(&w, turn);
    w.runtime.start_scripts();
    for _ in 0..8 {
        cut += catch_up(&w, turn);
        w.steps(1);
    }
    cut += catch_up(&w, turn);
    w.assert_no_errors();
    (w.lines(), cut)
}

/// A place prints the same in turns of any length, some of which are cut short, as in none.
fn plays_the_same(build: &dyn Fn(&World)) {
    let plain = [false, true].map(|deferred| played(None, deferred, build).0);
    assert!(plain.iter().all(|lines| !lines.is_empty()));
    for turn in [1.0, 2.0, 3.0, 5.0, 8.0, 13.0, 40.0] {
        let mut cut = 0;
        for (deferred, plain) in [false, true].into_iter().zip(&plain) {
            let (lines, short) = played(Some(turn), deferred, build);
            assert_eq!(&lines, plain, "in turns of {turn}, deferred: {deferred}");
            cut += short;
        }
        assert!(cut > 0 || turn > 5.0, "no turn of {turn} was cut short");
    }
}

fn add(w: &World, class: &str, name: &str, source: &str) {
    let service = w.service("ServerScriptService");
    w.add_script(class, name, service, source);
}

#[test]
fn long_scripts_run_one_after_another() {
    plays_the_same(&|w| {
        for name in ["One", "Two", "Three"] {
            add(
                w,
                "Script",
                name,
                r#"
                shared.busy = script.Name
                for i = 1, 4 do
                    print(script.Name, i, shared.work(i), shared.busy)
                end
                local waited = task.wait()
                print(script.Name, "after", shared.work(9), waited)
                "#,
            );
        }
    });
}

#[test]
fn modules_are_required_as_if_they_never_stopped() {
    plays_the_same(&|w| {
        add(
            w,
            "ModuleScript",
            "Deep",
            "print('deep', shared.work(3)) return { value = shared.work(4) }",
        );
        add(
            w,
            "ModuleScript",
            "Middle",
            r#"
            print("middle", shared.work(1))
            local deep = require(script.Parent.Deep)
            print("middle has", deep.value, shared.work(2))
            return function(n) return deep.value + shared.work(n) end
            "#,
        );
        for name in ["First", "Second"] {
            add(
                w,
                "Script",
                name,
                r#"
                print(script.Name, "begins")
                local ok, middle = pcall(require, script.Parent.Middle)
                print(script.Name, ok, middle(5), middle(1) + middle(2))
                -- One nobody can wait for: it is loaded in one go.
                local inside = coroutine.wrap(function()
                    return require(script.Parent.Deep).value
                end)
                print(script.Name, inside(), shared.work(7))
                "#,
            );
        }
    });
}

#[test]
fn a_long_chain_of_modules_comes_to_its_end() {
    plays_the_same(&|w| {
        add(w, "ModuleScript", "M0", "return shared.work(1)");
        for n in 1..60 {
            let source = format!(
                "local under = require(script.Parent.M{}) return under + shared.work({n})",
                n - 1
            );
            add(w, "ModuleScript", &format!("M{n}"), &source);
        }
        let all = r#"
            print(require(script.Parent.M59))
            print(shared.work(2))
        "#;
        add(w, "Script", "All", all);
    });
}

#[test]
fn a_chain_of_modules_is_stopped_wherever_a_turn_ends() {
    let works = "return a + under + shared.work(a)";
    // Those that end one after another are followed by one that has much to do.
    let much = "local all = require(game.ServerScriptService.Last)
        for i = 1, 20 do all += shared.work(i) end
        print(all)";
    for (source, last, modules, turn) in [
        (
            "print(require(game.ServerScriptService.Last))",
            works,
            40,
            20.0,
        ),
        (
            "print(pcall(require, game.ServerScriptService.Last))",
            works,
            40,
            20.0,
        ),
        (much, "return a + under", 20, 60.0),
    ] {
        let (w, now) = world_and_clock(true);
        add(&w, "ModuleScript", "M0", "return shared.work(1)");
        for n in 1..modules {
            let under = n - 1;
            let source = format!(
                "local a = shared.work({n})
                local under = require(script.Parent.M{under})
                {last}"
            );
            let name = format!("M{n}");
            let name = if n + 1 == modules { "Last" } else { &name };
            add(&w, "ModuleScript", name, &source);
        }
        let mut longest: f64 = 0.0;
        let mut began = now.get();
        w.runtime.begin_turn(turn);
        w.run(source);
        while w.runtime.is_behind() {
            longest = longest.max(now.get() - began);
            began = now.get();
            w.runtime.begin_turn(turn);
        }
        w.assert_no_errors();
        assert_eq!(w.lines().len(), 1);
        assert!((turn..turn + 10.0).contains(&longest), "{longest}");
    }
}

#[test]
fn events_are_heard_in_the_same_order() {
    plays_the_same(&|w| {
        add(
            w,
            "Script",
            "Hearing",
            r#"
            local RunService = game:GetService("RunService")
            local part = Instance.new("Part", workspace)
            part:GetPropertyChangedSignal("Transparency"):Connect(function()
                print("changed to", part.Transparency, shared.work(1))
            end)
            local count = 0
            local steps
            steps = RunService.Heartbeat:Connect(function()
                count += 1
                print("beat", count, shared.work(count))
                part.Transparency = count / 8
                print("beat over", count, shared.work(count))
                if count == 4 then steps:Disconnect() end
            end)
            RunService.Stepped:Connect(function()
                if count < 4 then print("stepped", count, shared.work(5)) end
            end)
            task.defer(function() print("deferred", shared.work(6)) end)
            task.spawn(function() print("spawned", shared.work(7)) end)
            task.delay(0.02, function() print("delayed", shared.work(8), count) end)
            print("connected", shared.work(9))
            "#,
        );
        let other = r#"
            for i = 1, 3 do
                game:GetService("RunService").Heartbeat:Wait()
                print("other", i, shared.work(i))
            end
        "#;
        add(w, "Script", "Other", other);
    });
}

#[test]
fn what_runs_is_whole_again_wherever_it_was_stopped() {
    plays_the_same(&|w| {
        add(
            w,
            "Script",
            "Shapes",
            r#"
            local function many(n, ...)
                for i = 1, 1500 do n = (n * 7 + i) % 101 end
                if n % 2 == 0 then return n, ... end
                return n, n + 1, ...
            end
            local out = {}
            for i = 1, 6 do
                local t = { many(i, many(i + 1, many(i + 2))) }
                table.insert(out, table.concat(t, ","))
            end
            print(table.concat(out, " "))
            print(pcall(function()
                local n = many(4)
                error("on purpose " .. n .. " " .. shared.work(n), 0)
            end))
            local thing = setmetatable({}, { __index = function(_, k) return many(k) end })
            print(thing[3], thing[4], shared.work(1))
            local list = { 5, 3, 9, 1 }
            table.sort(list, function(a, b) return shared.work(a) < shared.work(b) end)
            print(table.concat(list, " "))
            local each = coroutine.wrap(function()
                for i = 1, 3 do coroutine.yield(i, shared.work(i)) end
            end)
            print(each()) print(each()) print(each())
            "#,
        );
    });
}

#[test]
fn one_script_may_end_another_that_waits_for_its_turn() {
    plays_the_same(&|w| {
        let ends = r#"
            print("ends", shared.work(1))
            script.Parent.Zed:Destroy()
            if script.Parent:FindFirstChild("Later") then script.Parent.Later.Enabled = false end
            print("ended", shared.work(2))
        "#;
        add(w, "Script", "Ends", ends);
        add(w, "Script", "Later", "print('later', shared.work(1))");
        add(w, "Script", "Zed", "print('zed', shared.work(1))");
    });
}

#[test]
fn a_listener_that_goes_while_an_event_waits_hears_no_more() {
    plays_the_same(&|w| {
        let source = r#"
            local part = Instance.new("Part", workspace)
            local own, other
            own = part.Changed:Connect(function(property)
                print("own", property, shared.work(1))
                own:Disconnect()
                other:Disconnect()
            end)
            other = part.Changed:Connect(function() print("other") end)
            part.Transparency = 0.1
            task.wait()
            part.Transparency = 0.2
            print(own.Connected, other.Connected)
        "#;
        add(w, "Script", "Hears", source);
    });
}

#[test]
fn a_script_that_destroys_itself_runs_on() {
    plays_the_same(&|w| {
        let source = r#"
            script:Destroy()
            print("on", shared.work(1), shared.work(2))
            task.wait()
            print("never")
        "#;
        add(w, "Script", "Ends", source);
    });
}

#[test]
fn a_loop_that_waits_hears_each_event_that_was_queued() {
    plays_the_same(&|w| {
        w.add("RemoteEvent", "Remote", w.service("Workspace"));
        let user = placewright_script::User {
            name: "Ada".to_owned(),
            display_name: "Ada".to_owned(),
            user_id: 1,
        };
        w.runtime.add_local_player(&user).unwrap();
        let source = r#"
            for i = 1, 5 do workspace.Remote:FireServer(i) end
            task.wait()
            task.spawn(function()
                while true do
                    local _, n = workspace.Remote.OnServerEvent:Wait()
                    print(n, shared.work(n))
                end
            end)
        "#;
        add(w, "Script", "Waits", source);
    });
}

#[test]
fn listeners_that_keep_firing_are_cut_off_over_turns_too() {
    let source = r#"
        local event = Instance.new("BindableEvent")
        local times = 0
        event.Event:Connect(function()
            times += 1
            shared.work(times)
            event:Fire()
        end)
        event:Fire()
        task.delay(0.02, function() print(times) end)
    "#;
    let count = |turn: Option<f64>| {
        let w = world(true);
        catch_up(&w, turn);
        w.run(source);
        for _ in 0..4 {
            catch_up(&w, turn);
            w.steps(1);
        }
        catch_up(&w, turn);
        let printed = w.of(placewright_script::OutputLevel::Print);
        assert_eq!(w.errors().len(), 1, "{:?}", w.errors());
        printed
    };
    assert_eq!(count(Some(4.0)), count(None));
}

#[test]
fn input_is_heard_while_it_is_as_it_says() {
    use placewright_script::InputEvent::{KeyDown, KeyUp};
    let heard = |turn: Option<f64>| {
        let w = world(true);
        catch_up(&w, turn);
        w.run(
            r#"
            local Input = game:GetService("UserInputService")
            local function hears(name)
                return function(input)
                    print(name, input.KeyCode.Name, shared.work(3),
                        Input:IsKeyDown(input.KeyCode))
                end
            end
            Input.InputBegan:Connect(hears("began"))
            Input.InputEnded:Connect(hears("ended"))
            "#,
        );
        let key = placewright_core::input::Key::W;
        for events in [&[KeyDown(key), KeyUp(key), KeyDown(key)][..], &[], &[], &[]] {
            catch_up(&w, turn);
            w.frame(events);
        }
        catch_up(&w, turn);
        w.assert_no_errors();
        w.lines()
    };
    assert_eq!(heard(Some(4.0)), heard(None));
    assert_eq!(heard(None).len(), 3);
}

#[test]
fn the_time_a_script_runs_is_counted_over_its_turns() {
    let w = world(false);
    w.runtime.set_script_timeout(50.0);
    w.runtime.begin_turn(5.0);
    w.runtime.run_source("stuck", "while true do end");
    let turns = catch_up(&w, Some(5.0));
    assert!((3..20).contains(&turns), "{turns}");
    let errors = w.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("Script timeout"), "{errors:?}");
    // The next has a time of its own.
    w.run("print('next', shared.work(1))");
    catch_up(&w, Some(5.0));
    assert_eq!(w.errors().len(), 1);
    assert_eq!(w.lines().len(), 2, "{:?}", w.lines());
}

#[test]
fn a_host_that_gives_no_turns_has_nothing_stopped() {
    let w = world(false);
    w.run("for i = 1, 20 do shared.work(i) end print('done')");
    assert!(!w.runtime.is_behind());
    assert_eq!(w.lines(), ["done"]);
}

#[test]
fn coroutines_are_stopped_with_those_that_resumed_them() {
    let build = |w: &World| {
        add(
            w,
            "Script",
            "Main",
            r#"
            local function inner(a, b)
                print("inner", a, b, shared.work(1))
                local c, d = coroutine.yield(shared.work(2), "two")
                print("inner again", c, d, shared.work(3), coroutine.isyieldable())
                return shared.work(4), nil, "end"
            end
            local function middle(...)
                local thread = coroutine.create(inner)
                print("middle", coroutine.resume(thread, ...))
                coroutine.yield("between", shared.work(5))
                print(coroutine.status(thread), coroutine.resume(thread, "c", nil))
                print(coroutine.status(thread), coroutine.resume(thread))
                local fine, problem = pcall(coroutine.wrap(function()
                    shared.work(6)
                    error({ told = shared.work(7) })
                end))
                print(fine, problem.told, shared.work(8))
                error("ended " .. shared.work(9))
            end
            local next = coroutine.wrap(middle)
            print(next("a", "b"))
            print(pcall(next))
            print(pcall(next))
            for value in coroutine.wrap(function()
                for i = 1, 3 do
                    coroutine.yield(shared.work(i))
                end
            end) do
                print("value", value, shared.work(value))
            end
            local ended = coroutine.create(function() return shared.work(10) end)
            coroutine.finally(ended, function(...) print("finally", shared.work(11), ...) end)
            print(coroutine.resume(ended))
            local waits = coroutine.create(function()
                task.wait()
                print("waited", shared.work(12))
            end)
            print(coroutine.resume(waits), coroutine.status(waits))
            task.spawn(function()
                print("spawned", coroutine.wrap(function() return shared.work(13) end)())
            end)
            print("last", shared.work(14))
            "#,
        );
    };
    plays_the_same(&build);
}

#[test]
fn work_in_a_coroutine_takes_many_turns() {
    let w = world(false);
    add(
        &w,
        "Script",
        "Main",
        r#"
        print(coroutine.wrap(function()
            return coroutine.wrap(function()
                local sum = 0
                for i = 1, 40 do
                    sum += shared.work(i)
                end
                return sum
            end)()
        end)())
        "#,
    );
    w.runtime.begin_turn(4.0);
    w.runtime.start_scripts();
    let turns = catch_up(&w, Some(4.0));
    assert!(turns > 20, "it was stopped {turns} times");
    w.assert_no_errors();
    assert_eq!(w.lines().len(), 1);
}

#[test]
fn who_spawns_a_thread_goes_on_once_that_is_done() {
    plays_the_same(&|w| {
        add(
            w,
            "ModuleScript",
            "Slow",
            "print('slow', shared.work(1), shared.work(2)) return shared.work(3)",
        );
        add(
            w,
            "Script",
            "Main",
            r#"
            local event = Instance.new("BindableEvent")
            for name = 1, 3 do
                event.Event:Connect(function(...)
                    print("heard", name, ..., shared.work(name))
                    local thread = task.spawn(function(...)
                        print("spawned", name, ..., shared.work(4))
                        local inner = coroutine.wrap(function()
                            task.spawn(function()
                                print("deepest", name, shared.work(5))
                                task.wait()
                                print("deepest waited", name, shared.work(6))
                            end)
                            return shared.work(7)
                        end)
                        print("inner", name, inner(), shared.work(8))
                    end, ...)
                    print("went on", name, coroutine.status(thread), shared.work(9))
                end)
            end
            event:Fire("first")
            event:Fire("second")
            print("fired", shared.work(10))

            local main = coroutine.running()
            task.spawn(function()
                print("required", require(script.Parent.Slow), shared.work(11))
                print("cannot", pcall(task.cancel, main))
            end)
            print("after", shared.work(12))
            local waits = task.spawn(function(...)
                print("one", ..., shared.work(13))
                print("two", coroutine.yield(), shared.work(14))
                error("ended " .. shared.work(15))
            end, "given")
            print(coroutine.status(waits), pcall(coroutine.resume, waits, "again"))
            print("last", shared.work(16))
            "#,
        );
    });
}

#[test]
fn work_in_a_spawned_thread_takes_many_turns() {
    let w = world(false);
    add(
        &w,
        "Script",
        "Main",
        r#"
        local sum = 0
        task.spawn(function()
            task.spawn(function()
                for i = 1, 40 do
                    sum += shared.work(i)
                end
            end)
        end)
        print(sum > 0)
        "#,
    );
    w.runtime.begin_turn(4.0);
    w.runtime.start_scripts();
    let turns = catch_up(&w, Some(4.0));
    assert!(turns > 20, "it was stopped {turns} times");
    w.assert_no_errors();
    assert_eq!(w.lines(), ["true"]);
}

/// A module that all of a chain waits for: each asker goes on inside the one before,
/// and the work that the last does is not done in one go for that.
#[test]
fn many_askers_that_waited_do_not_hold_the_turn() {
    let (w, now) = world_and_clock(true);
    add(&w, "ModuleScript", "M0", "task.wait() return 1");
    for n in 1..13 {
        let under = n - 1;
        let source = format!("return 1 + require(script.Parent.M{under})");
        add(&w, "ModuleScript", &format!("M{n}"), &source);
    }
    add(
        &w,
        "Script",
        "Main",
        r#"
        local sum = require(script.Parent.M12)
        for i = 1, 20 do
            shared.work(i)
        end
        print(sum)
        "#,
    );
    w.runtime.begin_turn(20.0);
    w.runtime.start_scripts();
    let mut longest: f64 = 0.0;
    for _ in 0..8 {
        w.runtime.begin_turn(20.0);
        let mut began = now.get();
        w.steps(1);
        while w.runtime.is_behind() {
            longest = longest.max(now.get() - began);
            began = now.get();
            w.runtime.begin_turn(20.0);
        }
    }
    w.assert_no_errors();
    assert_eq!(w.lines(), ["13"]);
    assert!((15.0..35.0).contains(&longest), "{longest}");
}

/// Runs a frame of 15 steps in a turn of 25 ms, where the engine takes 5 ms to simulate one
/// and a script `takes` so many seconds each time it is told of one. Returns what the script
/// and the simulation did, in order.
fn slow_frame(takes: f64) -> (World, String) {
    let w = World::real_with("Immediate");
    let now = Rc::new(Cell::new(0.0));
    let clock = Rc::clone(&now);
    w.runtime.set_clock(move || clock.get());
    let done = Rc::new(RefCell::new(String::new()));
    {
        let (now, done) = (Rc::clone(&now), Rc::clone(&done));
        w.runtime.set_simulation(move |_, _| {
            now.set(now.get() + 0.005);
            done.borrow_mut().push('s');
        });
    }
    // Something of the host's that takes time each time a script is told.
    w.run(
        r#"
        game:GetService("RunService").PreSimulation:Connect(function()
            workspace.Gravity += 1
        end)
        "#,
    );
    {
        let mut model = w.runtime.model().borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let done = Rc::clone(&done);
        model
            .connect(
                workspace,
                Signal::PropertyChanged("Gravity".into()),
                Rc::new(move |_| {
                    now.set(now.get() + takes);
                    done.borrow_mut().push('t');
                }),
            )
            .unwrap();
    }
    assert!(w.runtime.begin_turn(0.025));
    let mut step = w.runtime.open_step(0.25, 15);
    for _ in 0..15 {
        w.runtime.simulate(&mut step);
    }
    w.runtime.close_step(step);
    let done = done.borrow().clone();
    (w, done)
}

#[test]
fn a_slow_frame_tells_scripts_of_each_step_however_long_the_engine_takes() {
    let (w, done) = slow_frame(0.001);
    assert_eq!(done, "ts".repeat(15));
    assert!(!w.runtime.is_behind());
}

#[test]
fn a_slow_frame_lets_steps_go_that_scripts_have_no_time_for() {
    let (w, done) = slow_frame(0.020);
    // The turn has room for the first, and the second is too much.
    assert_eq!(done, "ts".repeat(2));
    assert!(!w.runtime.is_behind());
}
