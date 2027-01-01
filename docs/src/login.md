# How players log in

Choose one or more ways, in the wizard's Game step or under [`[login]`](project-file.md#login). They work the same in a hosted game and in the single-player one. Each is an account of its own: someone who logs in two ways is two players.

| Way | The player | You need |
|---|---|---|
| Guest Key, the default | Gives nothing. A key kept on their computer says who they are | Nothing |
| Steam Login | Logs in on Steam's page, in their browser. On Android the game comes back by itself after | Nothing |
| Google Login | Logs in on Google's page, in their browser. On Android they pick one of the phone's Google accounts over the game | Google clients, below |
| Email/Password | Registers an email, a name and a password with your game | Nothing |

- With Guest Key alone there is no login screen.
- Steam refuses a login in a browser that comes back to your own machine at the default port, with a page that says "Access Denied". To try Steam Login in the browser client on your own machine, give the game's address another port, such as `http://127.0.0.1:8080` in place of `http://127.0.0.1`. The build and the server warn you. The desktop client, and an address other machines reach, are not affected.
- A guest who moves to another computer, or loses the key, is a new player.
- No email is ever sent, so addresses are not checked and a forgotten password cannot be reset.
- With Steam, Google or email, your server holds players' personal data. Look after it, and follow the laws on it where you and your players are. Players can [delete their account](deleting-accounts.md) themselves.

> [!NOTE]
> Log in once with a real account in each way you offer, on each system you make the game for, before you hand it out. See [Before you release](what-works.md#before-you-release).

## Changing it later

A server's ways to log in are settings in its `server.toml`. Edit them there or in the [admin panel](admin-panel.md), and start the server again: you need no new build, and players keep the client they have.

```toml
login = ["guest", "email"]   # any of "guest", "steam", "google" and "email"
```

Google Login also needs `google-client`, `google-client-secret` and, for players in a browser or on Android, `google-web-client`, which are beside it in the file.

- A player who is already logged in stays logged in when you turn their way off, until they log off or have not played for 30 days. A guest does not.
- An account belongs to its way. Turn a way off and its players cannot log in to that account again until you turn it back on.
- Building again writes a new `server.toml` from your project, so make the change in the project too.
- The single-player game has the ways it was built with.

## Setting up Google Login

For a game made for Android, the wizard's **Android** step leads you through this. Otherwise, in the [Google Cloud console](https://console.cloud.google.com/):

1. Make a project, and fill in the branding and audience of Google Auth Platform. While the app is in testing, only the test users you list can log in, so publish it when you are ready.
2. Make a client of the type **Desktop app**. Its id is `google-client`, and its secret is `google-client-secret`.
3. For the browser client and for Android, make a second one of the type **Web application**. Its id is `google-web-client`. For the browser client, give it your game's address, such as `https://play.example.com:50000/`, as an authorised redirect URI. If you have a server, give it the same with `delete-account` after it too, as `https://play.example.com:50000/delete-account`: it is the page where players [delete their account](deleting-accounts.md).
4. For Android, [register each app](#for-android) too.

Make them all in one project of Google Cloud: then one Google account is the same player in the desktop client, the browser and on Android.

### For Android

Google lets an app log players in only if it knows the app's id and the key the app is signed with. In the same project, make a client of the type **Android** for each pair:

| The player has | App id | SHA-1 |
|---|---|---|
| Your APK | `client-app-id` or `standalone-app-id` of [`[android]`](project-file.md#android) | Your key's |
| The game from Google Play | The same | Play's, and there may be more than one |

1. Build for Android once, so that your key is made.
2. Run `placewright-cli check placewright.toml`. It shows each app id and your key's SHA-1. The wizard's **Android** step has them too, with a **Copy** button for each line and a tick for each client.
3. Make the Android client: choose **Android** as its type, paste the app id as the package name, and paste the SHA-1.
4. If the game is on Google Play, open **Play app signing** in the [Play Console](https://play.google.com/console) and make another Android client for each SHA-1 it shows under the app signing key.

The ids of the Android clients go nowhere: only `google-web-client` is in your project. A new client may take some minutes to work, and up to some hours.

If something is missing, the player is told so and can log in another way:

- **No Google button on Android:** `google-web-client` is not set. `check` and the wizard say so as well.
- **"Google does not let this app log you in":** the app id or the SHA-1 is not registered, or is in another project than the web client.
- **"Google Login needs Google Play services":** the device has none, as an Amazon Fire tablet.

Leave yourself another way to log in, such as Guest Key, for devices without Google's services.

The secret is written in the project file and in the server's `server.toml`, so keep both out of public repositories.

The Steam and Google buttons are those companies' brands. If your game shows one, their terms apply to you.
