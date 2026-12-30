# Release notes

## 0.0.1

The first release of PlaceWright, a Roblox-compatible game engine. It is an early development build for trying out: expect bugs, and expect things to change.

**What it does.** Give it a Roblox place file, and it makes a standalone game that you own and host:

- a single-player game for Windows and Linux;
- a client for Windows and Linux, and a server for either, on your own machines;
- a browser client that your server gives to players.

Use the wizard, `PlaceWright.exe`, or the command, `placewright-cli`. It runs on 64-bit Windows 10 and 11.

**Known gaps**

- The builds are not signed. Windows SmartScreen may warn on the first run: choose **More info**, then **Run anyway**.
- The Linux games and servers it makes start only on the newest systems, such as Ubuntu 26.04. The next release's run on older ones too.
- Payments have not been tried with PayPal's real service, nor Steam and Google Login with theirs. Test them yourself before players use them.
- A game spread over several server machines has been tested only with every part on one computer.
- What players write is not filtered unless you give the server a text filter.
- `IKControl`, voice chat, VR and macOS are not supported, and Roblox's platform services, such as friends, groups and badges, answer as if the player has none.
- Physics, materials and the default character are close to Studio's, not the same.
- Open only place files you trust.

Not affiliated with Roblox Corporation.
