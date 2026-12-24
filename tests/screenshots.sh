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
    seen=$(grep -c "^seen 1200x800" "$1")
    echo "The other side saw $seen pictures of this screen in about 6 seconds"
    if [ "$seen" -lt 30 ]; then
        echo "::error::The shared screen did not arrive"
        failed=1
    fi
}

audible() {
    timeout 6 parecord --device=ear.monitor --file-format=wav "$out/heard.wav"
    local loudest
    loudest=$(ffmpeg -hide_banner -i "$out/heard.wav" -af volumedetect -f null - 2>&1 | grep -o "max_volume: [-0-9.]*" | cut -d' ' -f2)
    echo "The call is at most ${loudest:-nothing} dB loud"
    if [ -z "$loudest" ] || [ "${loudest%.*}" -lt -35 ]; then
        echo "::error::Nothing is heard on a call"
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
Xvfb :78 -screen 0 1920x1080x24 -nolisten tcp >/dev/null 2>&1 &
sleep 1
DISPLAY=:78 ffplay -v error -f lavfi -i testsrc2=size=1920x1080:rate=30 -noborder -x 1920 -y 1080 >/dev/null 2>&1 &
DISPLAY=:78 PEER_SHARES=1 peer Dilnoza Asha "The film is ready, and the photos from Sunday." "$work/Village film.mkv" "$work/Harvest photos"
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
click 1062 68
sleep 5
shoot 06-call
audible
click 820 678
sleep 2
shoot 06-screen-filled
act key Escape
sleep 1
click 1016 68
sleep 5
shoot 06-screens-both-ways
click 1016 68
sleep 1
watched "$out/peer-Dilnoza.log"
click 40 76
shoot 06-call-elsewhere
click 40 138
click 1062 68
shoot 06-call-ended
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
