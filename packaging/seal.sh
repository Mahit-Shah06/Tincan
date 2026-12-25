#!/bin/sh
set -eu

if [ $# -lt 3 ]; then
    echo "usage: $0 <version> <key.pem> <file>... > tincan.seal" >&2
    exit 1
fi
version=$1
key=$2
shift 2

work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
echo "tincan $version" >"$work/body"
for file; do
    hash=$(sha256sum <"$file")
    echo "${hash%% *}  $(basename "$file")" >>"$work/body"
done
openssl pkeyutl -sign -rawin -inkey "$key" -in "$work/body" -out "$work/signature"
od -An -tx1 -v "$work/signature" | tr -d ' \n'
echo
cat "$work/body"
