"""Draws the images of the defaults library in assets/defaults, each from shapes in code.

Run with the folder to write to. It needs numpy and Pillow. The one thing not drawn here is
the letters on the buttons, which are set in assets/fonts/TitilliumWeb-Bold.ttf.
"""
import math, os, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

OUT = sys.argv[1]
FONT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../fonts/TitilliumWeb-Bold.ttf")
FINE = 8  # how many times finer than its pixels a shape is drawn
WHITE, DARK = (255, 255, 255), (28, 30, 34)


# ---- Shapes: masks from 0 to 1, drawn on a square of 64 units whatever the image's size.
class Pen:
    def __init__(self, size=64):
        self.size, self.k = size, size * FINE / 64
        self.image = Image.new("L", (size * FINE,) * 2, 0)
        self.draw = ImageDraw.Draw(self.image)

    def at(self, *points):
        return [(x * self.k, y * self.k) for x, y in points]

    def line(self, points, wide=6, ink=255, closed=False):
        """A line with round ends and corners."""
        points = list(points) + ([points[0]] if closed else [])
        placed, half = self.at(*points), wide * self.k / 2
        for a, b in zip(placed, placed[1:]):
            self.draw.line([a, b], fill=ink, width=round(half * 2))
        for x, y in placed:
            self.draw.ellipse([x - half, y - half, x + half, y + half], fill=ink)
        return self

    def fill(self, points, ink=255):
        self.draw.polygon(self.at(*points), fill=ink)
        return self

    def disc(self, x, y, r, ink=255):
        self.draw.ellipse([c * self.k for c in (x - r, y - r, x + r, y + r)], fill=ink)
        return self

    def ring(self, x, y, r, wide=6):
        self.draw.ellipse([c * self.k for c in (x - r, y - r, x + r, y + r)],
                          outline=255, width=round(wide * self.k))
        return self

    def arc(self, x, y, r, start, end, wide=6):
        """Part of a ring, in degrees clockwise from the right, with round ends."""
        steps = max(2, int(abs(end - start) / 3))
        turns = [math.radians(start + (end - start) * n / steps) for n in range(steps + 1)]
        return self.line([(x + r * math.cos(t), y + r * math.sin(t)) for t in turns], wide)

    def box(self, left, top, right, bottom, r=0, ink=255, wide=None):
        placed = [c * self.k for c in (left, top, right, bottom)]
        if wide is None:
            self.draw.rounded_rectangle(placed, r * self.k, fill=ink)
        else:
            self.draw.rounded_rectangle(placed, r * self.k, outline=ink, width=round(wide * self.k))
        return self

    def text(self, words, high, x=32, y=32, ink=255):
        font = ImageFont.truetype(FONT, round(high * self.k))
        self.draw.text((x * self.k, y * self.k), words, fill=ink, font=font, anchor="mm")
        return self

    def turned(self, degrees):
        """The same, turned clockwise."""
        self.image = self.image.rotate(-degrees, Image.BICUBIC)
        self.draw = ImageDraw.Draw(self.image)
        return self

    def mask(self):
        small = self.image.resize((self.size,) * 2, Image.BOX)
        return np.asarray(small, float) / 255


def save(name, colour, alpha):
    """Writes an image of one colour, or of an array of them, with this alpha."""
    alpha = np.clip(alpha, 0, 1)
    rgb = np.broadcast_to(np.asarray(colour, float), alpha.shape + (3,))
    rgba = np.dstack([rgb, alpha * 255]).round().clip(0, 255).astype("uint8")
    image = Image.fromarray(rgba, "RGBA")
    if (rgba[..., 0] == rgba[..., 1]).all() and (rgba[..., 1] == rgba[..., 2]).all():
        image = image.convert("LA")
    path = os.path.join(OUT, name + ".png")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    image.save(path, optimize=True)


def icon(name, pen, colour=WHITE):
    save("icons/" + name, colour, pen.mask())


def over(below, above):
    """One (colour, alpha) laid over another."""
    (c0, a0), (c1, a1) = [(np.broadcast_to(np.asarray(c, float), a.shape + (3,)), a)
                          for c, a in (below, above)]
    alpha = a1 + a0 * (1 - a1)
    mix = (c1 * a1[..., None] + c0 * (a0 * (1 - a1))[..., None]) / np.maximum(alpha, 1e-6)[..., None]
    return mix, alpha


# ---- Icons
def arrow():
    return Pen().line([(32, 52), (32, 13)], 7).line([(15, 30), (32, 13), (49, 30)], 7)


def triangle():
    return Pen().fill([(12, 44), (32, 20), (52, 44)]).line([(12, 44), (32, 20), (52, 44)], 3, closed=True)


for turn, way in ((0, "up"), (90, "right"), (180, "down"), (270, "left")):
    icon("arrow-" + way, arrow().turned(turn))
    icon("triangle-" + way, triangle().turned(turn))

cross = [(16, 16), (48, 48)], [(48, 16), (16, 48)]
icon("close", Pen().line(cross[0], 7).line(cross[1], 7))
icon("check", Pen().line([(12, 34), (26, 48), (52, 18)], 7))
icon("plus", Pen().line([(32, 12), (32, 52)], 7).line([(12, 32), (52, 32)], 7))
icon("minus", Pen().line([(12, 32), (52, 32)], 7))
icon("maximize", Pen().line([(38, 12), (52, 12), (52, 26)]).line([(12, 38), (12, 52), (26, 52)])
     .line([(52, 12), (37, 27)]).line([(12, 52), (27, 37)]))
icon("search", Pen().ring(27, 27, 18).line([(40, 40), (53, 53)], 7))
icon("menu", Pen().line([(12, 18), (52, 18)]).line([(12, 32), (52, 32)]).line([(12, 46), (52, 46)]))
icon("more", Pen().disc(14, 32, 5).disc(32, 32, 5).disc(50, 32, 5))
icon("more-vertical", Pen().disc(32, 14, 5).disc(32, 32, 5).disc(32, 50, 5))

gear = Pen()
for n in range(8):
    t = math.radians(n * 45)
    gear.line([(32, 32), (32 + 22 * math.cos(t), 32 + 22 * math.sin(t))], 10)
icon("gear", gear.disc(32, 32, 18).disc(32, 32, 8, 0))
icon("home", Pen().fill([(8, 32), (32, 10), (56, 32)]).line([(8, 32), (32, 10), (56, 32)], 3)
     .box(15, 30, 49, 54, 3).box(27, 38, 37, 55, 1, 0))
icon("backpack", Pen().ring(32, 16, 9, 5).box(13, 16, 51, 56, 12).box(20, 36, 44, 40, 2, 0)
     .box(29, 38, 35, 46, 2, 0))
icon("chat", Pen().box(8, 11, 56, 45, 9).fill([(16, 42), (16, 56), (32, 42)])
     .disc(21, 28, 3.5, 0).disc(32, 28, 3.5, 0).disc(43, 28, 3.5, 0))
icon("warning", Pen().line([(32, 13), (54, 51), (10, 51)], 7, closed=True)
     .fill([(32, 13), (54, 51), (10, 51)]).line([(32, 26), (32, 37)], 5, 0).disc(32, 45, 3, 0))
icon("error", Pen().disc(32, 32, 25).line([(32, 18), (32, 34)], 6, 0).disc(32, 45, 3.6, 0))
icon("help", Pen().disc(32, 32, 25).text("?", 42, 32, 31, 0))
star = [(32 + r * math.sin(math.radians(n * 36)), 34 - r * math.cos(math.radians(n * 36)))
        for n, r in enumerate([25, 11] * 5)]
icon("star", Pen().fill(star).line(star, 3, closed=True))
icon("star-outline", Pen().line(star, 4.5, closed=True))


def person(pen, x=32, y=0, k=1.0):
    pen.disc(x, y + 21 * k, 11 * k)
    return pen.box(x - 20 * k, y + 36 * k, x + 20 * k, y + 70 * k, 16 * k)


def cut(pen, below=56):
    return pen.box(0, below, 64, 64, 0, 0)


icon("person", cut(person(Pen())))
icon("people", cut(person(person(Pen(), 45, 10, .72), 21, 4, .88), 54))
icon("person-add", cut(person(Pen(), 24, 6, .85), 54).line([(50, 14), (50, 34)], 5).line([(40, 24), (60, 24)], 5))
icon("person-remove", cut(person(Pen(), 24, 6, .85), 54).line([(40, 24), (60, 24)], 5))
icon("block", Pen().ring(32, 32, 24).line([(16, 16), (48, 48)]))
icon("flag", Pen().line([(16, 10), (16, 56)], 5).fill([(16, 11), (50, 11), (42, 23), (50, 35), (16, 35)]))


def bell():
    return (Pen().disc(32, 28, 16).box(16, 28, 48, 44).line([(12, 45), (52, 45)])
            .disc(32, 52, 5).disc(32, 11, 4))


def struck(pen):
    """With a line through it, clear on one side so it shows."""
    return pen.line([(15, 9), (57, 51)], 5, 0).line([(10, 12), (53, 55)], 5)


icon("bell", bell())
icon("bell-off", struck(bell()))


def microphone():
    return (Pen().box(23, 8, 41, 38, 9).arc(32, 29, 18, 0, 180, 5).line([(32, 47), (32, 56)], 5)
            .line([(22, 56), (42, 56)], 5))


def video():
    return Pen().box(7, 17, 41, 47, 6).fill([(44, 29), (57, 19), (57, 45), (44, 35)])


def speaker():
    return Pen().fill([(9, 24), (20, 24), (34, 11), (34, 53), (20, 40), (9, 40)])


icon("microphone", microphone())
icon("microphone-off", struck(microphone()))
icon("video", video())
icon("video-off", struck(video()))
icon("speaker", speaker().arc(34, 32, 10, -45, 45, 5).arc(34, 32, 20, -45, 45, 5))
icon("camera", Pen().box(7, 18, 57, 52, 7).box(22, 11, 42, 24, 4).disc(32, 35, 11, 0).disc(32, 35, 6.5))
icon("record", Pen().ring(32, 32, 24, 5).disc(32, 32, 14))
icon("play", Pen().fill([(19, 13), (51, 32), (19, 51)]).line([(19, 13), (51, 32), (19, 51)], 4, closed=True))
icon("pause", Pen().box(15, 12, 27, 52, 3).box(37, 12, 49, 52, 3))
icon("stop", Pen().box(14, 14, 50, 50, 4))


def skip():
    return Pen().fill([(14, 13), (42, 32), (14, 51)]).box(44, 13, 51, 51, 2)


icon("skip-end", skip())
icon("skip-start", skip().turned(180))


icon("lock", Pen().arc(32, 24, 11, 180, 360, 6).line([(21, 24), (21, 32)], 6).line([(43, 24), (43, 32)], 6)
     .box(13, 29, 51, 56, 5).disc(32, 41, 4, 0).box(30, 41, 34, 49, 1, 0))
icon("leave", Pen().line([(34, 11), (13, 11), (13, 53), (34, 53)]).line([(27, 32), (54, 32)])
     .line([(43, 20), (55, 32), (43, 44)]))
icon("reset", Pen().arc(32, 33, 20, -60, 230, 6).fill([(36, 4), (36, 28), (54, 16)]))
icon("undo", Pen().arc(34, 36, 16, -90, 90, 6).line([(34, 20), (14, 20)]).line([(34, 52), (22, 52)])
     .line([(25, 9), (13, 20), (25, 31)]))
icon("trash", Pen().box(16, 22, 48, 56, 5).line([(11, 16), (53, 16)], 5).box(25, 8, 39, 15, 3)
     .line([(26, 30), (26, 48)], 3.5, 0).line([(38, 30), (38, 48)], 3.5, 0))
icon("pencil", Pen().fill([(14, 40), (42, 12), (52, 22), (24, 50)]).fill([(11, 53), (14, 42), (22, 50)]))
icon("folder", Pen().box(8, 14, 32, 30, 4).box(8, 20, 56, 51, 4))
lines = Pen()
grid = Pen()
for y in (16, 32, 48):
    lines.disc(13, y, 4).line([(25, y), (53, y)])
for y in (10, 35):
    for x in (10, 35):
        grid.box(x, y, x + 19, y + 19, 3)
icon("list", lines)
icon("grid", grid)
icon("sort", Pen().line([(12, 18), (52, 18)]).line([(12, 32), (40, 32)]).line([(12, 46), (28, 46)]))
icon("filter", Pen().fill([(8, 12), (56, 12), (37, 34), (37, 54), (27, 48), (27, 34)]))
icon("image", Pen().box(7, 12, 57, 52, 6).box(12, 17, 52, 47, 2, 0).disc(22, 26, 4.5)
     .fill([(13, 46), (27, 32), (34, 39), (42, 28), (51, 46)]))
icon("leaderboard", Pen().box(8, 32, 22, 54, 2).box(25, 12, 39, 54, 2).box(42, 23, 56, 54, 2))
icon("smile", Pen().ring(32, 32, 25, 5).disc(23, 26, 4).disc(41, 26, 4).arc(32, 32, 13, 25, 155, 5))
icon("controller", Pen().box(6, 18, 58, 46, 14).disc(14, 42, 9).disc(50, 42, 9)
     .line([(20, 24), (20, 38)], 5, 0).line([(13, 31), (27, 31)], 5, 0)
     .disc(48, 27, 3.2, 0).disc(41, 34, 3.2, 0))
icon("coin", Pen().ring(32, 32, 25, 5).ring(32, 32, 16, 4))
icon("gem", Pen().line([(18, 14), (46, 14), (55, 27), (32, 53), (9, 27)], 5, closed=True)
     .line([(9, 27), (55, 27)], 4).line([(24, 27), (32, 50), (40, 27)], 4))
icon("crown", Pen().fill([(9, 20), (21, 32), (32, 13), (43, 32), (55, 20), (50, 50), (14, 50)])
     .disc(9, 19, 4).disc(32, 12, 4).disc(55, 19, 4))
shield = [(32, 8), (52, 15), (51, 34), (44, 46), (32, 56), (20, 46), (13, 34), (12, 15)]
icon("shield", Pen().fill(shield).line(shield, 3, closed=True).line([(23, 31), (30, 39), (42, 24)], 5, 0))
icon("shield-off", struck(Pen().fill(shield).line(shield, 3, closed=True)))
icon("no-connection", struck(Pen().arc(32, 50, 38, 230, 310, 6).arc(32, 50, 24, 230, 310, 6).disc(32, 49, 5)))
icon("eye", Pen().arc(32, 52, 34, 222, 318, 5).arc(32, 12, 34, 42, 138, 5).disc(32, 32, 9))
icon("globe", Pen().ring(32, 32, 25, 5).line([(8, 32), (56, 32)], 4).line([(32, 8), (32, 56)], 4)
     .arc(52, 32, 31, 130, 230, 4).arc(12, 32, 31, -50, 50, 4))
icon("move", Pen().line([(32, 10), (32, 54)], 5).line([(10, 32), (54, 32)], 5)
     .line([(24, 17), (32, 9), (40, 17)], 5).line([(24, 47), (32, 55), (40, 47)], 5)
     .line([(17, 24), (9, 32), (17, 40)], 5).line([(47, 24), (55, 32), (47, 40)], 5))
icon("rotate", Pen().arc(32, 32, 21, 200, 340, 5).arc(32, 32, 21, 20, 160, 5)
     .fill([(44, 27), (61, 27), (54, 12)]).fill([(20, 37), (3, 37), (10, 52)]))
icon("pin", Pen().disc(32, 24, 17).fill([(17, 31), (47, 31), (32, 57)]).disc(32, 24, 6.5, 0))
thumb = lambda: (Pen().box(9, 29, 19, 54, 2).box(22, 29, 53, 54, 6)
                 .fill([(22, 32), (31, 9), (39, 12), (37, 31)]).disc(35, 12, 4.5))
icon("thumb-up", thumb())
icon("thumb-down", thumb().turned(180))
icon("mouse-lock", Pen().ring(32, 32, 20, 5).disc(32, 32, 5))
icon("mouse-lock-on", Pen().disc(32, 32, 24).disc(32, 32, 13, 0).disc(32, 32, 6))
icon("package", Pen().line([(32, 9), (53, 20), (53, 44), (32, 55), (11, 44), (11, 20)], 5, closed=True)
     .line([(11, 20), (32, 31), (53, 20)], 5).line([(32, 31), (32, 55)], 5))
icon("script", Pen().line([(22, 18), (8, 32), (22, 46)]).line([(42, 18), (56, 32), (42, 46)])
     .line([(36, 12), (28, 52)], 5))
icon("checkbox", Pen().box(10, 10, 54, 54, 7, wide=5))
icon("checkbox-checked", Pen().box(10, 10, 54, 54, 7).line([(20, 33), (29, 42), (45, 23)], 6, 0))
icon("checkbox-mixed", Pen().box(10, 10, 54, 54, 7).line([(21, 32), (43, 32)], 6, 0))
icon("diamond", Pen().fill([(32, 10), (54, 32), (32, 54), (10, 32)]))
icon("dot", Pen().disc(32, 32, 14))
icon("divider", Pen().line([(32, 8), (32, 56)], 3))
icon("success", Pen().disc(32, 32, 25).line([(20, 33), (29, 42), (45, 23)], 6, 0), (64, 190, 100))
icon("cross-red", Pen().line(cross[0], 9).line(cross[1], 9), (226, 62, 62))
icon("warning-yellow", Pen().line([(32, 13), (54, 51), (10, 51)], 7, closed=True)
     .fill([(32, 13), (54, 51), (10, 51)]).line([(32, 26), (32, 37)], 5, 0).disc(32, 45, 3, 0), (246, 190, 50))
icon("pinch", Pen().line([(38, 26), (54, 10)], 5).line([(26, 38), (10, 54)], 5)
     .line([(42, 10), (54, 10), (54, 22)], 5).line([(10, 42), (10, 54), (22, 54)], 5))
icon("tap", Pen().ring(32, 24, 17, 4).line([(32, 25), (32, 52)], 9).box(20, 42, 48, 62, 8))
# A ring that fades round to nothing, to be turned.
ys, xs = np.mgrid[0:64, 0:64] - 31.5
sweep = (np.degrees(np.arctan2(ys, xs)) + 90) % 360 / 360
save("icons/spinner", WHITE, Pen().ring(32, 32, 26, 6).mask() * sweep)


# ---- Plain shapes, 9-slice panels and light
def shape(name, pen, colour=WHITE, strength=1.0):
    save("shapes/" + name, colour, pen.mask() * strength)


save("shapes/clear", WHITE, np.zeros((8, 8)))
save("shapes/square-white", WHITE, np.ones((8, 8)))
save("shapes/square-black", (0, 0, 0), np.ones((8, 8)))
save("shapes/square-green", (76, 190, 90), np.ones((8, 8)))
save("shapes/square-dark", DARK, np.ones((8, 8)) * .8)
shape("circle-white", Pen(128).disc(32, 32, 31.5))
shape("circle-black", Pen(128).disc(32, 32, 31.5), (0, 0, 0))
shape("circle-outline", Pen(128).ring(32, 32, 31, 3))
shape("circle-dark", Pen(128).disc(32, 32, 31.5), DARK, .75)
shape("quarter-circle", Pen().disc(64, 64, 64))
shape("circle-cutout", Pen(128).box(0, 0, 64, 64).disc(32, 32, 31.5, 0))
# Panels are 32 pixels a side with corners of 8, to be cut into nine at 8 and 24 or drawn whole.
panel = lambda: Pen(32).box(0, 0, 64, 64, 16)
shape("panel-white", panel())
shape("panel-dark", panel(), DARK, .8)
shape("panel-outline", Pen(32).box(0, 0, 63.9, 63.9, 16, wide=4))
shape("panel-top", panel().box(0, 32, 64, 64))
shape("panel-bottom", panel().box(0, 0, 64, 32))
shape("panel-left", panel().box(32, 0, 64, 64))
shape("panel-right", panel().box(0, 0, 32, 64))
for name, colour in (("grey", (120, 124, 132)), ("blue", (50, 130, 230)), ("red", (214, 62, 62)),
                     ("orange", (240, 150, 40))):
    shape("panel-" + name, panel(), colour)
bubble = lambda: Pen().box(0, 0, 64, 52, 12).fill([(24, 50), (40, 50), (32, 64)])
for name, colour in (("white", WHITE), ("blue", (90, 160, 240)), ("green", (110, 200, 120)),
                     ("red", (236, 110, 110))):
    shape("bubble-" + name, bubble(), colour)
shape("bubble-tail", Pen().fill([(8, 0), (56, 0), (32, 40)]))
shape("selection", Pen().box(1, 1, 63, 63, 8, wide=4))
shape("line-dashed", Pen().box(0, 29, 20, 35).box(32, 29, 52, 35))
shape("line-dashed-upright", Pen().box(29, 0, 35, 20).box(29, 32, 35, 52))

unit = lambda n: (np.arange(n) + .5) / n
soft = lambda t: np.clip(t, 0, 1) ** 2 * (3 - 2 * np.clip(t, 0, 1))
x, y = np.meshgrid(unit(128) * 2 - 1, unit(128) * 2 - 1)
far = np.hypot(x, y)
save("shapes/gradient", WHITE, np.repeat(1 - unit(64)[:, None], 8, 1))
save("shapes/vignette", (0, 0, 0), soft((far - .55) / .85) * .85)
save("shapes/vignette-red", (200, 20, 20), soft((far - .5) / .8) * .8)
box = np.hypot(np.maximum(abs(x) - .45, 0), np.maximum(abs(y) - .45, 0))
save("shapes/shadow", (0, 0, 0), soft(1 - box / .5) * .55)
for cells in (2, 4, 16):
    lines = np.zeros((128, 128))
    step = 128 // cells
    for n in range(0, 128, step):
        lines[n] = lines[:, n] = 1
    save(f"shapes/grid-{cells}", WHITE, lines * .8)
squares = (np.add.outer(np.arange(64) // 32, np.arange(64) // 32) % 2)[..., None]
save("shapes/checks", squares * np.array([150, 152, 158]) + (1 - squares) * np.array([190, 192, 198]),
     np.ones((64, 64)))
stripes = ((np.add.outer(np.arange(64), np.arange(64)) // 16) % 2)[..., None]
save("shapes/stripes", stripes * np.array([60.] * 3) + (1 - stripes) * np.array([80.] * 3), np.ones((64, 64)))
picture = (Pen(128).box(12, 16, 52, 48, 4, wide=3).disc(23, 27, 3.6)
           .fill([(16, 44), (27, 32), (33, 38), (41, 27), (49, 44)]))
save("shapes/image-placeholder", *over(((205, 207, 212), np.ones((128, 128))), ((140, 143, 150), picture.mask())))
save("shapes/shimmer", WHITE, np.tile(np.sin(np.pi * unit(128)) ** 2 * .5, (8, 1)))


# ---- Buttons and keys: what is on them cut out, so that a colour given to the image is the button's
def button(name, pen):
    save("buttons/" + name, WHITE, pen.mask())


for letter in "abxy":
    button("letter-" + letter, Pen().disc(32, 32, 28).text(letter.upper(), 42, 32, 31, 0))
for words in ("LB", "RB", "L1", "R1"):
    button(words.lower(), Pen().box(4, 16, 60, 48, 10).text(words, 28, 32, 31, 0))
for words in ("LT", "RT", "L2", "R2"):
    button(words.lower(), Pen().box(10, 6, 54, 58, 8).box(10, 6, 54, 34, 20).text(words, 28, 32, 34, 0))
for words in ("LS", "RS", "L3", "R3", "L", "R"):
    button("stick-" + words.lower(), Pen().ring(32, 32, 29, 4).disc(32, 32, 21).text(words, 26, 32, 31, 0))
for words in "LR":
    pen = Pen().disc(32, 32, 16).text(words, 24, 32, 31, 0)
    for n in range(4):
        pen.turned(90).fill([(24, 12), (40, 12), (32, 2)])
    button(f"stick-{words.lower()}-ways", pen)


def pad(way=None):
    pen = Pen().box(23, 5, 41, 59, 4).box(5, 23, 59, 41, 4)
    return pen if way is None else pen.box(26, 8, 38, 24, 2, 0)


for turn, way in ((0, "up"), (90, "right"), (180, "down"), (270, "left")):
    button("pad-" + way, pad(way).turned(turn))
face = lambda: Pen().disc(32, 32, 28)
button("shape-cross", face().line([(21, 21), (43, 43)], 5, 0).line([(43, 21), (21, 43)], 5, 0))
button("shape-circle", face().disc(32, 32, 15, 0).disc(32, 32, 10))
button("shape-square", face().box(19, 19, 45, 45, 1, 0).box(24, 24, 40, 40))
button("shape-triangle", face().line([(32, 17), (46, 41), (18, 41)], 5, 0, True))
button("start", face().line([(20, 23), (44, 23)], 5, 0).line([(20, 32), (44, 32)], 5, 0).line([(20, 41), (44, 41)], 5, 0))
button("select", face().box(17, 18, 38, 36, 2, 0).box(21, 22, 34, 32).box(26, 28, 47, 46, 2, 0).box(30, 32, 43, 42))
button("share", face().line([(32, 40), (32, 17)], 5, 0).line([(23, 26), (32, 17), (41, 26)], 5, 0)
       .line([(20, 36), (20, 46), (44, 46), (44, 36)], 5, 0))
button("touchpad", Pen().box(4, 14, 60, 50, 8).box(9, 19, 55, 45, 5, 0).box(12, 22, 52, 42, 3))

key = lambda: Pen().box(5, 5, 59, 59, 10, wide=4)
button("key", key())
for name, words, y in (("apostrophe", "'", 42), ("comma", ",", 24), ("period", ".", 22), ("grave", "`", 44)):
    button("key-" + name, key().text(words, 48, 32, y))
button("key-shift", key().line([(32, 16), (47, 32), (38, 32), (38, 46), (26, 46), (26, 32), (17, 32)], 4, closed=True))
button("key-backspace", key().line([(48, 32), (17, 32)], 5).line([(28, 21), (17, 32), (28, 43)], 5))
button("key-return", key().line([(46, 19), (46, 36), (18, 36)], 5).line([(27, 27), (18, 36), (27, 45)], 5))
button("key-tab", key().line([(15, 32), (40, 32)], 5).line([(31, 22), (41, 32), (31, 42)], 5).line([(48, 21), (48, 43)], 5))
button("key-space", key().line([(17, 30), (17, 40), (47, 40), (47, 30)], 5))
loops = key().line([(26, 26), (38, 26), (38, 38), (26, 38)], 3.5, closed=True)
for cx, cy, start in ((22, 22, 90), (42, 22, 180), (42, 42, 270), (22, 42, 0)):
    loops.arc(cx, cy, 4, start, start + 270, 3.5)
button("key-command", loops)
button("key-option", key().line([(17, 22), (26, 22), (38, 43), (47, 43)], 4.5).line([(37, 22), (47, 22)], 4.5))


def touch(name, mark):
    """A round control for a finger: a ring and a mark on a faint ground, and a full one when pressed."""
    ground = Pen(128).disc(32, 32, 31).mask()
    ring = np.maximum(Pen(128).ring(32, 32, 31, 2).mask(), mark(Pen(128), 255).mask())
    save(f"buttons/touch-{name}", *over(((0, 0, 0), ground * .35), (WHITE, ring * .9)))
    save(f"buttons/touch-{name}-pressed", WHITE, mark(Pen(128).disc(32, 32, 31), 0).mask() * .8)


touch("jump", lambda p, ink: p.line([(32, 48), (32, 18)], 6, ink).line([(20, 30), (32, 18), (44, 30)], 6, ink))
touch("crouch", lambda p, ink: p.line([(20, 22), (32, 33), (44, 22)], 6, ink).line([(18, 45), (46, 45)], 6, ink))
touch("sprint", lambda p, ink: p.line([(19, 20), (31, 32), (19, 44)], 6, ink).line([(34, 20), (46, 32), (34, 44)], 6, ink))
touch("strafe", lambda p, ink: p.line([(15, 32), (49, 32)], 5, ink).line([(23, 23), (14, 32), (23, 41)], 5, ink)
      .line([(41, 23), (50, 32), (41, 41)], 5, ink))
touch("aim", lambda p, ink: p.line([(32, 15), (32, 26)], 5, ink).line([(32, 38), (32, 49)], 5, ink)
      .line([(15, 32), (26, 32)], 5, ink).line([(38, 32), (49, 32)], 5, ink).disc(32, 32, 2.6, ink))


# ---- Particles: white with the shape in the alpha, as the engine's own are, clear at the edge
x, y = np.meshgrid(unit(256) * 2 - 1, unit(256) * 2 - 1)
far, turn = np.hypot(x, y), np.arctan2(y, x)
edge = 1 - soft((np.maximum(abs(x), abs(y)) - .86) / .13)
rng = np.random.default_rng(11)


def particle(name, alpha):
    # 32 levels, which no eye tells from 256 in a soft particle and a file is half as large with.
    save("particles/" + name, WHITE, np.round(np.clip(alpha * edge, 0, 1) * 31) / 31)


particle("shockwave", np.exp(-((far - .74) / .07) ** 2) + .25 * soft(far / .74) * (far < .74))
rays = np.zeros_like(far)
for at in rng.uniform(-np.pi, np.pi, 40):
    off = (turn - at + np.pi) % (2 * np.pi) - np.pi
    start, wide = rng.uniform(.2, .5), rng.uniform(.012, .03)
    rays += np.exp(-(off * far / wide) ** 2) * soft((far - start) / .3) * soft((.95 - far) / .25) * rng.uniform(.5, 1)
particle("implosion", rays)
sparks = np.zeros_like(far)
for _ in range(16):
    cx, cy, r = *rng.uniform(-.7, .7, 2), rng.uniform(.02, .05)
    sparks += np.exp(-((x - cx) ** 2 + (y - cy) ** 2) / r ** 2)
particle("sparks", sparks)
particle("shell", soft(far / .9) ** 3 * soft((.96 - far) / .08) + .1 * (far < .9))
particle("vortex", (.5 + .5 * np.sin(3 * turn + 14 * far)) ** 2 * soft(1 - far / .95) * soft(far / .12))
save("particles/square", WHITE, np.ones((16, 16)))
particle("dot", 1 - soft((far - .84) / .05))


def ramp(name, stops):
    """A colour for each moment of a life, from left to right."""
    at, colours = zip(*stops)
    row = np.stack([np.interp(unit(64), at, [c[n] for c in colours]) for n in range(3)], 1)
    save("particles/ramp-" + name, np.repeat(row[None], 8, 0), np.ones((8, 64)))


ramp("fire", [(0, (255, 250, 220)), (.3, (255, 200, 70)), (.65, (230, 80, 20)), (1, (40, 16, 12))])
ramp("smoke", [(0, (230, 230, 230)), (1, (120, 120, 120))])
ramp("sparkles", [(0, WHITE), (1, (255, 236, 160))])
ramp("field", [(0, (200, 230, 255)), (1, (70, 130, 255))])


# ---- Pointers: 64 pixels a side with the point in the middle, where the pointer holds an image
def pointer(name, draw, strength=1.0):
    """White edged in dark, so that it shows on any ground. `draw` draws it a little wider."""
    inner, outer = draw(Pen(), 0).mask(), draw(Pen(), 2.4).mask()
    colour, alpha = over((DARK, outer), (WHITE, inner))
    save("cursors/" + name, colour, alpha * strength)


def outline(pen, points, more):
    pen.fill(points)
    return pen.line(points, more, closed=True) if more else pen


# The outline of the engine's own arrow, in crates/scene/src/pictures/cursors.rs.
ARROW = [(x + 30, y + 30) for x, y in ((2, 2), (2, 18), (6, 14.2), (9.2, 21), (11.8, 19.8), (8.7, 13.2), (14, 13.2))]
pointer("arrow", lambda p, more: outline(p, ARROW, more))
pointer("arrow-far", lambda p, more: outline(p, ARROW, more), .5)


def hand(pen, more, shut=False, one=True):
    tops = [22 if shut else 12, 0, 1, 3] if not one else [0, 9, 10, 12]
    if shut:
        tops = [9, 8, 9, 11]
    for n, top in enumerate(tops):
        pen.line([(32 + n * 4.4, 33 + top), (32 + n * 4.4, 50)], 4 + more)
    pen.line([(27, 44 if not shut else 46), (33, 50)], 4 + more)
    return pen.box(30 - more / 2, 44 - more / 2, 47.2 + more / 2, 56 + more / 2, 4)


pointer("hand", hand)
pointer("hand-open", lambda p, more: hand(p, more, one=False))
pointer("hand-closed", lambda p, more: hand(p, more, shut=True))


def ring(pen, r, more, wide=2):
    return pen.ring(32, 32, r + (wide + more) / 2, wide + more)


def sight(pen, more, gap=6):
    for turn in range(4):
        pen.turned(90).line([(32, 32 - gap), (32, 18)], 2 + more)
    return pen


pointer("cross", lambda p, more: p.line([(32, 20), (32, 44)], 1.6 + more).line([(20, 32), (44, 32)], 1.6 + more))
pointer("gun", lambda p, more: ring(sight(p, more), 10, more))


pointer("gun-wait", lambda p, more: p.arc(32, 32, 11, -90, 150, 2.4 + more).disc(32, 32, 1.6 + more / 2))
pointer("wait", lambda p, more: p.arc(32, 32, 10, -90, 180, 3.4 + more))
pointer("mouse-lock", lambda p, more: ring(p, 8, more, 2.5).disc(32, 32, 1.75 + more / 2))
pointer("ring", lambda p, more: ring(p, 11, more, 2.5))
pointer("ring-pressed", lambda p, more: ring(p, 7, more, 3.5))
pointer("text", lambda p, more: p.line([(32, 21), (32, 43)], 1.6 + more)
        .line([(28, 20), (36, 20)], 1.6 + more).line([(28, 44), (36, 44)], 1.6 + more))
pointer("forbidden", lambda p, more: ring(p, 9, more, 3).line([(25.6, 25.6), (38.4, 38.4)], 3 + more))


def ways(pen, more, turns, long=12):
    for turn in turns:
        pen.turned(-turn)
        pen.line([(32, 32), (32, 32 - long)], 2 + more)
        pen.line([(28, 36 - long), (32, 32 - long), (36, 36 - long)], 2 + more)
        pen.turned(turn)
    return pen


for name, turns in (("size-ns", (0, 180)), ("size-ew", (90, 270)), ("size-nesw", (45, 225)),
                    ("size-nwse", (135, 315)), ("size-all", (0, 90, 180, 270))):
    pointer(name, lambda p, more, turns=turns: ways(p, more, turns))
