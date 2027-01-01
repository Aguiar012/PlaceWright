# The player on Android

Part of the [headless core design](../core-design.md): what the player does on a phone that it does not do on a computer. [Android](../android.md) says what is built and how the app is made.

1. [The screen](#the-screen): fullscreen, the camera in it and the way it is held
2. [Back](#back)
3. [Typing](#typing): the keyboard on the screen
4. [Copying and pasting](#copying-and-pasting)
5. [Gamepads](#gamepads)
6. [Leaving the app and coming back](#leaving-the-app-and-coming-back)
7. [A change of network](#a-change-of-network)
8. [Seen on a phone](#seen-on-a-phone): what was tried, and what was not

What the system tells and is asked is in `machine/hand.rs`, and in `PlayerActivity` where only Java can: a computer has none of it, so there the same functions say nothing.

## The screen

The game always fills it. The system's bars are hidden, and a swipe from an edge shows them over the game for a moment. `UserGameSettings:InFullScreen` is true, and the [core menu](core-menu.md#on-a-phone) has no row for it.

**The camera in the screen.** The picture goes on beside it, and the interface keeps clear of it. `hand::beyond` asks Android each frame what of the window that is, left, above, right and below, and for a bar of the system's that is there to stay. `Display::with_beyond` has the game count its pixels from the corner of the rest:

- `ViewportSize`, touches, `AbsolutePosition` and the default controls are all within the rest, as the public documentation has it for the device's safe area.
- A `ScreenGui` whose `ScreenInsets` is `None` is as large as the whole picture, and `GetInsetArea` says so.
- The camera looks at the middle of the whole picture, so nothing in the world jumps as the phone is turned round. `View` in `placewright-gui` and `Lens` in `placewright-script` turn a pixel into a ray by that.

**The way it is held** is [`GameOptions::orientation`](core-menu.md#in-a-browser)'s to say, as in a browser: landscape, either way round, unless the game asks for something else. `LandscapeLeft` has the bottom of the phone on the left and `LandscapeRight` on the right, and neither turns with the phone. Android is asked each time that changes. With `options.landscape` off it is as the player holds the phone and as their own lock of it says.

**Proposed:** the camera's middle, and the whole picture for `None` alone.

## Back

Back, a button or a swipe, is what Escape is on a computer, and never ends a game unasked. It puts away what is open first:

1. The keyboard, which Android does itself, and with it the box that was typed in is left.
2. The box that is typed in, with no keyboard up.
3. The core menu, which it closes, or opens where it is closed.

With [`options.hide-core-menu`](../packager.md#the-project-file) it is the game's: scripts hear `Escape`, as on a computer, and nothing else happens. The player leaves such an app by Home. On the login screen it leaves the box that is typed in, and on a fault it is **Close**.

Android 13 and newer tell of Back by a callback, and older ones by a key, which `PlayerActivity` takes before `winit` does.

## Typing

A keyboard on a phone's screen keeps a copy of the text of its own and changes any of it: it corrects a word behind the caret, and marks each word as it is typed as one that it may still change. `winit` passes none of that on, so the player asks `GameActivity`'s text input itself.

- **Before a frame** `Kept::take` looks whether the system's copy is another than it was, and hands it over whole as [`Edit::Whole`](gui.md#what-the-host-serves): the text, the caret, the selection and the part still being composed, which has a line under it.
- **After a frame** `Kept::keep` tells the system of the box where that is not as the system has it: a box newly typed in, one a script wrote to, or a tap that moved the caret. The system takes that in on a thread of its own, so what it had before is not taken from it again until it has the new.
- What is being composed is in `Text` as it is typed. Otherwise a script would hear of whole words alone, as the keyboard composes every one.
- Android counts places in UTF-16 and the engine in bytes.
- **Return** comes as an action and not as a key. In a box of one line it is `Return`, and one of many lines gets a line break in its text.
- `TextInputType` and `ReturnKeyType` pick the keyboard.
- **The box is kept in view.** `OnScreenKeyboardPosition` and `Size` say what the keyboard covers, and a box under it has the whole of the screen's interface shown higher, until it is 8 pixels clear. To scripts nothing moves. A game that moves its box clear itself has nothing moved.
- A player who puts the keyboard away has left the box, as in a browser.
- The [login screen](login-screen.md) is typed in the same way, and its form moves up. The keyboard comes with the first tap in a box, and a tap brings back one that was put away.
- `GameTextInput` writes what is typed to the system's log, passwords too. `keep.pro` has R8 take that out.

**Proposed:** what is composed in `Text` at once, the interface shown higher, and the 8 pixels.

## Copying and pasting

A finger that stays for half a second on the box that is typed in selects the word under it, and Android's own menu comes up over it: Cut, Copy, Paste and Select all, those of them that can be done. It is so in the game, in the chat and on the login screen. What is asked for in the keyboard's own menu is done too.

- `machine/edit_menu.rs` says when the menu is up and is tested with no phone; `window/edit_menu.rs` does what is asked; `EditMenu.java` is the system's side. The menu goes with the next touch, a change of the text, or the box.
- **Nothing reads the clipboard until the player asks for Paste.** To say whether there is anything to paste, only the kind of what is there is asked, which Android tells without the text.
- **A password** on the login screen is never copied, as on a computer: its menu has Paste and Select all. One in a box of the game's with such a `TextInputType` is copied marked as sensitive, so that the system shows it to nobody.
- The keyboard asks through its `InputConnection`, and `GameActivity` keeps the class of its own to itself. `TypingView`, in Google's package for that reason, puts one in its place that passes the asking on.

**Proposed:** the half second and the 10 pixels a finger may stray, as for [a long press](input-and-camera.md#gestures); and that a box has to be typed in first.

## Gamepads

One by Bluetooth or USB is the same `Gamepad1` as on a computer, with the buttons' names of its maker. While it is the [preferred input](input-and-camera.md#the-preferred-input) the touch controls are away, and a finger on the screen, or the gamepad gone, brings them back.

`gilrs` has nothing for Android, so `Gamepads.java` asks the system: an `InputDeviceListener` tells of those that come and go, and the activity takes their buttons and sticks before `winit` does. `machine/gamepads/told.rs` makes of that what a game hears, and is tested on any machine; `phone.rs` beside it holds the calls from Java.

- A trigger is an axis on most and a button on some, and the D-pad an axis that gives four buttons: both are told alike. A trigger that is both is told once.
- What is held is let go of when the window loses the focus or the app is left.
- The two motors run through `VibratorManager` from Android 12, and before it as one. They stop while the player is away.
- The app says that it takes a gamepad and needs none (`android.hardware.gamepad`).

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

When Android says that memory is short, Luau's garbage is collected, and for 30 seconds the client says that it is [short of memory](streaming.md), so a place with streaming sends it less. Android says the same to every app its player leaves. That collects the garbage too, and does not count as short of memory. The drawing, which takes the most, is already gone while the player is away.

**Proposed:** everything in this section.

A recorded [`leave`](rendering.md#recorded-input) has the player leave for some seconds on any machine, which `crates/player/tests/all/away.rs` checks the clocks, the saves and the picture with.

## A change of network

A phone goes from Wi-Fi to mobile data and back, and is without either for a while. What a client of a hosted game does goes by how it came:

| | Over QUIC | Over a WebSocket |
|---|---|---|
| Another network | Goes on | The words for a lost connection, with **Retry** |
| None for less than 10 seconds | Goes on, on whichever network comes back | On the same network goes on after some 5 seconds, and may not after more |
| None for longer | The words, with **Retry** | The words, with **Retry** |
| Away from the app, while Android lets it run | Goes on | Goes on |
| Away, and Android stopped the app or its network | The words on return, within 10 seconds, with **Retry** | The same |

- **QUIC is known by its connection and not by its address.** The client's socket is bound to no one network, so what it sends next goes out by the one there is, and the server answers where it was last heard from. What was sent in between is sent again. A socket that cannot send for now is no fault.
- **A WebSocket is TCP**, tied to the address it began at. Both ends give one up that is silent for 10 seconds, and TCP waits ever longer before it tries again.
- **The 10 seconds** are [the idle timeout](quic-and-webtransport.md) of both.
- **Retry** asks the coordinator anew over a connection of its own, so nothing of the old network is in its way. The player is the same user.

The player is not joined again by itself. **Proposed:** that the player is asked, as a lost connection on a computer does.

`crates/quic/tests/moving.rs` moves a connection to other addresses, cuts it off for a while and for too long, and `a_player_whose_network_changes_plays_on` in `crates/player/src/tests/network.rs` plays through both.

## Seen on a phone

On a Galaxy A54 with Android 16 and the navigation bar of three buttons:

- **The bar** is hidden in landscape either way round and in portrait, the picture goes across the whole screen, and the jump button is whole. It is hidden again after a swipe, after coming back and after the keyboard has gone. While the keyboard is up Android shows it, and the interface keeps clear of it.
- **Leaving** for 20 returns in the Baseplate and in Car Driving, seated in a car: the place, the clocks and the picture are as they were, and [memory](../android.md#measured-on-a-phone) levels off. A process ended while its player was away starts again with the value saved in its last second. **Leave** runs `PlayerRemoving` and `BindToClose`.
- **A hosted game**, joined over a WebSocket: after 30 seconds away the connection is still there. With the server gone the player comes back to the words for a lost connection, and **Retry** joins again.
- **A hosted game on the internet**, over Wi-Fi and QUIC: a guest joined both public demos.
- **A hosted game over QUIC**, its packets carried to the computer through the USB cable: the phone and a computer see each other walk. It played on after its address changed, and after 5 seconds of nothing passing and then another address. After 13 seconds of nothing came the words, and **Retry** joined again as the same user. After 45 seconds away from the app it was still connected. With nothing passing for 15 seconds of an absence, the words were there on return.
- **Steam Login**: Steam's page opens over the app in the browser. With a page of our own in its place, which sends the browser back as Steam's does, the app was in front again within 2 seconds, and the made-up answer was refused; so it was after 45 seconds behind another app, in which Android had frozen it. Nobody was logged in with Steam.
- **Google Login**: the system's picker opens over the login screen. Back closes it, and the screen says so with every way still there. No account was chosen.
- **Typing** in boxes, the chat and the login: a word corrected, an emoji, a caret set in the middle, many lines, Return and Back.
- **[Emoji](text.md#emoji)** in labels, rich text and a box, from 14 pixels to 80: with a colour of skin, a family, a flag and a key, half clear, and again after coming back to the app.
- **The menu for text**: a word selected, cut, copied and pasted in a box, in the chat and on the login screen, and a password's menu with Paste alone once all of it is selected.
- **A gamepad**, a stand-in made by the phone's own `hid` command with the layout Android knows: it was told of as it came, `PreferredInput` went from `Touch` to `Gamepad` and back, and the touch controls with it. It walked, jumped, turned the camera and gave a half-pressed trigger, the D-pad and Start.
- **The GUI place and the interaction place**, each both ways round: buttons, tabs, a dialog, a click detector, a prompt and a drag.

Not tried: a login with a Steam account; the link on the last page; a browser other than Chrome; a keyboard's own menu for text; a real gamepad, and so its motors and Bluetooth; QUIC over mobile data, a real change between the two, an account picked, a phone with no Google account or no Google services, one with Android 13 or older at the picker, the screen lock, a call, headphones pulled out while away, an app swiped away in the switcher, a phone with Android 12 or older, one with gestures in place of the bar, and hours away.

What was found and is left as it is:

- A tap in the lower left, where [the thumbstick](client-scripts.md#the-control-script) comes up, reaches no click detector: its area takes it. The player turns the camera to tap what is there.
