# G2 reproduction: `python3 tests/g2/pty_tui.py target/debug/sunreactorctl` (run it where no daemon is reachable).
# The "close" runs close the terminal and report a process that lives on, spinning.
import os, pty, signal, sys, time, select, termios, shutil, tempfile
binary = sys.argv[1]
def run(sig, group=False):
    home = tempfile.mkdtemp()
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(binary, [binary, "tui"], {"HOME": home, "XDG_RUNTIME_DIR": home, "TERM": "xterm-256color", "LANG": "C.UTF-8", "PATH": "/nonexistent"})
    import fcntl, struct
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
    out = b""
    def drain(t):
        nonlocal out
        end = time.time() + t
        while time.time() < end:
            if select.select([fd], [], [], 0.05)[0]:
                try:
                    d = os.read(fd, 65536)
                    if not d: return
                    out += d
                    if b"\x1b[6n" in d: os.write(fd, b"\x1b[1;1R")
                    if b"\x1b[c" in d: os.write(fd, b"\x1b[?62c")
                except OSError:
                    return
    drain(3)
    if sig == "close":
        os.close(fd)
    else:
        os.kill(pid, sig)
    if sig != "close": drain(3)
    for _ in range(100):
        done, status = os.waitpid(pid, os.WNOHANG)
        if done: break
        time.sleep(0.05)
    else:
        def cpu():
            f=open(f"/proc/{pid}/stat").read().rsplit(")",1)[1].split(); return (int(f[11])+int(f[12]))/os.sysconf("SC_CLK_TCK")
        a=cpu(); time.sleep(5); b=cpu()
        st=open(f"/proc/{pid}/status").read()
        print("still alive after close; cpu seconds in 5 s:", round(b-a,2), [l for l in st.splitlines() if l.startswith(("State","SigPnd","ShdPnd","SigCgt","Threads"))])
        os.system(f"ls /proc/{pid}/task | xargs -I@ cat /proc/{pid}/task/@/wchan; echo")
        os.kill(pid, signal.SIGKILL); os.waitpid(pid, 0); status = "HUNG"
    shutil.rmtree(home)
    lflag = "n/a"
    if sig != "close":
        try: lflag = bool(termios.tcgetattr(fd)[3] & termios.ICANON)
        except Exception as e: lflag = str(e)
    print(repr(out[:600])) if sig == signal.SIGTERM else None
    print(sig, "status", status, "left-alt", b"\x1b[?1049l" in out, "cursor", b"\x1b[?25h" in out, "bytes", len(out))
for i in range(3): run("close")
