#!/usr/bin/env bash
# Pre-Release Master Test Runner for Experienced LLMs (100% Native Rust)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "================================================================="
echo "   Experienced LLMs: Pre-Release Integration Test Runner"
echo "================================================================="

cd "${REPO_ROOT}"

echo "[1/6] Checking Rust formatting (cargo fmt --check)..."
cargo fmt --check

echo "[2/6] Running Clippy lints (cargo clippy --all-targets -- -D warnings)..."
cargo clippy --all-targets -- -D warnings

echo "[3/6] Running Rust Cargo test suite..."
cargo test

echo "[4/6] Running dependency security audit (cargo audit)..."
if command -v cargo-audit >/dev/null 2>&1 || cargo audit --version >/dev/null 2>&1; then
    cargo audit
else
    echo "[!] Warning: cargo-audit not installed locally; skipping (enforced in Dockerfile.test)."
fi

echo "[5/6] Running POSIX installer automated test suite..."
bash tests/test_install_posix.sh

echo "[6/6] Running Isolated Acceptance Sandbox..."
bash scripts/test_sandbox.sh

echo "[+] Running End-to-End Manual Acceptance Suite..."
bash scripts/test_manual_acceptance.sh

echo "================================================================="
echo "[SUCCESS] All native Rust and installer test suites passed!"
echo "================================================================="
