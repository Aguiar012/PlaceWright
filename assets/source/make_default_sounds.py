"""Makes the sounds of the defaults library in assets/defaults/sounds, from noise and tones.

They are quick stand-ins. CLIPS says what each is meant to be, for whoever makes a better one:
a file of the same name takes its place.

Run with the folder to write to. It needs numpy and scipy.
"""
import os, sys, wave
import numpy as np
from scipy.signal import butter, sosfilt

R, OUT = 22050, sys.argv[1]
os.makedirs(OUT, exist_ok=True)
rng = np.random.default_rng(23)

# Each clip: its file's name, its length in seconds, whether it loops, and what it is.
CLIPS = [
    ("explosion", 1.5, False, "A large explosion: a sharp blast, then a deep rumble and falling debris"),
    ("collide", .9, False, "Two heavy objects colliding with a deep, dull crash"),
    ("rocket", 1.2, False, "A rocket launched from a shoulder launcher, a burst and a whoosh flying away"),
    ("click", .08, False, "A single short click of a plastic button"),
    ("tick", .08, False, "A single tiny, light tick of a volume slider moving one step"),
    ("switch", .14, False, "A small mechanical switch flicked over, two quick clicks"),
    ("click-fast", .12, False, "Two very fast, sharp clicks, as of a timer about to run out"),
    ("ping", .45, False, "A short, clear electronic ping, one high note"),
    ("flash", .3, False, "A camera flashbulb going off, a bright pop and a fizz"),
    ("swoosh", .35, False, "A quick, light swoosh of air, as something is swung or jumps past"),
    ("sword-slash", .4, False, "A sword slashing fast through the air with a faint ring of steel"),
    ("sword-lunge", .55, False, "A sword thrust forward, a rising rush of air and a ring of steel"),
    ("sword-draw", .7, False, "A steel sword drawn from its sheath, a metal scrape that ends in a ring"),
    ("page", .4, False, "One paper page of a book being turned"),
    ("bass", .9, False, "One low plucked note of a bass guitar"),
    ("rubber-band", .4, False, "A rubber band stretched and let go, a springy twang"),
    ("snap", .12, False, "One crisp snap, as of fingers or a twig"),
    ("hit", .25, False, "One solid punch or blunt hit, short and dull"),
    ("splat", .45, False, "Something wet and soft splatting against a wall"),
    ("kerplunk", .6, False, "A stone dropped into deep water, a round plunk with a bubble"),
    ("glass-break", 1.0, False, "A pane of glass shattering, with shards tinkling down"),
    ("knock-wood", .22, False, "One knock of a wooden block on a hard surface"),
    ("knock-plastic", .22, False, "One tap of a hard hollow plastic brick on another"),
    ("knock-metal", .5, False, "One clank of a metal bar struck by something hard, ringing briefly"),
    ("knock-stone", .22, False, "One dull clack of two stones knocked together"),
    ("knock-ice", .22, False, "One sharp, glassy tap on a block of ice"),
    ("knock-grass", .22, False, "One soft thud of something landing on grass"),
    ("victory", 1.5, False, "A short, bright victory fanfare of four rising notes, the last held"),
]
LENGTHS = {name: seconds for name, seconds, _, _ in CLIPS}
time = lambda n: np.arange(n) / R
long = lambda seconds: int(seconds * R)


def noise(n, low, high):
    kind, at = ("lowpass", high) if low is None else ("highpass", low) if high is None else ("bandpass", [low, high])
    x = sosfilt(butter(2, at, kind, fs=R, output="sos"), rng.standard_normal(n))
    return x / np.max(np.abs(x))


def env(n, rise, fall, at=0.0):
    """Up in `rise` seconds, then away, a third left every `fall`, from `at` on."""
    t = time(n) - at
    return np.where(t < 0, 0, np.minimum(np.maximum(t, 0) / rise, 1) * np.exp(-np.maximum(t - rise, 0) / fall))


def tone(n, start, end=None, slide=.05):
    """A tone that slides from one pitch to another."""
    pitch = start if end is None else end + (start - end) * np.exp(-time(n) / slide)
    return np.sin(2 * np.pi * np.cumsum(np.broadcast_to(pitch, n)) / R)


def bell(n, parts):
    """Tones that ring and die away: a pitch, how loud and how long for each."""
    return sum(loud * tone(n, pitch) * env(n, .001, fall) for pitch, loud, fall in parts)


def save(name, x, peak):
    assert len(x) == long(LENGTHS.pop(name)), name
    x = x / np.max(np.abs(x)) * peak
    end = min(len(x), 400)
    x[-end:] *= np.linspace(1, 0, end)
    with wave.open(os.path.join(OUT, name + ".wav"), "wb") as file:
        file.setparams((1, 2, R, 0, "NONE", ""))
        file.writeframes((x * 32767).astype("<i2").tobytes())


# A burst, its rumble and what falls after it.
n = long(1.5)
save("explosion", noise(n, None, 3500) * env(n, .003, .12) + .9 * noise(n, None, 300) * env(n, .01, .4)
     + .8 * tone(n, 110, 32, .12) * env(n, .003, .3) + .15 * noise(n, 800, 4000) * env(n, .2, .3), .8)
n = long(.9)
save("collide", noise(n, None, 2200) * env(n, .002, .09) + .8 * tone(n, 130, 45, .06) * env(n, .002, .2), .7)
n = long(1.2)
save("rocket", noise(n, 300, 2600) * env(n, .03, .35) + .7 * noise(n, None, 260) * env(n, .02, .4)
     + .5 * noise(n, None, 4000) * env(n, .002, .04), .7)

# Buttons and switches.
click = lambda n, pitch, at=0.0: (noise(n, pitch, pitch * 2.5) * env(n, .0005, .004, at)
                                  + .5 * tone(n, pitch) * env(n, .0005, .008, at))
n = long(.08)
save("click", click(n, 1500), .5)
save("tick", click(n, 2600), .35)
n = long(.14)
save("switch", click(n, 1100) + .8 * click(n, 1700, .06), .5)
n = long(.12)
save("click-fast", click(n, 2100) + .9 * click(n, 2100, .05), .5)
n = long(.45)
save("ping", bell(n, [(1320, 1, .1), (2640, .3, .05), (3960, .1, .03)]), .4)
n = long(.3)
save("flash", noise(n, 1500, 8000) * env(n, .001, .03) + .3 * tone(n, 3000, 6000, .2) * env(n, .02, .08), .45)

# Air, and things drawn through it.
def rush(seconds, low, high, top):
    n = long(seconds)
    t = time(n) / seconds
    return noise(n, low, high) * np.where(t < top, t / top, (1 - t) / (1 - top)) ** 2


save("swoosh", rush(.35, 500, 2600, .4), .45)
steel = lambda n, at, loud=1.0: loud * sum(tone(n, p) * env(n, .003, f, at) for p, f in ((2310, .12), (3470, .09), (5230, .06)))
x = rush(.4, 900, 5000, .3)
save("sword-slash", x + steel(len(x), .1, .12), .5)
x = rush(.55, 500, 3500, .55)
save("sword-lunge", x + steel(len(x), .28, .12), .5)
x = rush(.7, 2500, 8500, .6)
save("sword-draw", .7 * x + steel(len(x), .3, .3), .45)
x = rush(.4, 1200, 7000, .5)
save("page", x * (.6 + .4 * np.sin(2 * np.pi * 23 * time(len(x)))), .35)

# Strings.
n = long(.9)
save("bass", sum(tone(n, 65 * k) * env(n, .004, .4 / k) / k for k in range(1, 6)), .6)
n = long(.4)
wobble = 170 + 40 * np.exp(-time(n) / .08) * np.sin(2 * np.pi * 24 * time(n))
save("rubber-band", sum(np.sin(2 * np.pi * np.cumsum(wobble * k) / R) / k for k in (1, 2, 3)) * env(n, .001, .09)
     + .4 * noise(n, 1000, 5000) * env(n, .0005, .006), .5)

# Things hit.
n = long(.12)
save("snap", noise(n, 1200, 6500) * env(n, .0005, .012) + .5 * tone(n, 900, 500, .01) * env(n, .0005, .015), .55)
n = long(.25)
save("hit", noise(n, 200, 2500) * env(n, .001, .03) + tone(n, 190, 80, .03) * env(n, .001, .06), .6)
n = long(.45)
save("splat", noise(n, 250, 1800) * env(n, .003, .06) + .6 * noise(n, 400, 3000) * env(n, .01, .07, .07)
     + .6 * tone(n, 260, 90, .05) * env(n, .003, .06), .5)
n = long(.6)
save("kerplunk", tone(n, 160, 70, .03) * env(n, .002, .06) + .8 * tone(n, 330, 760, .09) * env(n, .01, .07, .1)
     + .4 * noise(n, 500, 2500) * env(n, .004, .06, .1), .55)
n = long(1.0)
x = noise(n, 2500, 9000) * env(n, .001, .05)
for _ in range(26):
    at, pitch = rng.exponential(.14), rng.uniform(2200, 7500)
    x += rng.uniform(.1, .4) * tone(n, pitch) * env(n, .0005, rng.uniform(.02, .09), min(at, .7))
save("glass-break", x, .5)
for name, parts, grit, peak in (
    ("knock-wood", [(310, 1, .03), (540, .6, .02), (980, .3, .012)], (400, 2500, .01, .5), .5),
    ("knock-plastic", [(620, 1, .018), (1240, .5, .012)], (900, 4500, .008, .6), .45),
    ("knock-metal", [(730, .7, .22), (1610, .6, .16), (2790, .4, .1), (4310, .2, .06)], (1500, 7000, .01, .5), .4),
    ("knock-stone", [(210, .8, .02), (470, .4, .015)], (600, 5000, .018, 1), .5),
    ("knock-ice", [(1450, .8, .05), (2630, .6, .04), (4120, .3, .03)], (2500, 8500, .01, .5), .4),
    ("knock-grass", [(120, .5, .03)], (300, 1900, .035, 1), .4),
):
    n = long(.5 if name == "knock-metal" else .22)
    low, high, fall, loud = grit
    save(name, bell(n, parts) + loud * noise(n, low, high) * env(n, .001, fall), peak)

# Four notes up, the last held.
n = long(1.5)
x = np.zeros(n)
for at, pitch, fall in ((0, 523.25, .12), (.13, 659.25, .12), (.26, 783.99, .12), (.4, 1046.5, .4)):
    for k in (1, 2, 3, 4):
        x += tone(n, pitch * k) * env(n, .006, fall, at) / k ** 1.4
save("victory", x, .5)
assert not LENGTHS, f"not made: {LENGTHS}"
