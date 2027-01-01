# Hosting a server on another machine

How to run `placewright-server run` on a Linux machine and join it from players on other machines, and how to spread the game servers over several machines with `coordinator` and `agent`. The commands are those of [the `run` command](design/server-executable.md#the-run-command) and [the player](design/rendering.md#the-player); this page is how they fit together across a network.

## Building on Linux

`placewright-server` builds with the workspace's toolchain and a C compiler (`ring` and the bundled SQLite compile C): `cargo build --release -p placewright-server`. It links no renderer and needs no graphics libraries. On a machine with no network, run `cargo vendor` on one that has it, copy the vendored folder and the source across, point `[source.crates-io]` at the folder in `.cargo/config.toml`, and build with `--offline --locked`. Build on the machine's own disk, not a shared Windows folder, which is much slower.

A program built like this starts on systems as new as the one that built it, and may not on older ones. The ones a game ships with are built to [run on old and new distributions](release.md#which-linux-systems): `bash scripts/fill-runtimes.sh --linux` builds the server and the player that way, on Windows or Linux, and puts them among the packager's [runtimes](packager.md#the-runtimes).

## The server output

The packager's [server output](packager.md#the-outputs) is a folder holding the server executables (`placewright-server.exe` for Windows, `placewright-server-linux` for Linux), the server pack, the game key, `server.toml` and `README.txt`; copy it to the server machine and, in it:

```sh
./placewright-server-linux
```

With no arguments it does what `server.toml`'s `command` says, here `run`, and says where players join once it serves; on Windows a double-click on `placewright-server.exe` does the same in a console window, which stays open on an error until Enter is pressed. `./placewright-server-linux run` is the same with flags allowed.

`server.toml` holds the settings below as fields, made from the project's `coordinator` address: the port, every interface, and the host players use. Fill in `server-ports` for a firewall, and `certificate` and `private-key` for browser players, or put the server [behind a proxy](#behind-a-proxy-such-as-cloudflare). A flag given to `run` replaces its field. The client output's `join.toml` names the same address and the game key's public half, so a player opens the client and joins with nothing typed. A client or a browser of another build of the game is refused with words that tell the player to get the current version.

## Starting the server by hand

```sh
placewright-server run <place.rbxl> \
  --listen 0.0.0.0:<coordinator port> \
  --server-bind 0.0.0.0 \
  --server-ports <first port>-<last port> \
  --server-host <host or address players reach the machine by> \
  --save <folder>
```

- `--listen` is the coordinator's HTTPS address. The default, `127.0.0.1:0`, is reachable from this machine only; `0.0.0.0` takes every interface, and a fixed port lets the firewall and the players know it. The line `coordinator https://0.0.0.0:<port>` it writes names the bound address, not the one players use.
- `--server-bind` is the address each game server's UDP socket is bound to, `127.0.0.1` by default; `0.0.0.0` takes every interface.
- `--server-ports` is the range of UDP ports game servers listen on, one port each; a single port is written `N`. Without it each server takes a port the system chooses, a different one each time, which is fine on one machine or a trusted network and is the default for development; behind a firewall or a router's port forwarding, give a range.
- `--server-host` is the host put in each game server's `quic://` address, which the coordinator hands to clients with their ticket. It must be the name or address players reach the machine by. Without it the address carries the bound address, which a client elsewhere cannot use.
- `--save` holds the game's SQLite file, the user records, the game key and, for 14 days, [the log](design/admin-panel.md#the-log). Keep it between runs: the same folder keeps every player the same user, with their passwords' hashes and their logins, and the game key the same.

The log, on standard error, has a line for each game server started and stopped, each ticket given (`user <id> given a ticket to game server <id>`), each user let in and [which way they came](#players-whose-udp-does-not-get-through), and each user who leaves. Ctrl+C or a line `stop` on standard input stops it cleanly.

## Many machines

One machine runs the coordinator alone; each host machine runs an agent that joins it and starts the game servers it is told to. Players reach the coordinator as before, and are sent to a server on whichever machine runs it.

The packager makes both sides with `hosting = "agents"` in the project file: copy `server/coordinator` (or `<Game>-coordinator.zip`) to the coordinator's machine and start `placewright-server` in it with no arguments (`./placewright-server-linux` on Linux, or a double-click on Windows), which runs `coordinator` as its `server.toml` says, then copy `server/host` (or `<Game>-host.zip`) to each host machine, put the coordinator's `save/agent-secret` in it beside `server.toml`, set `server-host` there to that machine's own host, and start it the same way, which runs `agent`. Each folder's `README.txt` says the same. By hand:

On the coordinator's machine:

```sh
placewright-server coordinator <server pack> --listen 0.0.0.0:<coordinator port> --save <folder>
```

The first start makes the agents' secret, `agent-secret` in the save folder (or `--agent-secret <file>`). Copy that file to each host machine over a channel you trust, as you would a password; it is never sent over the network by the server, and the log never shows it.

On each host machine:

```sh
placewright-server agent <server pack> \
  --coordinator https://<coordinator host>:<coordinator port> \
  --game-key <game-key folder or game-key.pub> \
  --agent-secret <copy of agent-secret> \
  --server-bind 0.0.0.0 \
  --server-ports <first port>-<last port> \
  --server-host <host or address players reach this machine by> \
  --save <folder>
```

- The agent trusts the coordinator by the game key, as a player does, and proves it holds the secret by answering a challenge. One with the wrong secret, or of another build, is refused and ends.
- `--max-servers` is the most game servers it runs at once, by default the number of ports in `--server-ports`. A new server goes to the agent running the fewest that has room; a join when every agent is full is refused with `the game is full for now: try again in a moment`. Before any agent has joined, a join is refused with `no machine can host a server of the game yet: try again later`.
- An agent not heard from in 10 seconds, or the fewer that the coordinator's `--agent-timeout` says, is dropped with its servers; an agent that cannot reach its coordinator for as long stops its servers and keeps trying to join again. Stopping the coordinator stops every agent's servers.
- Each host's game servers keep the game's data in their own save folder. For players' data to follow them from one machine to another, give every agent the same `--data-url`, a Postgres database, and the coordinator `--users-url` if more than one coordinator shares the players. The coordinator takes `--data-url` too, for its admin panel to show saved data and purchases.
- Every game server is a process of its own, on one machine as on many, so `MessagingService` and `MemoryStoreService` reach from one game server to another only through Redis: give `run`, or every agent, the same `--redis-url redis://:<password>@<host>:<port>`, or `PLACEWRIGHT_REDIS_URL`. Without it each game server hears only its own messages and reads only its own memory store, and `run` and `agent` warn so at startup. The URL reaches the game servers in their environment, never on a command line, and is never written to the log. The connection is plain, for a Redis server on a private network.
- An agent whose game servers listen on every interface (`--server-bind 0.0.0.0` or `::`) needs `--server-host`, and refuses to start without it.
- Each place of a game has game servers of its own, and players [teleport](design/teleports.md) between them, on whichever machine they run. Give `--server-ports` enough ports for them all, one more than that while a player is on the way to a new one.
- For scripts that make web requests, `--secrets <file>` names the keys they may send, and `--text-filter <address, file or none>` says how what players write is filtered, in place of the built-in words alone: [both in full](design/web-services.md#what-is-outside-the-game). A script reaches the internet but not the server's own machine or network, unless `--http-allow-private` says so. Give them to `run`, or to every agent.
- `server.toml` serves all three commands: each takes the fields that are its flags. An agent's fields are `coordinator`, `agent-secret` and `max-servers`, besides the game servers' `server-bind`, `server-ports`, `server-host`, `data-url`, `redis-url` and `save`.

The coordinator's machine lets in TCP to the coordinator's port; each host machine lets in UDP to its `--server-ports` range, and needs only to reach out to the coordinator.

## Players who log in

A game with [more ways to log in](design/login-screen.md) than Guest Key needs little more of its host. What the developer sets up with Google is [there](design/login-screen.md#what-a-developer-sets-up).

- **Changing the ways.** Edit `login` in the coordinator's `server.toml`, with Google's ids for Google Login, and start the server again. Players keep the client they have, which is told the ways as it starts.
- **Reaching out.** With Steam or Google Login the coordinator's machine must reach `steamcommunity.com`, or `oauth2.googleapis.com` and `www.googleapis.com`, over HTTPS. Agents need not.
- **Google's secret** is `google-client-secret` in `server.toml`, or `PLACEWRIGHT_GOOGLE_CLIENT_SECRET`. Keep it as you keep `game-key.pem`.
- **The page's address.** With Steam Login and browser players, `page-origin` names where players open the page, when that is not the coordinator's own address.
- **Behind a proxy** (`--plain-http`), have it set `X-Forwarded-For`: attempts at a password are counted by the player's address, and without it every player has the proxy's.
- **`users.sqlite`** in the save folder, or the `--users-url` database, holds players' emails. Look after it, and its backups, as personal data. Passwords and logins are there only as hashes.

## The admin panel

[The panel](design/admin-panel.md#turning-it-on) opens once `placewright-server admin set-password` has been run in the server's folder, as the user the server runs as. The site's [page](../../docs/src/admin-panel.md) has it for a host, with nginx and systemd examples that have been run as they stand.

- **Ports:** TCP 50443 on `127.0.0.1`, which `--admin-listen` changes. Reach it with `ssh -L 50443:127.0.0.1:50443 <server>`, and open nothing.
- **Behind a proxy** on the same machine, `--admin-origin` names the public origin, and the proxy sends it `/admin/` and `/v1/admin/` with the request's `Host` and `X-Forwarded-For`.
- **What the server must write:** the save folder; `server.toml`, for Settings to save; and the `--game-key` folder, as `game-key.pub` is written again at each start and a start fails where it cannot be. Under systemd with `ProtectSystem=strict` all three go in `ReadWritePaths=`.
- **With many machines** it is the coordinator's alone. Give that the hosts' `--data-url`, or it shows no saved data and no purchases.

## Taking payments

A game that [sells something](design/purchases.md) has a `payments.toml` in the folder that runs its game servers, which `server.toml`'s `payments` names: the providers and their settings, from the project file, with their secrets. Keep it as private as the game key.

- The game servers reach the providers themselves, over HTTPS on port 443. Nothing comes in, so payments need no port, address or certificate of yours, and the coordinator has no part in them.
- Where the secret is not in the file, it is read from the environment, as `PLACEWRIGHT_PAYPAL_SECRET`.
- With many machines, give every host the same `data-url`: orders are kept there. Without it payments are off.
- Try it in the provider's sandbox, and then with a payment of your own, before any player does. A game server's log says of each payment that failed why.

## Getting the game key to players

The packager makes the game key once, keeps it with the project, puts both halves in the server output's `game-key` folder and the public half in the client's join file. Only `game-key.pub` goes to players; `game-key.pem` never leaves the server machine. Started by hand with no `--game-key` folder, the first `run` on a save folder makes a key there, and a player is given the file or its hex with `--game-key`:

```sh
placewright-player --join https://<host>:<coordinator port> --game-key <game-key.pub>
```

A client accepts a coordinator that holds that key, whatever host name or address it used, so no domain name and no bought certificate is needed. At a domain name it also accepts a certificate from a public authority for that name, unless the game is [locked down](design/http-api.md#whom-a-client-trusts). Any other coordinator is refused with `its certificate does not hold this game's key`, an `https://` address with no key is refused before anything is sent, and `http://` is refused for any host but this machine.

## Ports and protocols

| What | Protocol | Port |
|---|---|---|
| The coordinator's API, and the WebSockets of players whose UDP does not get through | TCP, HTTPS (TLS 1.3) | The `--listen` port, fixed by the host |
| Each game server | UDP, QUIC for native clients and WebTransport (HTTP/3) for browsers, on the same port | One port of the `--server-ports` range; without the flag, one the system chooses |

A player's machine needs only to reach out; nothing comes in to it. The server machine must let in TCP to the coordinator's port and UDP to the whole `--server-ports` range. With `--listen 0.0.0.0:<coordinator port> --server-ports <first port>-<last port>`, open TCP `<coordinator port>` and UDP `<first port>` to `<last port>`, and forward the same on a router in front. The [admin panel](#the-admin-panel) needs nothing let in.

**Sizing.** Each running game server holds one port of the range, and takes up to `--max-players` players, so the range holds as many game servers as may run at once: a range of 20 ports with 50 players to a server serves up to 1000 players. A new server is given the lowest free port; a server's port is free again the moment it exits. A join that needs a new server when every port is in use is refused with `the game is full for now: try again in a moment`, and the coordinator goes on; the next join after a server exits is answered. A port another program holds is skipped, with a warning in the log, and tried only after the others for a minute.

QUIC needs a path that carries UDP packets of 1200 bytes, and a game datagram is at most 1100, so a path whose MTU is smaller than the usual 1500 still carries everything (a WSL2 network's 1360 does).

## Players whose UDP does not get through

A client that cannot reach a game server over UDP within a second plays [over a WebSocket](design/websocket.md) through the coordinator's port instead, by itself. The game is less smooth so, since what is late holds up what is new, so open the UDP ports wherever you can. The coordinator says of each player `joined game server <id> over QUIC` or `over WebSocket`, and warns when most come by WebSocket, naming the ports to open; `--no-quic-warning` turns the warning off. The coordinator's machine carries those players' traffic, both ways, so it needs the bandwidth for it, and must itself reach each game server's UDP port.

To find what is wrong, hold a client to one route: `placewright-player --join ... --route quic` or `--route websocket`, or `?route=` in the page's address.

## Behind a proxy such as Cloudflare

A proxy that carries HTTPS and WebSocket is enough. The [public demos](release.md#the-demos) are hosted so, behind Cloudflare and nginx.

- **The port.** Cloudflare's proxy takes HTTPS on ports 443, 2053, 2083, 2087, 2096 and 8443 alone, so the coordinator's `--listen` port, and the one in the project's `coordinator`, must be one of them.
- **The certificate** players see is the proxy's. Between the proxy and the coordinator, the game key's own certificate does for Cloudflare's "Full" mode; "Full (strict)" needs one the proxy trusts, by `--certificate`.
- **A tunnel or a proxy on the same machine:** `--plain-http --listen 127.0.0.1:<port>`, and the tunnel's public name in the project's `coordinator` as `https://<name>`. It must pass on the `Host` of the request or an `X-Forwarded-Host`; otherwise give the public address as `--page-origin`, or a browser's WebSocket is refused.
- **UDP** does not come through it, so every player comes by WebSocket and `--server-host` with the proxied name leads nowhere; that costs a player a second at their first join. Give `--no-quic-warning`. To have QUIC too, set `--server-host` to a name that is not proxied, which shows the machine's address.
- **Not locked down:** the client must accept the proxy's certificate.
- **Agents** join the coordinator past the proxy if they can (`--coordinator` with its own address), and need a `--server-host` or an address that the coordinator reaches their UDP ports at.
- What asks a visitor to prove they are human must be off for this name: the client is not a browser.

## Browser players

A browser player loads the browser client's page and joins through the same coordinator and the same game server ports as a native client; nothing else needs opening.

- **The page.** `--web-root <folder>` makes the coordinator serve the browser client's files beside its API, so the page and the API share one origin: the folder `scripts/build-web.sh` writes, `<target>/web`. Players open `https://<host>:<coordinator port>/`. The client pack goes in that folder as `pack`, where the page looks for images by default; `?pack=<url>` names another. A browser loads it only from a secure origin: over HTTPS with a certificate from a public authority for the host name players use, given with `--certificate` and `--private-key` or by a proxy in front, since the game key's own certificate is trusted only by native clients. The same certificate serves both kinds of player, unless the game is locked down; or, for development on one machine, over `--plain-http` at `http://localhost:<port>/` or `http://127.0.0.1:<port>/`.
- **The game servers.** A browser reaches a game server at the same address a native client does, over WebTransport, and trusts it by the certificate hash in that address. Its certificate lives 10 days and is renewed every 7; the coordinator always hands out the current address, and players already in a game keep their connection.
- **UDP.** WebTransport runs over UDP. A browser player whose network lets none out, or whose browser has no WebTransport, plays over a [WebSocket](#players-whose-udp-does-not-get-through), as a native one does.

## Running the server under WSL2

On Windows, the server can run in a WSL2 distribution. With WSL2's default network, the distribution has its own address, which `hostname -I` gives inside it; the Windows machine itself reaches the coordinator and the game servers at that address, so it serves as `--server-host`. Other machines cannot reach that address: they need WSL's mirrored networking, or the Windows machine forwarding the ports to it. A process the WSL command started is stopped when that command ends, so run `run` in the foreground of a session that stays open.
