# Selling things

What your game sells for Robux on Roblox, it can sell for real money here. Your scripts stay the same: `MarketplaceService`'s prompts, `ProcessReceipt`, `UserOwnsGamePassAsync` and `GetProductInfo` work for developer products and game passes. Players pay through PayPal on a computer and in a browser, and through Google Play in a game on [Android](android.md). The money goes to your account with them.

> [!WARNING]
> **Payments have not been tried with PayPal's real service yet, and with Google Play's only in a single-player game with Google's test cards.** Test in PayPal's sandbox and with a Google Play licence tester, then with a payment of your own, before any player pays.

A price is its price in Robux times what you say one Robux is worth: at the default, 0.01 USD, 300 Robux is $3.00. On Android, players see Google Play's own price in their currency.

| You choose | Windows, Linux, browser | Android |
|---|---|---|
| PayPal | PayPal | Nothing can be bought |
| Google Play | Nothing can be bought | Google Play |
| Both | PayPal | Google Play |

What a player of a hosted game buys on one is theirs on the others.

## Setting up

If your scripts sell something, the wizard has a **Purchases** step. It lists the products and passes it found, and leads you through each service:

1. **PayPal.** Make an app at [developer.paypal.com](https://developer.paypal.com), and paste its client id and secret.
2. **Names and prices from Roblox.** Fetch them with an API key that has `developer-product:read` and `game-pass:read`, or type them.
3. **A relay, for the single-player game only.** With no server of yours to hold the secret, a small program on Cloudflare or Deno Deploy takes the payments. The wizard deploys it to your own account there.
4. **Google Play, if you choose it.** See below.

An item with no price is not for sale. If the single-player game should sell nothing, say so in the same step.

### Google Play

The wizard's **Android** step leads you through this, in this order:

1. Make the app in the [Play Console](https://play.google.com/console), with a [payments profile](https://support.google.com/googleplay/android-developer/answer/3092739). Once linked it cannot be changed, and if your account is a person's, Google shows your full address to players.
2. Build, and [upload the bundle](android.md#publish-on-google-play) to internal testing. Google lets you make products only after that.
3. Make the [keys](#the-keys).
4. Send your products and passes to Google Play. Your prices are starting prices there: change them in the Play Console afterwards.

#### The keys

A service account is a login for a program. You make it in Google Cloud, and give it its rights in the Play Console, under **Users and permissions**. Choose **Apply** there and then save the page: **Apply** alone keeps nothing.

| Key | For | Its rights |
|---|---|---|
| Of an account for the wizard | Uploading your game and making your products in Google Play. It stays on your computer | **Admin (all permissions)**, for this app. Google takes products from no account with less |
| Of another account, for your server | A hosted game: seeing that a purchase was paid | **View financial data** and **Manage orders and subscriptions**, and no more |
| The app's licence key | The single-player game. It is no secret | It is on the app's **Monetization setup** page |

Never give your server the first key: whoever got into the server could publish updates and change prices. An Admin can also invite people to your developer account, so keep that file as you keep a password. You can delete the key in Google Cloud when you no longer need it.

#### Try it

Add your Google account under **License testing** in the Play Console: choose **Manage account**, **Play apps settings** and **Monetization settings**. A [licence tester](https://developer.android.com/google/play/billing/test) pays with test cards that take no money, and can buy in an APK you installed yourself. **Nobody else can buy in an APK**: players must install the game from Google Play.

Make no promo codes for the products and do not feature them in the store. Such a purchase belongs to no player the game knows, so it gives nothing, and Google pays it back.

## Good to know

- A hosted game's server gives what was bought only after PayPal or Google says that it was paid, never on the client's word.
- What was bought in the **single-player game** is in the player's save alone. A lost save loses it.
- A **guest** who loses their key loses what they bought. Offer another [way to log in](login.md) in a game that sells.
- A payment that takes time, as one in cash through Google Play, is given when it is paid, also if the player is away meanwhile.
- A refund takes nothing back in the game.
- A hosted game's [admin panel](admin-panel.md) lists what was sold, and what was paid for and not yet given.
- Subscriptions, Premium and Roblox's own catalogue items are not sold.
- On [several machines](hosting.md#several-machines), payments need a shared database, `data-url`.
- You are the seller. Tax, refunds and consumer law are yours to see to.

The secrets, PayPal's and your server's key to Google Play, are kept in Windows' Credential Manager and in the server's `payments.toml`, and nowhere else. The wizard's own key to Google Play is in the Credential Manager alone. Keep `payments.toml` as private as the game key.
