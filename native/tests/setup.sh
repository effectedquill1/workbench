#!/usr/bin/env bash
# Offline GTK first-run test. Requires Bubblewrap, Python 3, Xvfb, xauth and xdotool.
# Usage: native/tests/setup.sh PATH_TO_WORKBENCH_PREVIEW
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH_PREVIEW" >&2
    exit 2
fi
viewer=$(realpath -- "$1")
root=$(mktemp -d /tmp/workbench-setup-XXXXXXXXXX)
trap 'find "$root" -depth -delete' EXIT

# No real user manager, network or vault. Only this namespace sees the mocks.
cat >"$root/mock" <<'FAKE'
#!/usr/bin/python3 -I
import json, os, sys
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

os.chdir("/tmp/test")
args = sys.argv[1:]
try:
    if Path(sys.argv[0]).name == "systemctl":
        assert args[:3] == ["--user", "--no-pager", "--no-ask-password"]
        assert args[-1] == "workbench-sync.timer"
        enabled = Path("enabled")
        confirmed = Path("confirmed")
        if args[3:-1] == ["show", "--property=LoadState,ActiveState,UnitFileState"]:
            print("LoadState=loaded")
            print("ActiveState=active\nUnitFileState=enabled" if enabled.exists() else
                  "ActiveState=inactive\nUnitFileState=disabled")
            Path("timer-read").touch()
            if confirmed.exists() and enabled.exists() == (confirmed.read_text() == "enable"):
                Path("verified").touch()
        else:
            change = "disable" if enabled.exists() else "enable"
            assert confirmed.read_text() == change and args[3:-1] == [change, "--now"]
            if change == "enable":
                enabled.touch(exist_ok=False)
            else:
                enabled.unlink()
        sys.exit()
    secret = Path("secret").read_text()
    assert args[0] == "--disable" and secret not in " ".join(args)
    assert not {"-X", "--request", "-d", "-T", "--upload-file", "--config", "-L", "-k"}.intersection(args)
    assert not any(a.startswith(("--data", "--location", "--insecure")) for a in args)
    assert args[args.index("--header") + 1] == "@-"
    assert sys.stdin.read() == "X-Redmine-API-Key: " + secret + "\n"
    url = urlsplit(args[args.index("--url") + 1])
    assert (url.scheme, url.netloc) == ("https", "redmine.example.invalid")
    project = dict(id=7, name="Demo")
    if url.path == "/users/current.json":
        assert not list(Path(".config/workbench").glob("*.key"))
        result = dict(user=dict(id=5, login="demo"))
    elif url.path == "/projects.json":
        result = dict(projects=[dict(id=3, name="Archive"), project], total_count=2, offset=0, limit=100)
    else:
        assert url.path == "/issues.json" and parse_qs(url.query)["project_id"] == ["7"]
        issue = dict(id=42, subject="Example", project=project, status=dict(name="Open"),
                     updated_on="2026-12-01T00:00:00Z")
        result = dict(issues=[issue], total_count=1, offset=0, limit=100)
    with open("requests", "a") as log:
        log.write(url.path + "\n")
    if Path("reject").exists():
        print("{}\n401", end="")
    else:
        print(json.dumps(result) + "\n200", end="")
except Exception:
    Path("unexpected-request").touch()
    sys.exit(1)
FAKE
chmod 700 "$root/mock"

env -i PATH="$PATH" timeout 60 bwrap --unshare-all --die-with-parent --cap-drop ALL \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --ro-bind /etc/fonts /etc/fonts --ro-bind "$root/mock" /usr/bin/curl --ro-bind "$root/mock" /usr/bin/systemctl \
    --ro-bind "$viewer" /workbench-preview --dev /dev --proc /proc --tmpfs /tmp --dir /tmp/test --chdir /tmp/test \
    --setenv HOME /tmp/test --setenv LANG C.UTF-8 --setenv GDK_BACKEND x11 --setenv GSK_RENDERER cairo \
    --setenv G_DEBUG fatal-criticals --setenv GTK_A11Y none --setenv GSETTINGS_BACKEND memory --setenv DBUS_SESSION_BUS_ADDRESS unix:path=/dev/null \
    --dir /tmp/test/run --setenv XDG_RUNTIME_DIR /tmp/test/run \
    xvfb-run -a -s '-screen 0 1720x1040x24' python3 -I - <<'PY'
import json, os, stat, subprocess as sp, time
from contextlib import contextmanager
from pathlib import Path

os.umask(0o077)
vault = Path.cwd() / "vault"
vault.mkdir()
secret = "fixtureOnlyValue"
Path("secret").write_text(secret)
server = "https://redmine.example.invalid"
config = Path(".config/workbench/redmine.json")
state = Path(".local/state/workbench")
sync = Path(".local/bin/workbench-sync")
sync.parent.mkdir(parents=True)
sync.write_text("#!/bin/sh\ntouch /tmp/test/unexpected-request\nexit 1\n")
sync.chmod(0o700)
Path("requests").touch()

def requests():
    assert not Path("unexpected-request").exists(), "Unexpected request or unconfirmed timer change"
    return Path("requests").read_text().splitlines()

def wait_for(ready, step):
    for _ in range(100):
        assert app.poll() is None, "Workbench exited during " + step
        requests()
        if ready():
            time.sleep(.35)
            return
        time.sleep(.05)
    raise AssertionError("Timed out during " + step)

def xdo(*args):
    return sp.check_output(["xdotool", *args], timeout=5, text=True).strip()

def focus(title):
    win = xdo("search", "--sync", "--onlyvisible", "--all", "--pid", str(app.pid),
              "--name", "^Workbench · " + title + "$")
    assert win.isdecimal(), "Expected a single " + title
    xdo("windowfocus", "--sync", win)
    time.sleep(.5)
    return win

def send(*args):
    assert app.poll() is None and xdo("getwindowfocus") == win, "Lost private window focus"
    xdo(*args)
    time.sleep(.25)

def key(*keys):
    send("key", "--delay", "100", *keys)

def uncommitted():
    assert not config.exists() and not any(vault.iterdir()) and not list(state.glob("*.json"))
    assert not Path("enabled").exists()

@contextmanager
def viewer():
    global app, win
    app = sp.Popen(["/workbench-preview", "--observe"],
                   stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        win = focus("Live observer")
        key("ctrl+comma")
        win = focus("Redmine")
        yield
    finally:
        if app.poll() is None:
            app.kill()
        app.wait()

def connect():
    assert requests() == []
    uncommitted()
    send("type", "--", server)
    key("Tab")
    send("type", "--", str(vault))
    key("Tab", "Tab")
    send("type", "--", secret)
    key("ctrl+Return")

def change_timer(action):
    # Opening the review and cancelling must leave the previous state intact.
    enabled = Path("enabled")
    assert enabled.exists() == (action == "disable")
    Path("verified").unlink(missing_ok=True)
    key("Tab", "space")
    key("Escape")
    key("Tab", "space")
    key("Tab")
    assert enabled.exists() == (action == "disable") and requests() == expected
    Path("confirmed").write_text(action)
    key("space")
    wait_for(Path("verified").exists, "timer " + action + " and readback")
    Path("confirmed").unlink()
    assert enabled.exists() == (action == "enable") and requests() == expected

# A rejected credential must not be saved or used to fetch projects.
Path("reject").touch()
with viewer():
    connect()
    wait_for(lambda: requests() == ["/users/current.json"], "login rejection")
    assert requests() == ["/users/current.json"] and not list(config.parent.glob("*.key"))
    uncommitted()
Path("reject").unlink()
Path("requests").write_text("")

with viewer():
    connect()
    expected = ["/users/current.json", "/projects.json"]
    wait_for(lambda: list(config.parent.glob("*.key")), "connection and key storage")
    assert requests() == expected
    credential, = config.parent.glob("*.key")
    assert credential.read_text() == secret and stat.S_IMODE(credential.stat().st_mode) == 0o600
    uncommitted()

    # The only matching project is second in the unfiltered list.
    send("type", "--", "demo")
    key("Tab", "space")
    # Replacing the file cannot silently switch the account used for a preview.
    credential.write_text("changed-fixture")
    key("ctrl+Return")
    time.sleep(.3)
    assert requests() == expected
    uncommitted()
    credential.write_text(secret)
    for attempt in range(3):
        expected += ["/projects.json", "/issues.json"]
        key("ctrl+Return")
        wait_for(lambda: requests() == expected, "preview")
        uncommitted()
        if attempt == 0:
            key("Escape")
            uncommitted()
        elif attempt == 1:
            # A change after review also invalidates the pending publication.
            credential.write_text("different-fixture")
            key("Tab", "space")
            time.sleep(.35)
            uncommitted()
            credential.write_text(secret)
    key("Tab")
    uncommitted()
    key("space")
    wait_for(lambda: config.exists() and Path("timer-read").exists(), "apply and timer inspection")
    assert requests() == expected
    assert json.loads(config.read_text()) == dict(url=server, key_file=str(credential.resolve()),
                                                 vault=str(vault), projects=[7])
    summary = vault / "Generated/Redmine/7/42.md"
    assert "**Status:** Open" in summary.read_text()
    assert (vault / "Generated/Redmine/Index.md").is_file()
    assert not (vault / "Generated/Redmine/3").exists()
    cache, = state.glob("*.json")
    for path in [config, cache, *vault.rglob("*.md")]:
        assert secret not in path.read_text()

    change_timer("enable")

# Stopping a running timer remains possible even if the credential is gone.
credential.unlink()
Path("timer-read").unlink()
with viewer():
    key("ctrl+b")
    wait_for(Path("timer-read").exists, "saved timer inspection")
    change_timer("disable")
print("Setup rejection, connection, project search, review, import and explicit timer enable and disable passed")
PY
