#!/usr/bin/env bash
# Copies what this repository uses of FinalTools again, unchanged: `tools/vendor.sh <a FinalTools checkout> [<commit>]`.
# `deny.toml` refuses git dependencies, so the copies live in vendor/. Do not edit them; change FinalTools and copy again.
set -euo pipefail
from=$(cd "${1:?a FinalTools checkout}" && pwd)
commit=$(git -C "$from" rev-parse --verify "${2:-origin/main}^{commit}")
cd "$(dirname "$0")/.."

take() { git -C "$from" archive "$commit" "$@"; }
crates=(ft-common ft-plugin-core ft-plugin-guest ft-plugin-host ft-win-common)
# Made whole beside the old one, which stays until then.
new=$(mktemp -d ./vendor.new.XXXXXX)
trap 'rm -rf "$new"' EXIT
for crate in "${crates[@]}"; do
    # Not the host's own tests and example, which need FinalTools' example plug-in.
    take "crates/$crate/Cargo.toml" "crates/$crate/src" | tar -x -C "$new" --strip-components=1
done
# The package reader FinalTools installs with.
mkdir "$new/ft-plugin-store"
take crates/ft-plugin-store/src/zip.rs | tar -x -O > "$new/ft-plugin-store/zip.rs"
# The rules it holds a plug-in's page in the store to, and the news and collections beside it. Each names the other.
for rules in page news; do
    take "crates/ft-plugin-store/src/$rules.rs" | tar -x -O > "$new/ft-plugin-store/$rules.rs"
done

cat > "$new/SOURCE.md" <<END
# Source

Copied unchanged by \`tools/vendor.sh\` from FinalTools (<https://github.com/finalseries/FinalTools>), commit
\`$commit\` ($(git -C "$from" show -s --format=%cs "$commit")):

$(printf -- '- `crates/%s`: `Cargo.toml` and `src/`.\n' "${crates[@]}")
- \`crates/ft-plugin-store/src/zip.rs\`, \`page.rs\` and \`news.rs\`, for \`ft-store\`.

A plug-in depends on \`ft-plugin-guest\`, and through it on \`ft-plugin-core\`. \`ft-plugin-host\`, \`ft-common\` and \`ft-win-common\` run the
plug-ins in tests; nothing that ships has them in it.

When FinalTools changes one of them, run the script again. Do not edit the copies.
END

rm -rf vendor
mv "$new" vendor
