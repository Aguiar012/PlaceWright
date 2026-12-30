//! What scripts are told of a frame that is owed several steps.

use placewright_core::Value;

use crate::support::{playing, run};

/// Runs `frames` frames of `steps` steps each, over a part that falls. Returns what the
/// scripts saw, and how high the part is.
fn fallen(frames: u32, steps: u32) -> (Vec<String>, f32) {
    let world = playing();
    let source = r#"
        falls = part({ Name = "Falls", Position = Vector3.new(0, 500, 0), Parent = workspace })
        local told = game:GetService("RunService")
        for _, name in { "PreAnimation", "PreSimulation", "PostSimulation", "Heartbeat" } do
            told[name]:Connect(function(dt)
                print(name, math.round(dt * 60))
            end)
        end
        task.delay(1 / 60, function()
            print("waited", workspace.Falls.Position.Y == 500)
        end)
    "#;
    run(&world, source, 0);
    let (count, time) = (world.runtime.step_count(), world.runtime.time());
    for _ in 0..frames {
        let mut step = placewright_simulation::open(&world.runtime, steps);
        for _ in 0..steps {
            world.runtime.simulate(&mut step);
        }
        placewright_simulation::close(&world.runtime, step, &|_| true);
    }
    assert_eq!(
        world.runtime.step_count() - count,
        u64::from(frames * steps)
    );
    assert!((world.runtime.time() - time - f64::from(frames * steps) / 60.0).abs() < 1e-9);
    let model = world.runtime.model().borrow();
    let falls = model
        .instances_of("Part")
        .find(|id| model.name(*id).is_ok_and(|name| &*name == "Falls"))
        .unwrap();
    let height = model.read(falls).cframe("CFrame").unwrap().position[1];
    drop(model);
    (world.printed(), height)
}

#[test]
fn a_frame_beats_once_and_tells_of_each_step_it_simulates() {
    let (told, at_once) = fallen(1, 3);
    assert_eq!(
        told,
        [
            "waited true",
            "PreAnimation 3",
            "PreSimulation 1",
            "PostSimulation 1",
            "PreSimulation 1",
            "PostSimulation 1",
            "PreSimulation 1",
            "PostSimulation 1",
            "Heartbeat 3"
        ]
    );
    let (told, one_by_one) = fallen(3, 1);
    assert_eq!(told.len(), 1 + 4 * 3);
    // Physics is the same, in steps of the same length.
    assert!(
        (at_once - one_by_one).abs() < 1e-3,
        "{at_once} {one_by_one}"
    );
    assert!(at_once < 499.8);
}

/// A part a little above the end of a stiff spring that a script works out, in frames of `steps` steps.
/// Returns how far it ever was from where it rests.
fn sprung(immediate: bool, event: &str, steps: u32) -> f32 {
    let world = playing();
    {
        let mut model = world.runtime.model().borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let behavior = Value::enum_item("SignalBehavior", if immediate { 1 } else { 2 });
        model.set(workspace, "SignalBehavior", behavior).unwrap();
    }
    let source = format!(
        r#"
        held = part({{ Name = "Held", Position = Vector3.new(0, 50.3, 0), Parent = workspace }})
        local at = Instance.new("Attachment", held)
        local force = Instance.new("VectorForce")
        force.Attachment0 = at
        force.RelativeTo = Enum.ActuatorRelativeTo.World
        force.Parent = held
        local function push()
            local away = 50 - held.Position.Y
            local pull = workspace.Gravity + away * 600 - held.AssemblyLinearVelocity.Y * 30
            force.Force = Vector3.new(0, pull * held.AssemblyMass, 0)
        end
        push()
        {event}
        "#
    );
    run(&world, &source, 0);
    let mut furthest: f32 = 0.0;
    for _ in 0..240 / steps {
        let mut step = placewright_simulation::open(&world.runtime, steps);
        for _ in 0..steps {
            world.runtime.simulate(&mut step);
        }
        placewright_simulation::close(&world.runtime, step, &|_| true);
        let model = world.runtime.model().borrow();
        let held = model
            .instances_of("Part")
            .find(|id| model.name(*id).is_ok_and(|name| &*name == "Held"))
            .unwrap();
        let height = model.read(held).cframe("CFrame").unwrap().position[1];
        furthest = furthest.max((height - 50.0).abs());
    }
    furthest
}

#[test]
fn a_spring_a_script_works_out_holds_at_any_frame_rate() {
    for event in [
        "game:GetService('RunService').Stepped:Connect(push)",
        "game:GetService('RunService').PreSimulation:Connect(push)",
        "game:GetService('RunService'):BindToSimulation(push)",
    ] {
        for immediate in [true, false] {
            for steps in [1, 4, 8, 15] {
                let furthest = sprung(immediate, event, steps);
                assert!(
                    furthest < 0.5,
                    "{event}, immediate {immediate}, {steps} steps a frame: {furthest}"
                );
            }
        }
    }
}
