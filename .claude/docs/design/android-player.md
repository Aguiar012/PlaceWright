# The player on Android

Part of the [headless core design](../core-design.md): what the player does on a phone that it does not do on a computer. [Android](../android.md) says what is built and how the app is made.

## Leaving the app and coming back

A player leaves an app by Home, the app switcher, the screen lock or a call, and may come back at any time, or never. Android takes the window's surface away then, and may end the app with no word. On a computer a game that is not looked at plays on, and none of this happens.

`winit` passes on that the surface is gone (`suspended`) and there again (`resumed`), and not `onStart`, `onStop` or `onDestroy`. So `PlayerActivity` tells `machine/life.rs` of those itself, `Said::Here`, `Away` or `Over`, before the event goes to the game's thread. `window/away.rs` looks at both before each turn of the window:

1. **The drawing goes.** The renderer, its device and all it holds are let go of before `suspended` returns, as nothing may be drawn to the surface after that. An app that takes less memory is kept for longer, too.
2. **The sound stops**, and holds what it had mixed.
3. **A game played here stands still**, with all it asked for saved. See below.
4. **`onStop` returns** once that is done, or after 4 seconds: Android takes an app that does not answer for about 5 for one that hangs.
5. **Back again**, the drawing is made as after a [lost device](rendering.md#a-lost-device), covered with "Restoring the graphics…" until it is whole. The game and its sound go on then, and not before.

### A game stands still

`placewright_native::clock::GameClock` is the time of a whole game in one process. The window, the game server's thread, the coordinator's link and the jobs' pulse all count by it. `stop` freezes it; each thread that counts by it holds a `Part`, and says by that when it is at rest. The server is at rest once its data store has done what was asked: requests that wait for their budget are sent at once, scripts that wait for an answer go on with it, and may ask again. The window waits at most 3 seconds for all of them, and says in the log when that was not enough.

What the clocks show after a minute away:

| Stands still | Goes on |
|---|---|
| `time()`, `os.clock()`, `workspace.DistributedGameTime` | `os.time()`, `tick()`, `DateTime.now()` |
| `task.wait`, `task.delay`, tweens, animations, physics | `workspace:GetServerTimeNow()` |
| `RunService`'s events, a server's `Heartbeat` among them | |

So a game sees no time pass but on the calendar. A daily reward is right, and a round's countdown by `task.wait` is where it was; one counted from `os.time` has run on.

A player who leaves while the login screen waits may have gone to log in, so nothing stands still there.

### A game that goes on elsewhere

A client of a hosted game has no clock to stop, as the server goes on. It is stepped unseen, 30 times a second, which keeps the connection for as long as Android lets the app run. Once it does not, the server drops the player after its timeout, and the player who comes back finds [the words for a lost connection](loading-screen.md#faults) with **Retry**.

### What is saved

- **What scripts asked of the data store** before the player left is on the disk before `onStop` returns.
- **The look and the login** are written as they change, so they always are.
- **`BindToClose` and `PlayerRemoving` are not run** as a player leaves the app. In Roblox they run when a player leaves the server and when it shuts down, and neither has happened: the player may be back in a second, and a game cannot take back what it did in them. They run when Android closes the app for good (`onDestroy`), and for **Leave** in the [core menu](core-menu.md).
- **`UserInputService.WindowFocusReleased`** fires as the player leaves, before the game stands still, so a script can have the server save then.

So a game that saves only as its player leaves loses what was done since its last save if Android ends the app while it is away. Roblox's own advice to save every few minutes holds here too.

### Little memory

When Android says that memory is short, Luau's garbage is collected, and for 30 seconds the client says that it is [short of memory](streaming.md), so a place with streaming sends it less. The drawing, which takes the most, is already gone while the player is away.

**Proposed:** everything in this section.

A recorded [`leave`](rendering.md#recorded-input) has the player leave for some seconds on any machine, which `crates/player/tests/all/away.rs` checks the clocks, the saves and the picture with.
