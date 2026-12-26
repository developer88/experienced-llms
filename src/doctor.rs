use std::fs;
use std::path::Path;

use crate::agents;
use crate::autoconsolidate::{LockMetadata, LOCK_EXPIRATION_SECS};
use crate::config::{self, Config};
use crate::db;
use crate::error_log;
use crate::integrations;
use crate::time_util;
use crate::updater;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckSeverity {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub struct DoctorCheck {
    pub name: &'static str,
    pub severity: CheckSeverity,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn has_failures(&self) -> bool {
        self.checks
            .iter()
            .any(|c| c.severity == CheckSeverity::Fail)
    }

    pub fn has_warnings(&self) -> bool {
        self.checks
            .iter()
            .any(|c| c.severity == CheckSeverity::Warn)
    }
}

fn is_pid_alive(pid: u32) -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        Some(Path::new(&format!("/proc/{}", pid)).exists())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()
            .map(|s| s.success())
    }
    #[cfg(windows)]
    {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .output()
            .ok()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let pid_str = pid.to_string();
        Some(stdout.lines().any(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty()
                && !trimmed.starts_with("INFO:")
                && trimmed.split_whitespace().nth(1) == Some(pid_str.as_str())
        }))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = pid;
        None
    }
}

pub fn run_doctor_checks(home_dir_opt: Option<&Path>, db_path_opt: Option<&Path>) -> DoctorReport {
    run_doctor_checks_with_options(home_dir_opt, db_path_opt, true)
}

pub fn run_doctor_checks_with_options(
    home_dir_opt: Option<&Path>,
    db_path_opt: Option<&Path>,
    check_updates: bool,
) -> DoctorReport {
    let home = home_dir_opt
        .map(|p| p.to_path_buf())
        .unwrap_or_else(config::get_experienced_home);
    let db_path = db_path_opt
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| home.join("memory.db"));

    let mut checks = Vec::new();

    // 1. Home & Files
    if !home.is_dir() {
        checks.push(DoctorCheck {
            name: "Home Directory",
            severity: CheckSeverity::Fail,
            message: format!(
                "Missing home directory: {} (run 'experienced-llms init')",
                home.display()
            ),
        });
    } else {
        checks.push(DoctorCheck {
            name: "Home Directory",
            severity: CheckSeverity::Ok,
            message: format!("Exists: {}", home.display()),
        });
    }

    let exp_file = home.join("EXPERIENCE.md");
    match fs::read_to_string(&exp_file) {
        Ok(content) => {
            let words = content.split_whitespace().count();
            checks.push(DoctorCheck {
                name: "EXPERIENCE.md",
                severity: CheckSeverity::Ok,
                message: format!("Readable ({} words): {}", words, exp_file.display()),
            });
        }
        Err(e) => {
            checks.push(DoctorCheck {
                name: "EXPERIENCE.md",
                severity: CheckSeverity::Fail,
                message: format!("Not readable at {}: {}", exp_file.display(), e),
            });
        }
    }

    let tmpl_file = home.join("template.md");
    match fs::read_to_string(&tmpl_file) {
        Ok(content) if content.contains("{max_words}") => {
            checks.push(DoctorCheck {
                name: "Consolidation Template",
                severity: CheckSeverity::Ok,
                message: format!("Valid (contains {{max_words}}): {}", tmpl_file.display()),
            });
        }
        Ok(_) => {
            checks.push(DoctorCheck {
                name: "Consolidation Template",
                severity: CheckSeverity::Fail,
                message: format!(
                    "Missing '{{max_words}}' placeholder in {}",
                    tmpl_file.display()
                ),
            });
        }
        Err(e) => {
            checks.push(DoctorCheck {
                name: "Consolidation Template",
                severity: CheckSeverity::Fail,
                message: format!("Missing or unreadable at {}: {}", tmpl_file.display(), e),
            });
        }
    }

    // 2. Config & Permissions
    let cfg_file = home.join("config.json");
    let mut parsed_cfg: Option<Config> = None;
    if !cfg_file.exists() {
        checks.push(DoctorCheck {
            name: "Config File",
            severity: CheckSeverity::Warn,
            message: format!("{} not found (using defaults/env vars)", cfg_file.display()),
        });
    } else {
        match fs::read_to_string(&cfg_file) {
            Ok(raw) => match serde_json::from_str::<Config>(&raw) {
                Ok(cfg) => {
                    let mut warnings = Vec::new();
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                        let has_legacy_key = ["gemini_api_key", "claude_api_key", "openai_api_key"]
                            .iter()
                            .any(|k| {
                                val.get(k)
                                    .and_then(|v| v.as_str())
                                    .map(|s| !s.trim().is_empty())
                                    .unwrap_or(false)
                            });
                        if has_legacy_key {
                            warnings.push(
                                "contains legacy plaintext API key(s); remove them or re-save config"
                                    .to_string(),
                            );
                        }
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if let Ok(meta) = fs::metadata(&cfg_file) {
                            let mode = meta.permissions().mode() & 0o777;
                            if mode & 0o077 != 0 {
                                warnings.push(format!(
                                    "permissions {:04o} are too permissive (expected 0600)",
                                    mode
                                ));
                            }
                        }
                    }
                    parsed_cfg = Some(cfg);
                    if warnings.is_empty() {
                        checks.push(DoctorCheck {
                            name: "Config File",
                            severity: CheckSeverity::Ok,
                            message: format!("Valid JSON & permissions: {}", cfg_file.display()),
                        });
                    } else {
                        checks.push(DoctorCheck {
                            name: "Config File",
                            severity: CheckSeverity::Warn,
                            message: format!("{}: {}", cfg_file.display(), warnings.join("; ")),
                        });
                    }
                }
                Err(e) => {
                    checks.push(DoctorCheck {
                        name: "Config File",
                        severity: CheckSeverity::Fail,
                        message: format!("Invalid JSON in {}: {}", cfg_file.display(), e),
                    });
                }
            },
            Err(e) => {
                checks.push(DoctorCheck {
                    name: "Config File",
                    severity: CheckSeverity::Fail,
                    message: format!("Failed to read {}: {}", cfg_file.display(), e),
                });
            }
        }
    }

    // 3. SQLite Integrity
    if !db_path.exists() {
        checks.push(DoctorCheck {
            name: "SQLite Database",
            severity: CheckSeverity::Fail,
            message: format!(
                "Database missing: {} (run 'experienced-llms init')",
                db_path.display()
            ),
        });
    } else {
        match db::get_connection(Some(&db_path)) {
            Ok(conn) => {
                let integrity: Result<String, _> =
                    conn.query_row("PRAGMA integrity_check;", [], |r| r.get(0));
                let migration_ok: Result<bool, _> = conn
                    .prepare("SELECT 1 FROM schema_migrations WHERE version = ?")
                    .and_then(|mut s| s.exists([db::BASELINE_VERSION]))
                    .and_then(|baseline| {
                        if !baseline {
                            return Ok(false);
                        }
                        conn.prepare("SELECT 1 FROM schema_migrations WHERE version = ?")
                            .and_then(|mut s| s.exists([db::V2_PENDING_TURNS_VERSION]))
                    });
                match (integrity, migration_ok) {
                    (Ok(ref res), Ok(true)) if res.eq_ignore_ascii_case("ok") => {
                        checks.push(DoctorCheck {
                            name: "SQLite Database",
                            severity: CheckSeverity::Ok,
                            message: format!(
                                "Integrity OK & migrations current ({})",
                                db_path.display()
                            ),
                        });
                    }
                    (Ok(res), Ok(true)) => {
                        checks.push(DoctorCheck {
                            name: "SQLite Database",
                            severity: CheckSeverity::Fail,
                            message: format!("PRAGMA integrity_check returned '{}'", res),
                        });
                    }
                    (Ok(res), Ok(false)) => {
                        checks.push(DoctorCheck {
                            name: "SQLite Database",
                            severity: CheckSeverity::Fail,
                            message: format!(
                                "Integrity '{}', but missing required migration(s) (run 'experienced-llms migrate')",
                                res
                            ),
                        });
                    }
                    (Ok(res), Err(e)) => {
                        checks.push(DoctorCheck {
                            name: "SQLite Database",
                            severity: CheckSeverity::Fail,
                            message: format!(
                                "Integrity '{}', schema_migrations query failed: {}",
                                res, e
                            ),
                        });
                    }
                    (Err(e), _) => {
                        checks.push(DoctorCheck {
                            name: "SQLite Database",
                            severity: CheckSeverity::Fail,
                            message: format!("PRAGMA integrity_check failed: {}", e),
                        });
                    }
                }
            }
            Err(e) => {
                checks.push(DoctorCheck {
                    name: "SQLite Database",
                    severity: CheckSeverity::Fail,
                    message: format!("Failed to open {}: {}", db_path.display(), e),
                });
            }
        }
    }

    // 4. LLM CLI Reachability
    let env_cmd = std::env::var("EXPERIENCED_LLMS_LLM_CMD")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("EXPERIENCED_LLMS_EXTERNAL_CMD")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
    let effective_cmd = env_cmd.or_else(|| {
        parsed_cfg
            .as_ref()
            .and_then(|c| c.llm_cmd.clone())
            .filter(|s| !s.trim().is_empty())
    });
    match effective_cmd {
        Some(cmd) => {
            let clean = cmd.trim().strip_prefix("cmd:").unwrap_or(cmd.trim());
            let base = clean.split_whitespace().next().unwrap_or("");
            if base.is_empty() {
                checks.push(DoctorCheck {
                    name: "LLM CLI Command",
                    severity: CheckSeverity::Fail,
                    message: "Configured llm_cmd is empty".to_string(),
                });
            } else if config::command_exists(base) || Path::new(base).exists() {
                let base_name = Path::new(base)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(base);
                let is_agy = base_name.eq_ignore_ascii_case("agy")
                    || base_name.eq_ignore_ascii_case("agy.exe");
                if is_agy {
                    let tokens: Vec<&str> = clean.split_whitespace().collect();
                    let has_print = tokens
                        .iter()
                        .any(|t| *t == "-p" || *t == "--print" || *t == "--prompt");
                    let has_model = tokens
                        .iter()
                        .any(|t| *t == "--model" || t.starts_with("--model="));
                    if !has_print || !has_model {
                        let mut missing = Vec::new();
                        if !has_print {
                            missing.push("-p");
                        }
                        if !has_model {
                            missing.push("--model <slug>");
                        }
                        checks.push(DoctorCheck {
                            name: "LLM CLI Command",
                            severity: CheckSeverity::Warn,
                            message: format!(
                                "Configured '{}' (missing {}). Bare agy uses your default coding model with full agent overhead; run `agy models` and configure e.g. 'experienced-llms config --llm \"agy -p --disable-slash-commands --model gemini-helium-low\"'",
                                cmd,
                                missing.join(" and ")
                            ),
                        });
                    } else {
                        checks.push(DoctorCheck {
                            name: "LLM CLI Command",
                            severity: CheckSeverity::Ok,
                            message: format!("Configured '{}' (executable '{}' found)", cmd, base),
                        });
                    }
                } else {
                    checks.push(DoctorCheck {
                        name: "LLM CLI Command",
                        severity: CheckSeverity::Ok,
                        message: format!("Configured '{}' (executable '{}' found)", cmd, base),
                    });
                }
            } else {
                checks.push(DoctorCheck {
                    name: "LLM CLI Command",
                    severity: CheckSeverity::Fail,
                    message: format!(
                        "Configured '{}', but executable '{}' was not found in PATH",
                        cmd, base
                    ),
                });
            }
        }
        None => {
            checks.push(DoctorCheck {
                name: "LLM CLI Command",
                severity: CheckSeverity::Fail,
                message: "No llm_cmd configured (run 'experienced-llms config --llm \"<cmd>\"')"
                    .to_string(),
            });
        }
    }

    // 5. Lock State
    let lock_path = home.join("consolidation.lock");
    if !lock_path.exists() {
        checks.push(DoctorCheck {
            name: "Consolidation Lock",
            severity: CheckSeverity::Ok,
            message: "No active lock".to_string(),
        });
    } else {
        let now_unix = crate::time_util::now_unix_secs();
        match fs::read_to_string(&lock_path)
            .ok()
            .and_then(|s| serde_json::from_str::<LockMetadata>(&s).ok())
        {
            Some(meta) => {
                let expired = now_unix >= meta.expires_at_unix;
                let alive = is_pid_alive(meta.pid);
                if expired {
                    checks.push(DoctorCheck {
                        name: "Consolidation Lock",
                        severity: CheckSeverity::Warn,
                        message: format!(
                            "Expired/stale lock present (PID {}, locked at {})",
                            meta.pid, meta.locked_at
                        ),
                    });
                } else if alive == Some(false) {
                    checks.push(DoctorCheck {
                        name: "Consolidation Lock",
                        severity: CheckSeverity::Warn,
                        message: format!(
                            "Lock held by dead PID {} (locked at {}, expires in {}s)",
                            meta.pid,
                            meta.locked_at,
                            (meta.expires_at_unix - now_unix).max(0)
                        ),
                    });
                } else {
                    checks.push(DoctorCheck {
                        name: "Consolidation Lock",
                        severity: CheckSeverity::Ok,
                        message: format!(
                            "Active lock (PID {}, expires in {}s)",
                            meta.pid,
                            (meta.expires_at_unix - now_unix).max(0)
                        ),
                    });
                }
            }
            None => {
                let stale = fs::metadata(&lock_path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .map(|d| d.as_secs() >= LOCK_EXPIRATION_SECS as u64)
                    .unwrap_or(true);
                checks.push(DoctorCheck {
                    name: "Consolidation Lock",
                    severity: CheckSeverity::Warn,
                    message: if stale {
                        "Unparseable stale lock file present".to_string()
                    } else {
                        "Unparseable recent lock file present".to_string()
                    },
                });
            }
        }
    }

    // 6. Agent Skill Sync & Backup Hygiene (check configured/default dir + all detected agent dirs)
    let primary_skill_dir =
        config::get_configured_skill_dir().unwrap_or_else(integrations::get_default_skill_dir);
    let mut skill_dirs_to_check = vec![primary_skill_dir.clone()];
    // Only expand to all detected host agent dirs when running against default home (not an isolated test home)
    if home_dir_opt.is_none() && std::env::var_os("EXPERIENCED_LLMS_HOME").is_none() {
        for agent in integrations::detect_agent_skill_dirs() {
            if !skill_dirs_to_check.contains(&agent.path) {
                skill_dirs_to_check.push(agent.path);
            }
        }
    }

    let mut out_of_sync_paths = Vec::new();
    let mut missing_primary = false;
    let mut stale_backup_dirs = Vec::new();

    for dir in &skill_dirs_to_check {
        let skill_file = dir.join("SKILL.md");
        match fs::read_to_string(&skill_file) {
            Ok(existing) => {
                if existing.trim() != integrations::EMBEDDED_SKILL_MD.trim() {
                    out_of_sync_paths.push(skill_file);
                }
            }
            Err(_) => {
                if dir == &primary_skill_dir {
                    missing_primary = true;
                }
            }
        }
        let stale = integrations::find_stale_skill_backups(dir);
        if !stale.is_empty() {
            stale_backup_dirs.push((dir.clone(), stale.len()));
        }
    }

    if missing_primary {
        checks.push(DoctorCheck {
            name: "Agent Skill Sync",
            severity: CheckSeverity::Warn,
            message: format!(
                "SKILL.md not found at {} (run 'experienced-llms init')",
                primary_skill_dir.join("SKILL.md").display()
            ),
        });
    } else if !out_of_sync_paths.is_empty() {
        let list = out_of_sync_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        checks.push(DoctorCheck {
            name: "Agent Skill Sync",
            severity: CheckSeverity::Warn,
            message: format!(
                "Out of sync with embedded skill at {} (run 'experienced-llms init --yes')",
                list
            ),
        });
    } else {
        checks.push(DoctorCheck {
            name: "Agent Skill Sync",
            severity: CheckSeverity::Ok,
            message: format!(
                "Up to date ({} dir(s) checked): {}",
                skill_dirs_to_check.len(),
                primary_skill_dir.join("SKILL.md").display()
            ),
        });
    }

    if !stale_backup_dirs.is_empty() {
        let details = stale_backup_dirs
            .iter()
            .map(|(dir, count)| format!("{} ({} file(s))", dir.display(), count))
            .collect::<Vec<_>>()
            .join(", ");
        checks.push(DoctorCheck {
            name: "Skill Dir Backups",
            severity: CheckSeverity::Warn,
            message: format!(
                "Found stale SKILL.md.bak_* file(s) inside {} (safe to delete or move to {})",
                details,
                home.join("backups").display()
            ),
        });
    }

    // 7. Agent Hooks / Extension Status (skip host paths when inspecting an isolated home)
    let is_isolated_test_home = home_dir_opt.is_some();
    if !is_isolated_test_home {
        for adapter in agents::all_adapters() {
            if !adapter.is_installed() {
                checks.push(DoctorCheck {
                    name: "Agent Hooks",
                    severity: CheckSeverity::Ok,
                    message: format!("[{}] Not installed on this system (skipped)", adapter.id()),
                });
                continue;
            }
            let status = adapter.verify_integration();
            checks.push(DoctorCheck {
                name: "Agent Hooks",
                severity: if status.healthy {
                    CheckSeverity::Ok
                } else {
                    CheckSeverity::Warn
                },
                message: format!("[{}] {}", status.agent_id, status.details),
            });
        }
    }

    // 8. Inactivity Warning (>24h with no pending_turns, memory_facts, or consolidation)
    if db_path.exists() {
        if let Ok(conn) = db::get_connection(Some(&db_path)) {
            match db::get_last_activity_timestamp(&conn) {
                Ok(Some(ts)) => {
                    let now = time_util::now_unix_secs();
                    if let Some(last_unix) = time_util::parse_datetime_to_unix_utc(&ts) {
                        let age_secs = now.saturating_sub(last_unix);
                        if age_secs > db::PENDING_TURNS_WINDOW_SECS {
                            let hours = age_secs / 3600;
                            checks.push(DoctorCheck {
                                name: "Activity Window",
                                severity: CheckSeverity::Warn,
                                message: format!(
                                    "No pending turns, facts, or consolidation in the last {}h (last: {})",
                                    hours, ts
                                ),
                            });
                        } else {
                            checks.push(DoctorCheck {
                                name: "Activity Window",
                                severity: CheckSeverity::Ok,
                                message: format!("Active within last 24h (last: {})", ts),
                            });
                        }
                    } else {
                        checks.push(DoctorCheck {
                            name: "Activity Window",
                            severity: CheckSeverity::Ok,
                            message: format!("Last activity recorded: {}", ts),
                        });
                    }
                }
                Ok(None) => {
                    checks.push(DoctorCheck {
                        name: "Activity Window",
                        severity: CheckSeverity::Warn,
                        message: "No pending turns, facts, or consolidation recorded yet (>24h inactivity warning)".to_string(),
                    });
                }
                Err(e) => {
                    checks.push(DoctorCheck {
                        name: "Activity Window",
                        severity: CheckSeverity::Warn,
                        message: format!("Could not inspect activity timestamps: {}", e),
                    });
                }
            }
        }
    }

    // 9. Error Log Inspection
    let recent_errors = error_log::read_recent_errors(&home, 5);
    if recent_errors.is_empty() {
        checks.push(DoctorCheck {
            name: "Error Log",
            severity: CheckSeverity::Ok,
            message: format!(
                "No errors in {}",
                error_log::error_log_path(&home).display()
            ),
        });
    } else {
        checks.push(DoctorCheck {
            name: "Error Log",
            severity: CheckSeverity::Warn,
            message: format!(
                "{} recent error(s) in {} (latest: {})",
                recent_errors.len(),
                error_log::error_log_path(&home).display(),
                recent_errors.last().map(String::as_str).unwrap_or("")
            ),
        });
    }

    // 10. Update Check (report-only; graceful warning when offline)
    if check_updates {
        match updater::check_for_updates(None) {
            Ok((current, remote, _tag, true)) => {
                checks.push(DoctorCheck {
                    name: "Updates",
                    severity: CheckSeverity::Warn,
                    message: format!(
                        "Update available: {} -> {} (run 'experienced-llms update')",
                        current, remote
                    ),
                });
            }
            Ok((current, _remote, _tag, false)) => {
                checks.push(DoctorCheck {
                    name: "Updates",
                    severity: CheckSeverity::Ok,
                    message: format!("Up to date (v{})", current),
                });
            }
            Err(e) => {
                checks.push(DoctorCheck {
                    name: "Updates",
                    severity: CheckSeverity::Warn,
                    message: format!("Could not check GitHub releases (offline?): {}", e),
                });
            }
        }
    }

    DoctorReport { checks }
}

pub fn print_doctor_report(report: &DoctorReport) {
    println!("=== Experienced LLMs Doctor ===");
    for check in &report.checks {
        let icon = match check.severity {
            CheckSeverity::Ok => "[✓]",
            CheckSeverity::Warn => "[!]",
            CheckSeverity::Fail => "[✗]",
        };
        println!("{} {:<24} {}", icon, check.name, check.message);
    }
    println!();
    if report.has_failures() {
        println!("Status: UNHEALTHY (one or more critical checks failed)");
    } else if report.has_warnings() {
        println!("Status: OK with warnings");
    } else {
        println!("Status: HEALTHY");
    }
}
