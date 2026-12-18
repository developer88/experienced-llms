use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

pub const EMBEDDED_SKILL_MD: &str = include_str!("../skills/experienced-llm/SKILL.md");

/// Returns the canonical global agent skill directory: ~/.gemini/config/skills/experienced-llms
pub fn get_default_skill_dir() -> PathBuf {
    dirs::home_dir()
        .map(|h| {
            h.join(".gemini")
                .join("config")
                .join("skills")
                .join("experienced-llms")
        })
        .unwrap_or_else(|| PathBuf::from(".gemini/config/skills/experienced-llms"))
}

pub const MAX_BACKUPS_PER_FILE: usize = 5;

/// Creates a timestamped backup copy under `~/.experienced-llms/backups/<filename>.bak_<YYYYMMDD_HHMMSS_mmm>`
/// instead of polluting the target (e.g. skill) directory, and prunes older backups for the same file.
pub fn backup_file(path: &Path) -> io::Result<PathBuf> {
    let backups_dir = crate::config::get_experienced_home().join("backups");
    backup_file_in(path, &backups_dir)
}

/// Creates a timestamped backup copy inside `backups_dir` and prunes older backups for the same file.
pub fn backup_file_in(path: &Path, backups_dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(backups_dir)?;

    let timestamp = crate::time_util::backup_timestamp_utc();
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let prefix = format!("{}.bak_", file_name);
    let mut backup_path = backups_dir.join(format!("{}{}", prefix, timestamp));
    let mut counter: u32 = 1;
    while backup_path.exists() {
        backup_path = backups_dir.join(format!("{}{}_{}", prefix, timestamp, counter));
        counter += 1;
    }

    fs::copy(path, &backup_path)?;
    prune_backups(backups_dir, &prefix, MAX_BACKUPS_PER_FILE, &backup_path);
    Ok(backup_path)
}

fn prune_backups(backups_dir: &Path, prefix: &str, keep: usize, newly_created: &Path) {
    let mut matches: Vec<PathBuf> = match fs::read_dir(backups_dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| {
                p.is_file()
                    && p != newly_created
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|name| name.starts_with(prefix))
                        .unwrap_or(false)
            })
            .collect(),
        Err(_) => return,
    };
    let max_older = keep.saturating_sub(1);
    if matches.len() <= max_older {
        return;
    }
    matches.sort();
    let remove_count = matches.len() - max_older;
    for old in matches.into_iter().take(remove_count) {
        let _ = fs::remove_file(old);
    }
}

/// Returns any legacy `SKILL.md.bak_*` backup files sitting inside a skill directory.
pub fn find_stale_skill_backups(skill_dir: &Path) -> Vec<PathBuf> {
    let mut stale: Vec<PathBuf> = match fs::read_dir(skill_dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|name| name.starts_with("SKILL.md.bak_"))
                        .unwrap_or(false)
            })
            .collect(),
        Err(_) => return Vec::new(),
    };
    stale.sort();
    stale
}

/// Prompts user to overwrite or skip when a file already exists.
/// Returns true if user approves overwrite, false if skipped.
/// In non-interactive environments (CI, pipes), defaults to false unless auto_yes is true.
pub fn prompt_overwrite_or_skip(file_path: &Path, auto_yes: bool) -> bool {
    if auto_yes {
        return true;
    }
    if !io::stdin().is_terminal() {
        return false;
    }
    print!(
        "File exists: {}. Overwrite? [o]verwrite / [s]kip (default: skip): ",
        file_path.display()
    );
    let _ = io::stdout().flush();
    let mut input = String::new();
    if io::stdin().read_line(&mut input).is_ok() {
        let trimmed = input.trim().to_lowercase();
        trimmed == "o" || trimmed == "overwrite" || trimmed == "y" || trimmed == "yes"
    } else {
        false
    }
}

#[derive(Debug, Clone)]
pub struct DetectedAgentSkill {
    pub name: &'static str,
    pub path: PathBuf,
}

/// Automatically detects installed AI agent environments on the host machine.
pub fn detect_agent_skill_dirs() -> Vec<DetectedAgentSkill> {
    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return Vec::new(),
    };
    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(crate::config::resolve_path);
    let copilot_skills_dirs = std::env::var("COPILOT_SKILLS_DIRS")
        .ok()
        .filter(|s| !s.trim().is_empty());
    detect_agent_skill_dirs_in(&home, codex_home.as_deref(), copilot_skills_dirs.as_deref())
}

/// Returns the default Codex skills directory, honoring `CODEX_HOME` if set.
pub fn get_codex_skill_dir(home: &Path, codex_home: Option<&Path>) -> PathBuf {
    codex_home
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"))
        .join("skills")
        .join("experienced-llms")
}

/// Returns the default GitHub Copilot skills directory, honoring the first entry of `COPILOT_SKILLS_DIRS` if set.
pub fn get_copilot_skill_dir(home: &Path, copilot_skills_dirs: Option<&str>) -> PathBuf {
    if let Some(raw) = copilot_skills_dirs {
        let sep = if cfg!(windows) { ';' } else { ':' };
        if let Some(first) = raw.split(sep).map(str::trim).find(|s| !s.is_empty()) {
            return crate::config::resolve_path(first).join("experienced-llms");
        }
    }
    home.join(".copilot")
        .join("skills")
        .join("experienced-llms")
}

/// Deterministic helper to detect installed AI agent environments relative to `home`.
pub fn detect_agent_skill_dirs_in(
    home: &Path,
    codex_home: Option<&Path>,
    copilot_skills_dirs: Option<&str>,
) -> Vec<DetectedAgentSkill> {
    let mut detected = Vec::new();

    // 1. Google Antigravity / Gemini: ~/.gemini
    let gemini_base = home.join(".gemini");
    if gemini_base.is_dir() {
        detected.push(DetectedAgentSkill {
            name: "Google Antigravity / Gemini",
            path: gemini_base
                .join("config")
                .join("skills")
                .join("experienced-llms"),
        });
    }

    // 2. Pi coding agent: ~/.pi
    let pi_base = home.join(".pi");
    if pi_base.is_dir() {
        detected.push(DetectedAgentSkill {
            name: "Pi coding agent",
            path: pi_base
                .join("agent")
                .join("skills")
                .join("experienced-llms"),
        });
    }

    // 3. OpenAI Codex CLI: $CODEX_HOME or ~/.codex
    let codex_base = codex_home
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    if codex_base.is_dir() {
        detected.push(DetectedAgentSkill {
            name: "OpenAI Codex CLI",
            path: get_codex_skill_dir(home, codex_home),
        });
    }

    // 4. GitHub Copilot CLI: COPILOT_SKILLS_DIRS or ~/.copilot
    let copilot_base = home.join(".copilot");
    if copilot_skills_dirs
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
        || copilot_base.is_dir()
    {
        detected.push(DetectedAgentSkill {
            name: "GitHub Copilot CLI",
            path: get_copilot_skill_dir(home, copilot_skills_dirs),
        });
    }

    // 5. Claude Code: ~/.claude
    let claude_base = home.join(".claude");
    if claude_base.is_dir() {
        detected.push(DetectedAgentSkill {
            name: "Claude Code",
            path: claude_base.join("skills").join("experienced-llms"),
        });
    }

    // 6. Cursor: ~/.cursor
    let cursor_base = home.join(".cursor");
    if cursor_base.is_dir() {
        detected.push(DetectedAgentSkill {
            name: "Cursor",
            path: cursor_base.join("skills").join("experienced-llms"),
        });
    }

    // 7. Windsurf / Codeium: ~/.codeium
    let codeium_base = home.join(".codeium");
    if codeium_base.is_dir() {
        detected.push(DetectedAgentSkill {
            name: "Windsurf",
            path: codeium_base
                .join("windsurf")
                .join("skills")
                .join("experienced-llms"),
        });
    }

    detected
}

/// Prompts the user to choose or confirm the agent skill installation directory.
/// Automatically detects existing agent folders and asks user for confirmation.
pub fn prompt_user_for_skill_dir() -> io::Result<Option<PathBuf>> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let detected = detect_agent_skill_dirs();

    // Case 1: Exactly one agent folder detected -> ask user if they want to install there
    if detected.len() == 1 {
        let agent = &detected[0];
        println!("\n[+] Detected {} agent environment:", agent.name);
        println!("    Target directory: {}", agent.path.display());
        print!("Install agent skill here? [Y/n/custom/skip] (default: Y): ");
        let _ = io::stdout().flush();

        let mut input = String::new();
        if io::stdin().read_line(&mut input).is_ok() {
            let trimmed = input.trim().to_lowercase();
            if trimmed.is_empty() || trimmed == "y" || trimmed == "yes" {
                return Ok(Some(agent.path.clone()));
            } else if trimmed == "s" || trimmed == "skip" {
                println!("[*] Skipped agent skill installation.");
                return Ok(None);
            } else if trimmed.contains('/') || trimmed.contains('\\') {
                return Ok(Some(crate::config::resolve_path(input.trim())));
            }
            // If "n", "no", "custom", fall through to full options menu
        } else {
            return Ok(Some(agent.path.clone()));
        }
    }

    // Case 2: Multiple detected, or none detected, or user declined single detected
    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(crate::config::resolve_path);
    let copilot_skills_dirs = std::env::var("COPILOT_SKILLS_DIRS")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let default_options = [
        (
            "Google Antigravity / Gemini",
            home.join(".gemini")
                .join("config")
                .join("skills")
                .join("experienced-llms"),
        ),
        (
            "Pi coding agent",
            home.join(".pi")
                .join("agent")
                .join("skills")
                .join("experienced-llms"),
        ),
        (
            "OpenAI Codex CLI",
            get_codex_skill_dir(&home, codex_home.as_deref()),
        ),
        (
            "GitHub Copilot CLI",
            get_copilot_skill_dir(&home, copilot_skills_dirs.as_deref()),
        ),
        (
            "Claude Code",
            home.join(".claude").join("skills").join("experienced-llms"),
        ),
        (
            "Cursor",
            home.join(".cursor").join("skills").join("experienced-llms"),
        ),
        (
            "Windsurf",
            home.join(".codeium")
                .join("windsurf")
                .join("skills")
                .join("experienced-llms"),
        ),
    ];

    println!("\nWhere should the agent skill (SKILL.md) be installed?");
    for (i, (name, path)) in default_options.iter().enumerate() {
        let is_detected = detected.iter().any(|d| d.path == *path);
        let tag = if is_detected { " [DETECTED]" } else { "" };
        println!("  [{}] {} ({}){}", i + 1, name, path.display(), tag);
    }
    println!("  [8] Custom directory path");
    println!("  [s] Skip skill installation");

    let default_idx = if !detected.is_empty() {
        default_options
            .iter()
            .position(|(_, p)| *p == detected[0].path)
            .map(|i| i + 1)
            .unwrap_or(1)
    } else {
        1
    };

    print!("Select an option [1-8, s] (default: {}): ", default_idx);
    let _ = io::stdout().flush();

    let mut input = String::new();
    if io::stdin().read_line(&mut input).is_ok() {
        let choice = input.trim();
        match choice {
            "" => Ok(Some(default_options[default_idx - 1].1.clone())),
            "1" => Ok(Some(default_options[0].1.clone())),
            "2" => Ok(Some(default_options[1].1.clone())),
            "3" => Ok(Some(default_options[2].1.clone())),
            "4" => Ok(Some(default_options[3].1.clone())),
            "5" => Ok(Some(default_options[4].1.clone())),
            "6" => Ok(Some(default_options[5].1.clone())),
            "7" => Ok(Some(default_options[6].1.clone())),
            "8" | "c" | "custom" => {
                print!("Enter custom directory path: ");
                let _ = io::stdout().flush();
                let mut custom = String::new();
                if io::stdin().read_line(&mut custom).is_ok() && !custom.trim().is_empty() {
                    let resolved = crate::config::resolve_path(custom.trim());
                    Ok(Some(resolved))
                } else {
                    println!(
                        "[*] No path entered, defaulting to: {}",
                        default_options[default_idx - 1].1.display()
                    );
                    Ok(Some(default_options[default_idx - 1].1.clone()))
                }
            }
            "s" | "S" | "skip" | "none" => {
                println!("[*] Skipped agent skill installation.");
                Ok(None)
            }
            other => {
                if other.contains('/') || other.contains('\\') {
                    let resolved = crate::config::resolve_path(other);
                    Ok(Some(resolved))
                } else {
                    println!(
                        "[*] Unrecognized choice '{}', defaulting to: {}",
                        other,
                        default_options[default_idx - 1].1.display()
                    );
                    Ok(Some(default_options[default_idx - 1].1.clone()))
                }
            }
        }
    } else {
        Ok(Some(default_options[default_idx - 1].1.clone()))
    }
}

/// Ensures the agent skill file exists in the target directory.
/// If target_dir is None, checks configured skill_dir, environment variable, or prompts user interactively.
/// If it exists and differs, prompts the user to overwrite or skip.
/// If overwritten, automatically creates a timestamped backup first.
pub fn ensure_skill_with_prompt(
    target_dir: Option<&Path>,
    auto_yes: bool,
) -> io::Result<Option<PathBuf>> {
    ensure_skill_with_prompt_in(target_dir, auto_yes, None)
}

/// Same as `ensure_skill_with_prompt`, with an optional explicit backup directory (useful for hermetic tests).
pub fn ensure_skill_with_prompt_in(
    target_dir: Option<&Path>,
    auto_yes: bool,
    backups_dir: Option<&Path>,
) -> io::Result<Option<PathBuf>> {
    let dest_dir = if let Some(p) = target_dir {
        Some(p.to_path_buf())
    } else if let Some(configured) = crate::config::get_configured_skill_dir() {
        Some(configured)
    } else if auto_yes || !io::stdin().is_terminal() {
        let detected = detect_agent_skill_dirs();
        if !detected.is_empty() {
            let primary = detected[0].path.clone();
            let _ = crate::config::save_configured_skill_dir(&primary);
            Some(primary)
        } else {
            Some(get_default_skill_dir())
        }
    } else {
        let chosen = prompt_user_for_skill_dir()?;
        if let Some(ref d) = chosen {
            let _ = crate::config::save_configured_skill_dir(d);
        }
        chosen
    };

    let dest_dir = match dest_dir {
        Some(d) => d,
        None => return Ok(None),
    };

    fs::create_dir_all(&dest_dir)?;
    let skill_file = dest_dir.join("SKILL.md");

    if skill_file.exists() {
        let existing = fs::read_to_string(&skill_file)?;
        if existing.trim() == EMBEDDED_SKILL_MD.trim() {
            println!(
                "[✓] Agent skill is already up to date: {}",
                skill_file.display()
            );
            return Ok(None);
        }

        if prompt_overwrite_or_skip(&skill_file, auto_yes) {
            let bak = match backups_dir {
                Some(bd) => backup_file_in(&skill_file, bd)?,
                None => backup_file(&skill_file)?,
            };
            println!("[+] Backed up existing SKILL.md to: {}", bak.display());
            fs::write(&skill_file, EMBEDDED_SKILL_MD)?;
            println!("[+] Updated agent skill: {}", skill_file.display());
            Ok(Some(bak))
        } else {
            println!("[*] Skipped SKILL.md (kept existing custom skill).");
            Ok(None)
        }
    } else {
        fs::write(&skill_file, EMBEDDED_SKILL_MD)?;
        println!("[+] Installed agent skill: {}", skill_file.display());
        Ok(None)
    }
}

/// Install/sync canonical agent skill using the embedded SKILL.md asset
pub fn install_antigravity(
    target_dir: Option<&Path>,
) -> Result<String, Box<dyn std::error::Error>> {
    ensure_skill_with_prompt(target_dir, true)?;
    let dest_dir = target_dir
        .map(|p| p.to_path_buf())
        .or_else(crate::config::get_configured_skill_dir)
        .unwrap_or_else(get_default_skill_dir);
    Ok(format!(
        "Agent skill installed: {}",
        dest_dir.join("SKILL.md").display()
    ))
}

/// Installs canonical agent skill into all detected agent environments (or default skill dir
/// if none detected). Modifying workspace project files (CLAUDE.md, AGENTS.md, .cursorrules,
/// copilot-instructions.md) has been completely discontinued.
pub fn auto_detect_and_install_all(_workspace: Option<&Path>) -> Vec<String> {
    let mut results = Vec::new();
    let detected = detect_agent_skill_dirs();
    if detected.is_empty() {
        if ensure_skill_with_prompt(None, true).is_ok() {
            let skill_dir =
                crate::config::get_configured_skill_dir().unwrap_or_else(get_default_skill_dir);
            let skill_file = skill_dir.join("SKILL.md");
            results.push(format!(
                "[+] Installed agent skill: {}",
                skill_file.display()
            ));
        }
        return results;
    }

    for agent in detected {
        if ensure_skill_with_prompt(Some(&agent.path), true).is_ok() {
            results.push(format!(
                "[+] Installed agent skill ({}): {}",
                agent.name,
                agent.path.join("SKILL.md").display()
            ));
        }
    }
    results
}
