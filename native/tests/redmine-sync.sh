#!/usr/bin/env bash
# Offline Linux integration test. Requires Bash, Bubblewrap, curl and GNU coreutils.
# From the repo root: native/tests/redmine-sync.sh native/target/debug/workbench-sync
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
if [[ $# != 1 || ! -x $1 || ! -f $1 ]]; then
    echo "Usage: $0 PATH_TO_WORKBENCH_SYNC" >&2
    exit 2
fi
sync_bin=$(realpath -- "$1")
root=$(mktemp -d /tmp/workbench-redmine-XXXXXXXXXX)
trap 'find "$root" -depth -delete' EXIT

# The transport uses an absolute curl path with an empty environment. Only
# the private mount namespace sees this replacement, even on a test failure.
cat >"$root/curl" <<'FAKE'
#!/bin/bash
set -euo pipefail
cd /tmp/test
key=$(<key)
[[ "$*" != *"$key"* && "$*" == *"--header @-"* ]]
IFS= read -r header
[[ $header == "X-Redmine-API-Key: $key" ]]
if IFS= read -r extra; then exit 1; fi
url=
for arg; do
    case "$arg" in
        -X|--request|-d|--data*|-T|--upload-file|-L|--location*|-k|--insecure) exit 1 ;;
        https://*) url=$arg ;;
    esac
done
case "$url" in
    https://redmine.example.invalid/projects.json\?*)
        name=projects
        row='{"id":7,"name":"Demo"}'
        ;;
    https://redmine.example.invalid/issues.json\?*)
        [[ "&${url#*\?}&" == *"&project_id=7&"* ]]
        if [[ -f deny ]]; then
            : > denied
            printf '{}\n403'
            exit 0
        fi
        name=issues
        row='{"id":42,"subject":"Example","project":{"id":7,"name":"Demo"},"status":{"name":"Open"},"updated_on":"2026-12-01T00:00:00Z"}'
        ;;
    *) exit 1 ;;
esac
printf '{"total_count":1,"limit":100,"offset":0,"%s":[%s]}\n200' "$name" "$row"
FAKE
chmod 700 "$root/curl"

# No host home, vault, credentials, user session or network. All writes stay
# in a fresh tmpfs. Fail closed when the required namespaces are unavailable.
env -i PATH="$PATH" timeout 45 bwrap --unshare-all --die-with-parent --cap-drop ALL \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --ro-bind "$root/curl" /usr/bin/curl --ro-bind "$sync_bin" /workbench-sync \
    --dev /dev --proc /proc --tmpfs /tmp --dir /tmp/test --chdir /tmp/test \
    --setenv HOME /tmp/test --setenv LANG C.UTF-8 /bin/bash --noprofile --norc <<'TEST'
set -euo pipefail
umask 077
mkdir -p .config/workbench vault/Notes/Redmine
printf '%s\n' 'fixture-only-credential' >key
cat >.config/workbench/redmine.json <<'JSON'
{"url":"https://redmine.example.invalid","key_file":"/tmp/test/key","vault":"/tmp/test/vault","projects":[7]}
JSON
printf '%s\n' 'Keep this personal note.' >vault/Notes/Redmine/42.md
fail() { echo "Redmine sync check failed during $1" >&2; exit 1; }
run() {
    local rc=0
    /workbench-sync "$1" >output 2>&1 || rc=$?
    if grep -Fqf key output; then fail 'credential privacy'; fi
    if [[ ${2:-} == error ]]; then
        [[ $rc != 0 ]] || fail "expected failure in $1"
    else
        [[ $rc == 0 ]] || fail "$1"
    fi
}
# Check both file data and replacement, including same-content rewrites.
snapshot() {
    find vault -printf '%p %i %T@\n' | sort
    find vault -type f -exec sha256sum {} + | sort
}
before=$(snapshot)
run projects
grep -q 'Demo' output || fail 'project discovery'
run preview
[[ $(snapshot) == "$before" ]] || fail 'read-only preview'
run apply
issue=vault/Generated/Redmine/7/42.md
index=vault/Generated/Redmine/Index.md
grep -q 'Example' "$issue" && grep -q 'Example' "$index" || fail 'generated pages'
[[ $(<vault/Notes/Redmine/42.md) == 'Keep this personal note.' ]] || fail 'personal note'
if grep -rFqf key vault; then fail 'credential in vault'; fi
first=$(snapshot)
run apply
[[ $(snapshot) == "$first" ]] || fail 'idempotent import'
: >deny
run apply error
[[ -e denied && $(snapshot) == "$first" ]] || fail 'failed request'
run status
mv deny restored
printf 'Local edits\n' >>"$issue"
edited=$(snapshot)
run apply error
[[ $(snapshot) == "$edited" ]] || fail 'local conflict'
echo 'PASS: projects, preview, import, no rewrites, personal notes, API errors and local edits'
TEST
