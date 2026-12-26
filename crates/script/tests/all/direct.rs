//! What scripts do most goes by functions of its own, which leave what is not plain to
//! others: both must give the same.

use placewright_core::Value;

use crate::support::World;

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    World::real().prints(source, expected);
}

#[test]
fn a_name_reads_the_same_first_and_later() {
    prints(
        "local part = Instance.new('Part', workspace)
        for _ = 1, 3 do
            print(part.Name, part.ClassName, part.Parent, part.Size, part.Material, part.Anchored)
        end
        print(part.IsA == part.IsA, part.IsA == workspace.IsA, rawequal(part.Parent, workspace))",
        &[
            "Part Part Workspace 4, 1.2, 2 Enum.Material.Plastic false",
            "Part Part Workspace 4, 1.2, 2 Enum.Material.Plastic false",
            "Part Part Workspace 4, 1.2, 2 Enum.Material.Plastic false",
            "true true true",
        ],
    );
}

#[test]
fn a_child_is_found_by_name_only_where_it_is() {
    prints(
        "local one, other = Instance.new('Folder', workspace), Instance.new('Folder', workspace)
        local child = Instance.new('Part', one) child.Name = 'Thing'
        local function thing(of) return of.Thing end
        print(thing(one) == child, pcall(thing, other))
        child.Parent = other
        print(thing(other) == child, pcall(thing, one))
        child.Name = 'Size' print(other.Size == child, one:FindFirstChild('Size'))
        child:Destroy() print(pcall(function() return other.Size end))",
        &[
            "true false test:3: Thing is not a valid member of Folder \"Workspace.Folder\"",
            "true false test:3: Thing is not a valid member of Folder \"Workspace.Folder\"",
            "true nil",
            "false test:8: Size is not a valid member of Folder \"Workspace.Folder\"",
        ],
    );
}

#[test]
fn a_call_that_is_not_plain_goes_the_other_way() {
    World::real().refuses(&[
        (
            "workspace.IsA(1, 'Part')",
            "Expected ':' not '.' calling member function IsA",
        ),
        ("workspace:IsA()", "Argument 1 missing or nil"),
        ("workspace:FindFirstChild()", "Argument 1 missing or nil"),
        ("CFrame.new(1, 2, 3, 4)", "Invalid number of arguments: 4"),
        (
            "Color3.new({})",
            "invalid argument #1 to 'new' (number expected, got table)",
        ),
    ]);
    prints(
        "local folder = Instance.new('Folder', workspace)
        local deep = Instance.new('Part', Instance.new('Model', folder)) deep.Name = '7'
        print(folder:FindFirstChild('7'), folder:FindFirstChild('7', true), deep.Parent:FindFirstChild(7))
        print(folder:FindFirstChildWhichIsA('BasePart'), folder:FindFirstChildWhichIsA('BasePart', true))
        print(folder:FindFirstChildWhichIsA('PVInstance'), deep:IsDescendantOf(folder), deep:IsDescendantOf(nil))
        print(CFrame.new(nil, 2), CFrame.new():ToWorldSpace(CFrame.new(1, 0, 0), CFrame.new(0, 1, 0)))",
        &[
            "nil 7 7",
            "nil 7",
            "Model true false",
            "0, 2, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1",
        ],
    );
}

#[test]
fn a_property_set_the_quick_way_is_set_and_told_of_as_any_other() {
    prints(
        "local part = Instance.new('Part', workspace)
        local label = Instance.new('TextLabel')
        part.Changed:Connect(function(name) print(name, part[name]) end)
        label:GetPropertyChangedSignal('Position'):Connect(function() print('moved', label.Position) end)
        part.Transparency = 0.25 part.Transparency = 0.25
        part.Size = Vector3.new(1, 2, 3)
        part.Color = Color3.new(1, 0, 0)
        label.Position = UDim2.fromOffset(1, 0)
        label.TextTransparency = '0.5'
        label.Visible = false
        label.Visible = 0
        print('set', part.Transparency, part.BrickColor, label.Visible, label.TextTransparency)",
        &[
            "set 0.25 Really red true 0.5",
            "Transparency 0.25",
            "Size 1, 2, 3",
            "Color 1, 0, 0",
            "BrickColor Really red",
            "moved {0, 1}, {0, 0}",
        ],
    );
    World::real().refuses(&[
        (
            "(function() Instance.new('Part').Size = 3 end)()",
            "Unable to assign property Size. Vector3 expected, got number",
        ),
        (
            "(function() Instance.new('Decal').Color3 = Vector3.one end)()",
            "Unable to assign property Color3. Color3 expected, got Vector3",
        ),
        (
            "(function() Instance.new('Frame').Transparancy = 1 end)()",
            "Transparancy is not a valid member of Frame \"Frame\"",
        ),
    ]);
}

#[test]
fn a_property_set_the_quick_way_is_told_of_at_once_where_events_are() {
    let world = World::with_behavior("Immediate");
    world.prints(
        "local part = Instance.new('Part', workspace)
        part.Transparency = 0.25
        part.Changed:Connect(function(name) print(name) end)
        part.Transparency = 0.5
        print('after')",
        &["Transparency", "after"],
    );
}

#[test]
fn an_enum_gives_the_same_item_first_and_later() {
    prints(
        "for _ = 1, 2 do
            local kind = Enum.Material
            print(kind.Grass, kind.Grass == Enum.Material.Grass, kind.Grass.Value, #kind:GetEnumItems() > 9)
            print(pcall(function() return kind.Nothing end))
            print(pcall(function() return Enum.Nothing end))
        end",
        &[
            "Enum.Material.Grass true 1280 true",
            "false test:4: Nothing is not a valid member of \"Enum.Material\"",
            "false test:5: Nothing is not a valid member of \"Enum\"",
            "Enum.Material.Grass true 1280 true",
            "false test:4: Nothing is not a valid member of \"Enum.Material\"",
            "false test:5: Nothing is not a valid member of \"Enum\"",
        ],
    );
}

#[test]
fn the_older_small_types_give_their_fields_the_same_first_and_later() {
    prints(
        "local cell, ray = Vector3int16.new(1, -2, 3), Ray.new(Vector3.one, Vector3.new(0, 0, 2))
        for _ = 1, 2 do
            print(cell.X, cell.y, cell.Z, ray.Origin, ray.Direction, ray.Unit.Direction, ray:Distance(Vector3.one))
            print(pcall(function() return cell.W end))
            print(pcall(function() return ray.W end))
        end",
        &[
            "1 -2 3 1, 1, 1 0, 0, 2 0, 0, 1 0",
            "false test:4: W is not a valid member of Vector3int16",
            "false test:5: W is not a valid member of Ray",
            "1 -2 3 1, 1, 1 0, 0, 2 0, 0, 1 0",
            "false test:4: W is not a valid member of Vector3int16",
            "false test:5: W is not a valid member of Ray",
        ],
    );
}

#[test]
fn older_names_of_fields_and_methods_still_read() {
    prints(
        "local frame, v = CFrame.new(1, 2, 3), Vector3.new(3, 4, 0)
        for _ = 1, 2 do
            print(frame.p, frame.x, frame:inverse().p, v.magnitude, v.unit, v:Dot(v), v:dot(v))
        end",
        &[
            "1, 2, 3 1 -1, -2, -3 5 0.6, 0.8, 0 25 25",
            "1, 2, 3 1 -1, -2, -3 5 0.6, 0.8, 0 25 25",
        ],
    );
}

#[test]
fn an_attribute_reads_as_it_was_set() {
    prints(
        "local part = Instance.new('Part')
        part:SetAttribute('Level', 3) part:SetAttribute('At', CFrame.new(1, 2, 3))
        print(part:GetAttribute('Level'), part:GetAttribute('At').Position, part:GetAttribute('None'))
        print(select('#', part:GetAttribute('None')), select('#', part:FindFirstChild('None')))",
        &["3 1, 2, 3 nil", "1 1"],
    );
}

#[test]
fn a_proxy_is_no_instance_and_no_value() {
    prints(
        "local plain, own = newproxy(), newproxy(true)
        getmetatable(own).__index = function(_, key) return key .. '!' end
        print(type(plain), typeof(plain), getmetatable(plain), own.hello, typeof(own))
        print(pcall(function() workspace.CurrentCamera = plain end))
        print(pcall(newproxy, 1))",
        &[
            "userdata userdata nil hello! userdata",
            "false test:4: Unable to assign property CurrentCamera. Instance expected, got userdata",
            "false invalid argument #1 to 'newproxy' (nil or boolean expected, got number)",
        ],
    );
}

#[test]
fn an_instance_that_is_let_go_is_not_taken_for_the_next() {
    let world = World::real();
    world.run("_G.old = Instance.new('Part', workspace) _G.old.Name = 'Old'");
    let workspace = world.service("Workspace");
    let old = world.model.borrow().find_first_child(workspace, "Old");
    let old = old.unwrap().unwrap();
    let mut model = world.model.borrow_mut();
    model.destroy(old).unwrap();
    model.release(old).unwrap();
    let new = model.create("Part").unwrap();
    model.set(new, "Name", Value::string("New")).unwrap();
    model.set_parent(new, Some(workspace)).unwrap();
    drop(model);
    world.prints(
        "print(_G.old == workspace.New, workspace.New.Name, pcall(function() return _G.old.Name end))",
        &["false New false test:1: The instance no longer exists"],
    );
}
