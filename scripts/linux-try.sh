#!/usr/bin/env bash
# Starts the Linux programs in <folder> on each distribution they are meant for, the
# oldest and newest of each. Needs Docker.
#   bash scripts/linux-try.sh <folder>
# The server serves the Baseplate until it says that its game server is ready. The player,
# which needs a desktop's sound library, only says how it is used.
set -euo pipefail
cd "$(dirname "$0")/.."
folder="$(cd "${1:?linux-try needs the programs\' folder}" && { pwd -W 2>/dev/null || pwd; })"
fixtures="$(cd fixtures/places/01-baseplate && { pwd -W 2>/dev/null || pwd; })"

# The image, and what gives it the sound and device libraries. Debian 11 is past its
# support, and its security archive no longer holds all it lists.
systems=(
    "debian:11|sed -i /security/d /etc/apt/sources.list && apt-get update && apt-get install -y libasound2 libudev1"
    "debian:12|apt-get update && apt-get install -y libasound2 libudev1"
    "debian:13|apt-get update && apt-get install -y libasound2t64 libudev1"
    "ubuntu:20.04|apt-get update && apt-get install -y libasound2 libudev1"
    "ubuntu:22.04|apt-get update && apt-get install -y libasound2 libudev1"
    "ubuntu:24.04|apt-get update && apt-get install -y libasound2t64 libudev1"
    "ubuntu:26.04|apt-get update && apt-get install -y libasound2t64 libudev1"
    "almalinux:8|dnf install -y alsa-lib systemd-libs"
    "almalinux:9|dnf install -y alsa-lib systemd-libs"
    "fedora:latest|dnf install -y alsa-lib systemd-libs"
    "archlinux:latest|pacman -Sy --noconfirm alsa-lib systemd-libs"
)

try() {
    docker pull --quiet "$1" >/dev/null || { echo "COULD NOT FETCH THE IMAGE"; return 1; }
    MSYS_NO_PATHCONV=1 docker run --rm --init --volume "$folder:/given:ro" --volume "$fixtures:/place:ro" "$1" bash -c '
        set -e
        mkdir /run-here && cp /given/placewright-* /run-here/ && chmod +x /run-here/* && cd /run-here
        (sleep 60; echo stop) | timeout 60 ./placewright-server run /place/Baseplate.rbxlx \
            --ready-server --save /run-here/save >server.log 2>&1 &
        for _ in $(seq 100); do grep -q "is ready" server.log 2>/dev/null && break; sleep 0.2; done
        grep -q "is ready" server.log || { echo "THE SERVER DID NOT START"; cat server.log; exit 1; }
        { '"$2"'; } >install.log 2>&1 || { echo "COULD NOT INSTALL"; tail -5 install.log; exit 1; }
        ./placewright-player --help >player.log 2>&1 || { echo "THE PLAYER DID NOT START"; cat player.log; exit 1; }
        echo "server and player start"' 2>&1
}

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
running=()
for system in "${systems[@]}"; do
    image="${system%%|*}"
    try "$image" "${system#*|}" >"$logs/${image//[:\/]/-}" &
    running+=("$!")
done
failed=0
for i in "${!systems[@]}"; do
    image="${systems[$i]%%|*}"
    wait "${running[$i]}" || failed=1
    echo "$image: $(tail -n 8 "$logs/${image//[:\/]/-}")"
done
exit "$failed"
