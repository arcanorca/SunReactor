#!/usr/bin/env python3
"""Contrast of the popup's text as rendered: 4.5:1, or 3:1 for large text.

    tools/shot.sh --views popup --audit --config auditDump=1 --out DIR ...
    tools/text_contrast.py DIR...

For every text item the layout audit saw, the most frequent colour in its box is
the ground and the strongest pixels are the ink. Prints the weakest picture of
every text under its limit and exits 1 if there is one.
"""

import collections
import json
import pathlib
import re
import sys

from PIL import Image

from panel_contrast import common, contrast, rgb

# Containers that carry a text property but draw it through a child.
CONTROLS = re.compile(r"(Button|TabBar|ListView|Field|ComboBox|Switch|Slider|CheckBox|Delegate|Page|Menu)")
# A box at least this high holds WCAG's large text.
LARGE = 24


def records(log, tag):
    for line in log:
        if f"{tag} " in line:
            yield json.loads(line.split(f"{tag} ", 1)[1])


def texts(png):
    """(contrast, box height, text) of every text item drawn in one picture."""
    image = Image.open(png).convert("RGB")
    log = png.with_suffix(".log").read_text(errors="replace").splitlines()
    meta = next(records(log, "SUNREACTOR_AUDIT_META"), None)
    if meta is None:
        return
    origin = next(records(log, "SUNREACTOR_HARNESS_POPUP"), {"x": 0, "y": 0})
    scale = meta["dpr"]
    for node in records(log, "SUNREACTOR_AUDIT_NODE"):
        text, box = node.get("text"), node["box"]
        if not text or not text.strip() or not box or box["h"] < 6 or box["w"] < 4:
            continue
        if box["t"] < 0 or box["b"] > meta["popupHeight"] + 1:
            continue
        item = node["path"].split("/")[-1]
        if CONTROLS.search(item) and not re.search("Text|Label", item):
            continue
        left = max(0, int((box["l"] + origin["x"]) * scale))
        top = max(0, int((box["t"] + origin["y"]) * scale))
        right = min(image.width, int((box["r"] + origin["x"]) * scale + 0.5))
        bottom = min(image.height, int((box["b"] + origin["y"]) * scale + 0.5))
        if right <= left or bottom <= top:
            continue
        pixels = rgb(image.crop((left, top, right, bottom)))
        # Near colours count as one ground (gradients, dithering).
        coarse = common([(r >> 3, g >> 3, b >> 3) for r, g, b in pixels])[0]
        same = [p for p in pixels if (p[0] >> 3, p[1] >> 3, p[2] >> 3) == coarse]
        ground = tuple(sum(c) // len(same) for c in zip(*same))
        values = sorted(contrast(p, ground) for p in pixels)
        # A short word in a wide box is under one percent of its pixels.
        ink = values[-max(1, len(values) // 300)]
        if ink > 1.15:  # else nothing is drawn here
            yield ink, box["h"], text


def main(folders):
    worst = collections.defaultdict(list)
    total = 0
    for folder in folders:
        for png in sorted(pathlib.Path(folder).glob("*.png")):
            total += 1
            for value, height, text in texts(png):
                if value < (3.0 if height >= LARGE else 4.5) - 0.05:
                    worst[(png.stem, text)].append(value)
    for (name, text), values in sorted(worst.items()):
        print(f"{name}: {min(values):.2f} {text!r}")
    print(f"{total} pictures, {len(worst)} texts under 4.5:1 (3:1 when large)")
    return 1 if worst else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
