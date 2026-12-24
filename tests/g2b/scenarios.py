"""SR_CTL=<sunreactorctl> python3 scenarios.py [name...]  -- the TUI scenarios of the G2b grading."""
import re, sys, time, tomllib, os, signal
from term import Term

MONITOR = '\n[[monitors]]\nlogical_id = "desk"\nbackend = "ddc"\nserial = "NONE"\nmin_pct = 15\nmax_pct = 50\n'

def with_monitor(**kw):
    t = Term(**kw); 
    open(t.cfg, "a").write(MONITOR)
    # the TUI re-reads a changed file while idle
    t.drain(2.5); return t

def cfg(t):
    return tomllib.load(open(t.cfg, "rb"))

def make_dirty(t):
    t.key("1"); t.key("\r"); t.key("\x1b[C", 0.0)   # monitor list -> detail -> min +1

def show(label, t):
    print(f"--- {label}\n{t.text()}")

def s_edit():
    t = with_monitor(); make_dirty(t); t.drain(1); show("after edit", t)
    print("min_pct on disk", cfg(t)["monitors"][0]["min_pct"]); t.end()

def s_close_while_saving():
    for delay in (0.0, 0.02, 0.2, 0.39, 0.41, 0.45, 0.6):
        t = with_monitor(); make_dirty(t); t.drain(delay); t.close()
        st = t.wait(4)
        print(f"close {delay}s after edit: exit={st} min_pct={cfg(t)['monitors'][0]['min_pct']}",
              "leftovers", [f for f in os.listdir(os.path.dirname(t.cfg)) if f != 'config.toml'])
        t.end()

def open_theme_picker(t):
    t.key("5", 0.3); t.key("\r", 0.3)

def s_dialog():
    for how in ("close", "TERM", "INT"):
        t = with_monitor(); before = cfg(t)["tui"].get("theme")
        open_theme_picker(t); t.key("\x1b[B"); t.key("\x1b[B", 0.4)
        if how == "close": t.close()
        else: os.kill(t.tui, getattr(signal, "SIG" + how))
        print(f"dialog, {how}: exit={t.wait(4)} theme {before} -> {cfg(t)['tui'].get('theme')}"); t.end()
    # an unsaved value, then at once the picker: the previewed theme must not be written
    for how in ("close", "TERM"):
        t = with_monitor(); before = cfg(t)["tui"].get("theme")
        make_dirty(t); t.key("5", 0.0); t.key("\r", 0.05); t.key("\x1b[B", 0.05); t.key("\x1b[B", 1.0)
        show("picker over unsaved edit", t)
        if how == "close": t.close()
        else: os.kill(t.tui, signal.SIGTERM)
        print(f"dirty+dialog, {how}: exit={t.wait(4)} theme {before} -> {cfg(t)['tui'].get('theme')}, min_pct={cfg(t)['monitors'][0]['min_pct']}"); t.end()

def s_slow():
    # A reader that stops: the screen is being written and nobody takes it.
    for how in ("close", "TERM"):
        t = with_monitor(cols=200, rows=60)
        for i in range(40):
            os.write(t.fd, b"12345"[i % 5:i % 5 + 1]); time.sleep(0.03)
        make_dirty_keys = b"1\r\x1b[C"; os.write(t.fd, make_dirty_keys); time.sleep(2)
        if how == "close": t.close(); print(f"stalled reader, close: exit={t.wait(5)}", "min_pct", cfg(t)["monitors"][0]["min_pct"])
        else:
            os.kill(t.tui, signal.SIGTERM); time.sleep(3)
            alive = os.waitpid(t.pid, os.WNOHANG)[0] == 0
            print("stalled reader, TERM: alive after 3 s:", alive, "min_pct", cfg(t)["monitors"][0]["min_pct"])
            if alive: print("   ...after draining: exit", t.wait(5), "min_pct", cfg(t)["monitors"][0]["min_pct"])
            else: t.status = 0
        t.end()
    # Keys arriving a byte at a time, as over a slow link: escape sequences split.
    t = with_monitor(); t.key("1")
    for b in b"\x1b[C\x1b[C\x1b[B\x1b[D": os.write(t.fd, bytes([b])); t.drain(0.08)
    t.drain(1); print("split escape sequences: min/max", cfg(t)["monitors"][0]["min_pct"], cfg(t)["monitors"][0]["max_pct"], "alive", t.wait(0.2) is None)
    show("after split keys", t); t.end()

def s_suspend():
    for how in ("ctrl-z", "tstp"):
        t = with_monitor(job_control=True)
        for i in range(2):
            if how == "ctrl-z": t.key("\x1a", 1.0)
            else: os.kill(t.tui, signal.SIGTSTP); t.drain(1.0)
            state = open(f"/proc/{t.tui}/stat").read().rsplit(")",1)[1].split()[0]
            left_alt = 1049 << 5 not in t.screen.mode
            import termios
            canon = bool(termios.tcgetattr(t.fd)[3] & termios.ICANON)
            os.kill(t.tui, signal.SIGCONT); t.drain(1.5)
            print(f"{how} #{i}: state={state} left-alt={left_alt} canonical={canon} redrawn={'SunReactor' in t.text()} raw-again={not termios.tcgetattr(t.fd)[3] & termios.ICANON}")
        t.key("q", 0.2); print("quit", t.wait(4)); t.end()
    # terminal closed while stopped
    t = with_monitor(job_control=True); os.write(t.fd, b"1\r\x1b[C"); t.drain(0.05)
    os.kill(t.tui, signal.SIGTSTP); t.drain(1.0); pid = t.tui; t.close(); time.sleep(0.3)
    try: os.kill(pid, signal.SIGCONT)
    except ProcessLookupError: pass
    time.sleep(3)
    alive = os.path.exists(f"/proc/{pid}") and open(f"/proc/{pid}/stat").read().rsplit(")",1)[1].split()[0] != "Z"
    print("closed while stopped, then CONT: alive", alive, "min_pct", cfg(t)["monitors"][0]["min_pct"]); t.end()

def s_resize():
    import random
    r = random.Random(7); t = with_monitor()
    for i in range(1500):
        t.resize(r.choice((1, 2, 10, 39, 40, 80, 100, 200, 500)), r.choice((1, 2, 5, 11, 12, 24, 60, 200)))
        if i % 7 == 0: os.write(t.fd, r.choice((b"1", b"2", b"3", b"4", b"5", b"?", b"\x1b[B", b"\t")))
        t.drain(0.002)
    t.resize(100, 30); t.drain(2)
    print("storm: alive", t.wait(0.1) is None, "cpu s in 2 s", round(t.cpu(), 2), "drawn", "SunReactor" in t.text())
    t.resize(40, 12); t.drain(1); show("40x12 after storm", t)
    t.end()

def s_small():
    t = with_monitor(cols=40, rows=12)
    for k in "12345":
        t.key(k, 0.5); show(f"40x12 tab {k}", t)
    t.key("?", 0.4); show("40x12 help", t); t.key("\x1b", 0.4); t.key("5"); t.key("\r", 0.5); show("40x12 theme picker", t)
    t.end()

def s_colour():
    for env in ({"NO_COLOR": "1"}, {"TERM": "xterm"}, {"TERM": "linux"}, {"TERM": "dumb"}, {"TERM": "xterm-256color"}):
        t = with_monitor(env=env)
        for k in "12345?": t.key(k, 0.4)
        codes = set()
        for m in re.finditer(rb"\x1b\[([0-9;]*)m", t.raw):
            p = [int(x or 0) for x in m[1].split(b";")]
            i = 0
            while i < len(p):
                if p[i] in (38, 48, 58):
                    n = 3 if p[i+1] == 5 else 5
                    codes.add(f"{p[i]};{p[i+1]}" + (f";{p[i+2]}" if p[i+1] == 5 else "")); i += n
                else: codes.add(str(p[i])); i += 1
        ext = sorted(c for c in codes if ";" in c)
        basic = sorted((int(c) for c in codes if ";" not in c))
        idx = [int(c.split(";")[2]) for c in ext if c.split(";")[1] == "5"]
        print(env, "truecolour:", any(c.endswith(";2") for c in ext), "indexed>15:", sum(i > 15 for i in idx), "indexed<=15:", sorted(i for i in idx if i <= 15)[:20], "sgr:", basic)
        t.end()

def s_daemon():
    t = with_monitor(); d = t.daemon
    def line(label, wait=2.5):
        t.drain(wait); top = t.text().splitlines()[0]
        print(f"{label}: {top.strip()} | alive={t.wait(0.01) is None}")
    line("normal")
    d.stop(); line("daemon stopped"); show("stopped", t)
    d.start(); line("daemon restarted")
    for mode in ("garbage", "huge", "half", "close", "version", "error", "ok"):
        d.mode = mode; line(f"answers {mode}")
        if mode in ("version", "error"): show(mode, t)
    d.mode = "hang"; line("hangs", 9)
    t.key("5"); t.key("s", 3); line("suspend during hang", 3); show("hang", t)
    t0 = time.time(); t.key("q", 0); st = t.wait(30); print("quit during hang: exit", st, f"{time.time()-t0:.1f}s"); t.end()
    # keys during a reload, and flapping
    t = with_monitor(); d = t.daemon
    for i in range(20):
        d.stop(); t.drain(0.15); d.start(); os.write(t.fd, b"\x1b[B5s1r4r"); t.drain(0.2)
    d.mode = "ok"; t.drain(3); print("after flapping:", t.text().splitlines()[0].strip(), "alive", t.wait(0.1) is None); t.end()

for name in sys.argv[1:] or [n[2:] for n in globals() if n.startswith("s_")]:
    print(f"===== {name}", flush=True)
    globals()["s_" + name]()
