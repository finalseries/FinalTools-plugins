#!/usr/bin/env bash
# The test shards (tools/ci-shards.sh) a pull request has to run: those of the crates whose files changed, and of every
# crate that depends on one of them, by cargo's own dependency graph (dev-dependencies too). A changed file that is
# in no crate's folder (the root Cargo.toml and Cargo.lock, .github, testdata, tools/*.sh, deny.toml, ...) means every
# shard; so does anything this script cannot place. Pushes to main run every shard without asking.
#
# Outside cargo's graph: ft-store's tests read the store data of every plug-in (plugins/*/plugin.json, icon.png,
# store/, UNRELEASED), so a change in a plug-in's folder outside its code counts for ft-store too.
#
#   tools/ci-affected.sh <base> [<head>]   the shards, one per line, for the changes between <base> and HEAD (as
#                                          `git diff base...HEAD`: the pull request's own commits); or `all`
set -euo pipefail
cd "$(dirname "$0")/.."

base=${1:?the base commit}
head=${2:-HEAD}
# Without rename detection a file that moved is seen where it was and where it is; -z keeps names as they are.
mapfile -d '' -t changed < <(git diff --name-only --no-renames -z "$base...$head")
echo "Changed files: ${#changed[@]}" >&2

if (( ${#changed[@]} == 0 )); then
    echo "Nothing changed: every shard." >&2
    echo all
    exit
fi

# --no-deps: the crates here and what they name, nothing fetched.
metadata=$(cargo metadata --no-deps --locked --format-version 1)
# Windows' jq may end its lines with CR LF.
jq_lines() { jq -r "$@" | tr -d '\r'; }
# Every crate of the workspace, vendor/ too: <name> <folder relative to the root>.
root=$(jq_lines '.workspace_root' <<< "$metadata" | sed 's#\\#/#g')
declare -A folder_of
while read -r name manifest; do
    folder=$(dirname "$manifest")
    folder_of[$name]=${folder#"$root"/}
done < <(jq_lines '.workspace_members as $m | .packages[] | select(.id as $i | $m | index($i)) | "\(.name) \(.manifest_path)"' <<< "$metadata" | sed 's#\\#/#g')
# Who depends on whom, among those crates (dev- and build-dependencies too): <dependency> <dependent>. A dependency
# by path is one of them.
declare -A dependents_of
while read -r dep dependent; do
    dependents_of[$dep]+=" $dependent"
done < <(jq_lines '.workspace_members as $m | .packages[] | select(.id as $i | $m | index($i))
    | .name as $dependent | .dependencies[] | select(.path != null) | "\(.name) \($dependent)"' <<< "$metadata" | sort -u)

declare -A affected
for file in "${changed[@]}"; do
    owner= owner_folder=
    for name in "${!folder_of[@]}"; do
        folder=${folder_of[$name]}
        # The nearest folder: a crate may sit inside another's.
        if [[ "$file" == "$folder"/* && ${#folder} -gt ${#owner_folder} ]]; then owner=$name; owner_folder=$folder; fi
    done
    if [[ -z "$owner" ]]; then
        echo "$file is in no crate: every shard." >&2
        echo all
        exit
    fi
    affected[$owner]=1
    if [[ "$owner_folder" == plugins/* ]]; then
        # Within the plug-in's folder; `*` would match across `/`.
        case "${file#"$owner_folder"/}" in
            src/* | tests/* | README.md) ;;
            *) affected[ft-store]=1 ;;
        esac
    fi
done

# And all that depends on them.
changed_any=1
while (( changed_any )); do
    changed_any=0
    for name in "${!affected[@]}"; do
        for dependent in ${dependents_of[$name]:-}; do
            if [[ -z "${affected[$dependent]:-}" ]]; then affected[$dependent]=1; changed_any=1; fi
        done
    done
done

echo "Affected crates: ${!affected[*]}" >&2
default=$(jq_lines '.workspace_default_members as $d | .packages[] | select(.id as $i | $d | index($i)) | .name' <<< "$metadata")
declare -A shards
for name in "${!affected[@]}"; do
    # A vendor crate has no shard; its dependents have.
    if grep -qx "$name" <<< "$default"; then shards[$(tools/ci-shards.sh --shard-of "$name")]=1; fi
done
if (( ${#shards[@]} == 0 )); then
    echo "No tested crate is affected." >&2
fi
for shard in "${!shards[@]}"; do echo "$shard"; done | sort
