#!/usr/bin/env bash
# Builds every plug-in's program and packs it: dist/packages/<id>-<version>.zip. CI runs this on main, and the packages
# it makes there are the only ones that are released (docs/store.md). What it makes on a developer's machine is for a look.
# One with a file named UNRELEASED in its folder is not for people yet, and left out.
#
#   tools/pack.sh                every plug-in
#   tools/pack.sh <id> <id>...   only these (CI's test shards pack the ones whose programs they built)
#   tools/pack.sh --list         the ids of the plug-ins that are for people, one per line, and nothing is built
#   tools/pack.sh --groups       those ids in the groups CI packs them in, one group per line (see below), and nothing is built
set -euo pipefail
cd "$(dirname "$0")/.."

# The ids of the plug-ins that are for people, one per line.
released() {
    for manifest in plugins/*/plugin.json; do
        folder=$(dirname "$manifest")
        if [[ ! -f "$folder/UNRELEASED" ]]; then basename "$folder"; fi
    done
}
if [[ "${1:-}" == --list ]]; then
    released
    exit
fi

# CI packs the plug-ins on main in five machines, not one each: GitHub runs 20 jobs at a time for the whole organization,
# and the checks run beside them. Building editor takes as long as three others, so it has a machine of its own, and the
# rest are cut, in the order of --list, into RUNS runs of about equal count: a new plug-in falls into one of those; a group
# that would be empty is not told. The package jobs write every plug-in's seconds into their summary: when a run is
# slower than editor for long, change RUNS or the cut.
RUNS=4
if [[ "${1:-}" == --groups ]]; then
    rest=()
    while read -r id; do
        if [[ "$id" == editor ]]; then echo editor; else rest+=("$id"); fi
    done < <(released)
    for ((i = 0; i < RUNS; i++)); do
        from=$(( i * ${#rest[@]} / RUNS ))
        to=$(( (i + 1) * ${#rest[@]} / RUNS ))
        if (( to > from )); then echo "${rest[@]:from:to-from}"; fi
    done
    exit
fi

if (( $# )); then
    manifests=()
    for id in "$@"; do
        [[ -f "plugins/$id/plugin.json" ]] || { echo "there is no plug-in $id" >&2; exit 1; }
        manifests+=("plugins/$id/plugin.json")
    done
else
    manifests=(plugins/*/plugin.json)
fi

rm -rf dist/packages
for manifest in "${manifests[@]}"; do
    folder=$(dirname "$manifest")
    if [[ -f "$folder/UNRELEASED" ]]; then continue; fi
    id=$(basename "$folder")
    # The program where cargo says it is, which a target chosen in its settings changes.
    built=$(cargo build --locked --release --bins -p "$id" --target-dir target/plugins --message-format json-render-diagnostics |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | sed 's/\\\\/\//g')
    exe=$(grep "/$id-plugin\.exe\$" <<< "$built" | tail -n 1)
    extras=()
    # Any other program of it goes along under its own name (system-monitor has one).
    while read -r other; do
        if [[ -n "$other" && "$other" != "$exe" ]]; then extras+=(--extra "$other"); fi
    done <<< "$built"
    if [[ -f "$folder/icon.png" ]]; then extras+=(--icon "$folder/icon.png"); fi
    for file in LICENSE-APACHE NOTICE "$folder"/LICENSE*; do
        if [[ -f "$file" ]]; then extras+=(--extra "$file"); fi
    done
    # Explorer loads this one for the right-click menu.
    if grep -q '^file-menu = ' "$folder/Cargo.toml"; then
        dll=$(cargo build --locked --release --lib -p file-menu-shell --target-dir target/plugins --message-format json-render-diagnostics |
            grep -o '"[^"]*file_menu_shell\.dll"' | tail -n 1 | tr -d '"' | sed 's/\\\\/\//g')
        extras+=(--extra "$dll")
    fi
    cargo run --locked -q -p ft-store -- pack --plugin "$folder" \
        --exe "$exe" "${extras[@]}" --out dist/packages
done
# The index these would make: a store.json that is off, or about another version, is told here and not at the release.
# The first page goes with all of them alone: its collections may name any.
front=()
if (( $# == 0 )); then front=(--front store); fi
rm -rf dist/images
if compgen -G "dist/packages/*.zip" > /dev/null; then
    cargo run --locked -q -p ft-store -- index --out dist/index.json --store plugins "${front[@]}" --images dist/images dist/packages/*.zip
else
    echo "No package: nothing to index."
fi
