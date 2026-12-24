#!/bin/sh
# Make sure the off-screen display exists and print its JSON description:
#   {"display":6,"x":2056,"y":1329,"width":1728,"height":1117,"scale":2,...}
# Pass --hz 120 for a new 120 Hz monitor. A running monitor always keeps
# its current mode. Its actual refresh rate is reported in the hz field.
# x/y are global points from the main display's top-left. Reuses a running
# one; starting and stopping a display makes every screen flicker, so leave
# it up between runs and stop it with tools/vdisplay/stop.sh when done.
#
# Every scripted run that opens a window must put it on this display:
#   SECANT_OFFSCREEN_DISPLAY=$(tools/vdisplay/ensure.sh | sed 's/.*"display":\([0-9]*\).*/\1/')
set -eu
root="$(cd "$(dirname "$0")/../.." && pwd -P)"
state="${HOME}/Library/Caches/secant-vdisplay.json"

if [ -f "$state" ]; then
    pid="$(sed 's/.*"pid":\([0-9]*\).*/\1/' "$state")"
    if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && ps -p "$pid" -o comm= | grep -q vdisplay; then
        cat "$state"
        exit 0
    fi
    : > "$state"
fi

if [ ! -x "$root/target/vdisplay" ] || [ "$root/tools/vdisplay/vdisplay.m" -nt "$root/target/vdisplay" ]; then
    "$root/tools/vdisplay/build.sh" >/dev/null
fi
mkdir -p "$(dirname "$state")"
log="${state%.json}.log"
nohup "$root/target/vdisplay" "$@" </dev/null > "$state" 2>"$log" &
child=$!
i=0
while [ ! -s "$state" ]; do
    i=$((i + 1))
    if ! kill -0 "$child" 2>/dev/null; then
        cat "$log" >&2
        echo "vdisplay: the helper stopped before the display became ready" >&2
        exit 3
    fi
    if [ "$i" -gt 100 ]; then
        echo "vdisplay: no display after 10 seconds; see $log" >&2
        exit 3
    fi
    sleep 0.1
done
cat "$state"
