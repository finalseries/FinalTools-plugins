#!/usr/bin/env bash
# CI tests in shards, each a job of its own (.github/workflows/ci.yml), so the slow crates do not wait for one another.
# Every crate the workspace tests (`default-members`) is in exactly one shard; a crate this file does not name, such as
# a new plug-in, is in `plugins`. A shard that would be empty, a shard name the workflow does not list, or a crate
# without a shard is an error: nothing is left untested by accident.
#
#   tools/ci-shards.sh                 every shard and its crates: <shard>: <crate> <crate>...
#   tools/ci-shards.sh <shard>         the crates of that shard, as `-p <crate>` arguments for cargo
#   tools/ci-shards.sh --plugins <shard>  the plug-ins among them, for tools/pack.sh
#   tools/ci-shards.sh --check         that both workflow matrices list these shards, and every crate has one
set -euo pipefail
cd "$(dirname "$0")/.."

# The slow ones apart. A plug-in's host test builds its release program, minutes of LTO each for the big ones, one
# after the other in a shard; the picture crates compress real pictures; safe-read and the preview read files and
# processes for a while. A shard should take no longer than editor (about 8 minutes): when one does, the job's summary
# shows it, and its slowest plug-in moves to a shard of its own or to a lighter one here, and to both workflow matrices
# if it is new. Release builds on main, 2026-12-25, cached dependencies:
#   editor 4m36s | roon 2m45s, homeassistant 2m46s | localsend 2m53s, input-check 1m58s | currency 2m21s, the rest of
#   the plug-ins 15 to 25 s each, the tools and libraries build no program.
SHARDS=(editor pictures files home devices plugins)
shard_of() {
    case "$1" in
        editor) echo editor ;;
        convert-core | documents | tinyimg | tinyimg-core | imagegen) echo pictures ;;
        safe-read | preview | preview-archive | preview-image | preview-markdown | preview-media | preview-pdf | preview-text | preview-window | explorer-trigger) echo files ;;
        roon | homeassistant) echo home ;;
        localsend | input-check | todo) echo devices ;;
        *) echo plugins ;;
    esac
}

# The crates cargo tests from the root, one per line: <name> <manifest path>.
members() {
    cargo metadata --no-deps --locked --format-version 1 |
        jq -r '.workspace_default_members as $d | .packages[] | select(.id as $i | $d | index($i)) | "\(.name) \(.manifest_path)"'
}

declare -A crates_of plugins_of
while read -r name manifest; do
    shard=$(shard_of "$name")
    if [[ ! " ${SHARDS[*]} " == *" $shard "* ]]; then
        echo "$name is put in shard '$shard', which the workflow does not have" >&2
        exit 1
    fi
    crates_of[$shard]+=" $name"
    case "$manifest" in
        */plugins/"$name"/Cargo.toml) plugins_of[$shard]+=" $name" ;;
    esac
done < <(members | tr -d '\r' | sed 's#\\#/#g')

for shard in "${SHARDS[@]}"; do
    if [[ -z "${crates_of[$shard]:-}" ]]; then
        echo "shard '$shard' has no crate; cargo would test everything in it" >&2
        exit 1
    fi
done
# Every plug-in is packed by its shard: a manifest path this script failed to read would leave it out quietly.
for manifest in plugins/*/Cargo.toml; do
    id=$(basename "$(dirname "$manifest")")
    if [[ ! " ${plugins_of[*]:-} " == *" $id "* ]]; then
        echo "plug-in $id is in no shard's list of plug-ins to pack" >&2
        exit 1
    fi
done

case "${1:-}" in
    ""|--check)
        if [[ "${1:-}" == --check ]]; then
            listed=$(sed -n 's/^ *shard: \[\(.*\)\].*/\1/p' .github/workflows/ci.yml | tr -d ',')
            if [[ "$listed" != "${SHARDS[*]}" ]]; then
                echo "the workflow's shards are '$listed', this file's are '${SHARDS[*]}'" >&2
                exit 1
            fi
            warm=$(sed -n 's/^ *shard: \[\(.*\)\].*/\1/p' .github/workflows/blacksmith-cache.yml | tr -d ',')
            if [[ "$warm" != "lint $listed" ]]; then
                echo "the Blacksmith cache matrix is '$warm', expected 'lint $listed'" >&2
                exit 1
            fi
        fi
        for shard in "${SHARDS[@]}"; do echo "$shard:${crates_of[$shard]}"; done
        ;;
    --plugins)
        shard=${2:?a shard}
        [[ -n "${crates_of[$shard]:-}" ]] || { echo "no shard '$shard'" >&2; exit 1; }
        echo "${plugins_of[$shard]:-}"
        ;;
    *)
        [[ -n "${crates_of[$1]:-}" ]] || { echo "no shard '$1'" >&2; exit 1; }
        for crate in ${crates_of[$1]}; do printf -- '-p %s ' "$crate"; done
        echo
        ;;
esac
