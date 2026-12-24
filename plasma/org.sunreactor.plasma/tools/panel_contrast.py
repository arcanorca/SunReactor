#!/usr/bin/env python3
"""Contrast of the panel form as rendered: 3:1 for the graphic, 4.5:1 for text.

    tools/panel_contrast.py DIR...      # DIR holds shot.sh --views panel-h PNGs

A horizontal panel shot is cut into runs of columns that differ from the panel's
own colour: the first run is the graphic, the others are text. A run that draws
its own ground (a tile covering most of it) is measured against that ground.
Prints one line per picture under a limit and exits 1 if there is one.
"""

import collections
import pathlib
import sys

from PIL import Image


def luminance(colour):
    def linear(v):
        v /= 255
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4

    r, g, b = (linear(v) for v in colour)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b):
    high, low = sorted((luminance(a), luminance(b)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def common(pixels):
    """The most frequent colour and the share of pixels that have it."""
    colour, count = collections.Counter(pixels).most_common(1)[0]
    return colour, count / len(pixels)


def rgb(image):
    return list(zip(*[iter(image.tobytes())] * 3))


def runs(image, ground, gap=4):
    pixels = image.load()
    marked = [x for x in range(image.width)
              if any(contrast(pixels[x, y], ground) > 1.12 for y in range(image.height))]
    out = []
    for x in marked:
        if out and x - out[-1][1] <= gap:
            out[-1][1] = x
        else:
            out.append([x, x])
    return [(a, b + 1) for a, b in out if b - a >= 2]


def measure(image, box, ground):
    """The contrast of what one run draws, or None for nothing."""
    crop = image.crop(box)
    rows = [y for y in range(crop.height)
            if any(contrast(crop.getpixel((x, y)), ground) > 1.12 for x in range(crop.width))]
    if not rows:
        return None
    pixels = rgb(crop.crop((0, rows[0], crop.width, rows[-1] + 1)))
    tile, share = common(pixels)
    if share > 0.3 and contrast(tile, ground) > 1.05:
        ground = tile
    values = sorted(c for c in (contrast(p, ground) for p in pixels) if c > 1.15)
    if not values:
        return None
    # Text is read by its glyph cores, a drawing by the line or arc that carries
    # its value: neither by antialiasing nor by the faint track behind.
    return values[int(len(values) * 0.92)]


def check(path):
    image = Image.open(path).convert("RGB")
    ground = common(rgb(image))[0]  # the panel fills most of its own picture
    bad = []
    found = runs(image, ground)
    if not found:
        return ["nothing drawn"]
    # The labels are measured as one: a degree sign alone is mostly antialiasing.
    if len(found) > 2:
        found = [found[0], (found[1][0], found[-1][1])]
    for index, (left, right) in enumerate(found):
        text = index > 0
        value = measure(image, (left, 0, right, image.height), ground)
        limit = 4.5 if text else 3.0
        if value is not None and value < limit - 0.05:
            bad.append(f"{'text' if text else 'graphic'} {value:.2f} (x {left}-{right})")
    return bad


def main(folders):
    failures = 0
    total = 0
    for folder in folders:
        for path in sorted(pathlib.Path(folder).glob("*.png")):
            total += 1
            bad = check(path)
            if bad:
                failures += 1
                print(f"{path.parent.name}/{path.name}: {'; '.join(bad)}")
    print(f"{total} pictures, {failures} under 3:1 (graphic) or 4.5:1 (text)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
