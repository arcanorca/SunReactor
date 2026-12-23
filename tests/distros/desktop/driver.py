#!/usr/bin/env python3
"""One headless desktop against the real daemon, a stateful fake ddcutil, a fake
panel and a mock logind. Run by ../run.sh inside the desktop image, on a private
session bus: driver.py <desktop>. Prints one line per step and a verdict."""

import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

DESKTOP = sys.argv[1]
HERE = Path(__file__).resolve().parent
TMP = Path("/tmp/scenario")
RUNTIME = TMP / "runtime"
DRM = Path("/sys/class/drm")
PANEL = Path("/sys/class/backlight/intel_backlight/brightness")
DDC = TMP / "ddc"
OUTPUT = TMP / "out"
failures = []
processes = []

# What each desktop is started with, and how it is told to blank the screens.
WLR = {"WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman", "WLR_LIBINPUT_NO_DEVICES": "1",
       "WLR_HEADLESS_OUTPUTS": "2"}
DESKTOPS = {
    "sway": (["sway", "-c", "/dev/null"], WLR, "swaymsg output '*' power off", "swaymsg output '*' power on"),
    "labwc": (["labwc"], WLR, "wlopm --off '*'", "wlopm --on '*'"),
    "river": (["river", "-c", "true"], WLR, "wlopm --off '*'", "wlopm --on '*'"),
    "hyprland": (["Hyprland", "-c", "/tmp/scenario/hyprland.conf"],
                 {"AQ_BACKENDS": "headless", "HYPRLAND_HEADLESS_ONLY": "1", "LIBGL_ALWAYS_SOFTWARE": "1"},
                 "hyprctl dispatch dpms off", "hyprctl dispatch dpms on"),
    "kwin": (["kwin_wayland", "--virtual", "--output-count", "2", "--socket", "wayland-kwin", "--lockscreen"
              if os.environ.get("SR_KWIN_LOCKED") else "--no-global-shortcuts"],
             {"XDG_CURRENT_DESKTOP": "KDE", "LIBGL_ALWAYS_SOFTWARE": "1", "KDE_FULL_SESSION": "true",
              "KWIN_WAYLAND_NO_PERMISSION_CHECKS": "1"},
             "kscreen-doctor --dpms off", "kscreen-doctor --dpms on"),
    "gnome": (["gnome-shell", "--headless", "--virtual-monitor", "1280x720", "--virtual-monitor", "1280x720",
               "--wayland-display", "wayland-gnome"],
              {"XDG_CURRENT_DESKTOP": "GNOME", "LIBGL_ALWAYS_SOFTWARE": "1"},
              "busctl --user set-property org.gnome.Mutter.DisplayConfig /org/gnome/Mutter/DisplayConfig "
              "org.gnome.Mutter.DisplayConfig PowerSaveMode i 3",
              "busctl --user set-property org.gnome.Mutter.DisplayConfig /org/gnome/Mutter/DisplayConfig "
              "org.gnome.Mutter.DisplayConfig PowerSaveMode i 0"),
    "x11": (["Xvfb", ":7", "-screen", "0", "1280x720x24", "+extension", "DPMS"], {},
            "xset dpms force off", "xset dpms force on"),
    "none": (None, {}, None, None),
}
DESKTOPS["waybar"] = DESKTOPS["sway"]
LOCKERS = {
    "sway": "swaylock -f", "labwc": "swaylock -f", "river": "swaylock -f", "hyprland": "swaylock -f",
    "kwin": "busctl --user call org.freedesktop.ScreenSaver /ScreenSaver org.freedesktop.ScreenSaver Lock",
    "gnome": "busctl --user call org.gnome.ScreenSaver /org/gnome/ScreenSaver org.gnome.ScreenSaver Lock",
}


def shell(command, env, timeout=10):
    try:
        done = subprocess.run(command, shell=True, env=env, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        return 124, str(error)
    return done.returncode, (done.stdout + done.stderr).strip()


def spawn(name, command, env):
    log = open(OUTPUT / f"{name}.log", "w")
    process = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    processes.append(process)
    return process


def wait_for(condition, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if condition():
            return True
        time.sleep(0.25)
    return False


def status():
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(10)
        client.connect(str(RUNTIME / "sunreactor/control.sock"))
        client.sendall(b'{"version":1,"request":"status"}\n')
        return json.loads(client.makefile().readline())["status"]


def hardware():
    raw = int(PANEL.read_text())
    return {"left": int((DDC / "b7").read_text()), "right": int((DDC / "b9").read_text()), "panel": raw // 10}


def daemon_log():
    return (OUTPUT / "daemon.log").read_text()


def step(name, seconds=8, expect=None):
    """Lets the daemon react, then records what it says and what the hardware holds."""
    time.sleep(seconds)
    body = status()
    seen = []
    for monitor in body["monitors"]:
        hold = monitor.get("external_hold")
        problem = (monitor.get("problem") or {}).get("code")
        wait = monitor.get("wait")
        text = f"{monitor['logical_id']}={monitor['last_applied_percent']}"
        if monitor.get("override_percent") is not None:
            text += f" override={monitor['override_percent']}"
        if hold:
            text += f" HOLD={hold}"
        if problem:
            text += f" problem={problem}"
        if wait:
            text += f" wait={wait}"
        seen.append(text)
        if monitor["last_applied_percent"] is None:
            failures.append(f"{name}: {monitor['logical_id']} has no brightness")
        if monitor.get("override_percent") is not None or hold:
            failures.append(f"{name}: {monitor['logical_id']} is held although nobody asked")
    values = hardware()
    print(f"STEP {name}: {'; '.join(seen)} | hardware {values}")
    if expect and not expect(values):
        failures.append(f"{name}: hardware shows {values}")
    return values


def settle(name, expect, present, limit=120):
    """Seconds until the hardware holds what it should again, with a user there."""
    started = time.time()
    moved = [0.0]

    def right():
        if present and time.time() - moved[0] > 15:
            moved[0] = time.time()
            present()
        return expect(hardware())

    if wait_for(right, limit):
        print(f"NOTE {name}: hardware right after {time.time() - started:.0f}s")
    else:
        failures.append(f"{name}: hardware still shows {hardware()} after {limit}s")


def said(pattern, since=0):
    return re.findall(pattern, daemon_log()[since:])


def noon_longitude():
    """Where it is solar noon right now."""
    now = time.gmtime()
    return (12 - now.tm_hour - now.tm_min / 60) * 15


def main():
    shutil.rmtree(TMP, ignore_errors=True)
    for directory in (RUNTIME, DDC, OUTPUT, TMP / "config/sunreactor", TMP / "state", TMP / "cache", TMP / "bin"):
        directory.mkdir(parents=True)
    RUNTIME.chmod(0o700)
    for bus in (7, 9):
        (DDC / f"b{bus}").write_text("70\n")
    shutil.copy(HERE / "ddcutil", TMP / "bin/ddcutil")
    for connector in ("card1-DP-1", "card1-DP-3"):
        (DRM / connector / "status").write_text("connected\n")
    (TMP / "hyprland.conf").write_text("monitor=,preferred,auto,1\n")

    base = {"HOME": str(TMP), "PATH": f"{TMP}/bin:/usr/bin:/usr/sbin", "LANG": "C.UTF-8",
            "XDG_RUNTIME_DIR": str(RUNTIME), "XDG_CONFIG_HOME": str(TMP / "config"),
            "XDG_STATE_HOME": str(TMP / "state"), "XDG_CACHE_HOME": str(TMP / "cache"),
            "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"],
            "DBUS_SYSTEM_BUS_ADDRESS": "unix:path=/tmp/system-bus", "FAKE_DDC": str(DDC),
            "FAKE_LOGIND_LOG": str(OUTPUT / "logind.log"),
            "XDG_SESSION_TYPE": {"x11": "x11", "none": "tty"}.get(DESKTOP, "wayland")}
    command, extra, off, on = DESKTOPS[DESKTOP]
    env = {**base, **extra}

    spawn("system-bus", ["dbus-daemon", f"--config-file={HERE}/system-bus.conf", "--nofork"], env)
    wait_for(lambda: Path("/tmp/system-bus").exists(), 5)
    spawn("logind", ["/usr/bin/python3", str(HERE / "logind.py")], env)
    time.sleep(1)

    session = dict(env)
    if command:
        compositor = spawn("compositor", command, env)
        if DESKTOP == "x11":
            session["DISPLAY"] = ":7"
            wait_for(lambda: Path("/tmp/.X11-unix/X7").exists(), 10)
        else:
            sockets = lambda: [p for p in RUNTIME.glob("wayland-*") if not p.name.endswith(".lock")]
            if not wait_for(lambda: sockets() or compositor.poll() is not None, 30) or not sockets():
                print(f"RESULT cannot run: {DESKTOP} opened no Wayland socket (exit {compositor.poll()})")
                print((OUTPUT / "compositor.log").read_text()[-1500:])
                return 2
            session["WAYLAND_DISPLAY"] = sockets()[0].name
            time.sleep(3)
            for socket_path in RUNTIME.glob("sway-ipc.*"):
                session["SWAYSOCK"] = str(socket_path)
            for instance in (RUNTIME / "hypr").glob("*"):
                session["HYPRLAND_INSTANCE_SIGNATURE"] = instance.name

    (TMP / "config/sunreactor/config.toml").write_text(
        "[daemon]\ntick_seconds = 15\nprobe_seconds = 5\ndesktop_idle_sync = true\n"
        "desktop_idle_timeout_minutes = 1\nsmooth_transition = false\nlog_level = \"debug\"\n\n"
        f"[location]\nlatitude = 0.0\nlongitude = {noon_longitude():.1f}\ntimezone = \"UTC\"\n\n"
        "[weather]\nenabled = false\n\n"
        + "".join(f"[[monitors]]\nlogical_id = \"{name}\"\nbackend = \"ddc\"\nserial = \"{serial}\"\n"
                  f"connector = \"{connector}\"\nmin_pct = 20\nmax_pct = 40\n\n"
                  for name, serial, connector in (("left", "SN1", "card1-DP-1"), ("right", "SN2", "card1-DP-3")))
        + "[[monitors]]\nlogical_id = \"panel\"\nbackend = \"backlight\"\n"
          "sysfs_path = \"/sys/class/backlight/intel_backlight\"\nmin_pct = 20\nmax_pct = 40\n")
    session["SUNREACTOR_LOG"] = "debug"
    spawn("daemon", ["/sr/sunreactord"], {**session, "PATH": f"{session['PATH']}:/sr"})
    if not wait_for(lambda: (RUNTIME / "sunreactor/control.sock").exists(), 10):
        print("RESULT daemon did not start")
        print(daemon_log()[-2000:])
        return 1

    def touch():
        """One small pointer movement, the way this desktop accepts one."""
        if DESKTOP == "x11":
            return shell("xdotool mousemove_relative 7 7", session)
        if DESKTOP == "gnome":
            return shell(f"/usr/bin/python3 {HERE}/gnome_input.py", session)
        if DESKTOP == "none":
            return 1, "no input device"
        if DESKTOP == "kwin":
            return shell(f"/usr/bin/python3 {HERE}/kwin_input.py", session)
        return shell("wtype -k Shift_L >/dev/null", session)

    def target(values):
        return all(36 <= value <= 40 for value in values.values())

    start = step("startup", 15, target)
    if DESKTOP == "waybar":
        return status_bar(session)
    code, message = touch()
    can_touch = code == 0
    print(f"NOTE synthetic input: {'yes' if can_touch else 'no: ' + message[:200]}")

    mark = len(daemon_log())
    step("user-away-40s", 40)

    dimmed = step("idle-75s", 35)
    print(f"NOTE idle dim happened: {dimmed != start}")
    if can_touch:
        touch()
        step("input-returns", 8, target)
        # Only a watcher that saw the user leave can report the return.
        print(f"NOTE compositor reported away and back: {bool(said('WaylandIdleResume', mark))}")

    mark = len(daemon_log())
    if DESKTOP in LOCKERS:
        code, message = shell(f"{LOCKERS[DESKTOP]} >/dev/null 2>&1", session)
        time.sleep(8)
        hint = "SetLockedHint True" in (OUTPUT / "logind.log").read_text() if (OUTPUT / "logind.log").exists() else False
        print(f"NOTE locker exit={code}; the desktop told logind it is locked: {hint} {message[:160]}")
        step("locker-running", 2)
        shell("pkill -x swaylock", session)
        if can_touch:
            touch()
    shell("busctl --system call org.freedesktop.login1 /org/freedesktop/login1 org.sunreactor.Test Set sb LockedHint true", session)
    # The daemon polls logind once a second; dim only once it has seen the lock.
    time.sleep(3)
    # What a desktop's own dimming leaves behind while locked.
    (DDC / "b7").write_text("5\n")
    step("locked+monitor-dimmed", 15)
    shell("busctl --system call org.freedesktop.login1 /org/freedesktop/login1 org.sunreactor.Test Set sb LockedHint false", session)
    settle("unlocked", target, touch if can_touch else None)
    step("unlocked", 2)

    mark = len(daemon_log())
    if off:
        code, message = shell(off, session)
        print(f"NOTE display off exit={code} {message[:200]}")
    (DDC / "asleep").write_text("")
    step("display-off-30s", 30)
    print(f"NOTE compositor reported screens off: {bool(said('screens_off: true', mark))}")
    (DDC / "asleep").unlink()
    # A monitor that forgot its brightness while it slept.
    (DDC / "b7").write_text("100\n")
    (DDC / "b9").write_text("50\n")
    if on:
        code, message = shell(on, session)
        print(f"NOTE display on exit={code} {message[:200]}")
    settle("display-on", target, touch if can_touch else None)
    step("display-on", 2)

    (DRM / "card1-DP-3/status").write_text("disconnected\n")
    add_output(session)
    step("output-removed", 20)
    (DRM / "card1-DP-3/status").write_text("connected\n")
    (DDC / "b9").write_text("100\n")
    remove_output(session)
    settle("output-back", target, touch if can_touch else None)
    step("output-back", 2)

    print("NOTE watcher log: " + ", ".join(sorted(set(said(
        r"idle_watcher_\w+(?: strategy=\S+| reason=[^\n]+)?|wayland_idle_unavailable[^\n]*|WaylandIdleResume|seat_state_changed[^\n]*screens_off: true|request=idle_\w+")))))
    calls = (OUTPUT / "logind.log").read_text().split("\n") if (OUTPUT / "logind.log").exists() else []
    print("NOTE logind calls: " + ", ".join(sorted({" ".join(c.split()[:2]) for c in calls if c})))
    print("RESULT " + ("pass" if not failures else "FAIL\n  " + "\n  ".join(failures)))
    return 1 if failures else 0


def status_bar(session):
    """contrib/waybar in a real waybar, and the actions its clicks and keys run."""
    home = TMP / ".config/waybar"
    home.mkdir(parents=True)
    for name in ("sunreactor.sh", "config.jsonc"):
        shutil.copy(HERE.parents[2] / "contrib/waybar" / name, home / name)
    env = {**session, "SUNREACTORCTL": "/sr/sunreactorctl"}
    module = f"{home}/sunreactor.sh"

    def act(action, seconds=4):
        code, message = shell(f"{module} {action}", env, 30)
        time.sleep(seconds)
        text = shell(module, env)[1]
        print(f"STEP {action or 'show'}: exit={code} {message[:200] if action else ''} -> {text}")
        if code != 0:
            failures.append(f"{action}: exit {code} {message}")
        try:
            return json.loads(text)
        except ValueError:
            failures.append(f"{action}: not JSON: {text}")
            return {}

    def expect(name, shown, **wanted):
        for key, value in wanted.items():
            if shown.get(key) != value:
                failures.append(f"{name}: {key} is {shown.get(key)!r}, not {value!r}")

    start = act("")
    expect("show", start, **{"class": "auto"})
    percent = start.get("percentage", 0)
    spawn("waybar", ["waybar", "-c", f"{home}/config.jsonc"], env)
    time.sleep(8)
    print(f"NOTE screenshot exit={shell(f'grim {OUTPUT}/bar.png', env)[0]}")
    expect("up", act("up"), percentage=percent + 5, **{"class": "held"})
    expect("down", act("down"), percentage=percent, **{"class": "held"})
    expect("toggle", act("toggle"), **{"class": "paused"})
    act("toggle")
    expect("auto", act("auto"), **{"class": "auto"})
    time.sleep(6)
    log = (OUTPUT / "waybar.log").read_text()
    bad = [line for line in log.splitlines() if "[error]" in line or "sunreactor" in line.lower() and "warn" in line]
    failures.extend(f"waybar: {line}" for line in bad[:5])
    for process in processes:
        if process.args[0] == "/sr/sunreactord":
            process.kill()
    time.sleep(1)
    expect("daemon stopped", act("", 0), **{"class": "offline"})
    print("RESULT " + ("pass" if not failures else "FAIL\n  " + "\n  ".join(failures)))
    return 1 if failures else 0


def add_output(env):
    """Output added and removed in the compositor itself, where it can."""
    command = {"sway": "swaymsg create_output", "hyprland": "hyprctl output create headless"}.get(DESKTOP)
    if command:
        print(f"NOTE compositor output added: {shell(command, env)[0] == 0}")


def remove_output(env):
    command = {"sway": "swaymsg output HEADLESS-3 unplug", "hyprland": "hyprctl output remove HEADLESS-2"}.get(DESKTOP)
    if command:
        print(f"NOTE compositor output removed: {shell(command, env)[0] == 0}")


try:
    code = main()
finally:
    for process in reversed(processes):
        process.kill()
sys.exit(code)
