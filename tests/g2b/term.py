"""A pseudo-terminal with a screen (pyte), a throwaway HOME and a fake daemon."""
import fcntl, json, os, pty, select, shutil, signal, socket, struct, subprocess
import tempfile, termios, threading, time
import pyte

BIN = os.environ["SR_CTL"]

def status(**over):
    now = int(time.time())
    s = dict(daemon_alive=True, config_path="x", tick_seconds=5, dry_run=False, suspended=False,
             desktop_idle_dimmed=False, suspend_until_epoch_s=None, manual_override_active=False,
             per_monitor_override_until_epoch_s=None, global_override_percent=None,
             global_override_until_epoch_s=None, configured_monitors=1, stateful_monitors=0,
             weather=None, monitors=[], solar_elevation=12.0, now_epoch_s=now,
             sunrise_epoch_s=now - 3600, sunset_epoch_s=now + 3600)
    s.update(over)
    return s

class Daemon:
    """mode: ok | garbage | huge | version | hang | close | half | error"""
    def __init__(self, home):
        self.path = f"{home}/sunreactor/control.sock"
        os.makedirs(f"{home}/sunreactor", mode=0o700, exist_ok=True)
        self.mode, self.sock, self.seen = "ok", None, []
    def start(self):
        if os.path.exists(self.path): os.unlink(self.path)
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.bind(self.path); self.sock.listen(16)
        threading.Thread(target=self._run, args=(self.sock,), daemon=True).start()
    def stop(self):
        self.sock.shutdown(socket.SHUT_RDWR); self.sock.close(); os.unlink(self.path)
    def _run(self, s):
        while True:
            try: c, _ = s.accept()
            except OSError: return
            threading.Thread(target=self._one, args=(c,), daemon=True).start()
    def _one(self, c):
        try:
            req = json.loads(c.makefile("rb").readline())
            self.seen.append(req.get("request"))
            m = self.mode
            if m == "hang": time.sleep(20); return
            if m == "close": return
            if m == "garbage": out = os.urandom(300).replace(b"\n", b"x") + b"\n"
            elif m == "huge": out = b"a" * 5_000_000 + b"\n"
            elif m == "half": out = b'{"version":1,"response":"stat'
            elif m == "version": out = b'{"version":99,"response":"ack","message":"hi"}\n'
            elif m == "error": out = json.dumps(dict(version=1, response="error", code="internal_error", message="\x1b[2J\x1b[31mBOOM" * 40)).encode() + b"\n"
            else:
                body = (dict(response="status", status=status()) if req.get("request") == "status"
                        else dict(response="ack", message="ok"))
                out = json.dumps(dict(version=1, **body)).encode() + b"\n"
            c.sendall(out)
        except Exception:
            pass
        finally:
            c.close()

class Term:
    def __init__(self, cols=100, rows=30, env=None, daemon=True, home=None, job_control=False):
        self.home = home or tempfile.mkdtemp(prefix="g2b-")
        self.cfg = f"{self.home}/.config/sunreactor/config.toml"
        self.env = {"HOME": self.home, "XDG_RUNTIME_DIR": self.home, "TERM": "xterm-256color",
                    "LANG": "C.UTF-8", "PATH": "/nonexistent", **(env or {})}
        if not os.path.exists(self.cfg):
            subprocess.run([BIN, "config", "init"], env=self.env, check=True, capture_output=True)
        self.daemon = Daemon(self.home) if daemon else None
        if self.daemon: self.daemon.start()
        self.cols, self.rows = cols, rows
        self.screen = pyte.Screen(cols, rows); self.stream = pyte.ByteStream(self.screen)
        self.raw = b""; self.status = None
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.fd = master
        r, w = os.pipe()
        self.pid = os.fork()
        if self.pid == 0:
            os.close(master); os.close(r)
            os.setsid(); fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
            for i in (0, 1, 2): os.dup2(slave, i)
            if job_control:
                # A shell stand-in, so that stop signals are not discarded as for an orphan.
                signal.signal(signal.SIGTTOU, signal.SIG_IGN); signal.signal(signal.SIGHUP, signal.SIG_IGN)
                child = os.fork()
                if child == 0:
                    os.setpgid(0, 0); os.tcsetpgrp(0, os.getpid())
                    for s in (signal.SIGTTOU, signal.SIGHUP): signal.signal(s, signal.SIG_DFL)
                    os.execve(BIN, [BIN, "tui"], self.env)
                os.write(w, str(child).encode())
                while True:
                    _, st = os.waitpid(child, os.WUNTRACED)
                    if os.WIFSTOPPED(st):
                        os.write(1, b"\r\n[stopped]\r\n"); continue
                    os._exit(os.waitstatus_to_exitcode(st) & 255)
            os.execve(BIN, [BIN, "tui"], self.env)
        os.close(slave); os.close(w)
        self.tui = int(os.read(r, 32)) if job_control else self.pid
        os.close(r)
    def drain(self, t=1.0):
        end = time.time() + t
        while True:
            if self.fd is None: time.sleep(max(0, end - time.time())); return
            if select.select([self.fd], [], [], 0.02)[0]:
                try: d = os.read(self.fd, 65536)
                except OSError: d = b""
                if not d: return
                self.raw += d; self.stream.feed(d)
                if b"\x1b[c" in d: os.write(self.fd, b"\x1b[?62c")
            if time.time() >= end: return
    def key(self, k, t=0.15):
        os.write(self.fd, k.encode() if isinstance(k, str) else k); self.drain(t)
    def text(self): return "\n".join(l.rstrip() for l in self.screen.display)
    def resize(self, cols, rows):
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.screen.resize(rows, cols)
    def close(self):
        os.close(self.fd); self.fd = None
    def wait(self, t=5.0):
        end = time.time() + t
        while time.time() < end:
            pid, st = os.waitpid(self.pid, os.WNOHANG)
            if pid: self.status = os.waitstatus_to_exitcode(st); return self.status
            self.drain(0.05)
        return None
    def cpu(self, t=2.0):
        def read():
            f = open(f"/proc/{self.tui}/stat").read().rsplit(")", 1)[1].split()
            return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
        a = read(); self.drain(t); return read() - a
    def end(self):
        if self.status is None:
            for p in (self.tui, self.pid):
                try: os.kill(p, signal.SIGKILL)
                except ProcessLookupError: pass
            try: os.waitpid(self.pid, 0)
            except ChildProcessError: pass
        if self.fd is not None: os.close(self.fd)
        shutil.rmtree(self.home, ignore_errors=True)
