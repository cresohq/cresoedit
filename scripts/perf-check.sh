#!/usr/bin/env bash
# Render-count regression check (crates/creso-ui/src/perf_harness).
#
# Boots the workspace in headless GPUI test windows, replays typing, cursor and scroll
# scenarios, and compares the renders per view with crates/creso-ui/perf-baseline.json
# (perf-baseline-linux.json on Linux and perf-baseline-windows.json on Windows).
#
#   ./scripts/perf-check.sh            compare with the baseline
#   ./scripts/perf-check.sh --update   record the current counts as the new baseline
#
# The scenarios read and write CresoEdit config files, so they run with a throwaway HOME.
# `--workspace` keeps the feature set of `cargo test --workspace`, so nothing is rebuilt.
#
# No scenario may start an agent CLI of this machine: with the throwaway HOME, the Cursor CLI opens
# keychain dialogs on macOS. CRESO_DISABLE_CLI_SEARCH=1 hides the installed ones from the app, and
# stubs in front of the PATH record every start that happens anyway, which fails the check.
#
# The extension protocol budgets (crates/creso-ui/perf-budgets.json) are checked at the end;
# `--update` records the measured ratios with headroom there too.
#
# The scenarios run one at a time inside a process (they share the sandbox config), but in
# several processes at once, each with its own sandbox: CRESO_PERF_JOBS (default: half the CPU
# cores, at most 12). `--update` runs them in one process, because every scenario rewrites the
# baseline file.
set -euo pipefail

if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi
cd "$(dirname "$0")/.."

. ./scripts/windows-python.sh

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

if [ "${update}" -eq 1 ]; then
    export CRESO_PERF_UPDATE=1
fi

baseline="perf-baseline.json"
case "$(uname -s)" in
    Linux) baseline="perf-baseline-linux.json" ;;
    MINGW* | MSYS* | CYGWIN*) baseline="perf-baseline-windows.json" ;;
esac

echo "==> Checking render counts (${baseline})"
export CRESO_PERF_BIN="$(cargo metadata --locked --format-version=1 --no-deps | python3 -c 'import json,sys; sys.stdout.write(json.load(sys.stdin)["target_directory"]+"/debug")')"
cargo build --locked -p creso-tables -p creso-hex-editor
cargo build --locked -p creso-extension-api --example perf_status --example todo_lint --example data_browser --example text_tools
# Build the test binaries with the workspace feature set and find creso-ui's library tests.
binary="$(cargo test --locked --workspace --lib --no-run --message-format=json \
    | python3 -c '
import json, sys
for line in sys.stdin:
    try:
        message = json.loads(line)
    except ValueError:
        continue
    target = message.get("target") or {}
    if (message.get("reason") == "compiler-artifact" and message.get("executable")
            and target.get("name") == "creso_ui" and "lib" in target.get("kind", [])):
        sys.stdout.write(message["executable"])
')"
if [[ "$OSTYPE" == msys* || "$OSTYPE" == cygwin* ]] && [ -n "${binary}" ]; then
    binary="$(cygpath -u "$binary")"
fi
if [ -z "${binary}" ] || [ ! -x "${binary}" ]; then
    echo "ERROR: creso-ui test binary not found" >&2
    exit 1
fi

scenarios="$("${binary}" --ignored --list perf_harness::scenarios | sed -n 's/: test$//p')"
if [ -z "${scenarios}" ]; then
    echo "ERROR: no perf_harness scenarios found" >&2
    exit 1
fi

cores="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)"
jobs="${CRESO_PERF_JOBS:-$(( cores / 2 ))}"
if [ "${update}" -eq 1 ]; then
    jobs=1
fi
if [ "${jobs}" -lt 1 ]; then jobs=1; fi
if [ "${jobs}" -gt 12 ]; then jobs=12; fi

work="$(mktemp -d "${TMPDIR:-/tmp}/creso-perf.XXXXXX")"
trap 'rm -rf "${work}"' EXIT

# The names in ProviderId::binary_names, and the two CLIs that are used through an adapter.
agent_stubs="${work}/agent-stubs"
agent_calls="${work}/agent-calls.log"
mkdir "${agent_stubs}"
: >"${agent_calls}"
for name in agent agy claude claude-agent-acp codex copilot cursor-agent grok opencode pi pi-acp qwen; do
    printf '#!/bin/sh\necho "%s $*" >>"%s"\nexit 1\n' "${name}" "${agent_calls}" >"${agent_stubs}/${name}"
    chmod +x "${agent_stubs}/${name}"
done

# Runs every `jobs`-th scenario starting at `shard`, in its own sandbox HOME.
run_shard() {
    local shard="$1" sandbox="${work}/sandbox-$1" names
    names="$(printf '%s\n' "${scenarios}" | awk -v n="${jobs}" -v i="${shard}" 'NR % n == i')"
    [ -n "${names}" ] || return 0
    # On Linux the app's folders follow the XDG variables before HOME, so a set XDG_CONFIG_HOME
    # would point the scenarios at the real profile. Give every one of them a place in the sandbox.
    mkdir -p "${sandbox}/run"
    chmod 700 "${sandbox}/run"
    # shellcheck disable=SC2086 # one argument per scenario name
    HOME="${sandbox}" CRESO_DEBUG_PROFILE="${sandbox}" CRESO_PERF_SANDBOX="${sandbox}" CRESO_DISABLE_QUOTA_PROBE=1 \
        CRESO_DISABLE_CLI_SEARCH=1 \
        PATH="${agent_stubs}:${PATH}" \
        XDG_CONFIG_HOME="${sandbox}/.config" XDG_DATA_HOME="${sandbox}/.local/share" \
        XDG_STATE_HOME="${sandbox}/.local/state" XDG_CACHE_HOME="${sandbox}/.cache" \
        XDG_RUNTIME_DIR="${sandbox}/run" \
        "${binary}" --ignored --exact --test-threads=1 ${names} >"${work}/shard-${shard}.log" 2>&1
}

pids=()
for (( shard = 0; shard < jobs; shard++ )); do
    run_shard "${shard}" &
    pids+=("$!")
done
failed=0
for (( shard = 0; shard < jobs; shard++ )); do
    if ! wait "${pids[shard]}"; then
        failed=1
        cat "${work}/shard-${shard}.log" >&2
    fi
done
# Log lines can land between a test's name and its `ok`, so count the summaries instead.
passed="$(cat "${work}"/shard-*.log | tr -d '\r' | awk '/^test result:/ { for (i = 2; i <= NF; i++) if ($i == "passed;") n += $(i - 1) } END { print n + 0 }')"
if [ "${failed}" -ne 0 ]; then
    echo "ERROR: render-count scenarios failed (see above)" >&2
    exit 1
fi
if [ -s "${agent_calls}" ]; then
    echo "ERROR: the scenarios started agent CLIs:" >&2
    sort "${agent_calls}" | uniq -c >&2
    exit 1
fi
echo "${passed} scenarios passed in ${jobs} processes."

# Protocol latency and throughput of the real Tables and Hex Editor processes. Run alone, after the
# render scenarios, so that they do not compete for the CPU. Budgets are ratios (perf-budgets.json).
echo "==> Checking extension protocol budgets (perf-budgets.json)"
cargo test --locked -p creso-extensions --test protocol_perf -- --ignored --test-threads=1 --nocapture

if [ "${update}" -eq 1 ]; then
    echo "Updated crates/creso-ui/${baseline} and crates/creso-ui/perf-budgets.json. Review the diff before committing."
fi
