# Agent Guidelines for Experienced LLMs

## Pre-Release & Security Rules
- **Fix All Vulnerabilities Before Any Release**: Dependency security vulnerabilities reported by `cargo audit` (including in `scripts/run_docker_tests.sh`) **must** be resolved before tagging or publishing any release. Never ship a release with known `cargo audit` errors.
- **Run All Tests and Linters**: Before any release or final sign-off, run the full local and containerized test suites in WSL:
  - `bash scripts/run_all_tests.sh` (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `tests/test_install_posix.sh`, `scripts/test_sandbox.sh`, `scripts/test_manual_acceptance.sh`)
  - `bash scripts/run_docker_tests.sh` (hermetic container build + `cargo audit`)
- **Manual Acceptance Coverage**: Keep `scripts/test_manual_acceptance.sh` up to date whenever new CLI commands, flags, or behavioral guarantees are added.

## Environment & Tooling
- Run Cargo/Rust builds, tests, and `npm` commands inside **WSL** (`wsl`).
- Never create or modify GitHub releases or tags unless explicitly instructed by the user.
