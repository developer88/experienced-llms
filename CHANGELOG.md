# Changelog

All notable changes to the Experienced LLMs project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
