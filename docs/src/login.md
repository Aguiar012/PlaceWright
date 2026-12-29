# How players log in

Choose one or more ways, in the wizard's Game step or under [`[login]`](project-file.md#login). They work the same in a hosted game and in the single-player one. Each is an account of its own: someone who logs in two ways is two players.

| Way | The player | You need |
|---|---|---|
| Guest Key, the default | Gives nothing. A key kept on their computer says who they are | Nothing |
| Steam Login | Logs in on Steam's page, in their browser | Nothing |
| Google Login | Logs in on Google's page, in their browser | A Google client, below |
| Email/Password | Registers an email, a name and a password with your game | Nothing |

- With Guest Key alone there is no login screen.
- A guest who moves to another computer, or loses the key, is a new player.
- No email is ever sent, so addresses are not checked and a forgotten password cannot be reset.
- With Steam, Google or email, your server holds players' personal data. Look after it, and follow the laws on it where you and your players are.

> [!WARNING]
> Steam and Google Login have been tested only against stand-ins for their services. Try them yourself before you rely on them.

## Setting up Google Login

In the [Google Cloud console](https://console.cloud.google.com/):

1. Make a project, and fill in the branding and audience of Google Auth Platform. While the app is in testing, only the test users you list can log in, so publish it when you are ready.
2. Make a client of the type **Desktop app**. Its id is `google-client`, and its secret is `google-client-secret`.
3. For the browser client, make a second one of the type **Web application**. Give your game's address, such as `https://play.example.com:50000/`, as an authorised redirect URI. Its id is `google-web-client`.

The secret is written in the project file, so keep that file out of public repositories.

The Steam and Google buttons are those companies' brands. If your game shows one, their terms apply to you.
