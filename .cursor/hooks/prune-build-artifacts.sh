#!/usr/bin/env bash
# Cursor stop hook: reclaim Cargo caches after agent sessions.
set -euo pipefail

# Consume hook stdin (JSON event payload); we only care about side effects.
cat >/dev/null

root_dir="$(cd "$(dirname "$0")/../.." && pwd)"
prune="$root_dir/scripts/prune-build-artifacts.sh"

if [ -x "$prune" ]; then
    # Fail open: never block the agent stop path on prune issues.
    "$prune" --quiet || true
fi

printf '%s\n' '{}'
