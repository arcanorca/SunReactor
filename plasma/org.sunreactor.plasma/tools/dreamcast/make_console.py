#!/usr/bin/env python3
"""The parts of the Dreamcast skin taken from captures of the console's own menu.

    tools/dreamcast/make_console.py KDE2027 ASSETS

KDE2027 is a folder of captures of the console's menu (read only, not in this
repository). Writes to ASSETS:
  digits-day.png, digits-night.png  the header's figures, 11x15 cells: 0-9 / . : -
  water-day.jpg, water-night.jpg    the menu's water without anything on it
"""
import sys, pathlib
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

SRC, OUT = map(pathlib.Path, sys.argv[1:3])
FC = SRC / ".build/flycast"
menu = SRC / "preview/bios/menu.png"
load = lambda p: np.asarray(Image.open(p).convert("RGB")).astype(float)

# --- the header's figures: two capture pixels are one of the console's ----------
W, H = 11, 15
def cell(path, i):
    a = load(path).mean(2)[91:91 + 2 * H, 873 + 22 * i:873 + 22 * i + 2 * W]
    q = a.reshape(H, 2, W, 2).mean((1, 3))
    return np.clip((176 - q) / (176 - 38), 0, 1)
g = {"0": cell(menu, 11), "1": cell(menu, 0), "2": cell(menu, 1), "4": cell(menu, 4), "6": cell(menu, 9),
     "8": cell(menu, 15), "/": cell(menu, 2), ":": cell(menu, 13),
     "3": cell(FC / "aX/9.png", 12), "5": cell(FC / "aY/10.png", 15), ".": cell(FC / "aY/10.png", 2)}
def drawn(*lines):
    k = 16
    im = Image.new("L", (W * k, H * k)); d = ImageDraw.Draw(im)
    for pts in lines:
        d.line([(x * k, y * k) for x, y in pts], fill=255, width=int(2.1 * k), joint="curve")
    return np.asarray(im.resize((W, H), Image.BOX)) / 255
g["9"] = g["6"][::-1, ::-1]
g["7"] = drawn([(1, 2), (10, 2)], [(9.2, 2), (6.2, 7.5), (4.8, 13.6)])
g["-"] = drawn([(2.5, 8), (8.5, 8)])
strip = np.concatenate([g[c] for c in "0123456789/.:-"], 1)
for name, ink in (("day", (34, 34, 36)), ("night", (226, 229, 240))):
    a = np.zeros((*strip.shape, 4), "uint8"); a[..., :3] = ink; a[..., 3] = (strip * 255).round()
    Image.fromarray(a).save(OUT / f"digits-{name}.png")

# --- the water: frames of the moving menu, what stands on it masked out ----------
def rect(m, *r):
    for x0, y0, x1, y1 in r: m[y0:y1, x0:x1] = True
base = np.asarray(Image.open(FC / "hP/4.png").convert("RGB").resize((1280, 960), Image.BOX)).astype(float)
hole = np.zeros((960, 1280), bool)
rect(hole, (105, 165, 450, 370), (830, 165, 1175, 370), (370, 370, 910, 610), (125, 750, 270, 885), (275, 768, 1185, 872))
def fill(a, hole):
    """Laplace fill, coarse to fine: the water behind a control is smooth."""
    a = a.copy(); n = 5
    lv = [(a, hole)]
    for _ in range(n):
        b, h = lv[-1]; w = (~h).astype(float)
        b2 = b[::2, ::2] * w[::2, ::2, None] + b[1::2, ::2] * w[1::2, ::2, None] + b[::2, 1::2] * w[::2, 1::2, None] + b[1::2, 1::2] * w[1::2, 1::2, None]
        s = w[::2, ::2] + w[1::2, ::2] + w[::2, 1::2] + w[1::2, 1::2]
        lv.append((b2 / np.maximum(s, 1)[..., None], s == 0))
    cur = None
    for b, h in lv[::-1]:
        b = b.copy()
        if cur is None: b[h] = b[~h].mean(0)
        else: b[h] = np.repeat(np.repeat(cur, 2, 0), 2, 1)[h]
        for _ in range(300 if b.shape[0] < 300 else 40):
            p = np.pad(b, ((1, 1), (1, 1), (0, 0)), "edge")
            b[h] = ((p[:-2, 1:-1] + p[2:, 1:-1] + p[1:-1, :-2] + p[1:-1, 2:]) / 4)[h]
        cur = b
    return cur
water = fill(base, hole)[124:, 170:1110]          # what lies under the header, its ring from edge to edge
day = Image.fromarray(water.clip(0, 255).astype("uint8")).resize((800, 1200), Image.BICUBIC)
day.save(OUT / "water-day.jpg", quality=93, subsampling=0)
# Night: the same water, its light mapped to navy.
a = np.asarray(day).astype(float) @ (.3, .55, .15)
t = np.clip((a - 88) / (205 - 88), 0, 1)
stops = np.array([(13, 17, 48), (27, 36, 92), (50, 63, 130), (82, 97, 164)], float)
night = np.stack([np.interp(t, (0, .4, .75, 1), stops[:, c]) for c in range(3)], -1)
Image.fromarray(night.astype("uint8")).save(OUT / "water-night.jpg", quality=93, subsampling=0)
