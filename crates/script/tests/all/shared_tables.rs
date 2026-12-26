//! `SharedTable` and `SharedTableRegistry`.

use crate::support::{World, FAILS};

#[track_caller]
fn check(source: &str) {
    let world = World::real();
    world.printed(FAILS);
    world.printed(source);
}

#[test]
fn a_shared_table_is_made_from_a_table() {
    check(
        r#"
        assert(SharedTable.size(SharedTable.new()) == 0)
        local st = SharedTable.new({ x = 1, z = { "a", "b" }, [0] = true })
        assert(typeof(st) == "SharedTable" and type(st) == "userdata")
        assert(st.x == 1 and st["x"] == 1 and st[0] == true and st.nothing == nil)
        assert(typeof(st.z) == "SharedTable" and st.z[1] == "a" and st.z[2] == "b")
        assert(SharedTable.size(st) == 3 and SharedTable.size(st.z) == 2)
        shared.fails("table expected", SharedTable.new, 5)
        local cycle = {}
        cycle.own = cycle
        shared.fails("holds itself", SharedTable.new, cycle)
        shared.fails("not a valid SharedTable key", SharedTable.new, { [1.5] = true })
        shared.fails("cannot be stored", SharedTable.new, { f = print })
        "#,
    );
}

#[test]
fn elements_are_read_and_written() {
    check(
        r#"
        local st = SharedTable.new()
        local values = {
            text = "a\0b", yes = true, no = false, number = 0.5,
            vector = Vector3.new(1, 2, 3), frame = CFrame.new(1, 2, 3),
            color = Color3.new(1, 0, 0), item = Enum.Material.Wood, size = UDim2.new(1, 2, 3, 4),
        }
        for key, value in values do
            st[key] = value
            assert(st[key] == value, key)
        end
        st.text = nil
        assert(st.text == nil)
        st[4294967295] = "last"
        assert(st[4294967295] == "last")
        for _, key in { -1, 1.5, 4294967296, 0 / 0, true, Vector3.zero, workspace } do
            shared.fails("not a valid SharedTable key", function() st[key] = 1 end)
        end
        for _, value in { print, workspace, coroutine.create(print), workspace.Changed } do
            shared.fails("cannot be stored in a SharedTable", function() st.x = value end)
        end
        local bytes = buffer.fromstring("ab")
        st.bytes = bytes
        buffer.writeu8(bytes, 0, 0)
        assert(buffer.tostring(st.bytes) == "ab")
        "#,
    );
}

#[test]
fn shared_tables_are_equal_only_to_themselves() {
    check(
        r#"
        local inner, st = SharedTable.new(), SharedTable.new()
        st.inner = inner
        assert(st.inner == inner and st ~= inner and SharedTable.new() ~= SharedTable.new())
        assert(({ [inner] = "found" })[st.inner] == "found")
        st.own = st
        assert(st.own.own == st)
        st.inner.x = 5
        assert(inner.x == 5)
        "#,
    );
}

#[test]
fn elements_are_gone_through_in_order() {
    check(
        r#"
        local st = SharedTable.new({ "a", "b", "c", x = "d" })
        local seen = {}
        for key, value in st do
            table.insert(seen, `{key}={value}`)
            st[key] = nil
        end
        assert(table.concat(seen, " ") == "1=a 2=b 3=c x=d")
        assert(SharedTable.size(st) == 0)
        for _ in st do error("there is nothing") end
        "#,
    );
}

#[test]
fn a_clone_is_shallow_or_deep_and_may_be_frozen() {
    check(
        r#"
        local st = SharedTable.new({ x = 1, inner = { y = 1 } })
        st.own = st
        local shallow, deep = SharedTable.clone(st), SharedTable.clone(st, true)
        st.x, st.inner.y = 2, 2
        assert(shallow.x == 1 and shallow.inner == st.inner and shallow.inner.y == 2)
        assert(deep.x == 1 and deep.inner ~= st.inner and deep.inner.y == 1)
        assert(deep.own == deep and shallow.own == st)

        local frozen = SharedTable.cloneAndFreeze(st)
        assert(SharedTable.isFrozen(frozen) and not SharedTable.isFrozen(st))
        assert(not SharedTable.isFrozen(frozen.inner))
        local all = SharedTable.cloneAndFreeze(st, true)
        assert(SharedTable.isFrozen(all.inner) and all.x == 2)
        local words = "frozen SharedTable"
        shared.fails(words, function() frozen.x = 1 end)
        shared.fails(words, SharedTable.clear, frozen)
        shared.fails(words, SharedTable.increment, frozen, "x", 1)
        shared.fails(words, SharedTable.update, frozen, "x", function() return 1 end)
        local thawed = SharedTable.clone(frozen)
        thawed.x = 7
        assert(thawed.x == 7 and frozen.x == 2)
        "#,
    );
}

#[test]
fn elements_are_updated_in_one_go() {
    check(
        r#"
        local st = SharedTable.new({ x = 1, text = "a" })
        assert(SharedTable.increment(st, "x", 2) == 1 and st.x == 3)
        shared.fails("needs an element that is a number", SharedTable.increment, st, "text", 1)
        shared.fails("needs an element that is a number", SharedTable.increment, st, "none", 1)
        SharedTable.update(st, "text", function(old) return old .. "b" end)
        SharedTable.update(st, "new", function(old) assert(old == nil) return { 1 } end)
        SharedTable.update(st, "x", function() return nil end)
        assert(st.text == "ab" and st.new[1] == 1 and st.x == nil)
        st.odd = 0 / 0
        SharedTable.update(st, "odd", function() return 1 end)
        assert(st.odd == 1)
        -- One that changed meanwhile is asked for again.
        local calls = 0
        SharedTable.update(st, "odd", function(old)
            calls += 1
            if calls == 1 then
                st.odd = 10
            end
            return old + 1
        end)
        assert(calls == 2 and st.odd == 11)
        shared.fails("oops", SharedTable.update, st, "odd", function() error("oops") end)
        shared.fails("function expected", SharedTable.update, st, "odd", 5)
        SharedTable.clear(st)
        assert(SharedTable.size(st) == 0)
        shared.fails("SharedTable expected", SharedTable.size, {})
        "#,
    );
}

#[test]
fn the_registry_keeps_tables_by_name() {
    check(
        r#"
        local registry = game:GetService("SharedTableRegistry")
        local made = registry:GetSharedTable("Data")
        made.x = 1
        assert(registry:GetSharedTable("Data") == made)
        local other = SharedTable.new({ x = 2 })
        registry:SetSharedTable("Data", other)
        assert(registry:GetSharedTable("Data") == other and made.x == 1)
        registry:SetSharedTable("Data", nil)
        assert(registry:GetSharedTable("Data") ~= other)
        shared.fails("Unable to cast table to SharedTable", registry.SetSharedTable, registry, "x", {})
        shared.fails("Argument 1 missing", registry.GetSharedTable, registry)
        "#,
    );
}

#[test]
fn actors_share_a_table_in_the_parallel_phase() {
    let world = World::real();
    let scripts = world.service("ServerScriptService");
    for name in ["A", "B", "C"] {
        let actor = world.add("Actor", name, scripts);
        world.add_script(
            "Script",
            "Main",
            actor,
            "local registry = game:GetService('SharedTableRegistry')
            task.desynchronize()
            local totals = registry:GetSharedTable('Totals')
            SharedTable.update(totals, 'count', function(count) return (count or 0) + 1 end)
            task.synchronize()
            print(totals.count)",
        );
    }
    world.runtime.start_scripts();
    let output = world.output.borrow();
    let said: Vec<_> = output.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(said, ["3", "3", "3"]);
}
