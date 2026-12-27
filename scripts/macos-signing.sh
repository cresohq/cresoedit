#!/usr/bin/env bash
# Shared macOS Developer ID code-signing, notarization, and preflight helpers.
# Source this file for helper functions, or run it directly:
#   ./scripts/macos-signing.sh check
#   ./scripts/macos-signing.sh sign-app <path/to/CresoEdit.app> [identity]
#   ./scripts/macos-signing.sh notarize-app <path/to/CresoEdit.app> [notary-profile]
#   ./scripts/macos-signing.sh verify-app <path/to/CresoEdit.app>

CRESO_SIGNING_SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRESO_SIGNING_ROOT_DIR="$(cd "${CRESO_SIGNING_SCRIPT_DIR}/.." && pwd)"
CRESO_DEFAULT_ENTITLEMENTS="${CRESO_SIGNING_ROOT_DIR}/crates/creso-app/assets/entitlements.plist"
CRESO_DEFAULT_NOTARY_PROFILE="cresoedit-notary"

signing_fail() {
    echo "ERROR: $*" >&2
    return 1
}

# Resolves a Developer ID Application signing identity from CRESO_CODESIGN_IDENTITY
# or auto-detects a single Developer ID Application certificate in the macOS Keychain.
# Prints the identity (SHA-1 hash when auto-detected, or the configured value) to stdout.
resolve_codesign_identity() {
    local requested="${1:-${CRESO_CODESIGN_IDENTITY:-}}"
    local all_identities
    all_identities="$(security find-identity -v -p codesigning 2>/dev/null || true)"

    if [[ -n "$requested" ]]; then
        if [[ "$requested" == "-" ]]; then
            printf '%s\n' "-"
            return 0
        fi
        if ! grep -Fq "$requested" <<< "$all_identities"; then
            signing_fail "Code signing identity not found in Keychain: $requested
Run 'security find-identity -v -p codesigning' to list valid identities."
            return 1
        fi
        printf '%s\n' "$requested"
        return 0
    fi

    local matches=()
    local line
    while IFS= read -r line; do
        [[ -n "$line" ]] && matches+=("$line")
    done < <(grep -F '"Developer ID Application:' <<< "$all_identities" || true)

    if [[ ${#matches[@]} -eq 0 ]]; then
        signing_fail "No valid 'Developer ID Application' certificate found in Keychain.
Install your Developer ID Application certificate first (see docs/macos-signing.md),
or set CRESO_CODESIGN_IDENTITY explicitly."
        return 1
    fi

    if [[ ${#matches[@]} -gt 1 ]]; then
        {
            echo "ERROR: Multiple 'Developer ID Application' certificates found in Keychain:"
            printf '  %s\n' "${matches[@]}"
            echo "Set CRESO_CODESIGN_IDENTITY to the SHA-1 hash or full name you want to use."
        } >&2
        return 1
    fi

    local sha1 label
    sha1="$(awk '{print $2}' <<< "${matches[0]}")"
    label="$(sed -E 's/^[^"]*"([^"]+)".*$/\1/' <<< "${matches[0]}")"
    echo "==> Using signing identity: ${label} (${sha1})" >&2
    printf '%s\n' "$sha1"
}

# Signs a standalone Mach-O binary (such as a bundled native add-on executable).
sign_macho_binary() {
    local binary_path="$1"
    local identity="$2"
    local identifier="${3:-}"

    [[ -f "$binary_path" ]] || {
        signing_fail "Binary not found for signing: $binary_path"
        return 1
    }

    if [[ "$identity" == "-" ]]; then
        codesign --force --sign - "$binary_path" >&2
    else
        local args=(--force --sign "$identity" --options runtime --timestamp)
        if [[ -n "$identifier" ]]; then
            args+=(--identifier "$identifier")
        fi
        codesign "${args[@]}" "$binary_path" >&2
    fi
    codesign --verify --strict "$binary_path" >&2
}

# Signs Contents/Helpers/sparkle.app inside-out (without deprecated --deep).
sign_sparkle_app() {
    local sparkle_app="$1"
    local identity="$2"

    [[ -d "$sparkle_app" ]] || {
        signing_fail "Sparkle app bundle not found: $sparkle_app"
        return 1
    }

    local framework_ver="${sparkle_app}/Contents/Frameworks/Sparkle.framework/Versions/B"
    local sign_flags=(--force --sign "$identity")
    if [[ "$identity" != "-" ]]; then
        sign_flags+=(--options runtime --timestamp)
    fi

    # 1. Nested XPC services inside Sparkle.framework
    local xpc
    if [[ -d "${framework_ver}/XPCServices" ]]; then
        for xpc in "${framework_ver}/XPCServices/"*.xpc; do
            [[ -d "$xpc" ]] || continue
            codesign "${sign_flags[@]}" "$xpc"
        done
    fi

    # 2. Updater helper app and Autoupdate binary inside Sparkle.framework
    if [[ -d "${framework_ver}/Updater.app" ]]; then
        codesign "${sign_flags[@]}" "${framework_ver}/Updater.app"
    fi
    if [[ -f "${framework_ver}/Autoupdate" ]]; then
        codesign "${sign_flags[@]}" "${framework_ver}/Autoupdate"
    fi

    # 3. Sparkle.framework itself
    if [[ -d "${sparkle_app}/Contents/Frameworks/Sparkle.framework" ]]; then
        codesign "${sign_flags[@]}" "${sparkle_app}/Contents/Frameworks/Sparkle.framework"
    fi

    # 4. Outer sparkle.app CLI wrapper
    codesign "${sign_flags[@]}" "$sparkle_app"
    codesign --verify --deep --strict "$sparkle_app"
}

# Signs CresoEdit.app (inside-out) and verifies the resulting signature.
sign_app_bundle() {
    local app_bundle="$1"
    local identity="$2"
    local entitlements="${3:-${CRESO_DEFAULT_ENTITLEMENTS}}"

    [[ -d "$app_bundle" ]] || {
        signing_fail "App bundle not found: $app_bundle"
        return 1
    }

    if [[ -d "${app_bundle}/Contents/Helpers/sparkle.app" ]]; then
        echo "==> Signing embedded Sparkle helper..."
        sign_sparkle_app "${app_bundle}/Contents/Helpers/sparkle.app" "$identity"
    fi

    if [[ -f "${app_bundle}/Contents/MacOS/cresoedit-voice" ]]; then
        echo "==> Signing the voice of Live calls..."
        sign_macho_binary "${app_bundle}/Contents/MacOS/cresoedit-voice" "$identity" dev.cresoedit.voice
    fi

    if [[ "$identity" == "-" ]]; then
        echo "==> Ad-hoc signing ${app_bundle}..."
        codesign --force --sign - "$app_bundle"
    else
        [[ -f "$entitlements" ]] || {
            signing_fail "Entitlements file not found: $entitlements"
            return 1
        }
        plutil -lint "$entitlements" >/dev/null
        echo "==> Signing ${app_bundle} with Developer ID + Hardened Runtime..."
        codesign --force --sign "$identity" --options runtime --timestamp \
            --entitlements "$entitlements" "$app_bundle"
    fi

    verify_app_signature "$app_bundle" "$identity"
}

# Verifies code signature (and Hardened Runtime + timestamp for Developer ID).
verify_app_signature() {
    local app_bundle="$1"
    local identity="${2:-}"

    codesign --verify --deep --strict --verbose=2 "$app_bundle"

    if [[ -n "$identity" && "$identity" != "-" ]]; then
        local details
        details="$(codesign -dvv "$app_bundle" 2>&1)"
        grep -Fq "Authority=Developer ID Application:" <<< "$details" || {
            signing_fail "Expected Developer ID Application authority on $app_bundle"
            return 1
        }
        grep -Eq "flags=.*runtime" <<< "$details" || {
            signing_fail "Expected Hardened Runtime flag on $app_bundle"
            return 1
        }
        grep -Fq "Timestamp=" <<< "$details" || {
            signing_fail "Expected secure timestamp on $app_bundle"
            return 1
        }
    fi
}

# Verifies that the configured notarytool Keychain profile exists and works.
check_notary_profile() {
    local profile="${1:-${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}}"
    command -v xcrun >/dev/null || {
        signing_fail "xcrun is required (install Xcode Command Line Tools)."
        return 1
    }
    local output
    if ! output="$(xcrun notarytool history --keychain-profile "$profile" 2>&1)"; then
        if grep -q "keychainLocked" <<< "$output"; then
            signing_fail "The Keychain holding notary profile '${profile}' is locked for this process.
notarytool: $(head -n 1 <<< "$output")
On the release runner, its LaunchAgent must not set SessionCreate (see docs/releasing.md)."
            return 1
        fi
        signing_fail "Notarization Keychain profile '${profile}' is missing or invalid.
notarytool: $(head -n 1 <<< "$output")
Store your credentials with:
  xcrun notarytool store-credentials \"${profile}\" \\
    --apple-id \"you@example.com\" --team-id \"YOUR_TEAM_ID\" --password \"app-specific-password\"
(Or use --key / --key-id / --issuer for an App Store Connect API key — see docs/macos-signing.md.)"
        return 1
    fi
}

# Submits a ZIP to Apple's Notary service and waits until Apple accepts it.
submit_for_notarization() {
    local archive="$1"
    local profile="$2"

    echo "==> Submitting to Apple Notary service (profile: ${profile})..."
    local result_json submission_id status submit_exit=0
    result_json="$(xcrun notarytool submit "$archive" \
        --keychain-profile "$profile" \
        --wait \
        --output-format json)" || submit_exit=$?

    if [[ $submit_exit -ne 0 && -z "$result_json" ]]; then
        signing_fail "xcrun notarytool submit failed (exit ${submit_exit})."
        return 1
    fi

    local parsed
    parsed="$(python3 -c '
import json, sys
try:
    data = json.load(sys.stdin)
except Exception:
    print("")
    print("")
    sys.exit(0)
print(data.get("id", ""))
print(data.get("status", ""))
' <<< "$result_json")"
    submission_id="${parsed%%$'\n'*}"
    status="${parsed#*$'\n'}"

    if [[ "$status" != "Accepted" ]]; then
        echo "ERROR: Notarization failed (status: ${status:-unknown}, id: ${submission_id:-unknown})." >&2
        if [[ -n "$submission_id" ]]; then
            echo "==> Fetching notarization log for ${submission_id}..." >&2
            xcrun notarytool log "$submission_id" --keychain-profile "$profile" >&2 || true
        else
            echo "$result_json" >&2
        fi
        return 1
    fi
    echo "==> Notarization accepted (submission: ${submission_id})."
}

# Submits an app bundle to Apple's Notary service, staples the ticket, and runs spctl.
notarize_and_staple_app() {
    local app_bundle="$1"
    local profile="${2:-${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}}"

    [[ -d "$app_bundle" ]] || {
        signing_fail "App bundle not found for notarization: $app_bundle"
        return 1
    }

    local tmp_dir tmp_zip submitted=0
    tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/creso-notary.XXXXXX")"
    tmp_zip="${tmp_dir}/$(basename "$app_bundle").zip"

    echo "==> Packaging $(basename "$app_bundle") for Apple notarization..."
    ditto -c -k --sequesterRsrc --keepParent "$app_bundle" "$tmp_zip"
    submit_for_notarization "$tmp_zip" "$profile" || submitted=1
    rm -rf -- "$tmp_dir"
    [[ $submitted -eq 0 ]] || return 1

    echo "==> Stapling ticket..."
    xcrun stapler staple "$app_bundle"
    xcrun stapler validate "$app_bundle"

    echo "==> Verifying Gatekeeper assessment (spctl)..."
    spctl --assess --type execute --verbose=4 "$app_bundle"
}

# Notarizes a signed command-line program. Apple can staple a ticket only to bundles, disk images,
# and installer packages, so macOS looks up the ticket of a plain program online when it first
# starts. This waits until that lookup finds it.
notarize_binary() {
    local binary="$1"
    local profile="${2:-${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}}"

    [[ -f "$binary" ]] || {
        signing_fail "Program not found for notarization: $binary"
        return 1
    }

    local tmp_dir submitted=0
    tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/creso-notary.XXXXXX")" || return 1
    ditto -c -k "$binary" "${tmp_dir}/$(basename "$binary").zip" &&
        submit_for_notarization "${tmp_dir}/$(basename "$binary").zip" "$profile" || submitted=1
    rm -rf -- "$tmp_dir"
    [[ $submitted -eq 0 ]] || return 1

    echo "==> Looking up the notarization ticket..."
    local attempt
    for attempt in 1 2 3 4 5 6 7 8 9 10; do
        if codesign --verify --strict --check-notarization --test-requirement="=notarized" "$binary"; then
            return 0
        fi
        [[ $attempt -eq 10 ]] || sleep "${CRESO_NOTARY_LOOKUP_DELAY:-15}"
    done
    signing_fail "Apple accepted $binary, but macOS does not find its notarization ticket."
}

# Runs a non-destructive preflight check of certificates, entitlements, and notary profile.
check_signing_setup() {
    local profile="${1:-${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}}"
    local failures=0

    echo "==> Checking macOS signing & notarization prerequisites..."

    if [[ -f "$CRESO_DEFAULT_ENTITLEMENTS" ]] && plutil -lint "$CRESO_DEFAULT_ENTITLEMENTS" >/dev/null; then
        echo "  [OK] Entitlements valid: ${CRESO_DEFAULT_ENTITLEMENTS}"
    else
        echo "  [FAIL] Missing or invalid entitlements: ${CRESO_DEFAULT_ENTITLEMENTS}" >&2
        failures=$((failures + 1))
    fi

    local identity
    if identity="$(resolve_codesign_identity "${CRESO_CODESIGN_IDENTITY:-}")" && [[ "$identity" != "-" ]]; then
        echo "  [OK] Developer ID identity ready: ${identity}"
    else
        echo "  [FAIL] Developer ID Application certificate not ready." >&2
        failures=$((failures + 1))
    fi

    if check_notary_profile "$profile"; then
        echo "  [OK] Notary Keychain profile ready: ${profile}"
    else
        echo "  [FAIL] Notary Keychain profile '${profile}' not ready." >&2
        failures=$((failures + 1))
    fi

    if [[ $failures -ne 0 ]]; then
        echo "" >&2
        echo "Preflight found ${failures} issue(s). See docs/macos-signing.md for setup steps." >&2
        return 1
    fi

    echo ""
    echo "All macOS signing & notarization prerequisites are ready."
}

_macos_signing_usage() {
    cat <<EOF
Usage: $0 <command> [args...]

Commands:
  check [notary-profile]              Verify Developer ID cert, entitlements, and notary profile.
  sign-app <app-bundle> [identity]    Sign an app bundle inside-out with Developer ID + Hardened Runtime.
  notarize-app <app-bundle> [profile] Notarize, staple, and Gatekeeper-verify an already signed app bundle.
  verify-app <app-bundle>             Verify signature, Hardened Runtime, timestamp, stapler, and Gatekeeper.

Environment variables:
  CRESO_CODESIGN_IDENTITY  Developer ID Application name or SHA-1 hash (auto-detected if unique).
  CRESO_NOTARY_PROFILE     notarytool Keychain profile name (default: ${CRESO_DEFAULT_NOTARY_PROFILE}).
EOF
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    set -euo pipefail
    cmd="${1:-}"
    case "$cmd" in
        check)
            check_signing_setup "${2:-}"
            ;;
        sign-app)
            [[ $# -ge 2 ]] || { _macos_signing_usage >&2; exit 2; }
            resolved_id="$(resolve_codesign_identity "${3:-}")"
            sign_app_bundle "$2" "$resolved_id" "$CRESO_DEFAULT_ENTITLEMENTS"
            ;;
        notarize-app)
            [[ $# -ge 2 ]] || { _macos_signing_usage >&2; exit 2; }
            notarize_and_staple_app "$2" "${3:-}"
            ;;
        verify-app)
            [[ $# -ge 2 ]] || { _macos_signing_usage >&2; exit 2; }
            verify_app_signature "$2" "verify-developer-id"
            xcrun stapler validate "$2"
            spctl --assess --type execute --verbose=4 "$2"
            ;;
        -h|--help|"")
            _macos_signing_usage
            [[ -n "$cmd" ]] || exit 2
            ;;
        *)
            echo "Unknown command: $cmd" >&2
            _macos_signing_usage >&2
            exit 2
            ;;
    esac
fi
