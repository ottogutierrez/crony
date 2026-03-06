use crony::cron::crontab::{parse_crontab_str, CronEntry};
use uuid::Uuid;

fn make_entry(cmd: &str) -> CronEntry {
    CronEntry {
        job_id: Uuid::new_v4(),
        binary_path: "/usr/local/bin/crony".to_string(),
        expression: "0 9 * * 1".to_string(),
        command: cmd.to_string(),
    }
}

fn build_sample_crontab(entries: &[CronEntry]) -> String {
    let mut s = String::new();
    s.push_str("# --- crony:begin ---\n");
    for e in entries {
        let qpath = format!("'{}'", e.binary_path);
        let qcmd = format!("'{}'", e.command.replace('%', "\\%"));
        s.push_str(&format!("# crony-id: {}\n", e.job_id));
        s.push_str(&format!("# crony-bin: {}\n", e.binary_path));
        s.push_str(&format!(
            "{} {} exec --job {} --shell-command {}\n",
            e.expression, qpath, e.job_id, qcmd
        ));
    }
    s.push_str("# --- crony:end ---\n");
    s
}

#[test]
fn parse_user_only_crontab() {
    let input = "# user comment\n0 0 * * * /bin/backup.sh\n";
    let (user, entries) = parse_crontab_str(input).unwrap();
    assert_eq!(user.len(), 2);
    assert!(entries.is_empty());
}

#[test]
fn parse_empty_crontab() {
    let (user, entries) = parse_crontab_str("").unwrap();
    assert!(user.is_empty());
    assert!(entries.is_empty());
}

#[test]
fn parse_crony_block_with_user_lines() {
    let entry = make_entry("echo hello");
    let id = entry.job_id;
    let crontab = format!("# user line\n{}", build_sample_crontab(&[entry]));

    let (user, entries) = parse_crontab_str(&crontab).unwrap();
    assert_eq!(user.len(), 1);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].job_id, id);
    assert_eq!(entries[0].command, "echo hello");
    assert_eq!(entries[0].binary_path, "/usr/local/bin/crony");
}

#[test]
fn parse_duplicate_markers_returns_err() {
    let s = "# --- crony:begin ---\n# --- crony:end ---\n# --- crony:begin ---\n# --- crony:end ---\n";
    let err = parse_crontab_str(s).unwrap_err();
    assert!(
        err.to_string().contains("multiple crony sections"),
        "got: {}",
        err
    );
}

#[test]
fn rewrite_binary_paths_correctness() {
    let entry = make_entry("echo hi");
    let id = entry.job_id;
    let crontab_str = build_sample_crontab(&[entry]);

    let (user, mut entries) = parse_crontab_str(&crontab_str).unwrap();
    assert_eq!(entries[0].job_id, id);

    // Rewrite path
    let new_path = "/new/path/crony";
    for e in &mut entries {
        e.binary_path = new_path.to_string();
    }

    // Re-serialize and verify
    let mut rebuilt = String::new();
    rebuilt.push_str("# --- crony:begin ---\n");
    for e in &entries {
        let qpath = format!("'{}'", e.binary_path);
        let qcmd = format!("'{}'", e.command);
        rebuilt.push_str(&format!("# crony-id: {}\n", e.job_id));
        rebuilt.push_str(&format!("# crony-bin: {}\n", e.binary_path));
        rebuilt.push_str(&format!(
            "{} {} exec --job {} --shell-command {}\n",
            e.expression, qpath, e.job_id, qcmd
        ));
    }
    rebuilt.push_str("# --- crony:end ---\n");

    assert!(rebuilt.contains("# crony-bin: /new/path/crony"));
    assert!(rebuilt.contains("'/new/path/crony' exec"));
    assert!(!rebuilt.contains("/usr/local/bin/crony"));

    // Re-parse and verify fields
    let (_, entries2) = parse_crontab_str(&rebuilt).unwrap();
    assert_eq!(entries2[0].binary_path, new_path);
    assert_eq!(entries2[0].command, "echo hi");
}

#[test]
fn percent_escaping_in_command() {
    let entry = make_entry("echo hello%world");
    let crontab_str = build_sample_crontab(&[entry]);
    // The crontab should contain \% for literal %
    assert!(crontab_str.contains("\\%"), "got: {}", crontab_str);
    // Round-trip: parse back
    let (_, entries) = parse_crontab_str(&crontab_str).unwrap();
    assert_eq!(entries[0].command, "echo hello%world");
}

#[test]
fn shell_command_quoting_preserved() {
    let cmd = "echo 'hello world'";
    let entry = make_entry(cmd);
    let crontab_str = build_sample_crontab(&[entry]);
    let (_, entries) = parse_crontab_str(&crontab_str).unwrap();
    assert_eq!(entries[0].command, cmd);
}
