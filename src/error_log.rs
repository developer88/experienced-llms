use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config;
use crate::time_util;

/// Maximum size of `error.log` before rotation (256 KiB).
pub const MAX_ERROR_LOG_BYTES: u64 = 256 * 1024;

/// Returns `<home>/error.log`.
pub fn error_log_path(home: &Path) -> PathBuf {
    home.join("error.log")
}

/// Appends a timestamped single-line error entry to `<home>/error.log`,
/// rotating to `error.log.1` if the file reaches `MAX_ERROR_LOG_BYTES`.
pub fn append_error(home: &Path, context: &str, message: &str) {
    let _ = append_error_with_cap(home, context, message, MAX_ERROR_LOG_BYTES);
}

/// Convenience helper targeting the configured experienced-llms home directory.
pub fn log_error(context: &str, message: &str) {
    append_error(&config::get_experienced_home(), context, message);
}

/// Appends a timestamped entry with an explicit size cap (useful for tests).
pub fn append_error_with_cap(
    home: &Path,
    context: &str,
    message: &str,
    max_bytes: u64,
) -> std::io::Result<()> {
    fs::create_dir_all(home)?;
    let path = error_log_path(home);

    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() >= max_bytes {
            let rotated = home.join("error.log.1");
            let _ = fs::remove_file(&rotated);
            let _ = fs::rename(&path, &rotated);
        }
    }

    let ts = time_util::now_rfc3339_utc();
    let sanitized_ctx = context.replace(['\r', '\n'], " ").trim().to_string();
    let sanitized_msg = message
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    let line = format!("[{}] [{}] {}\n", ts, sanitized_ctx, sanitized_msg);

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

/// Reads the most recent `max_lines` non-empty lines from `<home>/error.log`.
pub fn read_recent_errors(home: &Path, max_lines: usize) -> Vec<String> {
    let path = error_log_path(home);
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let lines: Vec<String> = content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if lines.len() <= max_lines {
        lines
    } else {
        lines[lines.len() - max_lines..].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_append_and_read_recent_errors() {
        let dir = tempfile::tempdir().unwrap();
        append_error_with_cap(dir.path(), "hook:stop", "line1\nline2", 4096).unwrap();
        append_error_with_cap(dir.path(), "consolidate", "boom", 4096).unwrap();

        let recent = read_recent_errors(dir.path(), 5);
        assert_eq!(recent.len(), 2);
        assert!(recent[0].contains("[hook:stop] line1 | line2"));
        assert!(recent[1].contains("[consolidate] boom"));

        let last_one = read_recent_errors(dir.path(), 1);
        assert_eq!(last_one.len(), 1);
        assert!(last_one[0].contains("[consolidate] boom"));
    }

    #[test]
    fn test_error_log_rotates_at_cap() {
        let dir = tempfile::tempdir().unwrap();
        append_error_with_cap(dir.path(), "test", &"a".repeat(80), 64).unwrap();
        append_error_with_cap(dir.path(), "test", "after-rotate", 64).unwrap();

        let rotated = dir.path().join("error.log.1");
        assert!(rotated.exists(), "expected rotated error.log.1");
        let rotated_content = fs::read_to_string(&rotated).unwrap();
        assert!(rotated_content.contains(&"a".repeat(80)));

        let current = read_recent_errors(dir.path(), 10);
        assert_eq!(current.len(), 1);
        assert!(current[0].contains("after-rotate"));
    }
}
