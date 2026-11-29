#!/usr/bin/env bash
set -euo pipefail

soft_limit=1000
hard_limit=1500
allowlist=scripts/file-size-allowlist.txt
cd "$(dirname "$0")/.."

# Local checks compare with HEAD. CI provides the target branch (PR) or
# previous tip (push) so the check also covers committed changes.
base="${CRESO_FILE_SIZE_BASE:-$(git rev-parse --verify HEAD 2>/dev/null || true)}"
previous_allowlist=""
if [ -n "$base" ] && [ "$base" != 0000000000000000000000000000000000000000 ]; then
    git rev-parse --verify "$base^{commit}" >/dev/null
    if git cat-file -e "$base:$allowlist" 2>/dev/null; then
        previous_allowlist="$(git show "$base:$allowlist")"
    else
        base="" # The commit predates the introduction of the allowlist.
    fi
fi

awk -v hard="$hard_limit" -v base="$base" '
    /^[[:space:]]*(#|$)/ { next }
    FILENAME == "-" { previous[$1] = $2; next }
    NF != 2 || $2 !~ /^[0-9]+$/ || $2 <= hard || seen[$1]++ {
        print "ERROR: invalid or duplicate allowlist entry: " $0
        failed = 1
        next
    }
    base != "" && (!($1 in previous) || $2 > previous[$1]) {
        print "ERROR: allowlist entry added or increased: " $0
        failed = 1
    }
    END { exit failed }
' - "$allowlist" <<< "$previous_allowlist" >&2

failed=0
while IFS= read -r -d '' file; do
    lines="$(awk 'END { print NR }' "$file")"
    max="$(awk -v path="$file" '$1 == path { print $2; exit }' "$allowlist")"

    if [ "$lines" -ge "$soft_limit" ]; then
        echo "WARN: $file has $lines lines (soft limit $soft_limit)."
    fi
    if [ "$lines" -gt "${max:-$hard_limit}" ]; then
        echo "ERROR: $file exceeds its limit of ${max:-$hard_limit} lines. Split it into modules." >&2
        failed=1
    elif [ -n "$max" ] && [ "$lines" -le "$hard_limit" ]; then
        echo "ERROR: $file is at or below $hard_limit lines. Remove its allowlist entry." >&2
        failed=1
    elif [ -n "$max" ] && [ "$lines" -lt "$max" ]; then
        echo "ERROR: $file shrank to $lines lines. Lower its allowlist entry." >&2
        failed=1
    fi
done < <(find crates extensions -type f -name '*.rs' -print0)

while read -r file _; do
    case "$file" in '' | \#*) continue ;; esac
    case "$file" in
        crates/*.rs | extensions/*.rs)
            if [ -f "$file" ]; then
                continue
            fi
            ;;
    esac
    echo "ERROR: $file is no longer a workspace Rust file. Remove its allowlist entry." >&2
    failed=1
done < "$allowlist"

if [ "$failed" -ne 0 ]; then
    exit 1
fi
echo "File size guard passed."
