# The player's log

`placewright-player` keeps a log of each run in `log.txt` in the game's save folder, so that what ended a game can be read afterwards. A game opened from its icon has no console, and its words would otherwise go nowhere. It is `crates/player/src/machine/log.rs`. The log stays on the machine: nothing sends it anywhere.

## What it holds

- The version, the system and the time in UTC, the game's name and its build id, and the graphics adapter.
- A line when the world is shown, then one each minute of play: frames a second, the longest frame, the level of detail and the memory the program takes. A change of the level of detail has a line too.
- What `wgpu` and other libraries warn of through the `log` crate. When a device is lost, `wgpu` names there the operation that failed and the driver.
- Every panic, on whichever thread: where it is in the source, what it said and a backtrace. A release has no names in it, so the backtrace is addresses, with the address of `start` to count from.
- On Windows, a crash that is no panic, such as a fault in a driver: its code, its address and a backtrace.
- What the player says of a fault, and that the run closed. A log with no such line at its end is of a run that was cut off.
- On Windows, in a run with no console, everything the program prints, the game's scripts' words among it: the file is made the program's output. A run whose output already goes somewhere leaves it there.

The code friends join with is left out, as a log may be passed on.

The logs of the four runs before are kept as `log-1.txt` to `log-4.txt`, the last one first. A log over 8 MB, looked at each minute, is emptied and goes on. **Proposed:** the names, the four, the minute and the 8 MB.

## When the drawing stops

A driver that resets, or runs out of memory, takes the graphics device with it, and nothing can be drawn from then on. `Renderer::stopped` says why, in words: the device's own from `set_device_lost_callback`, then what the drawing's thread panicked with, as `wgpu` panics when a lost device is polled. The run then ends. The device is not made again.

## The message box

A game started with no arguments shows a box for what its window could not say. It is headed "The game cannot start" until the world has been shown and "<game> has stopped" after, says what went wrong, and says where the log is. A panic shows it too.

The recorded input's [`crash`](rendering.md#recorded-input) has the player panic, to try all this.
