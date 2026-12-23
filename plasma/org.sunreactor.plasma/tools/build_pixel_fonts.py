#!/usr/bin/env python3
"""Subsets the open pixel fonts that draw what the pixel skins' own faces lack.

Writes package/contents/fonts/pixel-*.ttf: ASCII plus the characters the
translations use, renamed so they never clash with an installed copy. Run it
after adding or changing a translation (check_translations.py says when).
Needs fontTools; upstream releases are downloaded once into
$XDG_CACHE_HOME/sunreactor/pixel-fonts.
"""
import io
import os
import pathlib
import urllib.request
import zipfile

from check_translations import DOMAIN, PO, parse

FONTS = PO.parent / "package" / "contents" / "fonts"
CACHE = pathlib.Path(os.environ.get("XDG_CACHE_HOME", pathlib.Path.home() / ".cache")) / "sunreactor/pixel-fonts"
FUSION = ("https://github.com/TakWolf/fusion-pixel-font/releases/download/2026.11.10/"
          "fusion-pixel-font-8px-monospaced-ttf-v2026.11.10.zip")
GALMURI = "https://github.com/quiple/galmuri/releases/download/v2.40.4/Galmuri-v2.40.4.zip"
# file, upstream archive or font, member, family, the languages it must draw
SUBSETS = [
    ("pixel-ja.ttf", FUSION, "fusion-pixel-8px-monospaced-ja.ttf", "SunReactor Pixel JA", ["ja"]),
    ("pixel-zh-cn.ttf", FUSION, "fusion-pixel-8px-monospaced-zh_hans.ttf", "SunReactor Pixel SC", ["zh_CN"]),
    ("pixel-zh-tw.ttf", FUSION, "fusion-pixel-8px-monospaced-zh_hant.ttf", "SunReactor Pixel TC", ["zh_TW"]),
    ("pixel-ko-vi.ttf", GALMURI, "Galmuri7.ttf", "SunReactor Pixel KV", ["ko", "vi"]),
]


def characters(language):
    """What a translation can put on screen, capitals included."""
    text = "".join(value for entry in parse(PO / language / f"{DOMAIN}.po")
                   for key, value in entry.items() if key.startswith("msgstr") and entry["msgid"])
    return {c for c in text + text.upper() if ord(c) > 0x7F and c.isprintable()}


def upstream(url, member):
    path = CACHE / url.rsplit("/", 1)[1]
    if not path.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(url) as response:
            path.write_bytes(response.read())
    with zipfile.ZipFile(path) as archive:
        return archive.read(next(n for n in archive.namelist() if n.rsplit("/", 1)[-1] == member))


def main():
    from fontTools.subset import Options, Subsetter
    from fontTools.ttLib import TTFont

    total = 0
    for name, url, member, family, languages in SUBSETS:
        wanted = set(range(0x20, 0x7F)) | {0xA0, 0xB0, 0xB7, 0x2013, 0x2014, 0x2019, 0x2026, 0x2212}
        for language in languages:
            wanted |= {ord(c) for c in characters(language)}
        font = TTFont(io.BytesIO(upstream(url, member)), recalcTimestamp=False)
        options = Options(layout_features=["*"], name_IDs=[0, 13, 14], notdef_outline=True, hinting=False)
        subsetter = Subsetter(options)
        subsetter.populate(unicodes=wanted)
        subsetter.subset(font)
        style = {1: family, 2: "Regular", 4: family, 6: family.replace(" ", "")}
        for name_id, value in style.items():
            font["name"].setName(value, name_id, 3, 1, 0x409)
        font.save(FONTS / name)
        size = (FONTS / name).stat().st_size
        total += size
        print(f"{name}: {size / 1024:.0f} KB")
    print(f"total: {total / 1024:.0f} KB")


if __name__ == "__main__":
    main()
