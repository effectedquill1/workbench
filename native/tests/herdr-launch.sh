#!/usr/bin/env bash
# Run the ignored launch test against a private Herdr 0.9.1 server and fake Claude.
# Pass the workbench-preview test executable printed by cargo test --no-run.
set -euo pipefail
umask 077
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_RUST_TEST_BINARY" >&2
    exit 2
fi
binary=$(realpath -- "$1")
herdr_bin=$(realpath -- "$(command -v herdr)")
command -v jq >/dev/null
root=$(mktemp -d /tmp/workbench-launch-XXXXXXXXXX)
session="wb-${root##*-}"
socket="$root/.config/herdr/sessions/$session/herdr.sock"
folder="$root/İş takibi"
server=
base=(env -i HOME="$root" XDG_CONFIG_HOME="$root/.config" XDG_RUNTIME_DIR="$root/run"
      PATH="$root/bin:/usr/bin:/bin" SHELL="$root/bin/watch-pane" LANG=C.UTF-8 TERM=xterm-256color)
private_herdr=("${base[@]}" herdr --session "$session")
cleanup() {
    trap - EXIT INT TERM HUP
    set +e
    if [[ -n $server ]]; then
        if [[ -S $socket ]]; then
            timeout 3 "${private_herdr[@]}" server stop >/dev/null 2>&1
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
mkdir -p .config/herdr run bin "$folder"
ln -s "$herdr_bin" bin/herdr
printf '[update]\nversion_check = false\nmanifest_check = false\n' > .config/herdr/config.toml
# The original shell and fake agent stay blocked on a single byte of input.
cat > bin/watch-pane <<'WATCH'
#!/bin/bash
set -eu
stty raw -echo
printf '%s\t%s\t%s\n' "$$" "$#" "$PWD" >> "$HOME/${0##*/}.starts"
if LC_ALL=C IFS= read -r -n 1 -d ''; then touch "$HOME/input"; fi
WATCH
chmod 700 bin/watch-pane
ln bin/watch-pane bin/claude
wait_for_file() {
    for _ in {1..100}; do
        [[ -s $1 || -S $1 ]] && return
        sleep 0.05
    done
    echo "Timed out waiting for ${1##*/}" >&2
    exit 1
}
"${private_herdr[@]}" server >server.log 2>&1 &
server=$!
wait_for_file "$socket"
"${private_herdr[@]}" pane list | jq -e '.result.panes == []' >/dev/null
created=$("${private_herdr[@]}" workspace create --cwd "$root" --label Fixture --no-focus)
workspace=$(jq -er '.result.root_pane.workspace_id' <<<"$created")
wait_for_file watch-pane.starts

timeout 20 "${base[@]}" WB_FIXTURE_SESSION="$session" WB_FIXTURE_FOLDER="$folder" \
    WB_FIXTURE_WORKSPACE="$workspace" "$binary" --ignored --exact \
    herdr::launch::tests::private_herdr_launch --nocapture
wait_for_file claude.starts
"${private_herdr[@]}" api snapshot | jq -e --argjson original "$created" '
    $original.result.root_pane as $old | .result.snapshot |
    (.tabs | length == 2 and all(.[]; .workspace_id == $old.workspace_id and .pane_count == 1)
        and any(.[]; .tab_id == $old.tab_id and .focused)
        and any(.[]; .tab_id != $old.tab_id and .focused == false)) and
    (.panes | length == 2 and any(.[]; .pane_id == $old.pane_id and
        .terminal_id == $old.terminal_id and .tab_id == $old.tab_id and .focused))' >/dev/null
[[ ! -e input ]] || { echo 'A pane received input' >&2; exit 1; }
[[ $(wc -l < watch-pane.starts) == 1 && $(wc -l < claude.starts) == 1 ]]
IFS=$'\t' read -r agent argc cwd < claude.starts
[[ $argc == 0 && $cwd == "$folder" ]]
kill -0 "$(cut -f1 watch-pane.starts)" "$agent"
echo "PASS: one background tab, correct folder, no arguments or input, both processes alive"
