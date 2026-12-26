pub mod antigravity;

use std::path::Path;
use std::process::{Command, Stdio};

use crate::autoconsolidate;
use crate::config;
use crate::db;
use crate::error_log;
use crate::time_util;

/// Status returned by `AgentAdapter::verify_integration` for `experienced-llms doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationStatus {
    pub agent_id: &'static str,
    pub installed: bool,
    pub healthy: bool,
    pub details: String,
}

/// Normalized lifecycle hook event parsed from an agent's stdin JSON payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookEvent {
    pub conversation_id: Option<String>,
    pub transcript_path: Option<String>,
    pub event_name: Option<String>,
}

/// Contract implemented by each supported coding agent adapter.
/// Core engine modules remain 100% agent-agnostic.
pub trait AgentAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    /// Returns true when this agent is detected as installed on the user's system.
    fn is_installed(&self) -> bool;
    /// Installs/syncs the agent skill (prompts on overwrite unless `auto_yes` is true).
    fn install_skill(&self, auto_yes: bool) -> Result<(), Box<dyn std::error::Error>>;
    /// Installs/syncs the agent lifecycle hooks.
    fn install_hooks(&self) -> Result<(), Box<dyn std::error::Error>>;
    fn verify_integration(&self) -> IntegrationStatus;
    fn parse_hook_payload(&self, stdin_json: &str)
        -> Result<HookEvent, Box<dyn std::error::Error>>;
    fn extract_new_user_messages(
        &self,
        transcript_path: &Path,
        last_line: usize,
    ) -> Result<(Vec<String>, usize), Box<dyn std::error::Error>>;
}

/// Returns the adapter registry (v2.0 PoC: Google Antigravity only).
pub fn all_adapters() -> Vec<Box<dyn AgentAdapter>> {
    vec![Box::new(antigravity::AntigravityAdapter)]
}

/// Look up an adapter by ID (case-insensitive).
pub fn get_adapter(agent_id: &str) -> Option<Box<dyn AgentAdapter>> {
    match agent_id.trim().to_ascii_lowercase().as_str() {
        "antigravity" | "gemini" => Some(Box::new(antigravity::AntigravityAdapter)),
        _ => None,
    }
}

/// Returns the command token used when registering `_hook` entries in agent hook configs.
pub fn hook_executable_command() -> String {
    match std::env::current_exe() {
        Ok(path) => {
            let s = path.to_string_lossy();
            if s.contains(' ') {
                format!("\"{}\"", s)
            } else {
                s.into_owned()
            }
        }
        Err(_) => "experienced-llms".to_string(),
    }
}

/// Spawns `experienced-llms consolidate` completely detached in the background and returns immediately.
pub fn spawn_consolidate_detached() -> std::io::Result<()> {
    let exe =
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("experienced-llms"));
    let mut cmd = Command::new(exe);
    cmd.arg("consolidate")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }

    let _child = cmd.spawn()?;
    Ok(())
}

/// Handles `experienced-llms _hook session-start --agent <name>`.
/// Always fails open (logs errors to `error.log`, outputs valid JSON to stdout).
pub fn handle_hook_session_start(agent_id: &str) -> String {
    let home = config::get_experienced_home();
    let exp_file = home.join("EXPERIENCE.md");
    let content = match std::fs::read_to_string(&exp_file) {
        Ok(c) => c,
        Err(e) => {
            error_log::append_error(
                &home,
                &format!("hook:{}:session-start", agent_id),
                &format!("Failed to read {}: {}", exp_file.display(), e),
            );
            return "{}".to_string();
        }
    };

    let trimmed = content.trim();
    if trimmed.is_empty() {
        return "{}".to_string();
    }

    let payload = serde_json::json!({
        "injectSteps": [
            {
                "systemMessage": {
                    "systemMessage": trimmed
                }
            }
        ]
    });
    payload.to_string()
}

/// Core stop-hook processor parameterized by home/db paths and optional background spawner.
/// Zero LLM tokens, zero regex, always logs errors to `error.log` instead of failing agent exit.
pub fn process_hook_stop(
    adapter: &dyn AgentAdapter,
    stdin_json: &str,
    home: &Path,
    db_path: &Path,
    trigger_spawn: impl FnOnce() -> std::io::Result<()>,
) -> Result<(usize, bool), Box<dyn std::error::Error>> {
    let event = adapter.parse_hook_payload(stdin_json)?;

    let session_id = match event.conversation_id.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => s,
        _ => return Ok((0, false)),
    };
    let transcript_path_str = match event.transcript_path.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => s,
        _ => return Ok((0, false)),
    };

    let transcript_path = config::resolve_path(transcript_path_str);
    if !transcript_path.is_file() {
        return Ok((0, false));
    }

    let mut conn = db::init_db(Some(db_path))?;
    let last_line = db::get_session_cursor(&conn, session_id)?
        .map(|c| c.last_line)
        .unwrap_or(0);

    let (new_messages, new_last_line) =
        adapter.extract_new_user_messages(&transcript_path, last_line)?;

    let inserted = if !new_messages.is_empty() {
        db::insert_pending_turns(&mut conn, session_id, adapter.id(), &new_messages, None)?
    } else {
        0
    };

    if new_last_line > last_line {
        db::upsert_session_cursor(
            &conn,
            session_id,
            adapter.id(),
            &transcript_path.to_string_lossy(),
            new_last_line,
        )?;
    }

    let mut spawned = false;
    let should_run = autoconsolidate::should_autoconsolidate(&conn, time_util::today_utc())?;
    let has_lock = autoconsolidate::get_lock_status(home).is_some();
    if should_run && !has_lock && inserted > 0 {
        if let Err(e) = trigger_spawn() {
            error_log::append_error(
                home,
                &format!("hook:{}:stop", adapter.id()),
                &format!("Failed to spawn detached consolidate: {}", e),
            );
        } else {
            spawned = true;
        }
    }

    Ok((inserted, spawned))
}

/// Handles `experienced-llms _hook stop --agent <name>`.
/// Always returns `{"decision":"stop"}` so it never blocks agent termination.
pub fn handle_hook_stop(agent_id: &str, stdin_json: &str) -> String {
    let home = config::get_experienced_home();
    let db_path = config::get_db_path();
    let ctx = format!("hook:{}:stop", agent_id);

    let adapter = match get_adapter(agent_id) {
        Some(a) => a,
        None => {
            error_log::append_error(&home, &ctx, &format!("Unknown agent '{}'", agent_id));
            return r#"{"decision":"stop"}"#.to_string();
        }
    };

    if let Err(e) = process_hook_stop(
        adapter.as_ref(),
        stdin_json,
        &home,
        &db_path,
        spawn_consolidate_detached,
    ) {
        error_log::append_error(&home, &ctx, &e.to_string());
    }

    r#"{"decision":"stop"}"#.to_string()
}
