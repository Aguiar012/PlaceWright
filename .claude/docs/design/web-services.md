# Web requests, content, clean-up, text, encoding and reflection services

Part of the [headless core design](../core-design.md): `HttpService`, `ContentProvider`, `Debris`, `TextService`, `EncodingService`, `SerializationService` and `ReflectionService`, in `script/src/services/`. Every member is in [features/services.md](../features/services.md). They follow Roblox's public reference pages and guides and what Studio was seen to do.

## What is outside the game

`placewright_script::Outside` holds what a game server's scripts may reach outside the game: a `Web`, the secrets and a `TextFilter`. The last two and the first are [roles](roles.md) in `roles/src/outside/`; each is asked, then polled at the start of each step, as the stores are. The host hands them over with its stores, in `Stores::outside`, so every game server has its own.

`placewright-web` has the implementations, and its `Settings` reads the flags and variables of every program that runs a game server:

| Flag | Variable | `server.toml` | What it gives |
|---|---|---|---|
| `--secrets <file>` | `PLACEWRIGHT_SECRETS` | `secrets` | A TOML file with a table for each secret, its `value` and the `domain` it may go to, `*.` in front for what is under one |
| `--text-filter <url or file>` | `PLACEWRIGHT_TEXT_FILTER` | `text-filter` | The [text filter](#filtering) |
| `--http-allow-private` | `PLACEWRIGHT_HTTP_ALLOW_PRIVATE=1` | `http-allow-private = true` | Lets requests reach the server's own machine and network |

`run` and `agent` hand them to the game servers they start in the variables, never on a command line, and no value is ever written to the log. The player takes the flags too, for a game played from a place file.

**Proposed:** the flags, the file of secrets, and the filter's protocol.

## HttpService

`GetAsync`, `PostAsync` and `RequestAsync` work on a server whose place has `HttpEnabled`; a client is refused. A request of a script:

- goes to an `http` or `https` address, on no port below 1024 but 80 and 443, and not on 1194;
- counts against 500 a minute, and has 60 seconds, or the `Timeout` it gives;
- may hold a `Secret` in its address or a header, which is put in as it is sent, and only to the secret's domain.

`WebClient` makes them with `ureq` on up to 32 threads. It follows up to 10 redirects, checking each address as the first; a secret, an `Authorization` or a `Cookie` does not go on to another origin. Without `--http-allow-private` an address that is not of the public internet is refused after its name is looked up, so no name leads a script to the machine's own network (**Proposed**: Roblox's servers are not on the developer's network, a self-hosted one is). An answer may be 64 MiB unpacked.

`GetAsync` gives the same answer again for up to a minute unless the answer or the script says not to. A `Secret` reads as nothing but its name's type, and gives no script its value.

## ContentProvider

It tells what the client's loaders do. A loader made with `Loader::report_to(&fetches)` notes each file it asks for and how that ended in a `pack::Fetches`, which the client hands its runtime once a frame. `PreloadAsync` gathers the content of the instances and ids it is given, has the client's `ContentFeed` ask for what nothing has asked for yet, and returns once each has come or failed, calling the callback for each. A mesh that clothes are fitted by, one with a `WrapLayer`, a `WrapTarget` or the like under it or a cage, is fetched as its file too, not only as what is ready to draw, so that a character a script has preloaded is dressed soon after it is shown. As on Roblox it leaves out `SurfaceAppearance` and `MaterialVariant`. On a server, which shows nothing, everything is there at once.

Encryption keys are kept and read by nothing: a pack is not encrypted.

## Debris

`AddItem(item, lifetime)` destroys the item after `lifetime` seconds, 10 if not given, though the script that asked is gone. It holds `MaxItems`, 1,000 at first; one more destroys the oldest at once. `SetLegacyMaxItems` is taken and changes nothing.

## Text sizes

`GetTextSize` and `GetTextBoundsAsync` lay the text out as the interface does; see [text](text.md). A side of the frame that is zero does not bound it. `GetTextBoundsAsync` and `GetFamilyInfoAsync` wait for a font on its way, 30 seconds at most. Where nothing brings fonts, as on a server, they give the size by estimate after 0.1 seconds. `GetFamilyInfoAsync` lists the faces the engine has for the family, under the family's own name.

## Filtering

`TextService:FilterStringAsync(text, fromUserId, context)` works on a server, for a sender who is in it. It asks the game's `TextFilter` how the text may be shown to everyone; a `TextFilterResult`'s `GetNonChatStringForUserAsync` and `GetChatForUserAsync` ask again for the one who will read it. If the filter fails, the call raises, and the script must not show the text. [The chat](chat.md#a-messages-way) and the methods of the older `Chat` service ask the same filter.

With nothing set, the words of `crates/web/src/words.txt` are hidden: slurs, swearing and sexual words, in English. It is changed from a public list whose licence, CC BY 4.0, has it credited in the file and in [the notices](../release.md#the-notices). A word as often said with no harm is not in it (`domination`, `hardcore`, `sucks`, `escort`), nor is one that says who somebody is, such as `gay`; a test holds sentences of a game's talk that must be shown as they are.

`WordFilter` shows each as `#`s wherever it stands as a word, so `Scunthorpe` and `classic` are left alone, and through the plainest disguises: figures and signs for letters (`w0rd`), a letter said longer (`wooord`), and a `.`, `-`, `_` or `*` between each two (`w.o.r.d`). A number is never taken for a word, and letters apart by spaces are not looked at. It is a start, not moderation.

`--text-filter` changes that:

- **A web service of the developer's**, by its address. Each text is a `POST` of `{"text", "from", "to", "context"}` in JSON, where `from` and `to` are user ids, `to` is null for everyone, and `context` is `public` or `private`. It answers 200 with `{"text"}` within 10 seconds. It may be on the developer's own network.
- **A file of words**, one a line, hidden beside the built-in ones. A line that starts with `-`, such as `-word`, lets one of those through.
- **`none`**: every text is shown as it was written.

A service stands in place of the built-in words; it is not asked beside them. The filter is on in every game with no setup, as Roblox's is; Roblox's own is a service that no other engine can use. **Proposed:** the words, the disguises, `none`, and the `-`.

## Encoding and serialization

`EncodingService` works on buffers and waits for nothing. Hashes and Base64 are Rust crates and Zstandard is the C library, built into the browser client with the WASI SDK. Data may become 1 GB at most when decompressed. The words of its errors for text that is no Base64, a level out of range and data that is not Zstandard are ours (**Proposed**).

`SerializationService:SerializeValue` makes [the bytes Studio makes](values-and-class-data.md#serialized-values). A table with something at 1 is a list, as an empty one is; any other is one with keys, written in the order of their names so that the same table gives the same bytes (**Proposed**). The limits are Roblox's: 100 tables deep, 250,000 entries, 4 MiB. The methods that take instances raise, as they do for a game's script on Roblox.

## ReflectionService

It answers from [the table of the script API](values-and-class-data.md#the-table-of-the-script-api). A list and all in it are frozen. A class or member is told of if the filter's `Security` holds all it needs; without one, that is what a script of a game holds.

**Proposed:** the `Context` of some methods is left out. It is Roblox's own prose, which only `ReflectionService` in Studio gives, so it cannot be copied here.
