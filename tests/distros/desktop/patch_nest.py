#!/usr/bin/env python3
"""Adapts a throwaway copy of the widget's tools/nest for inside-widget.sh:
patch_nest.py <nest-dir> released|popup."""

import pathlib
import sys

nest, plugin = pathlib.Path(sys.argv[1]), sys.argv[2]


def edit(name, old, new):
    path = nest / name
    text = path.read_text()
    if old not in text:
        sys.exit(f"patch_nest.py: {name} no longer contains {old!r}")
    path.write_text(text.replace(old, new, 1))


edit("run.sh", "NEST_ENV=(", 'cp "/usr/share/color-schemes/$SR_SCHEME.colors" "$X/config/kdeglobals"\nNEST_ENV=(')
edit("run.sh", 'HOME="$X/home"', 'KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1 QT_LOGGING_RULES="qml.info=true;js.info=true" '
     'SR_SHOT="$OUT/shot" HOME="$X/home"')
# Software rendering on a busy machine: every wait gets three times as long.
edit("driver.py", "deadline = time.monotonic() + timeout", "deadline = time.monotonic() + 3 * timeout")
edit("driver.py", "def refuse_real_session():",
     (pathlib.Path(__file__).parent / "screenshot.py").read_text() + "\n\ndef refuse_real_session():")
# Pictures 0.5, 2 and 6 s after the widget appeared, to show what stays wrong.
if plugin == "popup":
    # The popup must be open before and after each picture, by the widget's own
    # window reports (KWin does not list a Plasma popup).
    # The first reports are of the panel, which holds the widget until the popup
    # opens: a popup report is narrower than the 1600 px screen.
    edit("driver.py", "        self.pump(TIMELINE)\n", """        def popup_open():
            last = windows()[-1][1]
            return last != "hidden" and int(last.split()[2]) < 1600
        self.wait(popup_open, 90, "the popup")
        first = next(ms for ms, rest in windows() if rest != "hidden" and int(rest.split()[2]) < 1600)
        for after in (0.5, 2.0, 6.0):
            self.pump(max(0.0, first / 1000 + after - time.time()))
            open_before = popup_open()
            print("picture at %.1f s" % (time.time() - first / 1000))
            screenshot(os.environ["SR_SHOT"] + "-%g.png" % after)
            self.pump(0.3)
            if not open_before or not popup_open():
                raise RuntimeError("the popup is not open in the picture at %g s" % after)
""")
else:
    # No harness in the released plugin, so no popup script: show it on the desktop.
    edit("driver.py", "        self.observe()\n",
         """        self.js("desktops()[0].addWidget('%s', 100, 80, 420, 640); 'ok'" % WIDGET_PLUGIN)
        added = time.monotonic()
        for after in (0.5, 2.0, 6.0):
            self.pump(max(0.0, added + after - time.monotonic()))
            screenshot(os.environ["SR_SHOT"] + "-%g.png" % after)
""")
