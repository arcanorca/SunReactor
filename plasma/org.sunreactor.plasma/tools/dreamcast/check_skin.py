#!/usr/bin/env python3
"""Fails when a weather object of the dreamcast skin comes near its picture's frame, or is not
of the same visual size as the others (reads the PNGs' alpha; needs ImageMagick), or when
DcStyle.draws() claims a letter the console's face does not have (needs fc-query)."""
import pathlib, re, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parents[2] / "package/contents/ui/skins/dreamcast"
wanted = set(re.findall(r'"(\w+)"', (HERE / "DcWeatherIcon.qml").read_text().split("assetName")[1].split("Image {")[0]))
wanted = (wanted - {"clear", "partly_cloudy"}) & (names := {f.stem for f in (HERE / "assets/weather").glob("*.png")})
bad = [] if len(wanted) == 14 else [f"expected 14 objects, found {sorted(wanted)}"]
bad += [f"{n}.png is not used" for n in sorted(names - wanted)]
for f in sorted((HERE / "assets/weather").glob("*.png")):
    w, h, bw, bh, x, y = map(int, subprocess.check_output(["magick", f, "-alpha", "extract", "-threshold", "0", "-format",
        "%w %h %@", "info:"], text=True).replace("x", " ").replace("+", " ").split())
    sides = (x, y, w - x - bw, h - y - bh)
    if min(sides) < 0.05 * w: bad.append(f"{f.name}: margins {sides} of {w}, at least {0.05 * w:.0f} wanted")
    if not 0.62 <= (bw * bh) ** .5 / w <= 0.78: bad.append(f"{f.name}: visual size {(bw * bh) ** .5 / w:.2f}, 0.62-0.78 wanted")
claimed = re.search(r"return /\^(\[.*?\])\*\$/", (HERE / "DcStyle.qml").read_text()).group(1)
ranges = subprocess.check_output(["fc-query", "--format", "%{charset}", HERE / "assets/fonts/DCSystem-Bold.ttf"], text=True)
has = {c for r in ranges.split() for c in range(int(r.split("-")[0], 16), int(r.split("-")[-1], 16) + 1)}
lacks = [chr(c) for c in range(0x20, 0x3000) if re.match(claimed, chr(c)) and c not in has]
if lacks: bad.append("DcStyle.draws() claims letters the face lacks: " + " ".join(lacks))
print("\n".join(bad) or f"{len(wanted)} objects whole and even, the face has every letter it claims"); sys.exit(bool(bad))
