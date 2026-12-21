#!/usr/bin/env bash
# Linux GTK smoke test. Requires Python 3, Xvfb, xauth and xdotool.
# Run from the repository root: native/tests/note-edit.sh native/target/debug/workbench-preview
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH" >&2
    exit 2
fi
viewer=$(realpath -- "$1")
root=$(mktemp -d /tmp/workbench-notes-XXXXXXXXXX)
trap 'cd / && find "$root" -depth -delete' EXIT
cd "$root"
mkdir bin run
# No inherited desktop, session bus or clipboard. Keep GTK helpers available
# and force session discovery to fail without ever starting the real Herdr.
ln -s /usr/bin/false bin/herdr
env -i HOME="$root" XDG_RUNTIME_DIR="$root/run" PATH="$root/bin:$PATH" LANG=C.UTF-8 \
    GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none GSETTINGS_BACKEND=memory \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null \
    xvfb-run -a -s '-screen 0 1720x1040x24' python3 -I - "$viewer" <<'PY'
import signal, stat, subprocess as sp, sys, time
from contextlib import contextmanager
from pathlib import Path

def wait_for(test, step):
    for _ in range(100):
        if app.poll() is not None:
            sys.exit("Observer exited during " + step)
        if result := test():
            return result
        time.sleep(.05)
    sys.exit("Note editor check failed during " + step)

def xdo(*args):
    return sp.check_output(["xdotool", *args], timeout=5, text=True).strip()

def key(name, target=None):
    if app.poll() is not None or xdo("getwindowfocus") != (target or win):
        sys.exit("Refusing input outside the private test window")
    xdo("key", name)
    time.sleep(.15)

def append(text):
    key("ctrl+End")
    if app.poll() is not None or xdo("getwindowfocus") != win:
        sys.exit("Editor lost focus")
    xdo("type", "--delay", "10", "--", text)
    time.sleep(.15)

@contextmanager
def observer(path):
    global app, win
    app = sp.Popen([sys.argv[1], "--observe", "--note", str(path)],
                   stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        win = xdo("search", "--sync", "--onlyvisible", "--all", "--pid", str(app.pid),
                  "--name", "^Workbench · Live observer$")
        if not win.isdecimal():
            sys.exit("Expected a single observer")
        xdo("windowfocus", "--sync", win)
        time.sleep(.8)
        yield
        key("ctrl+q")
        if app.wait(timeout=5) != 0:
            sys.exit("Observer failed to close cleanly")
    finally:
        if app.poll() is None:
            app.kill()
            app.wait()

def dialog():
    ids = xdo("search", "--onlyvisible", "--all", "--pid", str(app.pid), "--name", ".*")
    children = [w for w in ids.splitlines() if w != win]
    return children[0] if len(children) == 1 else None

def answer_prompt(*keys):
    prompt = wait_for(dialog, "unsaved changes prompt")
    xdo("windowfocus", "--sync", prompt)
    for name in keys:
        key(name, prompt)
    wait_for(lambda: not dialog(), "dismissing prompt")
    xdo("windowfocus", "--sync", win)

def external_save(path, data):
    # Obsidian and other editors may replace the file in one rename.
    other = path.with_name(".external")
    other.write_bytes(data)
    other.replace(path)
    time.sleep(.7)

def timeout(*_):
    sys.exit("Note editor test timed out")

signal.signal(signal.SIGALRM, timeout)
signal.alarm(45)
vault = Path.cwd() / "vault"
vault.mkdir()
note = vault / "Plan.md"
original = "\ufeff# Çalışma\n\n[[İşler|Görevler]]\n\nToday".encode()
note.write_bytes(original)
note.chmod(0o640)
saved = original + b" done"
with observer(note):
    key("ctrl+e")
    append(" done")
    key("ctrl+q")
    answer_prompt("Escape")
    assert note.read_bytes() == original, "Cancel changed the note"
    key("ctrl+s")
    wait_for(lambda: note.read_bytes() == saved, "UTF-8 and BOM preservation")
    assert stat.S_IMODE(note.stat().st_mode) == 0o640, "Permissions changed"

    # A clean editor adopts the first replacement. The second must keep both versions.
    refreshed = saved + b" via Obsidian"
    external_save(note, refreshed)
    append(" draft")
    external = b"# Updated in Obsidian\n"
    external_save(note, external)
    key("ctrl+s")
    time.sleep(.4)
    assert note.read_bytes() == external, "Save overwrote an external change"
    key("ctrl+shift+s")
    copy = vault / "Plan (copy).md"
    wait_for(lambda: copy.exists() and copy.read_bytes() == refreshed + b" draft", "draft recovery")
    assert note.read_bytes() == external, "Copy replaced the original"

    # Discard a draft after another external save. Resume from the disk version.
    append(" discard me")
    latest = b"# New disk version"
    external_save(copy, latest)
    key("ctrl+e")
    answer_prompt("Tab", "Return")  # Move from Keep editing to Discard.
    time.sleep(.5)
    key("ctrl+e")
    append(" kept")
    key("ctrl+s")
    wait_for(lambda: copy.read_bytes() == latest + b" kept", "reload after discard")
    assert note.read_bytes() == external, "Editing a copy changed the original"

summary = vault / "Generated/Redmine/7/1842.md"
summary.parent.mkdir(parents=True)
summary.write_bytes(b"# Imported issue\n")
personal = vault / "Notes/Redmine/1842.md"
with observer(summary):
    key("ctrl+e")
    append("blocked")
    key("ctrl+s")
    time.sleep(.4)
    assert summary.read_bytes() == b"# Imported issue\n", "Generated summary was editable"
    key("ctrl+shift+n")
    time.sleep(.5)
    append("private draft")
    assert not personal.exists(), "Draft published before Save"
    key("ctrl+s")
    wait_for(personal.exists, "personal issue note")
    text = personal.read_text()
    assert "private draft" in text and "[[Generated/Redmine/7/1842|" in text, "Wrong personal note"
    assert summary.read_bytes() == b"# Imported issue\n", "Summary changed"

print("PASS: manual save, cancel close, UTF-8, mode, reload, conflict, copy, discard and personal issue note")
PY
