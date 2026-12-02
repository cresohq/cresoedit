#!/usr/bin/env bash
set -euo pipefail

# Ensure ~/.cargo/bin is on PATH when invoked from non-login shells.
if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi

cd "$(dirname "$0")/.."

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

    if [ "${audit_failed}" -ne 0 ]; then
        echo "FAILED: Anti-shortcut audit rejected the codebase." >&2
        return 1
    fi
}

lint() {
    echo "==> Checking Rust source file sizes"
    ./scripts/check-file-sizes.sh

    echo "==> Running anti-shortcut source audit"
    audit_sources

    echo "==> Checking Rust formatting"
    cargo fmt --all -- --check

    echo "==> Running Clippy"
    cargo clippy --locked --workspace --all-targets -- -D warnings

    echo "==> Checking Rust documentation"
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --document-private-items
}

test_workspace() {
    echo "==> Running workspace tests"
    cargo test --locked --workspace
}

check_dependencies() {
    echo "==> Checking dependencies with cargo-deny"
    if ! command -v cargo-deny >/dev/null 2>&1; then
        echo "ERROR: Install cargo-deny with: cargo install --locked cargo-deny --version 0.22.2" >&2
        return 1
    fi
    # Duplicate versions are reported by the CI dependency job. Here, show
    # policy errors and the check summary alongside the compiler checks.
    cargo deny --locked --log-level error check --show-stats
}

case "${1:-all}" in
    all)
        lint
        test_workspace
        check_dependencies
        ;;
    lint) lint ;;
    test) test_workspace ;;
    *)
        echo "Usage: $0 [all|lint|test]" >&2
        exit 2
        ;;
esac

echo "==> Pruning oversized build caches"
./scripts/prune-build-artifacts.sh --quiet

echo "CHECKS PASSED."
