#!/usr/bin/env bash
# Manual Linux smoke test. From the repository root after building the native app:
#   native/tests/herdr-fixture.sh native/target/debug/workbench-preview
# Requires Herdr 0.9.1, jq, GNU coreutils and a graphical session (or Xvfb).
# Watch for the counter and note revision 2. Resize the viewer, try typing,
# then close the window. This fixture never attaches to an existing session.
set -euo pipefail
umask 077
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH" >&2
    exit 2
fi
viewer=$(realpath -- "$1")
herdr_bin=$(command -v herdr)
command -v jq >/dev/null
root=$(mktemp -d /tmp/workbench-fixture-XXXXXXXXXX)
session="wb-${root##*-}"
socket="$root/.config/herdr/sessions/$session/herdr.sock"
note="$root/Example.md"
server=
app=

# Start from an empty environment so a parent pane's socket, caller IDs,
# shell startup files and Redmine credentials cannot affect this fixture.
base=(env -i HOME="$root" XDG_CONFIG_HOME="$root/.config" LANG=C.UTF-8)
herdr_cmd=("${base[@]}" PATH=/usr/bin:/bin SHELL="$root/counter" TERM=xterm-256color
           XDG_RUNTIME_DIR="$root/run" "$herdr_bin" --session "$session")
cleanup() {
    trap - EXIT INT TERM HUP
    set +e
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null
        wait "$app" 2>/dev/null
    fi
    if [[ -n $server ]]; then
        if [[ -S $socket ]]; then
            timeout 3 "${herdr_cmd[@]}" server stop >/dev/null 2>&1
        fi
        kill "$server" 2>/dev/null
        wait "$server" 2>/dev/null
    fi
    cd /
    find "$root" -depth -delete
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

cd "$root"
mkdir -p .config/herdr run
printf '[update]\nversion_check = false\nmanifest_check = false\n' > .config/herdr/config.toml
printf '# Fixture note\n\nRevision 1. Waiting for an external edit.\n' > "$note"
# Herdr launches this as the pane shell. No command or input is injected.
cat > counter <<'COUNTER'
#!/bin/bash
set -eu
stty -echo -icanon -isig min 1 time 0
# The headless server may briefly allocate 120 columns before settling at 119.
# Count changes only once the viewer test begins.
trap 'if [[ -f "$HOME/watching" ]]; then touch "$HOME/resized"; fi' WINCH
observed=0
for ((n=1; ; n++)); do
    printf '\033[36mLive fixture\033[0m   tick %03d   ğ ş ı İ\n' "$n"
    if [[ -f "$HOME/watching" ]]; then observed=$((observed + 1)); fi
    if (( observed == 3 )); then
        printf '# Fixture note\n\nRevision 2. External edit received.\n' > "$HOME/next.md"
        mv "$HOME/next.md" "$HOME/Example.md"
    fi
    if [[ ! -f "$HOME/geometry" ]]; then
        printf '%s %s\n' "$$" "$(stty size)" > "$HOME/geometry.tmp"
        mv "$HOME/geometry.tmp" "$HOME/geometry"
    fi
    if IFS= read -r -n 1 -t 1; then
        touch "$HOME/input"
    fi
done
COUNTER
chmod 700 counter
"${herdr_cmd[@]}" server >server.log 2>&1 &
server=$!
for _ in {1..100}; do
    [[ -S $socket ]] && break
    sleep 0.05
done
[[ -S $socket ]] || { echo "Private Herdr server failed to start" >&2; exit 1; }
"${herdr_cmd[@]}" pane list | jq -e '.result.panes == []' >/dev/null
created=$("${herdr_cmd[@]}" workspace create --cwd "$root" --label Fixture --no-focus)
pane=$(jq -er '.result.root_pane.pane_id' <<<"$created")
terminal=$(jq -er '.result.root_pane.terminal_id' <<<"$created")
geometry() {
    for _ in {1..60}; do
        if [[ -s geometry ]]; then cat geometry; return; fi
        sleep 0.05
    done
    echo 'No heartbeat from fixture terminal' >&2
    return 1
}
# Wait for Herdr's initial layout to settle, then take a fresh measurement.
geometry >/dev/null
unlink geometry
before=$(geometry)
touch watching
echo "Observe tick updates and the note replacement. Close Workbench to finish."
gui=(PATH="$PATH" XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}")
for name in DISPLAY WAYLAND_DISPLAY XDG_RUNTIME_DIR XDG_SESSION_TYPE GDK_BACKEND GSK_RENDERER GTK_A11Y; do
    if [[ -v $name ]]; then gui+=("$name=${!name}"); fi
done
"${base[@]}" "${gui[@]}" "$viewer" --observe --session "$session" --pane "$pane" --note "$note" &
app=$!
result=0
wait "$app" || result=$?
app=
if (( result != 0 )); then exit "$result"; fi

# Ask the still-running counter for a fresh PID and PTY size after GTK exits.
unlink geometry
after=$(geometry)
"${herdr_cmd[@]}" pane list | jq -e --arg pane "$pane" --arg id "$terminal" \
    'any(.result.panes[]; .pane_id == $pane and .terminal_id == $id)' >/dev/null
[[ $before == "$after" && ! -e resized ]] || { echo 'Terminal process or size changed' >&2; exit 1; }
[[ ! -e input ]] || { echo 'Terminal received input' >&2; exit 1; }
echo "PASS: same live terminal, unchanged PTY size (${after#* }), no input"
