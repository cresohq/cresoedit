#!/usr/bin/env bash
# Builds and signs the iPhone app for TestFlight and the App Store. The credentials live on the
# maintainer's Mac, outside of the repository: the App Store Connect API key, its issuer ID, and the
# team ID, all in one folder of the user.
#
#   scripts/ios-release.sh setup <AuthKey_….p8>   Store the credentials once
#   scripts/ios-release.sh credentials            Say what is missing; exit 3 when something is
#   scripts/ios-release.sh build [--unsigned]     Archive the app, check it, and sign it
#   scripts/ios-release.sh validate <app.ipa>     Let Apple check the signed app; publishes nothing
#   scripts/ios-release.sh upload <app.ipa>       Send it to App Store Connect, for TestFlight
#
# Only `validate` and `upload` send the app to Apple. `build` asks Apple for a certificate and a
# profile, after the app is built: Gradle and Xcode's build get no credentials passed. They do run as
# the user who owns the files, though, so check new Gradle plugins and libraries before a release.
# The results go to target/ios, or to the folder in CRESO_IOS_OUT.
#
# The log of a workflow is public, and Xcode's messages can name the owner of the Apple account and
# the IDs. Therefore a workflow only says where the messages are.
# See docs/releasing.md, "The iPhone app".
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/modern-python.sh
. "$ROOT_DIR/scripts/modern-python.sh"
APPLE_DIR="${CRESO_APPLE_DIR:-$HOME/Library/Application Support/cresoedit-release/apple}"
OUT_DIR="${CRESO_IOS_OUT:-$ROOT_DIR/target/ios}"
BUILD_DIR="$ROOT_DIR/target/ios-release"
RELEASES="$ROOT_DIR/mobile/iosApp/releases.txt"
MISSING_CREDENTIALS=3

usage() {
    echo "usage: $0 setup <AuthKey.p8> | credentials | build [--unsigned] | validate <app.ipa> | upload <app.ipa>" >&2
    exit 2
}

fail() {
    echo "error: $*" >&2
    exit 1
}

need_xcode() {
    [ "$(uname -s)" = Darwin ] || fail "the iPhone app needs a Mac with Xcode."
    xcodebuild -version >/dev/null 2>&1 || fail "Xcode is missing. Install it and open it once."
}

read_id() {
    [ ! -f "$1" ] || tr -d ' \r\n' <"$1"
}

# Sets KEY, KEY_ID, ISSUER_ID, and TEAM_ID. Says everything that is missing at once.
load_credentials() {
    local missing=() keys=() file
    KEY="" KEY_ID=""
    for file in "$APPLE_DIR"/AuthKey_*.p8; do
        if [ -f "$file" ]; then keys+=("$file"); fi
    done
    if [ "${#keys[@]}" -eq 1 ]; then
        KEY="${keys[0]}"
        KEY_ID="$(basename "$KEY" .p8)"
        KEY_ID="${KEY_ID#AuthKey_}"
        [[ "$KEY_ID" =~ ^[A-Z0-9]+$ ]] || missing+=("an API key with its original name (AuthKey_<key ID>.p8)")
    elif [ "${#keys[@]}" -eq 0 ]; then
        missing+=("the App Store Connect API key (AuthKey_<key ID>.p8)")
    else
        missing+=("a single API key: remove the old AuthKey_….p8")
    fi
    ISSUER_ID="$(read_id "$APPLE_DIR/issuer-id")"
    [[ "$ISSUER_ID" =~ ^[0-9a-fA-F-]{36}$ ]] || missing+=("the issuer ID of the API key (issuer-id)")
    TEAM_ID="$(read_id "$APPLE_DIR/team-id")"
    [[ "$TEAM_ID" =~ ^[A-Z0-9]{10}$ ]] || missing+=("the team ID (team-id)")
    [ "${#missing[@]}" -gt 0 ] || return 0
    echo "The Apple credentials are not complete. Missing in $APPLE_DIR:" >&2
    printf -- '- %s\n' "${missing[@]}" >&2
    echo "Run $0 setup <AuthKey.p8>; docs/releasing.md, \"The iPhone app\", says where they come from." >&2
    exit "$MISSING_CREDENTIALS"
}

setup() {
    local key="$1" name issuer team
    name="$(basename "$key")"
    [ -f "$key" ] || fail "no such file: $key"
    [[ "$name" =~ ^AuthKey_[A-Z0-9]+\.p8$ ]] || fail "keep the name Apple gave the key (AuthKey_<key ID>.p8)."
    grep -q 'BEGIN PRIVATE KEY' "$key" || fail "$name is not an App Store Connect API key."
    if [ -e "$APPLE_DIR" ] && [ -n "$(find "$APPLE_DIR" -name 'AuthKey_*.p8' ! -name "$name" 2>/dev/null)" ]; then
        fail "$APPLE_DIR has another API key. Revoke it in App Store Connect and remove its file first."
    fi
    read -rp "Issuer ID (App Store Connect, Users and Access, Integrations): " issuer
    read -rp "Team ID (developer.apple.com/account, Membership details): " team
    (
        umask 077
        mkdir -p "$APPLE_DIR"
        if ! [ "$key" -ef "$APPLE_DIR/$name" ]; then cp -- "$key" "$APPLE_DIR/$name"; fi
        chmod 600 "$APPLE_DIR/$name"
        printf '%s\n' "$issuer" >"$APPLE_DIR/issuer-id"
        printf '%s\n' "$team" >"$APPLE_DIR/team-id"
    )
    load_credentials
    echo "Stored in $APPLE_DIR. Back up the key in your password manager and delete the downloaded file:"
    echo "Apple offers it for download only once."
}

# Runs a command that has the credentials. What it prints stays in a file on this Mac; its errors are
# shown to the maintainer, but never in the public log of a workflow. The second argument is what the
# command prints when it succeeded; empty when its exit code is enough.
run_private() {
    local log="$BUILD_DIR/$1.log" success="$2" status=0
    shift 2
    (umask 077 && mkdir -p "$BUILD_DIR" && : >"$log")
    "$@" >"$log" 2>&1 || status=$?
    if [ "$status" -eq 0 ] && [ -n "$success" ] && ! grep -qF "$success" "$log"; then status=1; fi
    if [ "$status" -ne 0 ]; then
        if [ -z "${GITHUB_ACTIONS:-}" ]; then grep -iE 'error|failed|ITMS-' "$log" | head -40 >&2 || true; fi
        echo "Everything it printed is in $log" >&2
    fi
    return "$status"
}

# The commit the app is made from. `upload` accepts only the one of the release tag.
source_commit() {
    local commit
    commit="$(git -C "$ROOT_DIR" rev-parse HEAD)"
    if [ -n "$(git -C "$ROOT_DIR" status --porcelain)" ]; then commit="$commit-with-changes"; fi
    echo "$commit"
}

build() {
    local archive="$BUILD_DIR/CresoEdit.xcarchive" commit version name log="$BUILD_DIR/archive.log"
    need_xcode
    # Before the long build.
    if [ "$1" = signed ]; then load_credentials; fi
    commit="$(source_commit)"
    rm -rf -- "$archive" "$BUILD_DIR/export"
    mkdir -p "$BUILD_DIR" "$OUT_DIR"
    echo "Archiving the app. This takes a few minutes."
    if ! xcodebuild archive -project "$ROOT_DIR/mobile/iosApp/CresoEdit.xcodeproj" -scheme CresoEdit -configuration Release \
        -destination 'generic/platform=iOS' -archivePath "$archive" -derivedDataPath "$BUILD_DIR/build" \
        CODE_SIGNING_ALLOWED=NO >"$log" 2>&1; then
        grep -E '(error|e): |FAILED|went wrong' "$log" | head -40 >&2 || true
        fail "could not build the app. Everything Xcode printed is in $log"
    fi
    keep_rights "$archive/Products/Applications/CresoEdit.app"
    python3 -I "$ROOT_DIR/scripts/check-ios-app.py" "$archive/Products/Applications/CresoEdit.app"
    if [ "$1" = unsigned ]; then
        echo "Built $archive (not signed)"
        return
    fi
    version="$(plutil -extract CFBundleShortVersionString raw "$archive/Products/Applications/CresoEdit.app/Info.plist")"
    name="CresoEdit-$version-ios"
    rm -f -- "$OUT_DIR/$name.ipa" "$OUT_DIR/$name.commit"
    export_signed "$archive"
    unpack "$BUILD_DIR/export/CresoEdit.ipa"
    CRESO_APPLE_TEAM="$TEAM_ID" python3 -I "$ROOT_DIR/scripts/check-ios-app.py" --signed "$UNPACKED/Payload/CresoEdit.app"
    # Nothing appears under the final name before it is checked.
    mv -- "$BUILD_DIR/export/CresoEdit.ipa" "$OUT_DIR/$name.ipa"
    echo "$commit" >"$OUT_DIR/$name.commit"
    # For readable crash reports; App Store Connect gets them with the app.
    rm -rf -- "$BUILD_DIR/export"
    echo "Signed $OUT_DIR/$name.ipa. Nothing was sent to Apple."
}

# The archive is built without a signature, and only a signature can say what the app and its extensions
# may do (their app group, notifications): exporting keeps what it finds. "-" is no identity, so this
# needs no credentials. The extension for calls has no rights, but the app around it can only be signed
# when everything in it is.
keep_rights() {
    local part bundle group rights="$BUILD_DIR/rights.plist"
    codesign --force --sign - "$1/PlugIns/CresoEditCall.appex" >>"$BUILD_DIR/archive.log" 2>&1 ||
        fail "could not sign CresoEditCall.appex. See $BUILD_DIR/archive.log"
    # The signature of the app covers its extensions, so it comes last.
    for part in AppGroup:/PlugIns/CresoEditShare.appex AppGroup:/PlugIns/CresoNotifications.appex CresoEdit:; do
        bundle="$1${part#*:}"
        group="$(plutil -extract CresoAppGroup raw "$bundle/Info.plist")" || fail "$(basename "$bundle") names no app group."
        sed "s/\$(CRESO_APP_GROUP)/$group/" "$ROOT_DIR/mobile/iosApp/${part%%:*}.entitlements" >"$rights"
        codesign --force --sign - --generate-entitlement-der --entitlements "$rights" "$bundle" >>"$BUILD_DIR/archive.log" 2>&1 ||
            fail "could not write the rights into $(basename "$bundle"). See $BUILD_DIR/archive.log"
    done
    rm -f -- "$rights"
}

export_signed() {
    local options="$BUILD_DIR/export-options.plist"
    (umask 077 && cat >"$options" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key><string>app-store-connect</string>
	<key>destination</key><string>export</string>
	<key>signingStyle</key><string>automatic</string>
	<key>teamID</key><string>$TEAM_ID</string>
	<key>uploadSymbols</key><true/>
	<key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
PLIST
    )
    echo "Signing the app for App Store Connect."
    run_private export "" xcodebuild -exportArchive -archivePath "$1" -exportPath "$BUILD_DIR/export" \
        -exportOptionsPlist "$options" -allowProvisioningUpdates -authenticationKeyPath "$KEY" \
        -authenticationKeyID "$KEY_ID" -authenticationKeyIssuerID "$ISSUER_ID" || {
        rm -f -- "$options"
        fail "could not sign the app."
    }
    rm -f -- "$options"
}

# Sets UNPACKED, which is removed when the script ends.
unpack() {
    [ -f "$1" ] || fail "no such file: $1"
    UNPACKED="$(mktemp -d)"
    trap 'rm -rf -- "$UNPACKED"' EXIT
    ditto -x -k "$1" "$UNPACKED" || fail "$1 is not an app."
    [ -f "$UNPACKED/Payload/CresoEdit.app/Info.plist" ] || fail "$1 is not the iPhone app."
}

# altool reported errors with a successful exit in the past, and a successful upload prints an ERROR line
# about a missing resume file. Only its own verdict counts.
altool() {
    local action="$1" ipa="$2" verdict="UPLOAD SUCCEEDED with"
    if [ "$action" = validate ]; then verdict="VERIFY SUCCEEDED with"; fi
    run_private "$action" "$verdict" xcrun altool "--$action-app" -f "$ipa" -t ios \
        --api-key "$KEY_ID" --api-issuer "$ISSUER_ID" --p8-file-path "$KEY"
}

# The license of the app allows app stores only for versions whose source code is public.
check_source() {
    local commit tag="$2" tagged
    commit="$(cat "${1%.ipa}.commit" 2>/dev/null || true)"
    [ -n "$commit" ] || fail "nothing says which commit $1 is made from (${1%.ipa}.commit). Build it with $0 build."
    tagged="$(git -C "$ROOT_DIR" ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -1 | cut -f1)"
    [ -n "$tagged" ] || fail "GitHub has no tag $tag. Every version sent to Apple needs one with its source code (mobile/LICENSE)."
    [ "$commit" = "$tagged" ] || fail "the app is made from $commit, but $tag is $tagged. Build it from the tag."
}

send() {
    local action="$1" ipa="$2" version
    need_xcode
    load_credentials
    unpack "$ipa"
    version="$(plutil -extract CFBundleShortVersionString raw "$UNPACKED/Payload/CresoEdit.app/Info.plist")"
    if [ "$action" = validate ]; then
        altool validate "$ipa" || fail "Apple found problems in the app."
        echo "Apple found no problems in version $version. Nothing was uploaded."
        return
    fi
    check_source "$ipa" "mobile-v$version"
    altool upload "$ipa" || fail "could not upload the app."
    echo "Uploaded version $version. App Store Connect needs some minutes before it appears under TestFlight."
    if ! grep -qxF "$version" "$RELEASES"; then
        echo "$version" >>"$RELEASES"
        echo "Commit $RELEASES to main: from now on, changes to the iPhone app count as changes to the phone app."
    fi
}

case "${1:-}" in
    setup) [ "$#" -eq 2 ] || usage; setup "$2" ;;
    credentials) [ "$#" -eq 1 ] || usage; load_credentials; echo "The Apple credentials are complete." ;;
    build)
        case "${2:-}" in
            "") build signed ;;
            --unsigned) build unsigned ;;
            *) usage ;;
        esac
        ;;
    validate | upload) [ "$#" -eq 2 ] || usage; send "$1" "$2" ;;
    *) usage ;;
esac
