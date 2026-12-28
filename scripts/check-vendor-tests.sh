#!/usr/bin/env bash
# Runs the test suite of the vendored gpui-base with the retained renderer (gpui-fast), as
# CresoEdit builds it. The crates in vendor/ are outside the workspace, so `cargo test --workspace`
# does not run it. On Linux also the tests of the renderer's driver choice, a file without
# dependencies whose crate does not build its own suite here. Part of the full ./scripts/check.sh,
# and of --changed when vendor/ changed.
#
#   ./scripts/check-vendor-tests.sh [test filter ...]
set -euo pipefail

cd "$(dirname "$0")/.."

if [ "$(uname -s)" = Linux ]; then
    echo "==> Running the vendored graphics driver choice tests"
    driver_tests="$(mktemp -d)"
    # The rest of the crate uses what looks unused here.
    if ! rustc --edition 2024 --test -A dead_code -o "${driver_tests}/tests" \
        vendor/gpui-fast-wgpu/src/fast/vulkan_drivers.rs || ! "${driver_tests}/tests" --quiet; then
        rm -rf "${driver_tests}"
        exit 1
    fi
    rm -rf "${driver_tests}"
fi

crate=vendor/gpui-base
# Outside the workspace, Cargo would build into the crate's own folder.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${PWD}/target}"

# The crate has no lock file of its own: start from the workspace's, so the suite runs with the
# versions the app uses. Cargo adds the few packages only the tests need (this asks crates.io).
trap 'rm -f "${crate}/Cargo.lock"' EXIT
cp Cargo.lock "${crate}/Cargo.lock"

# [patch.crates-io] of the root manifest does not apply outside the workspace. Cargo resolves
# relative paths in --config against the current folder.
patches=()
for dir in vendor/*/; do
    name="$(basename "${dir}")"
    # The crate itself, and what builds on it: Cargo warns about patches it does not need.
    case "${name}" in gpui-base | gpui-component* | gpui-kit* | gpui-pre-macros) continue ;; esac
    patches+=(--config "patch.crates-io.${name}.path='vendor/${name}'")
done

suite=(--manifest-path "${crate}/Cargo.toml" --no-default-features
    --features test-support --lib --tests --no-fail-fast)

echo "==> Running the vendored gpui-base tests"
if cargo nextest --version >/dev/null 2>&1; then
    cargo nextest run "${patches[@]}" "${suite[@]}" \
        --status-level fail --final-status-level slow "$@"
else
    cargo test "${patches[@]}" "${suite[@]}" -- "$@"
fi
