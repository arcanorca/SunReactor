#!/usr/bin/env python3
"""Fluent's element positions against the widget's, at scale 1.0.

The widget's boxes come from its layout audit (shot.sh --audit, auditDump=1),
the panel's from `examples/render --geometry`. Every label and rectangle of the
widget is paired with the nearest box of the panel; the pairs that are more
than a pixel apart are printed.

  tools/positions.py --out DIR [--scenarios "default manual"] [--lang en]

Build the plugin and `cargo build --release -p sunreactor-panel --examples` first.
"""

import argparse
import json
import pathlib
import subprocess

import compare

AUDIT = "SUNREACTOR_AUDIT_NODE "
# Items that are not drawn as they are: hover areas and tooltips.
SKIP = ("Tip", "ElideTip", "MouseArea", "HoverHandler")


def widget_boxes(args, work, scenario, page):
    tag = f"{scenario}_{page}"
    compare.run(compare.TOOLS / "shot.sh", "--out", work, "--tag", tag, "--themes", "fluent",
                "--scales", "1.0", "--views", "popup", "--scenario", scenario, "--qml", args.qml,
                "--config", f"uiScale=100 tab={page} auditDump=1", "--audit", *compare.FONTS,
                *([] if args.lang == "en" else ["--lang", args.lang]),
                # The text as the widget sets it for its user, not the harness' cache.
                env={**compare.ENV, "SHOT_SERVERNUM": str(args.server), "SHOT_REAL_TEXT": "1"})
    boxes = []
    for line in (work / f"{tag}_fluent_popup_1.0.log").read_text().splitlines():
        if AUDIT not in line:
            continue
        node = json.loads(line.split(AUDIT, 1)[1])
        name = node["path"].split("/")[-1].split("_QML")[0].split("#")[0]
        box = node["box"]
        if not box or name in SKIP:
            continue
        said = node.get("text")
        text = name in ("Label", "Text", "QQuickText") and bool(said)
        if not text and name not in ("Rectangle", "QQuickRectangle"):
            continue
        boxes.append((text, [box["l"], box["t"], box["r"], box["b"]], said or name))
    return boxes


def panel_boxes(args, work, scenario, page):
    painted = compare.panel(args, work, "fluent", scenario, page, "1.0", args.lang)
    out = subprocess.run(
        [args.render, "--theme", "fluent", "--lang", args.lang, "--page", page,
         "--max-height", str(compare.MAX_HEIGHT), "--start", compare.START, "--geometry",
         "--out", painted, work / f"{scenario}.status.json", work / f"{scenario}.day_curve.json"],
        check=True, capture_output=True, text=True).stdout.splitlines()
    height = int(out[0].rsplit("x", 1)[1])
    return height, [(kind == "text", [float(v) for v in rest]) for kind, *rest in map(str.split, out[1:])]


def apart(text, widget, panel):
    """How far a panel box is from a widget item, in pixels."""
    left, top, right, bottom = (p - w for w, p in zip(widget, panel))
    if not text:
        return max(map(abs, (left, top, right, bottom)))
    # A label can be wider than its words: whichever edge it is aligned to.
    return max(min(abs(top), abs(top + bottom) / 2),
               min(abs(left), abs(right), abs(left + right) / 2))


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", required=True, type=pathlib.Path)
    parser.add_argument("--qml", default=compare.ROOT / "build/plasma/qml", type=pathlib.Path)
    parser.add_argument("--render", default=compare.ROOT / "target/release/examples/render",
                        type=pathlib.Path)
    parser.add_argument("--scenarios", default="default")
    parser.add_argument("--pages", default="brightness weather")
    parser.add_argument("--lang", default="en")
    parser.add_argument("--server", default=262, type=int)
    args = parser.parse_args()
    for scenario in args.scenarios.split():
        for page in args.pages.split():
            work = args.out.resolve() / f"{scenario}_{page}_{args.lang}"
            work.mkdir(parents=True, exist_ok=True)
            items = widget_boxes(args, work, scenario, page)
            height, painted = panel_boxes(args, work, scenario, page)
            # What is scrolled out of sight is not painted.
            items = [item for item in items if item[1][3] <= height]
            off = []
            for text, box, said in items:
                near = min((p for t, p in painted if t == text),
                           key=lambda p: apart(text, box, p))
                if apart(text, box, near) > 1:
                    off.append((said, box, near))
            print(f"== {scenario} {page}: {len(off)} of {len(items)} more than 1 px off")
            for said, box, near in off:
                print(f"  {said[:28]!r:30} widget {box} panel {near}")


if __name__ == "__main__":
    main()
