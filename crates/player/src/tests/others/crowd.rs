//! Many bodies that move all over a large place, and what a client is told of them.

use placewright_testkit::links::CountReceived;

use super::*;

/// How many bodies there are, one every `APART` studs from the player on.
const BODIES: usize = 60;
const APART: f32 = 25.0;

/// Bodies that swing to and fro and turn, moved by the server's physics, in a line that
/// leads away from Ada; and what she received since the counts were last cleared.
#[allow(clippy::type_complexity)]
fn crowd() -> (Game, Rc<RefCell<(u64, u64, u64)>>) {
    let mut game = Game::new(place());
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let kept = Rc::clone(&counts);
    game.join_with("Ada", |inner| {
        Box::new(CountReceived {
            inner,
            counts: kept,
        })
    });
    game.server.run_source(
        "crowd",
        &format!(
            r#"
            local bodies = {{}}
            for index = 1, {BODIES} do
                local part = Instance.new("Part")
                part.Name = "Body" .. index
                part.Size = Vector3.new(4, 2, 6)
                part.Position = Vector3.new(index * {APART}, 60, 0)
                part.CanCollide = false
                local at = Instance.new("Attachment")
                at.Parent = part
                local lift = Instance.new("VectorForce")
                lift.Attachment0, lift.RelativeTo = at, Enum.ActuatorRelativeTo.World
                lift.ApplyAtCenterOfMass = true
                lift.Force = Vector3.new(0, part.AssemblyMass * workspace.Gravity, 0)
                lift.Parent = part
                part.Parent = workspace
                part:SetNetworkOwner(nil)
                part.AssemblyAngularVelocity = Vector3.new(1, 2, 0.5)
                table.insert(bodies, part)
            end
            local steps = 0
            _G.swing = game:GetService("RunService").Stepped:Connect(function()
                steps += 1
                for index, part in bodies do
                    local angle = steps / 60 + index
                    part.AssemblyLinearVelocity =
                        Vector3.new(20 * math.cos(angle), 0, 20 * math.sin(angle))
                end
            end)
            "#
        ),
    );
    game.frames(120);
    *counts.borrow_mut() = (0, 0, 0);
    (game, counts)
}

fn body(model: &DataModel, index: usize) -> CFrame {
    let part = find(model, &format!("Workspace.Body{index}")).unwrap();
    model.read(part).cframe("CFrame").unwrap()
}

#[test]
fn what_is_far_away_costs_a_client_less() {
    let (mut game, counts) = crowd();
    game.frames(60);
    let (_, datagrams, reliable) = *counts.borrow();
    let bytes = datagrams + reliable;
    println!("{bytes} bytes a second for {BODIES} bodies");
    // Told of each turn, with nine numbers for a rotation, they cost 263,000.
    assert!(bytes < 80_000, "{bytes} bytes a second");
}

/// Each body is seen where it was a moment ago, near or far, and goes evenly.
#[test]
fn a_body_is_seen_to_move_evenly_however_far_it_is() {
    let (mut game, _) = crowd();
    for index in [1, 8, 20, 40, BODIES] {
        let mut was = Vec::new();
        let mut seen = Vec::new();
        for _ in 0..90 {
            game.frames(1);
            was.push(body(&game.server.runtime().model().borrow(), index));
            seen.push(body(&game.model(0), index));
        }
        let mut most = 0.0f32;
        let mut turned = 0.0f32;
        for (frame, seen) in seen.iter().enumerate().skip(20) {
            // The nearest of the places it had of late.
            let near = was[frame.saturating_sub(12)..=frame].iter();
            let off = |was: &CFrame| {
                let by = [0, 1, 2].map(|axis| was.position[axis] - seen.position[axis]);
                by.iter().map(|n| n * n).sum::<f32>().sqrt()
            };
            let best = near.min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
            most = most.max(off(best));
            for (a, b) in best
                .rotation
                .iter()
                .flatten()
                .zip(seen.rotation.iter().flatten())
            {
                turned = turned.max((a - b).abs());
            }
        }
        // 20 studs a second is a third of a stud a frame.
        let steps = seen
            .windows(2)
            .map(|pair| across(pair[0].position, pair[1].position));
        let (least, longest) = steps.fold((f32::MAX, 0.0f32), |(a, b), n| (a.min(n), b.max(n)));
        println!("body {index}: {most} off its way, {turned} turned, {least} to {longest} a frame");
        assert!(
            most < 0.05 && turned < 0.005,
            "body {index}: {most}, {turned}"
        );
        assert!(
            least > 0.32 && longest < 0.35,
            "body {index}: {least} to {longest}"
        );
    }
}

/// One that stops, or is put elsewhere, is told of at once and exactly, however far it is.
#[test]
fn a_body_far_away_that_stops_is_exactly_where_it_is() {
    let (mut game, _) = crowd();
    game.server.run_source(
        "stop",
        r#"
        _G.swing:Disconnect()
        for index = 1, 60 do
            local part = workspace["Body" .. index]
            part.AssemblyLinearVelocity = Vector3.zero
            part.AssemblyAngularVelocity = Vector3.zero
        end
        workspace.Body60.CFrame += Vector3.new(0, 100, 0)
        "#,
    );
    game.frames(3);
    let up = body(&game.model(0), BODIES).position[1];
    assert!(up > 155.0, "{up}");
    game.frames(40);
    for index in [1, 8, 20, 40, BODIES] {
        let is = body(&game.server.runtime().model().borrow(), index);
        assert_eq!(body(&game.model(0), index), is, "body {index}");
    }
}
