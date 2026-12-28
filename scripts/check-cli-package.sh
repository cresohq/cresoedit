#!/usr/bin/env bash
# Checks a package written by package-cli.sh: its checksum, its files, and that the packaged
# `cresocli` starts, has the version of the package, and lists the agents without one installed.
#
#   check-cli-package.sh <archive>
#
# With CRESO_RELEASE_TAG set, the package must also belong to that release. Run it on Linux in a
# clean container (as cli-packages.yml does): an installed agent fails the check. On macOS the
# program runs in a sandbox that hides Homebrew's and other shared install folders.
set -euo pipefail

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

[[ $# -eq 1 ]] || { echo "Usage: $0 <archive>" >&2; exit 2; }
[[ -s "$1" && -s "$1.sha256" ]] || fail "Missing $1 or $1.sha256."
folder="$(cd "$(dirname "$1")" && pwd)"
name="$(basename "$1")"
[[ "$name" =~ ^cresocli-([0-9]+\.[0-9]+\.[0-9]+)-(linux-x86_64|linux-aarch64|macos-arm64)\.tar\.gz$ ]] ||
    fail "Unexpected package name $name."
version="${BASH_REMATCH[1]}"
platform="${BASH_REMATCH[2]}"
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

expected="cresocli/LICENSE.txt cresocli/Third-Party-Notices/Cargo.txt"
if [[ "$platform" == linux-* ]]; then
    expected="$expected cresocli/Third-Party-Notices/musl.txt"
fi
expected="$expected cresocli/cresocli"
# From the list in the package: when macOS unpacks it, a stray `._` file turns into attributes or an error.
files="$(tar -tzf "$folder/$name" | sed -e '/\/$/d' -e 's|^\./||' | LC_ALL=C sort | tr '\n' ' ')"
[[ "$files" == "$expected " ]] || fail "$name holds '$files' instead of '$expected'."
tar -xzf "$folder/$name" -C "$work/package"
for file in $expected; do
    [[ -s "$work/package/$file" ]] || fail "$file in $name is empty."
done
[[ -x "$work/package/cresocli/cresocli" ]] || fail "cresocli in $name is not executable."

# Starts the packaged program with an empty home folder and only the system's own programs.
run_cresocli() {
    local run=(env -i "HOME=$work/home" PATH=/usr/bin:/bin)
    if [[ "$(uname -s)" == Darwin ]]; then
        run+=(/usr/bin/sandbox-exec -p '(version 1)
            (allow default)
            (deny file-read* (subpath "/opt/homebrew") (subpath "/usr/local") (subpath "/nix"))')
    fi
    "${run[@]}" "$work/package/cresocli/cresocli" "$@" </dev/null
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
