//! What scripts are told of a frame that is owed several steps.

use crate::support::{playing, run};

/// Runs `frames` frames of `steps` steps each, over a part that falls. Returns what the
/// scripts saw, and how high the part is.
fn fallen(frames: u32, steps: u32) -> (Vec<String>, f32) {
    let world = playing();
    let source = r#"
        falls = part({ Name = "Falls", Position = Vector3.new(0, 500, 0), Parent = workspace })
        local told = game:GetService("RunService")
        for _, name in { "PreSimulation", "PostSimulation", "Heartbeat" } do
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
fn scripts_are_told_once_of_all_a_frame_simulates() {
    let (told, at_once) = fallen(1, 4);
    assert_eq!(
        told,
        [
            "waited true",
            "PreSimulation 4",
            "PostSimulation 4",
            "Heartbeat 4"
        ]
    );
    let (told, one_by_one) = fallen(4, 1);
    assert_eq!(told.len(), 1 + 3 * 4);
    // Physics is the same, in steps of the same length.
    assert!(
        (at_once - one_by_one).abs() < 1e-3,
        "{at_once} {one_by_one}"
    );
    assert!(at_once < 499.6);
}
