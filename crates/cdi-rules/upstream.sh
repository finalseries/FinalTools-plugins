#!/usr/bin/env sh
# Takes the rules out of a checkout of CrystalDiskInfo and says how they differ from those in `upstream`, or with --copy puts
# them there (UPSTREAM.md). It fails when they differ.
set -eu
from=$(cd "$1" && pwd)
cd "$(dirname "$0")"
new=$(mktemp -d)
raw=$(mktemp -d)
trap 'rm -rf "$new" "$raw"' EXIT
# Not in a pipe: there nobody would hear that the file is no longer there.
take() {
    git -C "$from" show "HEAD:$1" > "$raw/given"
    tr -d '\r' < "$raw/given" > "$2"
}

git -C "$from" rev-parse HEAD > "$new/COMMIT"
for file in LICENSE.txt AtaSmart.h SPTIUtil.h SlotSpeedGetter.h NVMeInterpreter.h StorageQuery.h; do
    take "$file" "$new/$file"
done
rules='CAtaSmart::(IsSsd[A-Za-z0-9]+|IsSamsungEnterpriseModel|CheckSsdSupport|FillSmartData|GetPowerOnHours|GetTimeUnitType)\('
# Whole functions, from their first line to the brace that is alone at the start of a line.
take AtaSmart.cpp "$raw/rules"
RULES="^[A-Z]+ $rules" awk '
    $0 ~ ENVIRON["RULES"] { on = 1 }
    on { print }
    on && /^}[ \t]*$/ { on = 0; print "" }
' "$raw/rules" > "$new/rules.inc"
# What the attributes are called, by the same names of sections as the rules give.
names() {
    take "Language/$1.lang" "$raw/names"
    awk '
        /^\[/ { on = /^\[Smart/ }
        on && (/^\[/ || /^[0-9A-F][0-9A-F]=/) { print }
    ' "$raw/names" > "$new/$2"
}
names "Simplified Chinese" names.txt
names English names-en.txt
for file in "$new"/*; do
    [ -s "$file" ] || { echo "Nothing was found for $(basename "$file")." >&2; exit 2; }
done

old=$(cat upstream/COMMIT 2>/dev/null || true)
changed=0
for file in LICENSE.txt AtaSmart.h SPTIUtil.h SlotSpeedGetter.h NVMeInterpreter.h StorageQuery.h rules.inc names.txt names-en.txt; do
    diff -u "upstream/$file" "$new/$file" || changed=1
done
if [ -n "$old" ] && git -C "$from" cat-file -e "$old" 2>/dev/null; then
    echo "The rest of AtaSmart.cpp, which is not taken, changed here since $old:"
    git -C "$from" diff -U0 "$old" HEAD -- AtaSmart.cpp | sed -n 's/^@@ [^@]*@@ */  /p' | grep -Ev "$rules" | sort | uniq -c
else
    echo "The checkout does not have ${old:-a commit from before}: what else changed cannot be told."
fi
if [ "${2:-}" = --copy ]; then
    cp "$new"/* upstream/
    exit 0
fi
exit $changed
