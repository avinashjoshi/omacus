#!/usr/bin/env bash
set -euo pipefail
control=$1
relay=$2
package=com.omacus.syncfixture
trap 'adb -e reverse --remove "tcp:$control" || true; adb -e reverse --remove "tcp:$relay" || true' EXIT
adb -e reverse "tcp:$control" "tcp:$control"
adb -e reverse "tcp:$relay" "tcp:$relay"
for phase in join offline retry; do
    if [[ $phase == offline ]]; then adb -e reverse --remove "tcp:$relay"; fi
    if [[ $phase == retry ]]; then adb -e reverse "tcp:$relay" "tcp:$relay"; fi
    adb -e shell am force-stop "$package"
    result=$(adb -e shell am instrument -w -r -e phase "$phase" -e control "$control" -e relay "$relay" \
        "$package/com.omacus.notebook.SyncTest")
    printf '%s\n' "$result"
    grep -q "^INSTRUMENTATION_RESULT: passed=$phase" <<< "$result"
    current=$(adb -e shell run-as "$package" sha256sum no_backup/notebook)
    if [[ $phase == join ]]; then initial=$current; fi
    test "$current" = "$initial"
done
