#!/usr/bin/env bash
# Prune unbounded Cargo / packaging caches without wiping the shared debug tree.
#
# Keeps:
#   - dist/CresoEdit.app (and other dist bundles)
#   - target/debug deps + binaries (fast rebuilds)
#   - target/sparkle tooling (rebuild via scripts/build-sparkle.sh if missing)
#
# Removes / caps:
#   - target/debug/incremental when over CRESO_INCREMENTAL_MAX_GB (default 3)
#   - builds of our own crates in target/debug/build older than CRESO_UNIT_MAX_AGE_HOURS
#     (default 48); Cargo never removes them (prune-build-units.py)
#   - target/doc
#   - ~/Library/Caches/Sparkle_generate_appcast (stale app bundles)
#   - target/release (+ release-tools) with --release, or when older than
#     CRESO_RELEASE_MAX_AGE_HOURS (default 36)
#   - the same caps inside every Creso Pilot slot tree (target/pilot-<slot>,
#     the Rust template's per-slot build folder)
set -euo pipefail

root_dir="$(cd "$(dirname "$0")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-"$root_dir/target"}"
sparkle_cache="${HOME}/Library/Caches/Sparkle_generate_appcast"

incremental_max_gb="${CRESO_INCREMENTAL_MAX_GB:-3}"
unit_max_age_hours="${CRESO_UNIT_MAX_AGE_HOURS:-48}"
release_max_age_hours="${CRESO_RELEASE_MAX_AGE_HOURS:-36}"

dry_run=0
force=0
prune_release=0
quiet=0

usage() {
    cat <<'EOF'
Usage: prune-build-artifacts.sh [options]

  --dry-run     Print actions only
  --force       Prune even if cargo/rustc appear to be running
  --release     Always remove target/release (+ release-tools)
  --quiet       Less chatter (still prints a one-line summary)
  -h, --help    Show this help

Env:
  CRESO_INCREMENTAL_MAX_GB     Cap for debug/incremental (default: 3)
  CRESO_UNIT_MAX_AGE_HOURS     Remove builds of our own crates after this age (default: 48)
  CRESO_RELEASE_MAX_AGE_HOURS  Auto-prune release after this age (default: 36)
  CARGO_TARGET_DIR             Override target directory
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) dry_run=1 ;;
        --force) force=1 ;;
        --release) prune_release=1 ;;
        --quiet) quiet=1 ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

log() {
    if [ "$quiet" -eq 0 ]; then
        printf '%s\n' "$*"
    fi
}

human_size() {
    local path="$1"
    if [ ! -e "$path" ]; then
        printf '0B'
        return
    fi
    du -sh "$path" 2>/dev/null | awk '{print $1}'
}

size_kb() {
    local path="$1"
    if [ ! -e "$path" ]; then
        printf '0'
        return
    fi
    du -sk "$path" 2>/dev/null | awk '{print $1}'
}

kb_to_gb_int() {
    # Integer GiB (floor), for threshold compares.
    awk -v kb="$1" 'BEGIN { printf "%d", int(kb / 1024 / 1024) }'
}

remove_path() {
    local path="$1"
    local label="$2"
    if [ ! -e "$path" ]; then
        return 1
    fi
    local before
    before="$(human_size "$path")"
    if [ "$dry_run" -eq 1 ]; then
        log "DRY-RUN: would remove ${label} (${before}): ${path}"
        return 0
    fi
    rm -rf "$path"
    log "Removed ${label} (${before}): ${path}"
    return 0
}

cargo_busy() {
    # Only block on active builds. rust-analyzer stays running in the IDE and
    # must not disable routine cache pruning.
    pgrep -lf '[/ ]cargo( |$)' >/dev/null 2>&1 && return 0
    pgrep -lf '[/ ]rustc( |$)' >/dev/null 2>&1 && return 0
    return 1
}

dir_age_hours() {
    local path="$1"
    if [ ! -e "$path" ]; then
        printf '0'
        return
    fi
    perl -MFile::stat -e '
        my $p = $ARGV[0];
        my $st = stat($p) or exit 0;
        my $hours = int((time() - $st->mtime) / 3600);
        print $hours < 0 ? 0 : $hours;
    ' "$path"
}

if [ "$force" -eq 0 ] && cargo_busy; then
    echo "prune-build-artifacts: cargo/rustc running; skip (use --force)." >&2
    exit 0
fi

before_target="$(human_size "$target_dir")"
actions=0

# Caps one build tree (the shared target or a Pilot slot tree).
prune_tree() {
    local tree="$1"
    local name="$2"
    local incremental="$tree/debug/incremental"
    local release="$tree/release"
    local release_tools="$tree/release-tools"

    if [ -d "$incremental" ]; then
        local inc_kb inc_gb
        inc_kb="$(size_kb "$incremental")"
        inc_gb="$(kb_to_gb_int "$inc_kb")"
        if [ "$inc_gb" -ge "$incremental_max_gb" ]; then
            if remove_path "$incremental" "${name}debug/incremental (>= ${incremental_max_gb}GiB)"; then
                actions=$((actions + 1))
            fi
        else
            log "Keep ${name}debug/incremental ($(human_size "$incremental"); under ${incremental_max_gb}GiB cap)"
        fi
    fi

    local unit_args=(--max-age-hours "$unit_max_age_hours") units
    if [ "$dry_run" -eq 1 ]; then
        unit_args+=(--dry-run)
    fi
    units="$(python3 -I "$root_dir/scripts/prune-build-units.py" "${unit_args[@]}" "$tree")"
    if [ "$units" -gt 0 ]; then
        log "Outdated builds in ${name}debug/build older than ${unit_max_age_hours}h: ${units}"
        actions=$((actions + 1))
    fi

    if remove_path "$tree/doc" "${name}doc"; then
        actions=$((actions + 1))
    fi

    if [ -d "$release" ] || [ -d "$release_tools" ]; then
        local should_drop_release=0
        if [ "$prune_release" -eq 1 ]; then
            should_drop_release=1
        elif [ -d "$release" ]; then
            local age_h
            age_h="$(dir_age_hours "$release")"
            if [ "$age_h" -ge "$release_max_age_hours" ]; then
                should_drop_release=1
                log "${name}release age ${age_h}h >= ${release_max_age_hours}h"
            fi
        fi
        if [ "$should_drop_release" -eq 1 ]; then
            if remove_path "$release" "${name}release"; then
                actions=$((actions + 1))
            fi
            if remove_path "$release_tools" "${name}release-tools"; then
                actions=$((actions + 1))
            fi
        else
            log "Keep ${name}release ($(human_size "$release"); use --release or wait ${release_max_age_hours}h)"
        fi
    fi
}

prune_tree "$target_dir" "target/"

# Creso Pilot slot trees (CARGO_TARGET_DIR={project}/target/pilot-{slot}).
for slot_tree in "$target_dir"/pilot-*; do
    if [ -d "$slot_tree" ]; then
        prune_tree "$slot_tree" "target/$(basename "$slot_tree")/"
    fi
done

if remove_path "$sparkle_cache" "Sparkle_generate_appcast cache"; then
    actions=$((actions + 1))
fi

after_target="$(human_size "$target_dir")"
suffix=""
if [ "$dry_run" -eq 1 ]; then
    suffix=" (dry-run)"
fi
if [ "$actions" -gt 0 ] || [ "$quiet" -eq 0 ]; then
    printf 'prune-build-artifacts: target %s -> %s (%s action(s))%s\n' \
        "$before_target" "$after_target" "$actions" "$suffix"
fi
