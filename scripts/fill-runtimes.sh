#!/usr/bin/env bash
# Fills the packager's runtimes folder from release builds on this machine:
#   bash scripts/fill-runtimes.sh [--dist] [--linux] [--web]
#
# Writes <target>/release/runtimes, beside the release `placewright-cli`, which is where
# `placewright-cli build` looks for them (or give it --runtimes):
#   windows-x86_64/placewright-player.exe, placewright-server.exe   built here on Windows
#   linux-x86_64/placewright-player, placewright-server             built here on Linux;
#                                    on Windows, --linux builds them in WSL
#   web/                             with --web, the browser client's files (build-web.sh)
#   build                            the build id they are, which the packager checks
#   THIRD-PARTY-NOTICES.txt          the licences of what they are made with, which the
#                                    packager puts in each game (notices.py; needs Python 3)
#
# On Windows the C runtime is linked into each program (+crt-static), so a player needs
# no Visual C++ runtime installed. Release builds use their own settings, so this build
# shares nothing with the debug one.
#
# With --dist the player and the server are those of dist.sh: as fast as the compiler
# makes them, at many times the build time, as a release ships. The Linux ones built in
# WSL are then optimised as one program too, with no profile. DIST_ARGS holds options to
# hand to dist.sh.
#
# --linux from Windows builds in WSL, on the distribution's own disk, offline, as
# .claude/docs/hosting.md describes: PLACEWRIGHT_WSL_DIR (default ~/placewright-linux)
# holds the toolchain in rust/, the vendored crates in vendor/, the source in src/, and
# .cargo/config.toml beside them, which points at vendor/. The working tree's files are copied into
# src/ first. Without that folder, the Linux runtimes are left out and the packager says so.
# The player also needs the ALSA and udev headers there (libasound2-dev, libudev-dev); if
# it does not build, the server is kept and the player alone is left out.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"
out="$target/release/runtimes"

dist=0
linux=0
web=0
for arg in "$@"; do
    case "$arg" in
        --dist) dist=1 ;;
        --linux) linux=1 ;;
        --web) web=1 ;;
        *) echo "fill-runtimes: unknown option $arg" >&2; exit 2 ;;
    esac
done

case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) here=windows ;;
    *) here=linux ;;
esac

if [[ "$here" == windows ]]; then
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static"
fi
built="$target/release"
if [[ "$dist" == 1 ]]; then
    # shellcheck disable=SC2086 # Options, parted by spaces.
    bash scripts/dist.sh ${DIST_ARGS:-}
    built="$target/dist-programs"
    cargo build --release -p placewright-cli
else
    cargo build --release -p placewright-player -p placewright-server -p placewright-cli
fi
mkdir -p "$out"
rm -f "$out/THIRD-PARTY-NOTICES.txt"
python="$(command -v python3 || true)"
# On Windows `python3` can be a stub that only opens the store.
"${python:-python3}" -c '' 2>/dev/null || python=python
"$python" scripts/notices.py "$out/THIRD-PARTY-NOTICES.txt"
id="$("$target/release/placewright-cli" build-id)"
if [[ -f "$out/build" && "$(cat "$out/build")" != "$id" ]]; then
    # What was built elsewhere, or with an option not given now, is of another build,
    # and must not stay under this one's id. The packager says what is then missing.
    if [[ "$here" == windows ]]; then
        rm -rf "$out/linux-x86_64"
    else
        rm -rf "$out/windows-x86_64"
    fi
    rm -rf "$out/web"
fi
echo "$id" > "$out/build"

if [[ "$here" == windows ]]; then
    mkdir -p "$out/windows-x86_64"
    cp "$built/placewright-player.exe" "$built/placewright-server.exe" \
        "$out/windows-x86_64/"
else
    mkdir -p "$out/linux-x86_64"
    cp "$built/placewright-player" "$built/placewright-server" "$out/linux-x86_64/"
fi

if [[ "$linux" == 1 && "$here" == windows ]]; then
    # The profile they are built with, whose name is its folder's too.
    profile=release
    [[ "$dist" == 1 ]] && profile=dist
    wsl_dir="${PLACEWRIGHT_WSL_DIR:-~/placewright-linux}"
    if wsl.exe -e bash -c "test -d $wsl_dir/src && test -d $wsl_dir/vendor"; then
        echo "fill-runtimes: building the Linux runtimes in WSL, in $wsl_dir" >&2
        # The programs of an earlier build must not stay if these do not build, nor a
        # source file that the working tree no longer has.
        rm -f "$out/linux-x86_64/placewright-server" "$out/linux-x86_64/placewright-player"
        git ls-files -z --cached --others --exclude-standard \
            | tar --null -T - -cf - \
            | wsl.exe -e bash -c "rm -rf $wsl_dir/src && mkdir $wsl_dir/src && cd $wsl_dir/src && tar -xf -"
        wsl.exe -e bash -lc "cd $wsl_dir/src && PATH=$wsl_dir/rust/bin:\$PATH \
            cargo build --profile $profile --offline -p placewright-server --target-dir $wsl_dir/target"
        mkdir -p "$out/linux-x86_64"
        wsl.exe -e bash -c "cat $wsl_dir/target/$profile/placewright-server" \
            > "$out/linux-x86_64/placewright-server"
        version="$(wsl.exe -e bash -c "$wsl_dir/target/$profile/placewright-server --version" | tr -d '\r')"
        echo "fill-runtimes: $version for Linux" >&2

        # The player: one of an earlier build must not stay if this one does not build.
        rm -f "$out/linux-x86_64/placewright-player"
        left_out=""
        if ! wsl.exe -e bash -c "test -f /usr/include/alsa/asoundlib.h"; then
            left_out="the ALSA headers are not installed in WSL (libasound2-dev)"
        elif ! wsl.exe -e bash -c "test -f /usr/include/libudev.h"; then
            left_out="the udev headers are not installed in WSL (libudev-dev)"
        elif ! wsl.exe -e bash -lc "cd $wsl_dir/src && PATH=$wsl_dir/rust/bin:\$PATH \
            cargo build --profile $profile --offline -p placewright-player --target-dir $wsl_dir/target"; then
            left_out="it did not build in WSL; cargo's error is above"
        elif ! wsl.exe -e bash -c "cat $wsl_dir/target/$profile/placewright-player" \
            > "$out/linux-x86_64/placewright-player"; then
            rm -f "$out/linux-x86_64/placewright-player"
            left_out="it could not be copied out of WSL"
        fi
        if [[ -n "$left_out" ]]; then
            echo "fill-runtimes: the Linux player is LEFT OUT: $left_out. The Linux server is kept" >&2
        else
            echo "fill-runtimes: the Linux player is built" >&2
        fi
    else
        echo "fill-runtimes: no $wsl_dir in WSL with src/ and vendor/, so no Linux runtimes" >&2
    fi
fi

if [[ "$web" == 1 ]]; then
    bash scripts/build-web.sh
    rm -rf "$out/web"
    cp -r "$target/web" "$out/web"
fi

echo "fill-runtimes: $out, build $(cat "$out/build")" >&2
find "$out" -maxdepth 2 -type f | sort >&2
