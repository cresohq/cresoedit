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

audit_sources() {
    local audit_failed=0

    check_pattern() {
        local label="$1" pattern="$2" status=0
        grep -rnE --include='*.rs' "${pattern}" crates extensions || status=$?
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
    wasm_engines="$(grep -rnE --include='*.rs' '(^|[^A-Za-z0-9_])(wasmtime::)?Engine::(new|default)\b' crates extensions \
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

# Checks that read sources and scripts only. They take seconds, so every mode runs them.
lint_sources() {
    echo "==> Checking patched vendor crates are in use"
    check_vendor_patches

    echo "==> Checking that the UI kit stands on its own"
    python3 -I scripts/test-check-kit.py
    python3 -I scripts/check-kit.py

    echo "==> Checking Rust source file sizes"
    ./scripts/check-file-sizes.sh
    python3 scripts/check-workspace-structure.py

    echo "==> Testing extension packaging and catalog scripts"
    python3 -I scripts/test-addon-catalog.py
    python3 -I scripts/test-extension-submission.py
    python3 -I scripts/test-extension-releases.py
    python3 -I scripts/test-bundled-color-picker.py
    python3 -I scripts/extensions-to-release.py --check

    echo "==> Checking the extension template against the documented SDK"
    python3 -I scripts/test-extension-template.py
    python3 -I scripts/check-extension-template.py

    echo "==> Checking the extension SDK's crates.io metadata"
    python3 -I scripts/test-sdk-release.py
    python3 -I scripts/sdk-release.py check

    echo "==> Checking GitHub workflow permissions and runners"
    python3 -I scripts/test-workflows.py

    echo "==> Testing the merged branch cleanup"
    python3 -I scripts/test-prune-merged-branches.py

    echo "==> Testing the release follow-up script"
    python3 -I scripts/test-release-followups.py

    echo "==> Checking the phone app's version and release scripts"
    python3 -I scripts/test-mobile-release.py
    python3 -I scripts/test-ios-release.py
    python3 -I scripts/mobile-release.py check

    echo "==> Testing the cresocli package scripts"
    python3 -I scripts/test-package-cli.py

    echo "==> Testing the build cache cleanup"
    python3 -I scripts/test-prune-build-units.py

    echo "==> Testing the try-build script"
    python3 -I scripts/test-try-build.py

    echo "==> Testing the macOS install script"
    python3 -I scripts/test-install-macos.py

    echo "==> Testing benchmark sampling and cleanup"
    python3 -I scripts/test-bench.py
    python3 -I scripts/test-bench-editors.py >/dev/null
    python3 -I scripts/test-bench-app.py
    python3 -I scripts/test-bench-macos.py
    python3 -I scripts/test-function-order.py

    echo "==> Checking embedded asset budgets"
    ./scripts/check-assets.sh

    echo "==> Running anti-shortcut source audit"
    audit_sources

    # Places that forget why reading, writing, parsing, or a program failed (AGENTS.md §2). The
    # rest were looked at and are harmless. The count may only shrink: lower it after every fix.
    echo "==> Counting dropped errors"
    python3 -I scripts/test-check-dropped-errors.py
    python3 -I scripts/check-dropped-errors.py --limit 102

    echo "==> Checking that interface texts are in the language files"
    python3 -I scripts/test-check-ui-texts.py
    python3 -I scripts/check-ui-texts.py

    echo "==> Checking the feature list and testing the reference screenshots script"
    python3 -I scripts/test-check-features.py
    python3 -I scripts/check-features.py
    python3 -I scripts/test-reference-screenshots.py

    echo "==> Testing the Python lookup"
    python3 -I scripts/test-modern-python.py

    echo "==> Testing the check scope script"
    python3 -I scripts/test-check-scope.py

    echo "==> Checking Rust formatting"
    cargo fmt --all -- --check
}

# The SDK is published on crates.io: it must package and build on its own, outside the workspace.
check_sdk_package() {
    echo "==> Packaging the extension SDK on its own"
    python3 -I scripts/sdk-release.py package
}

lint() {
    lint_sources
    check_sdk_package

    echo "==> Running Clippy"
    cargo clippy --locked --workspace --all-targets -- -D warnings
    # Tests that need a graphics driver or a desktop are left out of `--all-targets`.
    # `--workspace` keeps the features, so nothing is checked a second time.
    cargo clippy --locked --workspace --test rendering --test native_shutdown -- -D warnings

    echo "==> Checking Rust documentation"
    # Not for the kit: many links in the comments it came with lead nowhere.
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --exclude 'creso-kit*' --no-deps --document-private-items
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
# without it, cargo test runs them. nextest skips doctests, so they run separately.
# DOCTEST_ARGS: package arguments for the doctests (only packages with a library; empty skips).
run_rust_tests() {
    if cargo nextest --version >/dev/null 2>&1; then
        cargo nextest run --locked "$@" --no-fail-fast --status-level fail --final-status-level slow
        if [ -n "${DOCTEST_ARGS:-}" ]; then
            # shellcheck disable=SC2086 # one word per argument
            cargo test --locked ${DOCTEST_ARGS} --doc
        fi
    else
        echo "NOTE: cargo-nextest not found, running tests one binary at a time (cargo install --locked cargo-nextest)" >&2
        cargo test --locked "$@"
    fi
}

test_workspace() {
    echo "==> Running workspace tests"
    DOCTEST_ARGS="--workspace" run_rust_tests --workspace
    test_companion_js
    ./scripts/perf-check.sh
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
        cargo clippy --locked "${package_args[@]}" --all-targets -- -D warnings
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
            echo "==> Checking Rust documentation"
            RUSTDOCFLAGS="-D warnings" cargo doc --locked "${doc_args[@]}" --no-deps --document-private-items
        fi
        echo "==> Running tests (${PACKAGES})"
        local doctest_args=""
        if [ "${FULL}" = "1" ]; then
            doctest_args="--workspace"
        else
            for package in ${LIBS}; do
                doctest_args+=" -p ${package}"
            done
        fi
        DOCTEST_ARGS="${doctest_args}" run_rust_tests "${package_args[@]}"
    fi
    if [ "${SDK}" = "1" ]; then
        check_sdk_package
    fi
    if [ "${PERF}" = "1" ]; then
        ./scripts/perf-check.sh
    fi
    if [ "${JS}" = "1" ]; then
        test_companion_js
    fi
    if [ "${DENY}" = "1" ]; then
        check_dependencies
    fi
}

if [ "${1:-}" = "--changed" ]; then
    quick
    echo "QUICK CHECKS PASSED (not a merge gate: run ./scripts/check.sh before merging)."
    exit 0
fi

if [ "${1:-}" = "--small" ]; then
    quick --small
    echo "SMALL CHANGE CHECKS PASSED."
    exit 0
fi

case "${1:-all}" in
    all)
        lint
        test_workspace
        check_dependencies
        ;;
    lint) lint ;;
    test) test_workspace ;;
    *)
        echo "Usage: $0 [all|lint|test|--changed|--small]" >&2
        exit 2
        ;;
esac

echo "==> Pruning oversized build caches"
./scripts/prune-build-artifacts.sh --quiet

echo "CHECKS PASSED."
