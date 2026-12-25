#!/usr/bin/env python3
"""Trims the rendered objects and sets each whole into its own frame: one visual size, a clear
margin on all four sides.      fit_objects.py RENDERS ASSETS"""
import sys, pathlib
from PIL import Image

FRAME, MARGIN, SIZE = 320, 24, 236      # SIZE: the side of the square an object's box is worth
src, out = map(pathlib.Path, sys.argv[1:3])
for f in sorted(src.glob("*.png")):
    im = Image.open(f).convert("RGBA")
    box = im.getchannel("A").point(lambda a: 255 if a > 2 else 0).getbbox()
    assert box[0] > 1 and box[1] > 1 and box[2] < im.width - 1 and box[3] < im.height - 1, f"{f.name} is cut by the camera"
    im = im.crop(box); w, h = im.size
    if f.stem == "ball":                # the slider's handle: edge to edge, its size is the slider's
        im.convert("RGBa").resize((128, 128), Image.LANCZOS).convert("RGBA").save(out.parent / "ball.png"); continue
    k = min(SIZE / (w * h) ** .5, (FRAME - 2 * MARGIN) / max(w, h))
    im = im.convert("RGBa").resize((round(w * k), round(h * k)), Image.LANCZOS).convert("RGBA")
    frame = Image.new("RGBA", (FRAME, FRAME)); frame.paste(im, ((FRAME - im.width) // 2, (FRAME - im.height) // 2))
    frame.save(out / f.name, optimize=True); print(f.stem, im.size)
