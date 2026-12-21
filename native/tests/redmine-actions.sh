#!/usr/bin/env bash
# Offline GTK test. Requires Bubblewrap, Python 3, Xvfb, xauth and xdotool.
# From the repo root: native/tests/redmine-actions.sh native/target/debug/workbench-preview
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH_PREVIEW" >&2
    exit 2
fi
viewer=$(realpath -- "$1")
root=$(mktemp -d /tmp/workbench-actions-XXXXXXXXXX)
trap 'find "$root" -depth -delete' EXIT

# Only the private mount namespace sees this replacement for /usr/bin/curl.
cat >"$root/curl" <<'FAKE'
#!/usr/bin/python3 -I
import json, os, sys
from pathlib import Path

os.chdir("/tmp/test")
args = sys.argv[1:]
header = "X-Redmine-API-Key: " + Path("key").read_text().strip()
data = sys.stdin.read()
base = "https://redmine.example.invalid"
case = Path("case").read_text()
try:
    assert args[0] == "--disable"
    assert not {"-L", "--location", "-k", "--insecure", "-X", "-d", "-T", "--upload-file"}.intersection(args)
    assert not any(a.startswith("--data") for a in args)
    assert all("fixtureKey" not in a and "fixtureComment" not in a for a in args)
    url = args[args.index("--url") + 1]
    if "--request" in args:
        assert Path("confirmed").exists() and case != "stale"
        assert Path("account-read").exists() and Path("issue-read").exists()
        if case in ("assign", "time"):
            assert Path("options-read").exists()
        method = "POST" if case == "time" else "PUT"
        assert url == base + ("/time_entries.json" if case == "time" else "/issues/42.json")
        assert args[args.index("--request") + 1] == method
        assert args[args.index("--config") + 1] == "-"
        headers, content, body = data.splitlines()
        assert headers == "header = " + json.dumps(header)
        assert content == 'header = "Content-Type: application/json"'
        assert body.startswith("data-binary = ")
        payload = json.loads(json.loads(body.removeprefix("data-binary = ")))
        assert payload == json.loads(Path("expected").read_text())
        with open("writes", "a") as log:
            log.write(method + "\n")
        if case == "timeout":
            sys.exit(28)  # The server may have accepted the request.
        print('{"time_entry":{"id":71}}\n201' if case == "time" else "\n204", end="")
    else:
        assert "--config" not in args and args[args.index("--header") + 1] == "@-" and data == header + "\n"
        if url == base + "/users/current.json":
            result = {"user": dict(id=5, login="demo", firstname="Demo", lastname="User")}
            Path("account-read").touch()
        elif case == "assign" and url == base + "/projects/7/memberships.json?limit=100&offset=0":
            member = dict(id=12, project=dict(id=7, name="Demo"), user=dict(id=77, name="A. Developer"))
            result = dict(memberships=[member], total_count=1, offset=0, limit=100)
            Path("options-read").touch()
        elif case == "time" and url == base + "/enumerations/time_entry_activities.json":
            result = dict(time_entry_activities=[dict(id=9, name="Development", active=True)])
            Path("options-read").touch()
        else:
            assert url == base + "/issues/42.json?include=allowed_statuses"
            issue = json.loads(Path("issue").read_text())
            if case in ("status", "assign") and Path("writes").exists():
                if case == "status":
                    issue["status"] = dict(id=2, name="In progress")
                else:
                    issue["assigned_to"] = dict(id=77, name="A. Developer")
                Path("verified").touch()
            if case == "stale" and Path("confirmed").exists():
                issue["updated_on"] = "2026-12-02T00:00:00Z"
                Path("change-read").touch()
            result = {"issue": issue}
            Path("issue-read").touch()
        print(json.dumps(result) + "\n200", end="")
except Exception:
    Path("unexpected-request").touch()
    sys.exit(1)
FAKE
chmod 700 "$root/curl"

# The display, filesystem, session and network are private even on failure.
env -i PATH="$PATH" timeout 75 bwrap --unshare-all --die-with-parent --cap-drop ALL \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --ro-bind /etc/fonts /etc/fonts --ro-bind "$root/curl" /usr/bin/curl --ro-bind "$viewer" /workbench-preview \
    --dev /dev --proc /proc --tmpfs /tmp --dir /tmp/test --chdir /tmp/test \
    --setenv HOME /tmp/test --setenv LANG C.UTF-8 --setenv GDK_BACKEND x11 --setenv GSK_RENDERER cairo \
    --setenv GTK_A11Y none --setenv GSETTINGS_BACKEND memory --setenv DBUS_SESSION_BUS_ADDRESS unix:path=/dev/null \
    --dir /tmp/test/run --setenv XDG_RUNTIME_DIR /tmp/test/run \
    xvfb-run -a -s '-screen 0 1720x1040x24' python3 -I - <<'PY'
import hashlib, json, os, subprocess as sp, sys, time
from pathlib import Path

os.umask(0o077)
vault = Path.cwd() / "vault"
note = vault / "Generated/Redmine/7/42.md"
personal = vault / "Notes/Redmine/42.md"
config = Path(".config/workbench/redmine.json")
snapshot = Path(".local/state/workbench") / (hashlib.sha256(bytes(vault)).hexdigest() + ".json")
for path in (note, personal, config, snapshot):
    path.parent.mkdir(parents=True)
note.write_text("# Example\n")
personal.write_text("Private notes\n")
Path("key").write_text('fixtureKey"\\demo\n')
comment = 'fixtureComment "quoted"'
url = "https://redmine.example.invalid"
issue = dict(id=42, subject="Example", project=dict(id=7, name="Demo"), status=dict(id=1, name="Open"),
             allowed_statuses=[dict(id=2, name="In progress")], updated_on="2026-12-01T00:00:00Z")
Path("issue").write_text(json.dumps(issue))
config.write_text(json.dumps(dict(url=url, vault=str(vault), key_file=str(Path.cwd() / "key"), projects=[7])))
snapshot.write_text(json.dumps(dict(url=url, checked=int(time.time()), selected=[7],
                                    projects=[issue["project"]], issues=[issue])))
original = {p: (p.read_bytes(), p.stat().st_mtime_ns) for p in (config, snapshot, note, personal)}

def wait_for(*files):
    for _ in range(100):
        assert app.poll() is None, "Observer exited"
        assert not Path("unexpected-request").exists(), "Unexpected curl arguments or body"
        if all(Path(f).exists() for f in files):
            time.sleep(.3)
            return
        time.sleep(.05)
    sys.exit(f"{case}: timed out waiting for {files}")

def xdo(*args):
    return sp.check_output(["xdotool", *args], timeout=5, text=True).strip()

def focus(title):
    win = xdo("search", "--sync", "--onlyvisible", "--all", "--pid", str(app.pid),
              "--name", "^Workbench · " + title + "$")
    assert win.isdecimal(), "Expected a single " + title
    xdo("windowfocus", "--sync", win)
    time.sleep(.4)
    return win

def send(*args):
    assert app.poll() is None and xdo("getwindowfocus") == win, "Lost private window focus"
    xdo(*args)
    time.sleep(.2)

modes = {"status": "ctrl+2", "assign": "ctrl+3", "time": "ctrl+4"}
for case in ("comment", "stale", "timeout", *modes):
    for name in ("account-read", "issue-read", "options-read", "writes", "confirmed", "verified"):
        Path(name).unlink(missing_ok=True)
    expected = {
        "status": {"issue": {"status_id": 2}},
        "assign": {"issue": {"assigned_to_id": 77}},
        "time": {"time_entry": dict(issue_id=42, hours=1.5, activity_id=9, spent_on=time.strftime("%Y-%m-%d"))},
    }.get(case, {"issue": {"notes": comment}})
    Path("case").write_text(case)
    Path("expected").write_text(json.dumps(expected))
    app = sp.Popen(["/workbench-preview", "--observe", "--note", str(note)],
                   stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        win = focus("Live observer")
        if case == "assign":
            send("key", "ctrl+shift+n")  # Update from the linked personal note.
            time.sleep(.4)
        send("key", "ctrl+shift+r")
        win = focus("Update issue")
        wait_for("account-read", "issue-read")
        if case in modes:
            send("key", modes[case])
            if case in ("assign", "time"):
                wait_for("options-read")
            # The searchable picker starts on its filter, then the prompt.
            send("key", "--delay", "80", "space", "Down", "Down", "Return")
            if case == "time":
                send("key", "Tab")
                send("type", "--", "1:30")
        else:
            send("type", "--delay", "12", "--", comment)
        if case == "comment":
            send("key", "ctrl+Return")
            send("key", "Escape")
        send("key", "ctrl+Return")
        send("key", "Tab")  # Back is focused until the user selects Confirm.
        assert not Path("unexpected-request").exists(), "Unexpected request before confirmation"
        # Only fresh reads after confirmation may authorize a write.
        for name in ("account-read", "issue-read", "options-read"):
            Path(name).unlink(missing_ok=True)
        Path("confirmed").touch()
        send("key", "space")
        wait_for("change-read" if case == "stale" else "writes")
        if case in ("status", "assign"):
            wait_for("verified")
        time.sleep(.8)
        assert not Path("unexpected-request").exists()
        if case == "stale":
            assert not Path("writes").exists(), "Sent a stale review"
        else:
            assert Path("writes").read_text().splitlines() == ["POST" if case == "time" else "PUT"], "Unexpected retry"
        for path, before in original.items():
            assert (path.read_bytes(), path.stat().st_mtime_ns) == before, f"Changed {path}"
    finally:
        if app.poll() is None:
            app.kill()
        app.wait()
print("Redmine comment, status, assignment, time, cancellation, stale issue and no-retry checks passed")
PY
