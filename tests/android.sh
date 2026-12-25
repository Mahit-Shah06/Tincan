#!/usr/bin/env bash
set -uo pipefail
apk=$1
peer=$(realpath "$2")
out=$3
app=io.github.spreadsheets600.tincan
work=$(mktemp -d)
failed=0
mkdir -p "$out"
trap 'kill $(jobs -p) 2>/dev/null' EXIT

fail() {
    echo "::error::$1"
    failed=1
}

shoot() {
    adb exec-out screencap -p >"$out/$1.png"
    adb shell dumpsys activity activities | grep -E "[rR]esumedActivity" | grep -q "$app" || fail "Tincan is not on the screen for $1"
}

press() {
    local spot=""
    for _ in 1 2 3 4 5 6; do
        adb shell uiautomator dump /sdcard/view.xml >/dev/null 2>&1
        adb pull /sdcard/view.xml "$out/view.xml" >/dev/null 2>&1
        spot=$(python3 - "$out/view.xml" "$1" <<'PY'
import re
import sys
import xml.etree.ElementTree as tree

for node in tree.parse(sys.argv[1]).iter("node"):
    if sys.argv[2] in (node.get("text"), node.get("content-desc")):
        left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds")))
        print((left + right) // 2, (top + bottom) // 2)
        break
PY
        )
        [ -n "$spot" ] && break
        sleep 2
    done
    if [ -z "$spot" ]; then
        fail "There is no “$1” on the screen"
        return
    fi
    adb shell input tap $spot
    sleep 2
}

head -c 20000000 /dev/urandom >"$work/Village film.mkv"
"$peer" "$work/Ben" Ben nobody "Hello from the other side" "$work/Village film.mkv" >"$out/peer.log" 2>&1 &
adb install "$apk"
adb shell pm grant "$app" android.permission.POST_NOTIFICATIONS
adb shell settings put secure immersive_mode_confirmations confirmed
adb shell settings put global hide_error_dialogs 1
adb shell cmd uimode night no
sleep 20
adb logcat -c
adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
sleep 15
shoot 01-home
press "Username"
sleep 2
shoot 01-keyboard
adb shell input keyevent BACK
sleep 2
press "Only use this network"
shoot 01-home-alone
link=$(grep "^link " "$out/peer.log" | tail -1 | cut -d' ' -f2)
press "Friend or username"
sleep 2
shoot 02-keyboard
grep -oE '(text|content-desc)="[^"]+"' "$out/view.xml"
fold -w 8 <<<"$link" | while read -r part; do
    adb shell input text "$part" </dev/null
    sleep 1
done
sleep 2
adb shell uiautomator dump /sdcard/view.xml >/dev/null 2>&1
echo "Typed $link"
adb shell cat /sdcard/view.xml | grep -o 'text="tincan:[^"]*"'
sleep 6
shoot 03-connected
press "Write something"
sleep 2
adb shell input text "On%smy%sway"
sleep 1
shoot 04-writing
adb shell uiautomator dump /sdcard/view.xml >/dev/null 2>&1
adb pull /sdcard/view.xml "$out/view.xml" >/dev/null 2>&1
low=$(grep -oE 'content-desc="Send"[^>]*bounds="[^"]*"' "$out/view.xml" | grep -oE '[0-9]+\]"$' | tr -dc 0-9)
echo "The message box ends at ${low:-nowhere}"
[ "${low:-9999}" -lt 1750 ] || fail "The keyboard covers the message box"
adb shell input keyevent BACK
sleep 1
press "Send"
press "Save"
sleep 8
shoot 05-saved
kept=$(adb shell "sha256sum '/sdcard/Download/Tincan/Village film.mkv'" | cut -d' ' -f1)
[ "$kept" = "$(sha256sum "$work/Village film.mkv" | cut -d' ' -f1)" ] || fail "The file did not arrive whole"
adb shell content query --uri content://media/external/video/media --projection _data | tee "$out/gallery.txt"
grep -q "Download/Tincan/Village film.mkv" "$out/gallery.txt" || fail "The gallery does not show the film"
press "Call"
adb exec-out screencap -p >"$out/05-asks.png"
press "While using the app"
sleep 6
shoot 06-call
grep -q "Call {.*mine: true" "$out/peer.log" || fail "The other side is not on the call"
adb shell input keyevent HOME
sleep 40
adb shell dumpsys activity services "$app" >"$out/services.txt"
grep -q "isForeground=true" "$out/services.txt" || fail "The connection is not kept in the background"
adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
sleep 4
shoot 07-back-again
press "End the call"
press "Everyone"
sleep 2
shoot 08-home-connected
adb shell cmd uimode night yes
sleep 3
shoot 09-dark
press "Settings"
shoot 10-settings
adb logcat -d >"$out/logcat.txt"
grep -E " (tincan|AndroidRuntime|DEBUG|RustStdoutStderr) *:" "$out/logcat.txt" | grep -vE "heartbeat|safe_area" | tail -80
grep -qE "FATAL EXCEPTION|panicked|Fatal signal" "$out/logcat.txt" && fail "Tincan crashed"
grep -q '"Standing::Away\|standing: Away' "$out/peer.log" && fail "The connection was lost on the way"
exit $failed
