# Android

How a game is built for Android phones and tablets: the single-player game and the client, as an APK and for Google Play. Of it are built [who a player pays through](#purchases), Google Play's billing but for the app's half, and the crate that [makes the two outputs](design/android-outputs.md) from a template, which the packager does not call yet; the slices are in [the roadmap](roadmap.md#m11-android-xl).

**Proposed:** everything in this doc but these, which are decided:

- The single-player game and the client are made for Android. The server is not, but for the one inside the single-player game.
- A game can be published on Google Play, so the packager makes what Play takes as well as an APK to install directly.
- The developer needs no compiler and no Android tools, as [for every platform](project-overview.md#how-a-developer-uses-it).
- Google Login on Android is Google's own account picker, not a page in the browser.
- On Android a game sells through Google Play Billing alone, and elsewhere never through it: see [purchases](#purchases). The first release with Android has it.
- On Android the price shown is Google Play's own for the product, in the player's currency.
- The wizard warns and explains where the payment providers chosen leave players of a chosen output unable to buy.

## Section map

1. [Devices](#devices)
2. [The outputs](#the-outputs)
3. [The player](#the-player)
4. [Login](#login)
5. [Purchases](#purchases)
6. [Risks](#risks)
7. [What the owner does](#what-the-owner-does)

## Devices

Android 10 (API 29) or newer on 64-bit ARM. By [Google's figures](https://composables.com/android-distribution-chart.md) 93.9% of active devices have Android 10 or newer; that counts no processors. An x86-64 build is for the emulator in tests and is not shipped. The app targets the API level that [Play asks of new apps](https://support.google.com/googleplay/android-developer/answer/11926878?hl=en), 36.

Left out: 32-bit devices and Chromebooks with x86 processors. A device without Google's services, such as an Amazon Fire tablet, plays the game but has no Google Login and no purchases.

## The outputs

| | APK | AAB |
|---|---|---|
| For | Installing directly, and testing | Uploading to Google Play |
| The pack | Stored uncompressed in the APK and read where it lies, as an attached pack is | In the bundle; one too large for the app's own module is split into asset packs |

- **One runtime for every game.** A release ships one prebuilt Android runtime, which serves both outputs. The packager puts in the pack, the name, the icon, the version, the app id and, for the client, `join.toml`, and signs the result, all in Rust: see [how they are made](design/android-outputs.md), what the runtime must hold, and how the player finds the pack.
- **Sizes.** Play takes [500 MB for a module, 1.5 GB for an asset pack and 4 GB for all that is installed with the app](https://support.google.com/googleplay/android-developer/answer/9859372?hl=en).
- **The signing key** is made at the first build, kept as the [game key](packager.md#the-outputs) is, and used by every later build. A game whose key is lost cannot update the copies installed from its APK. Play signs what it hands out with a key of its own, so the two have different fingerprints.
- **The project file** gets `standalone-android` and `client-android`, off by default; the app id, as `com.studio.mygame`, which can never change once published; and a build number, a whole number that goes up with each upload, as `game.version` with its four parts does not fit in the one Android wants.

Google is extending [developer verification](https://android-developers.googleblog.com/2026/03/android-developer-verification-rolling-out-to-all-developers.html?m=1) to all countries in 2027: an app installed from outside Play must then be registered by a verified developer, or its player goes through extra steps. The documentation site has to say so.

## The player

`placewright-player` built for Android, with `winit`'s game activity, which has the on-screen keyboard that the plain native activity lacks. What is there already: touch controls and the phone's quality levels, made for the [browser client](design/browser-client.md); finger input in the native player; the server on a thread of the single-player game; [making the drawing again](design/rendering.md#a-lost-device) after a lost device.

What Android needs of it:

- **Leaving and coming back.** Android takes the window away whenever the player leaves the app, and may end the app then with no word. Saves are written before that, the single-player game and its sound pause, and the drawing is made again on return.
- **Saves** go in the app's own folder, which goes with the app when it is removed.
- **The screen.** Fullscreen, landscape as [`options.landscape`](packager.md#the-project-file) says, room for a notch, and the Back button as Escape.
- **Gamepads.** `gilrs` has nothing for Android, so their input is read another way.
- **The clipboard and the browser**, which `arboard` and a started process do not reach on Android.

## Login

| Way | On Android |
|---|---|
| Guest Key, Email/Password | As elsewhere |
| Google Login | The system's account picker, which gives an ID token for `google-web-client` with the challenge as its nonce. This is what the browser client sends, so a player is the same user in a hosted game on every platform |
| Steam Login | Needs a way back into the app from the browser |

The desktop's way for Google, an address of the same machine, is [blocked for Android apps](https://developers.google.com/identity/protocols/oauth2/resources/loopback-migration). The developer registers the app id with the fingerprint of each key that signs it, Play's included.

## Purchases

Which provider a player pays through goes by the client they play with:

| The project has | Windows, Linux, browser | Android |
|---|---|---|
| PayPal and Google Play | PayPal | Google Play |
| PayPal alone | PayPal | Nothing can be bought |
| Google Play alone | Nothing can be bought | Google Play |

A browser on a phone counts as a browser. Players of a hosted game on a phone and on a computer share its servers, so the server chooses for each player and not once for the game. What is owned is the game's record of the user, so a pass bought on one platform is owned on the others.

This is built, with stand-ins in Google Play's place: [who a player pays through](design/purchases.md#who-a-player-pays-through).

Google Play asks for [its own billing](https://support.google.com/googleplay/android-developer/answer/9858738?hl=en) for digital goods, except in some countries under programmes a developer joins. Those are not planned for.

[Google Play](design/google-play.md) is a provider with [a store of the device](design/purchases.md#a-store-of-the-device). Its server's half is built and the app's is not, so no game can choose it yet:

- **No page.** The app shows Google's own screen and gets a purchase token, which it sends to the server. The app is given `DeviceStore`, which Android's part of the player is [still to implement](design/google-play.md#the-apps-half).
- **The server asks Google** whether the token is good before it gives anything, with the key of a Google service account: a secret, kept as PayPal's is. The purchase is then consumed, a pass's too, since what is owned is the game's own record.
- **The single-player game** needs no relay. It checks [Google's signature on the purchase](design/google-play.md#a-game-played-alone) with the app's public key, and the app consumes it.
- **Products** have to be in Google Play too. What [sends the project's list there](design/google-play.md#the-products-in-google-play), with starting prices worked out from Robux, is built; the wizard does not call it yet.
- **An APK installed directly** sells to nobody but the [licence testers](https://developer.android.com/google/play/billing/test) the developer names in Play Console.

What the wizard says, for a game that sells something:

| Chosen | It says |
|---|---|
| PayPal alone, with an Android output | Android players cannot buy anything; add Google Play to sell to them |
| Google Play alone, with another output | Players on those cannot buy anything; add PayPal to sell to them |
| Google Play, with no Android output | Google Play is used by Android builds alone, and none is being made |
| Google Play, with an Android output | Purchases work only in copies installed from Google Play |

A provider's stages of setting up are there only when an output uses it.

## Risks

| Risk | Response |
|---|---|
| Most phones do not read the [blocks images are packed in](packs.md#ready-forms), so images are held whole, in several times the memory | Measured in slice 1. Blocks that phones read, ASTC or ETC2, are in slice 10, and come after slice 4 if the measure is bad |
| A phone's graphics driver draws wrongly or not at all | The spike runs on a real phone first |
| Luau's own machine code, or a C library, does not build or run there | The spike; scripts can be interpreted, as in the browser |
| Play changes its rules | They are read again at slices 4 and 7 |

## What the owner does

| Before | What |
|---|---|
| Slice 1 | A phone to test on. The Android SDK, its NDK and a JDK are installed on the development machine |
| Slice 4 | A Play Console account in good standing; an app made there for testing, with the id `baseplate.placewright.test` |
| Slice 5 | The app's fingerprints registered for Google Login |
| Slice 7 | A payments profile, a licence tester, and a service account's key, kept outside the repo: [in order](design/google-play.md#trying-it) |
