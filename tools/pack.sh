#!/usr/bin/env bash
# Builds every plug-in's program and packs it: dist/packages/<id>-<version>.zip. CI runs this on main, and the packages
# it makes there are the only ones that are released (docs/store.md). What it makes on a developer's machine is for a look.
set -euo pipefail
cd "$(dirname "$0")/.."

rm -rf dist/packages
for manifest in plugins/*/plugin.json; do
    folder=$(dirname "$manifest")
    id=$(basename "$folder")
    # The program where cargo says it is, which a target chosen in its settings changes.
    exe=$(cargo build --locked --release --bins -p "$id" --target-dir target/plugins --message-format json-render-diagnostics |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | sed 's/\\\\/\//g' | grep "/$id-plugin\.exe\$" | tail -n 1)
    extras=()
    if [[ -f "$folder/icon.png" ]]; then extras+=(--icon "$folder/icon.png"); fi
    for file in LICENSE-APACHE NOTICE "$folder"/LICENSE*; do
        if [[ -f "$file" ]]; then extras+=(--extra "$file"); fi
    done
    cargo run --locked -q -p ft-store -- pack --plugin "$folder" \
        --exe "$exe" "${extras[@]}" --out dist/packages
done
# The index these would make: a store.json that is off, or about another version, is told here and not at the release.
rm -rf dist/images
cargo run --locked -q -p ft-store -- index --out dist/index.json --store plugins --images dist/images dist/packages/*.zip
