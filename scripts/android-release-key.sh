#!/usr/bin/env bash
# The key that signs every release of the Android app, on Google Play and on GitHub. It lives
# on the maintainer's Mac: the keystore in a folder of the user, its password in the login Keychain.
#
#   scripts/android-release-key.sh create                   Make the key once and pin its certificate
#   scripts/android-release-key.sh pin                      Write the fingerprint of the existing key again
#   scripts/android-release-key.sh sign <in> <out>          Sign an APK or a bundle for Google Play (.aab),
#                                                           check it, and write its .sha256
#
# Needs a JDK (17 or newer) and the Android build tools. For a key without the Keychain, set
# CRESO_ANDROID_KEYSTORE and CRESO_ANDROID_KEYSTORE_PASSWORD (and CRESO_ANDROID_KEY_ALIAS).
# See docs/releasing.md, "Phone app releases".
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
KEY_DIR="${CRESO_ANDROID_KEY_DIR:-$HOME/Library/Application Support/cresoedit-release}"
KEYSTORE="${CRESO_ANDROID_KEYSTORE:-$KEY_DIR/android-release.jks}"
ALIAS="${CRESO_ANDROID_KEY_ALIAS:-cresoedit}"
ACCOUNT="cresoedit"
SERVICE="cresoedit-android-release-key"
# SHA-256 of the only certificate a release may be signed with. Not a secret.
PIN_FILE="${CRESO_ANDROID_PIN_FILE:-$ROOT_DIR/mobile/release-certificate.sha256}"
# A test names its own Keychain file; otherwise macOS uses the login Keychain.
KEYCHAIN=()
if [ -n "${CRESO_ANDROID_KEYCHAIN:-}" ]; then KEYCHAIN=("$CRESO_ANDROID_KEYCHAIN"); fi

usage() {
    echo "usage: $0 create | pin | sign <in.apk|in.aab> <out>" >&2
    exit 2
}

fail() {
    echo "error: $*" >&2
    exit 1
}

# Homebrew's JDK is not linked into the system, so look for it as well.
find_java() {
    local candidate
    for candidate in "${JAVA_HOME:-}" /opt/homebrew/opt/openjdk@21 /opt/homebrew/opt/openjdk; do
        if [ -n "$candidate" ] && [ -x "$candidate/bin/keytool" ] && [ -x "$candidate/bin/java" ]; then
            JAVA="$candidate/bin/java"
            KEYTOOL="$candidate/bin/keytool"
            JARSIGNER="$candidate/bin/jarsigner"
            return
        fi
    done
    if java -version >/dev/null 2>&1 && command -v keytool >/dev/null; then
        JAVA=java
        KEYTOOL=keytool
        JARSIGNER=jarsigner
        return
    fi
    fail "no Java found. Install a JDK (on the Mac: brew install openjdk@21) or set JAVA_HOME."
}

# The newest installed one: `sort -V` is missing on older Macs, so compare the numbers.
find_apksigner() {
    local sdk jar
    for sdk in "${ANDROID_HOME:-}" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
        [ -n "$sdk" ] && [ -d "$sdk/build-tools" ] || continue
        jar="$(find "$sdk/build-tools" -name apksigner.jar -path '*/lib/*' |
            awk -F/ '{ split($(NF-2), v, "."); printf "%05d%05d%05d %s\n", v[1], v[2], v[3], $0 }' | sort | tail -1 | cut -d' ' -f2-)"
        if [ -n "$jar" ]; then
            APKSIGNER="$jar"
            return
        fi
    done
    fail "no apksigner found. Install the Android build tools (sdkmanager 'build-tools;36.0.0') or set ANDROID_HOME."
}

need_keychain() {
    [ "$(uname -s)" = Darwin ] || fail "the Android release key is kept on the maintainer's Mac."
}

keychain_password() {
    security find-generic-password -a "$ACCOUNT" -s "$SERVICE" -w ${KEYCHAIN[@]+"${KEYCHAIN[@]}"}
}

# From the environment for a key outside the Keychain.
key_password() {
    if [ -n "${CRESO_ANDROID_KEYSTORE:-}" ]; then
        [ -n "${CRESO_ANDROID_KEYSTORE_PASSWORD:-}" ] || fail "CRESO_ANDROID_KEYSTORE_PASSWORD is not set."
        printf '%s' "$CRESO_ANDROID_KEYSTORE_PASSWORD"
    else
        need_keychain
        keychain_password || fail "could not read the password of the key from the Keychain ($SERVICE)."
    fi
}

# Any answer but a clear yes or no stops: a new key must never replace the password of another one.
keychain_has_password() {
    local status=0
    security find-generic-password -a "$ACCOUNT" -s "$SERVICE" ${KEYCHAIN[@]+"${KEYCHAIN[@]}"} >/dev/null 2>&1 || status=$?
    case "$status" in
        0) return 0 ;;
        44) return 1 ;; # errSecItemNotFound
        *) fail "could not look into the Keychain (security: $status). Unlock it and try again." ;;
    esac
}

# `AB:CD:…` as keytool prints it and `abcd…` as apksigner does, both as the latter.
plain_fingerprint() {
    tr -d ': \n' | tr '[:upper:]' '[:lower:]'
}

pinned_fingerprint() {
    [ -f "$PIN_FILE" ] || return 0
    sed -e 's/#.*//' "$PIN_FILE" | plain_fingerprint
}

create() {
    need_keychain
    [ -z "${CRESO_ANDROID_KEYSTORE:-}" ] || fail "unset CRESO_ANDROID_KEYSTORE: the key is made in $KEY_DIR."
    if [ -e "$KEYSTORE" ] || keychain_has_password; then
        echo "An Android release key already exists ($KEYSTORE or the Keychain entry $SERVICE)." >&2
        echo "Installed apps only update to one signed with that key: replacing it cuts them off." >&2
        echo "To write its fingerprint to $PIN_FILE again: $0 pin" >&2
        exit 1
    fi
    [ -z "$(pinned_fingerprint)" ] || fail "$PIN_FILE already names a certificate. Restore that key from its backup instead of making a new one."
    find_java
    local password again hex fingerprint
    echo "Choose a password for the key and save it in your password manager first."
    read -rsp "Password (at least 12 characters): " password; echo
    read -rsp "Again: " again; echo
    [ "$password" = "$again" ] || fail "the passwords differ."
    [ "${#password}" -ge 12 ] || fail "the password is too short."
    # `security -w` prints anything but ASCII as hex, which would not open the key again.
    if LC_ALL=C grep -q '[^ -~]' <<<"$password"; then
        fail "use only plain ASCII characters (no umlauts)."
    fi
    hex="$(printf '%s' "$password" | od -An -v -tx1 | tr -d ' \n')"
    (umask 077 && mkdir -p "$KEY_DIR")
    # From the environment, so the password never shows up in the process list.
    (umask 077 && CRESO_ANDROID_NEW_PASSWORD="$password" "$KEYTOOL" -genkeypair -keystore "$KEYSTORE" -storetype PKCS12 \
        -alias "$ALIAS" -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=CresoEdit, O=CresoHQ" \
        -storepass:env CRESO_ANDROID_NEW_PASSWORD) || { rm -f -- "$KEYSTORE"; fail "could not make the key."; }
    printf 'add-generic-password -a %s -s %s -X %s "%s"\n' "$ACCOUNT" "$SERVICE" "$hex" \
        "${CRESO_ANDROID_KEYCHAIN:-$(security default-keychain | sed 's/^ *"//; s/"$//')}" | security -i || true
    # Opens the key with the password read back from the Keychain, whatever `security` reported.
    fingerprint="$(certificate_fingerprint "$(keychain_password 2>/dev/null || true)" || true)"
    if [ -z "$fingerprint" ]; then
        # Nobody has seen this key yet, and the Keychain had no entry before it, so starting over is safe.
        rm -f -- "$KEYSTORE"
        security delete-generic-password -a "$ACCOUNT" -s "$SERVICE" ${KEYCHAIN[@]+"${KEYCHAIN[@]}"} >/dev/null 2>&1 || true
        fail "could not store the password in the Keychain. Nothing was kept; try again."
    fi
    write_pin "$fingerprint" || fail "the key is made, but $PIN_FILE could not be written. Fix that and run: $0 pin"
    cat <<MESSAGE

Done. The key works.

1. Back up this file (for example as an attachment in your password manager):
   $KEYSTORE
   Without it and its password, nobody can ever update the installed app again.
2. Commit $PIN_FILE. It is not a secret:

$fingerprint

MESSAGE
}

write_pin() {
    printf '%s\n%s\n' \
        "# SHA-256 of the certificate that signs every release of the Android app (scripts/android-release-key.sh)." \
        "$1" >"$PIN_FILE"
}

pin() {
    local password fingerprint pinned
    [ -f "$KEYSTORE" ] || fail "no Android release key in $KEYSTORE."
    find_java
    password="$(key_password)"
    fingerprint="$(certificate_fingerprint "$password" || true)"
    [ -n "$fingerprint" ] || fail "could not open $KEYSTORE with its password."
    pinned="$(pinned_fingerprint)"
    if [ -n "$pinned" ] && [ "$pinned" != "$fingerprint" ]; then
        fail "$PIN_FILE names another certificate ($pinned) than this key ($fingerprint). Restore the right key."
    fi
    write_pin "$fingerprint"
    echo "$PIN_FILE names $fingerprint"
}

certificate_fingerprint() {
    CRESO_ANDROID_READ_PASSWORD="$1" "$KEYTOOL" -list -v -keystore "$KEYSTORE" -alias "$ALIAS" \
        -storepass:env CRESO_ANDROID_READ_PASSWORD 2>/dev/null | sed -n 's/^.*SHA256: *//p' | head -1 | plain_fingerprint
}

# An APK carries the signature Android checks. A bundle is signed like a Java archive, which tells
# Google Play who uploaded it; `apksigner` cannot verify one. English, because the answer is read.
sign_file() {
    case "$1" in
        *.aab) "$JARSIGNER" -J-Duser.language=en -keystore "$KEYSTORE" -storepass:env CRESO_ANDROID_SIGNING_PASSWORD \
            -sigalg SHA256withRSA -digestalg SHA-256 -signedjar "$2" "$1" "$ALIAS" >/dev/null ;;
        *) "$JAVA" -jar "$APKSIGNER" sign --ks "$KEYSTORE" --ks-key-alias "$ALIAS" \
            --ks-pass env:CRESO_ANDROID_SIGNING_PASSWORD --key-pass env:CRESO_ANDROID_SIGNING_PASSWORD \
            --v4-signing-enabled false --out "$2" "$1" ;;
    esac
}

# The certificates that signed the file `$2`, which has the kind of `$1`. Nothing when it does not verify.
signers_of() {
    case "$1" in
        *.aab)
            "$JARSIGNER" -J-Duser.language=en -verify "$2" | grep -q '^jar verified' || return 0
            "$KEYTOOL" -J-Duser.language=en -printcert -jarfile "$2" | sed -n 's/^.*SHA256: *//p' | tr -d ':' ;;
        *) "$JAVA" -jar "$APKSIGNER" verify --print-certs "$2" | sed -n 's/^.*certificate SHA-256 digest: *//p' ;;
    esac | tr '[:upper:]' '[:lower:]' | sort -u
}

sign() {
    local input="$1" output="$2" pinned password signers partial
    case "$input" in
        *.apk | *.aab) [ "${input##*.}" = "${output##*.}" ] || fail "$input and $output are different kinds of files." ;;
        *) fail "expected an .apk or .aab file: $input" ;;
    esac
    [ -f "$input" ] || fail "no such file: $input"
    pinned="$(pinned_fingerprint)"
    [[ "$pinned" =~ ^[0-9a-f]{64}$ ]] ||
        fail "$PIN_FILE names no certificate yet. Make the key on the maintainer's Mac ($0 create) and commit that file."
    [ -f "$KEYSTORE" ] || fail "no Android release key in $KEYSTORE. Restore it from its backup (docs/releasing.md)."
    find_java
    case "$input" in *.apk) find_apksigner ;; esac
    password="$(key_password)"
    # Nothing appears under the final name before it is checked.
    partial="$output.partial"
    rm -f -- "$output" "$output.sha256" "$partial"
    if ! (export CRESO_ANDROID_SIGNING_PASSWORD="$password" && sign_file "$input" "$partial"); then
        rm -f -- "$partial"
        fail "could not sign $input."
    fi
    signers="$(signers_of "$input" "$partial")" || true
    if [ "$signers" != "$pinned" ]; then
        rm -f -- "$partial"
        fail "$(basename "$output") is not signed with the pinned certificate ($PIN_FILE), but with: ${signers:-none}"
    fi
    mv -- "$partial" "$output"
    (cd "$(dirname "$output")" && name="$(basename "$output")" &&
        if command -v sha256sum >/dev/null; then sha256sum "$name"; else shasum -a 256 "$name"; fi >"$name.sha256")
    echo "Signed $output"
}

case "${1:-}" in
    create) [ "$#" -eq 1 ] || usage; create ;;
    pin) [ "$#" -eq 1 ] || usage; pin ;;
    sign) [ "$#" -eq 3 ] || usage; sign "$2" "$3" ;;
    *) usage ;;
esac
