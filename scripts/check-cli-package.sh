#!/usr/bin/env bash
# Checks a package written by package-cli.sh: its checksum, its files, and that the packaged
# `cresocli` starts, has the version of the package, and lists the agents without one installed.
#
#   check-cli-package.sh <archive>
#
# With CRESO_RELEASE_TAG set, the package must also belong to that release. Run it on Linux in a
# clean container (as cli-packages.yml does): an installed agent fails the check. On macOS the
# program runs in a sandbox that hides Homebrew's and other shared install folders. On Windows
# (Git Bash) no agent may be installed for the user, as in a fresh virtual machine.
set -euo pipefail

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

# shellcheck source=scripts/windows-python.sh
source "$(dirname "$0")/windows-python.sh"

[[ $# -eq 1 ]] || { echo "Usage: $0 <archive>" >&2; exit 2; }
[[ -s "$1" && -s "$1.sha256" ]] || fail "Missing $1 or $1.sha256."
folder="$(cd "$(dirname "$1")" && pwd)"
name="$(basename "$1")"
[[ "$name" =~ ^cresocli-([0-9]+\.[0-9]+\.[0-9]+)-((linux-x86_64|linux-aarch64|macos-arm64)\.tar\.gz|(windows-x86_64)\.zip)$ ]] ||
    fail "Unexpected package name $name."
version="${BASH_REMATCH[1]}"
platform="${BASH_REMATCH[3]:-${BASH_REMATCH[4]}}"
program="cresocli/cresocli"
if [[ "$platform" == windows-* ]]; then
    program="cresocli/cresocli.exe"
fi
if [[ -n "${CRESO_RELEASE_TAG:-}" && "$CRESO_RELEASE_TAG" != "v$version" ]]; then
    fail "$name does not belong to $CRESO_RELEASE_TAG."
fi

if command -v sha256sum >/dev/null; then
    actual="$(sha256sum <"$folder/$name")"
else
    actual="$(shasum -a 256 <"$folder/$name")"
fi
[[ "$(cat "$folder/$name.sha256")" == "${actual%% *}  $name" ]] || fail "$name.sha256 does not match $name."

work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/package" "$work/home"

expected="cresocli/LICENSE.txt cresocli/README.txt cresocli/Third-Party-Notices/Cargo.txt"
if [[ "$platform" == linux-* ]]; then
    expected="$expected cresocli/Third-Party-Notices/musl.txt"
fi
expected="$expected $program"
# From the list in the package: when macOS unpacks it, a stray `._` file turns into attributes or an error.
if [[ "$platform" == windows-* ]]; then
    list() { python3 -c 'import sys, zipfile; print(*zipfile.ZipFile(sys.argv[1]).namelist(), sep="\n")' "$1" | tr -d '\r'; }
    unpack() { python3 -m zipfile -e "$1" "$2"; }
else
    list() { tar -tzf "$1"; }
    unpack() { tar -xzf "$1" -C "$2"; }
fi
files="$(list "$folder/$name" | sed -e '/\/$/d' -e 's|^\./||' | LC_ALL=C sort | tr '\n' ' ')"
[[ "$files" == "$expected " ]] || fail "$name holds '$files' instead of '$expected'."
unpack "$folder/$name" "$work/package"
for file in $expected; do
    [[ -s "$work/package/$file" ]] || fail "$file in $name is empty."
done
[[ "$platform" == windows-* || -x "$work/package/$program" ]] || fail "cresocli in $name is not executable."

# Starts the packaged program with an empty home folder and only the system's own programs.
run_cresocli() {
    local run=(env -i "HOME=$work/home" PATH=/usr/bin:/bin)
    if [[ "$(uname -s)" == Darwin ]]; then
        run+=(/usr/bin/sandbox-exec -p '(version 1)
            (allow default)
            (deny file-read* (subpath "/opt/homebrew") (subpath "/usr/local") (subpath "/nix"))')
    fi
    if [[ "$platform" == windows-* ]]; then
        run=(env -i "SYSTEMROOT=${SYSTEMROOT:-}" "USERPROFILE=${USERPROFILE:-}" "APPDATA=${APPDATA:-}"
            "LOCALAPPDATA=${LOCALAPPDATA:-}" "PATH=$(cygpath -u "${SYSTEMROOT:-}")/System32")
        "${run[@]}" "$work/package/$program" "$@" </dev/null | tr -d '\r'
        return
    fi
    "${run[@]}" "$work/package/$program" "$@" </dev/null
}

reported="$(run_cresocli --version)" || fail "cresocli --version failed."
[[ "$reported" == "cresocli $version" ]] || fail "Expected cresocli $version, the program reports '$reported'."
providers="$(run_cresocli --list-providers)" || fail "cresocli --list-providers failed."
printf '%s\n%s\n' "$reported" "$providers"
grep -q '^claude ' <<<"$providers" || fail "cresocli --list-providers does not list Claude Code."
# Indented lines list the accounts of the agent above them.
if grep -v -e '^ ' -e ' not installed' <<<"$providers"; then
    fail "An agent is installed here; run the check on a clean system."
fi
echo "$name is fine."
