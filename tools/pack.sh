#!/usr/bin/env bash
# Builds every plug-in's program and packs it: dist/packages/<id>-<version>.zip. CI runs this on main, and the packages
# it makes there are the only ones that are released (docs/store.md). What it makes on a developer's machine is for a look.
set -euo pipefail
cd "$(dirname "$0")/.."

rm -rf dist/packages
for manifest in plugins/*/plugin.json; do
    folder=$(dirname "$manifest")
    id=$(basename "$folder")
    cargo build --locked --release --bins -p "$id" --target-dir target/plugins
    extras=()
    for file in LICENSE-MIT LICENSE-APACHE "$folder"/LICENSE*; do
        if [[ -f "$file" ]]; then extras+=(--extra "$file"); fi
    done
    cargo run --locked -q -p ft-store -- pack --plugin "$folder" \
        --exe "target/plugins/release/$id-plugin.exe" "${extras[@]}" --out dist/packages
done
