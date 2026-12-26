# Changelog

All notable changes to the Experienced LLMs project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [2.0.0-rc2] - 2026-12-26

### Fixed
- **Windows Release Binary Startup Crash (`Dockerfile.release`)**: Pinned the release Docker Rust toolchain to `1.99.1` (replacing floating `stable` `1.101.0`, which produced `x86_64-pc-windows-gnu` executables crashing with `STATUS_ACCESS_VIOLATION` / `0xC0000005` on Windows startup).

---

## [2.0.0-rc1] - 2026-12-26

### Added
- **Agent-Agnostic Adapter Architecture (`src/agents/`)**: Introduced `AgentAdapter` trait and registry with Google Antigravity adapter (`~/.gemini/config/hooks.json` for `SessionStart` + `Stop`).
- **Automatic Zero-Regex Learning Loop (`_hook`)**: Hidden `experienced-llms _hook <session-start|stop> --agent <name>` command loads the full `EXPERIENCE.md` at session start and extracts only newly added typed `USER_INPUT` JSONL messages at stop into `pending_turns` (`0` LLM tokens in hook).
- **Detached Background Consolidation**: Stop hooks and manual `log` calls spawn `experienced-llms consolidate` completely detached when consolidation is due on a new day.
- **1-Day Moving Window & Hard-Delete Consolidation**: Purges `pending_turns` older than 24h before consolidation, sends remaining turns + active facts + `EXPERIENCE.md` to `llm_cmd` in one pass, synthesizes global cross-project facts, hard-deletes contradicted `obsolete_fact_ids`, atomically writes `EXPERIENCE.md`, and drops processed `pending_turns` only after the write succeeds.
- **Error Log (`src/error_log.rs`)**: Timestamped `~/.experienced-llms/error.log` with size-cap rotation (`256 KiB`), surfaced by `experienced-llms doctor`.
- **Upgraded `doctor` Diagnostics**: Added report-only GitHub release update check (graceful offline warning), >24h inactivity warning, `error.log` inspection, v2.0 migration check, and Antigravity hook verification (skipping uninstalled agents cleanly).

### Changed
- **Smart Agent Auto-Detection (`init`)**: `experienced-llms init` now automatically detects installed supported agents (e.g., Antigravity `~/.gemini`) and installs both skill and hooks only for them, without creating directories for uninstalled or unsupported agents.
- **Minimal Configuration (`config.json`)**: Simplified `Config` to `max_experience_words` and `llm_cmd` (reading legacy `external_llm_cmd` as fallback via serde alias).
- **Slim Cross-Platform Installers**: Rewrote `install.sh` and `install.ps1` without heavy ASCII animations while retaining SHA-256 verification and `PATH` setup across Windows, Linux, WSL, and macOS.

### Removed
- Removed **Cursor** and **Windsurf** integrations from CLI, code, docs, skill, and tests.

---

## [1.2.2] - 2026-12-06

### Changed
- **Linux Release Archive Naming**: Renamed Linux release archives in `Dockerfile.release` from `experienced-llms-x86_64-unknown-linux-{gnu,musl}.tar.gz` to `experienced-llms-x86_64-generic-linux-{gnu,musl}.tar.gz`.

---

## [1.2.1] - 2026-12-06

### Fixed
- **Post-Update Asset & Skill Synchronization (`experienced-llms update`)**: `run_self_update` now spawns the newly replaced executable (`init [--yes]`) for post-update database migrations, template updates, and `SKILL.md` synchronization instead of running them in-process from the old binary's embedded assets.

---

## [1.2.0] - 2026-12-06

### Added
- **Diagnostic Command (`experienced-llms doctor`)**: Runs 8 health checks covering the home directory, `EXPERIENCE.md` readability/word count, `template.md` validity (`{max_words}`), `config.json` syntax and permissions, SQLite integrity & migrations, configured LLM CLI executable lookup, consolidation lock state, and agent skill sync.
- **Fact Lifecycle CLI (`experienced-llms facts`)**: New subcommand group (`list`, `search`, `edit`, `verify`, `supersede`, `delete`) with `--status`, `--category`, `--scope`, `--json`, and `--archive` options for inspecting, promoting (`user_verified`), superseding, archiving, and deleting stored facts.
- **Smart Markdown-Preserving Truncation**: `EXPERIENCE.md` rendering truncates cleanly at markdown boundaries when enforcing `--max-words`.
- **Local CI Quality & Security Gates**: Added `clippy.toml`, `rustfmt.toml`, `AGENTS.md`, and updated `scripts/run_all_tests.sh` and `Dockerfile.test` with `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo audit` checks.

### Security
- **Prompt Injection Defense for Consolidation**: Added input hygiene checks at `log` time, structured untrusted-JSON framing in consolidation prompts, and post-consolidation validation blocking injection payloads and ID tampering.
- **Config Secret & Permission Hardening**: Never persists environment-variable API keys into `config.json` on save and enforces `0600` file permissions on Unix.
- **Consolidation Transaction Safety & Atomic Locking**: Hardened interday consolidation and lock handling against partial mutations or concurrent corruption.
- **Updater & Installer Hardening**: Hardened `src/updater.rs`, `install.sh`, and `install.ps1`.
- **Dependency Security Updates**: Updated `rusqlite` (`0.43` / `libsqlite3-sys` `0.40.0`), `rustls-webpki` (`0.103.17`), `url` (`2.5.9`), and `webpki-roots` (`1.0.12`) to resolve all `cargo audit` advisories.

### Changed & Fixed
- **Strict `--category` Validation**: `experienced-llms log` now fails with an explicit error listing valid categories instead of silently falling back.
- **`config --show` Fix**: Fixed tautology in `src/cli.rs`.
- **Renderer Fixes & Cleanup**: Propagates `fs::write` errors, tightens timestamp regexes, caches regexes with `OnceLock`, and reconciles the 4-vs-5 section taxonomy across config, renderer, `SKILL.md`, and `docs/consolidation_algorithm.md`.
- **LLM Stdin Pipe Fix**: Ignored `ErrorKind::BrokenPipe` when piping stdin to an external LLM child process that exits before draining stdin.
- **Dead Code & Documentation Cleanup**: Removed unused LLM client code and obsolete model definitions, and fixed stale CLI references in `docs/ARCHITECTURE.md`, `README.md`, and `scripts/pipeline.sh`.

---

## [1.1.0] - 2026-12-04

### Security
- **SHA-256 Checksum Verification**: Both installers (`install.sh` and `install.ps1`) and the in-place self-updater (`experienced-llms update`) now download `SHA256SUMS.txt` and verify the downloaded binary's SHA-256 digest before installing or replacing any executable, failing closed on missing entries or mismatches.
- **Human-in-the-Loop Skill Bootstrap**: Updated `skills/experienced-llm/SKILL.md` so agents stop and ask the user to install `experienced-llms` rather than autonomously executing remote `curl | bash` or `irm | iex` scripts.
- **Untrusted Source Guardrails**: Softened `SKILL.md` guidance around `EXPERIENCE.md` and explicitly prohibited logging rules sourced from untrusted external web pages, repositories, or issues without user confirmation.

### Fixed
- **Exact `older_rule` Matching**: Replaced substring `LIKE '%<text>%'` matching for legacy `superseded_facts` in `src/consolidator/interday.rs` with an exact case-insensitive trimmed match (`LOWER(TRIM(rule_statement)) = ?`) and empty-string guard, preventing short fragments or empty strings from superseding unrelated active rules.

---

## [1.0.0] - 2026-11-05

### Added
- **Multi-Agent Environment Autodetection**: Non-interactive headless initialization (`experienced-llms init --yes`) dynamically autodetects installed coding agent environments across global, user, and roaming directories (Antigravity, Claude Code, Cursor, Copilot, Cline, Roo Code, Goose, Windsurf, OpenCode) and automatically binds the operational skill.
- **AgenticSkills Ecosystem Discovery**: Validated full ecosystem compatibility with `skills-cli` (`npx skills add developer88/experienced-llms --list`), discovering the canonical `experienced-llm` skill across 79+ AI agent configurations.
- **Active Trigger Skill Instructions**: Enhanced `skills/experienced-llm/SKILL.md` frontmatter description to actively trigger LLMs on session bootstrap, learning user directives, architectural decisions, and runtime bug fixes.
- **Interactive Terminal Visuals & Animations**: Terminal installers (`install.sh` and `install.ps1`) feature animated ASCII/Unicode branding, dynamic comet progress bars, and comprehensive host environment verification.

### Fixed
- **Zero-Argument `agy` CLI Stdin Pipe**: Updated default LLM configuration and autodetection for `agy` to use bare `agy`, aligning with Antigravity's standard input pipe mechanism without deprecated or unsupported flags.

---

## [1.0.0rc6] - 2026-10-27

### Added
- **Configuration Management Subcommand (`experienced-llms config`)**: View and modify engine configuration via `--llm "<cmd>"`, `--clear-llm`, `--max-words <n>`, `--skill-dir <path>`, and `--show`.
- **Interactive LLM CLI Verification**: During `init` and `update`, prompts the user to verify or enter the LLM CLI command, with automatic detection for available CLIs in `PATH` (`agy`, `claude`, `ollama`). Defaults strictly to `null` with no hidden fallbacks.
- **Fail-Hard Auto-Consolidation Protocol**: When consolidation is required, both auto-consolidation (during `log`) and manual `consolidate` fail hard with exit code 1 and controlled, actionable guidance if no LLM CLI is configured or if execution fails.
- **Skill Error Recovery Protocol**: Added Section 4 to `SKILL.md` instructing AI agents how to recover from auto-consolidation failures by configuring the LLM CLI and completing pending consolidations.
- **Daily Auto-Consolidation**: `experienced-llms log` automatically checks if the most recent consolidation occurred on a previous day (or never); if so, it immediately executes consolidation following the successful log entry.
- **20-Minute Concurrency Lock**: Protected auto-consolidation with a resilient 20-minute file lock (`consolidation.lock`) preventing overlapping runs across concurrent processes, and safely allowing retries after 20 minutes if a consolidation failure occurs.
- **Engine Status Enhancement**: `experienced-llms status` now displays the last consolidation date, configured LLM command, and active lock status.

### Removed
- **Scheduler & Cron Feature**: Completely removed `experienced-llms schedule` CLI command, Windows Task Scheduler integrations, and POSIX crontab setup in favor of self-contained auto-consolidation.

---

## [1.0.0rc5] - 2026-10-23

### Added
- **Native In-Place Self-Update (`experienced-llms update`)**: Automatically check GitHub Releases, download platform-specific prebuilt binaries, and atomically replace the running executable in-place.
- Supports `--check` for non-mutating version queries and `--yes` (`-y`) for non-interactive automation.
- Automatically executes SQLite schema migrations and synchronizes agent assets after an update.
- **Embedded Static Assets**: `SKILL.md` and default consolidation `template.md` compiled directly into the binary via `include_str!`, eliminating external asset dependency.
- **Safe Asset Prompt & Backup Engine**: Prompts `[o]verwrite / [s]kip` on `init` and `update` when user customizations are present, automatically generating timestamped `.bak_<timestamp>` backups.
- **Autonomous Skill Self-Bootstrap**: `SKILL.md` Section 1 verifies binary availability in `PATH` and executes or guides the user with 1-line installers if missing.
- **Configurable Agent Skill Location**: Interactive prompt during `init` and `update` allowing users to choose their agent skill directory (Antigravity/Gemini, Claude Code, Cursor, custom path, or skip), with `--skill-dir` flag and `config.json` persistence.
- **Self-Healing Consolidation**: Automatically rebuilds missing `EXPERIENCE.md` from active SQLite facts when running `consolidate`.

### Changed
- Streamlined public CLI surface to 5 core commands: `log`, `consolidate`, `status`, `schedule`, and `update` (plus `init`).
- Internal routines (`render`, `migrate`, `integrate`, `extract`, `compileskills`, `showcontext`) hidden from public CLI help.

### Removed
- Deprecated subcommands: `setup` (edit `config.json` directly or use flags), `show` (inspect `EXPERIENCE.md` directly), and `prompt` (skills loaded natively by agents).
- Purged legacy workspace file injection logic modifying `CLAUDE.md`, `AGENTS.md`, `.cursorrules`, and `.github/copilot-instructions.md`.

---

## [1.0.0rc4] - 2026-10-18

### Added
- **Standalone Native Rust Engine**: Complete rewrite from Python into pure Rust with sub-5ms CLI startup and zero memory overhead.
- Pure-Rust TLS via `rustls` with `ring`, and bundled C SQLite in WAL mode via `rusqlite` — zero external runtime dependencies.
- **Zero-Friction 1-Line Terminal Installers**:
  - POSIX: `curl -fsSL https://github.com/developer88/experienced-llms/releases/latest/download/install.sh | bash`
  - Windows: `irm https://github.com/developer88/experienced-llms/releases/latest/download/install.ps1 | iex`
- **Prebuilt Multi-Platform Binaries**: Released binaries for `linux-musl`, `linux-gnu`, and `windows-x86_64.exe`.
- **Hermetic Docker Release Pipeline**: Local multi-target cross-compilation pipeline with 0 GitHub Actions cloud runner costs.
- **Legacy rc2 to SQLite Migration Utility**: `scripts/migrate_rc2_to_latest.py` for safe transition of legacy markdown logs into SQLite.

### Changed
- Strict 2-file containment: all data isolated to user home (`~/.experienced-llms/memory.db` and `~/.experienced-llms/EXPERIENCE.md`).

---

## [1.0.0rc3] - 2026-10-16

### Added
- Pure SQLite state storage replacing file-based markdown logs.
- Dedicated LLM consolidation engine with structured prompt templates.
- AgenticSkills methodology compliance and metadata specification.
