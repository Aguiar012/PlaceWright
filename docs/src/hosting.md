# Hosting a server

Build with the server and the client among your outputs, and with the address where players will join, such as `https://play.example.com:50000`. You need no domain and no certificate for players with the client: an IP address will do. Players in a [browser](#browser-players) need both.

## Start it

1. Copy `build/server` to the server machine.
2. Open its firewall, below, and set `server-ports` in `server.toml` to match.
3. Start it: double-click `placewright-server.exe` on Windows, or run `./placewright-server-linux` in the folder on Linux.
4. Open the client from `<Game> client.zip` on another machine, and join.

Ctrl+C stops it. Every setting in `server.toml` has a comment beside it, [how players log in](login.md#changing-it-later) among them. A change takes effect when you start the server again.

## Ports

| What | Protocol | Port |
|---|---|---|
| Players joining | TCP | The one in your address, such as 50000 |
| The game servers | UDP | The range in `server-ports`, such as `"50001-50020"` |

Let both in through the machine's firewall, and forward both on a router in front of it. Each game server takes one port of the range, and up to `max-players` players, so 20 ports with 50 players each is room for 1,000. When every port is in use, a player is told that the game is full for now.

`server-host` is the name or address players reach the machine by. The build fills it in from your address.

## Keep these safe

- **The `save` folder** holds your players' data and accounts. Keep it between updates, and back it up.
- **`game-key/game-key.pem`** proves that your server is your game's. Never share it, or the server's zip.

To update the game, build again, replace the server's folder but keep `save`, and hand out the new client: an older one is told to update.

## Browser players

Add the browser client in the Outputs step. Players then open `https://<your host>:<port>/?join`.

A browser needs a certificate from a public authority for your host name, such as [Let's Encrypt](https://letsencrypt.org)'s. Name its files as `certificate` and `private-key` in `server.toml`. The browser must have WebGPU and WebTransport. It has been tested in Chrome; Firefox and Safari have not been tried.

To try it on your own machine with no certificate, set `plain-http = true` and open `http://localhost:<port>/?join`.

## Several machines

> [!WARNING]
> This has been tested with every part on one computer, and not yet on separate machines.

One machine, the **coordinator**, lets players in. The others, the **hosts**, run the game servers. Choose many machines in the Outputs step, or set `hosting = "agents"`.

1. Copy `server/coordinator` to the coordinator's machine and start it as above. The first start makes `agent-secret` in its `save` folder.
2. Copy `server/host` to each host machine. Put a copy of `agent-secret` in it, beside `server.toml`. Treat it as a password.
3. In each host's `server.toml`, set `server-host` to that machine's own address, and `server-ports`.
4. Start each host.

The coordinator's machine lets in TCP on its port. Each host lets in UDP on its `server-ports`.

Hosts share nothing by default. Give every host the same:

- **`data-url`**, a Postgres database, so that data stores follow players from one machine to another;
- **`redis-url`**, a Redis server, so that `MessagingService` and `MemoryStoreService` reach from one game server to another. A server on one machine needs it for this too.

## Web requests and text filtering

A script's `HttpService` requests reach the internet, but not your server's own machine or network, unless `server.toml` has `http-allow-private = true`. `secrets` there names a file of the keys that scripts may send.

**What players write is not filtered unless you give a filter.** `text-filter` in `server.toml` takes a file of words or the address of a service.

The [full list of flags and details](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/hosting.md) is in the repository.
