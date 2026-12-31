#!/usr/bin/env bash
# Prints the release notes of VERSION from a changelog (the section under `## VERSION`).
# Fails unless the section opens with `### Highlights` (after an optional note from the
# maintainer) and lists at least one bullet there, so the GitHub release and the announcement
# lead with what users notice most.
set -euo pipefail

version="${1:?Usage: $0 VERSION [CHANGELOG]}"
changelog="${2:-CHANGELOG.md}"

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

[[ -s "$changelog" ]] || fail "Could not read $changelog."

notes="$(awk -v version="$version" '
    $0 == "## " version { found = 1; next }
    found && /^## / { exit }
    found { if (NF) has_notes = 1; print }
    END { if (!has_notes) exit 1 }
' "$changelog")" || fail "Add release notes under ## $version in $changelog."

awk '
    /^### / && $0 != "### Note from the maintainer" { first = $0; exit }
    END { exit first != "### Highlights" }
' <<< "$notes" || fail "Open ## $version in $changelog with a ### Highlights section (3-5 bullets) above the detailed entries."
awk '
    $0 == "### Highlights" { inside = 1; next }
    inside && /^### / { exit }
    inside && /^- / { bullets++ }
    END { exit bullets == 0 }
' <<< "$notes" || fail "Add 3-5 bullets under ### Highlights in ## $version of $changelog."

printf '%s\n' "$notes"

docs=https://github.com/cresohq/cresoedit/blob/main/docs/user
printf '\n---\n\n### 🚀 Getting started\n\n'
if [[ "/$changelog" == */mobile/CHANGELOG.md ]]; then
    cat <<EOF
- [Get the phone app for Android, iPhone or iPad](https://edit.creso.dev/phone/)
- [Set up Remote Companion]($docs/remote-companion.md#turning-it-on)
- [Pair your device]($docs/remote-companion.md#pairing-a-device)
- [Use the phone app]($docs/remote-companion.md#use-the-phone-app)
EOF
else
    cat <<EOF
- [Download and install CresoEdit](https://edit.creso.dev/download/)
- [First steps with CresoEdit]($docs/getting-started.md)
- [How to update CresoEdit]($docs/updates.md)
- [Full documentation]($docs/README.md)
EOF
fi
