# What you get

`build/`, beside your project file, holds a folder for each output, and a zip of each to hand out.

| Folder | What to do with it |
|---|---|
| `single-player/windows/`, `single-player/linux/` | Give players the zip for their system, `<Game>-single-player-windows.zip` or `<Game>-single-player-linux.zip` |
| `client/` | Give players of your hosted game `<Game>-client.zip`. Opening the program for their system joins your server |
| `android/` | [Not ready for players yet](#android) |
| `server/` | Copy it to your server machine and [start it there](hosting.md). **Keep it and its zip to yourself:** it holds the private half of your game key |

`build-report.txt`, written by the wizard, lists what was made, what was skipped and which assets are missing.

## The single-player game

On Windows it is `<Game>.exe` with its pack, `<Game>.pwpack`, which must stay beside it. With `attach = true` in the project file, or the choice in the wizard's Outputs step, the pack goes inside the exe, and no zip is made. On Linux the pack is always inside `<Game>-linux`; players run `./<Game>-linux`.

A player's saves are kept in their own application data, in a folder named for your game, unless you choose [somewhere else](project-file.md#game).

### When a game stops or misbehaves

The single-player game and the client keep a log of each run in `log.txt`, in the folder the saves are in: on Windows `%APPDATA%\<Game>`. It says which graphics card was used, how fast the game ran and how much memory it took each minute, and what went wrong if it stopped by itself. On Windows, what your scripts print is there too. `log-1.txt` to `log-4.txt` are the four runs before.

If the graphics driver resets while a game is played, the picture is made again and the game goes on: the player sees "Restoring the graphics…" for a moment, and the log says when and why. In a browser the same happens when the browser takes the page's graphics away, as a phone short of memory may. A game whose graphics are lost again and again closes and says so, and a page asks to be loaded again.

If a player reports a crash, ask them for that file. The game never sends it anywhere. A box on the screen says why the game stopped and where the log is.

## The client

It holds a program for each platform you chose, the Windows pack, and `join.toml`, which says where to join. Players type nothing.

The client and server must come from the same build. A player with an older client is told to get the current one, so hand out a new client whenever you update the server.

## The server

It holds the server for Windows and for Linux, the server's pack, `server.toml` with its settings, `README.txt`, the game key and, if you asked for the browser client, `web/`.

It has an [admin panel](admin-panel.md), a web page to watch and run the game, which opens once you set a password on the server.

With `hosting = "agents"` it is two folders instead, `server/coordinator` and `server/host`, for a [game spread over several machines](hosting.md#several-machines).

## Android

**This is not ready for players yet.** A release comes without the Android player, so a build skips the Android outputs and says so. Only a PlaceWright [built from source](building.md) can have it. A game runs on a phone then, but leaving the app ends it, and Google Login and selling through Google Play do not work. Google Play has not been tried. A phone's browser plays a [hosted game](hosting.md) today.

With Android ticked in the wizard's **Outputs** step, or `standalone-android` or `client-android` in the [project file](project-file.md#android), and the Android player among the runtimes, `android/` gets two files for each:

| File | What it is for |
|---|---|
| `<Game>-single-player.apk`, `<Game>-client.apk` | Installing directly on a phone |
| `<Game>-single-player.aab`, `<Game>-client.aab` | Uploading to Google Play |

You need no Android tools. Phones need Android 10 or newer.

Google is bringing in a rule, country by country, for apps installed from outside Google Play: they must be registered by a developer Google has verified, or players go through extra steps.

### The Android signing key

The first build for Android makes a key, in `android-key` beside your project, and every later build uses it. **Back this folder up.** Android takes an update only from the key that signed what is installed, so if you lose it, nobody who installed your APK can ever update it. Keep it private too, and never put it in a public repository: whoever has it can sign an update as you.

Once the project file has the key's fingerprint, as `key-sha256`, no build signs with another: if the key is gone or is not the same, the build stops and says so. The wizard puts it there by itself. Saving the project in another folder does not copy the key: both projects use it where it is.

The wizard's **Outputs** step and `placewright-cli check` show its fingerprints, which Google asks for. Google Play signs what it hands out with a key of its own, which has others.

## The game key

The first build of a client or a server makes a key, in `game-key` beside your project. It ties your client to your server, so a player's client joins no other server. Keep that folder, and back it up: with a new key, every player needs a new client. Never put it in a public repository.

## The notices file

Every folder has a `THIRD-PARTY-NOTICES.txt`. It holds the licences of the open-source software inside the engine, which ask to be passed on with it. Leave it in what you give to others, and if you hand out an exe alone, put the file with it.
