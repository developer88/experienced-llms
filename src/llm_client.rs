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

/// Splits a command line string into argv tokens respecting single/double quotes
/// without invoking a shell (`sh -c` or `cmd /C`).
pub fn parse_command_args(cmd: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut token_started = false;
    let mut chars = cmd.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                token_started = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                token_started = true;
            }
            '\\' if !in_single && !cfg!(windows) => {
                token_started = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                } else {
                    return Err("Trailing backslash in external LLM command.".to_string());
                }
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if token_started {
                    args.push(std::mem::take(&mut current));
                    token_started = false;
                }
            }
            _ => {
                current.push(c);
                token_started = true;
            }
        }
    }

    if in_single || in_double {
        return Err("Unclosed quote in external LLM command.".to_string());
    }
    if token_started {
        args.push(current);
    }
    if args.is_empty() {
        return Err("External LLM command string cannot be empty.".to_string());
    }
    Ok(args)
}

/// Returns true if a resolved executable path requires `cmd.exe /C` on Windows.
pub fn is_windows_batch_shim(path: &str) -> bool {
    let lower = path.trim().to_ascii_lowercase();
    lower.ends_with(".cmd") || lower.ends_with(".bat")
}

#[cfg(windows)]
fn resolve_windows_command_path(cmd: &str) -> Option<String> {
    let output = Command::new("where.exe").arg(cmd).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|s| s.to_string())
}

fn spawn_external_command(argv: &[String]) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        if is_windows_batch_shim(&argv[0]) {
            return Command::new("cmd.exe")
                .args(["/D", "/S", "/C"])
                .args(argv)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
        }
    }

    let first_attempt = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    #[cfg(windows)]
    {
        if let Err(ref e) = first_attempt {
            if e.kind() == std::io::ErrorKind::NotFound {
                if let Some(resolved) = resolve_windows_command_path(&argv[0]) {
                    if is_windows_batch_shim(&resolved) {
                        return Command::new("cmd.exe")
                            .args(["/D", "/S", "/C", &resolved])
                            .args(&argv[1..])
                            .stdin(Stdio::piped())
                            .stdout(Stdio::piped())
                            .stderr(Stdio::piped())
                            .spawn();
                    }
                    return Command::new(&resolved)
                        .args(&argv[1..])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .spawn();
                }
            }
        }
    }

    first_attempt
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

        let argv = parse_command_args(&self.command_str)
            .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;

        let mut child = spawn_external_command(&argv).map_err(|e| {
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

#[cfg(test)]
mod tests {
    use super::{is_windows_batch_shim, parse_command_args};

    #[test]
    fn test_is_windows_batch_shim_detection() {
        assert!(is_windows_batch_shim("claude.cmd"));
        assert!(is_windows_batch_shim(r"C:\npm\codex.CMD"));
        assert!(is_windows_batch_shim("wrapper.bat"));
        assert!(!is_windows_batch_shim("agy.exe"));
        assert!(!is_windows_batch_shim("ollama"));
    }

    #[test]
    fn test_parse_command_args_quotes_and_spaces() {
        let args = parse_command_args("agy -p --disable-slash-commands --model gemini-helium-low")
            .unwrap();
        assert_eq!(
            args,
            vec![
                "agy",
                "-p",
                "--disable-slash-commands",
                "--model",
                "gemini-helium-low"
            ]
        );

        let quoted = parse_command_args(r#""/path with spaces/my llm" --flag 'val 1'"#).unwrap();
        assert_eq!(quoted, vec!["/path with spaces/my llm", "--flag", "val 1"]);

        assert!(parse_command_args("   ").is_err());
        assert!(parse_command_args(r#"agy --model "unclosed"#).is_err());
    }
}
