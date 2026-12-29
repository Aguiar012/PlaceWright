# PlaceWright

PlaceWright is a Roblox-compatible game engine. It loads your place files (`.rbxl` or `.rbxlx`) and runs their Luau scripts unchanged on an engine of its own, written in Rust. What comes out is a standalone game that you own and host.

From one project you can make:

- **a single-player game** for Windows and Linux;
- **a client and a server**: a client for players on Windows or Linux, and a server you run on your own Windows or Linux machines;
- **a browser client**, which your server gives to players at a web address.

Keep the tools you already use: Studio, Rojo, roblox-ts or your own editor. If it saves a place file, PlaceWright can load it.

> **PlaceWright is an early development release.** Expect bugs, and expect things to change between versions. [What works](what-works.md) lists what is there and what is missing.

## Where to go

| You want to | Read |
|---|---|
| Try it | [Install](install.md), then [Make a game with the wizard](wizard.md) |
| Build from a script or a terminal | [Make a game from the command line](command-line.md) |
| Know which file to give to whom | [What you get](outputs.md) |
| Put a server on the internet | [Hosting a server](hosting.md) |
| Know whether your game will run | [What works](what-works.md) |

Found a bug? [Open an issue](https://github.com/PlaceWright/PlaceWright/issues) with the place's part that fails, if you can share it, and what you saw.

Not affiliated with Roblox Corporation.
