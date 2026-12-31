#!/usr/bin/env bash
set -euo pipefail
# shellcheck source=scripts/modern-python.sh
. "$(dirname "${BASH_SOURCE[0]}")/modern-python.sh"

# Ensure ~/.cargo/bin is on PATH when invoked from non-login shells.
if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi

cd "$(dirname "$0")/.."

. ./scripts/windows-python.sh

# Runs one of the slow steps and goes on when it fails, so that one run shows every problem instead of
# only the first. `finish_steps` fails at the end.
failed_steps=()
step() {
    local status=0
    # `set -e` does not work inside a function called in a condition, so the subshell stands alone.
    set +e
    (set -e; "$@")
    status=$?
    set -e
    case "${status}" in
        0) ;;
        130 | 143) exit "${status}" ;; # stopped by the user
        *)
            echo "FAILED: $*" >&2
            failed_steps+=("$*")
            ;;
    esac
}

finish_steps() {
    [ "${#failed_steps[@]}" -gt 0 ] || return 0
    echo "CHECKS FAILED in ${#failed_steps[@]} step(s), the output is above:" >&2
    printf '  %s\n' "${failed_steps[@]}" >&2
    exit 1
}

# Runs every argument as a command, several at once, and fails when one of them does. Prints the output
# of those that failed, and of the others only the warnings. They must not share files.
run_side_by_side() {
    local output index=0 failed=0 most command
    local pids=()
    most="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
    output="$(mktemp -d)"
    for command in "$@"; do
        while [ "$(jobs -rp | wc -l)" -ge "${most}" ]; do sleep 0.05; done
        (set -e; eval "${command}") >"${output}/${index}" 2>&1 &
        pids+=("$!")
        index=$((index + 1))
    done
    index=0
    for command in "$@"; do
        if wait "${pids[${index}]}"; then
            echo "    ok: ${command}"
            grep -E '^(WARN|WARNING|NOTE)\b' "${output}/${index}" || true
        else
            echo "    FAILED: ${command}" >&2
            cat "${output}/${index}" >&2
            failed=1
        fi
        index=$((index + 1))
    done
    rm -rf "${output}"
    return "${failed}"
}

audit_sources() {
    local audit_failed=0

    check_pattern() {
        local label="$1" pattern="$2" status=0
        grep -rnE --include='*.rs' "${pattern}" crates || status=$?
        case "$status" in
            0)
                echo "ERROR: Forbidden pattern detected (${label})" >&2
                audit_failed=1
                ;;
            1) ;;
            *) return "$status" ;;
        esac
    }

    check_pattern "unsafe block/fn" '\bunsafe\b'
    check_pattern "#[allow(...)] attribute" '#!?\[allow\('
    check_pattern "todo! macro" '\btodo![[:space:]]*\('
    check_pattern "unimplemented! macro" '\bunimplemented![[:space:]]*\('
    check_pattern "dbg! macro" '\bdbg![[:space:]]*\('
    # Statement-position print macros avoid matching snippets in test strings.
    check_pattern "print!/println!/eprint!/eprintln! (use tracing)" '^[[:space:]]*e?print(ln)?[[:space:]]*!'
    check_pattern "process::exit" '\bprocess[[:space:]]*::[[:space:]]*exit\b'
    # No OS alert sheets: confirmations and choices use in-app dialogs (AGENTS.md §1).
    check_pattern "OS system modal (PromptLevel/PromptButton/set_prompt_builder)" '\b(PromptLevel|PromptButton|set_prompt_builder)\b'

    # Keep Wasmtime engines centralized (shared OnceLock per engine config).
    local wasm_engines
    wasm_engines="$(grep -rnE --include='*.rs' '(^|[^A-Za-z0-9_])(wasmtime::)?Engine::(new|default)\b' crates \
        | grep -vE '^crates/creso-ui/src/language_addons\.rs:' \
        | grep -vE '^crates/creso-extensions/src/editor_api\.rs:' || true)"
    if [ -n "${wasm_engines}" ]; then
        echo "${wasm_engines}" >&2
        echo "ERROR: Unauthorized Wasmtime Engine construction (reuse shared engine in language_addons.rs or editor_api.rs)" >&2
        audit_failed=1
    fi

    # The macOS bundle and every Linux package render the same notices template.
    if grep -niE '\b(macos|linux|windows)\b' licenses/dependencies.hbs >&2; then
        echo "ERROR: licenses/dependencies.hbs names a platform, but every package uses it." >&2
        audit_failed=1
    fi

    # UI-thread blocking debt (crates/creso-ui/clippy.toml `disallowed-methods`): existing
    # exceptions carry this reason and may only shrink. Lower the limit after every fix.
    local legacy_ui_io_limit=10 legacy_ui_io
    legacy_ui_io="$(grep -rho 'legacy UI-thread I/O' crates/creso-ui*/src crates/creso-chats*/src | wc -l | tr -d '[:space:]')"
    if [ "${legacy_ui_io}" -gt "${legacy_ui_io_limit}" ]; then
        grep -rn 'legacy UI-thread I/O' crates/creso-ui*/src crates/creso-chats*/src >&2
        echo "ERROR: New 'legacy UI-thread I/O' exception (${legacy_ui_io} > ${legacy_ui_io_limit}). Move the blocking call to the background executor." >&2
        audit_failed=1
    elif [ "${legacy_ui_io}" -lt "${legacy_ui_io_limit}" ]; then
        echo "ERROR: 'legacy UI-thread I/O' exceptions shrank to ${legacy_ui_io}. Lower legacy_ui_io_limit in scripts/check.sh." >&2
        audit_failed=1
    fi

    # Clippy reads only the nearest clippy.toml, so every UI crate repeats these settings.
    # The creso-chats crates run on the UI thread of the editor too, but do not know the kit.
    local ui_crate config ignored
    for ui_crate in crates/creso-ui*/ crates/creso-chats*/; do
        config="${ui_crate}clippy.toml"
        case "${ui_crate}" in crates/creso-chats*) ignored='/creso_kit/d' ;; *) ignored='' ;; esac
        if [ ! -f "${config}" ]; then
            echo "ERROR: Missing ${config}" >&2
            audit_failed=1
            continue
        fi
        if ! diff <(sed -n '/^doc-valid-idents/,/^]/p' clippy.toml) \
            <(sed -n '/^doc-valid-idents/,/^]/p' "${config}") >/dev/null; then
            echo "ERROR: doc-valid-idents in ${config} differ from clippy.toml" >&2
            audit_failed=1
        fi
        if ! diff <(sed -n '/^disallowed-methods/,/^]/p' crates/creso-ui/clippy.toml | sed "${ignored}") \
            <(sed -n '/^disallowed-methods/,/^]/p' "${config}") >/dev/null; then
            echo "ERROR: disallowed-methods in ${config} differ from crates/creso-ui/clippy.toml" >&2
            audit_failed=1
        fi
    done

    if [ "${audit_failed}" -ne 0 ]; then
        echo "FAILED: Anti-shortcut audit rejected the codebase." >&2
        return 1
    fi
}

# Every crate in vendor/ must replace its crates.io release. When an upgrade requires a different
# version, Cargo silently ignores the [patch.crates-io] entry and the local fixes disappear.
# Cargo.lock covers every platform.
check_vendor_patches() {
    local dir name source_line
    for dir in vendor/*/; do
        [ -f "${dir}Cargo.toml" ] || continue
        name="$(basename "$dir")"
        source_line="$(awk -v n="$name" '
            $0 == "name = \"" n "\"" { found = 1; next }
            found && /^source = / { print; exit }
            found && /^$/ { exit }
        ' Cargo.lock)"
        if [ -n "$source_line" ] || ! grep -qx "name = \"${name}\"" Cargo.lock; then
            echo "ERROR: vendor/${name} is not used: [patch.crates-io] no longer matches the version" >&2
            echo "       the dependency graph requires. Re-apply the patch (see vendor/README.md)." >&2
            return 1
        fi
    done
}

# Checks that read sources and scripts only. They take seconds, so every mode runs them, and first: a
# failure here ends the run before the slow steps, with everything that is wrong.
lint_sources() {
    echo "==> Checking sources and testing scripts"
    local checks=(
        "check_vendor_patches"
        "python3 -I scripts/test-check-kit.py"
        "python3 -I scripts/check-kit.py"
        "./scripts/check-file-sizes.sh"
        "python3 scripts/check-workspace-structure.py"
        "python3 -I scripts/test-addon-catalog.py"
        "python3 -I scripts/test-extension-submission.py"
        "python3 -I scripts/test-extension-releases.py"
        "python3 -I scripts/test-bundled-color-picker.py"
        "python3 -I scripts/test-extension-template.py"
        "python3 -I scripts/check-extension-template.py"
        "python3 -I scripts/test-sdk-release.py"
        "python3 -I scripts/sdk-release.py check"
        "python3 -I scripts/test-workflows.py"
        "python3 -I scripts/test-prune-merged-branches.py"
        "python3 -I scripts/test-release-followups.py"
        "python3 -I scripts/test-mobile-release.py"
        "python3 -I scripts/test-ios-release.py"
        "python3 -I scripts/mobile-release.py check"
        "python3 -I scripts/test-package-cli.py"
        "python3 -I scripts/test-prune-build-units.py"
        "python3 -I scripts/test-try-build.py"
        "python3 -I scripts/test-install-macos.py"
        "python3 -I scripts/test-bench.py"
        "python3 -I scripts/test-bench-editors.py"
        "python3 -I scripts/test-bench-app.py"
        "python3 -I scripts/test-bench-macos.py"
        "python3 -I scripts/test-function-order.py"
        "./scripts/check-assets.sh"
        "audit_sources"
        "python3 -I scripts/test-check-dropped-errors.py"
        # Places that forget why reading, writing, parsing, or a program failed (AGENTS.md §2). The rest
        # were looked at and are harmless. The count may only shrink: lower it after every fix.
        "python3 -I scripts/check-dropped-errors.py --limit 96"
        "python3 -I scripts/test-check-ui-texts.py"
        "python3 -I scripts/check-ui-texts.py"
        "python3 -I scripts/test-check-features.py"
        "python3 -I scripts/check-features.py"
        "python3 -I scripts/test-reference-screenshots.py"
        "python3 -I scripts/test-modern-python.py"
        "python3 -I scripts/test-check-scope.py"
        "python3 -I scripts/test-failed-tests.py"
        "cargo fmt --all -- --check"
    )
    run_side_by_side "${checks[@]}"
}

# The SDK is published on crates.io: it must package and build on its own, outside the workspace.
check_sdk_package() {
    echo "==> Packaging the extension SDK on its own"
    python3 -I scripts/sdk-release.py package
}

clippy_workspace() {
    echo "==> Running Clippy"
    cargo clippy --locked --workspace --all-targets -- -D warnings
    # Tests that need a graphics driver or a desktop are left out of `--all-targets`.
    # `--workspace` keeps the features, so nothing is checked a second time.
    cargo clippy --locked --workspace --test rendering --test native_shutdown -- -D warnings
}

# Checks the Rust documentation of the given packages. Not for the kit: many links in the comments it
# came with lead nowhere.
check_docs() {
    echo "==> Checking Rust documentation"
    RUSTDOCFLAGS="-D warnings" cargo doc --locked "$@" --no-deps --document-private-items
}

lint() {
    lint_sources
    step check_sdk_package
    step clippy_workspace
    step check_docs --workspace --exclude 'creso-kit*'
}

# The Remote Companion PWA ships plain JavaScript with `node:test` suites. Node is optional
# locally (skipped with a warning); CI sets CRESO_REQUIRE_NODE=1 so a missing Node fails.
test_companion_js() {
    echo "==> Running Remote Companion JavaScript tests"
    if ! command -v node >/dev/null 2>&1; then
        if [ "${CRESO_REQUIRE_NODE:-0}" = "1" ]; then
            echo "ERROR: node is required (CRESO_REQUIRE_NODE=1) to run the Remote Companion tests" >&2
            return 1
        fi
        echo "WARNING: node not found; skipping the Remote Companion JavaScript tests" >&2
        return 0
    fi
    # The glob form is required: `node --test <dir>` does not find `*.test.mjs` on every Node version.
    node --test crates/creso-remote/tests/*.test.mjs
}

# Runs the Rust tests for the given cargo package arguments (`--workspace` or `-p a -p b`).
# cargo-nextest runs the test binaries in parallel (cargo test runs them one after another);
# without it, cargo test runs them. After a failure it prints the command for the failed tests alone.
run_rust_tests() {
    if cargo nextest --version >/dev/null 2>&1; then
        local report status=0
        report="$(cargo metadata --locked --format-version=1 --no-deps \
            | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/nextest/default/junit.xml"
        rm -f "${report}"
        cargo nextest run --locked "$@" --no-fail-fast --status-level fail --final-status-level slow || status=$?
        if [ "${status}" -ne 0 ]; then
            python3 -I scripts/failed-tests.py "${report}" "$@"
            return "${status}"
        fi
    else
        echo "NOTE: cargo-nextest not found, running tests one binary at a time (cargo install --locked cargo-nextest)" >&2
        cargo test --locked "$@"
    fi
}

# nextest skips doctests. Without it, `cargo test` has run them already.
run_doctests() {
    if cargo nextest --version >/dev/null 2>&1; then
        echo "==> Running documentation tests"
        cargo test --locked "$@" --doc
    fi
}

test_workspace() {
    echo "==> Running workspace tests"
    step run_rust_tests --workspace
    step run_doctests --workspace
    step test_companion_js
    step ./scripts/perf-check.sh
}

check_dependencies() {
    echo "==> Checking dependencies with cargo-deny"
    if ! command -v cargo-deny >/dev/null 2>&1; then
        echo "ERROR: Install cargo-deny with: cargo install --locked cargo-deny --version 0.22.2" >&2
        return 1
    fi
    # A second version of a package fails unless `skip` in deny.toml gives the reason, and so does an
    # entry there that is no longer needed.
    cargo deny --locked --log-level error check --show-stats -D unmatched-skip -D unnecessary-skip
}

# Quick check while working on a change: the source checks, then Clippy, rustdoc, and tests only
# for the packages the change touches plus every package that depends on them (see
# scripts/check-scope.py). Not a merge gate: run the full check once before merging.
# `quick --small` leaves out the dependents and is the merge gate for small changes (AGENTS.md §5).
quick() {
    local scope
    scope="$(python3 scripts/check-scope.py "$@")"
    eval "${scope}"
    echo "==> Scope: ${REASON}"
    lint_sources
    if [ -n "${PACKAGES}" ]; then
        local package_args=()
        if [ "${FULL}" = "1" ]; then
            # Same package selection (and feature set) as the full check, so nothing is rebuilt.
            package_args=(--workspace)
        else
            for package in ${PACKAGES}; do
                package_args+=(-p "${package}")
            done
        fi
        echo "==> Running Clippy (${PACKAGES})"
        step cargo clippy --locked "${package_args[@]}" --all-targets -- -D warnings
        # Not for the kit, as in `lint`.
        local doc_args=()
        if [ "${FULL}" = "1" ]; then
            doc_args=(--workspace --exclude 'creso-kit*')
        else
            for package in ${PACKAGES}; do
                case "${package}" in creso-kit*) ;; *) doc_args+=(-p "${package}") ;; esac
            done
        fi
        if [ "${#doc_args[@]}" -gt 0 ]; then
            step check_docs "${doc_args[@]}"
        fi
        echo "==> Running tests (${PACKAGES})"
        step run_rust_tests "${package_args[@]}"
        # Only packages with a library have doctests.
        local doctest_args=()
        if [ "${FULL}" = "1" ]; then
            doctest_args=(--workspace)
        else
            for package in ${LIBS}; do
                doctest_args+=(-p "${package}")
            done
        fi
        if [ "${#doctest_args[@]}" -gt 0 ]; then
            step run_doctests "${doctest_args[@]}"
        fi
    fi
    if [ "${SDK}" = "1" ]; then
        step check_sdk_package
    fi
    if [ "${PERF}" = "1" ]; then
        step ./scripts/perf-check.sh
    fi
    if [ "${JS}" = "1" ]; then
        step test_companion_js
    fi
    if [ "${DENY}" = "1" ]; then
        step check_dependencies
    fi
}

if [ "${1:-}" = "--changed" ]; then
    quick
    finish_steps
    echo "QUICK CHECKS PASSED (not a merge gate: run ./scripts/check.sh before merging)."
    exit 0
fi

if [ "${1:-}" = "--small" ]; then
    quick --small
    finish_steps
    echo "SMALL CHANGE CHECKS PASSED."
    exit 0
fi

case "${1:-all}" in
    all)
        lint
        test_workspace
        step check_dependencies
        ;;
    lint) lint ;;
    test) test_workspace ;;
    *)
        echo "Usage: $0 [all|lint|test|--changed|--small]" >&2
        exit 2
        ;;
esac
finish_steps

echo "==> Pruning oversized build caches"
./scripts/prune-build-artifacts.sh --quiet

echo "CHECKS PASSED."
