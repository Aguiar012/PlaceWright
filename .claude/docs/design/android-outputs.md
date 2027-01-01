# Android outputs: the APK and the bundle

How `placewright-apk` makes a game's two Android outputs from a prebuilt template, in Rust alone: an APK to install directly and a bundle (AAB) to upload to Google Play. What Android is to PlaceWright is in [Android](../android.md). The [packager](../packager.md#the-outputs) calls it.

**Proposed:** everything here.

1. [What the crate offers](#what-the-crate-offers)
2. [The template](#the-template)
3. [What changes in it](#what-changes-in-it)
4. [How the player finds the pack](#how-the-player-finds-the-pack)
5. [The icon](#the-icon)
6. [Signing](#signing)
7. [Checks](#checks)
8. [Sources](#sources)

## What the crate offers

| | |
|---|---|
| `write_apk(template, &game, &key, out)` | Writes the signed APK |
| `write_aab(template, &game, &key, out)` | Writes the signed bundle |
| `SigningKey::load_or_make(folder, name)` | The game's key, made if the folder has none |
| `SigningKey::fingerprints()` | The SHA-1 and SHA-256 of its certificate, which the developer registers with Google |
| `check_id`, `check_version_code` | The checks of an app id and a version code, for a form to use as it is filled in; `write_apk` and `write_aab` make them too |

A `Game` is an `App` (id, label, version code, version name, icon as PNG if it has one), the path of its pack as one file, and small files for the player, such as `join.toml`. An output is written beside its place and moved there once whole. A pack is copied a piece at a time; the largest thing held in memory is one file of the template. The same input and key give the same bytes.

## The template

One zip serves both outputs, since an APK and a bundle differ only in how they write the manifest and the resources. `python scripts/android-template.py <in.apk> <template.zip> --aapt2 <aapt2>` makes it from a built APK, signed or not.

| In the template | What it is |
|---|---|
| `apk/AndroidManifest.xml`, `apk/resources.arsc`, `apk/res/` | The manifest and resources in binary, for the APK |
| `aab/AndroidManifest.xml`, `aab/resources.pb`, `aab/res/` | The same as protocol buffers, for the bundle |
| `dex/classes.dex` and any others | The code |
| `lib/arm64-v8a/*.so` | The native libraries, and `lib/x86_64/` in a template for the emulator |
| `assets/` | Assets every game has |
| `root/` | What is to be at the APK's root |

The APK it is made from must have:

- **An app id that is a placeholder**, as `dev.placewright.template`, with no class of the code under it: classes keep their names, so they live in a package of their own, as `dev.placewright.player`, and the manifest names them in full. A class under the placeholder is refused.
- `android:versionCode`, `android:versionName`, and on the `application`, `android:label` and `android:icon`.
- `android:minSdkVersion` 29 and `android:extractNativeLibs="false"`, with libraries linked for pages of 16 KiB.
- **The icon**: a resource of any name for `android:icon`, and a PNG named `icon_foreground`. See [the icon](#the-icon).
- No app id written into a resource or the code: nothing there is changed but the table's own package name.

[The player's app](../android.md#the-app) is all of this, and so is the small one in `crates/apk/tests/template`.

## What changes in it

- **The app id** takes the placeholder's place in the manifest wherever it stands whole: the package, and every name that starts with it, such as a provider's authority or a permission. Two apps with one authority cannot both be installed. It is the name of the resources' package too, as Android's own build tools make it, so a library that looks a resource up by the app id finds it.
- **The label** is written in the manifest as text, on the application and on each activity that had the same label.
- **The version code and name**, in the manifest.
- **The icon's pictures**, each drawn at the size it stands for.

In an APK, native libraries and the pack are stored as they are and start on a multiple of 16 KiB, so they are mapped where they lie on phones with either size of page. `resources.arsc` and the pictures are stored on a multiple of 4, which Android 11 and later ask for. An app is at most 4 GiB, as Android's signatures allow no larger zip.

In a bundle, `BundleConfig.pb` has Play leave libraries and assets uncompressed, give a phone the code for its own processor alone, and make no splits for the screen or the language.

## How the player finds the pack

By these rules in every case, through the app's `AssetManager`, which shows the assets of all the APKs of an app as one folder:

1. If there is an asset `game.pwpack.pieces`, the pack is in several pieces. Each line of it is the length of one, in order; they are the assets `game.pwpack.1`, `game.pwpack.2` and so on. The pack is those, one after another, and a read may cross from one to the next.
2. Otherwise the pack is the asset `game.pwpack`.

Each is stored uncompressed, so `AAsset_openFileDescriptor64` gives a descriptor of the APK that holds it, where the asset starts and how long it is; the player reads from there at any place, and does not copy the pack out. In our APK the start is on a page. In one that Play makes it is not, so a player that maps the pack must map from the page before.

In the player, `pack::find_within` in `crates/player/src/session/pack.rs` goes by these rules, and `FileFetch::within` reads the pieces. A piece that is missing, or not as long as its line says, is an error.

| The output | Where the pack is |
|---|---|
| APK | `assets/game.pwpack`, always one piece |
| Bundle, where the app's module with the pack is at most 200 MB | The same, in the app's own module |
| A larger bundle | A piece of at most 1.4 GB in each of the asset packs `game_pack_1`, `game_pack_2` and so on, which Play installs with the app, before it first starts |

Play takes [500 MB for a module, 1.5 GB for an asset pack and 4 GB for all that is installed with the app](https://support.google.com/googleplay/android-developer/answer/9859372?hl=en), by size as downloaded. A bundle of over 3.95 GB is refused when it is made.

## The icon

One square PNG, of at least 16 pixels a side; 512 is sharp on every phone. A game with none keeps the template's pictures. The template's `android:icon` is an adaptive icon, two layers of which a phone shows the middle two thirds at most, cut to a shape of its own. The game's picture fills those two thirds of the front layer, the resource `icon_foreground`, and its edge runs on to the layer's sides; where the picture is clear, the template's back layer shows. A circle cuts the picture's corners off. A PNG among the forms of `android:icon` itself is replaced by the whole picture, for tools that read no adaptive icon.

## Signing

The key is RSA of 4096 bits: Play takes [only RSA, of 2048 or more](https://support.google.com/googleplay/android-developer/answer/9842756?hl=en), for an upload. `ring` cannot make one, so `rsa` does, and `ring` signs with it. The folder has two files:

- `android-key.pem`: the private key and its certificate. It is made once and never written over; a damaged one is an error. Android compares certificates, not keys, so the certificate is kept and never made again. A developer's own key works in its place, in PEM with its certificate.
- `android-certificate.pem`: the certificate alone, for the Play Console. Nothing in it is secret.

The APK has signature schemes 2 and 3. Every Android from 10 on reads scheme 3, which is also what lets a key be changed later. The bundle is signed as a JAR, as Play wants an upload. An app from Play is signed by Play's own key, so its fingerprints are others, which the Play Console shows; both are registered for Google Login.

## Checks

The crate's tests need no Android tools. They use `crates/apk/tests/fixtures/template.zip`, and check the structure and the signatures in Rust.

`python scripts/android-check.py` has Google's tools check both outputs: `zipalign`, `apksigner`, `aapt2`, `jarsigner`, and `bundletool`, which also makes the APKs that Play would. `--large` adds packs of 210 MB and 1.5 GB, `--phone <serial>` installs and starts the outputs on a phone, and `--save` makes the fixture again. Google Play has taken a single-player bundle of 60 MB for internal testing, and the app it made from that runs on a phone. It has been given no client and no bundle with asset packs.

## Sources

The binary manifest and resources are by [`ResourceTypes.h`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/libs/androidfw/include/androidfw/ResourceTypes.h), their protocol buffers by [`aapt2`'s `.proto` files](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/tools/aapt2/), the bundle by [`bundletool`'s](https://github.com/google/bundletool/tree/master/src/main/proto), and the signatures by Android's documents of [scheme 2](https://source.android.com/docs/security/features/apksigning/v2) and [scheme 3](https://source.android.com/docs/security/features/apksigning/v3) and Java's of [signed JARs](https://docs.oracle.com/en/java/javase/21/docs/specs/jar/jar.html#signed-jar-file).
