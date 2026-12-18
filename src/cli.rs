use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::str::FromStr;

use crate::autoconsolidate;
use crate::config;
use crate::consolidator;
use crate::db;
use crate::doctor;
use crate::integrations;
use crate::intraday;
use crate::llm_client;
use crate::models::FactCategory;
use crate::renderer;
use crate::updater;

#[derive(Parser, Debug)]
#[command(name = "experienced-llms")]
#[command(version)]
#[command(about = "Experienced LLMs: Autonomous Self-Learning & Memory Consolidation", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Log an intraday rule or correction (fast, instant capture)
    Log {
        /// Concise operational rule statement
        statement: String,

        /// Classification of the rule
        #[arg(short = 'c', long = "category", default_value = "user_preference")]
        category: String,

        /// Scope / repository tag
        #[arg(short = 's', long = "scope", default_value = "global")]
        scope: String,

        /// Context or reason behind this rule
        #[arg(short = 'r', long = "reason", default_value = "")]
        reason: String,

        /// Optional session identifier
        #[arg(long = "session-id", default_value = "")]
        session_id: String,

        /// Skip automatic daily consolidation for this log call
        #[arg(long = "no-consolidate")]
        no_consolidate: bool,
    },

    /// Rebuild clean EXPERIENCE.md directly from active SQLite facts
    #[command(hide = true)]
    Render {
        /// Override maximum words ceiling for EXPERIENCE.md (default: 1200)
        #[arg(long = "max-words")]
        max_words: Option<usize>,
    },

    /// Show active facts, last consolidation date, and engine status
    Status,

    /// Run diagnostic checks on environment, config, SQLite, LLM CLI, and skill sync
    Doctor,

    /// Install instructions into AI agents (antigravity, pi, codex, copilot, claude, cursor, windsurf, all)
    #[command(hide = true)]
    Integrate {
        /// Target agent (antigravity, pi, codex, copilot, claude, cursor, windsurf, skill, all)
        #[arg(short = 't', long = "target", default_value = "all")]
        target: String,

        /// Target workspace path (defaults to current directory)
        #[arg(short = 'w', long = "workspace")]
        workspace: Option<PathBuf>,
    },

    /// Run pending full-stack migrations across database, skills, and configuration
    #[command(hide = true)]
    Migrate,

    /// Initialize SQLite schema, default template, and agent skill
    Init {
        /// Optional database file path
        #[arg(long = "db-path")]
        db_path: Option<PathBuf>,

        /// Optional target directory for agent skill (SKILL.md)
        #[arg(long = "skill-dir")]
        skill_dir: Option<PathBuf>,

        /// Configure LLM command for consolidation (e.g. 'agy', 'claude -p')
        #[arg(long = "llm")]
        llm: Option<String>,

        /// Automatically approve prompts (e.g. file overwrite)
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },

    /// View or adjust configuration (LLM CLI command, max words, skill dir)
    Config {
        /// Set or update the LLM CLI command (e.g. 'agy', 'claude -p', 'ollama run mistral')
        #[arg(long = "llm")]
        llm: Option<String>,

        /// Clear the configured LLM CLI command (set to null)
        #[arg(long = "clear-llm")]
        clear_llm: bool,

        /// Override maximum words ceiling for EXPERIENCE.md
        #[arg(long = "max-words")]
        max_words: Option<usize>,

        /// Configure target directory for agent skill (SKILL.md)
        #[arg(long = "skill-dir")]
        skill_dir: Option<PathBuf>,

        /// Enable or disable automatic daily consolidation on log (true|false)
        #[arg(long = "auto-consolidate")]
        auto_consolidate: Option<bool>,

        /// Minimum pending facts required before auto-consolidation triggers
        #[arg(long = "min-pending")]
        min_pending: Option<usize>,

        /// Display current configuration values
        #[arg(long = "show")]
        show: bool,
    },

    /// Self-update experienced-llms to the latest release
    Update {
        /// Check for available updates without installing
        #[arg(long)]
        check: bool,

        /// Automatically approve prompts (e.g. file overwrite)
        #[arg(short = 'y', long = "yes")]
        yes: bool,

        /// Pin to a specific release tag
        #[arg(long)]
        tag: Option<String>,
    },

    /// Consolidate multi-day experiences into EXPERIENCE.md via LLM
    Consolidate {
        /// Target date YYYY-MM-DD
        #[arg(short = 'd', long = "date")]
        date: Option<String>,

        /// External CLI LLM command (e.g. 'agy', 'claude -p', 'ollama run mistral')
        #[arg(long = "llm")]
        llm: Option<String>,

        /// Override maximum words ceiling for EXPERIENCE.md (default: 1200)
        #[arg(long = "max-words")]
        max_words: Option<usize>,

        /// Force consolidation LLM call even when there are no pending facts
        #[arg(long = "force")]
        force: bool,
    },

    /// Inspect, search, edit, verify, supersede, or delete stored memory facts
    Facts {
        #[command(subcommand)]
        action: FactsAction,
    },
}

#[derive(Subcommand, Debug)]
pub enum FactsAction {
    /// List stored memory facts
    List {
        /// Filter by status (active, superseded, archived, user_verified, all)
        #[arg(long = "status")]
        status: Option<String>,

        /// Filter by category
        #[arg(long = "category")]
        category: Option<String>,

        /// Filter by scope
        #[arg(long = "scope")]
        scope: Option<String>,

        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },

    /// Search facts by rule statement or context reason
    Search {
        /// Search query
        query: String,

        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },

    /// Delete (or archive) a fact by ID
    Delete {
        /// Fact ID
        id: i64,

        /// Soft-archive instead of permanently deleting
        #[arg(long = "archive")]
        archive: bool,
    },

    /// Edit an existing fact by ID
    Edit {
        /// Fact ID
        id: i64,

        /// Updated rule statement
        #[arg(long = "statement")]
        statement: Option<String>,

        /// Updated category
        #[arg(long = "category")]
        category: Option<String>,

        /// Updated scope
        #[arg(long = "scope")]
        scope: Option<String>,

        /// Updated context reason (pass "" to clear)
        #[arg(long = "reason")]
        reason: Option<String>,
    },

    /// Promote a fact to user_verified status
    Verify {
        /// Fact ID
        id: i64,
    },

    /// Manually mark an older fact as superseded by a newer fact
    Supersede {
        /// ID of the older fact to supersede
        old_id: i64,

        /// ID of the newer replacement fact
        new_id: i64,
    },
}

pub fn run_cli() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Init {
            db_path,
            skill_dir,
            llm,
            yes,
        } => {
            println!("Initializing Experienced LLMs...");
            config::ensure_directories()?;
            config::ensure_template_with_prompt(&config::get_experienced_home(), yes)?;
            if let Some(ref sd) = skill_dir {
                let _ = config::save_configured_skill_dir(sd);
            }
            integrations::ensure_skill_with_prompt(skill_dir.as_deref(), yes)?;
            config::ensure_llm_cmd_with_prompt(yes, llm.as_deref())?;
            db::init_db(db_path.as_deref())?;
            let (count, _) = renderer::rebuild_master_experience(db_path.as_deref(), None)?;
            println!(
                "Initialized Experienced LLMs at: {}",
                config::get_experienced_home().display()
            );
            println!("Rendered active experience with {} facts.", count);
        }

        Commands::Config {
            llm,
            clear_llm,
            max_words,
            skill_dir,
            auto_consolidate,
            min_pending,
            show,
        } => {
            let mut cfg = config::load_config();
            let mut mutated = false;

            if clear_llm {
                cfg.external_llm_cmd = None;
                mutated = true;
                println!("[✓] Cleared LLM CLI command (set to null).");
            } else if let Some(cmd) = llm {
                let trimmed = cmd.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                    cfg.external_llm_cmd = None;
                    println!("[✓] Cleared LLM CLI command (set to null).");
                } else {
                    cfg.external_llm_cmd = Some(trimmed.to_string());
                    println!("[✓] Configured LLM CLI command: \"{}\"", trimmed);
                }
                mutated = true;
            }

            if let Some(mw) = max_words {
                cfg.max_experience_words = mw;
                mutated = true;
                println!("[✓] Updated max experience words: {}", mw);
            }

            if let Some(sd) = skill_dir {
                cfg.skill_dir = Some(sd.to_string_lossy().to_string());
                mutated = true;
                println!("[✓] Updated skill directory: {}", sd.display());
            }

            if let Some(ac) = auto_consolidate {
                cfg.auto_consolidate = ac;
                mutated = true;
                println!("[✓] Updated auto_consolidate: {}", ac);
            }

            if let Some(mp) = min_pending {
                cfg.min_pending_for_autoconsolidate = mp.max(1);
                mutated = true;
                println!(
                    "[✓] Updated min_pending_for_autoconsolidate: {}",
                    cfg.min_pending_for_autoconsolidate
                );
            }

            if mutated {
                config::save_config(&cfg)?;
            }
            if !mutated || show {
                let cfg_file = config::get_config_file();
                println!("Experienced LLMs Configuration ({}):", cfg_file.display());
                match &cfg.external_llm_cmd {
                    Some(cmd) => println!("  LLM CLI Command:      {}", cmd),
                    None => println!("  LLM CLI Command:      (None / null) -> consolidation will fail hard until configured"),
                }
                println!("  Max Experience Words: {}", cfg.max_experience_words);
                println!("  Auto Consolidate:     {}", cfg.auto_consolidate);
                println!(
                    "  Min Pending Facts:    {}",
                    cfg.min_pending_for_autoconsolidate
                );
                let skill_dir_str = config::get_configured_skill_dir()
                    .map(|d| d.display().to_string())
                    .unwrap_or_else(|| "(Default autodetection)".to_string());
                println!("  Skill Directory:      {}", skill_dir_str);

                let legacy_keys = config::find_legacy_config_keys(&cfg_file);
                if !legacy_keys.is_empty() {
                    println!(
                        "  [!] Legacy unused config keys detected: {} (re-saving config removes them)",
                        legacy_keys.join(", ")
                    );
                }
            }
        }

        Commands::Update { check, yes, tag } => {
            updater::run_self_update(check, yes, tag.as_deref())?;
        }

        Commands::Migrate => {
            let conn = db::get_connection(None)?;
            db::run_migrations(&conn)?;
            println!("[✓] All migrations up to date. Zero pending migrations.");
        }

        Commands::Log {
            statement,
            category,
            scope,
            reason,
            session_id,
            no_consolidate,
        } => {
            let cat = FactCategory::from_str(&category).map_err(|_| {
                format!(
                    "Invalid --category '{}'. Valid categories: user_preference, defensive_heuristic, technical_decision, mistake_correction, project_gotcha",
                    category
                )
            })?;
            let scope_opt = if scope.trim().is_empty() {
                None
            } else {
                Some(scope.as_str())
            };
            let reason_opt = if reason.trim().is_empty() {
                None
            } else {
                Some(reason.as_str())
            };
            let session_opt = if session_id.trim().is_empty() {
                None
            } else {
                Some(session_id.as_str())
            };

            let fact =
                intraday::log_intraday(&statement, cat, scope_opt, reason_opt, session_opt, None)?;

            println!(
                "Logged [{}] ({}): {}",
                fact.category.as_str().to_uppercase(),
                fact.scope,
                fact.rule_statement
            );

            // Auto-consolidation: check if previous consolidation was on a previous day
            // Fails hard if auto-consolidation is needed and cannot complete
            if !no_consolidate {
                if let Err(err) = autoconsolidate::check_and_run_autoconsolidation(None, None) {
                    eprintln!("[-] {}", err);
                    std::process::exit(1);
                }
            }
        }

        Commands::Render { max_words } => {
            let limit = max_words.or_else(|| Some(config::load_config().max_experience_words));
            let (count, _) = renderer::rebuild_master_experience(None, limit)?;
            println!(
                "[✓] Rendered clean EXPERIENCE.md directly from active SQLite facts ({} active facts): {}",
                count,
                config::get_master_experience_file().display()
            );
        }

        Commands::Doctor => {
            let report = doctor::run_doctor_checks(None, None);
            doctor::print_doctor_report(&report);
            if report.has_failures() {
                std::process::exit(1);
            }
        }

        Commands::Status => {
            let home = config::get_experienced_home();
            let master_file = config::get_master_experience_file();
            let db_path = config::get_db_path();

            println!("Home: {}", home.display());
            println!(
                "Master Experience: {}",
                if master_file.exists() {
                    "Exists"
                } else {
                    "Not yet created"
                }
            );

            let cfg = config::load_config();
            match &cfg.external_llm_cmd {
                Some(cmd) => println!("LLM CLI Command: {}", cmd),
                None => println!("LLM CLI Command: (None / null) -> consolidation will fail hard until configured"),
            }

            if let Some(lock_meta) = autoconsolidate::get_lock_status(&home) {
                let remaining = lock_meta.expires_at_unix - chrono::Utc::now().timestamp();
                println!(
                    "Consolidation Lock: Active (expires in {}s, PID: {})",
                    remaining.max(0),
                    lock_meta.pid
                );
            }

            if db_path.exists() {
                if let Ok(conn) = db::get_connection(Some(&db_path)) {
                    let last_cons = autoconsolidate::get_last_consolidation_date(&conn)
                        .ok()
                        .flatten()
                        .map(|d| d.format("%Y-%m-%d").to_string())
                        .unwrap_or_else(|| "Never".to_string());
                    println!("Last Consolidation: {}", last_cons);

                    let facts = db::get_active_facts(&conn, None).unwrap_or_default();

                    println!("\n=== Active Memory Facts ===");
                    if facts.is_empty() {
                        println!("  (None recorded yet)");
                    } else {
                        for f in facts.iter().take(15) {
                            let id_str = f.id.map(|i| format!("#{}", i)).unwrap_or_default();
                            println!(
                                "  {} [{}] ({}): {}",
                                id_str,
                                f.category.as_str(),
                                f.scope,
                                f.rule_statement
                            );
                        }
                        if facts.len() > 15 {
                            println!("  ... and {} more.", facts.len() - 15);
                        }
                    }
                }
            } else {
                println!("Database not initialized. Run 'experienced-llms init'.");
            }
        }

        Commands::Integrate {
            target,
            workspace: _,
        } => {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            match target.to_lowercase().as_str() {
                "antigravity" | "gemini" => {
                    let dir = home
                        .join(".gemini")
                        .join("config")
                        .join("skills")
                        .join("experienced-llms");
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "pi" => {
                    let dir = home
                        .join(".pi")
                        .join("agent")
                        .join("skills")
                        .join("experienced-llms");
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "codex" => {
                    let codex_home = std::env::var("CODEX_HOME")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                        .map(config::resolve_path);
                    let dir = integrations::get_codex_skill_dir(&home, codex_home.as_deref());
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "copilot" => {
                    let copilot_dirs = std::env::var("COPILOT_SKILLS_DIRS")
                        .ok()
                        .filter(|s| !s.trim().is_empty());
                    let dir = integrations::get_copilot_skill_dir(&home, copilot_dirs.as_deref());
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "claude" => {
                    let dir = home.join(".claude").join("skills").join("experienced-llms");
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "cursor" => {
                    let dir = home.join(".cursor").join("skills").join("experienced-llms");
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "windsurf" => {
                    let dir = home
                        .join(".codeium")
                        .join("windsurf")
                        .join("skills")
                        .join("experienced-llms");
                    let msg = integrations::install_antigravity(Some(&dir))?;
                    println!("[+] {}", msg);
                }
                "skill" | "all" => {
                    let results = integrations::auto_detect_and_install_all(None);
                    for res in results {
                        println!("{}", res);
                    }
                }
                _ => {
                    let custom_path = config::resolve_path(&target);
                    let msg = integrations::install_antigravity(Some(&custom_path))?;
                    println!("[+] {}", msg);
                }
            }
        }

        Commands::Consolidate {
            date,
            llm,
            max_words,
            force,
        } => {
            let client = match llm_client::get_llm_client(llm.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[-] Consolidation aborted without mutating facts: {}", e);
                    std::process::exit(1);
                }
            };

            let home = config::get_experienced_home();
            let lock = match autoconsolidate::ConsolidationLock::try_acquire(&home)? {
                Some(l) => l,
                None => {
                    eprintln!(
                        "[-] Consolidation aborted: another consolidation is currently in progress (active lock in {}).",
                        home.display()
                    );
                    std::process::exit(1);
                }
            };

            let consolidator = consolidator::InterdayConsolidator::new(Some(client));
            let engine_type = "cli_external_cmd";
            let res = consolidator.consolidate_with_options(
                date.as_deref(),
                max_words,
                Some(engine_type),
                None,
                force,
            );
            lock.release();

            match res {
                Ok((master_path, summary)) => {
                    println!("[✓] Consolidation complete: {}", master_path.display());
                    println!("[✓] Summary: {}", summary);
                }
                Err(e) => {
                    eprintln!("[-] Consolidation aborted without mutating facts: {}", e);
                    std::process::exit(1);
                }
            }
        }

        Commands::Facts { action } => {
            let conn = db::get_connection(None)?;
            match action {
                FactsAction::List {
                    status,
                    category,
                    scope,
                    json,
                } => {
                    if let Some(ref st) = status {
                        let lower = st.trim().to_lowercase();
                        if !matches!(
                            lower.as_str(),
                            "active" | "superseded" | "archived" | "user_verified" | "all"
                        ) {
                            eprintln!(
                                "[-] Invalid status '{}'. Must be one of: active, superseded, archived, user_verified, all.",
                                st
                            );
                            std::process::exit(1);
                        }
                    }
                    if let Some(ref cat) = category {
                        if FactCategory::from_str(cat).is_err() {
                            eprintln!(
                                "[-] Invalid category '{}'. Valid categories: defensive_heuristic, user_preference, technical_decision, mistake_correction, project_gotcha.",
                                cat
                            );
                            std::process::exit(1);
                        }
                    }
                    let facts = db::list_facts(
                        &conn,
                        status.as_deref(),
                        category.as_deref(),
                        scope.as_deref(),
                    )?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&facts)?);
                    } else if facts.is_empty() {
                        println!("No matching facts found.");
                    } else {
                        for f in &facts {
                            let id_str = f.id.map(|i| format!("#{}", i)).unwrap_or_default();
                            println!(
                                "{} [{}] [{}] ({}) (conf: {:.2}): {}",
                                id_str,
                                f.status.as_str(),
                                f.category.as_str(),
                                f.scope,
                                f.confidence,
                                f.rule_statement
                            );
                        }
                    }
                }

                FactsAction::Search { query, json } => {
                    let facts = db::search_facts(&conn, &query)?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&facts)?);
                    } else if facts.is_empty() {
                        println!("No facts matching '{}'.", query);
                    } else {
                        for f in &facts {
                            let id_str = f.id.map(|i| format!("#{}", i)).unwrap_or_default();
                            println!(
                                "{} [{}] [{}] ({}): {}",
                                id_str,
                                f.status.as_str(),
                                f.category.as_str(),
                                f.scope,
                                f.rule_statement
                            );
                        }
                    }
                }

                FactsAction::Delete { id, archive } => {
                    let affected = db::delete_fact(&conn, id, archive)?;
                    if affected == 0 {
                        eprintln!("[-] Fact #{} not found.", id);
                        std::process::exit(1);
                    }
                    let _ = renderer::rebuild_master_experience(None, None)?;
                    if archive {
                        println!("[✓] Archived fact #{} and rebuilt EXPERIENCE.md.", id);
                    } else {
                        println!("[✓] Deleted fact #{} and rebuilt EXPERIENCE.md.", id);
                    }
                }

                FactsAction::Edit {
                    id,
                    statement,
                    category,
                    scope,
                    reason,
                } => {
                    let parsed_cat = match category {
                        Some(ref c) => match FactCategory::from_str(c) {
                            Ok(fc) => Some(fc),
                            Err(e) => {
                                eprintln!("[-] Invalid category: {}", e);
                                std::process::exit(1);
                            }
                        },
                        None => None,
                    };
                    if statement.is_none()
                        && parsed_cat.is_none()
                        && scope.is_none()
                        && reason.is_none()
                    {
                        eprintln!(
                            "[-] Provide at least one field to edit (--statement, --category, --scope, --reason)."
                        );
                        std::process::exit(1);
                    }
                    let affected = db::edit_fact(
                        &conn,
                        id,
                        statement.as_deref(),
                        parsed_cat,
                        scope.as_deref(),
                        reason.as_deref(),
                    )?;
                    if affected == 0 {
                        eprintln!("[-] Fact #{} not found.", id);
                        std::process::exit(1);
                    }
                    let _ = renderer::rebuild_master_experience(None, None)?;
                    println!("[✓] Updated fact #{} and rebuilt EXPERIENCE.md.", id);
                }

                FactsAction::Verify { id } => {
                    let affected = db::verify_fact(&conn, id)?;
                    if affected == 0 {
                        eprintln!("[-] Fact #{} not found.", id);
                        std::process::exit(1);
                    }
                    let _ = renderer::rebuild_master_experience(None, None)?;
                    println!(
                        "[✓] Verified fact #{} (user_verified) and rebuilt EXPERIENCE.md.",
                        id
                    );
                }

                FactsAction::Supersede { old_id, new_id } => {
                    if old_id == new_id {
                        eprintln!("[-] old_id and new_id cannot be the same (#{}).", old_id);
                        std::process::exit(1);
                    }
                    if db::get_fact_by_id(&conn, old_id)?.is_none() {
                        eprintln!("[-] Fact #{} not found.", old_id);
                        std::process::exit(1);
                    }
                    if db::get_fact_by_id(&conn, new_id)?.is_none() {
                        eprintln!("[-] Replacement fact #{} not found.", new_id);
                        std::process::exit(1);
                    }
                    db::supersede_fact(&conn, old_id, new_id)?;
                    let _ = renderer::rebuild_master_experience(None, None)?;
                    println!(
                        "[✓] Marked fact #{} as superseded by #{} and rebuilt EXPERIENCE.md.",
                        old_id, new_id
                    );
                }
            }
        }
    }

    Ok(())
}
