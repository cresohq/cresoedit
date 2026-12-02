#!/usr/bin/env bash
set -euo pipefail

soft_limit=700
hard_limit=800
allowlist=scripts/file-size-allowlist.txt
cd "$(dirname "$0")/.."

# Local checks compare with HEAD. CI provides the target branch (PR) or
# previous tip (push) so the check also covers committed changes.
base="${CRESO_FILE_SIZE_BASE:-$(git rev-parse --verify HEAD 2>/dev/null || true)}"
previous_allowlist=""
previous_hard_limit="$hard_limit"
if [ -n "$base" ] && [ "$base" != 0000000000000000000000000000000000000000 ]; then
    git rev-parse --verify "$base^{commit}" >/dev/null
    if git cat-file -e "$base:$allowlist" 2>/dev/null; then
        previous_allowlist="$(git show "$base:$allowlist")"
        prev_script_limit="$(git show "$base:scripts/check-file-sizes.sh" 2>/dev/null \
            | awk -F= '/^hard_limit=[0-9]+$/ { print $2; exit }')"
        if [ -n "$prev_script_limit" ]; then
            previous_hard_limit="$prev_script_limit"
        fi
    else
        base="" # The commit predates the introduction of the allowlist.
    fi
fi

if [ -n "$base" ] && [ "$hard_limit" -gt "$previous_hard_limit" ]; then
    echo "ERROR: hard_limit raised from $previous_hard_limit to $hard_limit." >&2
    exit 1
fi

base_line_counts=""
if [ -n "$base" ] && [ "$hard_limit" -lt "$previous_hard_limit" ]; then
    # When tightening hard_limit, existing files previously <= previous_hard_limit may be
    # grandfathered into the allowlist at or below their line count in $base.
    while read -r file _; do
        case "$file" in '' | \#*) continue ;; esac
        if git cat-file -e "$base:$file" 2>/dev/null; then
            prev_lines="$(git show "$base:$file" | awk 'END { print NR }')"
            base_line_counts+="${file} ${prev_lines}"$'\n'
        fi
    done < "$allowlist"
fi

BASE_LINE_COUNTS="$base_line_counts" awk -v hard="$hard_limit" -v prev_hard="$previous_hard_limit" -v base="$base" '
    BEGIN {
        n = split(ENVIRON["BASE_LINE_COUNTS"], lines, "\n")
        for (i = 1; i <= n; i++) {
            if (lines[i] == "") continue
            split(lines[i], kv, " ")
            base_lines[kv[1]] = kv[2] + 0
        }
    }
    /^[[:space:]]*(#|$)/ { next }
    FILENAME == "-" { previous[$1] = $2 + 0; next }
    NF != 2 || $2 !~ /^[0-9]+$/ || $2 + 0 <= hard || seen[$1]++ {
        print "ERROR: invalid or duplicate allowlist entry: " $0
        failed = 1
        next
    }
    base != "" {
        if ($1 in previous) {
            if ($2 + 0 > previous[$1]) {
                print "ERROR: allowlist entry increased: " $0
                failed = 1
            }
        } else if (hard < prev_hard && ($1 in base_lines) && $2 + 0 <= prev_hard && $2 + 0 <= base_lines[$1]) {
            # Allowed: grandfathered during hard_limit tightening without growing.
        } else {
            print "ERROR: allowlist entry added: " $0
            failed = 1
        }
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
