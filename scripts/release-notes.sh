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
' "$changelog")" || fail "Add release notes under ## $version in CHANGELOG.md."

awk '
    /^### / && $0 != "### Note from the maintainer" { first = $0; exit }
    END { exit first != "### Highlights" }
' <<< "$notes" || fail "Open ## $version in CHANGELOG.md with a ### Highlights section (3-5 bullets) above the detailed entries."
awk '
    $0 == "### Highlights" { inside = 1; next }
    inside && /^### / { exit }
    inside && /^- / { bullets++ }
    END { exit bullets == 0 }
' <<< "$notes" || fail "Add 3-5 bullets under ### Highlights in ## $version of CHANGELOG.md."

printf '%s\n' "$notes"
