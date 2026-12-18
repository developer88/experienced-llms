use experienced_llms::db;
use experienced_llms::models::{FactCategory, FactStatus, MemoryFact};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[test]
fn test_cli_subcommands_sandbox() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home_dir = dir.path().to_path_buf();

    // Test running binary via Command
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // 1. Init
    let init_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home_dir)
        .arg("init")
        .output()
        .expect("Failed to run init");
    assert!(init_out.status.success());

    // Mark today consolidated so daytime log doesn't trigger auto-consolidation without mock LLM
    let db_path = home_dir.join("memory.db");
    let conn = db::get_connection(Some(&db_path)).unwrap();
    let today_rfc = experienced_llms::time_util::now_rfc3339_utc();
    conn.execute(
        "INSERT INTO consolidations (consolidated_at, engine_type, facts_processed, facts_superseded, summary_of_changes) VALUES (?, 'test', 0, 0, 'Today test')",
        rusqlite::params![today_rfc],
    ).unwrap();

    // 2. Log
    let log_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home_dir)
        .args([
            "log",
            "Always test CLI commands",
            "--category",
            "defensive_heuristic",
            "--scope",
            "testing",
        ])
        .output()
        .expect("Failed to run log");
    assert!(log_out.status.success());
    let log_str = String::from_utf8_lossy(&log_out.stdout);
    assert!(log_str.contains("Logged [DEFENSIVE_HEURISTIC] (testing): Always test CLI commands"));

    // 3. Status
    let status_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home_dir)
        .arg("status")
        .output()
        .expect("Failed to run status");
    assert!(status_out.status.success());
    let status_str = String::from_utf8_lossy(&status_out.stdout);
    assert!(status_str.contains("Active Memory Facts"));
    assert!(status_str.contains("Always test CLI commands"));

    // 4. Render
    let render_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home_dir)
        .args(["render", "--max-words", "500"])
        .output()
        .expect("Failed to run render");
    assert!(render_out.status.success());

    // 5. Verify EXPERIENCE.md content
    let master_exp = fs::read_to_string(home_dir.join("EXPERIENCE.md")).unwrap();
    assert!(master_exp.contains("# Master AI Experience"));
    assert!(master_exp.contains("Always test CLI commands"));
}

#[test]
fn test_log_fails_hard_when_no_llm_cmd_configured() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home = dir.path().to_path_buf();
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // 1. Initialize environment with --yes (leaves LLM command as null)
    let init_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["init", "--yes"])
        .output()
        .expect("Failed to run init");
    assert!(init_out.status.success());

    // 2. Call log: since it's the first log and no LLM is configured, it must fail hard
    let log_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args([
            "log",
            "Failing rule due to missing LLM",
            "--category",
            "user_preference",
        ])
        .output()
        .expect("Failed to run log");
    assert!(
        !log_out.status.success(),
        "log must fail hard when auto-consolidation has no LLM CLI"
    );
    let err_str = String::from_utf8_lossy(&log_out.stderr);
    assert!(err_str.contains("Auto-consolidation requires an LLM CLI"));
    assert!(err_str.contains("experienced-llms config --llm"));

    // 3. Configure LLM command via config CLI command
    let mock_json = serde_json::json!({
        "updated_experience_markdown": "# Master AI Experience\n\n## 1. User Directives & Preferences\n- Fixed rule",
        "processed_pending_ids": [1],
        "superseded_fact_ids": [],
        "summary_of_changes": "Consolidation succeeded after config"
    });
    let mock_script = home.join("mock_fixed_llm.sh");
    fs::write(
        &mock_script,
        format!("#!/bin/sh\ncat << 'EOF'\n{}\nEOF\n", mock_json),
    )
    .expect("Failed to write mock script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&mock_script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&mock_script, perms).unwrap();
    }
    let mock_cmd = format!("sh {}", mock_script.display());

    let cfg_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["config", "--llm", &mock_cmd])
        .output()
        .expect("Failed to run config");
    assert!(cfg_out.status.success());
    let cfg_str = String::from_utf8_lossy(&cfg_out.stdout);
    assert!(cfg_str.contains("Configured LLM CLI command"));

    // 4. Now manual consolidate succeeds
    let cons_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .arg("consolidate")
        .output()
        .expect("Failed to run consolidate");
    assert!(cons_out.status.success());
}

#[test]
fn test_config_command_adjust_llm_and_show() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home = dir.path().to_path_buf();
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // 1. Initial config shows null
    let show_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["config", "--show"])
        .output()
        .expect("Failed to run config show");
    assert!(show_out.status.success());
    let show_str = String::from_utf8_lossy(&show_out.stdout);
    assert!(show_str.contains("LLM CLI Command:"));
    assert!(show_str.contains("None / null"));

    // 2. Set LLM command
    let set_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["config", "--llm", "agy"])
        .output()
        .expect("Failed to set LLM");
    assert!(set_out.status.success());
    let set_str = String::from_utf8_lossy(&set_out.stdout);
    assert!(set_str.contains("Configured LLM CLI command: \"agy\""));

    // 3. Inspect updated config
    let show2_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .arg("config")
        .output()
        .expect("Failed to run config");
    assert!(show2_out.status.success());
    let show2_str = String::from_utf8_lossy(&show2_out.stdout);
    assert!(show2_str.contains("LLM CLI Command:      agy"));

    // 4. Clear LLM command
    let clear_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["config", "--clear-llm"])
        .output()
        .expect("Failed to clear LLM");
    assert!(clear_out.status.success());
    let clear_str = String::from_utf8_lossy(&clear_out.stdout);
    assert!(clear_str.contains("Cleared LLM CLI command"));

    // 5. Init with --llm flag configures it directly
    let init2_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["init", "--llm", "claude -p", "--yes"])
        .output()
        .expect("Failed to run init with --llm");
    assert!(init2_out.status.success());
    let init2_str = String::from_utf8_lossy(&init2_out.stdout);
    assert!(init2_str.contains("Configured LLM CLI command: 'claude -p'"));
}

#[test]
fn test_agent_integrations_files() {
    let dir = tempdir().expect("Failed to create tempdir");
    let ws = dir.path().to_path_buf();

    // 1. Antigravity Skill installation from embedded asset
    let ag_dir = ws.join("antigravity_skill");
    let ag_res = experienced_llms::integrations::install_antigravity(Some(&ag_dir));
    assert!(ag_res.is_ok());
    let skill_path = ag_dir.join("SKILL.md");
    assert!(skill_path.exists());
    let content = fs::read_to_string(&skill_path).unwrap();
    assert!(content.contains("name: experienced-llm"));

    // 2. Automated backup on overwrite (hermetic tempdir backup path)
    let backups_dir = ws.join("backups");
    fs::write(&skill_path, "Custom user-modified skill content").unwrap();
    let bak = experienced_llms::integrations::ensure_skill_with_prompt_in(
        Some(&ag_dir),
        true,
        Some(&backups_dir),
    )
    .expect("Failed to ensure skill");
    assert!(bak.is_some(), "Backup path must be returned on overwrite");
    let bak_path = bak.unwrap();
    assert!(bak_path.starts_with(&backups_dir));
    assert!(bak_path.exists());
    let bak_content = fs::read_to_string(&bak_path).unwrap();
    assert_eq!(bak_content, "Custom user-modified skill content");

    // 3. Skip overwrite preserves custom content
    fs::write(&skill_path, "Second custom modification").unwrap();
    let bak2 = experienced_llms::integrations::ensure_skill_with_prompt_in(
        Some(&ag_dir),
        false,
        Some(&backups_dir),
    )
    .expect("Failed to ensure skill");
    assert!(bak2.is_none(), "Backup must not be created when skipping");
    assert_eq!(
        fs::read_to_string(&skill_path).unwrap(),
        "Second custom modification"
    );

    // 4. Custom skill directory installation
    let custom_skill_dir = ws.join("custom_agent_skills");
    let res_custom =
        experienced_llms::integrations::ensure_skill_with_prompt(Some(&custom_skill_dir), true);
    assert!(res_custom.is_ok());
    assert!(custom_skill_dir.join("SKILL.md").exists());

    // 5. Zero workspace pollution: ensure no CLAUDE.md or AGENTS.md created
    experienced_llms::integrations::auto_detect_and_install_all(Some(&ws));
    assert!(
        !ws.join("CLAUDE.md").exists(),
        "CLAUDE.md must NOT be created"
    );
    assert!(
        !ws.join("AGENTS.md").exists(),
        "AGENTS.md must NOT be created"
    );
    assert!(
        !ws.join(".cursorrules").exists(),
        ".cursorrules must NOT be created"
    );
}

#[test]
fn test_template_prompt_and_backup() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home = dir.path().to_path_buf();

    // 1. Initial creation
    let init_res = experienced_llms::config::ensure_template_with_prompt(&home, false);
    assert!(init_res.is_ok());
    let tmpl_path = home.join("template.md");
    assert!(tmpl_path.exists());

    // 2. Custom modification and backup on overwrite
    fs::write(&tmpl_path, "Custom consolidation template with {max_words}").unwrap();
    let bak = experienced_llms::config::ensure_template_with_prompt(&home, true).unwrap();
    assert!(bak.is_some());
    let bak_path = bak.unwrap();
    assert!(bak_path.exists());
    assert_eq!(
        fs::read_to_string(bak_path).unwrap(),
        "Custom consolidation template with {max_words}"
    );
}

#[test]
fn test_cli_integrate_and_status_commands() {
    let dir = tempdir().expect("Failed to create tempdir");
    let ws = dir.path().to_path_buf();
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // 1. Integrate targets (zero workspace pollution)
    let out_claude = Command::new(exe)
        .args([
            "integrate",
            "--target",
            "claude",
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to run integrate claude");
    assert!(out_claude.status.success());
    assert!(
        !ws.join("CLAUDE.md").exists(),
        "CLAUDE.md must NOT be created in workspace"
    );

    let out_all = Command::new(exe)
        .args([
            "integrate",
            "--target",
            "all",
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to run integrate all");
    assert!(out_all.status.success());
    assert!(
        !ws.join("AGENTS.md").exists(),
        "AGENTS.md must NOT be created in workspace"
    );

    // 2. Status command shows system status without scheduler
    let out_status = Command::new(exe)
        .arg("status")
        .output()
        .expect("Failed to run status");
    assert!(out_status.status.success());
    let status_str = String::from_utf8_lossy(&out_status.stdout);
    assert!(status_str.contains("Master Experience:"));
    assert!(!status_str.contains("Scheduler Status:"));

    // 3. Update CLI command check flag
    let out_update = Command::new(exe)
        .args(["update", "--check"])
        .output()
        .expect("Failed to run update check");
    // Even if offline, exit code is handled cleanly without crashing
    let update_str = String::from_utf8_lossy(&out_update.stdout);
    let update_err = String::from_utf8_lossy(&out_update.stderr);
    assert!(
        update_str.contains("Checking for updates") || update_err.contains("Update check failed"),
        "Update output: {}, err: {}",
        update_str,
        update_err
    );
}

#[test]
fn test_skill_packaging_and_compliance() {
    let skill_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("skills")
        .join("experienced-llm")
        .join("SKILL.md");

    assert!(
        skill_path.exists(),
        "skills/experienced-llm/SKILL.md must exist"
    );

    let content = fs::read_to_string(&skill_path).expect("Failed to read SKILL.md");
    let fm_re = regex::Regex::new(r"(?s)^---\r?\n(.*?)\r?\n---").unwrap();
    let caps = fm_re
        .captures(&content)
        .expect("SKILL.md must start with YAML frontmatter bounded by ---");
    let frontmatter = caps.get(1).unwrap().as_str();

    // 1. Name
    let name_re = regex::Regex::new(r"(?m)^name:\s*([\w\-]+)").unwrap();
    let name_caps = name_re
        .captures(frontmatter)
        .expect("Missing 'name' in YAML frontmatter");
    assert_eq!(&name_caps[1], "experienced-llm");

    // 2. Description (< 200 chars, > 20 chars)
    let desc_re = regex::Regex::new(r"(?m)^description:\s*(.+)$").unwrap();
    let desc_caps = desc_re
        .captures(frontmatter)
        .expect("Missing 'description' in YAML frontmatter");
    let desc = desc_caps[1].trim();
    assert!(desc.len() < 200, "Description must be < 200 chars");
    assert!(desc.len() > 20, "Description must be > 20 chars");

    // 3. Version
    let ver_re = regex::Regex::new(r"(?m)^version:\s*(.+)$").unwrap();
    let ver_caps = ver_re
        .captures(frontmatter)
        .expect("Missing 'version' in YAML frontmatter");
    assert_eq!(ver_caps[1].trim(), "1.2.2");

    // 4. Author
    let author_re = regex::Regex::new(r"(?m)^author:\s*(.+)$").unwrap();
    let author_caps = author_re
        .captures(frontmatter)
        .expect("Missing 'author' in YAML frontmatter");
    assert_eq!(author_caps[1].trim(), "developer88");

    // 5. Repository
    let repo_re = regex::Regex::new(r"(?m)^repository:\s*(.+)$").unwrap();
    let repo_caps = repo_re
        .captures(frontmatter)
        .expect("Missing 'repository' in YAML frontmatter");
    assert_eq!(
        repo_caps[1].trim(),
        "https://github.com/developer88/experienced-llms"
    );

    // 6. License
    let lic_re = regex::Regex::new(r"(?m)^license:\s*(.+)$").unwrap();
    let lic_caps = lic_re
        .captures(frontmatter)
        .expect("Missing 'license' in YAML frontmatter");
    assert_eq!(lic_caps[1].trim(), "MIT");

    // 7. Keywords
    assert!(frontmatter.contains("keywords:"));
    assert!(frontmatter.contains("memory"));
    assert!(frontmatter.contains("persistent-memory"));

    // 8. Operational documentation sections
    assert!(content.contains("# Experienced LLM Operating Protocol"));
    assert!(content.contains("## 1. Startup Bootstrap"));
    assert!(content.contains("## 2. Daytime Operational Logging"));
    assert!(content.contains("## 3. Consolidation Engine"));
    assert!(!content.contains("execute or prompt the user with"));
}

#[test]
fn test_cli_log_rejects_invalid_category() {
    let dir = tempdir().expect("Failed to create tempdir");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    let output = Command::new(exe)
        .args(["log", "Test rule", "--category", "invalid_cat"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("Failed to run experienced-llms log");
    assert!(
        !output.status.success(),
        "Invalid --category should fail instead of silently defaulting"
    );
}

#[test]
fn test_doctor_command_and_checks() {
    let dir = tempdir().expect("Failed to create tempdir");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // Uninitialized home should fail doctor
    let uninit = Command::new(exe)
        .args(["doctor"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("Failed to run doctor");
    assert!(
        !uninit.status.success(),
        "doctor should fail on uninitialized home"
    );

    // Initialize with --llm sh (always in PATH on Unix/WSL) and --yes
    let init = Command::new(exe)
        .args(["init", "--yes", "--llm", "sh", "--skill-dir"])
        .arg(dir.path().join("skill"))
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("Failed to run init");
    assert!(
        init.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );

    let healthy = Command::new(exe)
        .args(["doctor"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("Failed to run doctor on initialized home");
    let stdout = String::from_utf8_lossy(&healthy.stdout);
    assert!(
        healthy.status.success(),
        "doctor should succeed on healthy home; stdout:\n{}\nstderr:\n{}",
        stdout,
        String::from_utf8_lossy(&healthy.stderr)
    );
    assert!(stdout.contains("Status: HEALTHY") || stdout.contains("Status: OK"));
}

#[test]
fn test_fact_lifecycle_cli_and_engine_rules() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home = dir.path();
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // 1. Initialize
    let init = Command::new(exe)
        .args(["init", "--yes", "--llm", "sh", "--skill-dir"])
        .arg(home.join("skill"))
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run init");
    assert!(init.status.success());

    // Seed today's consolidation record so `log` doesn't trigger autoconsolidate against dummy `sh`
    {
        let conn = db::get_connection(Some(&home.join("memory.db"))).expect("Open DB");
        let today_rfc = experienced_llms::time_util::now_sqlite_utc();
        conn.execute(
            "INSERT INTO consolidations (consolidated_at, engine_type, facts_processed, facts_superseded, summary_of_changes) VALUES (?, 'test', 0, 0, 'Today test')",
            rusqlite::params![today_rfc],
        )
        .expect("Seed consolidation");
    }

    // 2. Log a fact twice -> duplicate guard should bump instead of inserting 2 rows
    for _ in 0..2 {
        let log_out = Command::new(exe)
            .args([
                "log",
                "Always use wsl npm",
                "--category",
                "user_preference",
                "--scope",
                "global",
            ])
            .env("EXPERIENCED_LLMS_HOME", home)
            .output()
            .expect("Failed to run log");
        assert!(
            log_out.status.success(),
            "log failed: stdout={}, stderr={}",
            String::from_utf8_lossy(&log_out.stdout),
            String::from_utf8_lossy(&log_out.stderr)
        );
    }

    let list_json = Command::new(exe)
        .args(["facts", "list", "--json"])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run facts list");
    assert!(list_json.status.success());
    let parsed: Vec<MemoryFact> =
        serde_json::from_slice(&list_json.stdout).expect("Valid JSON array from facts list");
    assert_eq!(
        parsed.len(),
        1,
        "Duplicate log must not create a second row"
    );
    let id1 = parsed[0].id.unwrap();

    // 3. Log a second fact and test search, edit, verify, supersede, delete + EXPERIENCE.md sync
    let log2 = Command::new(exe)
        .args([
            "log",
            "Check cargo clippy before commit",
            "--category",
            "defensive_heuristic",
        ])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run log2");
    assert!(log2.status.success());

    let search_out = Command::new(exe)
        .args(["facts", "search", "clippy"])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run facts search");
    assert!(search_out.status.success());
    assert!(
        String::from_utf8_lossy(&search_out.stdout).contains("Check cargo clippy before commit")
    );

    let edit_out = Command::new(exe)
        .args([
            "facts",
            "edit",
            &id1.to_string(),
            "--statement",
            "Always run npm inside WSL",
        ])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run facts edit");
    assert!(edit_out.status.success());
    let exp_after_edit =
        fs::read_to_string(home.join("EXPERIENCE.md")).expect("EXPERIENCE.md should exist");
    assert!(exp_after_edit.contains("Always run npm inside WSL"));

    let verify_out = Command::new(exe)
        .args(["facts", "verify", &id1.to_string()])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run facts verify");
    assert!(verify_out.status.success());

    // Archive stale facts test: user_verified must survive, old low-confidence active must archive
    let conn = db::get_connection(Some(&home.join("memory.db"))).expect("Open DB");
    let mut stale = MemoryFact::new(FactCategory::ProjectGotcha, "Old stale rule");
    stale.confidence = 0.3;
    let stale_id = db::insert_fact(&conn, &stale).expect("Insert stale");
    conn.execute(
        "UPDATE memory_facts SET updated_at = datetime('now', '-120 days') WHERE id IN (?1, ?2)",
        rusqlite::params![id1, stale_id],
    )
    .expect("Backdate timestamps");
    let archived_count = db::archive_stale_facts(&conn, 90).expect("Archive stale");
    assert_eq!(archived_count, 1);
    assert_eq!(
        db::get_fact_by_id(&conn, id1).unwrap().unwrap().status,
        FactStatus::UserVerified
    );
    assert_eq!(
        db::get_fact_by_id(&conn, stale_id).unwrap().unwrap().status,
        FactStatus::Archived
    );

    // Supersede and delete via CLI
    let supersede_out = Command::new(exe)
        .args([
            "facts",
            "supersede",
            &stale_id.to_string(),
            &id1.to_string(),
        ])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run facts supersede");
    assert!(supersede_out.status.success());

    let delete_out = Command::new(exe)
        .args(["facts", "delete", &stale_id.to_string()])
        .env("EXPERIENCED_LLMS_HOME", home)
        .output()
        .expect("Failed to run facts delete");
    assert!(delete_out.status.success());
    assert!(db::get_fact_by_id(&conn, stale_id).unwrap().is_none());
}

#[test]
fn test_backup_file_centralized_and_pruned() {
    let dir = tempdir().expect("Failed to create tempdir");
    let skill_dir = dir.path().join("my_skill");
    fs::create_dir_all(&skill_dir).unwrap();
    let skill_file = skill_dir.join("SKILL.md");
    fs::write(&skill_file, "v0").unwrap();

    // Verify backups go to the dedicated backups dir and never next to SKILL.md
    let backups_dir = dir.path().join("exp_home").join("backups");

    for i in 1..=7 {
        fs::write(&skill_file, format!("v{}", i)).unwrap();
        let bak = experienced_llms::integrations::backup_file_in(&skill_file, &backups_dir)
            .expect("backup_file_in");
        assert!(
            bak.starts_with(&backups_dir),
            "backup {} must live in {:?}",
            bak.display(),
            backups_dir
        );
    }

    // Skill directory must contain NO .bak_* files
    assert!(experienced_llms::integrations::find_stale_skill_backups(&skill_dir).is_empty());

    // Backups dir must prune to MAX_BACKUPS_PER_FILE (5)
    let backup_entries: Vec<_> = fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert_eq!(
        backup_entries.len(),
        experienced_llms::integrations::MAX_BACKUPS_PER_FILE
    );

    // Legacy stale backup inside skill dir should be detected
    let stale_path = skill_dir.join("SKILL.md.bak_20260101_000000");
    fs::write(&stale_path, "legacy").unwrap();
    let found = experienced_llms::integrations::find_stale_skill_backups(&skill_dir);
    assert_eq!(found, vec![stale_path]);
}

#[test]
fn test_doctor_warns_on_bare_agy_and_stale_skill_backups() {
    let dir = tempdir().expect("Failed to create tempdir");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");
    let skill_dir = dir.path().join("skill");
    let fake_agy = dir.path().join("agy");
    fs::write(&fake_agy, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_agy, fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Initialize with bare fake agy path
    let init = Command::new(exe)
        .args(["init", "--yes", "--llm"])
        .arg(&fake_agy)
        .args(["--skill-dir"])
        .arg(&skill_dir)
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("init with bare agy");
    assert!(init.status.success());

    // Place a stale backup inside skill_dir
    fs::write(skill_dir.join("SKILL.md.bak_20260101_000000"), "old").unwrap();

    let doc_warn = Command::new(exe)
        .args(["doctor"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("doctor with warnings");
    let out_warn = String::from_utf8_lossy(&doc_warn.stdout);
    assert!(
        doc_warn.status.success(),
        "warnings should not fail doctor: {}",
        out_warn
    );
    assert!(
        out_warn.contains("missing -p and --model <slug>"),
        "expected bare agy warning, got:\n{}",
        out_warn
    );
    assert!(
        out_warn.contains("Skill Dir Backups"),
        "expected stale skill backups warning, got:\n{}",
        out_warn
    );

    // Configuring -p and --model clears the agy warning
    let cfg_cmd = format!(
        "{} -p --disable-slash-commands --model gemini-helium-low",
        fake_agy.display()
    );
    let _ = Command::new(exe)
        .args(["config", "--llm", &cfg_cmd])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("config agy flags");
    fs::remove_file(skill_dir.join("SKILL.md.bak_20260101_000000")).unwrap();

    let doc_ok = Command::new(exe)
        .args(["doctor"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("doctor healthy");
    let out_ok = String::from_utf8_lossy(&doc_ok.stdout);
    assert!(
        out_ok.contains("Status: HEALTHY"),
        "expected HEALTHY after fixing agy flags & stale backup, got:\n{}",
        out_ok
    );
}

#[test]
fn test_log_no_consolidate_and_config_cost_controls() {
    let dir = tempdir().expect("Failed to create tempdir");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    let init = Command::new(exe)
        .args(["init", "--yes", "--skill-dir"])
        .arg(dir.path().join("skill"))
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("init");
    assert!(init.status.success());

    // --no-consolidate skips auto-consolidation even when no LLM is configured
    let log_skip = Command::new(exe)
        .args(["log", "Rule one", "--no-consolidate"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("log --no-consolidate");
    assert!(
        log_skip.status.success(),
        "log --no-consolidate should succeed without LLM: {}",
        String::from_utf8_lossy(&log_skip.stderr)
    );

    // Configure auto_consolidate=false and min_pending=3
    let cfg_set = Command::new(exe)
        .args([
            "config",
            "--auto-consolidate",
            "false",
            "--min-pending",
            "3",
            "--show",
        ])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("config cost controls");
    assert!(cfg_set.status.success());
    let cfg_out = String::from_utf8_lossy(&cfg_set.stdout);
    assert!(cfg_out.contains("Auto Consolidate:     false"));
    assert!(cfg_out.contains("Min Pending Facts:    3"));

    // Log without --no-consolidate succeeds because auto_consolidate=false
    let log_disabled = Command::new(exe)
        .args(["log", "Rule two"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("log with auto_consolidate=false");
    assert!(
        log_disabled.status.success(),
        "log should skip auto-consolidation when auto_consolidate=false: {}",
        String::from_utf8_lossy(&log_disabled.stderr)
    );

    // Re-enable auto_consolidate=true; with min_pending=3 and only 2 pending facts, still skips!
    let cfg_enable = Command::new(exe)
        .args(["config", "--auto-consolidate", "true"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("re-enable auto_consolidate");
    assert!(cfg_enable.status.success());

    let log_below_threshold = Command::new(exe)
        .args(["log", "Rule three"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("log meeting min_pending=3");
    assert!(
        !log_below_threshold.status.success(),
        "log reaching min_pending=3 with no LLM should fail hard on auto-consolidation"
    );
}

#[test]
fn test_detect_all_seven_agents_and_env_overrides() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home = dir.path();

    for sub in [
        ".gemini", ".pi", ".codex", ".copilot", ".claude", ".cursor", ".codeium",
    ] {
        fs::create_dir_all(home.join(sub)).unwrap();
    }

    let detected = experienced_llms::integrations::detect_agent_skill_dirs_in(home, None, None);
    let names: Vec<&str> = detected.iter().map(|d| d.name).collect();
    assert_eq!(detected.len(), 7, "detected: {:?}", names);
    assert!(names.contains(&"Google Antigravity / Gemini"));
    assert!(names.contains(&"Pi coding agent"));
    assert!(names.contains(&"OpenAI Codex CLI"));
    assert!(names.contains(&"GitHub Copilot CLI"));
    assert!(names.contains(&"Claude Code"));
    assert!(names.contains(&"Cursor"));
    assert!(names.contains(&"Windsurf"));

    // Verify CODEX_HOME and COPILOT_SKILLS_DIRS overrides
    let custom_codex = home.join("custom_codex");
    fs::create_dir_all(&custom_codex).unwrap();
    let custom_copilot = home.join("custom_copilot_skills");
    let custom_copilot_str = format!("{}", custom_copilot.display());

    let overridden = experienced_llms::integrations::detect_agent_skill_dirs_in(
        home,
        Some(&custom_codex),
        Some(&custom_copilot_str),
    );
    let codex_entry = overridden
        .iter()
        .find(|d| d.name == "OpenAI Codex CLI")
        .unwrap();
    assert_eq!(
        codex_entry.path,
        custom_codex.join("skills").join("experienced-llms")
    );
    let copilot_entry = overridden
        .iter()
        .find(|d| d.name == "GitHub Copilot CLI")
        .unwrap();
    assert_eq!(copilot_entry.path, custom_copilot.join("experienced-llms"));
}

#[test]
fn test_cli_integrate_all_seven_targets() {
    let dir = tempdir().expect("Failed to create tempdir");
    let home = dir.path();
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    let cases = [
        (
            "antigravity",
            ".gemini/config/skills/experienced-llms/SKILL.md",
        ),
        ("pi", ".pi/agent/skills/experienced-llms/SKILL.md"),
        ("codex", ".codex/skills/experienced-llms/SKILL.md"),
        ("copilot", ".copilot/skills/experienced-llms/SKILL.md"),
        ("claude", ".claude/skills/experienced-llms/SKILL.md"),
        ("cursor", ".cursor/skills/experienced-llms/SKILL.md"),
        (
            "windsurf",
            ".codeium/windsurf/skills/experienced-llms/SKILL.md",
        ),
    ];

    for (target, rel_path) in cases {
        let out = Command::new(exe)
            .args(["integrate", "--target", target])
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("EXPERIENCED_LLMS_HOME", home.join(".experienced-llms"))
            .env_remove("CODEX_HOME")
            .env_remove("COPILOT_SKILLS_DIRS")
            .output()
            .expect("run integrate");
        assert!(
            out.status.success(),
            "integrate --target {} failed: {}",
            target,
            String::from_utf8_lossy(&out.stderr)
        );
        let expected = home.join(rel_path);
        assert!(
            expected.exists(),
            "expected {} to exist for target {}",
            expected.display(),
            target
        );
    }
}

#[test]
fn test_config_show_warns_on_legacy_keys() {
    let dir = tempdir().expect("Failed to create tempdir");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");
    let cfg_path = dir.path().join("config.json");

    fs::write(
        &cfg_path,
        r#"{
  "max_experience_words": 1200,
  "gemini_model": "gemini-1.5-flash",
  "ollama_base_url": "http://localhost:11434"
}"#,
    )
    .unwrap();

    let legacy = experienced_llms::config::find_legacy_config_keys(&cfg_path);
    assert_eq!(legacy, vec!["gemini_model", "ollama_base_url"]);

    let show = Command::new(exe)
        .args(["config", "--show"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("config --show");
    assert!(show.status.success());
    let stdout = String::from_utf8_lossy(&show.stdout);
    assert!(
        stdout.contains("Legacy unused config keys detected: gemini_model, ollama_base_url"),
        "expected legacy key warning, got:\n{}",
        stdout
    );
}

#[test]
fn test_render_scoped_stdout_filters_and_preserves_master() {
    let dir = tempdir().expect("Failed to create tempdir");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    let init = Command::new(exe)
        .args(["init", "--yes", "--skill-dir"])
        .arg(dir.path().join("skill"))
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("init");
    assert!(init.status.success());

    for (rule, scope) in [
        ("Global security rule", "global"),
        ("Rust WSL rule", "rust"),
        ("Rails root route rule", "rails"),
    ] {
        let out = Command::new(exe)
            .args(["log", rule, "--scope", scope, "--no-consolidate"])
            .env("EXPERIENCED_LLMS_HOME", dir.path())
            .output()
            .expect("log");
        assert!(out.status.success());
    }

    let master_before = fs::read_to_string(dir.path().join("EXPERIENCE.md")).unwrap();
    let scoped = Command::new(exe)
        .args(["render", "--scope", "rust", "--stdout"])
        .env("EXPERIENCED_LLMS_HOME", dir.path())
        .output()
        .expect("render --scope rust --stdout");
    assert!(
        scoped.status.success(),
        "render --scope failed: {}",
        String::from_utf8_lossy(&scoped.stderr)
    );
    let out = String::from_utf8_lossy(&scoped.stdout);
    assert!(out.contains("Global security rule"));
    assert!(out.contains("Rust WSL rule"));
    assert!(!out.contains("Rails root route rule"));

    let master_after = fs::read_to_string(dir.path().join("EXPERIENCE.md")).unwrap();
    assert_eq!(
        master_before, master_after,
        "--stdout must not overwrite EXPERIENCE.md"
    );
}
