# The admin panel

The admin panel is a web page from which you watch and run a game that you [host](hosting.md). It shows who is playing, how the servers are doing and what was sold. From it you kick and ban players, start and stop game servers, change settings, edit saved data and restart the game. One panel covers the whole game, on however many machines it runs. It works on a phone too.

**[Try the admin panel](https://placewright.dev/admin-demo/)** with a made-up game. It runs in your browser alone, so you can kick, ban, stop and change whatever you like.

![The panel's Overview: the players of the last day, today's figures and the game servers](images/admin-overview.png)

## Turn it on

There is no password at first, and the panel does not open until you set one. On the server's machine, in the server's folder:

```sh
./placewright-server-linux admin set-password      # on Linux
.\placewright-server.exe admin set-password        # on Windows
```

It asks for a user name and a password of at least 14 characters. The game may be running: the panel opens within a second.

- **Run it as the user the server runs as,** or the server may not be able to read what it writes. For a [service](#file-permissions) that is `sudo -u mygame /opt/mygame/placewright-server-linux admin set-password`.
- **From another folder,** add `--config <server.toml>`, or `--save <folder>` with the game's save folder.
- **On several machines,** run it on the coordinator's. The hosts have no panel.

To have no panel at all, untick **Admin panel** in the wizard's Outputs step, or set `admin-panel = false` in `server.toml`. The port is there too, and is 50443 unless you change it. Two games on one machine need two ports.

## Open it

The panel listens on the server's own machine alone, so nobody else can reach it. Where the server is your own computer, open <http://localhost:50443>.

### Over SSH

This opens nothing to the internet, and is the safest way to reach a server elsewhere. On your own computer, run:

```sh
ssh -L 50443:127.0.0.1:50443 <server>
```

`<server>` is what you usually give `ssh`, such as `me@play.example.com`. Leave it running, and open <http://localhost:50443>.

### Behind a proxy

A proxy on the same machine can give the panel a public address with HTTPS. Leave `admin-listen` as it is, and name the address in `server.toml`:

```toml
admin-origin = "https://admin.example.com"
```

Start the server again, and have the proxy send it `/admin/` and `/v1/admin/`. With nginx:

```nginx
server {
    listen 443 ssl;
    server_name admin.example.com;
    ssl_certificate     /etc/letsencrypt/live/admin.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/admin.example.com/privkey.pem;

    location /admin/ {
        proxy_pass http://127.0.0.1:50443;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    }
    location /v1/admin/ {
        proxy_pass http://127.0.0.1:50443;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    }
}
```

Then open `https://admin.example.com/admin/`. SSH still works beside it.

- **Give the panel a name of its own.** You can put the two routes on the game's name instead, beside the game. The game's page and the panel then share an origin, so a browser keeps them less apart, and a fault in one could reach the other.
- **Keep `X-Forwarded-For`.** Wrong passwords are counted by address. Without it everyone has the proxy's, and a stranger's guesses make you wait too. With Cloudflare in front of nginx, set up nginx's `real_ip` module for the same reason.
- **Allow only your own addresses,** if they stay the same, on the Admin access screen.

### On the network

With no proxy and no SSH, set `admin-listen = "0.0.0.0:50443"`, start the server again and let that TCP port in. Open `https://<its IP address>:50443`. To open it by a name, set `admin-origin` to that, as `"https://play.example.com:50443"`. The panel speaks only HTTPS there. It uses the `certificate` in `server.toml`, or else one made from your game key, which your browser warns about.

## The screens

| Screen | What it is for |
|---|---|
| **Overview** | What is wrong, if anything; players over the last day; today's joins, crashes and sales; the servers and machines. Send everyone an announcement, or restart the game |
| **Game servers** | Each server's players, speed and memory. Start one, stop one, or drain it: it takes nobody new and stops once it is empty |
| **Players** | Who is playing, everyone who ever has, and who is banned. Kick a player, or ban them for an hour up to for good. [Delete an account](deleting-accounts.md), and see who was deleted |
| **Performance** | Processor, memory, network and server speed, over an hour, a day or a week |
| **Log** | What the server and your scripts write, by level, by writer or by words |
| **Purchases** | What was sold, and what was paid for and not yet given. Refunds are made with the payment provider |
| **Player data** | What your data stores hold for a player. Edit an entry, put back an older version, or erase an entry for good |
| **Settings** | The settings in `server.toml`, each with when a change takes effect |
| **Admin access** | Who is signed in, who tried, and what was done. Change the user name, the password, the limits and the addresses allowed |

![The Players screen, with one player chosen](images/admin-players.png)

- **Edit saved data while the player is away.** If they are playing, the game may save over your edit. The panel warns you, and can kick them first.
- **An edit never writes over a newer save.** If the game saved meanwhile, you are shown the new value.
- The password is asked for again before a restart, an edit of saved data, deleting an account, erasing an entry, and a change to who can sign in.

## When a change takes effect

| Change | When |
|---|---|
| Kicks, bans, announcements, saved data, Admin access, the QUIC warning | At once |
| Players to a server | For game servers started after it |
| Every other setting | When the game restarts |

**Restart game** is on Overview and Settings. Choose how long to warn players first; they are told again as the time runs out. Everyone is then disconnected, and may join again once the game is back. You stay signed in.

If the game cannot start with the new settings, it goes back to the ones before by itself, and Settings says what was wrong.

Secrets, certificates, databases and folders are changed in `server.toml` on the server alone. Your comments in the file are kept. A new build writes a new `server.toml`, so make lasting changes in your project too.

## File permissions

The user the server runs as must be able to write the save folder, and to read the rest. For the Settings screen it must be able to write `server.toml` too. If it cannot, Settings says so and changes nothing; the rest of the panel works.

On Linux with systemd, for a server in `/opt/mygame`:

```sh
sudo useradd --system mygame
sudo mkdir -p /opt/mygame/save
sudo chown -R root:mygame /opt/mygame
sudo chmod -R g+rX,o-rwx /opt/mygame
sudo chmod 660 /opt/mygame/server.toml
sudo chown -R mygame:mygame /opt/mygame/save
```

`/etc/systemd/system/mygame.service`:

```ini
[Unit]
Description=My Game's server
Wants=network-online.target
After=network-online.target

[Service]
User=mygame
WorkingDirectory=/opt/mygame
ExecStart=/opt/mygame/placewright-server-linux
# The addresses it starts with are in colour: journalctl -o cat shows it.
Environment=CLICOLOR_FORCE=1
Restart=on-failure
NoNewPrivileges=yes
ProtectHome=yes
ProtectSystem=strict
ReadWritePaths=/opt/mygame/save /opt/mygame/server.toml

[Install]
WantedBy=multi-user.target
```

Then start it, and set the password:

```sh
sudo systemctl enable --now mygame
sudo -u mygame /opt/mygame/placewright-server-linux admin set-password
```

## If you cannot get in

- **You forgot the password.** Run `admin set-password` again. It ends every session.
- **Your address is not allowed.** `./placewright-server-linux admin allow-any-address` lets every address in again. Run it as you run `set-password`.
- **You must wait.** Five wrong passwords make an address wait 15 minutes, and twice as long each time after. Another address, such as one over SSH, need not wait.

## What it keeps

All of it is in the save folder. Players, bans and sales are in your database instead, where you use one.

| What | For how long |
|---|---|
| The log, in `log` | 14 days, or 500 MB |
| The charts' figures | 7 days |
| Sign-ins, and what was done in the panel | 90 days |
| Sales | 2 years |
| Players, and bans until they end or are lifted | For good, or until [the account is deleted](deleting-accounts.md#what-is-kept-and-why) |

The log holds what your scripts print, so print nothing there that should stay private. Older versions of saved data are your data stores' own.

## Limits

- **There is one admin.** Everyone you give the password to is the same user.
- **Banning a guest by their key does not hold:** they can make a new one. You can ban the address they came from too, for 30 days at most, which shuts out everyone behind that address. Behind a proxy that does not pass on players' addresses, that is everyone.
- **On several machines,** saved data and purchases need [one database](hosting.md#several-machines) that every host shares, named as `data-url` on the coordinator too. Without it those screens stay empty and say why.
- **Sales made with PlaceWright 0.1.2 or older** are not known.
