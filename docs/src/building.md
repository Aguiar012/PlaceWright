# Building from source

You need [Git](https://git-scm.com), [Rust](https://rustup.rs) (the version in `rust-toolchain.toml` is installed for you) and, on Windows, the Visual Studio C++ build tools. On Linux the player needs the ALSA and udev headers, `libasound2-dev` and `libudev-dev` on Debian and Ubuntu.

```sh
git clone https://github.com/PlaceWright/PlaceWright
cd PlaceWright
cargo run -p placewright-wizard              # the wizard
cargo run -p placewright-cli -- help         # the command
bash scripts/fill-runtimes.sh                # the runtimes that games are built from
```

`fill-runtimes.sh` also needs Python 3. `--web` adds the browser client, which needs the [WASI SDK](https://github.com/WebAssembly/wasi-sdk) in `WASI_SDK_PATH`. `--linux` adds the Linux programs, built in [Docker](https://www.docker.com) so that they run on [old and new distributions](install.md#linux).

## Checks and releases

```sh
bash scripts/check.sh          # format, lint and tests; needs cargo-nextest
bash scripts/release.sh        # the release folder and zip, in target/release/dist
```

`release.sh` makes the installer too, when [Inno Setup](https://jrsoftware.org/isinfo.php) 6 is installed.

## How it is built inside

The design starts at the [project overview](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/project-overview.md) and the [roadmap](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/roadmap.md).

## Contributing

Outside contributions are welcome, as [issues](https://github.com/PlaceWright/PlaceWright/issues) and as [pull requests](https://github.com/PlaceWright/PlaceWright/pulls). For a pull request:

- Run `bash scripts/check.sh` before you send it.
- Work only from public documentation, the public API dump, observed behaviour and the reflection database bundled with `rbx-dom`. Never use leaked, decompiled or reverse-engineered Roblox code.
- Add no Roblox scripts, avatars, default assets or marketplace items.
- Unless you say otherwise, what you contribute is licensed as PlaceWright is, under [MIT or Apache-2.0](licence.md).

## This site

It is in `docs/`, made with [mdBook](https://rust-lang.github.io/mdBook/). `mdbook serve docs` shows it on your machine.
