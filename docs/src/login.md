# How players log in

Choose one or more ways, in the wizard's Game step or under [`[login]`](project-file.md#login). They work the same in a hosted game and in the single-player one. Each is an account of its own: someone who logs in two ways is two players.

| Way | The player | You need |
|---|---|---|
| Guest Key, the default | Gives nothing. A key kept on their computer says who they are | Nothing |
| Steam Login | Logs in on Steam's page, in their browser | Nothing |
| Google Login | Logs in on Google's page, in their browser | A Google client, below |
| Email/Password | Registers an email, a name and a password with your game | Nothing |

- With Guest Key alone there is no login screen.
- Steam refuses a login in a browser that comes back to your own machine at the default port, with a page that says "Access Denied". To try Steam Login in the browser client on your own machine, give the game's address another port, such as `http://127.0.0.1:8080` in place of `http://127.0.0.1`. The build and the server warn you. The desktop client, and an address other machines reach, are not affected.
- A guest who moves to another computer, or loses the key, is a new player.
- No email is ever sent, so addresses are not checked and a forgotten password cannot be reset.
- With Steam, Google or email, your server holds players' personal data. Look after it, and follow the laws on it where you and your players are.

> [!WARNING]
> Steam and Google Login have been tested only against stand-ins for their services. Try them yourself before you rely on them.

## Changing it later

A server's ways to log in are settings in its `server.toml`. Edit them there or in the [admin panel](admin-panel.md), and start the server again: you need no new build, and players keep the client they have.

```toml
login = ["guest", "email"]   # any of "guest", "steam", "google" and "email"
```

Google Login also needs `google-client`, `google-client-secret` and, for the browser client, `google-web-client`, which are beside it in the file.

- A player who is already logged in stays logged in when you turn their way off, until they log off or have not played for 30 days. A guest does not.
- An account belongs to its way. Turn a way off and its players cannot log in to that account again until you turn it back on.
- Building again writes a new `server.toml` from your project, so make the change in the project too.
- The single-player game has the ways it was built with.

## Setting up Google Login

In the [Google Cloud console](https://console.cloud.google.com/):

1. Make a project, and fill in the branding and audience of Google Auth Platform. While the app is in testing, only the test users you list can log in, so publish it when you are ready.
2. Make a client of the type **Desktop app**. Its id is `google-client`, and its secret is `google-client-secret`.
3. For the browser client, make a second one of the type **Web application**. Give your game's address, such as `https://play.example.com:50000/`, as an authorised redirect URI. Its id is `google-web-client`.

The secret is written in the project file and in the server's `server.toml`, so keep both out of public repositories.

The Steam and Google buttons are those companies' brands. If your game shows one, their terms apply to you.
