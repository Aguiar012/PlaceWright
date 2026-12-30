//! What a step does for the world a `ViewportFrame` shows.

use crate::support::{playing, run};

const FRAME: &str = r#"
local screen = Instance.new("ScreenGui")
local frame = Instance.new("ViewportFrame")
frame.Name = "View"
frame.Parent = screen
screen.Parent = game:GetService("StarterGui")
local function rig(parent)
    local model = Instance.new("Model")
    local root = part({ Name = "Root", Anchored = true, Position = Vector3.new(0, 50, 0), Parent = model })
    local arm = part({ Name = "Arm", Parent = model })
    model.PrimaryPart = root
    local joint = Instance.new("Motor6D")
    joint.Part0, joint.Part1 = root, arm
    joint.C0 = CFrame.new(0, 4, 0)
    joint.Parent = root
    model.Parent = parent
    return model, arm
end
"#;

#[test]
fn an_animation_plays_on_a_rig_in_a_world_model() {
    let world = playing();
    let source = r#"
        local world = Instance.new("WorldModel")
        world.Parent = frame
        local model, arm = rig(world)
        local _, loose = rig(frame)
        local controller = Instance.new("AnimationController")
        controller.Parent = model
        local animator = Instance.new("Animator")
        animator.Parent = controller

        local sequence = Instance.new("KeyframeSequence")
        sequence.Loop = true
        for _, at in { 0, 1 } do
            local keyframe = Instance.new("Keyframe")
            keyframe.Time = at
            local base, moved = Instance.new("Pose"), Instance.new("Pose")
            base.Name, moved.Name = "Root", "Arm"
            moved.CFrame = CFrame.new(0, 0, 3)
            moved.Parent = base
            base.Parent = keyframe
            keyframe.Parent = sequence
        end
        local animation = Instance.new("Animation")
        animation.AnimationId =
            game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(sequence)
        local track = animator:LoadAnimation(animation)
        track:Play(0)
        task.wait(0.5)
        near("the arm", arm.Position, Vector3.new(0, 54, 3), 0.01)
        -- Nothing falls there, and joints hold only in a WorldModel.
        near("the root", model.PrimaryPart.Position, Vector3.new(0, 50, 0), 0.001)
        near("one in none", loose.Position, Vector3.zero, 0.001)
        print("done")
    "#;
    run(&world, &format!("{FRAME}{source}"), 60);
    assert_eq!(world.printed(), ["done"]);
}

/// The drag that turns a character in a creator while its idle plays.
#[test]
fn a_rig_that_moves_stays_whole_however_often_it_is_turned() {
    let world = playing();
    let source = r#"
        local world = Instance.new("WorldModel")
        world.Parent = frame
        local model, arm = rig(world)
        local root = model.PrimaryPart
        local joint = root:FindFirstChildOfClass("Motor6D")
        for turn = 1, 400 do
            joint.Transform = CFrame.Angles(0, 0, math.sin(turn))
            model:PivotTo(CFrame.Angles(0, math.rad(turn * 0.7), 0))
            if turn % 4 == 0 then task.wait() end
        end
        joint.Transform = CFrame.identity
        model:PivotTo(CFrame.Angles(0, 0.3, 0))
        task.wait()
        near("the root's side", root.CFrame.RightVector, CFrame.Angles(0, 0.3, 0).RightVector, 1e-4)
        near("the root's top", root.CFrame.UpVector, Vector3.yAxis, 1e-4)
        near("the arm", arm.Position, Vector3.new(0, 4, 0), 1e-3)
        near("the arm's top", arm.CFrame.UpVector, Vector3.yAxis, 1e-4)
        print("done")
    "#;
    run(&world, &format!("{FRAME}{source}"), 120);
    assert_eq!(world.printed(), ["done"]);
}

#[test]
fn what_is_welded_to_a_limb_goes_with_it_in_a_world_model() {
    let world = playing();
    let source = r#"
        local world = Instance.new("WorldModel")
        world.Parent = frame
        local model, arm = rig(world)
        arm.Position = Vector3.new(0, 54, 0)
        local function eye(name, at)
            return part({ Name = name, Position = at, Parent = model })
        end
        -- The limb is the first part of one and the second of another.
        local left, right = eye("Left", Vector3.new(-1, 54, 1)), eye("Right", Vector3.new(1, 54, 1))
        local one, two = Instance.new("WeldConstraint"), Instance.new("WeldConstraint")
        one.Part0, one.Part1, one.Parent = arm, left, left
        two.Part0, two.Part1, two.Parent = right, arm, right
        local lid = eye("Lid", Vector3.zero)
        local weld = Instance.new("Weld")
        weld.Part0, weld.Part1, weld.C0, weld.Parent = left, lid, CFrame.new(0, 1, 0), lid
        local hat = eye("Hat", Vector3.zero)
        local seats = { Instance.new("Attachment", arm), Instance.new("Attachment", hat) }
        seats[1].Position = Vector3.new(0, 2, 0)
        local rigid = Instance.new("RigidConstraint")
        rigid.Attachment0, rigid.Attachment1, rigid.Parent = seats[1], seats[2], hat
        local fixed = part({ Name = "Fixed", Anchored = true, Position = Vector3.new(9, 9, 9), Parent = model })
        local three = Instance.new("WeldConstraint")
        three.Part0, three.Part1, three.Parent = arm, fixed, fixed
        task.wait()
        local joint = model.PrimaryPart:FindFirstChildOfClass("Motor6D")
        joint.Transform = CFrame.new(0, 0, 3)
        task.wait()
        near("the left", left.Position, Vector3.new(-1, 54, 4), 1e-3)
        near("the right", right.Position, Vector3.new(1, 54, 4), 1e-3)
        near("the lid", lid.Position, Vector3.new(-1, 55, 4), 1e-3)
        near("the hat", hat.Position, Vector3.new(0, 56, 3), 1e-3)
        near("the fixed one", fixed.Position, Vector3.new(9, 9, 9), 1e-3)
        -- One moved by its Position alone is held where it was put.
        right.Position = Vector3.new(2, 54, 4)
        joint.Transform = CFrame.identity
        task.wait()
        near("the right again", right.Position, Vector3.new(2, 54, 1), 1e-3)
        local seen = right.Position
        joint.Transform = CFrame.new(0, 1, 0)
        task.wait()
        near("the right after", right.Position, seen + Vector3.yAxis, 1e-3)
        print("done")
    "#;
    run(&world, &format!("{FRAME}{source}"), 120);
    assert_eq!(world.printed(), ["done"]);
}

#[test]
fn a_viewport_keeps_where_its_camera_is_for_the_other_side() {
    let world = playing();
    run(
        &world,
        &format!(
            "{FRAME}
            local camera = Instance.new('Camera')
            camera.CFrame = CFrame.new(1, 2, 3)
            camera.FieldOfView = 30
            frame.CurrentCamera = camera"
        ),
        0,
    );
    placewright_simulation::step(&world.runtime, &|_| true);
    let model = world.runtime.model().borrow();
    let frame = model.instances_of("ViewportFrame").next().unwrap();
    let kept = model.read(frame);
    assert_eq!(
        kept.cframe("CameraCFrame").unwrap().position,
        [1.0, 2.0, 3.0]
    );
    let angle = kept.number("CameraFieldOfView", 0.0).to_degrees();
    assert!((angle - 30.0).abs() < 1e-3);
}
