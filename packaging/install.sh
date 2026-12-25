#!/bin/sh
set -eu

releases=https://github.com/SpreadSheets600/Tincan/releases
archive=tincan-linux-x64.tar.gz
sealed_by=7f7e9b8628fe3cea12c239284fba3525439d62694a0b5ebc7b2050bf4b924204
oldest_glibc=2.39
data=${XDG_DATA_HOME:-$HOME/.local/share}
program=$HOME/.local/lib/tincan
commands=$HOME/.local/bin

fail() {
    echo "Tincan: $*" >&2
    exit 1
}

has() {
    command -v "$1" >/dev/null 2>&1
}

as_root() {
    if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi
}

lacks_something() {
    libraries=$(PATH="$PATH:/sbin:/usr/sbin" ldconfig -p)
    for library in libasound.so.2 libpipewire-0.3.so.0 libxkbcommon-x11.so.0 libxcb.so.1 libvulkan.so.1; do
        case $libraries in *"$library "*) ;; *) return 0 ;; esac
    done
    ls /usr/share/vulkan/icd.d/*.json /etc/vulkan/icd.d/*.json 2>/dev/null | grep -q . || return 0
    ! has openssl || ! has tar
}

get() {
    curl -fL --connect-timeout 15 --speed-limit 1000 --speed-time 20 --retry 3 "$@"
}

arch_driver() {
    case $(cat /sys/class/drm/card*/device/vendor 2>/dev/null) in
        *0x10de*) echo nvidia-utils ;;
        *0x1002*) echo vulkan-radeon ;;
        *0x8086*) echo vulkan-intel ;;
        *) echo vulkan-swrast ;;
    esac
}

get_libraries() {
    echo "Installing what Tincan needs. Your password may be asked for."
    if has apt-get; then
        as_root apt-get update
        as_root apt-get install -y libasound2t64 libpipewire-0.3-0t64 libxkbcommon-x11-0 libxcb1 libvulkan1 \
            mesa-vulkan-drivers openssl tar
    elif has dnf; then
        as_root dnf install -y alsa-lib pipewire-libs libxkbcommon-x11 libxcb vulkan-loader mesa-vulkan-drivers \
            openssl tar
    elif has pacman; then
        as_root pacman -S --needed --noconfirm alsa-lib libpipewire libxkbcommon-x11 libxcb vulkan-icd-loader \
            "$(arch_driver)" openssl tar
    elif has zypper; then
        as_root zypper --non-interactive install libasound2 libpipewire-0_3-0 libxkbcommon-x11-0 libxcb1 libvulkan1 \
            libvulkan_intel libvulkan_radeon openssl tar
    else
        fail "install ALSA, PipeWire, xkbcommon-x11, xcb, Vulkan with a driver, openssl and tar, then run this again"
    fi </dev/null
}

check_seal() {
    signature=$(head -n 1 "$work/tincan.seal")
    [ "${#signature}" = 128 ] || fail "the list of files is not from us"
    tail -n +2 "$work/tincan.seal" >"$work/list"
    from_hex "302a300506032b6570032100$sealed_by" >"$work/key"
    from_hex "$signature" >"$work/signature"
    openssl pkeyutl -verify -pubin -keyform DER -inkey "$work/key" -rawin -in "$work/list" \
        -sigfile "$work/signature" >/dev/null 2>&1 || fail "the list of files is not from us"
    [ "$(head -n 1 "$work/list")" = "tincan $version" ] || fail "the list of files is for another version"
    hash=$(sha256sum <"$work/$archive")
    grep -qxF "${hash%% *}  $archive" "$work/list" || fail "the file is not the one we made"
}

from_hex() {
    for byte in $(echo "$1" | sed 's/../& /g'); do
        printf "\\$(printf %03o "0x$byte")"
    done
}

main() {
    [ "$(uname -s) $(uname -m)" = "Linux x86_64" ] || fail "there is only a version for Linux on x86-64"
    has curl || fail "curl is missing"
    glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | cut -d ' ' -f 2)
    [ -n "$glibc" ] || fail "this system has no glibc"
    [ "$(printf '%s\n' "$oldest_glibc" "$glibc" | sort -V | head -n 1)" = "$oldest_glibc" ] ||
        fail "this system is too old: it has glibc $glibc, and Tincan needs $oldest_glibc"
    if lacks_something; then get_libraries; fi

    work=$(mktemp -d)
    trap 'rm -r "$work"' EXIT
    version=$(get -sS -I -o /dev/null -w '%{url_effective}' "$releases/latest")
    version=${version##*/v}
    echo "Getting Tincan $version"
    get --progress-bar -o "$work/$archive" "$releases/download/v$version/$archive"
    get -sS -o "$work/tincan.seal" "$releases/download/v$version/tincan.seal"
    check_seal
    tar -xzf "$work/$archive" -C "$work"

    icons=$data/icons/hicolor/scalable/apps
    mkdir -p "$program" "$commands" "$data/applications" "$icons"
    install -m 755 "$work/tincan/tincan" "$program/tincan.new"
    mv "$program/tincan.new" "$program/tincan"
    ln -sf "$program/tincan" "$commands/tincan"
    install -m 644 "$work/tincan/tincan.svg" "$icons/tincan.svg"
    sed "s|^Exec=.*|Exec=\"$program/tincan\"|" "$work/tincan/tincan.desktop" >"$data/applications/tincan.desktop"
    if has update-desktop-database; then update-desktop-database "$data/applications" || true; fi
    echo "Tincan $version is installed. Open it from your apps."
}

main
