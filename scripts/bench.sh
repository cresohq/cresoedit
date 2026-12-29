#!/usr/bin/env bash
# CresoEdit local bench: release startup + process-tree memory (+ idle CPU).
# No typing-latency (keypress) — comparable to idle/startup IDE benches.
set -euo pipefail

if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
BIN_NAME="cresoedit"
PROCESS_NAME="cresoedit"
RUNS=5
SETTLE_SECS=30
IDLE_SAMPLE_SECS=5
SKIP_BUILD=0
TIMEOUT_SECS=60
OUT_DIR="${ROOT_DIR}/target/bench"
CHECK_BUDGETS=0
MAX_STARTUP_MS=800
MAX_RSS_MIB=220
MAX_IDLE_CPU=2.0
MAX_BINARY_MIB=75
EXTENSIONS=0
# shellcheck source=scripts/bench-extensions.sh
source "${ROOT_DIR}/scripts/bench-extensions.sh"

usage() {
    cat <<EOF
Usage: $(basename "$0") [options]

Measures CresoEdit release startup (exec → first window) and process-tree
memory after a settle period. Typing latency is intentionally omitted.

Options:
  --runs N            Startup iterations (default: ${RUNS})
  --settle N          Seconds to wait before memory sample (default: ${SETTLE_SECS})
  --idle N            Seconds of idle CPU sampling after settle (default: ${IDLE_SAMPLE_SECS})
  --timeout N         Max seconds waiting for first window (default: ${TIMEOUT_SECS})
  --skip-build        Use existing target/release/${BIN_NAME}
  --out DIR           Report directory (default: target/bench)
  --check-budgets     Fail if startup, RSS, idle CPU, or binary size exceed budgets
  --max-startup-ms N  Median startup budget in ms (default: ${MAX_STARTUP_MS})
  --max-rss-mib N     Idle process-tree RSS budget in MiB (default: ${MAX_RSS_MIB})
  --max-idle-cpu N    Idle CPU % budget (default: ${MAX_IDLE_CPU})
  --max-binary-mib N  Release binary size budget in MiB (default: ${MAX_BINARY_MIB})
  -h, --help          Show this help
EOF
    ext_usage
}

while [ $# -gt 0 ]; do
    case "$1" in
        --runs)
            RUNS="${2:?}"
            shift 2
            ;;
        --settle)
            SETTLE_SECS="${2:?}"
            shift 2
            ;;
        --idle)
            IDLE_SAMPLE_SECS="${2:?}"
            shift 2
            ;;
        --timeout)
            TIMEOUT_SECS="${2:?}"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --out)
            OUT_DIR="${2:?}"
            shift 2
            ;;
        --check-budgets)
            CHECK_BUDGETS=1
            shift
            ;;
        --max-startup-ms)
            MAX_STARTUP_MS="${2:?}"
            shift 2
            ;;
        --max-rss-mib)
            MAX_RSS_MIB="${2:?}"
            shift 2
            ;;
        --max-idle-cpu)
            MAX_IDLE_CPU="${2:?}"
            shift 2
            ;;
        --max-binary-mib)
            MAX_BINARY_MIB="${2:?}"
            shift 2
            ;;
        --extensions)
            EXTENSIONS=1
            shift
            ;;
        --ext-cold-runs)
            EXT_COLD_RUNS="${2:?}"
            shift 2
            ;;
        --ext-packages)
            EXT_PACKAGE_DIR="${2:?}"
            shift 2
            ;;
        --ext-skip-package-build)
            EXT_SKIP_PACKAGE_BUILD=1
            shift
            ;;
        --max-ext-cold-delta-ms)
            MAX_EXT_COLD_DELTA_MS="${2:?}"
            shift 2
            ;;
        --max-ext-startup-delta-ms)
            MAX_EXT_WARM_DELTA_MS="${2:?}"
            shift 2
            ;;
        --max-ext-rss-delta-mib)
            MAX_EXT_RSS_DELTA_MIB="${2:?}"
            shift 2
            ;;
        --max-ext-idle-cpu)
            MAX_EXT_IDLE_CPU="${2:?}"
            shift 2
            ;;
        --max-ext-children)
            MAX_EXT_CHILDREN="${2:?}"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

if [ "$(uname -s)" != "Darwin" ] && [ "${EXTENSIONS}" -eq 0 ]; then
    echo "ERROR: the standard bench supports macOS only; use --extensions on Linux." >&2
    exit 1
fi

BIN_PATH="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/release/${BIN_NAME}"

# Builds the program as the packages have it: on Linux with its functions in the order of their use.
build_release() {
    local linker=()
    if [ "$(uname -s)" = Linux ]; then
        linker=(-C linker="${ROOT_DIR}/scripts/link-ordered.py")
    fi
    # Without elements, `"${linker[@]}"` is an error in the old Bash of macOS.
    cargo rustc --release --manifest-path "${ROOT_DIR}/Cargo.toml" --package creso-app \
        --bin "${BIN_NAME}" -- ${linker[@]+"${linker[@]}"}
}

now_ms() {
    python3 -c 'import time; print(int(time.time() * 1000))'
}

median_int() {
    # stdin: one integer per line → median (average of two middle values if even)
    python3 -c '
import sys
vals = sorted(int(x) for x in sys.stdin.read().split() if x.strip())
if not vals:
    raise SystemExit("no values")
n = len(vals)
if n % 2:
    print(vals[n // 2])
else:
    print((vals[n // 2 - 1] + vals[n // 2]) // 2)
'
}

bench_pid=""
stop_bench_child() {
    [ -n "${bench_pid}" ] || return 0
    # A signal can get lost while the program is still starting, so repeat it until it is gone.
    while jobs -p | grep -Fxq "${bench_pid}" && kill "${bench_pid}" 2>/dev/null; do
        sleep 0.05
    done
    wait "${bench_pid}" 2>/dev/null || true
    bench_pid=""
}

check_session() {
    if ps -axo comm= | grep -Fx "${BIN_PATH}" >/dev/null; then
        echo "Already running: ${BIN_PATH}. Close it before benchmarking." >&2
        return 1
    fi
}

window_count() {
    local pid="$1"
    if [ "$(uname -s)" != "Darwin" ]; then
        # X11 or XWayland only; bench-extensions.sh checks that a tool is installed.
        if command -v xdotool >/dev/null; then
            xdotool search --onlyvisible --pid "${pid}" 2>/dev/null | wc -l | tr -d '[:space:]'
        else
            wmctrl -lp 2>/dev/null | awk -v pid="${pid}" '$3 == pid' | wc -l | tr -d '[:space:]'
        fi
        return 0
    fi
    osascript -e "
tell application \"System Events\"
  try
    set proc to first process whose unix id is ${pid}
    return count of windows of proc
  on error
    return 0
  end try
end tell
" 2>/dev/null | tr -d '[:space:]'
}

wait_for_window() {
    local pid="$1"
    local deadline_ms
    deadline_ms=$(( $(now_ms) + TIMEOUT_SECS * 1000 ))
    while [ "$(now_ms)" -lt "${deadline_ms}" ]; do
        if ! kill -0 "${pid}" 2>/dev/null; then
            echo "process exited before window appeared" >&2
            return 1
        fi
        local count
        count="$(window_count "${pid}")"
        if [ -n "${count}" ] && [ "${count}" -ge 1 ] 2>/dev/null; then
            return 0
        fi
        sleep 0.02
    done
    echo "timed out after ${TIMEOUT_SECS}s waiting for first window (pid=${pid})" >&2
    return 1
}

process_tree_pids() {
    local root_pid="$1"
    python3 - "${root_pid}" <<'PY'
import subprocess, sys
root = int(sys.argv[1])
out = subprocess.check_output(["ps", "-axo", "pid=,ppid="], text=True)
children = {}
for line in out.splitlines():
    parts = line.split()
    if len(parts) != 2:
        continue
    pid, ppid = int(parts[0]), int(parts[1])
    children.setdefault(ppid, []).append(pid)
seen = []
stack = [root]
while stack:
    pid = stack.pop()
    if pid in seen:
        continue
    seen.append(pid)
    stack.extend(children.get(pid, []))
print(" ".join(str(p) for p in seen))
PY
}

rss_kib_tree() {
    local root_pid="$1"
    local pids
    pids="$(process_tree_pids "${root_pid}")"
    if [ -z "${pids}" ]; then
        echo 0
        return
    fi
    # ps -o rss= is KiB on macOS
    # shellcheck disable=SC2086
    ps -o rss= -p ${pids} 2>/dev/null | awk '{s+=$1} END {printf "%d", s+0}'
}

sample_idle_cpu() {
    local root_pid="$1"
    local seconds="$2"
    python3 - "${root_pid}" "${seconds}" <<'PY'
import subprocess, sys, time

root = int(sys.argv[1])
seconds = float(sys.argv[2])

def tree_pids(root_pid: int) -> list[int]:
    out = subprocess.check_output(["ps", "-axo", "pid=,ppid="], text=True)
    children: dict[int, list[int]] = {}
    for line in out.splitlines():
        parts = line.split()
        if len(parts) != 2:
            continue
        pid, ppid = int(parts[0]), int(parts[1])
        children.setdefault(ppid, []).append(pid)
    seen: list[int] = []
    stack = [root_pid]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.append(pid)
        stack.extend(children.get(pid, []))
    return seen

def cpu_seconds(pids: list[int]) -> float:
    if not pids:
        return 0.0
    out = subprocess.check_output(["ps", "-o", "pid=,time=", "-p", ",".join(map(str, pids))], text=True)
    total = 0.0
    for line in out.splitlines():
        parts = line.split()
        if len(parts) < 2:
            continue
        t = parts[1]
        # [[dd-]hh:]mm:ss
        days = 0
        if "-" in t:
            d, t = t.split("-", 1)
            days = int(d)
        bits = [float(x) for x in t.split(":")]
        if len(bits) == 3:
            h, m, s = bits
        elif len(bits) == 2:
            h, m, s = 0, bits[0], bits[1]
        else:
            continue
        total += days * 86400 + h * 3600 + m * 60 + s
    return total

pids = tree_pids(root)
if not pids:
    print("0.0")
    raise SystemExit(0)
start = cpu_seconds(pids)
time.sleep(seconds)
pids = tree_pids(root)
end = cpu_seconds(pids)
# percent of one core averaged over the interval
pct = max(0.0, (end - start) / seconds) * 100.0
print(f"{pct:.1f}")
PY
}

display_summary() {
    python3 <<'PY'
import re
import subprocess

text = subprocess.check_output(["system_profiler", "SPDisplaysDataType"], text=True)
blocks = re.split(r"\n(?=        \S)", text)
mains = []
others = []
for block in blocks:
    name_m = re.search(r"^\s{8}([^\n:]+):\s*$", block, re.M)
    res_m = re.search(r"UI Looks like:\s*(.+)", block)
    main = "Main Display: Yes" in block
    if not name_m or not res_m:
        continue
    line = f"{name_m.group(1).strip()}: {res_m.group(1).strip()}"
    (mains if main else others).append(line)
for line in mains + others:
    print(line)
PY
}

if [ "${EXTENSIONS}" -eq 1 ]; then
    run_extension_bench
    exit 0
fi

echo "==> CresoEdit bench"
echo "    binary: ${BIN_PATH}"
echo "    runs=${RUNS} settle=${SETTLE_SECS}s idle=${IDLE_SAMPLE_SECS}s"

if [ "${SKIP_BUILD}" -eq 0 ]; then
    echo "==> Building release (${BIN_NAME})..."
    build_release
else
    if [ ! -x "${BIN_PATH}" ]; then
        echo "ERROR: missing ${BIN_PATH} (build first or drop --skip-build)" >&2
        exit 1
    fi
    echo "==> Skipping build (using existing release binary)"
fi

mkdir -p "${OUT_DIR}"
STAMP="$(date -u +"%Y%m%dT%H%M%SZ")"
REPORT="${OUT_DIR}/report-${STAMP}.txt"
CSV="${OUT_DIR}/startup-${STAMP}.csv"

check_session
trap stop_bench_child EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

startup_ms_list=()
echo "index,startup_ms" > "${CSV}"

echo "==> Startup runs (exec → first window)..."
for i in $(seq 1 "${RUNS}"); do
    sleep 0.5
    start_ms="$(now_ms)"
    "${BIN_PATH}" >/dev/null 2>&1 &
    bench_pid=$!
    pid=${bench_pid}
    if ! wait_for_window "${pid}"; then
        exit 1
    fi
    end_ms="$(now_ms)"
    elapsed=$((end_ms - start_ms))
    startup_ms_list+=("${elapsed}")
    echo "${i},${elapsed}" >> "${CSV}"
    echo "    run ${i}/${RUNS}: ${elapsed} ms (pid=${pid})"
    stop_bench_child
done

median_startup="$(printf '%s\n' "${startup_ms_list[@]}" | median_int)"
min_startup="$(printf '%s\n' "${startup_ms_list[@]}" | sort -n | head -1)"
max_startup="$(printf '%s\n' "${startup_ms_list[@]}" | sort -n | tail -1)"

echo "==> Memory / idle sample (settle ${SETTLE_SECS}s)..."
sleep 0.5
"${BIN_PATH}" >/dev/null 2>&1 &
bench_pid=$!
mem_pid=${bench_pid}
if ! wait_for_window "${mem_pid}"; then
    exit 1
fi
sleep "${SETTLE_SECS}"
rss_kib="$(rss_kib_tree "${mem_pid}")"
rss_mib="$(python3 -c "print(f'{${rss_kib} / 1024:.1f}')")"
idle_cpu="$(sample_idle_cpu "${mem_pid}" "${IDLE_SAMPLE_SECS}")"
tree_pids="$(process_tree_pids "${mem_pid}")"
proc_count="$(echo "${tree_pids}" | wc -w | tr -d ' ')"
stop_bench_child

displays="$(display_summary || true)"

binary_bytes="$(wc -c < "${BIN_PATH}" | tr -d ' ')"
binary_mib="$(python3 -c "print(f'{${binary_bytes} / (1024 * 1024):.1f}')")"

{
    echo "CresoEdit bench report"
    echo "timestamp_utc: ${STAMP}"
    echo "host: $(scutil --get ComputerName 2>/dev/null || hostname)"
    echo "os: $(sw_vers -productName) $(sw_vers -productVersion) ($(uname -m))"
    echo "binary: ${BIN_PATH} (${binary_mib} MiB)"
    echo "process_name: ${PROCESS_NAME}"
    echo
    echo "displays:"
    if [ -n "${displays}" ]; then
        echo "${displays}" | sed 's/^/  /'
    else
        echo "  (unavailable)"
    fi
    echo
    echo "startup_ms (exec → first window, n=${RUNS}):"
    echo "  median: ${median_startup}"
    echo "  min:    ${min_startup}"
    echo "  max:    ${max_startup}"
    echo "  samples: ${startup_ms_list[*]}"
    echo
    echo "memory_after_settle:"
    echo "  settle_secs: ${SETTLE_SECS}"
    echo "  process_count: ${proc_count}"
    echo "  rss_kib: ${rss_kib}"
    echo "  rss_mib: ${rss_mib}"
    echo
    echo "idle_cpu_percent_one_core:"
    echo "  sample_secs: ${IDLE_SAMPLE_SECS}"
    echo "  avg: ${idle_cpu}"
    echo
    echo "notes:"
    echo "  - Release build only; empty window (no project path CLI yet)."
    echo "  - Memory is summed RSS of the process tree (KiB from ps)."
    echo "  - Typing latency intentionally not measured."
    echo "  - Compare Cursor/Zed separately with the same settle/display."
} | tee "${REPORT}"

echo
echo "Wrote ${REPORT}"
echo "Wrote ${CSV}"

if [ "${CHECK_BUDGETS}" -eq 1 ]; then
    python3 - "${median_startup}" "${MAX_STARTUP_MS}" "${rss_mib}" "${MAX_RSS_MIB}" \
        "${idle_cpu}" "${MAX_IDLE_CPU}" "${binary_mib}" "${MAX_BINARY_MIB}" <<'PY'
import sys

startup_ms, max_startup_ms = float(sys.argv[1]), float(sys.argv[2])
rss_mib, max_rss_mib = float(sys.argv[3]), float(sys.argv[4])
idle_cpu, max_idle_cpu = float(sys.argv[5]), float(sys.argv[6])
binary_mib, max_binary_mib = float(sys.argv[7]), float(sys.argv[8])

checks = [
    ("startup_ms", startup_ms, max_startup_ms, "ms"),
    ("rss_mib", rss_mib, max_rss_mib, "MiB"),
    ("idle_cpu", idle_cpu, max_idle_cpu, "%"),
    ("binary_mib", binary_mib, max_binary_mib, "MiB"),
]

failed = False
print("\nBudget checks:")
for name, actual, limit, unit in checks:
    ok = actual <= limit
    status = "PASS" if ok else "FAIL"
    print(f"  [{status}] {name}: {actual} {unit} (budget <= {limit} {unit})")
    if not ok:
        failed = True

if failed:
    sys.exit(1)
PY
fi
