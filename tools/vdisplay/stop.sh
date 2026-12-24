#!/bin/sh
# Remove the off-screen display started by ensure.sh.
set -eu
state="${HOME}/Library/Caches/secant-vdisplay.json"
[ -s "$state" ] || { echo "vdisplay: not running"; exit 0; }
pid="$(sed 's/.*"pid":\([0-9]*\).*/\1/' "$state")"
if [ -n "$pid" ] && ps -p "$pid" -o comm= 2>/dev/null | grep -q vdisplay; then
    kill "$pid"
    echo "vdisplay: stopped"
fi
: > "$state"
