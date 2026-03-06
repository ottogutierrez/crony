use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

pub const MAX_OUTPUT_BYTES: usize = 65_536; // 64KB
const MAX_LOG_BYTES: u64 = 10_485_760; // 10MB

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub ts: DateTime<Utc>,
    pub exit: i32,
    pub duration_ms: u64,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

/// Truncate `s` to at most MAX_OUTPUT_BYTES at a valid UTF-8 boundary, appending "\n[truncated]".
pub fn truncate_output(s: String) -> String {
    if s.len() <= MAX_OUTPUT_BYTES {
        return s;
    }
    // Find valid UTF-8 boundary at or before MAX_OUTPUT_BYTES
    let mut boundary = MAX_OUTPUT_BYTES;
    while !s.is_char_boundary(boundary) {
        boundary -= 1;
    }
    format!("{}\n[truncated]", &s[..boundary])
}

pub fn log_path(job_id: &Uuid) -> PathBuf {
    let dir = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("~/.local/share"))
        .join("crony")
        .join("logs");
    dir.join(format!("{}.log", job_id))
}

fn rotated_path(log: &PathBuf) -> PathBuf {
    let mut p = log.clone();
    let name = p.file_name().unwrap().to_string_lossy().to_string();
    p.set_file_name(format!("{}.1", name));
    p
}

pub fn append_entry(job_id: &Uuid, entry: &LogEntry) -> Result<()> {
    let path = log_path(job_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("create log dir")?;
    }

    let line = serde_json::to_string(entry).context("serialize log entry")?;
    let next_size = line.len() as u64 + 1; // +1 for newline

    // Check current log size and rotate if needed
    let current_size = if path.exists() {
        fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };

    if current_size + next_size >= MAX_LOG_BYTES {
        // Rotate: .log -> .log.1 (overwrite any existing .log.1)
        let rotated = rotated_path(&path);
        if path.exists() {
            fs::rename(&path, &rotated).context("rotate log file")?;
        }
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .context("open log file")?;

    writeln!(file, "{}", line).context("write log entry")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_under_limit() {
        let s = "hello".to_string();
        assert_eq!(truncate_output(s.clone()), s);
    }

    #[test]
    fn truncate_exact_limit() {
        let s = "a".repeat(MAX_OUTPUT_BYTES);
        let result = truncate_output(s.clone());
        assert_eq!(result, s);
    }

    #[test]
    fn truncate_over_limit() {
        let s = "a".repeat(MAX_OUTPUT_BYTES + 100);
        let result = truncate_output(s);
        assert!(result.ends_with("\n[truncated]"));
        assert!(result.len() <= MAX_OUTPUT_BYTES + 12);
    }

    #[test]
    fn truncate_utf8_boundary() {
        // Build a string that overflows at a multi-byte char boundary
        let mut s = "a".repeat(MAX_OUTPUT_BYTES - 1);
        s.push('é'); // 2-byte UTF-8 char starts at MAX_OUTPUT_BYTES - 1
        s.push('z');
        let result = truncate_output(s);
        assert!(result.is_char_boundary(0));
        assert!(result.ends_with("\n[truncated]"));
    }
}
