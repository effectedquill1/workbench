#!/usr/bin/env bash
# Linux smoke test. Requires Xvfb, xauth, xdotool, bwrap and Python 3 with GTK 4 GI.
# From the repository root: native/tests/shell-lab.sh native/target/debug/workbench-preview
# Set WB_TEST_SCALE=2 to exercise GTK scaling on a larger virtual screen.
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH" >&2
    exit 2
fi
scale=${WB_TEST_SCALE:-1}
[[ $scale == 1 || $scale == 2 ]] || { echo "WB_TEST_SCALE must be 1 or 2" >&2; exit 2; }
viewer=$(realpath -- "$1")
root=$(mktemp -d /tmp/workbench-lab-XXXXXXXXXX)
trap 'cd / && find "$root" -depth -delete' EXIT
cd "$root"
# The driver cannot inherit a display, session bus, credentials or clipboard.
env -i HOME="$root" XDG_RUNTIME_DIR="$root" PATH="$PATH" LANG=C.UTF-8 \
    GDK_BACKEND=x11 GDK_SCALE="$scale" GSK_RENDERER=cairo GTK_A11Y=none GSETTINGS_BACKEND=memory \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null \
    xvfb-run -a -s "-screen 0 $((1920 * scale))x$((1080 * scale))x24" timeout 45 python3 - "$viewer" <<'PY'
import os, subprocess as sp, sys, time
from pathlib import Path
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, Gdk, GLib

if not os.environ["DISPLAY"].startswith(":") or not Gtk.init_check():
    sys.exit("Private X display unavailable")
clipboard = Gdk.Display.get_default().get_clipboard()
app = sp.Popen([sys.argv[1], "--shell-lab"], stdin=sp.DEVNULL,
               stdout=sp.DEVNULL, stderr=sp.DEVNULL)

def wait_for(check, phase, seconds=5):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline and app.poll() is None:
        if value := check():
            return value
        time.sleep(.05)
    sys.exit("Shell lab check failed during " + phase)

def xdo(*args):
    try:
        result = sp.run(["xdotool", *args], timeout=4, text=True, capture_output=True)
    except sp.TimeoutExpired:
        sys.exit("Test window did not respond")
    if result.returncode and args[0] != "search":
        sys.exit("Test window operation failed")
    return result.stdout.strip()

def input_to_lab(*args):
    if app.poll() is not None or xdo("getwindowfocus") != win:
        sys.exit("Refusing input outside the test window")
    xdo(*args)

def type_text(text):
    input_to_lab("type", "--delay", "8", "--", text)

def key(name):
    input_to_lab("key", name)
    time.sleep(.12)

def pump(ms):
    loop = GLib.MainLoop()
    GLib.timeout_add(ms, loop.quit)
    loop.run()

def paste(text):
    clipboard.set(text)
    key("ctrl+shift+v")
    pump(400)
    key("Return")

def resize(width, height):
    scale = int(os.environ["GDK_SCALE"])
    xdo("windowsize", win, str(width * scale), str(height * scale))

def descendants(pid):
    for entry in Path("/proc", str(pid), "task").glob("*/children"):
        try:
            for child in entry.read_text().split():
                yield from descendants(child)
                yield Path("/proc", child)
        except ProcessLookupError:
            continue

def sandbox_shell():
    try:
        for proc in descendants(app.pid):
            if (proc / "comm").read_text().strip() == "bwrap":
                for child in descendants(proc.name):
                    if (child / "comm").read_text().strip() == "bash":
                        return child
    except (FileNotFoundError, ProcessLookupError):
        pass

def confirm(command, marker, phase):
    # Bash's umask provides an acknowledgment without recording terminal contents.
    type_text(command + " && umask " + marker)
    key("Return")
    wait_for(lambda: ("Umask:\t0" + marker) in (shell / "status").read_text(), phase)

try:
    win = wait_for(lambda: xdo("search", "--onlyvisible", "--all", "--pid", str(app.pid),
                               "--name", "^Workbench · Shell lab$"), "startup")
    if not win.isdecimal():
        sys.exit("Expected a single test window")
    xdo("windowfocus", "--sync", win)
    resize(1500, 900)
    shell = wait_for(sandbox_shell, "sandbox startup")
    time.sleep(.4)
    # A leaked or replayed prefix would corrupt the first command after each grant.
    type_text("DROPPED")
    key("ctrl+shift+t")
    confirm("printf -v wb WB_TYPED && [[ $wb == WB_TYPED ]]", "031", "typing")
    key("shift+Escape")
    type_text("DROPPED")
    key("ctrl+shift+t")
    confirm('printf -v before %s "$COLUMNS"', "032", "release and re-take")
    resize(1060, 720)
    time.sleep(.4)
    confirm("[[ $COLUMNS != $before ]]", "033", "PTY resize")

    paste("printf -v wb ışık")
    confirm(r"[[ $wb == $'\u0131\u015f\u0131k' ]] && allowed=$wb", "034", "Turkish paste")
    paste("wb=bad\nwb=bad")
    confirm('[[ $wb == "$allowed" ]]', "035", "multiline rejection")

    # Delay the clipboard response until a different grant is active.
    clipboard.set("wb=stale")
    key("ctrl+shift+v")
    key("shift+Escape")
    key("ctrl+shift+t")
    pump(400)
    key("Return")
    confirm('[[ $wb == "$allowed" ]]', "036", "stale paste rejection")

    other = Gtk.Window(title="Focus check")
    other.present()
    pump(200)
    sink = xdo("search", "--all", "--onlyvisible", "--pid", str(os.getpid()),
               "--name", "^Focus check$")
    if not sink.isdecimal():
        sys.exit("Expected one focus target")
    xdo("windowfocus", "--sync", sink)
    pump(200)
    xdo("windowfocus", "--sync", win)
    other.close()
    pump(200)
    type_text("DROPPED")
    key("ctrl+shift+t")
    confirm('[[ $wb == "$allowed" ]]', "037", "focus release")

    type_text("printf -v composed ")
    key("ctrl+shift+u")
    type_text("015f")
    key("space")
    key("Return")
    confirm(r"[[ $composed == $'\u015f' ]]", "040", "GTK Unicode composition")

    type_text("exit")
    key("Return")
    wait_for(lambda: not shell.exists(), "shell exit")
    time.sleep(.3)
    key("ctrl+shift+r")
    shell = wait_for(sandbox_shell, "reconnect")
    time.sleep(.4)
    type_text("DROPPED")
    key("ctrl+shift+t")
    confirm("[[ -z $wb ]]", "041", "fresh shell and grant")
    key("ctrl+q")
    if app.wait(timeout=5) != 0:
        sys.exit("Shell lab exited unsuccessfully")
    for _ in range(40):
        if not shell.exists():
            break
        time.sleep(.05)
    else:
        sys.exit("A disposable Bash survived closing the lab")
    print("PASS: typing, blur, release, resize, paste guards, composition, reconnect and close")
finally:
    if app.poll() is None:
        app.kill()
        app.wait()
PY
