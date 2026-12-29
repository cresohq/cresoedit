#!/usr/bin/env bash
# Extension bench, sourced by scripts/bench.sh (`--extensions`).
#
# Runs the release binary in throwaway profiles twice: without extensions and with the seven
# first-party extensions installed from `extensions/` builds. Reports cold start (a fresh profile
# with empty caches), warm start, and — after the settle period — RSS, idle CPU, and the number of
# child processes of the whole process tree. Uses the helpers and variables of bench.sh.

# shellcheck disable=SC2154 # the ext_<label>_* results are set with printf -v in ext_scenario
EXPECTED_EXTENSIONS=7
EXT_COLD_RUNS=3
EXT_PACKAGE_DIR=""
EXT_SKIP_PACKAGE_BUILD=0
MAX_EXT_COLD_DELTA_MS=150
MAX_EXT_WARM_DELTA_MS=100
MAX_EXT_RSS_DELTA_MIB=5
MAX_EXT_IDLE_CPU=1.0
MAX_EXT_CHILDREN=0

ext_usage() {
    cat <<EOF

Extension bench (--extensions): compares the app without and with the seven first-party
extensions in throwaway profiles (HOME and XDG folders in a temporary directory).
  --extensions                    Run the extension bench instead of the standard bench
  --ext-cold-runs N               Fresh-profile (cold) starts per configuration (default: ${EXT_COLD_RUNS})
  --ext-packages DIR              Use the extension ZIPs in DIR instead of building them
  --max-ext-cold-delta-ms N       Cold start budget over no extensions, in ms (default: ${MAX_EXT_COLD_DELTA_MS})
  --max-ext-startup-delta-ms N    Warm start budget over no extensions, in ms (default: ${MAX_EXT_WARM_DELTA_MS})
  --max-ext-rss-delta-mib N       Idle RSS budget over no extensions, in MiB (default: ${MAX_EXT_RSS_DELTA_MIB})
  --max-ext-idle-cpu N            Idle CPU % budget with extensions (default: ${MAX_EXT_IDLE_CPU})
  --max-ext-children N            Child processes with extensions and nothing open (default: ${MAX_EXT_CHILDREN})
EOF
}

# Creates the add-on directory of a throwaway profile and prints it (follows creso_core::paths). A
# debug build looks in cresoedit-dev, which is a link to the same folder here.
ext_profile_addons_dir() {
    local base="$1/.local/share"
    if [ "$(uname -s)" = "Darwin" ]; then
        base="$1/Library/Application Support"
    fi
    mkdir -p "${base}/cresoedit/addons"
    ln -sfn cresoedit "${base}/cresoedit-dev"
    echo "${base}/cresoedit/addons"
}

# Builds the extension packages unless --ext-packages was given, then copies each ZIP to
# `<id>.zip` (the name the add-on store loads) in $EXT_READY_DIR.
ext_prepare_packages() {
    local package_dir="${EXT_PACKAGE_DIR}"
    if [ -z "${package_dir}" ]; then
        package_dir="${OUT_DIR}/addons"
        if [ "${EXT_SKIP_PACKAGE_BUILD}" -eq 0 ]; then
            echo "==> Building the extension packages into ${package_dir}..."
            rm -rf "${package_dir}"
            local name
            for name in color-picker github-stars hex-editor image-editor joplin-extension pdf-viewer tables; do
                bash "${ROOT_DIR}/scripts/package-${name}.sh" "${package_dir}" >/dev/null
            done
        fi
    fi
    EXT_READY_DIR="${EXT_WORK}/packages"
    mkdir -p "${EXT_READY_DIR}"
    python3 -I - "${package_dir}" "${EXT_READY_DIR}" "${EXPECTED_EXTENSIONS}" <<'PY'
import re, shutil, sys, zipfile
from pathlib import Path

source, target, expected = Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3])
ids = set()
for archive in sorted(source.glob("*.zip")):
    with zipfile.ZipFile(archive) as package:
        text = package.read("extension.toml").decode("utf-8")
    addon_id = re.search(r'(?m)^id\s*=\s*"([^"]+)"', text).group(1)
    ids.add(addon_id)
    shutil.copy(archive, target / f"{addon_id}.zip")
if len(ids) != expected:
    sys.exit(f"expected {expected} extension packages in {source}, found {len(ids)}: {sorted(ids)}")
PY
}

# Starts the app in profile $1; sets LAUNCH_PID and LAUNCH_MS (exec → first window).
ext_launch() {
    local profile="$1" start_ms
    start_ms="$(now_ms)"
    env HOME="${profile}" CRESO_DISABLE_QUOTA_PROBE=1 \
        CRESO_BUNDLED_ADDONS_DIR="${profile}/bundle" \
        XDG_CONFIG_HOME="${profile}/.config" XDG_DATA_HOME="${profile}/.local/share" \
        XDG_STATE_HOME="${profile}/.local/state" XDG_CACHE_HOME="${profile}/.cache" \
        XDG_RUNTIME_DIR="${profile}/run" \
        "${BIN_PATH}" >/dev/null 2>&1 &
    LAUNCH_PID=$!
    if ! wait_for_window "${LAUNCH_PID}"; then
        ext_stop "${LAUNCH_PID}"
        return 1
    fi
    LAUNCH_MS=$(( $(now_ms) - start_ms ))
}

# Stops the app and everything below it.
ext_stop() {
    local pid="$1" pids
    # shellcheck disable=SC2086
    pids="$(process_tree_pids "${pid}" 2>/dev/null || true)"
    # shellcheck disable=SC2086
    [ -z "${pids}" ] || kill ${pids} 2>/dev/null || true
    wait "${pid}" 2>/dev/null || true
}

# A new empty profile in $1, with the extensions installed when $2 is 1.
ext_fresh_profile() {
    local profile="$1"
    rm -rf "${profile}"
    mkdir -p "${profile}/run" "${profile}/bundle"
    chmod 700 "${profile}/run"
    if [ "$2" -eq 1 ]; then
        local addons
        addons="$(ext_profile_addons_dir "${profile}")"
        cp "${EXT_READY_DIR}"/*.zip "${addons}/"
    fi
}

# Runs one configuration. $1: label (base | ext), $2: 1 to install the extensions.
# Stores ext_<label>_{cold,warm}_median, _rss_mib, _cpu and _children.
ext_scenario() {
    local label="$1" with_ext="$2" profile i
    local cold=() warm=()
    echo "==> ${label}: cold starts (fresh profile each)..."
    for i in $(seq 1 "${EXT_COLD_RUNS}"); do
        profile="${EXT_WORK}/${label}-profile"
        ext_fresh_profile "${profile}" "${with_ext}"
        sleep 0.5
        ext_launch "${profile}" || return 1
        cold+=("${LAUNCH_MS}")
        echo "    cold ${i}/${EXT_COLD_RUNS}: ${LAUNCH_MS} ms"
        ext_stop "${LAUNCH_PID}"
    done
    # The last cold run left its caches in the profile: these starts are warm.
    echo "==> ${label}: warm starts (same profile)..."
    for i in $(seq 1 "${RUNS}"); do
        sleep 0.5
        ext_launch "${profile}" || return 1
        warm+=("${LAUNCH_MS}")
        echo "    warm ${i}/${RUNS}: ${LAUNCH_MS} ms"
        ext_stop "${LAUNCH_PID}"
    done
    echo "==> ${label}: settle ${SETTLE_SECS}s, then sampling..."
    ext_launch "${profile}" || return 1
    sleep "${SETTLE_SECS}"
    local pids rss_kib children cpu
    pids="$(process_tree_pids "${LAUNCH_PID}")"
    rss_kib="$(rss_kib_tree "${LAUNCH_PID}")"
    children=$(( $(wc -w <<<"${pids}") - 1 ))
    cpu="$(sample_idle_cpu "${LAUNCH_PID}" "${IDLE_SAMPLE_SECS}")"
    ext_stop "${LAUNCH_PID}"
    printf -v "ext_${label}_cold" '%s' "$(printf '%s\n' "${cold[@]}" | median_int)"
    printf -v "ext_${label}_warm" '%s' "$(printf '%s\n' "${warm[@]}" | median_int)"
    printf -v "ext_${label}_rss_mib" '%s' "$(python3 -c "print(f'{${rss_kib} / 1024:.1f}')")"
    printf -v "ext_${label}_cpu" '%s' "${cpu}"
    printf -v "ext_${label}_children" '%s' "${children}"
}

run_extension_bench() {
    mkdir -p "${OUT_DIR}"
    EXT_WORK="$(mktemp -d "${TMPDIR:-/tmp}/creso-bench-ext.XXXXXX")"
    trap 'rm -rf "${EXT_WORK}"' EXIT
    local stamp report
    stamp="$(date -u +"%Y%m%dT%H%M%SZ")"
    report="${OUT_DIR}/extensions-${stamp}.txt"

    echo "==> CresoEdit extension bench"
    echo "    binary: ${BIN_PATH}"
    echo "    cold runs=${EXT_COLD_RUNS} warm runs=${RUNS} settle=${SETTLE_SECS}s idle=${IDLE_SAMPLE_SECS}s"
    if [ "$(uname -s)" != "Darwin" ] && ! command -v xdotool >/dev/null && ! command -v wmctrl >/dev/null; then
        echo "ERROR: window detection on Linux needs xdotool or wmctrl (X11/XWayland)." >&2
        exit 1
    fi
    if [ "${SKIP_BUILD}" -eq 0 ]; then
        echo "==> Building release (${BIN_NAME})..."
        build_release
    elif [ ! -x "${BIN_PATH}" ]; then
        echo "ERROR: missing ${BIN_PATH} (build first or drop --skip-build)" >&2
        exit 1
    fi
    ext_prepare_packages
    kill_bench_procs

    ext_scenario base 0
    ext_scenario ext 1

    local cold_delta=$(( ext_ext_cold - ext_base_cold ))
    local warm_delta=$(( ext_ext_warm - ext_base_warm ))
    local rss_delta
    rss_delta="$(python3 -c "print(f'{${ext_ext_rss_mib} - ${ext_base_rss_mib}:.1f}')")"
    {
        echo "CresoEdit extension bench report"
        echo "timestamp_utc: ${stamp}"
        echo "os: $(uname -srm)"
        echo "extensions installed: ${EXPECTED_EXTENSIONS} first-party (from extensions/ builds)"
        echo
        echo "                      no extensions   with extensions   delta"
        printf 'cold_start_ms         %-15s %-17s %s\n' "${ext_base_cold}" "${ext_ext_cold}" "${cold_delta}"
        printf 'warm_start_ms         %-15s %-17s %s\n' "${ext_base_warm}" "${ext_ext_warm}" "${warm_delta}"
        printf 'idle_rss_mib          %-15s %-17s %s\n' "${ext_base_rss_mib}" "${ext_ext_rss_mib}" "${rss_delta}"
        printf 'idle_cpu_percent      %-15s %-17s\n' "${ext_base_cpu}" "${ext_ext_cpu}"
        printf 'child_processes       %-15s %-17s\n' "${ext_base_children}" "${ext_ext_children}"
        echo
        echo "notes:"
        echo "  - Cold = first start of a fresh profile (median of ${EXT_COLD_RUNS}); warm = repeated starts"
        echo "    of that profile (median of ${RUNS}). The OS file cache is not dropped."
        echo "  - RSS, CPU, and children cover the whole process tree after ${SETTLE_SECS}s with nothing open."
    } | tee "${report}"
    echo
    echo "Wrote ${report}"

    if [ "${CHECK_BUDGETS}" -eq 1 ]; then
        python3 -I - "${cold_delta}" "${MAX_EXT_COLD_DELTA_MS}" "${warm_delta}" "${MAX_EXT_WARM_DELTA_MS}" \
            "${rss_delta}" "${MAX_EXT_RSS_DELTA_MIB}" "${ext_ext_cpu}" "${MAX_EXT_IDLE_CPU}" \
            "${ext_ext_children}" "${MAX_EXT_CHILDREN}" <<'PY'
import sys

values = [float(x) for x in sys.argv[1:]]
names = [
    ("ext_cold_delta_ms", "ms"),
    ("ext_warm_delta_ms", "ms"),
    ("ext_rss_delta_mib", "MiB"),
    ("ext_idle_cpu", "%"),
    ("ext_child_processes", ""),
]
failed = False
print("\nExtension budget checks:")
for index, (name, unit) in enumerate(names):
    actual, limit = values[2 * index], values[2 * index + 1]
    ok = actual <= limit
    print(f"  [{'PASS' if ok else 'FAIL'}] {name}: {actual:g} {unit} (budget <= {limit:g} {unit})")
    failed |= not ok
sys.exit(1 if failed else 0)
PY
    fi
}
