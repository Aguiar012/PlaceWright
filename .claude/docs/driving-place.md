# The car driving place

`fixtures/places/19-car-driving/CarDriving.rbxlx` is a small game: a race track on terrain, six open-top cars, and coins to drive into. It tries the parts of the engine a driving game leans on together: custom meshes, terrain, forces from a script, ownership of a car by whoever drives it, seats, prompts, sounds and an interface. `placewright.toml` beside it makes the folder a project, with `icon.png` as its icon, and `assets/` holds its files, all our own. No asset with one of their ids exists, so Studio shows none of its meshes and plays none of its sounds.

## Running it

The meshes and sounds reach the player through a pack, so the place is built and not played from its file:

```bash
bash scripts/fill-runtimes.sh
cargo run --release -p placewright-cli -- build fixtures/places/19-car-driving/placewright.toml
```

## Playing it

- Walk to a car and press E, or jump into its seat. W, A, S and D drive, Space gets out, and R or the button at the right puts the car back in the middle of the track.
- By touch: walk with the thumbstick, tap a car's prompt to get in, drive with the thumbstick, and get out with the jump button. The button at the right is the same.
- Each car takes one driver, so each player can have a car of their own, and one passenger.
- A coin counts for whoever drives the car that touches it, and is back after 15 seconds.
- The first player with 10 coins sees "You win", the others who won. After 5 seconds the coins, the counts, the cars and the players are back at the start.

## The place

| Where | Holds |
|---|---|
| `Workspace.Cars` | Six models tagged `Car`, on the grid: red, blue, yellow, green, white and purple. `Chassis`, unseen, is the body physics moves; the meshes are welded to it and collide with nothing |
| `Workspace.Coins` | 22 unseen parts tagged `Coin`, each with the coin that is seen, `Shape` |
| `Workspace.Track` | Barriers, kerbs, tyre stacks, cones, the grid, and the start's line and gantry |
| `Workspace.Nature` | Pines, oaks, bushes and rocks |
| `Workspace.Terrain` | 768 studs square: a track of asphalt about 1,760 studs long and 42 wide with two rises and a dip, hills round it, and a lake inside it |
| `ReplicatedStorage.CarPhysics` | How a car drives: a ray down from each wheel, and a `VectorForce` at each for its spring, grip and drive |
| `ServerScriptService.Cars`, `.Coins` | Who sits where and who simulates the car; the coins and the rounds |
| `StarterPlayerScripts.Drive`, `.CarSounds`, `.SpinCoins` | The player's own car, every car's wheels and sounds, and the coins' turning |
| `StarterGui.Hud` | The count, the hint, the reset button and who won |

The interface is as large on a computer as it is laid out in Studio, and smaller on a screen whose shorter side is under 640 pixels, down to 0.6. `StarterGui.Hud.Show` sets the `UIScale`s, and its hint and button say what the `PreferredInput` of the moment does.

The driver's client simulates the car it drives; the server simulates one that nobody drives, so its springs still hold it up, and its brakes hold it where it stands.

| Files in `assets/` | Are |
|---|---|
| `900190000000001` to `011`, `.mesh` | The car: body, stripes, trim, glass, interior, headlights, tail lights, chrome, wing, tyre, rim |
| `900190000000012` to `024`, `.mesh` | Pine trunk and leaves, oak trunk and leaves, bush, rock, barrier, kerb, tyre stack, cone, coin, start line, gantry |
| `900190000000101.png` | The coin of the interface |
| `900190000000201` to `206`, `.wav` | Engine and squealing tyres, which loop, then coin, win, crash and starter |

The stripes are cut out of the body and not laid on it: far away a mesh is drawn with [less detail](design/meshes.md), and a sheet laid close on another then shows through it in patches.

`crates/player/src/tests/others/driving.rs` has two players drive a car each and one win a round, and `crates/packager/tests/all/supplied.rs` checks that every asset reaches the packs.
