#!/bin/sh
# Leaves in `target` what CI keeps of it from one run to the next: the dependencies' artifacts
# that this run's builds used. prune-target.sh [-n] <messages>..., each file the JSON messages of
# one cargo build of the run (`--message-format=json-render-diagnostics`). It removes the
# artifacts of dependencies that no build of the run used (a crate at a version before, a rustc
# before), and this repository's own, which every run builds again. After a build that stopped
# it removes nothing. With -n it removes nothing either, and lists what it would remove. It
# writes `changed=true` to $GITHUB_OUTPUT when a build made a dependency's artifact, which is
# when the cache is worth saving. ADR-0052 says why.
set -eu

dry=
if [ "${1:-}" = -n ]; then
    dry=1
    shift
fi
profile=${CARGO_TARGET_DIR:-target}/debug
output=${GITHUB_OUTPUT:-/dev/stdout}

# A dependency's artifact that a build made, and did not find made.
changed() {
    jq -s 'any(.[]; .reason == "compiler-artifact" and .fresh == false and (.package_id | startswith("path+") | not))' "$@" \
        | sed 's/^/changed=/' >> "$output"
}

# A build that stopped says only part of what it would use: remove nothing after one. What it
# made before it stopped is still worth saving.
for messages; do
    if ! jq -e -s 'any(.[]; .reason == "build-finished" and .success)' "$messages" > /dev/null; then
        echo "$messages: the build did not finish, so nothing is removed"
        changed "$@"
        exit 0
    fi
done

used=$(mktemp)
hashes=$(mktemp)
stale=$(mktemp)
trap 'rm -f "$used" "$hashes" "$stale"' EXIT

# The files and directories that the builds used, of every package but this repository's own
# (`path+`). Cargo names each with the hash of its unit, 16 hex digits.
jq -r 'select(.package_id != null and (.package_id | startswith("path+") | not))
    | if .reason == "compiler-artifact" then .filenames[]
      elif .reason == "build-script-executed" then .out_dir
      else empty end' "$@" > "$used"
grep -oE '[0-9a-f]{16}' "$used" | sort -u > "$hashes"
if [ ! -s "$hashes" ]; then
    echo "the builds used no dependency, so nothing is removed"
    changed "$@"
    exit 0
fi

# The entries of `dir` that a hash names, and that none of the hashes used names.
unused() {
    ls -A "$1" | grep -E '[0-9a-f]{16}' | grep -vF -f "$hashes" | sed "s|^|$1/|" || true
}

# `deps` holds a file for each artifact, and `build` a directory for each build script, the hash
# in its name. A cargo that keeps a directory for each package instead has the hashes one level
# down. `.fingerprint` stays whole: it is small, and cargo builds again what has lost it.
if [ -d "$profile/deps" ]; then
    unused "$profile/deps" >> "$stale"
fi
if [ -d "$profile/build" ]; then
    unused "$profile/build" >> "$stale"
    for package in "$profile"/build/*/; do
        package=${package%/}
        if ! echo "${package##*/}" | grep -qE '[0-9a-f]{16}'; then
            unused "$package" >> "$stale"
        fi
    done
fi
# What cargo copies beside them of this repository's own: the binary, the examples.
for entry in "$profile"/*; do
    case ${entry##*/} in
        build | deps) ;;
        *) echo "$entry" >> "$stale" ;;
    esac
done

size() {
    du -sm "$profile" | cut -f1
}
before=$(size)
if [ -n "$dry" ]; then
    cat "$stale"
else
    tr '\n' '\0' < "$stale" | xargs -0 rm -rf
fi
echo "$(wc -l < "$hashes" | tr -d ' ') units used, $(wc -l < "$stale" | tr -d ' ') entries ${dry:+to be }removed: $before MiB, now $(size) MiB"

changed "$@"
