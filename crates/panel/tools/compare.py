#!/usr/bin/env python3
"""The widget and the panel beside each other, for the same fake daemon answers.

    compare.py --out DIR --qml build/plasma/qml [--themes "handheld fluent"]
        [--scenarios "default manual ..."] [--pages "brightness weather"]
        [--scales "1.0 1.25"] [--langs "en tr ar"] [--jobs 3]

Per picture: DIR/<theme>_<scenario>_<page>_<scale>.png holds widget, panel and
the differing pixels; DIR/figures.tsv the sizes and counts. Run it from the
repository root after `cargo build --release -p sunreactor-panel --examples`.
"""

import argparse
import concurrent.futures
import os
import pathlib
import queue
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[3]
TOOLS = ROOT / "plasma/org.sunreactor.plasma/tools"
# A default Plasma desktop's fonts; the panel sets text in the same sizes.
FONTS = ["--font", "Noto Sans,10", "--small-font", "Noto Sans,8"]
# The harness' screen is 1024 device px high whatever the scale, and the widget's
# popup takes at most 75% of it; the panel's host would say the same.
MAX_HEIGHT = 768
START = "systemctl --user start sunreactord"
ENV = {**os.environ, "TZ": "Europe/Istanbul"}


def run(*command, **kwargs):
    return subprocess.run([str(c) for c in command], check=True, capture_output=True,
                          env=kwargs.pop("env", ENV), timeout=300, **kwargs).stdout


def size(path):
    return tuple(map(int, run("magick", "identify", "-format", "%w %h", path).split()))


def rgb(path):
    return run("magick", path, "-depth", "8", "RGB:-")


def widget(args, work, theme, scenario, page, scale, server, lang):
    tag = f"{scenario}_{page}"
    env = {**ENV, "SHOT_SERVERNUM": str(server), "SHOT_STABLE": "3"}
    run(TOOLS / "shot.sh", "--out", work, "--tag", tag, "--themes", theme, "--scales", scale,
        "--views", "popup", "--scenario", scenario, "--qml", args.qml,
        "--config", f"uiScale=100 tab={page}", *FONTS,
        *([] if lang == "en" else ["--lang", lang]), env=env)
    shot = work / f"{tag}_{theme}_popup_{scale}.png"
    # The harness puts the popup 4 logical px into its window.
    margin = round(4 * float(scale))
    cropped = work / f"{shot.stem}.widget.png"
    run("magick", shot, "-crop", f"+{margin}+{margin}", "+repage", cropped)
    return cropped


def panel(args, work, theme, scenario, page, scale, lang):
    answers = []
    if scenario != "offline":
        for kind in ("status", "day_curve"):
            path = work / f"{scenario}.{kind}.json"
            path.write_bytes(run(sys.executable, "-I", TOOLS / "fake_daemon.py", "--socket",
                                 work / "unused.sock", "--theme", theme, "--scenario", scenario,
                                 "--dump", kind))
            answers.append(path)
    out = work / f"{scenario}_{page}_{theme}_{scale}.panel.png"
    run(args.render, "--theme", theme, "--scale", scale, "--lang", lang, "--page", page, "--start", START,
        "--max-height", MAX_HEIGHT,
        "--out", out, *answers)
    return out


def figures(one, two, work, name):
    """Differing pixels over the common area, and the picture of all three."""
    (w1, h1), (w2, h2) = size(one), size(two)
    w, h = max(w1, w2), max(h1, h2)
    padded = []
    for index, path in enumerate((one, two)):
        out = work / f"{name}.{index}.png"
        run("magick", path, "-background", "magenta", "-gravity", "northwest", "-extent",
            f"{w}x{h}", out)
        padded.append(out)
    a, b = rgb(padded[0]), rgb(padded[1])
    marks = bytearray(a)
    differing = strong = 0
    for i in range(0, len(a), 3):
        far = max(abs(a[i + c] - b[i + c]) for c in range(3))
        if far:
            differing += 1
            strong += far > 48
            marks[i:i + 3] = b"\xff\x00\x00"
        else:
            marks[i:i + 3] = bytes(v // 3 for v in a[i:i + 3])
    subprocess.run(["magick", "-size", f"{w}x{h}", "-depth", "8", "RGB:-", str(work / f"{name}.d.png")],
                   input=bytes(marks), check=True)
    run("magick", padded[0], padded[1], work / f"{name}.d.png", "-background", "#ff00ff",
        "-splice", "6x0", "+append", "-chop", "6x0", args_out / f"{name}.png")
    share = 100 * differing / (w * h)
    return f"{name}\t{w1}x{h1}\t{w2}x{h2}\t{differing}\t{share:.2f}\t{strong}"


def one(args, servers, theme, scenario, page, scale, lang):
    name = f"{theme}_{scenario}_{page}_{scale}" + ("" if lang == "en" else f"_{lang}")
    work = args_out / "work" / name
    work.mkdir(parents=True, exist_ok=True)
    server = servers.get()
    try:
        shot = widget(args, work, theme, scenario, page, scale, server, lang)
        painted = panel(args, work, theme, scenario, page, scale, lang)
        return figures(shot, painted, work, name)
    except subprocess.CalledProcessError as error:
        return f"{name}\tFAILED\t{error.stderr.decode(errors='replace')[-400:]!r}"
    finally:
        servers.put(server)


def main():
    global args_out
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", required=True, type=pathlib.Path)
    parser.add_argument("--qml", default=ROOT / "build/plasma/qml", type=pathlib.Path)
    parser.add_argument("--render", default=ROOT / "target/release/examples/render")
    parser.add_argument("--themes", default="handheld fluent")
    parser.add_argument("--scenarios",
                        default="default manual paused triple longnames denied offline")
    parser.add_argument("--pages", default="brightness weather")
    parser.add_argument("--scales", default="1.0 1.25 1.5 2.0")
    parser.add_argument("--langs", default="en")
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--first-server", type=int, default=260)
    args = parser.parse_args()
    args.qml = args.qml.resolve()
    args_out = args.out.resolve()
    args_out.mkdir(parents=True, exist_ok=True)

    servers = queue.Queue()
    for n in range(args.jobs):
        servers.put(args.first_server + n)
    jobs = [(theme, scenario, page, scale, lang)
            for theme in args.themes.split() for scenario in args.scenarios.split()
            for page in args.pages.split() for scale in args.scales.split()
            for lang in args.langs.split()
            # A daemon that is not there has no pages.
            if not (scenario == "offline" and page == "weather")]
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        rows = list(pool.map(lambda job: one(args, servers, *job), jobs))
    header = "picture\twidget\tpanel\tdiffering\tpercent\tstrong"
    (args_out / "figures.tsv").write_text("\n".join([header, *rows]) + "\n")
    print("\n".join([header, *rows]))


args_out = pathlib.Path()
if __name__ == "__main__":
    main()
