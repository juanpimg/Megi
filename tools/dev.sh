#!/usr/bin/env bash
# Local mirror of the AGENTS.md §6 verification list.
#
# `all` must mean exactly what §6 says: every command, with its exit code
# surfaced. Use `check_no_compile_gates.py` when the disk is tight (#2404).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

if [ "$#" -gt 1 ]; then
    echo "Usage: $0 {check|test|lint|doc|report|all}" >&2
    exit 1
fi

run() {
    echo "==> $*"
    "$@"
    echo "    exit=$?"
}

static_gates() {
    run cargo fmt --all -- --check
    run cargo clippy --workspace --all-targets --locked -- -D warnings
    run python3 tools/check_arch.py
    run python3 tools/check_docs_links.py
    run python3 tools/update_progress.py --check
    run python3 tools/update_coverage.py --check
    run python3 tools/audit_coverage.py --check --strict
    run python3 tools/check_no_compile_gates.py
}

cmd="${1:-all}"

case "$cmd" in
    check)
        run cargo check --workspace --all-targets --locked
        run cargo check --workspace --no-default-features --locked
        ;;
    test)
        run cargo test --workspace --locked
        run cargo test -p megi-webview --no-default-features --locked
        ;;
    lint)
        static_gates
        ;;
    doc)
        run cargo doc --workspace --no-deps --locked
        ;;
    report)
        run cargo run -p megi-test-harness -- --summary
        ;;
    all)
        static_gates
        run cargo check --workspace --all-targets --locked
        run cargo check --workspace --no-default-features --locked
        run cargo test --workspace --locked
        run cargo test -p megi-webview --no-default-features --locked
        run cargo test --workspace --doc --locked
        run cargo run --release -p megi-test-harness -- --summary
        echo "==> All checks passed!"
        ;;
    -h|--help)
        echo "Usage: $0 {check|test|lint|doc|report|all}"
        exit 0
        ;;
    *)
        echo "Usage: $0 {check|test|lint|doc|report|all}" >&2
        exit 1
        ;;
esac
