#!/usr/bin/env bash
# Private Linux GUI test. Requires Herdr 0.9.1, Python 3.11+ with GTK 4 GI,
# Xvfb, xauth and xdotool. WB_TEST_IDLE=1 tests the 60s timer.
# WB_TEST_TUI=1 keeps Herdr’s own interface open on a private pseudo-terminal.
#   native/tests/herdr-control.sh native/target/debug/workbench-preview
set -euo pipefail
umask 077
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH" >&2
    exit 2
fi
viewer=$(realpath -- "$1")
herdr_bin=$(realpath -- "$(command -v herdr)")
export PATH=/usr/bin:/bin
root=$(mktemp -d /tmp/workbench-control-XXXXXXXXXX)
trap 'cd / && find "$root" -depth -delete' EXIT
cd "$root"
mkdir -p .config/herdr run bin
ln -s "$herdr_bin" bin/herdr
printf '[update]\nversion_check = false\nmanifest_check = false\n' > .config/herdr/config.toml

# This is the entire pane process. It never executes input or saves the bytes.
cat > catcher <<'CATCHER'
#!/usr/bin/python3 -I
import os, signal, termios, tty
from pathlib import Path

tty.setraw(0)
expected = "alpha\rbeta\rgamma\rdelta\rışıkşeok\rz".encode()
seen = 0
def resized(*_):
    if Path("watch").exists():
        # Herdr may change only the pixel fields when its TUI is attached.
        # In headless mode even a signal without a grid change is unexpected.
        if Path("watch").read_text() != str(termios.tcgetwinsize(0)):
            Path("resized").touch()
signal.signal(signal.SIGWINCH, resized)
Path("ready").write_text(str(os.getpid()))
print("Private keyboard fixture", flush=True)
while chunk := os.read(0, 4096):
    if chunk != expected[seen:seen+len(chunk)]:
        Path("unexpected").touch()
    seen += len(chunk)
    Path("count").write_text(str(seen))
CATCHER
chmod 700 catcher
# Neither the server nor the test driver can inherit a real session or display.
env -i HOME="$root" XDG_CONFIG_HOME="$root/.config" XDG_RUNTIME_DIR="$root/run" \
    PATH="$root/bin:/usr/bin:/bin" SHELL="$root/catcher" TERM=xterm-256color LANG=C.UTF-8 \
    GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none GSETTINGS_BACKEND=memory \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null \
    xvfb-run -a -s '-screen 0 1720x1040x24' python3 -I - "$viewer" "${WB_TEST_IDLE:-0}" "${WB_TEST_TUI:-0}" <<'PY'
import fcntl, json, os, pty, signal, struct, subprocess as sp, sys, termios, threading, time
from pathlib import Path
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, Gdk, GLib

if not os.environ["DISPLAY"].startswith(":") or not Gtk.init_check():
    sys.exit("Private X display unavailable")
clipboard = Gdk.Display.get_default().get_clipboard()
test_idle = sys.argv[2] == "1"
test_tui = sys.argv[3] == "1"

root = Path.cwd()
session = "wb-" + root.name.rsplit("-", 1)[1]
socket = root / ".config/herdr/sessions" / session / "herdr.sock"
herdr = ["herdr", "--session", session]
silent = dict(stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
app = owner = tui = None

def wait_for(check, phase):
    for _ in range(100):
        if value := check():
            return value
        time.sleep(.05)
    sys.exit("Herdr control check failed during " + phase)

def cli(*args):
    return json.loads(sp.check_output([*herdr, *args], timeout=4))["result"]

def xdo(*args):
    return sp.check_output(["xdotool", *args], text=True, timeout=5).strip()

def key(name):
    if app.poll() is not None or xdo("getwindowfocus") != win:
        sys.exit("Refusing input outside the private viewer")
    xdo("key", name)
    time.sleep(.12)

def pump(ms):
    loop = GLib.MainLoop()
    GLib.timeout_add(ms, loop.quit)
    loop.run()

def start_paste(text):
    clipboard.set(text)
    pump(80)
    key("ctrl+shift+v")
    # The private clipboard owner answers only when we pump its event loop.

def expect(count, stage):
    def seen():
        path = Path("count")
        return int(path.read_text() or "0") if path.exists() else 0
    if count:
        wait_for(lambda: seen() >= count or Path("unexpected").exists(), stage)
    time.sleep(.2)
    if Path("unexpected").exists() or seen() != count:
        sys.exit("Unexpected terminal input during " + stage)

def take_and_type(word, count):
    key("ctrl+shift+t")
    time.sleep(.6)
    for letter in word:
        key(letter)
    key("Return")
    expect(count, "delivery of " + word)

def drain(master):
    try:
        while os.read(master, 65536):
            pass
    except OSError:  # slave closed
        pass

def dimensions(pid):
    fd = os.open(f"/proc/{pid}/fd/0", os.O_RDONLY | os.O_NOCTTY | os.O_NONBLOCK)
    try:
        return struct.unpack("4H", fcntl.ioctl(fd, termios.TIOCGWINSZ, bytes(8)))
    finally:
        os.close(fd)

def abort(*_):
    sys.exit("Timed out waiting for the private test session")

signal.signal(signal.SIGALRM, abort)
signal.alarm(120 if test_idle else 45)
server = sp.Popen([*herdr, "server"], **silent)
try:
    wait_for(socket.is_socket, "private server startup")
    if cli("pane", "list")["panes"]:
        sys.exit("Expected an empty private server")
    old = cli("workspace", "create", "--cwd", str(root), "--label", "Fixture", "--no-focus")["root_pane"]
    pane, terminal = old["pane_id"], old["terminal_id"]
    wait_for(Path("ready").exists, "byte catcher startup")
    time.sleep(.5)
    pid = int(Path("ready").read_text())
    if test_tui:
        master, slave = pty.openpty()
        termios.tcsetwinsize(slave, (45, 156))
        tui = sp.Popen(herdr, stdin=slave, stdout=slave, stderr=slave)
        os.close(slave)
        threading.Thread(target=drain, args=(master,), daemon=True).start()
        wait_for(lambda: all(dimensions(pid)[2:]), "TUI pixel geometry")
        time.sleep(.5)
    initial = dimensions(pid)
    rows, cols = initial[:2]
    Path("watch").write_text(str((rows, cols)) if test_tui else "")
    app = sp.Popen([sys.argv[1], "--observe", "--session", session, "--pane", pane], **silent)
    win = xdo("search", "--sync", "--onlyvisible", "--all", "--pid", str(app.pid),
              "--name", "^Workbench · Live observer$")
    if not win.isdecimal():
        sys.exit("Expected one private viewer")
    xdo("windowfocus", "--sync", win)
    time.sleep(1)
    key("x")
    expect(0, "observation")

    # A second controller must leave the first controller in possession.
    owner = sp.Popen([*herdr, "terminal", "session", "control", terminal,
                      "--cols", str(cols), "--rows", str(rows)], stdin=sp.PIPE, stdout=sp.PIPE)
    if json.loads(owner.stdout.readline())["type"] != "terminal.frame":
        sys.exit("Fixture failed to acquire the private terminal")
    key("ctrl+shift+t")
    time.sleep(.8)
    key("x")
    expect(0, "busy refusal")
    if owner.poll() is not None:
        sys.exit("Existing controller was displaced")
    owner.stdin.close()
    owner.wait(timeout=4)
    time.sleep(.4)
    key("x")
    expect(0, "owner detach")

    take_and_type("alpha", 6)
    key("shift+Escape")
    key("x")
    expect(6, "release")
    take_and_type("beta", 11)
    sink = Gtk.Window(title="Fixture focus")
    sink.present()
    pump(200)
    other = xdo("search", "--sync", "--onlyvisible", "--all", "--pid", str(os.getpid()),
                "--name", "^Fixture focus$")
    xdo("windowfocus", "--sync", other)
    pump(300)
    xdo("windowfocus", "--sync", win)
    sink.close()
    pump(200)
    key("x")
    expect(11, "focus loss")
    take_and_type("gamma", 17)
    key("ctrl+m")
    time.sleep(.3)
    key("ctrl+m")
    time.sleep(.3)
    key("x")
    expect(17, "map switch")
    take_and_type("delta", 23)

    for text, stage in [("a\nb", "multiline"), ("\x1b[3~", "escape"), ("ş" * 513, "oversize")]:
        start_paste(text)
        pump(400)
        expect(23, stage + " rejection")

    start_paste("ışık")
    key("Return")
    key("ctrl+shift+v")
    expect(23, "Enter blocked while paste pending")
    pump(400)
    expect(30, "single Turkish paste without submission")
    key("ctrl+shift+u")
    for digit in "015f":
        key(digit)
    key("space")
    expect(32, "GTK Unicode composition")

    start_paste("stale")
    key("shift+Escape")
    key("ctrl+shift+t")
    time.sleep(.6)
    key("e")
    expect(33, "typing under a fresh grant")
    pump(400)
    expect(33, "stale paste rejection")

    # Interrupt discovery without stopping the terminal or its active stream.
    paused = socket.rename(root / "paused.sock")
    try:
        time.sleep(1.2)
        key("x")
        expect(33, "disconnect")
    finally:
        paused.rename(socket)
    time.sleep(2.6)
    key("x")
    expect(33, "read-only reconnect")
    take_and_type("ok", 36)
    if test_idle:
        time.sleep(61)
        key("x")
        expect(36, "idle release")
        key("ctrl+shift+t")
        time.sleep(.6)
    key("z")
    expect(37, "active before close")
    key("ctrl+q")
    if app.wait(timeout=5) != 0:
        sys.exit("Viewer exited unsuccessfully")
    expect(37, "close")
    live = cli("pane", "list")["panes"]
    if len(live) != 1 or live[0]["pane_id"] != pane or live[0]["terminal_id"] != terminal:
        sys.exit("Original terminal did not survive")
    if cli("pane", "process-info", "--pane", pane)["process_info"]["shell_pid"] != pid:
        sys.exit("Pane process changed")
    if test_tui and tui.poll() is not None:
        sys.exit("Original Herdr interface exited")
    wait_for(lambda: dimensions(pid) == initial, "restoring PTY dimensions")
    if Path("resized").exists():
        sys.exit("Unexpected PTY resize")
    print("PASS: observe, busy refusal, typing, release, blur, map, paste guards, composition, "
          "disconnect, reconnect, " + ("idle, " if test_idle else "") + "close and unchanged grid"
          + (" with Herdr TUI attached" if test_tui else ""))
finally:
    signal.alarm(0)
    for process in (app, owner, tui):
        if process and process.poll() is None:
            process.kill()
            process.wait()
    if tui:
        os.close(master)
    if socket.is_socket():
        try:
            sp.run([*herdr, "server", "stop"], timeout=3, **silent)
        except sp.TimeoutExpired:
            pass
    if server.poll() is None:
        server.terminate()
        server.wait(timeout=3)
PY
