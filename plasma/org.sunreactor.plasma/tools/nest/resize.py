#!/usr/bin/env python3
"""Drag the popup's edges in a private nested Plasma and record its geometry.

Started by resize.sh inside a private dbus-run-session. The pointer is moved
with KWin's fake input protocol; resize_probe.js reports every geometry change.
OUT/record.txt has one block per drag, OUT/*.png pictures of one drag.
"""

import argparse
import json
import os
import pathlib
import re
import socket
import struct
import subprocess
import sys
import threading
import time
import traceback

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from PIL import Image

import driver

SCALE = 1.35
SCREEN = (1600, 1000)  # logical
BTN_LEFT = 0x110


class FakeInput:
    """org_kde_kwin_fake_input, spoken directly on the Wayland socket."""

    def __init__(self, path):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(path)
        self.buf = b""
        self.send(1, 1, struct.pack("<I", 2))  # get_registry -> 2
        self.send(1, 0, struct.pack("<I", 3))  # sync -> 3
        found = None
        while True:
            obj, op, body = self.read()
            if obj == 3:
                break
            if obj == 2 and op == 0:
                name, size = struct.unpack_from("<II", body)
                if body[8:8 + size - 1] == b"org_kde_kwin_fake_input":
                    found = (name, struct.unpack_from("<I", body, len(body) - 4)[0])
        assert found, "KWin offers no fake input"
        self.send(2, 0, struct.pack("<I", found[0]) + self.string("org_kde_kwin_fake_input")
                  + struct.pack("<II", min(found[1], 4), 4))
        self.send(4, 0, self.string("nest") + self.string("test"))

    @staticmethod
    def string(text):
        raw = text.encode() + b"\0"
        return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)

    def send(self, obj, op, args=b""):
        self.sock.sendall(struct.pack("<II", obj, (8 + len(args)) << 16 | op) + args)

    def read(self):
        while True:
            if len(self.buf) >= 8:
                obj, word = struct.unpack_from("<II", self.buf)
                size = word >> 16
                if len(self.buf) >= size:
                    body, self.buf = self.buf[8:size], self.buf[size:]
                    return obj, word & 0xffff, body
            self.buf += self.sock.recv(4096)

    def move(self, x, y):
        self.send(4, 9, struct.pack("<ii", int(x * 256), int(y * 256)))

    def button(self, pressed):
        self.send(4, 2, struct.pack("<II", BTN_LEFT, 1 if pressed else 0))


class Probe(dbus.service.Object):
    def __init__(self, bus):
        dbus.service.Object.__init__(self, dbus.service.BusName(driver.SERVICE, bus), "/Driver")
        self.windows = {}
        self.events = []  # (time, what, geometry) of the popup
        self.popup = None
        self.snapshot = True

    @dbus.service.method(driver.SERVICE, in_signature="s", out_signature="")
    def Window(self, text):
        w = json.loads(str(text))
        key = w["id"]
        if w["what"] == "removed":
            self.windows.pop(key, None)
            if key == self.popup:
                self.popup = None
            return
        self.windows[key] = w
        if not w["dock"] and not w["desktop"] and 100 < w["w"] < SCREEN[0] * 0.97 and w["h"] > 100:
            self.popup = key
        if key == self.popup:
            self.events.append((time.monotonic(), w["what"], (w["x"], w["y"], w["w"], w["h"])))

    def rect(self):
        w = self.windows.get(self.popup)
        return (w["x"], w["y"], w["w"], w["h"]) if w else None

    def panel(self):
        return next((w for w in self.windows.values() if w["dock"]), None)


class ResizeNest(driver.Nest):
    def __init__(self, args):
        args.gdb, args.config = False, ""
        self.args = args
        self.out = pathlib.Path(args.out)
        self.rt = os.environ["XDG_RUNTIME_DIR"]
        self.display = "srn-wl"
        self.config_dir = pathlib.Path(os.environ["XDG_CONFIG_HOME"])
        self.children = []
        self.bus = dbus.SessionBus()
        self.probe = Probe(self.bus)
        self.shell = None
        self.applet = "panels()[0].widgets('%s')[0]" % driver.WIDGET_PLUGIN
        self.record = (self.out / "record.txt").open("w")

    def say(self, text):
        self.record.write(text + "\n")
        self.record.flush()
        print(text, flush=True)

    def start_compositor(self):
        sock = os.path.join(self.rt, self.display)
        self.spawn("kwin", ["kwin_wayland", "--virtual", "--socket", self.display,
                            "--width", str(round(SCREEN[0] * SCALE)), "--height", str(round(SCREEN[1] * SCALE)),
                            "--no-lockscreen", "--no-global-shortcuts"],
                   self.env(KWIN_WAYLAND_NO_PERMISSION_CHECKS="1", KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1"))
        self.wait(lambda: os.path.exists(sock), 30, "the private Wayland socket")
        self.wait(lambda: self.bus.name_has_owner("org.kde.KWin"), 30, "KWin on the private bus")
        # The virtual backend ignores --scale: set it as System Settings would.
        scaled = subprocess.run(["kscreen-doctor", "output.Virtual-0.scale.%s" % SCALE], timeout=30,
                                capture_output=True, text=True,
                                env=self.env(WAYLAND_DISPLAY=self.display, QT_QPA_PLATFORM="wayland"))
        (self.out / "scale.log").write_text(scaled.stdout + scaled.stderr)
        self.pump(1.0)
        kwin = dbus.Interface(self.bus.get_object("org.kde.KWin", "/Scripting"), "org.kde.kwin.Scripting")
        kwin.loadScript(str(driver.HERE / "resize_probe.js"))
        kwin.start()
        self.pointer = FakeInput(sock)
        self.pos = (10.0, 500.0)
        self.pointer.move(*self.pos)

    # --- pointer -------------------------------------------------------------

    def glide(self, x, y, seconds, steps):
        x0, y0 = self.pos
        for i in range(1, steps + 1):
            self.pos = (x0 + (x - x0) * i / steps, y0 + (y - y0) * i / steps)
            self.pointer.move(*self.pos)
            self.pump(seconds / steps)

    def click(self, x, y):
        self.glide(x, y, 0.2, 4)
        self.pointer.button(True)
        self.pump(0.08)
        self.pointer.button(False)

    def shot(self, name):
        read, write = os.pipe()
        chunks = []
        def drain():
            while True:
                data = os.read(read, 1 << 20)
                if not data:
                    return
                chunks.append(data)
        thread = threading.Thread(target=drain)
        thread.start()
        shooter = dbus.Interface(self.bus.get_object("org.kde.KWin", "/org/kde/KWin/ScreenShot2"),
                                 "org.kde.KWin.ScreenShot2")
        meta = shooter.CaptureWorkspace({"native-resolution": True}, dbus.types.UnixFd(write))
        os.close(write)
        thread.join(10)
        image = Image.frombuffer("RGBA", (int(meta["width"]), int(meta["height"])), b"".join(chunks),
                                 "raw", "BGRA", int(meta["stride"]), 1)
        image.convert("RGB").save(self.out / (name + ".png"))

    # --- popup ---------------------------------------------------------------

    def open_popup(self):
        panel = self.probe.panel()
        self.click(self.icon_x, panel["y"] + panel["h"] / 2)
        self.wait(lambda: self.probe.rect() is not None, 20, "the popup")
        self.pump(2.0)

    def close_popup(self):
        panel = self.probe.panel()
        self.click(self.icon_x, panel["y"] + panel["h"] / 2)
        self.wait(lambda: self.probe.rect() is None, 20, "the popup to close")
        self.pump(0.5)

    def stored_scale(self):
        """uiScale and the popup size as written to the applet's config file."""
        path = self.config_dir / driver.APPLETSRC
        text = path.read_text() if path.exists() else ""
        return " ".join("%s=%s" % (key, (re.findall(r"^%s=(.*)$" % key, text, re.M) or ["-"])[-1])
                        for key in ("uiScale", "popupWidth", "popupHeight"))

    def drag(self, label, edge, moves, shots=None):
        """One press on `edge` ('l', 'r', 't', 'b' combined), the moves as
        (dx, dy, seconds, steps) from the press point (None = hold), a release."""
        if self.probe.rect() is None:
            self.open_popup()
        x, y, w, h = self.probe.rect()
        gx = x + 2 if "l" in edge else x + w - 3 if "r" in edge else x + w / 2
        gy = y + 2 if "t" in edge else y + h - 3 if "b" in edge else y + h / 2
        self.glide(gx, gy, 0.3, 6)
        self.pump(0.3)
        start = len(self.probe.events)
        self.say("\n== %s: edge %s, press at %.0f,%.0f, popup %s" % (label, edge, gx, gy, (x, y, w, h)))
        t0 = time.monotonic()
        self.pointer.button(True)
        self.pump(0.1)
        if shots:
            self.shot(shots + "-1-start")
        marks = []
        for i, move in enumerate(moves):
            if move[0] is None:
                marks.append((time.monotonic() - t0, "hold"))
                self.pump(move[2])
            else:
                dx, dy, seconds, steps = move
                marks.append((time.monotonic() - t0, "to %+d,%+d" % (dx, dy)))
                self.glide(gx + dx, gy + dy, seconds, steps)
                self.pump(0.25)
            if shots and i == 0:
                self.shot(shots + "-2-middle")
        released = time.monotonic()
        self.pointer.button(False)
        self.pump(1.5)
        if shots:
            self.shot(shots + "-3-end")
        self.analyse(t0, released, self.probe.events[start:], marks)

    def analyse(self, t0, released, events, marks):
        during = [(t - t0, what, g) for t, what, g in events if t <= released]
        after = [(t - released, what, g) for t, what, g in events if t > released]
        for t, what in marks:
            span_end = next((u for u, _ in marks if u > t), released - t0)
            sizes = [g for u, k, g in during if t <= u < span_end and k == "geometry"]
            reversals = []
            for axis in (2, 3):
                steps = [b[axis] - a[axis] for a, b in zip(sizes, sizes[1:]) if abs(b[axis] - a[axis]) > 0.5]
                reversals.append(sum(1 for a, b in zip(steps, steps[1:]) if a * b < 0))
            text = "  %6.2fs %-12s %3d geometry changes, reversals w=%d h=%d" % (t, what, len(sizes), *reversals)
            if sizes:
                text += ", size %s -> %s" % (fmt(sizes[0]), fmt(sizes[-1]))
            self.say(text)
        self.say("  compositor resize: " + (", ".join("%s at %.2fs" % (k, u) for u, k, _ in during
                                                       if k.startswith("resize")) or "none seen"))
        changes = [g for _, k, g in after if k == "geometry"]
        settled = "%.0f ms" % (1000 * max(u for u, k, _ in after if k == "geometry")) if changes else "-"
        self.say("  after release: %d changes, last at %s, %s; final %s; %s"
                 % (len(changes), settled, " ".join(fmt(g) for g in changes[:8]), self.probe.rect(), self.stored_scale()))
        with (self.out / "geometry.jsonl").open("a") as log:
            for u, k, g in [(t - t0, what, g) for t, what, g in events]:
                log.write(json.dumps([round(u, 4), k, g]) + "\n")

    def run(self):
        self.start_compositor()
        self.start_daemon()
        self.start_plasma()
        if self.args.where == "middle":
            # Alone between two spacers, so that both sides of the popup are free.
            self.wait(lambda: self.probe.panel() is not None, 20, "the default panel's window")
            # Never an empty panel: Plasma 6.8 then shows no panel window at all.
            self.js("var old = panels()[0].widgets(); panels()[0].addWidget('org.kde.plasma.panelspacer'); old.forEach(w => w.remove()); 'ok'")
            self.add_widget()
            self.js("panels()[0].addWidget('org.kde.plasma.panelspacer'); 'ok'")
        else:
            self.add_widget()
        self.wait(lambda: self.probe.panel() is not None, 20, "the panel window")
        if self.args.panel == "top":
            self.js("panels()[0].location = 'top'; 'ok'")
            self.wait(lambda: self.probe.panel()["y"] == 0, 15, "the panel at the top edge")
        self.pump(2.0)
        # The harness opens the popup once; its centre is the icon's.
        self.wait(lambda: self.probe.rect() is not None, 60, "the popup")
        self.pump(3.0)
        x, _, w, _ = self.probe.rect()
        self.icon_x = x + w / 2
        self.say("panel %s, popup %s, scale %s, %s" % (self.args.panel, self.probe.rect(), SCALE, self.stored_scale()))
        self.scenario()

    def cover(self):
        (self.out / "other.qml").write_text("import QtQuick.Window\nWindow { visible: true; visibility: Window.Maximized; color: 'gray' }\n")
        self.close_popup()
        self.spawn("other", ["/usr/lib/qt6/bin/qml", str(self.out / "other.qml")],
                   self.env(WAYLAND_DISPLAY=self.display, QT_QPA_PLATFORM="wayland"))
        self.pump(3.0)
        self.open_popup()

    def scenario(self):
        down = 1 if self.args.panel == "top" else -1
        v = "b" if self.args.panel == "top" else "t"
        slow = (1.5, 90)
        fast = (0.15, 6)
        if self.args.only == "trace":
            self.drag("release on the wallpaper", v + "r", [(700, 700 * down, 0.6, 20)])
            self.drag("release inside", v + "r", [(-30, -30 * down, 0.3, 10)])
            return
        if self.args.only == "crawl":
            # Pixel by pixel: at 1.35 the compositor then configures sizes that
            # round to the one before.
            for edge, sx, sy in (("r", 1, 0), ("l", -1, 0), (v, 0, down), (v + "r", 1, down)):
                self.say("  release at %d" % (time.time() * 1000))
                self.drag("crawl out, hold, crawl back", edge,
                          [(40 * sx, 40 * sy, 4.0, 40), (None, None, 1.5), (-20 * sx, -20 * sy, 3.0, 60),
                           (None, None, 1.5)])
                self.say("  let go at %d" % (time.time() * 1000))
            return
        if self.args.only == "app":
            # Let go over another program's window: no pointer event tells the widget.
            self.cover()
            for edge, sx, sy in ((v + "r", 1, down), ("r", 1, 0), (v, 0, down), (v + "l", -1, down)):
                self.drag("grow, let go outside", edge, [(60 * sx, 80 * sy, 0.6, 36), (72 * sx, 92 * sy, 0.05, 2)])
                self.drag("shrink, let go outside", edge, [(-40 * sx, -30 * sy, 0.6, 36)])
            return
        if self.args.only == "quick":
            self.drag("slow corner", v + "r", [(80, 90 * down, *slow), (None, None, 2.0), (-40, -40 * down, *fast)],
                      shots="drag")
            self.drag("far out and back", v + "r", [(700, 700 * down, 0.5, 30), (-600, -600 * down, 0.5, 30),
                                                    (0, 0, 0.5, 30)])
            return
        for edge, sx, sy in ((v + "r", 1, down), (v + "l", -1, down), ("r", 1, 0), ("l", -1, 0), (v, 0, down)):
            shots = "drag" if edge == v + "r" else None
            self.drag("slow grow", edge, [(60 * sx, 80 * sy, *slow), (None, None, 2.0)], shots=shots)
            self.drag("fast shrink", edge, [(-60 * sx, -80 * sy, *fast)])
            self.drag("far beyond both limits and back", edge,
                      [(700 * sx, 700 * sy, 0.8, 48), (-500 * sx, -500 * sy, 0.8, 48), (0, 0, 0.5, 30)])
        for edge, sx in ((v + "r", 1), ("l", -1)):
            self.drag("let go far beyond the limit, on the desktop", edge, [(700 * sx, 700 * down if edge != "l" else 0, 0.6, 30)])
            self.drag("let go far below the limit, outside the popup", edge, [(-500 * sx, -500 * down if edge != "l" else 0, 0.6, 30)])
        # Another application under the pointer: it gets the pointer, not Plasma.
        self.cover()
        self.drag("let go over another application", v + "r", [(500, 500 * down, 0.6, 30)])
        self.drag("let go inside again", v + "r", [(-30, -30 * down, 0.3, 10)])
        for name, proc in self.children:
            if name == "other":
                proc.terminate()
                proc.wait(30)
        self.pump(1.0)
        self.drag("leave at a chosen size", v + "r", [(50, 60 * down, *slow)])
        chosen = self.probe.rect()
        self.close_popup()
        self.open_popup()
        self.say("\n== persistence: chosen %s\n  reopened %s" % (chosen[2:], self.probe.rect()[2:]))
        x, y, w, h = self.probe.rect()
        self.click(x + w * 0.66, y + 24)
        self.pump(1.5)
        self.say("  other tab %s" % (self.probe.rect()[2:],))
        x, y, w, h = self.probe.rect()
        self.click(x + w * 0.2, y + 24)
        self.pump(1.5)
        self.say("  first tab %s" % (self.probe.rect()[2:],))
        self.close_popup()
        self.js("var w = %s; w.currentConfigGroup = ['Configuration', 'General'];"
                "w.writeConfig('pinnedTheme', 'dracula'); w.writeConfig('themeMode', 'pinned'); 'ok'" % self.applet)
        self.open_popup()
        self.say("  theme dracula %s, %s" % (self.probe.rect()[2:], self.stored_scale()))
        self.close_popup()
        for name, proc in self.children:
            if name == "plasmashell":
                proc.terminate()
                proc.wait(30)
        self.probe.windows.clear()
        self.probe.popup = None
        self.shell = None
        self.wait(lambda: not self.bus.name_has_owner("org.kde.plasmashell"), 30, "plasmashell to exit")
        self.start_plasma()
        self.wait(lambda: self.probe.rect() is not None, 90, "the popup after the restart")
        self.pump(4.0)
        self.say("  after a plasmashell restart %s, %s" % (self.probe.rect()[2:], self.stored_scale()))


def fmt(g):
    return "%gx%g@%g,%g" % (g[2], g[3], g[0], g[1])


def main():
    ap = argparse.ArgumentParser(description=__doc__.strip().splitlines()[0])
    ap.add_argument("--panel", default="top", choices=["top", "bottom"])
    ap.add_argument("--theme", default="breeze")
    ap.add_argument("--where", default="middle", choices=["middle", "end"], help="the widget's place in the panel")
    ap.add_argument("--only", default="", choices=["", "quick", "trace", "crawl", "app"])
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    driver.refuse_real_session()
    if args.only == "trace":
        os.environ["WAYLAND_DEBUG"] = "client"
    driver.HARNESS_CONFIG = "open=1 openDelay=4000"
    DBusGMainLoop(set_as_default=True)
    nest = ResizeNest(args)
    status = 0
    try:
        nest.run()
    except Exception:
        traceback.print_exc()
        print("windows:", list(nest.probe.windows.values()), file=sys.stderr)
        status = 1
    finally:
        nest.stop()
    return status


if __name__ == "__main__":
    sys.exit(main())
