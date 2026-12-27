#!/usr/bin/env bash
# Starts the voice of Live calls from a CresoEdit folder and checks that it finds its files.
#
# Usage: scripts/check-windows-voice.sh <folder with cresoedit-voice.exe>
set -euo pipefail

if [ "$#" -ne 1 ]; then
    echo "usage: $0 <folder with cresoedit-voice.exe>" >&2
    exit 2
fi
# An unknown device makes it list the ones it found. The processor is always there, unless a file
# next to the program is missing. It runs in another folder, because it also looks in that one.
voice="$(cd "$1" && pwd)/cresoedit-voice.exe"
cd /
devices="$("$voice" --model - --codec - --device none 2>&1 || true)"
if ! grep -q 'Available:.* CPU' <<<"$devices"; then
    echo "The voice of Live calls does not start from $1:" >&2
    echo "$devices" >&2
    exit 1
fi
