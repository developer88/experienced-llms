use serde::Deserialize;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use crate::agents::{hook_executable_command, AgentAdapter, HookEvent, IntegrationStatus};
use crate::config;
use crate::integrations;

pub const HOOK_OWNER_KEY: &str = "experienced-llms";

/// Google Antigravity adapter (`~/.gemini/config/hooks.json`, typed `USER_INPUT` JSONL selector).
pub struct AntigravityAdapter;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AntigravityHookPayload {
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    transcript_path: Option<String>,
    #[serde(default)]
    hook_event_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AntigravityTranscriptLine {
    #[serde(rename = "type", default)]
    record_type: String,
    #[serde(default)]
    content: Option<String>,
}

impl AntigravityAdapter {
    pub fn hooks_json_path(user_home: &Path) -> PathBuf {
        user_home.join(".gemini").join("config").join("hooks.json")
    }

    pub fn skill_dir(user_home: &Path) -> PathBuf {
        user_home
            .join(".gemini")
            .join("config")
            .join("skills")
            .join("experienced-llms")
    }

    pub fn is_installed_in(&self, user_home: &Path) -> bool {
        user_home.join(".gemini").is_dir()
    }

    /// Idempotently merges `experienced-llms` `SessionStart` and `Stop` hooks into `hooks.json`,
    /// preserving any existing top-level hook entries (e.g. `herdr`).
    pub fn install_hooks_in(
        &self,
        user_home: &Path,
        backups_dir: &Path,
        exe_cmd: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let hooks_path = Self::hooks_json_path(user_home);
        if let Some(parent) = hooks_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut root: serde_json::Map<String, serde_json::Value> = if hooks_path.exists() {
            let raw = fs::read_to_string(&hooks_path)?;
            if raw.trim().is_empty() {
                serde_json::Map::new()
            } else {
                match serde_json::from_str::<serde_json::Value>(&raw)? {
                    serde_json::Value::Object(map) => map,
                    _ => {
                        return Err(format!(
                            "Existing {} is not a JSON object",
                            hooks_path.display()
                        )
                        .into());
                    }
                }
            }
        } else {
            serde_json::Map::new()
        };

        let start_cmd = format!("{} _hook session-start --agent antigravity", exe_cmd);
        let stop_cmd = format!("{} _hook stop --agent antigravity", exe_cmd);

        let desired_entry = serde_json::json!({
            "SessionStart": [
                {
                    "type": "command",
                    "command": start_cmd,
                    "timeout": 10
                }
            ],
            "Stop": [
                {
                    "type": "command",
                    "command": stop_cmd,
                    "timeout": 10
                }
            ]
        });

        if root.get(HOOK_OWNER_KEY) == Some(&desired_entry) {
            return Ok(());
        }

        if hooks_path.exists() {
            let _ = integrations::backup_file_in(&hooks_path, backups_dir)?;
        }

        root.insert(HOOK_OWNER_KEY.to_string(), desired_entry);
        let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(root))?;
        fs::write(&hooks_path, serialized)?;
        Ok(())
    }

    pub fn verify_integration_in(&self, user_home: &Path) -> IntegrationStatus {
        let hooks_path = Self::hooks_json_path(user_home);
        let raw = match fs::read_to_string(&hooks_path) {
            Ok(s) => s,
            Err(_) => {
                return IntegrationStatus {
                    agent_id: self.id(),
                    installed: false,
                    healthy: false,
                    details: format!(
                        "Antigravity hooks not found at {} (run 'experienced-llms init --yes')",
                        hooks_path.display()
                    ),
                };
            }
        };

        let val: serde_json::Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => {
                return IntegrationStatus {
                    agent_id: self.id(),
                    installed: true,
                    healthy: false,
                    details: format!("Invalid JSON in {}: {}", hooks_path.display(), e),
                };
            }
        };

        let entry = match val.get(HOOK_OWNER_KEY) {
            Some(e) => e,
            None => {
                return IntegrationStatus {
                    agent_id: self.id(),
                    installed: false,
                    healthy: false,
                    details: format!(
                        "Missing '{}' entry in {} (run 'experienced-llms init --yes')",
                        HOOK_OWNER_KEY,
                        hooks_path.display()
                    ),
                };
            }
        };

        let has_start = entry
            .get("SessionStart")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter().any(|h| {
                    h.get("command")
                        .and_then(|c| c.as_str())
                        .map(|s| s.contains("_hook session-start --agent antigravity"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);

        let has_stop = entry
            .get("Stop")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter().any(|h| {
                    h.get("command")
                        .and_then(|c| c.as_str())
                        .map(|s| s.contains("_hook stop --agent antigravity"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);

        if has_start && has_stop {
            IntegrationStatus {
                agent_id: self.id(),
                installed: true,
                healthy: true,
                details: format!(
                    "SessionStart and Stop hooks active in {}",
                    hooks_path.display()
                ),
            }
        } else {
            let mut missing = Vec::new();
            if !has_start {
                missing.push("SessionStart");
            }
            if !has_stop {
                missing.push("Stop");
            }
            IntegrationStatus {
                agent_id: self.id(),
                installed: true,
                healthy: false,
                details: format!(
                    "Incomplete hooks in {} (missing: {})",
                    hooks_path.display(),
                    missing.join(", ")
                ),
            }
        }
    }
}

impl AgentAdapter for AntigravityAdapter {
    fn id(&self) -> &'static str {
        "antigravity"
    }

    fn is_installed(&self) -> bool {
        dirs::home_dir()
            .map(|h| self.is_installed_in(&h))
            .unwrap_or(false)
    }

    fn install_skill(&self, auto_yes: bool) -> Result<(), Box<dyn std::error::Error>> {
        let user_home = dirs::home_dir().ok_or("Could not determine user home directory")?;
        let dir = Self::skill_dir(&user_home);
        integrations::ensure_skill_with_prompt(Some(&dir), auto_yes)?;
        Ok(())
    }

    fn install_hooks(&self) -> Result<(), Box<dyn std::error::Error>> {
        let user_home = dirs::home_dir().ok_or("Could not determine user home directory")?;
        let backups_dir = config::get_experienced_home().join("backups");
        let exe_cmd = hook_executable_command();
        self.install_hooks_in(&user_home, &backups_dir, &exe_cmd)
    }

    fn verify_integration(&self) -> IntegrationStatus {
        let user_home = match dirs::home_dir() {
            Some(h) => h,
            None => {
                return IntegrationStatus {
                    agent_id: self.id(),
                    installed: false,
                    healthy: false,
                    details: "Could not determine user home directory".to_string(),
                };
            }
        };
        self.verify_integration_in(&user_home)
    }

    fn parse_hook_payload(
        &self,
        stdin_json: &str,
    ) -> Result<HookEvent, Box<dyn std::error::Error>> {
        let payload: AntigravityHookPayload = serde_json::from_str(stdin_json)
            .map_err(|e| format!("Failed to parse Antigravity hook payload: {}", e))?;
        Ok(HookEvent {
            conversation_id: payload.conversation_id,
            transcript_path: payload.transcript_path,
            event_name: payload.hook_event_name,
        })
    }

    fn extract_new_user_messages(
        &self,
        transcript_path: &Path,
        last_line: usize,
    ) -> Result<(Vec<String>, usize), Box<dyn std::error::Error>> {
        let file = fs::File::open(transcript_path)?;
        let reader = BufReader::new(file);

        let mut messages = Vec::new();
        let mut total_lines = 0usize;

        for line_result in reader.lines() {
            let line = line_result?;
            let line_idx = total_lines;
            total_lines += 1;

            if line_idx < last_line {
                continue;
            }

            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            let parsed: AntigravityTranscriptLine = match serde_json::from_str(trimmed) {
                Ok(entry) => entry,
                Err(_) => continue,
            };

            if parsed.record_type == "USER_INPUT" {
                if let Some(content) = parsed.content {
                    let clean = content.trim();
                    if !clean.is_empty() {
                        messages.push(clean.to_string());
                    }
                }
            }
        }

        Ok((messages, total_lines))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_extract_new_user_messages_filters_strictly_and_tracks_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("transcript.jsonl");
        let mut f = fs::File::create(&transcript).unwrap();
        writeln!(f, r#"{{"type":"USER_INPUT","content":"Use WSL for npm"}}"#).unwrap();
        writeln!(f, r#"{{"type":"PLANNER_RESPONSE","content":"Sure thing"}}"#).unwrap();
        writeln!(f, r#"{{"type":"GENERIC","content":"tool output"}}"#).unwrap();
        writeln!(f, r#"{{"type":"THINKING","content":"internal thought"}}"#).unwrap();
        writeln!(
            f,
            r#"{{"type":"USER_INPUT","content":"Never make releases"}}"#
        )
        .unwrap();
        drop(f);

        let adapter = AntigravityAdapter;
        let (msgs, cursor) = adapter.extract_new_user_messages(&transcript, 0).unwrap();
        assert_eq!(msgs, vec!["Use WSL for npm", "Never make releases"]);
        assert_eq!(cursor, 5);

        // Reading again from cursor returns nothing
        let (msgs2, cursor2) = adapter
            .extract_new_user_messages(&transcript, cursor)
            .unwrap();
        assert!(msgs2.is_empty());
        assert_eq!(cursor2, 5);

        // Append one more user message and verify incremental read
        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap();
        writeln!(f, r#"{{"type":"USER_INPUT","content":"Check error log"}}"#).unwrap();
        drop(f);

        let (msgs3, cursor3) = adapter
            .extract_new_user_messages(&transcript, cursor2)
            .unwrap();
        assert_eq!(msgs3, vec!["Check error log"]);
        assert_eq!(cursor3, 6);
    }

    #[test]
    fn test_install_hooks_in_merges_and_preserves_existing_keys() {
        let dir = tempfile::tempdir().unwrap();
        let user_home = dir.path();
        let backups_dir = dir.path().join("backups");
        let hooks_path = AntigravityAdapter::hooks_json_path(user_home);
        fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();
        fs::write(
            &hooks_path,
            r#"{"herdr":{"PreInvocation":[{"type":"command","command":"echo hi","timeout":5}]}}"#,
        )
        .unwrap();

        let adapter = AntigravityAdapter;
        adapter
            .install_hooks_in(user_home, &backups_dir, "experienced-llms")
            .unwrap();

        let status = adapter.verify_integration_in(user_home);
        assert!(status.installed && status.healthy, "{}", status.details);

        let content: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&hooks_path).unwrap()).unwrap();
        assert!(
            content.get("herdr").is_some(),
            "existing key must be preserved"
        );
        assert!(content.get(HOOK_OWNER_KEY).is_some());

        // Backup created once
        assert_eq!(fs::read_dir(&backups_dir).unwrap().count(), 1);

        // Second install is idempotent (no additional backup)
        adapter
            .install_hooks_in(user_home, &backups_dir, "experienced-llms")
            .unwrap();
        assert_eq!(fs::read_dir(&backups_dir).unwrap().count(), 1);
    }

    #[test]
    fn test_parse_hook_payload() {
        let adapter = AntigravityAdapter;
        let payload = r#"{"conversationId":"conv-123","transcriptPath":"/tmp/t.jsonl","hookEventName":"Stop"}"#;
        let event = adapter.parse_hook_payload(payload).unwrap();
        assert_eq!(event.conversation_id.as_deref(), Some("conv-123"));
        assert_eq!(event.transcript_path.as_deref(), Some("/tmp/t.jsonl"));
        assert_eq!(event.event_name.as_deref(), Some("Stop"));
    }
}
