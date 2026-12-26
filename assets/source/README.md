# Sources and provenance of the assets

Everything in `assets/` but `assets/fonts` is original work made in this repo, from an empty file. Nothing is traced, converted or imported from another rig or animation, and nothing third-party is used but the fonts. The default rig's joint places and part sizes are numbers measured on a default R15 character in Studio; its shapes, colours, face and clothes are our own.

| Asset | Source | Made with |
|---|---|---|
| `assets/rigs/default.rig` | Itself: written by hand as text | A text editor |
| `assets/animations/idle.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/jump.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/fall.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/climb.anim`, `sit.anim`, `toolnone.anim`, `toolslash.anim`, `toollunge.anim`, `wave.anim`, `point.anim`, `laugh.anim`, `cheer.anim`, `dance.anim`, `dance2.anim`, `dance3.anim` | Themselves: written by hand as text | A text editor |
| `assets/animations/classic/*.anim` | `make_classic.rs`, from the clips of the same names above | The Rust toolchain of the workspace |
| `assets/rigs/classic.rig` | Itself: written by hand as text | A text editor |
| `assets/animations/walk.anim` | `make_walk.rs` | The Rust toolchain of the workspace |
| `assets/animations/swim.anim`, `assets/animations/swimidle.anim` | `make_swim.rs`: poses set by hand, joined by smooth curves. Drawn from watching a character swim from outside; no animation was read or measured | The Rust toolchain of the workspace |
| `assets/terrain/*.png`, a colour, a normal and a roughness image for each terrain material, and the same for steep faces in `assets/terrain/sides` | `terrain/<name>-<seed>.json`: the prompt, seed and settings each generated image came from, in words of our own and with no reference image; then `make_terrain_tiles.py`, which makes each tile, draws the brick, pavement and plank layouts, sets the colours and derives the normal and roughness images | The Qwen Image 2.1 model run locally in ComfyUI through `scripts/comfy-gen.mjs`; Python with Pillow and NumPy |
| The default character's face and clothes, `placewright://avatar/...` | `crates/scene/src/pictures/avatar.rs`: drawn in code when the player starts, so no image file exists | The Rust toolchain of the workspace |
| `assets/sounds/*.wav`, `assets/defaults/sounds/*.wav` | `sounds/character.json` and `sounds/defaults.json`: the text and seeds each clip's takes came from, in words of our own and with no sound as a reference. `sounds/generate.py` makes the takes and `sounds/finish.py` cuts, levels and chooses them. `death.wav` came from an earlier run and is only levelled | MOSS-SoundEffect 2.0 (Apache 2.0) in Python, with NumPy, SciPy and soundfile |
| `assets/defaults/*/*.png` | `make_default_images.py`: shapes drawn in code, each from the name of what it stands for. The letters on the buttons are set in `assets/fonts/TitilliumWeb-Bold.ttf` | Python with Pillow and NumPy |
| `assets/fonts/*.ttf` | Openly licensed fonts, unmodified; [their list](../fonts/README.md) gives each one's source and licence | Nothing: they are as published |

To remake the walk, from the repo root in a POSIX shell:

```text
cargo run -p placewright-rig --example make_walk > assets/animations/walk.anim
```

To remake the two swims:

```text
cargo run -p placewright-rig --example make_swim -- assets/animations
```

To remake the clips of the body of six parts, after a change to one of the others:

```text
cargo run -p placewright-rig --example make_classic -- assets/animations/classic
```

To remake the images of the defaults library:

```text
python assets/source/make_default_images.py assets/defaults
```

To remake the sounds, in a Python environment that has the model's package, with `MOSS_SOUNDEFFECT` set to the folder of the model's files:

```text
python assets/source/sounds/generate.py assets/source/sounds/defaults.json takes/defaults
python assets/source/sounds/finish.py assets/source/sounds/defaults.json takes/defaults assets/defaults/sounds
```

and the same with `character.json` and `assets/sounds`. A take is the same for the same text, seed and model.

The formats are described in `crates/rig/src/rig.rs` and `crates/rig/src/clip.rs`. The rig faces -Z.
