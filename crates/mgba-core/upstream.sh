#!/usr/bin/env sh
# Compares `upstream` with what a checkout of mGBA has in its commit, or with --copy takes the same files from there again
# (UPSTREAM.md).
set -eu
from=$(cd "$1" && pwd)
cd "$(dirname "$0")/upstream"
changed=0
for file in $(find . -type f | sed 's#^\./##' | sort); do
    if [ "${2:-}" = --copy ]; then
        git -C "$from" cat-file blob "HEAD:$file" > "$file"
    elif [ "$(git -C "$from" rev-parse "HEAD:$file")" != "$(git hash-object --no-filters "$file")" ]; then
        echo "$file is not the one of $from"
        changed=1
    fi
done
exit $changed
