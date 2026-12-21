#!/usr/bin/env bash
# Offline GTK test. Requires Bubblewrap, Python 3, Xvfb, xauth and xdotool.
# Usage: native/tests/saved-refresh.sh PATH_TO_WORKBENCH_PREVIEW PATH_TO_WORKBENCH_SYNC
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
if [[ $# != 2 || ! -x $1 || ! -f $1 || ! -x $2 || ! -f $2 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH_PREVIEW PATH_TO_WORKBENCH_SYNC" >&2
    exit 2
fi
viewer=$(realpath -- "$1")
sync_bin=$(realpath -- "$2")
root=$(mktemp -d /tmp/workbench-refresh-XXXXXXXXXX)
trap 'find "$root" -depth -delete' EXIT

# Both absolute tools are replaced only inside the private mount namespace.
cat >"$root/mock" <<'FAKE'
#!/usr/bin/python3 -I
import json, os, sys
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

os.chdir("/tmp/test")
args = sys.argv[1:]
try:
    if Path(sys.argv[0]).name == "systemctl":
        assert args == ["--user", "--no-pager", "--no-ask-password", "show",
                        "--property=LoadState,ActiveState", "workbench-sync.timer"]
        Path("timer-read").touch()
        print("LoadState=loaded\nActiveState=inactive")
        sys.exit()
    key = Path("key").read_text()
    assert args[0] == "--disable" and key.strip() not in " ".join(args)
    assert not {"-X", "--request", "-d", "-T", "--upload-file", "--config", "-L", "-k"}.intersection(args)
    assert not any(a.startswith(("--data", "--location", "--insecure")) for a in args)
    assert args[args.index("--header") + 1] == "@-" and sys.stdin.read() == "X-Redmine-API-Key: " + key
    url = urlsplit(args[args.index("--url") + 1])
    assert (url.scheme, url.netloc) == ("https", "redmine.example.invalid")
    project = dict(id=7, name="Demo")
    if url.path == "/projects.json":
        data = {"projects": [project]}
    else:
        assert url.path == "/issues.json" and parse_qs(url.query)["project_id"] == ["7"]
        data = {"issues": [dict(id=42, subject="Example", project=project,
                               status=dict(name=Path("status").read_text()), updated_on="2026-12-01T00:00:00Z")]}
    with open("requests", "a") as log:
        log.write(url.path + "\n")
    print(json.dumps(dict(total_count=1, limit=100, offset=0, **data)) + "\n200", end="")
except Exception:
    Path("unexpected-request").touch()
    sys.exit(1)
FAKE
chmod 700 "$root/mock"

env -i PATH="$PATH" timeout 50 bwrap --unshare-all --die-with-parent --cap-drop ALL \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --ro-bind /etc/fonts /etc/fonts --ro-bind "$root/mock" /usr/bin/curl --ro-bind "$root/mock" /usr/bin/systemctl \
    --ro-bind "$viewer" /workbench-preview --ro-bind "$sync_bin" /workbench-sync \
    --dev /dev --proc /proc --tmpfs /tmp --dir /tmp/test --chdir /tmp/test \
    --setenv HOME /tmp/test --setenv LANG C.UTF-8 --setenv GDK_BACKEND x11 --setenv GSK_RENDERER cairo \
    --setenv GTK_A11Y none --setenv GSETTINGS_BACKEND memory --setenv DBUS_SESSION_BUS_ADDRESS unix:path=/dev/null \
    --dir /tmp/test/run --setenv XDG_RUNTIME_DIR /tmp/test/run \
    xvfb-run -a -s '-screen 0 1720x1040x24' python3 -I - <<'PY'
import json, os, subprocess as sp, time
from pathlib import Path

os.umask(0o077)
vault = Path.cwd() / "vault"
summary = vault / "Generated/Redmine/7/42.md"
personal = vault / "Notes/Redmine/42.md"
config = Path(".config/workbench/redmine.json")
state = Path(".local/state/workbench")
personal.parent.mkdir(parents=True)
personal.write_text("Private notes\n")
config.parent.mkdir(parents=True)
Path("key").write_text("fixture-only-credential\n")
config.write_text(json.dumps(dict(url="https://redmine.example.invalid", projects=[7],
                                  key_file=str(Path.cwd() / "key"), vault=str(vault))))

def fingerprint(p):
    return p.stat().st_ino, p.stat().st_mtime_ns, p.read_bytes()

def files():
    return {p: fingerprint(p) for root in (vault, state, config.parent) for p in root.rglob("*") if p.is_file()}

def requests():
    assert not Path("unexpected-request").exists(), "Unexpected curl or systemctl invocation"
    return Path("requests").read_text().splitlines()

def xdo(*args):
    return sp.check_output(["xdotool", *args], timeout=5, text=True).strip()

def focus(title):
    win = xdo("search", "--sync", "--onlyvisible", "--all", "--pid", str(app.pid),
              "--name", "^Workbench · " + title + "$")
    assert win.isdecimal(), "Expected a single " + title
    xdo("windowfocus", "--sync", win)
    time.sleep(.5)
    return win

def key(name):
    assert app.poll() is None and xdo("getwindowfocus") == win, "Lost private window focus"
    xdo("key", name)
    time.sleep(.25)

def wait_for(ready, step):
    for _ in range(100):
        assert app.poll() is None, "Observer exited during " + step
        if ready():
            return
        time.sleep(.05)
    raise AssertionError("Timed out during " + step)

def preview():
    expected = requests() + ["/projects.json", "/issues.json"]
    key("ctrl+r")
    wait_for(lambda: requests() == expected, "preview")
    time.sleep(.45)
    assert requests() == expected, "Expected exactly one preview using the saved project"
    assert files() == before, "Preview changed local files"
    return expected

protected = fingerprint(personal), fingerprint(config)
Path("status").write_text("Open")
sp.run(["/workbench-sync", "apply"], check=True, stdout=sp.DEVNULL)
cache, = state.glob("*.json")
assert "**Status:** Open" in summary.read_text()
assert requests() == ["/projects.json", "/issues.json"]

for conflict in (False, True):
    Path("status").write_text("Open" if conflict else "Resolved")
    timer = Path("timer-read")
    timer.unlink(missing_ok=True)
    before, previous = files(), requests()
    app = sp.Popen(["/workbench-preview", "--observe", "--note", str(summary)],
                   stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        win = focus("Live observer")
        key("ctrl+shift+i")
        win = focus("Saved issues")
        wait_for(timer.exists, "timer check on open")
        timer.unlink()
        key("F5")
        wait_for(timer.exists, "timer check on F5")
        timer.unlink()
        assert requests() == previous and files() == before, "Browsing or F5 performed a sync"
        if not conflict:
            expected = preview()
            key("Escape")
            assert files() == before and requests() == expected, "Cancel changed the import"
        expected = preview()
        key("Tab")  # Move from Cancel to Apply.
        assert files() == before, "Changed the import before confirmation"
        if conflict:
            with summary.open("a") as out:
                out.write("Local change after preview\n")
            edited = files()
        key("space")
        if conflict:
            time.sleep(.65)
            assert files() == edited, "A stale plan overwrote local changes"
        else:
            wait_for(timer.exists, "local reload after apply")
            assert "**Status:** Resolved" in summary.read_text()
            assert "Example · Resolved" in (vault / "Generated/Redmine/Index.md").read_text()
            assert json.loads(cache.read_text())["issues"][0]["status"]["name"] == "Resolved"
        assert requests() == expected, "Apply fetched the project again"
        assert protected == (fingerprint(personal), fingerprint(config)), "Rewrote personal notes or settings"
    finally:
        if app.poll() is None:
            app.kill()
        app.wait()
print("Saved issues local reload, preview, cancellation, apply and conflict checks passed")
PY
