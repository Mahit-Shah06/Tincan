#!/usr/bin/env bash
set -uo pipefail
app=$(realpath "$1")
peer=$(realpath "$2")
out=$3
work=$(mktemp -d)
running=()
failed=0
mkdir -p "$out"
trap 'kill $(jobs -p) 2>/dev/null; rm -rf "$work"' EXIT

person() {
    mkdir -p "$work/$1"
    head -c 32 /dev/zero | tr '\0' "$2" >"$work/$1/key"
}

peer() {
    local name=$1
    "$peer" "$work/$name" "$@" >"$out/peer-$name.log" 2>&1 &
    running+=($!)
}

open() {
    local size=$1 look=$2
    Xvfb :77 -screen 0 "${size}x24" -nolisten tcp >/dev/null 2>&1 &
    running+=($!)
    sleep 1
    DISPLAY=:77 WAYLAND_DISPLAY= TINCAN_HOME="$work/Asha" TINCAN_FRAME=own TINCAN_SIZE=$size TINCAN_LOOK=$look \
        "$app" >"$out/$look-$size.log" 2>&1 &
    window=$!
    running+=("$window")
    sleep 8
}

shoot() {
    if kill -0 "$window" 2>/dev/null; then
        DISPLAY=:77 import -window root "$out/$1.png"
    else
        echo "::error::Tincan closed on its own before $1"
        failed=1
    fi
}

act() {
    DISPLAY=:77 xdotool "$@"
    sleep 1.5
}

click() {
    act mousemove "$1" "$2" click 1
}

close() {
    kill "${running[@]}" 2>/dev/null
    wait "${running[@]}" 2>/dev/null
    running=()
}

person Asha a
person Ben b
person Chidi f
person Dilnoza d
mkdir -p "$work/Harvest photos"
for photo in 1 2 3 4 5 6; do head -c 900000 /dev/urandom >"$work/Harvest photos/$photo.jpg"; done
truncate -s 6G "$work/Village film.mkv"
printf '{"name":"Asha","downloads":"%s"}' "$work/Asha/downloads" >"$work/Asha/tincan.json"

peer Ben
peer Chidi
open 1200x800 light
shoot 01-home
peer Dilnoza Asha "The film is ready, and the photos from Sunday." "$work/Village film.mkv" "$work/Harvest photos"
sleep 6
shoot 02-someone-asks
click 915 117
sleep 1
shoot 03-talk
act type --delay 15 "Send it over!"
act key Return
shoot 04-said
act mousemove 600 500
click 200 623
sleep 1
shoot 05-saving
sleep 25
shoot 06-saved
click 40 66
shoot 07-home-connected
click 200 200
sleep 0.2
shoot 08-calling
click 40 66
shoot 09-home-two
click 40 712
act type "Harvest"
click 445 430
click 547 430
shoot 10-new-group
click 600 523
sleep 1
shoot 10-group-made
click 40 752
shoot 11-settings
close

peer Ben
peer Dilnoza Asha "Hello again"
open 390x844 dark
shoot 12-phone-home
click 115 117
sleep 1
shoot 13-phone-talk
close

peer Ben
peer Chidi
open 1200x800 dark
shoot 14-dark-home
close

grep -h "ERROR tincan\|panicked" "$out"/*.log && failed=1
exit "$failed"
