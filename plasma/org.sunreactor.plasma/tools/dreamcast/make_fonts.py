#!/usr/bin/env python3
"""make_fonts.py KDE2027 FONTS: the console's two bitmap faces with the Latin letters they lack,
each put together from the face's own letter and a mark on the same grid. Scripts beyond Latin
are not drawn here: the skin sets such a text whole in the system's font (DcStyle.draws)."""
import pathlib, sys, unicodedata
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

SRC, OUT = map(pathlib.Path, sys.argv[1:3])
WANT = [chr(c) for c in list(range(0xa1, 0x180)) + list(range(0x218, 0x21c))]
GRAVE, ACUTE, CIRC, TILDE, MACRON, BREVE, DOT, DIAER, RING, DACUTE, CARON, COMMA, CEDIL, OGON = \
    "\u0300\u0301\u0302\u0303\u0304\u0306\u0307\u0308\u030a\u030b\u030c\u0326\u0327\u0328"

# Rows of marks: (over a small letter), (over a capital). None: taken from the face's own é, ñ...
SYSTEM = dict(name="DCSystem-Bold.ttf", family="DC System", size=24, w=12, base=20, x=7, cap=4, above={
    MACRON: (["", "#######", "#######", ""], ["#######", "#######", ""]),
    DOT: (["", "##", "##", ""], ["##", "##", ""]),
    CARON: (["##...##", ".##.##.", "..###..", ""], ["##...##", ".##.##.", "..###.."]),
    BREVE: (["##...##", ".##.##.", "..###..", ""], ["##...##", ".##.##.", "..###.."]),
    DACUTE: ([".##.##", "##.##.", "", ""], [".##.##", "##.##.", ""]),
}, take={GRAVE: "è", ACUTE: "é", CIRC: "ê", TILDE: "ñ", DIAER: "ë", RING: "å", BREVE: "ğ"},
    below={CEDIL: ["..##..", "..###.", "....##", "#####."], COMMA: ["", ".##", ".##", "##."], OGON: ["..##", ".##.", ".##.", "..##"]})
LCD = dict(name="VMUROM.ttf", family="DC LCD", size=8, w=6, base=10, x=5, cap=3, above={
    GRAVE: ([".#...", "..#..", ""], [".#...", "..#..", ""]), ACUTE: (["...#.", "..#..", ""], ["...#.", "..#..", ""]),
    CIRC: (["..#..", ".#.#.", ""], ["..#..", ".#.#.", ""]), TILDE: ([".##.#", "#.##.", ""], [".##.#", "#.##.", ""]),
    MACRON: ([".###.", "", ""], [".###.", ""]), BREVE: (["#...#", ".###.", ""], ["#...#", ".###.", ""]),
    DOT: (["..#..", "", ""], ["..#..", ""]), DIAER: ([".#.#.", ""], [".#.#.", ""]),
    RING: (["..#..", ".#.#.", "..#.."], ["..#..", ".#.#.", "..#.."]), DACUTE: (["..#.#", ".#.#.", ""], ["..#.#", ".#.#.", ""]),
    CARON: ([".#.#.", "..#..", ""], [".#.#.", "..#..", ""]),
}, take={}, below={CEDIL: ["..#..", ".##.."], COMMA: ["..#..", ".##.."], OGON: ["...#.", "...##"]})
LCD_OWN = {   # letters that are no letter with a mark: rows 3-9 (- = a row under it)
    "ß": ".##.. #..#. #..#. #.#.. #..#. #..#. #.##.", "æ": "..... ..... ##.#. ..#.# .#### #.#.. .#.##",
    "Æ": ".#### #.#.. #.#.. ##### #.#.. #.#.. #.###", "ø": "..... ..... .##.# #..#. #.#.# .#..# #.##.",
    "Ø": ".##.# #..#. #.#.# #.#.# #.#.# .#..# #.##.", "ð": "#.#.. .#... #.#.. .###. #...# #...# .###.",
    "þ": "#.... #.... ####. #...# #...# ####. #....", "Þ": "#.... ####. #...# #...# ####. #.... #....",
    "¿": "..#.. ..... ..#.. .#... #.... #...# .###.", "¡": "..#.. ..... ..#.. ..#.. ..#.. ..#.. ..#..",
    "«": "..... ..#.# .#.#. #.#.. .#.#. ..#.# .....", "»": "..... #.#.. .#.#. ..#.# .#.#. #.#.. .....",
    "‘": "..#.. .#... .#... ..... ..... ..... .....", "’": "..#.. ..#.. .#... ..... ..... ..... .....",
    "“": ".#.#. #.#.. ..... ..... ..... ..... .....", "”": ".#.#. #.#.. ..... ..... ..... ..... .....",
    "„": "..... ..... ..... ..... ..... .#.#. #.#..", "−": "..... ..... ..... ##### ..... ..... .....",
    "•": "..... ..... .###. .###. .###. ..... .....", "ı": "..... ..... .##.. ..#.. ..#.. ..#.. .###.",
    "²": ".##.. ...#. ..#.. .###. ..... ..... .....", "³": ".##.. ..#.. ...#. .##.. ..... ..... .....",
}

def build(f):
    path = next(p for p in (OUT / ("DCLCD.ttf" if f is LCD else f["name"]), SRC / "theme/fonts" / f["name"]) if p.exists())
    font = TTFont(path); cmap = font.getBestCmap(); unit = font["head"].unitsPerEm // f["size"]
    face = ImageFont.truetype(str(path), f["size"]); H = f["base"] + 4; W = f["w"]
    def bits(ch):
        im = Image.new("1", (W, H)); d = ImageDraw.Draw(im); d.fontmode = "1"; d.text((0, 0), ch, 1, font=face)
        return {(x, y) for x in range(W) for y in range(H) if im.getpixel((x, y))}
    own = {chr(c): bits(chr(c)) for c in cmap if 0x20 < c < 0x2200}
    new = {}
    def rows(lines, y0, x0=0): return {(x0 + x, y0 + y) for y, l in enumerate(lines) for x, c in enumerate(l) if c == "#"}
    def middle(b): xs = [x for x, _ in b]; return (min(xs) + max(xs)) / 2
    def centred(mark, about):
        d = round(about - middle(mark)); d = max(-min(x for x, _ in mark), min(W - 1 - max(x for x, _ in mark), d))
        return {(x + d, y) for x, y in mark}
    if f is LCD: new.update({c: rows(r.split(), 3) for c, r in LCD_OWN.items() if c not in own})
    def make(ch):
        if ch in own: return own[ch]
        if ch in new: return new[ch]
        s = f is SYSTEM; low, cap = f["x"], f["cap"]
        if ch in "łŁđĐħĦŧŦ":
            base = make({"ł": "l", "Ł": "L", "đ": "d", "Đ": "D", "ħ": "h", "Ħ": "H", "ŧ": "t", "Ŧ": "T"}[ch])
            stem = {"ł": (6, 2), "Ł": (1.5, 0), "đ": (9.5, 4), "Đ": (1.5, 0), "ħ": (1.5, 0), "Ħ": (1.5, 0), "ŧ": (5.5, 1), "Ŧ": (5.5, 2)}[ch][0 if s else 1]
            if ch in "łŁ":
                m = 11 if s else 6
                slash = {(int(stem) + i, m - i + t) for i in range(-2, 5 if s else 2) for t in ((0, 1) if s else (0,))} if s else {(int(stem) + 1, m - 1), (int(stem) - 1, m + 1), (int(stem) + 2, m - 2)}
                return base | {(x, y) for x, y in slash if x >= 0}
            y = {"đ": (5, 4), "Đ": (11, 6), "ħ": (5, 4), "Ħ": (7, 4), "ŧ": (12, 7), "Ŧ": (12, 6)}[ch][0 if s else 1]; r = 3 if s else 1
            return base | {(x, y + t) for x in range(max(0, int(stem) - r), min(W, int(stem) + r + 1 + s)) for t in range(2 if s else 1)}
        parts = unicodedata.normalize("NFD", ch)
        if len(parts) != 2: return None
        letter, mark = parts
        if letter + mark in ("d" + CARON, "t" + CARON, "l" + CARON, "L" + CARON):
            base = make(letter)
            if letter == "d": return base | (rows(["#.#", ".#."], 1 + 1) if not s else rows(["##.##", ".###."], 3, 1))
            x = max(x for x, y in base if y < f["base"] - (10 if s else 4)) + (2 if s else 2)
            return base | (rows([".##", ".##", "##."], cap, min(x, W - 3)) if s else rows([".#", "#."], cap, min(x, W - 2)))
        if mark in (CEDIL, COMMA) and letter == "g": mark, up = COMMA, True
        else: up = False
        base = make({"i": "ı", "j": "j"}.get(letter, letter) if mark not in (OGON, CEDIL) else letter)
        if mark in f["below"]:
            m = rows(f["below"][mark], f["base"])
            if up: m = rows([".##", "##.", "##."] if s else ["..#", ".#."], low - (4 if s else 3))
            foot = max(x for x, y in base if y == f["base"] - 1)
            return base | (({(x + foot - max(a for a, _ in m), y) for x, y in m}) if mark == OGON else centred(m, middle(base)))
        if letter == "h" or letter == "j": return None
        capital = letter.isupper()
        if mark in f["take"] and f["take"][mark] in own:
            big = {"è": "È", "é": "É", "ê": "Ê", "ñ": "Ñ", "ë": "Ë", "å": "Å", "ğ": "Ğ"}[f["take"][mark]] if capital else f["take"][mark]
            m = {(x, y) for x, y in own[big] if y < (cap if capital else low)}
            if mark == RING and capital: m = rows(["..###..", ".##.##.", "..###.."], 0)
        else:
            lines = f["above"][mark][capital]; m = rows(lines, (cap if capital else low) - len(lines))
        if not m: return None
        return base | centred(m, middle({p for p in base if p[1] < (cap if capital else low) + 3} or base))
    for ch in WANT:
        if ch not in own and (b := make(ch)): new[ch] = b
    if f is SYSTEM:
        new["„"] = {(x, y + 14) for x, y in own["”"]}; new["←"] = {(W - 1 - x, y) for x, y in own["→"]}
        new["ı"] = make("ı")
    new = {c: b for c, b in new.items() if c not in own}
    order = font.getGlyphOrder()
    for ch, b in new.items():
        pen = TTGlyphPen(None)
        for y in range(H):
            x = 0
            while x < W:
                if (x, y) not in b: x += 1; continue
                e = x
                while (e, y) in b: e += 1
                t, l, r = (f["base"] - y) * unit, x * unit, e * unit
                pen.moveTo((l, t - unit)); pen.lineTo((l, t)); pen.lineTo((r, t)); pen.lineTo((r, t - unit)); pen.closePath(); x = e
        name = "uni%04X" % ord(ch); g = pen.glyph(); g.recalcBounds(None)
        order.append(name); font["glyf"].glyphs[name] = g; font["hmtx"][name] = (W * unit, getattr(g, "xMin", 0))
        for t in font["cmap"].tables:
            if t.isUnicode(): t.cmap[ord(ch)] = name
    font.setGlyphOrder(order); font["glyf"].glyphOrder = order
    font.save(path if path.parent == OUT else OUT / f["name"])
    print(f["family"], "new:", "".join(new), "| none:", "".join(c for c in WANT if c not in own and c not in new))

for f in (SYSTEM, LCD): build(f)
