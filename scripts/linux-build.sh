#!/usr/bin/env bash
# Builds the Linux programs so that they run on old and new distributions alike. Needs
# Docker.
#
#   bash scripts/linux-build.sh programs <profile> <folder>
#       builds placewright-server and placewright-player with that cargo profile, from
#       the working tree as git would commit it, and puts them in <folder>. On Windows
#       or Linux. The build is kept in the volume placewright-linux, so a second is much
#       quicker; remove it with: docker volume rm placewright-linux
#   bash scripts/linux-build.sh cargo <argument>...
#       runs this machine's own cargo, on Linux, with the folders it uses here, for
#       dist.sh, which also has to run what it builds
#
# A program asks for the C library of the system it was linked on, or a newer one, and
# will not start where it is older. So they are linked in an image of an old system, with
# glibc 2.28: Debian 10, Ubuntu 20.04, RHEL 8 and all that came after. The compilers in it
# are new. scripts/linux-needs.py checks what came out.
set -euo pipefail
cd "$(dirname "$0")/.."

image=placewright-linux
build_image() {
    docker build --quiet --tag "$image" - >/dev/null <<'DOCKERFILE'
# AlmaLinux 8 with a new GCC, kept up by the Python packagers for this very purpose.
FROM quay.io/pypa/manylinux_2_28_x86_64
# What the player builds with.
RUN dnf install -y alsa-lib-devel systemd-devel rsync && dnf clean all
DOCKERFILE
}

case "${1:-}" in
programs)
    profile="${2:?programs needs a cargo profile}"
    out="${3:?programs needs a folder}"
    mkdir -p "$out"
    rm -f "$out/placewright-server" "$out/placewright-player"
    build_image
    # The tree, through an index of its own so the real one is left alone.
    index=$(mktemp)
    trap 'rm -f "$index"' EXIT
    cp "$(git rev-parse --git-path index)" "$index"
    GIT_INDEX_FILE="$index" git add --all
    tree=$(GIT_INDEX_FILE="$index" git write-tree)
    # Files that have not changed keep their time, so cargo builds only what has. The
    # programs come back on standard output, as a tar.
    git -c core.autocrlf=false -c core.eol=lf archive "$tree" |
        MSYS_NO_PATHCONV=1 docker run --rm --init --interactive --volume "$image:/work" "$image" bash -c '
            set -euo pipefail
            exec 3>&1 >&2
            mkdir -p /tmp/tree /work/repo
            tar -x -C /tmp/tree
            rsync -r --links --perms --checksum --delete --exclude /target /tmp/tree/ /work/repo/
            cd /work/repo
            export CARGO_HOME=/work/cargo RUSTUP_HOME=/work/rustup PATH=/work/cargo/bin:$PATH
            command -v rustup >/dev/null ||
                curl -sSfL https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none
            rustup show active-toolchain || rustup toolchain install
            cargo build --locked --profile "$1" -p placewright-server -p placewright-player
            tar -c -C "target/$1" placewright-server placewright-player >&3' linux-build "$profile" |
        tar -x -C "$out"
    ;;
cargo)
    shift
    build_image
    rustup="${RUSTUP_HOME:-$HOME/.rustup}"
    cargo="${CARGO_HOME:-$HOME/.cargo}"
    mkdir -p "$cargo/registry"
    exec docker run --rm --init --user "$(id -u):$(id -g)" \
        --volume "$PWD:$PWD" --volume "$rustup:$rustup" --volume "$cargo:$cargo" \
        --workdir "$PWD" --env HOME=/tmp --env "RUSTUP_HOME=$rustup" --env "CARGO_HOME=$cargo" \
        --env CARGO_ENCODED_RUSTFLAGS "$image" "$cargo/bin/cargo" "$@"
    ;;
*)
    echo "linux-build: programs <profile> <folder>, or cargo <argument>..." >&2
    exit 2
    ;;
esac
