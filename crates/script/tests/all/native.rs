//! Scripts made into the processor's own code on the host's threads, away from the steps.

use placewright_script::Job;

use crate::support::World;

#[allow(clippy::disallowed_methods)] // It is the host, which lends threads.
fn lend(w: &World) {
    w.runtime.make_code_with(|job: Job| {
        std::thread::spawn(job);
    });
}

/// Steps until `functions` have been given code.
#[allow(clippy::disallowed_methods)]
fn step_until_made(w: &World, functions: usize) {
    for _ in 0..2000 {
        w.runtime.step(1.0 / 60.0);
        if w.runtime.functions_made() >= functions {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{} functions were made", w.runtime.functions_made());
}

/// What it prints it prints each step, whichever way it runs.
const SCRIPT: &str = r##"
local Point = {}
Point.__index = Point
function Point.new(x, y) return setmetatable({ x = x, y = y }, Point) end
function Point:sum(...) return self.x + self.y + select("#", ...) end
local function fails(text) error("no " .. text) end
local function round(n)
    local made = {}
    for i = 1, n do table.insert(made, function() return Point.new(i, n):sum(i, nil) end) end
    local total = 0
    for _, each in made do total += each() end
    local ok, words = pcall(fails, n)
    local waited = coroutine.wrap(function() return coroutine.yield(n) end)
    return total, ok, words, waited(), (Vector3.new(n, 1, 0) * 2).X, workspace.Name
end
while true do
    print(round(5))
    task.wait()
end
"##;

#[test]
fn a_script_says_the_same_before_and_after_it_is_made() {
    let w = World::new();
    lend(&w);
    // The functions the engine itself has in Luau come first.
    step_until_made(&w, 100);
    let engines = w.runtime.functions_made();
    w.run(SCRIPT);
    step_until_made(&w, engines + 5);
    for _ in 0..3 {
        w.runtime.step(1.0 / 60.0);
    }
    let lines = w.lines();
    assert!(lines.len() > 3, "{lines:?}");
    assert!(lines[0].starts_with("50 false "), "{}", lines[0]);
    assert!(lines[0].contains(":6: no 5 5 10 Workspace"), "{}", lines[0]);
    assert!(lines.iter().all(|line| *line == lines[0]), "{lines:?}");
    assert_eq!(w.errors(), Vec::<String>::new());
}

#[test]
fn what_was_made_once_is_there_for_the_next_runtime_at_once() {
    let source = "-- of this test alone\nlocal function one() return 1 end\nprint(one())";
    let first = World::new();
    lend(&first);
    step_until_made(&first, 100);
    let engines = first.runtime.functions_made();
    first.run(source);
    step_until_made(&first, engines + 1);

    let second = World::new();
    lend(&second);
    let before = second.runtime.functions_made();
    assert!(before >= 100, "the engine's own were made: {before}");
    second.run(source);
    assert!(second.runtime.functions_made() > before);
    assert_eq!(second.lines(), ["1"]);
}

#[test]
fn a_host_that_lends_no_thread_has_all_interpreted() {
    let w = World::new();
    w.run(SCRIPT);
    w.runtime.step(1.0 / 60.0);
    assert_eq!(w.runtime.functions_made(), 0);
    assert_eq!(w.lines().len(), 2);
}
