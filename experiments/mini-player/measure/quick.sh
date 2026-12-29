#!/bin/sh
# quick.sh <seconds> <program> [arguments]: starts it with the songs, and lists its threads.
seconds=$1; program=$2; shift 2
here=$(dirname "$0")
"$program" "$@" "$here/../songs/1.m4a" "$here/../songs/2.m4a" "$here/../songs/3.m4a" &
sleep 1
pid=$(tasklist //FI "IMAGENAME eq $(basename "$program")" //FO CSV //NH | head -1 | cut -d'"' -f4)
"$here/../target/measure.exe" "$pid" 0.1 mute > /dev/null
sleep 6
"$here/../target/measure.exe" "$pid" "$seconds" mute threads
taskkill //PID "$pid" //F > /dev/null
