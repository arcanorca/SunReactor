#!/usr/bin/env python3
"""Checks every po/<lang>/<domain>.po against the template.

Fails on: msgfmt errors, a message that is missing, empty or fuzzy, changed
%N placeholders or markup, a lost leading/trailing space, a wrong number of
plural forms. --report also lists the translations that grew the most.
"""
import ast
import pathlib
import re
import subprocess
import sys
import tempfile

PO = pathlib.Path(__file__).resolve().parent.parent / "po"
DOMAIN = "plasma_applet_org.sunreactor.plasma"
LINE = re.compile(r'(?:(msgctxt|msgid_plural|msgid|msgstr(?:\[\d\])?) )?(".*")$')


def parse(path):
    """The entries of a .po/.pot file; the header is the one with msgid ""."""
    entries, cur, key = [], {}, None
    for line in path.read_text(encoding="utf-8").split("\n") + [""]:
        if not line.strip():
            if "msgid" in cur:
                entries.append(cur)
            cur, key = {}, None
        elif line.startswith("#,"):
            cur["flags"] = line
        elif match := LINE.match(line):
            key = match[1] or key
            cur[key] = cur.get(key, "") + ast.literal_eval(match[2])
    return entries


# In a right-to-left language a number with its unit, and a range, must stand in
# a left-to-right isolate (U+2066 ... U+2069), or bidi reordering tears it apart:
# "°C 15" for 15 °C, the % of "1%-50%" on the wrong side. Arabic-Indic digits
# also reorder inside it unless a U+200E stands before the dash of a range.
RIGHT_TO_LEFT = ("ar", "fa", "he", "ug")
NUMBER = r"[−+\-]?%\d"
UNIT = r"(?:[ \u00a0\u202f]?(?:%(?!\d)|٪|°[CF]?|m/s))"
TORN = re.compile(rf"(?<!\u2066)(?:{NUMBER}{UNIT}|[−+]%\d)(?!\u2069)|{NUMBER}{UNIT}?[ \u00a0]?–")


# Every message writes a number and its percent sign as the "Percentage" one
# does (39%, 39 %, %39), so one page never mixes two forms.
AFTER = re.compile(r"%\d([ \u00a0\u202f]?)[%٪](?!\d)")
BEFORE = re.compile(r"[%٪]%\d")


def percent_form(text):
    """The forms `text` uses: "before", or the space in front of the sign."""
    return set(AFTER.findall(text)) | ({"before"} if BEFORE.search(text) else set())


def placeholders(text):
    return set(re.findall(r"%\d", text))


def markup(text):
    return sorted(re.findall(r"</?[a-zA-Z][^<>]*>", text))


def edges(text):
    return (text[: len(text) - len(text.lstrip())], text[len(text.rstrip()):])


def stale_template(template):
    """What differs between the committed template and the texts in the QML."""
    with tempfile.TemporaryDirectory() as folder:
        fresh = pathlib.Path(folder) / "fresh.pot"
        subprocess.run(["sh", str(PO.parent / "Messages.sh"), str(fresh)], check=True)
        found = {(e.get("msgctxt"), e["msgid"], e.get("msgid_plural")) for e in parse(fresh) if e["msgid"]}
    have = {(e.get("msgctxt"), e["msgid"], e.get("msgid_plural")) for e in template if e["msgid"]}
    return ([f"not in the template (run Messages.sh): {key[1]!r}" for key in found - have]
            + [f"in the template but no longer in the widget (run Messages.sh): {key[1]!r}" for key in have - found])


def check(path, template):
    found = []
    msgfmt = subprocess.run(["msgfmt", "--check", "-o", "/dev/null", str(path)],
                            capture_output=True, text=True)
    if msgfmt.returncode or msgfmt.stderr:
        found.append("msgfmt: " + msgfmt.stderr.strip())
    entries = parse(path)
    header = next((e["msgstr"] for e in entries if not e["msgid"]), "")
    forms = re.search(r"nplurals=(\d+)", header)
    have = {(e.get("msgctxt"), e["msgid"]): e for e in entries if e["msgid"]}
    want = {(e.get("msgctxt"), e["msgid"]): e for e in template if e["msgid"]}
    found += [f"not in the template: {key[1]!r}" for key in have.keys() - want.keys()]
    ratios = []
    percent = have.get(("Percentage", "%1%"), {}).get("msgstr", "")
    form = percent_form(percent)
    for key, source in want.items():
        entry = have.get(key)
        name = repr(key[1])
        if entry is None:
            found.append(f"missing: {name}")
            continue
        if "fuzzy" in entry.get("flags", ""):
            found.append(f"fuzzy: {name}")
        plural = source.get("msgid_plural")
        texts = [v for k, v in sorted(entry.items()) if k.startswith("msgstr")]
        if plural and (not forms or len(texts) != int(forms[1])):
            found.append(f"wrong number of plural forms: {name}")
        allowed = placeholders(key[1]) | placeholders(plural or "")
        for text in texts:
            if not text.strip():
                found.append(f"empty: {name}")
                continue
            # A plural form for one exact count may spell the number out.
            used = placeholders(text)
            if used - allowed or (not plural and used != allowed):
                found.append(f"placeholders differ: {name} -> {text!r}")
            for token in ("sunreactorctl tui", "sunreactord", "config.toml", "ddcutil", "DDC/CI", "OpenWeather", "SunReactor"):
                if token in key[1] and token not in text:
                    found.append(f"missing literal {token!r}: {name} -> {text!r}")
            if re.search(r"%\d%\s+%($|[^0-9])|%\s*\u2066%\d|%\s+%\d%", text):
                found.append(f"extra percent sign: {name} -> {text!r}")
            if markup(text) != markup(key[1]):
                found.append(f"markup differs: {name} -> {text!r}")
            if edges(text) != edges(key[1]):
                found.append(f"leading/trailing space differs: {name} -> {text!r}")
            if percent_form(text) - form and AFTER.search(key[1]):
                found.append(f"percent sign not as in \"Percentage\" ({percent!r}): {name} -> {text!r}")
            if path.parent.name in RIGHT_TO_LEFT and TORN.search(text):
                found.append(f"number with unit not isolated (U+2066, U+2069): {name} -> {text!r}")
        if len(key[1]) >= 4 and texts:
            longest = max(texts, key=len)
            ratios.append((len(longest) / len(key[1]), key[1], longest))
    return found, sorted(ratios, reverse=True)


def unbuilt_glyphs():
    """Translated characters the pixel fonts were not rebuilt for."""
    try:
        from fontTools.ttLib import TTFont
        from build_pixel_fonts import FONTS, SUBSETS, characters
    except ImportError:
        print("pixel fonts not checked: fontTools is not installed")
        return []
    found = []
    for name, _, _, _, languages in SUBSETS:
        drawn = TTFont(FONTS / name).getBestCmap()
        for language in languages:
            # The return-key sign is in no pixel font; the system's draws it.
            missing = sorted(c for c in characters(language) if c.isalpha() and ord(c) not in drawn)
            if missing:
                found.append(f"{language}: {name} lacks {''.join(missing)}; run tools/build_pixel_fonts.py")
    return found


def main():
    template = parse(PO / f"{DOMAIN}.pot")
    files = sorted(PO.glob(f"*/{DOMAIN}.po"))
    failed = 0
    manifest = PO.parent / "package/contents/data/languages.tsv"
    expected = {line.split("\t")[0] for line in manifest.read_text().splitlines()} - {"en_US"}
    actual = {path.parent.name for path in files}
    if actual != expected:
        print("Widget catalogs differ from the language selector:", sorted(actual ^ expected))
        failed += 1
    for path in files:
        found, ratios = check(path, template)
        for line in found:
            print(f"{path.parent.name}: {line}")
        failed += len(found)
        if "--report" in sys.argv:
            for ratio, source, text in ratios[:5]:
                print(f"{path.parent.name}\t{ratio:.1f}x\t{source}\t{text}")
    for line in stale_template(template):
        print(line)
        failed += 1
    for line in unbuilt_glyphs():
        print(line)
        failed += 1
    print(f"{len(files)} languages, {len(template) - 1} messages, {failed} problems")
    return 1 if failed or not files else 0


if __name__ == "__main__":
    sys.exit(main())
