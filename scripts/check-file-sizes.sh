#!/usr/bin/env bash
set -euo pipefail

soft_limit=700
hard_limit=800
# Larger `#[cfg(test)]` modules move to a sibling `tests.rs` so the limits measure production code.
inline_test_limit=100
allowlist=scripts/file-size-allowlist.txt
# Folders with our Rust files. The kit only has the hard limit: its tests and large files keep the
# places they have upstream, so that fixes can still be compared and taken over (kit/ORIGIN.md).
roots="crates kit"
cd "$(dirname "$0")/.."

# Local checks compare with HEAD. CI provides the target branch (PR) or
# previous tip (push) so the check also covers committed changes.
base="${CRESO_FILE_SIZE_BASE:-$(git rev-parse --verify HEAD 2>/dev/null || true)}"
previous_allowlist=""
previous_hard_limit="$hard_limit"
previous_roots="$roots"
if [ -n "$base" ] && [ "$base" != 0000000000000000000000000000000000000000 ]; then
    git rev-parse --verify "$base^{commit}" >/dev/null
    if git cat-file -e "$base:$allowlist" 2>/dev/null; then
        previous_allowlist="$(git show "$base:$allowlist")"
        prev_script_limit="$(git show "$base:scripts/check-file-sizes.sh" 2>/dev/null \
            | awk -F= '/^hard_limit=[0-9]+$/ { print $2; exit }')"
        if [ -n "$prev_script_limit" ]; then
            previous_hard_limit="$prev_script_limit"
        fi
        previous_roots="$(git show "$base:scripts/check-file-sizes.sh" 2>/dev/null \
            | sed -n 's/^roots="\(.*\)"$/\1/p')"
        previous_roots="${previous_roots:-crates extensions}"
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

BASE_LINE_COUNTS="$base_line_counts" awk -v hard="$hard_limit" -v prev_hard="$previous_hard_limit" -v base="$base" \
    -v prev_roots="$previous_roots" '
    BEGIN {
        split(prev_roots, names, " ")
        for (i in names) checked[names[i]] = 1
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
        } else if (!(substr($1, 1, index($1, "/") - 1) in checked)) {
            # Allowed: the base did not check this folder yet.
        } else {
            print "ERROR: allowlist entry added: " $0
            failed = 1
        }
    }
    END { exit failed }
' - "$allowlist" <<< "$previous_allowlist" >&2

failed=0

# Soft-limit warnings only for files changed against $base (plus untracked files), so they stay
# actionable for whoever touches the file. CRESO_FILE_SIZE_WARN_ALL=1 lists every file.
changed_files="$(
    {
        git diff --name-only ${base:+"$base"} -- crates 2>/dev/null || true
        git ls-files --others --exclude-standard -- crates 2>/dev/null || true
    } | sort -u
)"
should_warn() {
    [ "${CRESO_FILE_SIZE_WARN_ALL:-0}" = 1 ] || grep -Fxq -- "$1" <<< "$changed_files"
}

echo "Checking inline test modules (max $inline_test_limit lines)..."
if ! find crates -type f -name '*.rs' -print0 | xargs -0 awk -v max="$inline_test_limit" '
    FNR == 1 { in_mod = 0; test_attr = 0 }
    !in_mod && /^#\[cfg\((all\()?test/ { test_attr = 1; next }
    !in_mod && /^#\[/ { next }
    !in_mod && test_attr && /^(pub(\([^)]*\))? )?mod [A-Za-z0-9_]+ \{[[:space:]]*$/ {
        in_mod = 1; start = FNR; test_attr = 0; next
    }
    !in_mod { test_attr = 0; next }
    /^\}[[:space:]]*$/ {
        body = FNR - start - 1
        if (body > max) {
            printf "ERROR: %s:%d has a %d-line inline test module (max %d). Move it to a sibling tests.rs (`#[cfg(test)] mod tests;`).\n", FILENAME, start, body, max
            failed = 1
        }
        in_mod = 0
    }
    END { exit failed }
' >&2; then
    failed=1
fi

# Counts every file in one pass: a program per file took longer than all other source checks.
# shellcheck disable=SC2016 # awk's own variables
count_lines='
    FILENAME == allowlist { if ($0 !~ /^[[:space:]]*(#|$)/) limit[$1] = $2; next }
    { lines[FILENAME] = FNR }
    END {
        for (i = 2; i < ARGC; i++) print lines[ARGV[i]] + 0, (ARGV[i] in limit ? limit[ARGV[i]] : "-"), ARGV[i]
    }
'
# shellcheck disable=SC2086 # one word per folder
line_counts="$(find $roots -type f -name '*.rs' -print0 \
    | xargs -0 sh -c 'awk -v allowlist="$1" "$0" "$@"' "$count_lines" "$allowlist")"
while read -r lines max file; do
    [ "$max" != - ] || max=""

    if [ "$lines" -ge "$soft_limit" ] && should_warn "$file"; then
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
done <<< "$line_counts"

while read -r file _; do
    case "$file" in '' | \#*) continue ;; esac
    case "$file" in
        crates/*.rs | kit/*.rs)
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
