use experienced_llms::agents::antigravity::AntigravityAdapter;
use experienced_llms::agents::process_hook_stop;
use experienced_llms::consolidator::InterdayConsolidator;
use experienced_llms::db;
use experienced_llms::doctor::{run_doctor_checks_with_options, CheckSeverity};
use experienced_llms::error_log;
use experienced_llms::llm_client::{LLMClient, MockLLMClient};
use experienced_llms::models::{FactCategory, MemoryFact};
use experienced_llms::time_util;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::tempdir;

struct FailingLLMClient;

impl LLMClient for FailingLLMClient {
    fn generate(
        &self,
        _system_prompt: &str,
        _user_prompt: &str,
        _json_mode: bool,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Err("simulated LLM outage".into())
    }
}

#[test]
fn test_hook_stop_filters_user_input_and_tracks_cursor_and_spawns() {
    let dir = tempdir().unwrap();
    let home = dir.path().join(".experienced-llms");
    let db_path = home.join("memory.db");
    fs::create_dir_all(&home).unwrap();

    let transcript = dir.path().join("transcript.jsonl");
    let mut f = fs::File::create(&transcript).unwrap();
    writeln!(
        f,
        r#"{{"type":"USER_INPUT","content":"Always use WSL for npm"}}"#
    )
    .unwrap();
    writeln!(
        f,
        r#"{{"type":"PLANNER_RESPONSE","content":"Assistant prose"}}"#
    )
    .unwrap();
    writeln!(f, r#"{{"type":"GENERIC","content":"Tool output"}}"#).unwrap();
    writeln!(f, r#"{{"type":"THINKING","content":"Internal reasoning"}}"#).unwrap();
    drop(f);

    let payload = serde_json::json!({
        "conversationId": "conv-1",
        "transcriptPath": transcript.to_string_lossy(),
        "hookEventName": "Stop"
    })
    .to_string();

    let adapter = AntigravityAdapter;
    let spawned = Arc::new(AtomicBool::new(false));
    let spawned_ref = spawned.clone();
    let (inserted, did_spawn) = process_hook_stop(&adapter, &payload, &home, &db_path, || {
        spawned_ref.store(true, Ordering::SeqCst);
        Ok(())
    })
    .unwrap();

    assert_eq!(inserted, 1);
    assert!(did_spawn);
    assert!(spawned.load(Ordering::SeqCst));

    let conn = db::get_connection(Some(&db_path)).unwrap();
    let turns = db::get_pending_turns(&conn).unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].content, "Always use WSL for npm");

    // Re-running stop hook with no new lines reads zero new messages
    let (inserted2, did_spawn2) =
        process_hook_stop(&adapter, &payload, &home, &db_path, || Ok(())).unwrap();
    assert_eq!(inserted2, 0);
    assert!(!did_spawn2);
}

#[test]
fn test_pending_turns_purged_older_than_24h_and_preserved_on_failure() {
    let dir = tempdir().unwrap();
    let home = dir.path().join(".experienced-llms");
    let db_path = home.join("memory.db");
    fs::create_dir_all(&home).unwrap();
    experienced_llms::config::ensure_template_in(&home).unwrap();
    let conn = db::init_db(Some(&db_path)).unwrap();

    let now = time_util::now_unix_secs();
    let old_ts = time_util::format_rfc3339_utc(now - db::PENDING_TURNS_WINDOW_SECS - 120);
    let fresh_ts = time_util::format_rfc3339_utc(now - 600);

    db::insert_pending_turn(&conn, "s1", "antigravity", "stale turn >24h", Some(&old_ts)).unwrap();
    let fresh_id = db::insert_pending_turn(
        &conn,
        "s1",
        "antigravity",
        "fresh turn within 24h",
        Some(&fresh_ts),
    )
    .unwrap();
    drop(conn);

    // 1. Failing consolidation purges >24h turns but preserves fresh turns!
    let fail_cons =
        InterdayConsolidator::with_home(Some(Box::new(FailingLLMClient)), Some(home.clone()));
    let res = fail_cons.consolidate(None, None, Some("test"), Some(&db_path));
    assert!(res.is_err());

    let conn = db::get_connection(Some(&db_path)).unwrap();
    let after_fail = db::get_pending_turns(&conn).unwrap();
    assert_eq!(after_fail.len(), 1);
    assert_eq!(after_fail[0].id, fresh_id);
    assert_eq!(after_fail[0].content, "fresh turn within 24h");
    drop(conn);

    // 2. Successful consolidation writes EXPERIENCE.md and THEN drops processed pending_turns
    let mock_json = serde_json::json!({
        "updated_experience_markdown": "# Master AI Experience\n\n## 1. User Directives & Preferences\n- Check project config convention before assuming settings storage\n",
        "new_facts": [
            {
                "category": "defensive_heuristic",
                "rule_statement": "Check project config convention before assuming settings storage",
                "context_reason": "Projects differ between .env and JSON config"
            }
        ],
        "obsolete_fact_ids": [],
        "processed_pending_ids": [],
        "processed_pending_turn_ids": [fresh_id],
        "summary_of_changes": "Synthesized global config meta-rule."
    });

    let mock_cons = InterdayConsolidator::with_home(
        Some(Box::new(MockLLMClient::new(mock_json.to_string()))),
        Some(home.clone()),
    );
    mock_cons
        .consolidate(None, None, Some("test"), Some(&db_path))
        .unwrap();

    let conn = db::get_connection(Some(&db_path)).unwrap();
    assert!(
        db::get_pending_turns(&conn).unwrap().is_empty(),
        "processed pending_turns must be dropped after EXPERIENCE.md write succeeds"
    );
    let exp = fs::read_to_string(home.join("EXPERIENCE.md")).unwrap();
    assert!(exp.contains("Check project config convention before assuming settings storage"));
}

#[test]
fn test_contradicted_fact_is_hard_deleted_from_sqlite() {
    let dir = tempdir().unwrap();
    let home = dir.path().join(".experienced-llms");
    let db_path = home.join("memory.db");
    fs::create_dir_all(&home).unwrap();
    experienced_llms::config::ensure_template_in(&home).unwrap();
    let conn = db::init_db(Some(&db_path)).unwrap();

    let mut old_fact = MemoryFact::new(FactCategory::UserPreference, "Always use A");
    old_fact.is_consolidated = 1;
    let old_id = db::insert_fact(&conn, &old_fact).unwrap();
    let turn_id =
        db::insert_pending_turn(&conn, "s2", "antigravity", "No, use B instead", None).unwrap();
    drop(conn);

    let mock_json = serde_json::json!({
        "updated_experience_markdown": "# Master AI Experience\n\n## 1. User Directives & Preferences\n- Always use B\n",
        "new_facts": [
            {
                "category": "user_preference",
                "rule_statement": "Always use B"
            }
        ],
        "obsolete_fact_ids": [old_id],
        "processed_pending_ids": [],
        "processed_pending_turn_ids": [turn_id],
        "summary_of_changes": "Replaced A with B and hard-deleted A."
    });

    let cons = InterdayConsolidator::with_home(
        Some(Box::new(MockLLMClient::new(mock_json.to_string()))),
        Some(home.clone()),
    );
    cons.consolidate(None, None, Some("test"), Some(&db_path))
        .unwrap();

    let conn = db::get_connection(Some(&db_path)).unwrap();
    assert!(
        db::get_fact_by_id(&conn, old_id).unwrap().is_none(),
        "contradicted fact must be hard-deleted from SQLite"
    );
    let active = db::get_active_facts(&conn, None).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].rule_statement, "Always use B");
}

#[test]
fn test_cli_hook_session_start_and_stop_roundtrip() {
    let dir = tempdir().unwrap();
    let home = dir.path().join(".experienced-llms");
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // Simulate Antigravity being installed on the user's system
    fs::create_dir_all(dir.path().join(".gemini")).unwrap();

    let init = Command::new(exe)
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success());

    // Both skill and hooks should be installed inside isolated HOME/.gemini/config/
    assert!(dir
        .path()
        .join(".gemini")
        .join("config")
        .join("skills")
        .join("experienced-llms")
        .join("SKILL.md")
        .exists());
    assert!(dir
        .path()
        .join(".gemini")
        .join("config")
        .join("hooks.json")
        .exists());

    // SessionStart outputs valid injectSteps JSON containing EXPERIENCE.md
    let start_out = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["_hook", "session-start", "--agent", "antigravity"])
        .output()
        .unwrap();
    assert!(start_out.status.success());
    let start_json: serde_json::Value =
        serde_json::from_slice(&start_out.stdout).expect("valid SessionStart JSON");
    let injected = start_json["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap_or("");
    assert!(injected.contains("# Master AI Experience"));

    // Stop hook ingests USER_INPUT and returns immediately with {"decision":"stop"}
    let transcript = dir.path().join("t.jsonl");
    fs::write(
        &transcript,
        "{\"type\":\"USER_INPUT\",\"content\":\"Keep installers slim\"}\n{\"type\":\"GENERIC\",\"content\":\"ignore me\"}\n",
    )
    .unwrap();
    let stdin_payload = serde_json::json!({
        "conversationId": "cli-conv-1",
        "transcriptPath": transcript.to_string_lossy(),
        "hookEventName": "Stop"
    })
    .to_string();

    let mut child = Command::new(exe)
        .env("EXPERIENCED_LLMS_HOME", &home)
        .args(["_hook", "stop", "--agent", "antigravity"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin_payload.as_bytes())
        .unwrap();
    let stop_out = child.wait_with_output().unwrap();
    assert!(stop_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stop_out.stdout).trim(),
        r#"{"decision":"stop"}"#
    );

    let conn = db::get_connection(Some(&home.join("memory.db"))).unwrap();
    let turns = db::get_pending_turns(&conn).unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].content, "Keep installers slim");
}

#[test]
fn test_doctor_flags_inactivity_and_error_log() {
    let dir = tempdir().unwrap();
    let home = dir.path().join(".experienced-llms");
    let db_path = home.join("memory.db");
    fs::create_dir_all(&home).unwrap();
    experienced_llms::config::ensure_directories_in(&home).unwrap();
    experienced_llms::config::ensure_template_in(&home).unwrap();
    let _conn = db::init_db(Some(&db_path)).unwrap();

    // Write an error log entry
    error_log::append_error(&home, "hook:stop", "sample test error");

    let report = run_doctor_checks_with_options(Some(&home), Some(&db_path), false);
    let activity = report
        .checks
        .iter()
        .find(|c| c.name == "Activity Window")
        .expect("Activity Window check missing");
    assert_eq!(activity.severity, CheckSeverity::Warn);
    assert!(activity.message.contains(">24h"));

    let err_check = report
        .checks
        .iter()
        .find(|c| c.name == "Error Log")
        .expect("Error Log check missing");
    assert_eq!(err_check.severity, CheckSeverity::Warn);
    assert!(err_check.message.contains("sample test error"));
}

#[test]
fn test_cli_init_installs_only_supported_and_installed_agents() {
    let exe = env!("CARGO_BIN_EXE_experienced-llms");

    // Case 1: Both .gemini (supported) and .codex (not yet supported) exist -> installs only antigravity
    let dir_both = tempdir().unwrap();
    let home_both = dir_both.path().join(".experienced-llms");
    fs::create_dir_all(dir_both.path().join(".gemini")).unwrap();
    fs::create_dir_all(dir_both.path().join(".codex")).unwrap();

    let out_both = Command::new(exe)
        .env("HOME", dir_both.path())
        .env("USERPROFILE", dir_both.path())
        .env("EXPERIENCED_LLMS_HOME", &home_both)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert!(out_both.status.success());
    assert!(dir_both
        .path()
        .join(".gemini/config/skills/experienced-llms/SKILL.md")
        .exists());
    assert!(dir_both.path().join(".gemini/config/hooks.json").exists());
    assert!(
        !dir_both
            .path()
            .join(".codex/skills/experienced-llms/SKILL.md")
            .exists(),
        "unsupported agent (.codex) must not be installed by init"
    );

    // Case 2: Only .codex exists (antigravity not installed) -> does NOT create .gemini
    let dir_codex_only = tempdir().unwrap();
    let home_codex_only = dir_codex_only.path().join(".experienced-llms");
    fs::create_dir_all(dir_codex_only.path().join(".codex")).unwrap();

    let out_codex_only = Command::new(exe)
        .env("HOME", dir_codex_only.path())
        .env("USERPROFILE", dir_codex_only.path())
        .env("EXPERIENCED_LLMS_HOME", &home_codex_only)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert!(out_codex_only.status.success());
    assert!(
        !dir_codex_only.path().join(".gemini").exists(),
        "must not create .gemini when antigravity is not installed"
    );
    assert!(String::from_utf8_lossy(&out_codex_only.stdout)
        .contains("No supported agent installations detected"));

    // Case 3: Plain `init` (without --yes) also installs skill + hooks for installed supported agents
    let dir_plain = tempdir().unwrap();
    let home_plain = dir_plain.path().join(".experienced-llms");
    fs::create_dir_all(dir_plain.path().join(".gemini")).unwrap();

    let out_plain = Command::new(exe)
        .env("HOME", dir_plain.path())
        .env("USERPROFILE", dir_plain.path())
        .env("EXPERIENCED_LLMS_HOME", &home_plain)
        .arg("init")
        .output()
        .unwrap();
    assert!(out_plain.status.success());
    assert!(dir_plain
        .path()
        .join(".gemini/config/skills/experienced-llms/SKILL.md")
        .exists());
    assert!(dir_plain.path().join(".gemini/config/hooks.json").exists());
}
