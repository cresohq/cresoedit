#!/usr/bin/env bash
# Render-count regression check (crates/creso-ui/src/perf_harness).
#
# Boots the workspace in headless GPUI test windows, replays typing, cursor and scroll
# scenarios, and compares the renders per view with crates/creso-ui/perf-baseline.json
# (perf-baseline-linux.json on Linux, which also draws the window's own title bar).
#
#   ./scripts/perf-check.sh            compare with the baseline
#   ./scripts/perf-check.sh --update   record the current counts as the new baseline
#
# The scenarios read and write CresoEdit config files, so they run with a throwaway HOME.
# `--workspace` keeps the feature set of `cargo test --workspace`, so nothing is rebuilt.
set -euo pipefail

if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi
cd "$(dirname "$0")/.."

update=0
case "${1:-}" in
    "") ;;
    --update) update=1 ;;
    *)
        echo "Usage: $0 [--update]" >&2
        exit 2
        ;;
esac

# Keep cargo and rustup on the real profile while HOME points at the sandbox.
export CARGO_HOME="${CARGO_HOME:-${HOME}/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-${HOME}/.rustup}"

sandbox="$(mktemp -d "${TMPDIR:-/tmp}/creso-perf.XXXXXX")"
trap 'rm -rf "${sandbox}"' EXIT

if [ "${update}" -eq 1 ]; then
    export CRESO_PERF_UPDATE=1
fi

baseline="perf-baseline.json"
if [ "$(uname -s)" = "Linux" ]; then
    baseline="perf-baseline-linux.json"
fi

echo "==> Checking render counts (${baseline})"
HOME="${sandbox}" CRESO_PERF_SANDBOX="${sandbox}" \
    cargo test --locked --workspace --lib -- --ignored --test-threads=1 perf_harness::scenarios

if [ "${update}" -eq 1 ]; then
    echo "Updated crates/creso-ui/${baseline}. Review the diff before committing."
fi
