"""Finishes the model's takes into the clips the engine ships.

    python finish.py <clips.json> <takes folder> <out folder> [--audition <folder>]

Each take is cut to the part that sounds, faded at both ends, set to one loudness under a
peak ceiling, and written mono, 16-bit, at RATE. The take chosen for a clip is the one
named by its "take" in clips.json, or else the one that scores best on what can be
measured: it starts soon, it is one event of about the wanted length, it ends in quiet,
and small speakers play most of it. What a take holds under RUMBLE is taken out first. With --audition every finished take is written there too, to be listened to.

A clip with "build" is put together from finished takes: "steps" lays takes at given
times in a loop of a given length, and "loop" cross-fades a take's end into its start. A build's "speed" is the
speed the engine plays the clip at: the clip is made that much longer and lower, so that
it sounds as the takes do.
"""
import json
import os
import sys

import numpy as np
import soundfile as sf
from scipy.signal import butter, lfilter, resample, resample_poly, sosfilt

RATE = 44100
LOUDNESS = -20.0  # dB, the mean square of the loudest fifth of a second, as the ear weighs it
CEILING = -1.0  # dB, the highest peak
RUMBLE = 70.0  # Hz: what a take holds under this is taken out, most of it a thump no speaker plays
HEARD = 150.0  # Hz: loudness is measured above this


def k_weighted(x, rate):
    """The ear's weighting of BS.1770: a high shelf and a high-pass."""
    # The shelf.
    f0, g, q = 1681.974450955533, 3.999843853973347, 0.7071752369554196
    k = np.tan(np.pi * f0 / rate)
    vh, vb = 10 ** (g / 20), (10 ** (g / 20)) ** 0.4996667741545416
    a0 = 1 + k / q + k * k
    b = [(vh + vb * k / q + k * k) / a0, 2 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0]
    a = [1, 2 * (k * k - 1) / a0, (1 - k / q + k * k) / a0]
    x = lfilter(b, a, x)
    x = sosfilt(butter(2, 38.13547087602444, "highpass", fs=rate, output="sos"), x)
    # Small speakers play little under this, so what lies there does not count as loud.
    return sosfilt(butter(2, HEARD, "highpass", fs=rate, output="sos"), x)


def loudness(x, rate):
    """The mean square, in dB, of the loudest fifth of a second, weighted."""
    w = k_weighted(x, rate) ** 2
    n = int(0.2 * rate)
    if len(w) < n:
        w = np.concatenate([w, np.zeros(n - len(w))])
    sums = np.cumsum(np.concatenate([[0.0], w]))
    best = (sums[n:] - sums[:-n]).max() / n
    return 10 * np.log10(best + 1e-12)


def levelled(x, rate, target=LOUDNESS):
    x = x * 10 ** ((target - loudness(x, rate)) / 20)
    peak = np.abs(x).max()
    top = 10 ** (CEILING / 20)
    return x * top / peak if peak > top else x


def envelope(x, rate, ms=10):
    n = max(1, int(rate * ms / 1000))
    return np.sqrt(np.convolve(x * x, np.ones(n) / n, mode="same"))


def sounding(x, rate, floor_db=-40.0):
    """Where the take sounds: its first and last sample above the floor, under its peak."""
    e = envelope(x, rate)
    above = np.nonzero(e > e.max() * 10 ** (floor_db / 20))[0]
    return (above[0], above[-1] + 1) if len(above) else (0, len(x))


def faded(x, rate, start_ms=2, end_ms=30):
    x = x.copy()
    a, b = min(len(x) // 4, int(rate * start_ms / 1000)), min(len(x) // 3, int(rate * end_ms / 1000))
    if a:
        x[:a] *= np.linspace(0, 1, a)
    if b:
        x[-b:] *= np.linspace(1, 0, b) ** 2
    return x


def cut(x, rate, want, most):
    """The take from where it starts to where it has died away, no longer than `most`."""
    start, end = sounding(x, rate)
    start = max(0, start - int(0.004 * rate))
    end = min(end + int(0.02 * rate), start + int(most * rate))
    return x[start:end]


def score(x, rate, want):
    """Higher is better: starts soon, about the wanted length, one event, quiet at the end."""
    e = envelope(x, rate)
    if e.max() < 1e-4:
        return -100.0
    start, end = sounding(x, rate, -30.0)
    length = (end - start) / rate
    late = start / rate
    # How much of the energy lies within the wanted length of the start.
    span = x[start : start + int(max(want, 0.15) * 1.5 * rate)]
    held = float((span**2).sum() / ((x**2).sum() + 1e-12))
    # How much of it small speakers play.
    high = sosfilt(butter(4, HEARD, "highpass", fs=rate, output="sos"), x)
    heard = float((high**2).sum() / ((x**2).sum() + 1e-12))
    return 4 * held + 3 * heard - 2 * late - abs(np.log2(max(length, 0.02) / max(want, 0.05)))


def load(path):
    x, rate = sf.read(path, dtype="float64", always_2d=True)
    return sosfilt(butter(4, RUMBLE, "highpass", fs=rate, output="sos"), x.mean(axis=1)), rate


def to_rate(x, rate):
    return x if rate == RATE else resample_poly(x, RATE, rate)


def slowed(x, speed):
    """The clip made `speed` times as long and as much lower, so that played at `speed` it is itself."""
    return x if speed == 1 else resample(x, int(round(len(x) * speed)))


def looped(x, rate, seconds, cross=0.4):
    """`seconds` from the middle of the take, its end cross-faded into its start."""
    n, c = int(seconds * rate), int(cross * rate)
    at = max(0, (len(x) - n - c) // 2)
    piece = x[at : at + n + c].copy()
    t = np.linspace(0, 1, c)
    piece[:c] = piece[:c] * np.sqrt(t) + piece[n : n + c] * np.sqrt(1 - t)
    return piece[:n]


def main():
    clips = json.load(open(sys.argv[1], encoding="utf-8"))
    takes, out = sys.argv[2], sys.argv[3]
    audition = sys.argv[sys.argv.index("--audition") + 1] if "--audition" in sys.argv else None
    for folder in (out, audition):
        if folder:
            os.makedirs(folder, exist_ok=True)
    made = {}  # name -> every finished take, best first
    report = []
    for clip in clips:
        if "prompt" not in clip:
            continue
        name, want = clip["name"], float(clip.get("want", clip["seconds"]))
        most = float(clip.get("most", max(want * 1.6, want + 0.15)))
        found = []
        for seed in clip.get("seeds", [1, 2, 3]):
            path = f"{takes}/{name}.{seed}.wav"
            if not os.path.exists(path):
                continue
            x, rate = load(path)
            if clip.get("whole"):
                piece = x
            else:
                piece = faded(cut(x, rate, want, most), rate)
            piece = to_rate(piece, rate)
            found.append((score(x, rate, want), seed, piece))
        if not found:
            print("no takes for", name)
            continue
        found.sort(key=lambda f: -f[0])
        if "take" in clip:
            found.sort(key=lambda f: f[1] != clip["take"])
        made[name] = found
        if audition:
            for s, seed, piece in found:
                sf.write(f"{audition}/{name}.{seed}.wav", levelled(piece, RATE), RATE, subtype="PCM_16")
    for clip in clips:
        name = clip.get("as", clip["name"])
        build = clip.get("build")
        if clip.get("part"):
            continue
        if build is None:
            if clip["name"] not in made:
                continue
            s, seed, piece = made[clip["name"]][0]
            used = [seed]
        elif build["kind"] == "steps":
            pieces = made[build["of"]]
            speed = build.get("speed", 1)
            n = int(build["seconds"] / speed * RATE)
            piece = np.zeros(n)
            used = []
            for i, (at, gain) in enumerate(build["at"]):
                s, seed, step = pieces[i % min(len(pieces), build.get("takes", 2))]
                step = faded(levelled(step, RATE)[: int(build["each"] * RATE)], RATE)
                a = int(at / speed * RATE)
                e = min(n, a + len(step))
                piece[a:e] += step[: e - a] * gain
                used.append(seed)
            piece = slowed(piece, speed)
        elif build["kind"] == "loop":
            s, seed, take = made[build["of"]][0]
            speed = build.get("speed", 1)
            piece = slowed(looped(take, RATE, build["seconds"] / speed, build.get("cross", 0.4)), speed)
            used = [seed]
        piece = levelled(piece, RATE)
        sf.write(f"{out}/{name}.wav", piece, RATE, subtype="PCM_16")
        report.append((name, len(piece) / RATE, loudness(piece, RATE), 20 * np.log10(np.abs(piece).max()), used))
    for name, secs, loud, peak, used in report:
        print(f"{name:16} {secs:5.2f} s  loudness {loud:6.1f} dB  peak {peak:5.1f} dB  takes {used}")


if __name__ == "__main__":
    main()
