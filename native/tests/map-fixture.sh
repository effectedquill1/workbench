#!/usr/bin/env bash
# Manual Agent map smoke test. Requires Python 3 and the herdr-fixture.sh prerequisites.
#   native/tests/map-fixture.sh native/target/debug/workbench-preview
set -euo pipefail
umask 077

if [[ $# == 1 && -f $1 && -x $1 && $1 != *$'\n'* ]]; then
    # Re-enter this script as the viewer. The fixture clears the environment,
    # so pass the actual executable through a descriptor and create no wrapper file.
    self=$(realpath -- "$0")
    viewer=$(realpath -- "$1")
    exec "$(dirname -- "$self")/herdr-fixture.sh" "$self" 9<<<"$viewer"
fi

if [[ $# != 7 || $1 != --observe || $2 != --session || $4 != --pane || $6 != --note ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH" >&2
    exit 2
fi
session=$3
pane=$5
socket="$HOME/.config/herdr/sessions/$session/herdr.sock"
[[ $HOME =~ ^/tmp/workbench-fixture-[[:alnum:]]{10}$ && $HOME == "$(pwd -P)" &&
   -O $HOME && $(stat -c %a -- "$HOME") == 700 && $session == "wb-${HOME##*-}" &&
   ${XDG_CONFIG_HOME:-} == "$HOME/.config" && -z ${XDG_STATE_HOME:-} &&
   $7 == "$HOME/Example.md" && -f $HOME/watching && -s $HOME/geometry &&
   -S $socket && -O $socket && $(realpath -- "$socket") == "$socket" ]] || {
    echo 'Expected an isolated, running Herdr fixture.' >&2
    exit 1
}
IFS= read -r viewer <&9
exec 9<&-
[[ $viewer == /* && -f $viewer && -x $viewer ]]

# Keep the original counter process and PTY. Only its reported activity changes.
fixture=(env -i HOME="$HOME" XDG_CONFIG_HOME="$HOME/.config" XDG_RUNTIME_DIR="$HOME/run"
         PATH=/usr/bin:/bin LANG=C.UTF-8 "$(command -v herdr)" --session "$session")
terminal=$("${fixture[@]}" pane list | jq -er --arg p "$pane" '
    .result.panes | select(length == 1 and .[0].pane_id == $p) |
    .[0].terminal_id | strings | select(length > 0)')
"${fixture[@]}" pane report-agent "$pane" --source workbench --agent codex --state blocked >/dev/null

python3 -I - "$session" "$pane" "$terminal" <<'PY'
import hashlib
import json
from pathlib import Path
import sys
import time

def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()

def write(path, data):
    with path.open("x", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False)

home = Path.home()
vault = home / "Map vault"
state = home / ".local/state/workbench"
config = home / ".config/workbench"
state.mkdir(parents=True)
config.mkdir()
url = "https://redmine.example.invalid"
projects = {7: "Campus Portal", 8: "Inventory", 9: "Service Desk"}
names = [{"id": pid, "name": name} for pid, name in projects.items()]
issues = []
index = ["# Fixture projects", ""]
for pid, number, subject, status in [
    (7, 1842, "Fix the sign-in redirect", "In progress"),
    (7, 1857, "Translate the profile menu", "Open"),
    (7, 1861, "Keep the course filters", "Review"),
    (8, 2104, "Check the stock export", "Open"),
    (9, 2302, "Route support requests", "Open"),
]:
    issues.append(dict(id=number, subject=subject, status=dict(name=status),
                       project=dict(id=pid, name=projects[pid])))
    path = vault / f"Generated/Redmine/{pid}/{number}.md"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"# {number} · {subject}\n\n{projects[pid]} · {status}\n", encoding="utf-8")
    index.append(f"- [[Generated/Redmine/{pid}/{number}|#{number} {subject}]]")
(vault / "Generated/Redmine/Index.md").write_text("\n".join(index), encoding="utf-8")
write(config / "redmine.json", dict(url=url, vault=str(vault), projects=list(projects), key_file=""))
write(state / f"{digest(str(vault))}.json", dict(url=url, checked=int(time.time()),
      selected=list(projects), projects=names, issues=issues))
scope = digest(f"{url}\n{vault}")
identity = digest(json.dumps(sys.argv[1:], separators=(",", ":"), ensure_ascii=False))
write(state / f"links-{scope}.json", [[identity, 7, 1842]])
PY

cat <<'STEPS'
1. Press Ctrl+M for Agent map. Open Campus Portal and check its three branches.
2. Select #1842. Focus should show the live counter beside 1842.md.
3. Return to Agent map. Choose Link pane, select #1857 and click Replace.
4. Open the Needs you entry. Expect the same counter beside 1857.md.
5. Close the observer to verify the original terminal received no input or resize.
STEPS
exec "$viewer" "$@"
