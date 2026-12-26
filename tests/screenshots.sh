#!/usr/bin/env bash
set -uo pipefail
app=$(realpath "$1")
peer=$(realpath "$2")
out=$3
work=$(mktemp -d)
running=()
failed=0

sound() {
    pulseaudio --start --exit-idle-time=-1
    pactl load-module module-null-sink sink_name=mouth rate=48000
    pactl load-module module-null-sink sink_name=ear rate=48000
    pactl set-default-source mouth.monitor
    pactl set-default-sink ear
    espeak-ng -w "$work/speech.wav" "The harvest was good this year, and everyone came to see the film. Can you hear me well?"
    while true; do paplay --device=mouth "$work/speech.wav"; done &
}

watched() {
    local seen
    seen=$(grep -c "^seen " "$1")
    echo "The other side saw $seen pictures of this screen in about 6 seconds"
    echo "All sizes that arrived:" && grep "^seen" "$1" | cut -d' ' -f2 | uniq -c
    if [ "$seen" -lt 30 ]; then
        echo "::error::The shared screen did not arrive"
        failed=1
    fi
}

audible() {
    timeout 6 parecord --device=ear.monitor --file-format=wav "$out/$1.wav"
    local loudest
    loudest=$(ffmpeg -hide_banner -i "$out/$1.wav" -af volumedetect -f null - 2>&1 | grep -o "max_volume: [-0-9.]*" | cut -d' ' -f2)
    echo "$2 is at most ${loudest:-nothing} dB loud"
    if [ -z "$loudest" ] || [ "${loudest%.*}" -lt -35 ]; then
        echo "::error::Nothing is heard: $2"
        failed=1
    fi
}
mkdir -p "$out"
sound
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
    for _ in $(seq 40); do
        [ "$(DISPLAY=:77 import -window root -format %k info:)" -gt 1 ] && break
        sleep 1
    done
    sleep 7
    DISPLAY=:77 xdotool search --onlyvisible --name Tincan windowfocus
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
open 1200x800 light
shoot 00-account
if [ -n "${TINCAN_SERVER:-}" ]; then
    act type --delay 15 "asha_$(date +%s)"
    act key Return
    act type --delay 15 "biscuits in a tin"
    shoot 00-account-typed
    act key Return
    sleep 10
    shoot 00-logged-in
    click 376 730
    shoot 00-settings
    grep -q '"username": "asha_' "$work/Asha/tincan.json" || {
        echo "::error::The account was not made"
        failed=1
    }
fi
close
unset TINCAN_SERVER
printf '{"name":"Asha","greeted":true,"asks_first":true,"downloads":"%s"}' "$work/Asha/downloads" >"$work/Asha/tincan.json"

peer Ben
peer Chidi
open 1200x800 light
shoot 01-home
Xvfb :78 -screen 0 1920x1080x24 -nolisten tcp >/dev/null 2>&1 &
sleep 1
DISPLAY=:78 ffplay -v error -f lavfi -i testsrc2=size=1920x1080:rate=30 -noborder -x 1920 -y 1080 >/dev/null 2>&1 &
DISPLAY=:78 PEER_SHARES=1 peer Dilnoza Asha "The film is ready, and the photos from Sunday." "$work/Village film.mkv" "$work/Harvest photos"
sleep 6
shoot 02-someone-asks
click 957 121
sleep 1
shoot 03-talk
act type --delay 15 "Send it over!"
act key Return
shoot 04-said
click 1118 68
act mousemove 600 500
click 345 577
sleep 1
shoot 05-saving
click 598 552
shoot 05-paused
click 598 552
sleep 25
shoot 06-saved
click 1166 68
shoot 06-details
act key Escape
click 1118 68
sleep 5
shoot 06-call
audible heard "The call"
click 1114 142
sleep 2
printf 'Look at the left side, that is our field!' >"$work/say" && mv "$work/say" "$work/Dilnoza/say"
sleep 1.5
shoot 06-screen-filled
act key Escape
sleep 1
click 1023 142
sleep 3
shoot 06-share-choices
click 480 430
sleep 5
shoot 06-screens-both-ways
click 1022 142
sleep 1
watched "$out/peer-Dilnoza.log"
click 38 68
shoot 06-call-elsewhere
click 735 77
shoot 07-home-connected
click 372 180
shoot 08-not-connected
click 724 160
sleep 2
shoot 08-connected
click 1144 747
sleep 5
shoot 08-recording
click 1144 747
click 640 747
act type --delay 15 "The songs from Sunday are here:"
act key shift+Return
act type --delay 15 "https://example.org/harvest/songs"
shoot 08-two-lines
act key Return
sleep 1
shoot 08-voice-and-link
click 803 573
audible voice-message "The voice message"
click 1012 76
act type --delay 15 "songs"
sleep 1
shoot 08-search
act key Escape
click 1070 68
sleep 0.2
shoot 08-calling
click 1160 267
click 286 68
shoot 09-home-two
click 793 730
act type "Harvest"
click 427 415
click 528 415
shoot 10-new-group
click 602 526
sleep 1
shoot 10-group-made
click 286 68
click 390 730
shoot 11-settings
close

peer Ben
peer Dilnoza Asha "Hello again"
open 390x844 dark
shoot 12-phone-home
click 89 175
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
