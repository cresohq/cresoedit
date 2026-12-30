#!/usr/bin/env bash
# Takes the App Store screenshots of the app for the iPhone and iPad, in the simulator and without opening a window.
# They show only the demo: the script writes the state that the app itself saves (the demo computer
# and the open screen) and starts the app, so the app needs no code for it.
#
#   scripts/ios-screenshots.sh [<folder>]     default: target/ios-screenshots
#
# Needs Xcode with an iOS simulator. The simulators are made for this run and deleted afterwards.
# Apple's sizes: https://developer.apple.com/help/app-store-connect/reference/app-information/screenshot-specifications
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
BUILD_DIR="$ROOT_DIR/target/ios-screenshots-build"
OUT_DIR="${1:-$ROOT_DIR/target/ios-screenshots}"
APP="$BUILD_DIR/Build/Products/Release-iphonesimulator/CresoEdit.app"
APP_ID="dev.creso.edit"
BOOT_LIMIT_SECS=240
# Name for the files, device, size in pixels. The first and the last are required; Apple scales the
# second one for larger phones without a size of their own, and the last one for smaller iPads.
DEVICES=(
    "6.3 iPhone-17-Pro 1206x2622"
    "6.9 iPhone-17-Pro-Max 1320x2868"
    "13 iPad-Pro-13-inch-M5-12GB 2064x2752"
)
# Name for the files, tab, open chat, theme. Names as in DemoContent.kt and ComputerSession.kt. The
# iPad shows a chat next to every tab; without one it takes this:
TABLET_CHAT="dark"
SCENES=(
    "1-approve Chats upload dark"
    "2-chats Chats - dark"
    "3-plan Chats plan light"
    "4-git Git - dark"
    "5-pilot Pilot - light"
)

fail() {
    echo "error: $*" >&2
    exit 1
}

[ "$(uname -s)" = Darwin ] || fail "the iPhone simulator needs a Mac with Xcode."

SIMULATORS=()
clean_up() {
    local simulator
    for simulator in ${SIMULATORS[@]+"${SIMULATORS[@]}"}; do
        xcrun simctl shutdown "$simulator" >/dev/null 2>&1 || true
        xcrun simctl delete "$simulator" >/dev/null 2>&1 || true
    done
}
trap clean_up EXIT

# The settings file of the app (Stores.kt) for one scene: every value in it is a text.
write_state() {
    local file="$1" tab="$2" chat="$3"
    mkdir -p "$(dirname "$file")"
    TAB="$tab" CHAT="$chat" python3 -I - "$file" <<'PYTHON'
import json, os, sys, time

chat = os.environ["CHAT"]
place = {"saved_at": int(time.time()), "workspace": "demo-shop", "tab": os.environ["TAB"]}
if chat != "-":
    place["chat"] = {"workspace": "demo-shop", "chat": chat}
settings = {
    "computers": json.dumps([{"id": "demo", "address": "demo://creso", "host_name": "Demo Computer"}]),
    "selected_computer": "demo",
    "place.demo": json.dumps(place),
    "theme_mode": "System",
}
with open(sys.argv[1], "w", encoding="utf-8") as file:
    json.dump(settings, file)
PYTHON
}

# On a busy Mac a simulator sometimes never finishes starting. Started again, it needs a few seconds.
boot() {
    local simulator="$1" waiting
    for _ in 1 2 3; do
        xcrun simctl bootstatus "$simulator" -b >/dev/null &
        waiting="$!"
        for _ in $(seq 1 "$BOOT_LIMIT_SECS"); do
            kill -0 "$waiting" 2>/dev/null || break
            sleep 1
        done
        if kill "$waiting" 2>/dev/null; then
            echo "A simulator did not start in $BOOT_LIMIT_SECS seconds; trying again."
        elif wait "$waiting"; then
            return 0
        fi
        xcrun simctl shutdown "$simulator" >/dev/null 2>&1 || true
    done
    fail "a simulator did not start."
}

# Changing the appearance can crash the Home Screen of a simulator (seen on the iPad). It comes back by
# itself, but without the status bar of the pictures.
launch() {
    local simulator="$1" tries=1
    until xcrun simctl launch "$simulator" "$APP_ID" >/dev/null; do
        [ "$tries" -lt 5 ] || fail "the app did not start in the simulator."
        tries=$((tries + 1))
        sleep 5
    done
    # The real time, because the demo's messages are a few minutes old.
    xcrun simctl status_bar "$simulator" override --time "$(date +%H:%M)" --batteryState discharging --batteryLevel 100 \
        --dataNetwork wifi --wifiMode active --wifiBars 3 --cellularMode active --cellularBars 4 --operatorName ''
}

# Waits until three pictures in a row are the same, so nothing is still loading or moving.
take_picture() {
    local simulator="$1" picture="$2" last="" now same=1
    for _ in $(seq 1 40); do
        sleep 1
        xcrun simctl io "$simulator" screenshot --type=png --mask=ignored "$picture" >/dev/null 2>&1
        now="$(shasum "$picture" | cut -d' ' -f1)"
        if [ "$now" = "$last" ]; then same=$((same + 1)); else same=1; fi
        [ "$same" -lt 3 ] || return 0
        last="$now"
    done
    fail "the screen for $(basename "$picture") never came to rest."
}

photograph() {
    local label="$1" simulator="$2" size="$3" scene name tab chat theme data picture
    boot "$simulator"
    xcrun simctl install "$simulator" "$APP"
    data="$(xcrun simctl get_app_container "$simulator" "$APP_ID" data)"
    for scene in "${SCENES[@]}"; do
        read -r name tab chat theme <<<"$scene"
        if [ "$label" = 13 ] && [ "$chat" = - ]; then chat="$TABLET_CHAT"; fi
        picture="$OUT_DIR/$label-$name.png"
        xcrun simctl terminate "$simulator" "$APP_ID" >/dev/null 2>&1 || true
        write_state "$data/Library/Application Support/NotInBackups/settings.json" "$tab" "$chat"
        xcrun simctl ui "$simulator" appearance "$theme"
        launch "$simulator"
        take_picture "$simulator" "$picture"
        # App Store Connect refuses pictures with an alpha channel; JPEG has none.
        sips -s format jpeg -s formatOptions 95 "$picture" --out "${picture%.png}.jpg" >/dev/null
        rm -f -- "$picture"
        [ "$(sips -g pixelWidth -g pixelHeight "${picture%.png}.jpg" | awk '/pixel/ { print $2 }' | paste -sd x -)" = "$size" ] ||
            fail "$(basename "${picture%.png}.jpg") is not $size pixels large."
        echo "Took ${picture%.png}.jpg"
    done
}

echo "Building the app for the simulator."
mkdir -p "$BUILD_DIR" "$OUT_DIR"
xcodebuild build -project "$ROOT_DIR/mobile/iosApp/CresoEdit.xcodeproj" -scheme CresoEdit -configuration Release \
    -destination 'generic/platform=iOS Simulator' -derivedDataPath "$BUILD_DIR" >"$BUILD_DIR/build.log" 2>&1 ||
    fail "could not build the app; see $BUILD_DIR/build.log"

RUNTIME="$(xcrun simctl list runtimes available | sed -n 's/^iOS .* - \(com\.apple\.CoreSimulator\.SimRuntime\.iOS-[0-9-]*\)$/\1/p' | tail -1)"
[ -n "$RUNTIME" ] || fail "no iOS simulator is installed (Xcode, Settings, Components)."
rm -f -- "$OUT_DIR"/6.[39]-[0-9]-*.jpg "$OUT_DIR"/13-[0-9]-*.jpg
# All devices at the same time.
JOBS=()
for device in "${DEVICES[@]}"; do
    read -r label type size <<<"$device"
    simulator="$(xcrun simctl create "CresoEdit screenshots $label" "com.apple.CoreSimulator.SimDeviceType.$type" "$RUNTIME")"
    SIMULATORS+=("$simulator")
    # The simulators belong to this shell, which removes them.
    (trap - EXIT; photograph "$label" "$simulator" "$size") &
    JOBS+=("$!")
done
for job in "${JOBS[@]}"; do wait "$job" || fail "not every screenshot could be taken."; done
echo "All screenshots are in $OUT_DIR"
