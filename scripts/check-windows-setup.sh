#!/usr/bin/env bash
# Installs, upgrades, and uninstalls the packaged setup program for the current Windows user and
# checks what it leaves behind. Only for throwaway machines (GitHub's runners): it writes the real
# registry and install folder, and refuses to run where CresoEdit is already installed.
#
# Usage: scripts/check-windows-setup.sh <folder with the packages>
set -euo pipefail

if [ "$#" -ne 1 ]; then
    echo "usage: $0 <folder with the packages>" >&2
    exit 2
fi
if [ "${GITHUB_ACTIONS:-}" != true ]; then
    echo "This installs CresoEdit for the current user. Run it on a throwaway runner only." >&2
    exit 1
fi
check_voice="$(cd "$(dirname "$0")" && pwd)/check-windows-voice.sh"
cd "$1"
sha256sum --check ./*.sha256

fail() {
    echo "ERROR: $1" >&2
    exit 1
}
setups=(cresoedit-*-windows-x86_64-setup.exe)
[ "${#setups[@]}" -eq 1 ] && [ -f "${setups[0]}" ] || fail "expected one setup program"
setup="./${setups[0]}"
version="${setups[0]#cresoedit-}"
version="${version%-windows-x86_64-setup.exe}"
install_dir="$(cygpath -u "$LOCALAPPDATA")/Programs/CresoEdit"
data_dir="$(cygpath -u "$APPDATA")/cresoedit"
uninstall_key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\CresoEdit'
menu_key='HKCU\Software\Classes\Directory\shell\CresoEdit'
[ ! -e "$install_dir" ] || fail "CresoEdit is already installed in $install_dir"

# MSYS must not turn the slashes of reg's switches into paths.
has_key() { MSYS2_ARG_CONV_EXCL='*' reg query "$1" >/dev/null 2>&1; }
user_path() { powershell.exe -NoProfile -Command '[Environment]::GetEnvironmentVariable("Path", "User")' | tr -d '\r'; }

echo "==> Installing"
"$setup" install --quiet --explorer --path
for file in cresoedit.exe bin/cresoedit.exe uninstall.exe install.json addons/creso.color-picker.zip cresoedit-voice.exe \
    cresoedit-whisper.exe; do
    [ -f "$install_dir/$file" ] || fail "missing $file after the install"
done
shown="$("$install_dir/bin/cresoedit.exe" --version | tr -d '\r')"
[[ "$shown" == *"$version"* ]] || fail "the installed program reports '$shown' instead of $version"
"$check_voice" "$install_dir"
has_key "$uninstall_key" || fail "no entry under Installed apps"
has_key "$menu_key" || fail "no Explorer menu entry"
[[ "$(user_path)" == *'Programs\CresoEdit\bin'* ]] || fail "the bin folder is not in PATH"

echo "==> Upgrading"
mkdir -p "$data_dir"
echo keep >"$data_dir/check-windows-setup.txt"
echo keep >"$install_dir/my notes.txt"
"$setup" install --quiet
[ -f "$install_dir/my notes.txt" ] || fail "the upgrade lost a file the user added"
has_key "$menu_key" || fail "the upgrade dropped the Explorer menu choice"
"$install_dir/bin/cresoedit.exe" --version >/dev/null || fail "the upgraded program does not start"
"$check_voice" "$install_dir"

echo "==> Uninstalling"
"$install_dir/uninstall.exe" uninstall --quiet
# The uninstaller removes its own file after it has exited.
for _ in $(seq 1 60); do
    [ -e "$install_dir/uninstall.exe" ] || break
    sleep 0.5
done
[ ! -e "$install_dir/uninstall.exe" ] || fail "the uninstaller did not remove itself"
[ ! -e "$install_dir/cresoedit.exe" ] || fail "the program is still installed"
! compgen -G "$install_dir/*.dll" >/dev/null && [ ! -e "$install_dir/cresoedit-voice.exe" ] ||
    fail "the voice of Live calls is still installed"
[ -f "$install_dir/my notes.txt" ] || fail "uninstalling deleted a file the user added"
[ -f "$data_dir/check-windows-setup.txt" ] || fail "uninstalling touched the user data"
! has_key "$uninstall_key" || fail "the entry under Installed apps is still there"
! has_key "$menu_key" || fail "the Explorer menu entry is still there"
[[ "$(user_path)" != *'Programs\CresoEdit\bin'* ]] || fail "the bin folder is still in PATH"
rm -f -- "$install_dir/my notes.txt" "$data_dir/check-windows-setup.txt"
echo "Setup $version installs, upgrades, and uninstalls."
