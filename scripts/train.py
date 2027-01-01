#!/usr/bin/env python3
"""Plays the fixture places with programs built to count what they run, for a release
build to be made for what runs most. `scripts/dist.sh` calls it:

    python scripts/train.py <player> <server> <folder> [--at-once <n>] [--gpu low|software]

Each program writes its counts to <folder>/*.profraw. The places are those of the repo
and no others, so that anyone gets the profile a release was made with. The player runs
hidden, but needs a window system and something to draw with. Any run that fails fails
the training.

--at-once plays that many places at the same time, for a machine with processors to spare
that draws in software, where a place takes minutes and three or four processors.
"""

import concurrent.futures
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PLACES = ROOT / "fixtures" / "places"
TRAINING = ROOT / "scripts" / "training"
# What the player walks about in, and whether the training scripts run there as well.
RUNS = [
    ("02-parts/Parts.rbxlx", True),
    ("04-terrain/Terrain.rbxlx", True),
    ("05-meshes/Meshes.rbxlx", True),
    ("06-gui/Gui.rbxlx", False),
    ("08-constraints/Constraints.rbxlx", False),
    ("09-effects/Effects.rbxlx", False),
    ("14-materials/Materials.rbxlx", True),
    ("15-viewports/Viewports.rbxlx", False),
    ("17-interaction/Interaction.rbxlx", True),
    ("03-physics/27-piles-and-a-pegboard.rbxlx", False),
]
# The place joined over the network, for the transport and the server's program.
JOINED = "04-terrain/Terrain.rbxlx"
# Seconds a run may take, for one that hangs to end: programs that count are slow, and with
# no graphics card a place takes a quarter of an hour and more on GitHub's runners.
MOST = 2700


def played(player, saves, name, options):
    save = saves / name
    save.mkdir(parents=True, exist_ok=True)
    command = [player, *options, "--hidden", "--size", "1280x720", "--save", str(save)]
    command += ["--input", str(TRAINING / "walk.input")]
    done = subprocess.run(command, capture_output=True, text=True, timeout=MOST, encoding="utf-8", errors="replace")
    if done.returncode != 0:
        sys.exit(f"train: {name} ended with {done.returncode}:\n{done.stderr[-3000:]}")
    print(f"train: played {name}", file=sys.stderr, flush=True)


def joined(player, server, saves, gpu):
    save = saves / "server"
    save.mkdir(parents=True, exist_ok=True)
    log = open(saves / "server.txt", "w", encoding="utf-8")
    serving = subprocess.Popen(
        [server, "run", str(PLACES / JOINED), "--save", str(save)],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True, encoding="utf-8",
    )
    try:
        address = None
        for line in serving.stdout:
            if line.startswith("coordinator "):
                address = line.split()[1]
                break
        if address is None:
            sys.exit(f"train: the server did not start: see {log.name}")
        options = ["--join", address, "--game-key", str(save / "game-key.pub"), *gpu]
        played(player, saves, "joined", options)
        serving.communicate("stop\n", timeout=120)
        if serving.returncode != 0:
            sys.exit(f"train: the server ended with {serving.returncode}: see {log.name}")
    finally:
        if serving.poll() is None:
            serving.kill()
        log.close()


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    player, server = (str(pathlib.Path(path).resolve()) for path in sys.argv[1:3])
    folder = pathlib.Path(sys.argv[3]).resolve()
    gpu = sys.argv[4:]
    at_once = 1
    if gpu[:1] == ["--at-once"]:
        at_once, gpu = int(gpu[1]), gpu[2:]
    if "software" in gpu:
        # Most of the time then goes on the pixels, which none of our code draws.
        gpu += ["--resolution", "0.5"]
    os.environ["LLVM_PROFILE_FILE"] = str(folder / "%m-%p.profraw")
    saves = folder / "saves"
    client = ["--script", str(TRAINING / "client.luau")]
    scripts = [*client, "--server-script", str(TRAINING / "server.luau")]
    runs = []
    for place, busy in RUNS:
        name = pathlib.Path(place).stem
        options = [str(PLACES / place), *(scripts if busy else []), *gpu]
        runs.append((played, player, saves, name, options))
    runs.append((joined, player, server, saves, gpu))

    with concurrent.futures.ThreadPoolExecutor(at_once) as pool:
        playing = [pool.submit(*run) for run in runs]
        try:
            for run in concurrent.futures.as_completed(playing):
                run.result()
        finally:
            for run in playing:
                run.cancel()


if __name__ == "__main__":
    main()
