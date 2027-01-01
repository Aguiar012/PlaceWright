//! A player who leaves the app and comes back, as on a phone, in a hidden run whose recorded
//! input does it: the same code as on Android but for what the system says. Skipped where no
//! window or graphics adapter can be had.

use std::process::Command;

use placewright_testkit::places;
use placewright_testkit::process::{self, apart};

/// Tells of every time between two steps in which `os.clock()` stood still for long, by the
/// clock on the wall, and whether the game's other clocks went on for no longer than it did. A
/// busy computer may take many seconds over a step, but `os.clock()` goes on meanwhile, so no
/// such step is taken for a player who is away.
const WATCH: &str = r#"
    local RunService = game:GetService("RunService")
    local side = if RunService:IsServer() then "server" else "client"
    local was, ran, now = time(), os.clock(), tick()
    RunService.Heartbeat:Connect(function(dt)
        local gone, run, real = time() - was, os.clock() - ran, tick() - now
        was, ran, now = time(), os.clock(), tick()
        if real - run > 2 then
            print("stood", side, gone < run + 0.5, dt < run + 0.5, real, run, gone, dt)
        end
    end)
"#;

#[test]
fn a_game_stands_still_while_its_player_is_away() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "away", "stands");
    let file = |name: &str| dir.join(name).display().to_string();
    std::fs::write(dir.join("still.luau"), places::STILL).unwrap();
    std::fs::write(dir.join("watch.luau"), WATCH).unwrap();
    // More often than a device that is lost may be made again.
    let input = format!(
        "5.0 screenshot {}\n5.1 leave 3\n5.3 leave 0.1\n5.5 leave 0.1\n5.7 leave 0.1\n\
         5.9 leave 0.1\n6.5 screenshot {}\n6.6 close\n",
        file("before.png"),
        file("after.png"),
    );
    std::fs::write(dir.join("input.txt"), input).unwrap();
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-player"));
    player
        .arg(places::path(places::ASSETS))
        .args(["--hidden", "--quality", "5", "--size", "640x360"])
        .args([
            "--script",
            &file("still.luau"),
            "--script",
            &file("watch.luau"),
        ])
        .args(["--server-script", &file("watch.luau")])
        .args(["--save", &file("save"), "--input", &file("input.txt")]);
    let Some(output) = process::drawn(&mut player, std::env::var_os) else {
        return;
    };
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}\n{errors}");
    // The long one is seen by the clock on the wall alone, on the server and the client.
    for side in ["stood server ", "stood client "] {
        let stood: Vec<_> = (said.lines())
            .filter_map(|line| line.strip_prefix(side))
            .collect();
        assert!(!stood.is_empty(), "no {side}\n{said}\n{errors}");
        assert!(
            stood.iter().all(|clocks| clocks.starts_with("true true ")),
            "{side}{stood:?}"
        );
    }

    let log = std::fs::read_to_string(dir.join("save/log.txt")).unwrap();
    let count = |words: &str| log.matches(words).count();
    assert_eq!(count("the player is back"), 5, "{log}");
    assert_eq!(count("the game stands still, all saved"), 5, "{log}");
    assert_eq!(count("the drawing was made again in"), 5, "{log}");

    let picture = |name: &str| process::picture(&dir.join(name));
    let (before, after) = (picture("before.png"), picture("after.png"));
    let apart = apart(&before, &after);
    let most = (before.width * before.height) as usize / 500;
    assert!(apart <= most, "{apart} pixels of {}", dir.display());
}
