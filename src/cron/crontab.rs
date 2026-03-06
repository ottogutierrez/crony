use anyhow::{bail, Context, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use uuid::Uuid;

const CRONY_BEGIN: &str = "# --- crony:begin ---";
const CRONY_END: &str = "# --- crony:end ---";

#[derive(Debug, Clone)]
pub struct CronEntry {
    pub job_id: Uuid,
    pub binary_path: String,
    pub expression: String,
    pub command: String,
}

// ── Lock ─────────────────────────────────────────────────────────────────────

fn lock_path() -> PathBuf {
    crony_config_dir().join(".crontab.lock")
}

fn crony_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("~/.config"))
        .join("crony")
}

/// Fingerprint a process by its start time (via /proc or sysctl).
/// Returns None if the PID is not alive or fingerprint unavailable.
fn process_start_fingerprint(pid: u32) -> Option<String> {
    // macOS: use ps to get lstart for the PID
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn pid_is_alive(pid: u32) -> bool {
    // kill -0 checks existence without sending a signal
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct LockMeta {
    pid: u32,
    fingerprint: Option<String>,
    created: String,
}

pub struct LockGuard {
    path: PathBuf,
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn lock_crontab() -> Result<LockGuard> {
    let path = lock_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let my_pid = std::process::id();
    let my_fp = process_start_fingerprint(my_pid);
    let meta = LockMeta {
        pid: my_pid,
        fingerprint: my_fp,
        created: chrono::Utc::now().to_rfc3339(),
    };
    let meta_json = serde_json::to_string(&meta)?;

    // Try atomic create
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut f) => {
            f.write_all(meta_json.as_bytes())?;
            return Ok(LockGuard { path });
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }

    // Lock file exists — read and evaluate
    let existing: Option<LockMeta> = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());

    let should_replace = match existing {
        None => true, // corrupt/unreadable
        Some(ref m) => {
            if !pid_is_alive(m.pid) {
                true // dead PID
            } else {
                // PID alive — check fingerprint match
                let existing_fp = &m.fingerprint;
                let current_fp = process_start_fingerprint(m.pid);
                existing_fp.as_ref() != current_fp.as_ref() // PID reuse
            }
        }
    };

    if should_replace {
        // Atomically replace the lock
        let tmp = path.with_extension("lock.tmp");
        fs::write(&tmp, &meta_json)?;
        fs::rename(&tmp, &path)?;
        Ok(LockGuard { path })
    } else {
        bail!("crontab locked by another crony instance — try again shortly")
    }
}

// ── Shell quoting ─────────────────────────────────────────────────────────────

/// Reject control chars, then single-quote the path for safe shell use.
pub fn shell_quote_path(path: &str) -> Result<String> {
    reject_control_chars(path)?;
    Ok(format!("'{}'", path.replace('\'', "'\\''")))
}

/// Escape % as \%, reject control chars, then single-quote for cron.
pub fn shell_quote_command(cmd: &str) -> Result<String> {
    reject_control_chars(cmd)?;
    let escaped = cmd.replace('%', "\\%");
    Ok(format!("'{}'", escaped.replace('\'', "'\\''")))
}

fn reject_control_chars(s: &str) -> Result<()> {
    for b in s.bytes() {
        if b < 0x20 {
            bail!("command/path contains illegal control character (byte 0x{:02x})", b);
        }
    }
    Ok(())
}

// ── Crontab I/O ───────────────────────────────────────────────────────────────

/// Parse crontab from a string (pub(crate) for tests).
pub fn parse_crontab_str(s: &str) -> Result<(Vec<String>, Vec<CronEntry>)> {
    let lines: Vec<&str> = s.lines().collect();
    let mut user_lines: Vec<String> = vec![];
    let mut entries: Vec<CronEntry> = vec![];

    // Count begin markers to detect corruption
    let begin_count = lines.iter().filter(|l| l.trim() == CRONY_BEGIN).count();
    if begin_count > 1 {
        bail!("corrupt crontab: multiple crony sections found — resolve manually");
    }

    let mut in_crony = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        if line == CRONY_BEGIN {
            in_crony = true;
            i += 1;
            continue;
        }
        if line == CRONY_END {
            in_crony = false;
            i += 1;
            continue;
        }

        if !in_crony {
            user_lines.push(line.to_string());
            i += 1;
            continue;
        }

        // Inside crony section — expect 3-line groups
        // line i: # crony-id: {uuid}
        // line i+1: # crony-bin: {path}
        // line i+2: {expression} {quoted_path} exec ...
        if i + 2 >= lines.len() {
            bail!("malformed crony section: incomplete entry at line {}", i + 1);
        }
        let id_line = lines[i].trim();
        let bin_line = lines[i + 1].trim();
        let cron_line = lines[i + 2].trim_end();

        let job_id: Uuid = id_line
            .strip_prefix("# crony-id: ")
            .with_context(|| format!("expected '# crony-id:' at line {}", i + 1))?
            .trim()
            .parse()
            .context("invalid UUID in crony-id")?;

        let binary_path = bin_line
            .strip_prefix("# crony-bin: ")
            .with_context(|| format!("expected '# crony-bin:' at line {}", i + 2))?
            .trim()
            .to_string();

        // Parse cron line: "{expression} {quoted_path} exec --job {uuid} --shell-command {cmd}"
        // We need expression (first 5 fields) and the shell-command value
        let parts: Vec<&str> = cron_line.splitn(8, ' ').collect();
        if parts.len() < 7 {
            bail!("malformed cron entry at line {}", i + 3);
        }
        let expression = parts[..5].join(" ");
        // Extract --shell-command value (everything after --shell-command )
        let shell_cmd = extract_shell_command(cron_line)
            .with_context(|| format!("missing --shell-command at line {}", i + 3))?;

        entries.push(CronEntry {
            job_id,
            binary_path,
            expression,
            command: shell_cmd,
        });

        i += 3;
    }

    Ok((user_lines, entries))
}

fn extract_shell_command(line: &str) -> Option<String> {
    let marker = "--shell-command ";
    let pos = line.find(marker)?;
    let raw = &line[pos + marker.len()..];
    // The value is single-quoted; unquote it
    Some(unquote_single(raw))
}

fn unquote_single(s: &str) -> String {
    let s = s.trim();
    let inner = if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        // Handle '\'' sequences for embedded single quotes
        s[1..s.len() - 1].replace("'\\''", "'")
    } else {
        s.to_string()
    };
    // Unescape \% back to % (cron escaping)
    inner.replace("\\%", "%")
}

fn run_crontab_l() -> Result<String> {
    let out = Command::new("crontab").arg("-l").output().context("run crontab -l")?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).to_string());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    // Known "no crontab" signatures
    if stderr.contains("no crontab for") || out.stdout.is_empty() && out.stderr.is_empty() {
        return Ok(String::new());
    }
    bail!("crontab -l failed: {}", String::from_utf8_lossy(&out.stderr))
}

pub fn read_crontab_unlocked() -> Result<(Vec<String>, Vec<CronEntry>)> {
    let content = run_crontab_l()?;
    parse_crontab_str(&content)
}

fn build_crontab_str(user_lines: &[String], entries: &[CronEntry]) -> Result<String> {
    let mut out = String::new();

    for line in user_lines {
        out.push_str(line);
        out.push('\n');
    }

    if !entries.is_empty() {
        out.push_str(CRONY_BEGIN);
        out.push('\n');
        for entry in entries {
            let qpath = shell_quote_path(&entry.binary_path)?;
            let qcmd = shell_quote_command(&entry.command)?;
            out.push_str(&format!("# crony-id: {}\n", entry.job_id));
            out.push_str(&format!("# crony-bin: {}\n", entry.binary_path));
            out.push_str(&format!(
                "{} {} exec --job {} --shell-command {}\n",
                entry.expression, qpath, entry.job_id, qcmd
            ));
        }
        out.push_str(CRONY_END);
        out.push('\n');
    }

    Ok(out)
}

pub fn write_crontab_unlocked(user_lines: &[String], entries: &[CronEntry]) -> Result<()> {
    let content = build_crontab_str(user_lines, entries)?;
    let config_dir = crony_config_dir();
    fs::create_dir_all(&config_dir)?;
    let tmp = config_dir.join("crontab.tmp");
    fs::write(&tmp, &content).context("write crontab.tmp")?;
    let status = Command::new("crontab")
        .arg(&tmp)
        .status()
        .context("run crontab <tmp>")?;
    let _ = fs::remove_file(&tmp);
    if !status.success() {
        bail!("crontab install failed");
    }
    Ok(())
}

// ── Public helpers ─────────────────────────────────────────────────────────────

pub fn add_entry(entry: CronEntry) -> Result<()> {
    let _lock = lock_crontab()?;
    let (user_lines, mut entries) = read_crontab_unlocked()?;
    entries.push(entry);
    write_crontab_unlocked(&user_lines, &entries)
}

pub fn update_entry(entry: CronEntry) -> Result<()> {
    let _lock = lock_crontab()?;
    let (user_lines, mut entries) = read_crontab_unlocked()?;
    let pos = entries
        .iter()
        .position(|e| e.job_id == entry.job_id)
        .with_context(|| format!("entry {} not found in crontab", entry.job_id))?;
    entries[pos] = entry;
    write_crontab_unlocked(&user_lines, &entries)
}

pub fn remove_entry(job_id: &Uuid) -> Result<()> {
    let _lock = lock_crontab()?;
    let (user_lines, mut entries) = read_crontab_unlocked()?;
    entries.retain(|e| &e.job_id != job_id);
    write_crontab_unlocked(&user_lines, &entries)
}

pub fn rewrite_binary_paths(new_path: &str) -> Result<()> {
    let _lock = lock_crontab()?;
    let (user_lines, mut entries) = read_crontab_unlocked()?;
    for entry in &mut entries {
        entry.binary_path = new_path.to_string();
    }
    write_crontab_unlocked(&user_lines, &entries)
}

pub fn read_entries() -> Result<Vec<CronEntry>> {
    let _lock = lock_crontab()?;
    let (_, entries) = read_crontab_unlocked()?;
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# user line 1\n# user line 2\n# --- crony:begin ---\n# crony-id: 550e8400-e29b-41d4-a716-446655440000\n# crony-bin: /usr/local/bin/crony\n0 9 * * 1 '/usr/local/bin/crony' exec --job 550e8400-e29b-41d4-a716-446655440000 --shell-command 'echo hello'\n# --- crony:end ---\n";

    #[test]
    fn parse_user_only() {
        let (user, entries) = parse_crontab_str("# foo\n0 0 * * * /bin/bar\n").unwrap();
        assert_eq!(user.len(), 2);
        assert!(entries.is_empty());
    }

    #[test]
    fn parse_empty() {
        let (user, entries) = parse_crontab_str("").unwrap();
        assert!(user.is_empty());
        assert!(entries.is_empty());
    }

    #[test]
    fn parse_with_crony_block() {
        let (user, entries) = parse_crontab_str(SAMPLE).unwrap();
        assert_eq!(user.len(), 2);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].command, "echo hello");
        assert_eq!(entries[0].binary_path, "/usr/local/bin/crony");
    }

    #[test]
    fn parse_duplicate_markers_err() {
        let s = "# --- crony:begin ---\n# --- crony:end ---\n# --- crony:begin ---\n# --- crony:end ---\n";
        let err = parse_crontab_str(s).unwrap_err();
        assert!(err.to_string().contains("multiple crony sections"));
    }

    #[test]
    fn rewrite_paths_correctness() {
        let (user, mut entries) = parse_crontab_str(SAMPLE).unwrap();
        for e in &mut entries {
            e.binary_path = "/new/path/crony".to_string();
        }
        let rebuilt = build_crontab_str(&user, &entries).unwrap();
        assert!(rebuilt.contains("# crony-bin: /new/path/crony"));
        assert!(rebuilt.contains("'/new/path/crony' exec"));
        assert!(!rebuilt.contains("/usr/local/bin/crony"));
    }

    #[test]
    fn percent_escaping() {
        let cmd = "echo hello%world";
        let quoted = shell_quote_command(cmd).unwrap();
        assert!(quoted.contains("\\%"));
    }

    #[test]
    fn control_char_rejection() {
        assert!(shell_quote_command("echo\nhello").is_err());
        assert!(shell_quote_command("echo\x00hi").is_err());
        assert!(shell_quote_path("/tmp/\x01bad").is_err());
    }
}
