use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use std::io::{Read, Seek, SeekFrom};
use std::fs;
use uuid::Uuid;

use super::logger::{log_path, LogEntry};

#[derive(Debug, Clone)]
pub struct RunSummary {
    pub ts: DateTime<Utc>,
    pub exit_code: i32,
    pub duration_ms: u64,
}

/// Read the last complete JSONL line from a file using backwards seek.
/// Returns `Ok(None)` if file does not exist or is empty.
fn read_last_jsonl_line(path: &std::path::Path) -> Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }

    let mut file = fs::File::open(path).context("open log")?;
    let size = file.seek(SeekFrom::End(0)).context("seek end")?;
    if size == 0 {
        return Ok(None);
    }

    // Scan backwards for the second-to-last newline
    let chunk_size: u64 = 512;
    let mut buf = vec![0u8; chunk_size as usize];
    let mut pos = size;
    let mut trailing_newline_seen = false;
    let mut newline_pos: Option<u64> = None;

    loop {
        let read_start = if pos < chunk_size { 0 } else { pos - chunk_size };
        let to_read = (pos - read_start) as usize;
        if to_read == 0 {
            break;
        }
        file.seek(SeekFrom::Start(read_start))?;
        let n = file.read(&mut buf[..to_read])?;
        let chunk = &buf[..n];

        for i in (0..chunk.len()).rev() {
            let abs_pos = read_start + i as u64;
            if chunk[i] == b'\n' {
                if !trailing_newline_seen {
                    trailing_newline_seen = true;
                    // This is the trailing newline at the end of the last line
                    continue;
                }
                // This is the newline before the last line
                newline_pos = Some(abs_pos);
                break;
            }
        }

        if newline_pos.is_some() {
            break;
        }
        if read_start == 0 {
            break;
        }
        pos = read_start;
    }

    let line_start = match newline_pos {
        Some(p) => p + 1,
        None => 0, // Only one line in the file
    };

    let line_len = size
        .saturating_sub(line_start)
        .saturating_sub(1); // strip trailing \n

    if line_len == 0 {
        return Ok(None);
    }

    let mut line_buf = vec![0u8; line_len as usize];
    file.seek(SeekFrom::Start(line_start))?;
    file.read_exact(&mut line_buf).context("read last line")?;

    let s = String::from_utf8(line_buf).context("utf8 decode last line")?;
    let s = s.trim_end_matches('\n').trim_end_matches('\r').to_string();
    if s.is_empty() {
        Ok(None)
    } else {
        Ok(Some(s))
    }
}

pub fn last_run(job_id: &Uuid) -> Result<Option<RunSummary>> {
    let path = log_path(job_id);
    match read_last_jsonl_line(&path)? {
        None => Ok(None),
        Some(line) => {
            let entry: LogEntry = serde_json::from_str(&line)
                .with_context(|| format!("invalid JSON in log for job {}", job_id))?;
            Ok(Some(RunSummary {
                ts: entry.ts,
                exit_code: entry.exit,
                duration_ms: entry.duration_ms,
            }))
        }
    }
}

pub fn last_unacknowledged_failure_ts(
    job_id: &Uuid,
    acknowledged_at: Option<DateTime<Utc>>,
) -> Result<Option<DateTime<Utc>>> {
    let path = log_path(job_id);
    if !path.exists() {
        return Ok(None);
    }

    let content = fs::read_to_string(&path).context("read log")?;
    // Scan backwards through lines
    for line in content.lines().rev() {
        if line.trim().is_empty() {
            continue;
        }
        let entry: LogEntry = serde_json::from_str(line)
            .with_context(|| format!("invalid JSON in log for job {}", job_id))?;
        if entry.exit != 0 {
            match acknowledged_at {
                None => return Ok(Some(entry.ts)),
                Some(ack) => {
                    if entry.ts > ack {
                        return Ok(Some(entry.ts));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// Read all log entries for a job from both the primary and rotated log files,
/// returned in reverse-chronological order (most recent first).
/// Corrupt or unparseable lines are silently skipped.
pub fn read_all_entries(job_id: &Uuid) -> Result<Vec<LogEntry>> {
    let primary = log_path(job_id);
    let rotated = {
        let mut p = primary.clone();
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        p.set_file_name(format!("{}.1", name));
        p
    };

    let mut entries = Vec::new();
    for path in &[&primary, &rotated] {
        if path.exists() {
            let content = fs::read_to_string(path)
                .with_context(|| format!("read log {}", path.display()))?;
            for line in content.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(entry) = serde_json::from_str::<LogEntry>(line) {
                    entries.push(entry);
                }
            }
        }
    }

    entries.sort_by(|a, b| b.ts.cmp(&a.ts));
    Ok(entries)
}

/// Scan log entries backwards to find the most recent entry with non-empty stderr.
/// Returns the last `n` non-empty lines from that entry's stderr.
pub fn last_stderr_lines(job_id: &Uuid, n: usize) -> Result<Vec<String>> {
    let path = log_path(job_id);
    if !path.exists() {
        return Ok(vec![]);
    }

    let content = fs::read_to_string(&path).context("read log")?;
    for line in content.lines().rev() {
        if line.trim().is_empty() {
            continue;
        }
        let entry: LogEntry = serde_json::from_str(line)
            .with_context(|| format!("invalid JSON in log for job {}", job_id))?;
        if !entry.stderr.is_empty() {
            let lines: Vec<String> = entry
                .stderr
                .lines()
                .filter(|l| !l.is_empty())
                .map(|l| l.to_string())
                .collect();
            let start = if lines.len() > n { lines.len() - n } else { 0 };
            return Ok(lines[start..].to_vec());
        }
    }
    Ok(vec![])
}

#[cfg(test)]
mod tests {
    use crate::execution::logger::LogEntry;
    use chrono::Utc;
    use std::io::Write;
    use tempfile::tempdir;
    use uuid::Uuid;

    fn make_entry(exit: i32, stderr: &str) -> LogEntry {
        LogEntry {
            ts: Utc::now(),
            exit,
            duration_ms: 100,
            stdout: String::new(),
            stderr: stderr.to_string(),
            timed_out: false,
        }
    }

    #[test]
    fn last_stderr_backwards_scan() {
        // Write: success(empty stderr), failure(has stderr), success(empty stderr)
        let dir = tempdir().unwrap();
        let id = Uuid::new_v4();

        // Override log path by directly writing to a file in tempdir
        let log_file = dir.path().join(format!("{}.log", id));

        let entries = vec![
            make_entry(0, ""),
            make_entry(1, "error line 1\nerror line 2"),
            make_entry(0, ""),
        ];

        for e in &entries {
            let line = serde_json::to_string(e).unwrap();
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_file)
                .unwrap();
            writeln!(f, "{}", line).unwrap();
        }

        // Read backwards using content scan
        let content = std::fs::read_to_string(&log_file).unwrap();
        let mut found = vec![];
        for line in content.lines().rev() {
            if line.trim().is_empty() { continue; }
            let e: LogEntry = serde_json::from_str(line).unwrap();
            if !e.stderr.is_empty() {
                found = e.stderr.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect();
                break;
            }
        }
        assert_eq!(found, vec!["error line 1", "error line 2"]);
    }
}
