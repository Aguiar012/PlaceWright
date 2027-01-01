# Identity

Part of the [headless core design](../core-design.md): the identity role, guests' keys, accounts and their sessions, the user records and the login wire. The ways a game offers its players, and the screen they log in on, are in [logging in](login-screen.md).

```rust
trait Identity {
    fn ways(&self) -> Logins; // for a client to offer; default: guests alone
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError>; // default: Unsupported
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;
    // For accounts; each is Unsupported by default.
    fn page_challenge(&mut self) -> Result<Challenge, LoginError>;
    fn sign_in(&mut self, sign_in: SignIn, from: Option<IpAddr>) -> Result<RequestId, LoginError>;
    fn poll_sign_ins(&mut self) -> Vec<(RequestId, Result<SignedIn, LoginError>)>;
    fn sign_off(&mut self, token: &SessionToken) -> Result<(), LoginError>;
    fn delete(&mut self, login: &Login) -> Result<(), LoginError>; // the user it proves
    // For bans; nobody is banned by default.
    fn barred(&mut self, user: UserId, from: Option<IpAddr>) -> Result<Option<Barred>, LoginError>;
    fn came(&mut self, user: UserId, from: Option<IpAddr>);
}

trait UserRecords {
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String>;
    fn note(&mut self, ask: UserAsk); // nobody waits for it; a failure is a warning
    // user_for(credential), user_named(credential, name), ban, lift, barred, bans,
    // person and people are asks of it.
}
```

A `Login` is what a user shows: `Local`, whoever is at the machine, `Guest`, a `GuestProof`, or `Session`, the token of an earlier sign-in. A `UserRecord` is the user id, `Name` and `DisplayName`. A user id is not within a game: it is the same user in every game. The [account model](../project-overview.md#version-1-scope) holds: a user id is a record the identity role keeps, and what a user proves themselves with is a `Credential` attached to it. The kinds are `GuestKey`, a 32-byte Ed25519 public key; `Steam`, a SteamID64; `Google`, the `sub` of an ID token; and `Email`, an address in lower case. Saved data never sees a credential.

`LocalIdentity` answers every local login with one fixed user, by default `Player` with the id 1, and takes no other kind. A single-player game with Guest Key alone keeps it: the overview gives a fixed local user to that wiring, and a guest key would add a file and a step that prove nothing when nobody else can join.

**The guest's key.** `placewright-login`, which is client-safe, holds the client's half. `GuestKey` is an Ed25519 key pair made from a 32-byte seed; the seed is all that is kept, in a `KeyStore`: `load` gives the seed kept or none, and `keep` keeps a seed unless one is kept already and returns the one kept, so two runs that start at once end with one key. A seed that is there but does not read is an error, never replaced, since it stands for a user. `GuestKey::load_or_make(store, random)` loads the key or makes one from `random`, the platform's secure randomness, which the crate does not draw itself, so it builds for the browser, where the store is the origin's `localStorage` ([the browser client](browser-client.md#the-guest-key)). `MemoryKeyStore` is for tests.

A native client keeps it in `guest.key` in the game's save folder: `placewright_store::guest_key(folder)` with `GuestKeyFile`. The file is two lines, each with a line end: the form and its protection, `placewright guest key 1 dpapi-user` or `placewright guest key 1 plain`, then the payload in lower-case hexadecimal digits. A new key is made with `create_new`, so it never overwrites another run's.

- **Windows:** `dpapi-user`. The payload is the seed wrapped with DPAPI, `CryptProtectData` for the current user, not the machine, with the entropy `placewright guest key 1` so the blob is good for this purpose alone, and no dialog ever. The calls are in `crates/store/src/dpapi.rs`, the one module where `unsafe` is allowed.
- **Linux and other Unix:** `plain`. The payload is the seed itself, in a file made with mode 600, readable by its owner alone. There is no keyring.

What it stops: a copy of a Windows key file, from a copied folder, a backup or another account on the machine, is no use; only the Windows account that made it, on that machine, unwraps it. What it does not stop: software running as the same user, which unwraps it as the game does, and on Unix anything that reads the user's files as that user or as root. Since the key is tied to the Windows account, a guest no longer moves with the save folder to another machine or account, and a Windows reinstall, or a password reset by an administrator, loses it.

Reading a file:

1. A file in the first form, the seed alone as 64 hexadecimal digits, is read, and so is a `plain` file on Windows. Either is rewritten in the form this platform writes: a new file `guest.key.<process id>.new` beside it, written and synced, then renamed over it, so a whole key is on disk at every moment. If the rewrite fails, the key is used as it is, and the next run tries again. The key is the same before and after.
2. A file in the form this platform writes is not rewritten.
3. A file that cannot be read is an error, and is left as it is, since it stands for a user. A `dpapi-user` file that does not unwrap, made by another account or machine, or damaged, says so and says to play from the account that made it or delete the file to play as a new guest; on Unix, a `dpapi-user` file says it was made on Windows. A first line from a newer version, or a protection this version does not know, says which.

**The proof.** A login is a challenge and its answer:

1. The client asks for a challenge for the game. The identity role gives 32 random bytes and remembers them with the game and the time they expire.
2. The client signs `proof_message(LOGIN_PURPOSE, game, challenge)`: the purpose `placewright guest login 1` as a `u32` length and the UTF-8, the game id as a `u64`, then the 32 bytes, little-endian, with the transport's `Writer`. A `GuestProof` is the game, the public key, the challenge and the 64-byte signature. The purpose and the game in what is signed keep a signature made for one thing from being good for another.
3. The identity role checks, in this order: a challenge it did not give out, or gave out and has had answered, is `UnknownChallenge`; a clock at or past its expiry is `ChallengeExpired`; a proof for another game than the challenge's is `WrongGame`; a public key that is no Ed25519 point, or a weak one, is `BadKey`; a signature that is not the key's (`verify_strict`) is `BadSignature`. A challenge is spent by any answer, good or not. Each is a `LoginRefusal` in `LoginError::Refused`.
4. On success the user is the one the key is attached to, made the first time the key is seen.

`GuestIdentity` in `placewright-identity`, which is not client-safe, is that role: `GuestIdentity::new(records, clock)` with a `Box<dyn UserRecords>` and a `Clock` in milliseconds, as the ticket crate's; challenges are drawn through `getrandom`. A local login is `Unsupported`: to a coordinator others reach, nobody is whoever is at the machine. It holds at most `MAX_WAITING`, 10,000, challenges waiting at once, forgetting the expired ones as it gives out the next, and refuses one more as `Busy`. A challenge is good for `CHALLENGE_LIFETIME_MS`, 30 seconds. It keeps the waiting challenges in its own memory, so two identity processes cannot share them yet.

## Accounts

`AccountIdentity::new(logins, pages, records, clock, outside)` is the role for the ways a game has. A guest is as `GuestIdentity` has it, when the game has Guest Key. Every other login is a **sign-in**: `sign_in` takes it and `poll_sign_ins` gives what came of it, since a password's hash takes tens of milliseconds and a provider seconds. Each kind of work has threads of its own (`crew.rs`), 4 for hashes and 16 for providers, with 256 waiting at most. A sign-in by a way the game does not have is `Unsupported`.

- **Email and password.** The email is looked up trimmed and in lower case. A password is 8 to 128 characters and a user name 3 to 20 letters, digits and underscores. What is kept is an Argon2id hash with a salt of its own, in the PHC form (19 MiB, 2 passes). A login that fails says only that the email or the password is wrong, and hashes as long for an email nobody has, so neither the words nor the time tell which emails are registered. Registering does tell that an email is taken, as it must with no email sent.
- **Attempts** (`attempts.rs`) are counted for 15 minutes: 10 logins for an email, 100 from an address and 20 registrations from an address, an IPv6 address being its /64. A login that succeeds starts its email's count again. So someone who tries an email over and over keeps its owner out for up to 15 minutes. A login played here has no address and is counted by email alone. The counts are in memory.
- **Steam** (`steam.rs`). The answer must be Steam's, sign the fields that matter, carry the challenge, and have been sent to a port of the player's own machine or to one of `pages`: another site could have a player sign in to it and pass the answer on. Then Steam is asked to confirm it (`check_authentication`), which it does once. The name is read from the public profile, which is asked for again up to twice, but not once 5 seconds are gone; without a name the player is let in as `Player<id>` and the server prints a warning.
- **Google** (`google.rs`). A code is given to Google with its proof key for an ID token. The token's signature (RS256) is checked with Google's published keys, kept for 6 hours, and its issuer, its audience, which is the game's client id, its expiry and its nonce, which is the challenge.
- **`Outside`** is the way to a provider: `Https` over `ureq`, a stand-in in tests.

No password, code or token is logged: `Secret` and `SessionToken` print as `(..)`.

**A session** is what a sign-in gives: 32 random bytes that log its user in at each join, until they are signed off or not used for 30 days. The records keep only their SHA-256, by which they are found. A user may have several, one for each place they logged in. One goes on when its way to log in is later turned off.

**Proposed:** the numbers above, sessions kept in the user records, and that a sign-in is a request apart from the join.

## The records

`UserRecords::user_for` finds the user a credential is attached to, or makes one, in one step, so that two logins with the same new key at once give one user. It is asked only at login, never in a frame, so it answers at once and an implementation that crosses a thread waits behind it. User ids are positive and count up from 1, as Roblox's are, and are never given twice. A guest's `Name` is `Guest` and its id, as `Guest12`, and its `DisplayName` the same, as Roblox's is the user name until the user sets one. An account is named as its provider or its player says, and `user_named` renames it when that changes. `MemoryUserRecords` keeps them in a map. `SqliteUserRecords` in `placewright-store` keeps them in a file of their own, `users.sqlite`, apart from the game's data, since they are the coordinator's and not a game server's; `open(file)` and `open_in(folder)`, as the data store's. It has a thread of its own with its connection, like the data store, and `user_for` waits for that thread's answer, so a caller in an async runtime calls it where blocking is allowed.

| Table | Columns | Holds |
|---|---|---|
| `users` | `id` integer primary key `AUTOINCREMENT`, `name` text, `display_name` text; `first_ms`, `last_ms`, `last_address`, `played_ms` | One row a user, with [when they came](#who-has-come). `AUTOINCREMENT` never gives an id twice, even after the highest is removed |
| `credentials` | `kind` text, `id` blob, `user` integer; the first two are the primary key | One row a credential: `guest-key` and the 32 bytes, or `steam`, `google` or `email` and its text |
| `passwords` | `email` text primary key, `hash` text | One row an email: its password's hash |
| `sessions` | `hash` blob primary key, `user` integer, `expires_ms` integer | One row a session; those that have run out go when the next is made |
| `bans` | The user, until when, what they are told, the note, when it was made, the address | One row a banned user |
| `deletions`, `erasures` | The user's number and when they were deleted; how far each game's stores are [erased](account-deletion.md#how-it-goes) of them | One row a user deleted in the last 35 days, and one for each game |
| `kept_bans` | A hash of a login, until when, what they are told, the address | One row a login of a [banned user who was deleted](account-deletion.md#a-ban) |

A new user is made in one `BEGIN IMMEDIATE` transaction: the row in `users`, its names from its id, and the credential. The schema's version is `user_version` 4; an older file is brought up to it as it is opened, and a newer one is refused. A Postgres database is treated the same, so coordinators that share one are updated together. The records have no time of their own: it comes with the ask. The file has the data store's settings: WAL, full sync, a 5-second busy wait.

`PostgresUserRecords` in `placewright-netstore` keeps them in Postgres, so a coordinator on one machine and agents on others share one set of users; `connect(url)`, as the [Postgres data store's](data-store.md#the-postgres-store), whose thread, timeouts and migrations it shares, as the `users` part. Its tables are `users` (`id` bigint primary key, `name`, `display_name`) and `credentials` (`kind`, `id` bytea, `user_id`), and ids come from the sequence `user_ids`, which never gives a number twice. It has `passwords`, `sessions` and `bans` too. Finding or making a credential's user is one transaction that first takes an advisory lock named by the credential, so two logins with the same new key, on any machines, take turns and the second finds the user the first made. `run --users-url <url>`, or `PLACEWRIGHT_USERS_URL`, opens it instead of `users.sqlite`. **Proposed**, as the Postgres store is.

**A user is deleted** in one transaction that leaves the deletion noted: see [deleting an account](account-deletion.md).

## Bans

**Proposed:** everything here but that bans are kept with the user records.

A user has one ban at most: `ban(NewBan)` makes it, or puts a new one in the place of the old, and `lift(user, now_ms)` takes it away and gives what it was. `bans(ListBans)` lists those that hold, the newest first, in pages. A ban ends by itself at its time, or has no end. What the player is told is 400 characters at most and the note 1000.

- **By address.** With `address`, the ban holds also for whoever comes from the `Network` the user last came from: one IPv4 address, or an IPv6 /64. That part ends 30 days after the ban was made, or with it if sooner. With no address known there is none in the ban.
- **At a join** the records are asked once, by user and address, with an index for each. It is one read more beside the login's own, and none of it is kept in the coordinator's memory, so a ban made through one coordinator, or by a panel with the records open for itself, holds at once for all that share them.
- **The player is told** the admin's words and the time left: `You are banned from this game. Be kind. The ban ends in 3 days.`

## Who has come

**Proposed.** A `Person` is a user with when they first and last came, the `Network` they last came from, their ways to log in (`guest-key`, `steam`, `google`, `email`) and how long they have played. What the way holds, such as an email, is never in it. `person(user)` gives one, and `people(FindPeople)` finds them by a part of the name or the whole id, those who came last first, in pages.

- **Coming** is noted by `Identity::came` with each ticket given, and nobody waits for it.
- **Time played** is noted by `Attendance`, which the coordinator tells of each player who `joined` and `left`, of a server that `ended`, and of its own end (`all_ended`). It holds its own handle on the records. A coordinator that is killed loses the time of those who were playing.
- A user from before these were kept has no time until they next come.

## Joining as a client

A `JoinRequest` names its user and is trusted: in-process wiring and a game server asking on a player's behalf make it. A client makes a `ClientJoin` instead, which names nobody: its build id, the game, the place and its `Login`. `admit(identity, coordinator, &client_join, from)` takes it, with the address it came from if that is known, in this order, and returns the `JoinAnswer` and the user:

1. Another build is refused, `AdmitError::WrongBuild`, before anything else, so no challenge is spent and no server started. See [the build id](tickets-and-build-id.md#the-build-id).
2. A guest's proof for another game than the join's is refused as `WrongGame`.
3. The identity role logs the client in; a refusal is `AdmitError::Login`.
4. A user who is banned, or whose address is, is refused as `AdmitError::Barred`, with no server started.
5. The coordinator answers the join for that user; a failure is `AdmitError::Join`. With a ticket given, the identity role notes that the user came.

`Display` of an `AdmitError` is words for the player.

**Proposed:** that a guest's join carries the proof itself, and the coordinator's process hands it to the identity role, rather than the identity role handing out a signed session token the coordinator checks. For: one key fewer to make and hand round; nothing long-lived that a thief could replay; a separate identity process later is the coordinator passing the proof on, and the challenge is spent there, so a proof still logs in once. Against: a challenge and its round trip for every join, and a call from the coordinator to the identity role for each once they are apart. An account has a [session](#accounts) instead, since its login costs more. Also proposed: user ids counting up from 1, the 30-second challenge, the bound of 10,000 waiting, the purpose string, the `Guest<id>` names, the key file's form and the DPAPI entropy string, and the records' own file.

**Over the wire.** `placewright_login::wire` holds the requests and answers between a client and its coordinator as [frames](transport.md#the-frame), so whatever carries them, an HTTPS body or a call in one process, carries bytes. **Proposed**, as the replication messages are.

| Message | Kind | Holds |
|---|---|---|
| `ToCoordinator::Challenge` | 1 | The build id, the game |
| `ToCoordinator::Join` | 2 | The build id, the game, the place, and a `GuestProof` (1: its game, key, challenge and signature) or a session's token (2) |
| `ToCoordinator::PageChallenge` | 3 | The build id |
| `ToCoordinator::SignIn` | 4 | The build id, the game, and an email with its password, a registration, Steam's fields, Google's code or Google's token |
| `ToCoordinator::SignOff` | 5 | The build id, the token |
| `ToCoordinator::Ways` | 6 | The build id |
| `ToCoordinator::Delete` | 7 | The build id, the game, and a login as a join's has it: [it deletes the account](account-deletion.md) |
| `FromCoordinator::Challenge` | 1 | The 32 bytes |
| `FromCoordinator::Joined` | 2 | The server id, its address, the ticket, and the user: id, `Name`, `DisplayName` |
| `FromCoordinator::Refused` | 3 | A code and words for the player |
| `FromCoordinator::SignedIn` | 4 | The session's token and the user |
| `FromCoordinator::SignedOff` | 5 | |
| `FromCoordinator::Ways` | 6 | A flag each for guest, Steam, Google and email, and Google's client ids for the programs and the page, each empty for none |
| `FromCoordinator::Deleted` | 7 | |

Every request starts with the build id, a string, and keeps it there. A local login has no form on the wire, so only a guest's proof, a session or a sign-in reaches a coordinator from outside.

- `Desk` is the coordinator's side: `take` gives the answer's bytes to a request's, or nothing for a sign-in, whose answer `answered` gives once it is decided. A request that does not read as a frame of this build, or of another build id, is refused as `WRONG_BUILD` (1); a refused login as `LOGIN` (2); a join that fails after the login as `JOIN` (3); a session that has ended as `SESSION` (4), at which the client shows its login screen; a banned player as `BARRED` (5). The client shows the words of each. The codes are in `placewright_login::wire::refusal`.
- The client's side: `challenge_request(game)`, `join_request(login, game, place)` and `login_request(ask)`, and `read_challenge`, `read_joined` and `read_login`, which turn a refusal or an answer that does not read into an error of words for the player.
