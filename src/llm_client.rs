use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config;

pub const DEFAULT_EXTERNAL_LLM_TIMEOUT_SECS: u64 = 120;

pub trait LLMClient: Send + Sync {
    fn generate(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        json_mode: bool,
    ) -> Result<String, Box<dyn std::error::Error>>;
}

pub struct ExternalCommandLLMClient {
    pub command_str: String,
    pub timeout_secs: u64,
}

impl ExternalCommandLLMClient {
    pub fn new(command_str: impl Into<String>) -> Result<Self, Box<dyn std::error::Error>> {
        let cmd = command_str.into().trim().to_string();
        if cmd.is_empty() {
            return Err("External LLM command string cannot be empty.".into());
        }
        let timeout_secs = std::env::var("EXPERIENCED_LLMS_LLM_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_EXTERNAL_LLM_TIMEOUT_SECS);
        Ok(Self {
            command_str: cmd,
            timeout_secs,
        })
    }
}

impl LLMClient for ExternalCommandLLMClient {
    fn generate(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        json_mode: bool,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut prompt_parts = Vec::new();
        if !system_prompt.trim().is_empty() {
            prompt_parts.push(format!("System Instructions:\n{}", system_prompt));
        }
        if !user_prompt.trim().is_empty() {
            prompt_parts.push(format!("Task:\n{}", user_prompt));
        }
        if json_mode {
            prompt_parts.push(
                "CRITICAL OUTPUT FORMAT REQUIREMENT:\nYou MUST respond with ONLY a valid, parseable JSON object matching the requested schema. \
                 Do NOT include markdown backticks (like ```json), commentary, or extra prose."
                    .to_string(),
            );
        }
        let full_input = prompt_parts.join("\n\n");

        #[cfg(windows)]
        let mut child = Command::new("cmd")
            .args(["/C", &self.command_str])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "Failed to execute external LLM command '{}': {}",
                    self.command_str, e
                )
            })?;

        #[cfg(not(windows))]
        let mut child = Command::new("sh")
            .args(["-c", &self.command_str])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "Failed to execute external LLM command '{}': {}",
                    self.command_str, e
                )
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            if let Err(e) = stdin.write_all(full_input.as_bytes()) {
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    return Err(e.into());
                }
            }
        }

        let stdout_handle = child.stdout.take().map(|mut out| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = out.read_to_end(&mut buf);
                buf
            })
        });
        let stderr_handle = child.stderr.take().map(|mut err| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = err.read_to_end(&mut buf);
                buf
            })
        });

        let timeout = Duration::from_secs(self.timeout_secs);
        let start = Instant::now();
        let status = loop {
            match child.try_wait()? {
                Some(s) => break s,
                None => {
                    if start.elapsed() >= timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(format!(
                            "External LLM command '{}' timed out after {}s.",
                            self.command_str, self.timeout_secs
                        )
                        .into());
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };

        let stdout_bytes = stdout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr_bytes = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if !status.success() {
            let stderr_str = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
            let err_msg = if stderr_str.is_empty() {
                format!("Process exited with code {:?}", status.code())
            } else {
                stderr_str
            };
            return Err(format!(
                "External LLM command failed (code {:?}): {}",
                status.code(),
                err_msg
            )
            .into());
        }

        let stdout_str = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
        if stdout_str.is_empty() {
            return Err(format!(
                "External LLM command '{}' returned empty output.",
                self.command_str
            )
            .into());
        }

        Ok(stdout_str)
    }
}

#[derive(Clone, Default)]
pub struct MockLLMClient {
    pub response_text: String,
    pub calls: Arc<Mutex<Vec<(String, String, bool)>>>,
}

impl MockLLMClient {
    pub fn new(response_text: impl Into<String>) -> Self {
        Self {
            response_text: response_text.into(),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl LLMClient for MockLLMClient {
    fn generate(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        json_mode: bool,
    ) -> Result<String, Box<dyn std::error::Error>> {
        if let Ok(mut lock) = self.calls.lock() {
            lock.push((
                system_prompt.to_string(),
                user_prompt.to_string(),
                json_mode,
            ));
        }
        Ok(self.response_text.clone())
    }
}

pub fn get_llm_client(
    external_cmd: Option<&str>,
) -> Result<Box<dyn LLMClient>, Box<dyn std::error::Error>> {
    if let Some(cmd) = external_cmd {
        let trimmed = cmd.trim();
        if !trimmed.is_empty() {
            let actual_cmd = trimmed.strip_prefix("cmd:").unwrap_or(trimmed);
            return Ok(Box::new(ExternalCommandLLMClient::new(actual_cmd)?));
        }
    }

    let cfg = config::load_config();
    if let Some(ref configured_cmd) = cfg.external_llm_cmd {
        let trimmed = configured_cmd.trim();
        if !trimmed.is_empty() {
            let actual_cmd = trimmed.strip_prefix("cmd:").unwrap_or(trimmed);
            return Ok(Box::new(ExternalCommandLLMClient::new(actual_cmd)?));
        }
    }

    Err("No external LLM CLI command configured. Provide --llm '<command>' (e.g. --llm \"agy -p --disable-slash-commands --model gemini-helium-low\" or --llm \"ollama run mistral\") or configure it via 'experienced-llms config --llm \"<command>\"'.".into())
}
