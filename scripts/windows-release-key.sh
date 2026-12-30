#!/usr/bin/env bash
# The key that signs the Windows setup program and `cresocli` for their updates. Runs on the maintainer's Mac:
# the encrypted secret key lives in a folder of the user, its password in the login Keychain.
#
#   scripts/windows-release-key.sh create          Make the key once and print the public key
#   scripts/windows-release-key.sh sign <file>     Write <file>.minisig and check it with the
#                                                  key pinned in this checkout
#
# See docs/releasing.md, "Signed Windows updates".
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
KEY_DIR="${CRESO_WINDOWS_KEY_DIR:-$HOME/Library/Application Support/cresoedit-release}"
KEY="$KEY_DIR/windows-release.key"
ACCOUNT="cresoedit"
SERVICE="cresoedit-windows-release-key"
# A test names its own Keychain file; otherwise macOS uses the login Keychain.
KEYCHAIN=()
if [ -n "${CRESO_WINDOWS_KEYCHAIN:-}" ]; then KEYCHAIN=("$CRESO_WINDOWS_KEYCHAIN"); fi

usage() {
    echo "usage: $0 create | sign <file>" >&2
    exit 2
}

if [ "$(uname -s)" != Darwin ]; then
    echo "The Windows release key is kept on the maintainer's Mac." >&2
    exit 1
fi

# Built before the password is in the environment, so no build script ever sees it.
build_tool() {
    local target_dir
    cargo build --locked --quiet --manifest-path "$ROOT_DIR/Cargo.toml" -p creso-update --example sign_setup
    target_dir="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$ROOT_DIR/Cargo.toml" \
        | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
    TOOL="$target_dir/debug/examples/sign_setup"
    [ -x "$TOOL" ] || { echo "Could not build the signing tool." >&2; exit 1; }
}

read_password() {
    security find-generic-password -a "$ACCOUNT" -s "$SERVICE" -w ${KEYCHAIN[@]+"${KEYCHAIN[@]}"}
}

create() {
    if [ -e "$KEY" ] || read_password >/dev/null 2>&1; then
        echo "A Windows release key already exists ($KEY or the Keychain entry $SERVICE)." >&2
        echo "Installed copies trust only that key: replacing it cuts them off from updates." >&2
        exit 1
    fi
    build_tool
    local password again hex
    echo "Choose a password for the key and save it in your password manager first."
    read -rsp "Password (at least 12 characters): " password; echo
    read -rsp "Again: " again; echo
    if [ "$password" != "$again" ]; then echo "The passwords differ." >&2; exit 1; fi
    if [ "${#password}" -lt 12 ]; then echo "The password is too short." >&2; exit 1; fi
    # `security -w` prints anything but ASCII as hex, which would not open the key again.
    if LC_ALL=C grep -q '[^ -~]' <<<"$password"; then
        echo "Use only plain ASCII characters (no umlauts)." >&2
        exit 1
    fi
    (umask 077 && mkdir -p "$KEY_DIR")
    CRESO_SIGNING_PASSWORD="$password" "$TOOL" create-key "$KEY_DIR" >/dev/null
    # On standard input and as hex: the password never shows up in the process list.
    hex="$(printf '%s' "$password" | xxd -p | tr -d '\n')"
    printf 'add-generic-password -a %s -s %s -X %s "%s"\n' "$ACCOUNT" "$SERVICE" "$hex" \
        "${CRESO_WINDOWS_KEYCHAIN:-$(security default-keychain | sed 's/^ *"//; s/"$//')}" | security -i || true
    # Reading it back decides, whatever `security` reported.
    if [ "$(read_password 2>/dev/null)" != "$password" ]; then
        # Nobody has seen this key yet, so starting over is safe.
        rm -f -- "$KEY" "$KEY_DIR/windows-release.pub"
        echo "Could not store the password in the Keychain. Nothing was kept; try again." >&2
        exit 1
    fi
    # Proves that the file, the password in the Keychain, and the public key belong together.
    # Not local: the trap runs after this function has returned.
    check="$(mktemp -d)"
    trap 'rm -rf -- "$check"' EXIT
    echo "test" >"$check/test.exe"
    CRESO_SIGNING_PASSWORD="$(read_password)" "$TOOL" sign "$KEY" "$check/test.exe" >/dev/null
    "$TOOL" verify "$KEY_DIR/windows-release.pub" "$check/test.exe" >/dev/null
    cat <<MESSAGE

Done. The key works.

1. Back up this file (for example as an attachment in your password manager):
   $KEY
   Without it and its password, installed Windows copies can never update themselves again.
2. This is the public key. It is not a secret; it goes into WINDOWS_RELEASE_KEY:

$(sed -n 2p "$KEY_DIR/windows-release.pub")

MESSAGE
}

sign() {
    local setup="$1" password
    [ -f "$setup" ] || { echo "No such file: $setup" >&2; exit 1; }
    [ -f "$KEY" ] || { echo "No Windows release key in $KEY (run: $0 create)." >&2; exit 1; }
    build_tool
    password="$(read_password)" || { echo "The Keychain has no password for the key ($SERVICE)." >&2; exit 1; }
    CRESO_SIGNING_PASSWORD="$password" "$TOOL" sign "$KEY" "$setup"
    # With the key the app in this checkout trusts, so a wrong key fails here and not at users.
    "$TOOL" verify-release "$setup"
}

case "${1:-}" in
    create) [ "$#" -eq 1 ] || usage; create ;;
    sign) [ "$#" -eq 2 ] || usage; sign "$2" ;;
    *) usage ;;
esac
