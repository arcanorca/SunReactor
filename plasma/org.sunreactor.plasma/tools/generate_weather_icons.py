#!/usr/bin/env python3
"""Weather sprites of the pixel family, as two indexed atlases.

The drawings are written out below as text rows, one character per art pixel;
nothing is computed from geometry. They follow Pixelarticons by Gerrit Halfmann
(MIT, https://github.com/halfmage/pixelarticons): the 24 px clear night's moon
is that set's pixels, the other parts are drawn by hand in its manner, on both
grids. See contents/fonts/FONTS-LICENSES.txt.

One cloud for every condition, of three round lobes: high when something falls
out of it, low when something is behind it. A body behind it (sun, moon, the
second cloud) keeps a clear pixel from it.

Each pixel of an atlas is a *role*, not a colour; skins/pixel/Sprites.js holds
the colours of each machine. Keep ROLES, ATLAS_ORDER and it in step.

  icons/pixel/weather16.png   frames of 16x16, for places under 24 device px
  icons/pixel/weather24.png   the same frames drawn for 24x24
  icons/pixel/ui8.png         the pause symbol of the panel

Run:  python3 tools/generate_weather_icons.py
"""

from __future__ import annotations

from pathlib import Path

PIXEL_DIR = Path(__file__).resolve().parent.parent / "package" / "contents" / "icons" / "pixel"

# Character -> role index: none, outline, cloud, second cloud, sun, ray, moon,
# water, snow, bolt, fog, the cloud of no reading.
ROLES = ".#cdsrmwnbfu"

ATLAS_ORDER = [
    "clear-day", "clear-night", "partly-cloudy-day", "partly-cloudy-night", "cloudy",
    "drizzle", "rain", "heavy-rain", "thunderstorm", "snow", "mist", "fog", "unknown",
]


def rows(text: str) -> list[str]:
    return text.split()


# --- 16 px ------------------------------------------------------------------

CLOUD_16 = rows("""
......###.....
....##ccc##...
.##.#ccccc#...
#cc#ccccccc##.
#ccc#ccccc#cc#
#cccccccccccc#
.#cccccccccc#.
..##########..
""")
BACK_CLOUD_16 = rows("""
.........####...
......##.#ddd#..
.....#dd#ddddd#.
.....#dddddddd##
.....######dddd#
...........####.
""")
SUN_16 = rows("""
.......r.......
.......r.......
..r.........r..
...r..###..r...
.....#sss#.....
....#sssss#....
rr..#sssss#..rr
....#sssss#....
.....#sss#.....
...r..###..r...
..r.........r..
.......r.......
.......r.......
""")
SUN_PEEK_16 = rows("""
.r.....r.
...###...
..#sss#..
r.#sss#.r
..#sss#..
...###...
.......r.
""")
MOON_16 = rows("""
....###......
..##mm#......
.#mmm#.......
.#mm#........
#mmm#........
#mmm#........
#mmmm#.......
#mmmmm##...##
.#mmmmmm###m#
.#mmmmmmmmm#.
..##mmmmmm#..
....######...
""")
MOON_PEEK_16 = rows("""
..##...
.#m#...
#mm#...
#mm#...
#mmm###
.#mmmm#
..####.
""")
STAR_16 = rows("""
.r.
rrr
.r.
""")
BOLT_16 = rows("""
..bbb
.bbb.
bbbbb
..bb.
.bb..
.b...
""")
# A slanted stroke, and the three shapes of one snow cross.
DRIZZLE_16 = rows("""
.w
w.
""")
STROKE_16 = rows("""
...w
..w.
.w..
w...
""")
FLAKE_16 = rows("""
.n.
nnn
.n.
""")

# --- 24 px ------------------------------------------------------------------

CLOUD_24 = rows("""
.........######.......
.......##########.....
......###cccccc###....
.....###cccccccc###...
.....##cccccccccc##...
..#####cccccccccc##...
.######cccccccccc####.
###ccc##cccccccc######
##cccccc#cccccc#cccc##
###cccccccccccccccc###
.###cccccccccccccc###.
..##################..
...################...
""")
BACK_CLOUD_24 = rows("""
.............######.....
...........###dddd###...
..........##dddddddd##..
.......#####dddddddd##..
......######dddddddd###.
.....##dddd##ddddddddd##
.....##ddddddddddddddd##
.....############ddddd##
.....############ddddd##
.................######.
""")
SUN_24 = rows("""
.........rr.........
.........rr.........
...rr..........rr...
...rr...####...rr...
........####........
......##ssss##......
......##ssss##......
....##ssssssss##....
....##ssssssss##....
rrr.##ssssssss##.rrr
rrr.##ssssssss##.rrr
....##ssssssss##....
....##ssssssss##....
......##ssss##......
......##ssss##......
........####........
...rr...####...rr...
...rr..........rr...
.........rr.........
.........rr.........
""")
SUN_PEEK_24 = rows("""
.rr..........rr.
.rr...####...rr.
......####......
....##ssss##....
rr..##ssss##..rr
rr..##ssss##..rr
....##ssss##....
......####......
......####......
""")
MOON_24 = rows("""
....########........
....########........
..##mmmm##..........
..##mmmm##..........
##mmmm##............
##mmmm##............
##mmmm##............
##mmmm##............
##mmmm##..........##
##mmmm##..........##
##mmmmmm##......####
##mmmmmm##......####
##mmmmmmmm######mm##
##mmmmmmmm######mm##
..##mmmmmmmmmmmm##..
..##mmmmmmmmmmmm##..
....##mmmmmmmm##....
....##mmmmmmmm##....
......########......
......########......
""")
MOON_PEEK_24 = rows("""
....####......
..##mm##......
..##mm##......
##mmmm##......
##mmmm##......
##mmmmmm##..##
##mmmmmmmm####
..##mmmmmm##..
....######....
""")
STAR_24 = rows("""
..rr..
..rr..
rrrrrr
rrrrrr
..rr..
..rr..
""")
BOLT_24 = rows("""
.....bbbb
....bbbb.
...bbbb..
..bbbbbbb
.bbbbbbb.
...bbbb..
..bbb....
..bb.....
.bb......
""")
DRIZZLE_24 = rows("""
..ww
.ww.
ww..
""")
STROKE_24 = rows("""
.....ww
....ww.
...ww..
..ww...
.ww....
ww.....
""")
FLAKE_24 = rows("""
..nn..
..nn..
nnnnnn
nnnnnn
..nn..
..nn..
""")


def bars(*spans: tuple[int, int, int], thick: int) -> list[tuple[list[str], int, int]]:
    """Flat strokes of fog as (part, x, y)."""
    return [([("f" * width)] * thick, x, y) for x, y, width in spans]


def layouts16() -> dict[str, list]:
    """Per condition: (part, x, y) from back to front; "gap" clears around what follows.
    The cloud sits high when something falls out of it, low when something is behind it."""
    high = (CLOUD_16, 1, 1)
    low = ["gap", (CLOUD_16, 1, 7)]
    return {
        "clear-day": [(SUN_16, 0, 1)],
        "clear-night": [(MOON_16, 1, 3), (STAR_16, 11, 2)],
        "partly-cloudy-day": [(SUN_PEEK_16, 7, 0), *low],
        "partly-cloudy-night": [(MOON_PEEK_16, 9, 0), *low],
        "cloudy": [(BACK_CLOUD_16, 0, 1), *low],
        "drizzle": [high, (DRIZZLE_16, 3, 12), (DRIZZLE_16, 7, 12), (DRIZZLE_16, 11, 12)],
        "rain": [high, (STROKE_16, 2, 11), (STROKE_16, 6, 11), (STROKE_16, 10, 11)],
        "heavy-rain": [high, *[(STROKE_16, x, 11) for x in (0, 3, 6, 9, 12)]],
        "thunderstorm": [high, (BOLT_16, 5, 10)],
        "snow": [high, (FLAKE_16, 1, 11), (FLAKE_16, 6, 12), (FLAKE_16, 11, 11)],
        "mist": [high, *bars((1, 11, 10), (4, 14, 11), thick=1)],
        "fog": bars((2, 3, 12), (1, 6, 12), (3, 9, 12), (2, 12, 12), thick=1),
        "unknown": [([row.replace("c", "u") for row in CLOUD_16], 1, 4)],
    }


def layouts24() -> dict[str, list]:
    high = (CLOUD_24, 1, 1)
    low = ["gap", (CLOUD_24, 1, 10)]
    return {
        "clear-day": [(SUN_24, 2, 2)],
        "clear-night": [(MOON_24, 1, 3), (STAR_24, 16, 3)],
        "partly-cloudy-day": [(SUN_PEEK_24, 8, 0), *low],
        "partly-cloudy-night": [(MOON_PEEK_24, 10, 0), *low],
        "cloudy": [(BACK_CLOUD_24, 0, 0), *low],
        "drizzle": [high, (DRIZZLE_24, 4, 17), (DRIZZLE_24, 10, 17), (DRIZZLE_24, 16, 17)],
        "rain": [high, (STROKE_24, 3, 16), (STROKE_24, 9, 16), (STROKE_24, 15, 16)],
        "heavy-rain": [high, *[(STROKE_24, x, 16) for x in (0, 4, 8, 12, 16)]],
        "thunderstorm": [high, (BOLT_24, 8, 15)],
        "snow": [high, (FLAKE_24, 2, 16), (FLAKE_24, 9, 17), (FLAKE_24, 16, 16)],
        "mist": [high, *bars((2, 16, 15), (6, 20, 16), thick=2)],
        "fog": bars((4, 4, 17), (1, 9, 18), (5, 14, 17), (2, 19, 18), thick=2),
        "unknown": [([row.replace("c", "u") for row in CLOUD_24], 1, 6)],
    }


# Bodies that carry an outline, for closing one that a part in front has cut.
BODIES = {ROLES.index(key) for key in "cdsmu"}
OUTLINE = ROLES.index("#")


def near(frame: list[list[int]], x: int, y: int, reach: int):
    size = len(frame)
    for yy in range(max(0, y - reach), min(size, y + reach + 1)):
        for xx in range(max(0, x - reach), min(size, x + reach + 1)):
            yield xx, yy


def behind(frame: list[list[int]], front: dict, width: int) -> None:
    """Clears a part's place and one pixel around it, closes the outline of what
    was cut (`width` pixels thick) and drops the outline left without a body."""
    cut = {(x, y) for cell in front for x, y in near(frame, *cell, 1) if frame[y][x]}
    for x, y in cut:
        frame[y][x] = 0
    for x, y in {(x, y) for cell in cut for x, y in near(frame, *cell, width)}:
        if frame[y][x] in BODIES:
            frame[y][x] = OUTLINE
    for y, row in enumerate(frame):
        for x, role in enumerate(row):
            if role == OUTLINE and not any(frame[yy][xx] in BODIES for xx, yy in near(frame, x, y, width)):
                row[x] = 0


def compose(size: int, layers: list) -> list[list[int]]:
    """Stamps the parts in order. "gap": what is already there gives way to the
    next part, with an empty pixel between them."""
    frame = [[0] * size for _ in range(size)]
    width = 1 if size == 16 else 2
    gap = False
    for layer in layers:
        if layer == "gap":
            gap = True
            continue
        part, ox, oy = layer
        cells = {(ox + x, oy + y): ROLES.index(key)
                 for y, row in enumerate(part) for x, key in enumerate(row) if key != "."}
        if any(not (0 <= x < size and 0 <= y < size) for x, y in cells):
            raise SystemExit(f"a part at {ox},{oy} leaves the {size} px frame")
        if gap:
            behind(frame, cells, width)
            gap = False
        for (x, y), role in cells.items():
            frame[y][x] = role
    return frame


# The one 8x8 symbol in use: the paused panel.
PAUSE = rows("""
........
.##.##..
.##.##..
.##.##..
.##.##..
.##.##..
........
........
""")


def write_atlas(path: Path, frames: list[list[list[int]]]) -> None:
    from PIL import Image

    fh, fw = len(frames[0]), len(frames[0][0])
    image = Image.new("P", (fw * len(frames), fh), 0)
    # The palette is only a preview for humans; the plugin reads the indices.
    preview = [(0, 0, 0), (20, 20, 20), (245, 245, 250), (170, 180, 200), (255, 200, 60),
               (240, 160, 30), (245, 235, 195), (75, 160, 230), (145, 195, 245), (255, 210, 30),
               (140, 150, 170), (125, 135, 150)]
    flat = [c for rgb in preview for c in rgb]
    image.putpalette(flat + [0] * (768 - len(flat)))
    for i, frame in enumerate(frames):
        for y, row in enumerate(frame):
            for x, value in enumerate(row):
                image.putpixel((i * fw + x, y), value)
    image.save(path, transparency=0, optimize=False)


def main() -> None:
    PIXEL_DIR.mkdir(parents=True, exist_ok=True)
    for size, layouts in ((16, layouts16()), (24, layouts24())):
        write_atlas(PIXEL_DIR / f"weather{size}.png",
                    [compose(size, layouts[name]) for name in ATLAS_ORDER])
    write_atlas(PIXEL_DIR / "ui8.png", [compose(8, [(PAUSE, 0, 0)])])
    print(f"wrote weather16.png, weather24.png and ui8.png to {PIXEL_DIR}")


if __name__ == "__main__":
    main()
