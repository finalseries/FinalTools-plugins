#!/usr/bin/env sh
# Takes the rules out of a checkout of CrystalDiskInfo and says how they differ from those in `upstream`, or with --copy puts
# them there (UPSTREAM.md). It fails when they differ.
set -eu
from=$(cd "$1" && pwd)
cd "$(dirname "$0")"
new=$(mktemp -d)
trap 'rm -rf "$new"' EXIT
show() { git -C "$from" show "HEAD:$1" | tr -d '\r'; }

git -C "$from" rev-parse HEAD > "$new/COMMIT"
for file in LICENSE.txt AtaSmart.h SPTIUtil.h SlotSpeedGetter.h NVMeInterpreter.h StorageQuery.h; do
    show "$file" > "$new/$file"
done
rules='CAtaSmart::(IsSsd[A-Za-z0-9]+|IsSamsungEnterpriseModel|CheckSsdSupport|FillSmartData|GetPowerOnHours|GetTimeUnitType)\('
# Whole functions, from their first line to the brace that is alone at the start of a line.
show AtaSmart.cpp | RULES="^[A-Z]+ $rules" awk '
    $0 ~ ENVIRON["RULES"] { on = 1 }
    on { print }
    on && /^}[ \t]*$/ { on = 0; print "" }
' > "$new/rules.inc"
# What the attributes are called, by the same names of sections as the rules give.
show "Language/Simplified Chinese.lang" | awk '
    /^\[/ { on = /^\[Smart/ }
    on && (/^\[/ || /^[0-9A-F][0-9A-F]=/) { print }
' > "$new/names.txt"

old=$(cat upstream/COMMIT 2>/dev/null || true)
changed=0
for file in LICENSE.txt AtaSmart.h SPTIUtil.h SlotSpeedGetter.h NVMeInterpreter.h StorageQuery.h rules.inc names.txt; do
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
