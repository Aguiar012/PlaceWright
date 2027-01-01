# Logging in

Part of the [headless core design](../core-design.md): the ways a player may log in to a game, the screen they do it on, the trip to Steam's or Google's page, the login kept between runs, and logging off. The identity role behind it, which decides who the player is, is in [identity](identity.md).

## The ways

A game's developer chooses one or more in [`[login]`](../packager.md#the-project-file), or on the [wizard's](../wizard.md) Game step. Guest Key alone is what a game has when nothing is said.

| Way | The player | Is known by |
|---|---|---|
| Guest Key | Gives nothing | The [key](identity.md) kept on their machine |
| Steam Login | Logs in on Steam's own page, in their browser | Their SteamID64 |
| Google Login | Logs in on Google's own page, in their browser; on Android picks an account of the phone's | The `sub` of Google's ID token, the same for every client of one Google Cloud project |
| Email/Password | Registers an email, a user name and a password with the game, then logs in with them | The email, in lower case |

- Each way is a user of its own: one person who logs in by two of them is two players.
- `Name` and `DisplayName` are Steam's name for them, Google's, or the user name they registered; they are not unique. A provider's name is asked for at each login and kept up with, cut at 50 characters. Without one the player is `Player<id>`. A guest is `Guest<id>`.
- No email is ever sent, so nobody checks that an address is the player's, and a forgotten password cannot be reset.

A hosted game's ways are a setting of its server, `login` in [`server.toml`](server-executable.md#the-config-file), beside `google-client`, `google-client-secret` and `google-web-client`. The packager writes there what the project chose, and the host may change it and start the server again: the game needs no new build and players no new client. What the settings leave out is as the server pack's index says in its [`login` line](../packs.md#the-index). The single-player game, and one that takes in friends, has the ways of its own pack. A place file, or a run with no pack, has guests alone unless a flag says more.

**A client is told the ways.** It asks its coordinator for them (`LoginAsk::Ways`, answered from `Identity::ways`) before anything else, each time it starts, in the browser too; its own pack holds none. The answer carries Google's client ids and never the secret, and with them whether the host has turned the [chat](chat.md#a-game-without-a-chat) on or off. A server that could let some player in by no way at all refuses to start: with no way named, with Google Login and no `google-client`, or serving a page with Google Login alone and no `google-web-client`.

## The screen

A game with any way but Guest Key shows it once the loading screen has read the game's files; after it the loading screen comes back while the game is joined. With Guest Key alone there is no screen. It offers what the game has and nothing else, from the top: the email and the password, with **Login** and **Register**; Steam's button; Google's; and **Play as guest**. **Register** shows a box for the user name too, and **Back**. What went wrong is said above the boxes.

It is the same in the single-player game, whose [roles](roles.md#the-players-wiring) hold the same identity role in the player's own process, with its records in the save folder. Every check is made there, so a player who changes the files of their own copy can be whoever they like in it.

The native player draws it with `egui`, as the [loading screen](loading-screen.md#drawing) (`screens/login.rs`); Tab, Shift+Tab, Enter, copy, cut and paste work. Enter with no password typed yet goes on to the next box. `session/login.rs` is what it does and `window/login.rs` when. An input method (IME) does not compose in its boxes. In a hidden run it opens no browser, and recorded input lines that start `login ` are for it.

**The providers' buttons** are the images Steam and Google give out for this, as they are, in `assets/signin`; [where each is from and its terms](../../../assets/signin/SOURCES.md). They are compiled into the player, and `scripts/build-web.sh` puts them beside the page. The rest is drawn in the engine's own style.

## The trip to a provider

`placewright_login::pages::Trip` makes the address of the provider's page and reads what comes back. Each trip carries a challenge of the identity role's, 32 random bytes that are good for one login within 10 minutes; an answer that does not carry it is not taken.

**In the native player** the page opens in the player's own browser (`machine/pages.rs`), and comes back to a port the player listens on at `127.0.0.1` for this trip alone, which answers with words that say to go back to the game. The player waits 5 minutes, and can cancel.

- **Steam** is OpenID 2.0. The fields that come back go to the identity role, which asks Steam to confirm them.
- **Google** is OpenID Connect: an authorization code with a proof key (PKCE, S256), which the identity role gives to Google for the ID token.

**In a browser** the page itself goes to the provider's and comes back, the trip waiting in the tab's `sessionStorage`. Google is asked for the ID token itself (`response_type=id_token`), since a page can keep no secret, under a client id of its own; without `google-web-client` the page has no Google button. The [phone's picker](#the-phones-picker) makes no such trip. A page shown inside another site's frame offers a link to itself in a tab of its own instead, since neither provider shows its page in a frame.

### The browser on a phone

On Android the page opens in the browser the player has chosen, as a tab over the app where the browser can do that, and the app comes back by itself when the answer is there. Nothing has to be set up by the developer.

- **The answer comes to `127.0.0.1`**, as on a computer, and to no address of the app's own. Another app may claim such an address (`mygame://`) for itself and take the answer, and proving an `https://` one needs a site of the developer's. A port that is being listened on is nobody else's.
- **A made-up answer is worth nothing.** Any app on the phone can ask that port. Without the trip's challenge it is not taken, and with it Steam is asked whether it is true.
- **Who is given the page** is asked for with an address that is nobody's, so an app that claims the provider's addresses does not get it.
- **Coming back** closes the tab and has the app in front. Where the system does not allow that, the last page has a link, **Back to the game**, which names this app by its id and carries nothing.
- **The app runs on behind the browser,** by `LoginService`, a foreground service from the page's opening to its answer. Without one Android freezes the app, on a Galaxy A54 after 54 to 70 seconds, and the answer is lost. It is of the kind `shortService`, which Android ends after 3 minutes and Google Play [wants no declaration for](https://support.google.com/googleplay/android-developer/answer/16559646). Its notification is seen before Android 13 alone: the app does not ask to send any. If Android has ended the app, the player logs in again.
- **PayPal's page is never opened** (`PAYS_ON_PAGES`), whatever a server says, as Google Play allows an app [its own billing alone](../android.md#purchases).

`Pages.java` is the system's side. **Proposed:** the way back, and the service.

### The phone's picker

For Google there is no page on Android: [the system's picker](../android.md#google-logins-picker) opens over the login screen, which says "Choose a Google account." and has **Cancel**. `Picker` in `machine/google.rs` is the way to it, `None` on a computer, and a stand-in takes its place in the tests. What it gives goes to the identity role as `SignIn::GoogleToken`, as a page's does.

As on a page, there is no Google button without `google-web-client`. If that leaves no way to log in, the screen says so. When nobody is picked, the screen is back with every way on it and these words:

| Why | What the player is told |
|---|---|
| The picker was put away, or 5 minutes went by | The sign-in was not finished. |
| No Google account on the phone | There is none to log in with; add one in the settings, or log in another way |
| No Google Play services, or too old | Google Login needs them; log in another way |
| The app id, the key or the web client is not known to Google | Google does not let this app log you in; its developer has to register it |
| Anything else | Google could not log you in, with Google's number for it |

Google has no one sign for an app it does not know: number 28444, its words "developer console", and "Account reauth failed" are taken for it. It may also say that the player cancelled, which cannot be told apart.

**Logoff** has the system forget who was picked, so the next login asks again.

**Proposed:** the button flow, which shows every account at each login; the words; and no button without a web client.

## The kept login

A login is kept so that the player logs in once. The next start uses it and shows no screen. For an account it is the session's token; for a guest only that Guest was chosen, since the guest key is kept already.

| Where | As |
|---|---|
| Native, the game played here | `login.key` in the save folder, protected as [`guest.key`](identity.md) is: wrapped with DPAPI for the Windows user, or mode 600 elsewhere |
| Native, a coordinator elsewhere | `login-<address or fingerprint>.key` there, one for each coordinator, so that none is sent another's token |
| A browser | `localStorage`, an item for each coordinator |

A kept login that cannot be read is no error: the player logs in again. One the coordinator says has ended is forgotten, and the screen shows. A guest's is taken only while the game still has Guest Key. An account's goes on when its way is turned off, until it is logged off or runs out, as a [session](identity.md#accounts) does.

## Logging off

A game with a login screen has **Logoff** in the [core menu](core-menu.md), in the last of its rows, beside the player's name. It forgets the kept login, ends the session with the identity role, leaves the game server and shows the login screen. It leaves the guest key, so a guest who logs off and chooses guest again is the same guest. A game that hides the core menu has no way to log off.

## Deleting the account

**Delete account** is beside Logoff, and in its place in a hosted game with no login screen, where the row says **Playing as**. It leaves the game and shows this screen with what is lost, that it cannot be undone, and the ways to log in. Logging in there as the same player [deletes the account](account-deletion.md), and **Keep my account** goes back to the game. A guest has a button for it in place of a login, since the device's key is the proof. Another account's login is logged off again and refused with words. Afterwards the kept login is gone from the device. A guest's key stays, and is a new guest's if they play again.

In a browser a guest does this over the page, and an account is sent to the [server's own page](account-deletion.md#the-page), as logging in with Steam or Google leaves the game's page in any case.

## What a developer sets up

**Steam:** nothing. No app id and no key is needed. A server whose browser page is opened at another address than the coordinator's needs that address as [`page-origin`](server-executable.md#the-run-command), which the packager writes for every game with a browser client, so that Steam can be turned on later.

Steam's site answers "Access Denied" to a login that would come back to the player's own machine (`localhost`, `127.x`, `::1`) at the default port, 80 or 443 by its scheme; any other port there does, and so does any other machine. `Logins::steam_refuses(page)` tells such an address, and a game with Steam Login and a browser client at one is warned of and built: by the wizard on its Outputs and Game steps, by `check` and at the end of `build`, and by the server as it starts, which goes by `page-origin` and else by where it listens. The desktop client comes back to a port of its own and is not affected.

**Google**, in the Google Cloud console:

1. Make a project, and fill in Google Auth Platform's branding and audience. The scopes used are `openid` and `profile`. While the app is in testing only the test users listed can log in; publish it for everyone.
2. Make a client of the type **Desktop app**. Its id is `google-client`, and its secret `google-client-secret`. Google asks a desktop app for its secret and does not count on it staying one. The hosted game keeps it in `server.toml` alone. The single-player game has to have it in its own files. Keep a project file that holds it out of a public repository.
3. For the browser client and for Android, make a second client of the type **Web application**. For the browser client give it the address of the game's page, without its query, as an authorised redirect URI, as `https://play.example.com:50000/`. For a hosted game give it the same with `delete-account` after it too, for the [page where an account is deleted](account-deletion.md#the-page). Its id is `google-web-client`. It needs no secret.
4. For Android, make a client of the type **Android** for each app id with each key that signs it: the developer's own, and each that Google Play shows under Play app signing. It takes the app id as the package name, and the key's SHA-1. Its id goes nowhere, but Google gives a token for the web client only to an app that has one in the same project.

`check`, and the wizard's [Android step](../wizard.md#android), which has the lines to copy and a tick for each client, say what is to be made for Android (`Project::google_login_on_android`): the web client first, and then the Android clients with the app ids and the key's SHA-1. Nothing can tell whether it was done. A project for Android with Google Login as its only way and no `google-web-client` is refused, as one for browsers is.

## Tests

`crates/identity/tests/accounts.rs` logs in by each way through the identity role with stand-ins for Steam and Google; `crates/server/tests/login.rs` registers, joins and logs off over HTTPS with a server process, then starts it again with other ways for the same client; and the player's `tests/all/login.rs` plays a packaged game hidden through registering, a kept login, Logoff, a wrong password and a guest. `crates/server/tests/browser/login.mjs`, which `scripts/browser-check.sh` runs, does the same in headless Chrome, with a trip to each provider that comes back unfinished. No test reaches Steam or Google or opens a browser, so neither has been tried against the real pages.

**Proposed:** the names of the server's fields, and that a client asks for the ways at each start; Logoff in a row of its own in the core menu; the kept login's files, one for each coordinator; the 5 and 10 minutes; the browser's implicit flow for Google and its own client id; no Google button without one; the button's words "Play as guest"; the 50 characters of a name; `Player<id>`.
