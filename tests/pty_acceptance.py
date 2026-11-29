"""Linux end-to-end checks against the compiled tsplit, using a real controlling PTY."""
import errno
import fcntl
import json
import os
import pathlib
import pty
import re
import select
import signal
import struct
import sys
import tempfile
import termios
import time

BIN = os.path.abspath(sys.argv[1])
def require(condition, message):
    if not condition:
        raise AssertionError(message)

class Terminal:
    def __init__(self, cwd, env, args=()):
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(cwd)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
            os.execve(BIN, [BIN, *args], env)
        self.pid, self.fd = pid, fd
        self.closed = False
        self.buffer = bytearray()
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
    def read(self, seconds=0.1):
        end = time.monotonic() + seconds
        out = bytearray()
        while time.monotonic() < end:
            if not select.select([self.fd], [], [], max(0, end-time.monotonic()))[0]:
                break
            try:
                data = os.read(self.fd, 65536)
            except OSError as exc:
                if exc.errno == errno.EIO:
                    break
                raise
            if not data:
                break
            out.extend(data)
        self.buffer.extend(out)
        if len(self.buffer)>200000:
            del self.buffer[:-100000]
        return out
    def expect(self, needle, seconds=20):
        end = time.monotonic()+seconds
        while time.monotonic()<end:
            self.read()
            if needle in self.buffer:
                return
        raise AssertionError(f"missing {needle!r}; output {bytes(self.buffer[-2000:])!r}")
    def send(self, data):
        os.write(self.fd, data)
    def quit(self):
        self.buffer.clear()
        self.send(b"\x02q")
        end=time.monotonic()+20
        confirmed = False
        while time.monotonic()<end:
            self.read()
            if not confirmed and b"Quit (Y)" in self.buffer:
                self.send(b"y")
                confirmed = True
            pid,status=os.waitpid(self.pid,os.WNOHANG)
            if pid:
                self.closed=True
                require(os.waitstatus_to_exitcode(status)==0, "tsplit quit failed")
                return
        raise AssertionError("tsplit did not quit")
    def cleanup(self):
        if not self.closed:
            try:
                os.kill(self.pid, signal.SIGTERM)
                end=time.monotonic()+2
                while time.monotonic()<end:
                    if os.waitpid(self.pid,os.WNOHANG)[0]:
                        self.closed=True
                        break
                    time.sleep(.05)
                if not self.closed:
                    os.kill(self.pid,signal.SIGKILL)
                    os.waitpid(self.pid,0)
            except ProcessLookupError:
                pass
            except ChildProcessError:
                pass
        os.close(self.fd)

def ticks(pid):
    fields=pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")",1)[1].split()
    return int(fields[11])+int(fields[12])
def live(pid):
    p=pathlib.Path(f"/proc/{pid}/stat")
    try:
        return p.read_text().rsplit(")",1)[1].split()[0]!="Z"
    except FileNotFoundError:
        return False
def wait_state(t, root, pred):
    end=time.monotonic()+20
    while time.monotonic()<end:
        t.read()
        for p in root.glob("tsplit/layouts/*.json"):
            try:
                d=json.loads(p.read_text())
                if pred(d):
                    return d
            except (FileNotFoundError,json.JSONDecodeError):
                pass
    raise AssertionError("expected layout checkpoint not found")
def leafs(n):
    if n["kind"]=="pane":
        return [n]
    return leafs(n["first"])+leafs(n["second"])

def graphics_tests():
    with tempfile.TemporaryDirectory(prefix="tsplit-graphics-") as d:
        root = pathlib.Path(d)
        env = {**os.environ, "TERM": "xterm-256color", "SHELL": "/bin/sh",
               "PS1": "TSPLIT_READY> ", "XDG_STATE_HOME": str(root / "state"),
               "XDG_CONFIG_HOME": str(root / "config")}
        t = Terminal(root, env, ("--fresh",))
        try:
            t.expect(b"TSPLIT_READY")
            t.read(0.5)
            t.buffer.clear()
            # The shell emits a Kitty APC into the pane, not into the outer PTY.
            t.send(b"printf '\\033_Ga=T,f=32,i=7,p=3,s=1,v=1,c=1,r=1,q=2;/wAA/w==\\033\\\\'\r")
            t.expect(b"\x1b_Ga=p,")
            t.read(0.5)
            commands = re.findall(rb"\x1b_G([^;]*);([^\x1b]*)\x1b\\", t.buffer)
            upload = next((c for c, data in commands if c.startswith(b"a=t,") and data == b"/wAA/w=="), None)
            show = next((c for c, _ in commands if c.startswith(b"a=p,")), None)
            require(upload is not None and show is not None, "image upload or placement missing")
            image_id = re.search(rb"(?:^|,)i=(\d+)", upload).group(1)
            require(b",i=" + image_id + b"," in show, "placement references wrong image")
            t.buffer.clear()
            require(b"\x1b_G" not in t.read(1), "idle image rendered again")
            t.send(b"printf '\\033_Ga=d,d=I,i=7,q=2;\\033\\\\'\r")
            t.expect(b"\x1b_Ga=d,d=I,i=" + image_id + b",")

            t.buffer.clear()
            t.send(b"\x02v")
            wait_state(t, root / "state", lambda d: len(leafs(d["tree"])) == 2)
            t.read(0.5)
            t.buffer.clear()
            t.send(b"printf '\\033_Ga=T,f=32,i=7,p=3,s=1,v=1,c=80,r=1,q=2;/wAA/w==\\033\\\\'\r")
            t.expect(b"\x1b_Ga=p,")
            t.read(0.5)
            shows = re.findall(rb"\x1b7\x1b\[(\d+);(\d+)H\x1b_G(a=p,[^;]*);", t.buffer)
            require(shows, "split pane image placement missing")
            _, col, show = shows[-1]
            cols = re.search(rb"(?:^|,)c=(\d+)", show)
            require(int(col) == 52 and cols is not None and int(cols.group(1)) == 49,
                    "image was not clipped to the right split pane")
            split_id = re.search(rb"(?:^|,)i=(\d+)", show).group(1)
            t.quit()
            require(b"\x1b_Ga=d,d=I,i=" + split_id + b"," in t.buffer,
                    "image not cleared on quit")
            print("Kitty image upload, placement, idle, deletion and split bounds passed", flush=True)
        finally:
            t.cleanup()


graphics_tests()
if "--graphics-only" in sys.argv[2:]:
    sys.exit(0)

with tempfile.TemporaryDirectory(prefix="tsplit-e2e-") as d:
    root=pathlib.Path(d)
    work=root/"work"
    sub=work/"sub"
    sub.mkdir(parents=True)
    env={**os.environ,"TERM":"xterm-256color","SHELL":"/bin/sh","PS1":"TSPLIT_READY> ","XDG_STATE_HOME":str(root/"state"),"XDG_CONFIG_HOME":str(root/"config")}
    t=Terminal(work,env)
    try:
        t.expect(b"TSPLIT_READY")
        t.read(3)
        before=ticks(t.pid)
        start=time.monotonic()
        output=t.read(5)
        elapsed=time.monotonic()-start
        cpu=(ticks(t.pid)-before)/os.sysconf("SC_CLK_TCK")
        print(f"idle single pane: {cpu/elapsed*100:.2f}% of one core; {len(output)} output bytes",flush=True)
        require(len(output)==0,"unexpected idle terminal output")
        require(cpu/elapsed<0.10,"idle CPU exceeds 10% of one core")
        t.send(b"\x02v")
        wait_state(t,root/"state",lambda d:len(leafs(d["tree"]))==2)
        t.send(b"cd sub\r")
        wait_state(t,root/"state",lambda d:any(pathlib.Path(x["cwd"])==sub for x in leafs(d["tree"])))
        pidfile=work/"child.pid"
        t.send(b"sleep 300 & echo $! > ../child.pid\r")
        end=time.monotonic()+10
        while not pidfile.exists() and time.monotonic()<end:
            t.read()
        child=int(pidfile.read_text())
        require(live(child),"background process not started")
        t.quit()
        end=time.monotonic()+5
        while live(child) and time.monotonic()<end:
            time.sleep(.05)
        require(not live(child),"owned background process survived quit")
    finally:
        t.cleanup()
    t=Terminal(work,env)
    try:
        t.expect(b"TSPLIT_READY")
        t.read(3)
        t.quit()
    finally:
        t.cleanup()
    files=list((root/"state"/"tsplit"/"layouts").glob("*.json"))
    require(len(files)==1,"same directory should have one snapshot")
    saved=json.loads(files[0].read_text())
    require(len(leafs(saved["tree"]))==2,"layout not restored")
    require(any(pathlib.Path(x["cwd"])==sub for x in leafs(saved["tree"])),"pane cwd not restored")
    t=Terminal(work,env,("--fresh",))
    try:
        t.expect(b"TSPLIT_READY")
        t.quit()
    finally:
        t.cleanup()
    require(len(leafs(json.loads(files[0].read_text())["tree"]))==1,"--fresh did not reset layout")
    print("layout restoration, idle rendering, legacy prefix shortcuts and child cleanup passed",flush=True)
