mod app;
mod cron;
mod execution;
mod jobs;
mod ui;

use anyhow::{Context, Result};
use app::App;
use chrono::Utc;
use clap::{Parser, Subcommand};
use crossterm::{
    event::{self, Event},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use execution::{
    logger::{append_entry, truncate_output, LogEntry},
    notify,
};
use jobs::store::JobStore;
use ratatui::{backend::CrosstermBackend, Terminal};
use std::{
    io::{self},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "crony", about = "macOS cron job manager TUI")]
struct Args {
    /// Show raw cron expressions alongside human descriptions
    #[arg(long)]
    advanced: bool,

    #[command(subcommand)]
    cmd: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Execute a job (internal — used by crontab entries)
    #[command(hide = true)]
    Exec {
        #[arg(long)]
        job: Uuid,
        #[arg(long)]
        shell_command: String,
    },
}

fn main() -> Result<()> {
    let args = Args::parse();

    match args.cmd {
        Some(Commands::Exec { job, shell_command }) => {
            run_exec(job, shell_command)?;
        }
        None => {
            run_tui(args.advanced)?;
        }
    }
    Ok(())
}

// ── exec subcommand ──────────────────────────────────────────────────────────

fn run_exec(job_id: Uuid, shell_command: String) -> Result<()> {
    let start = Utc::now();
    let start_instant = Instant::now();

    let store = JobStore::load();
    let (job_name, timeout_secs) = match &store {
        Ok(s) => match s.get(&job_id) {
            Some(j) => {
                if j.paused {
                    eprintln!("crony exec: job {} is paused — skipping", job_id);
                    return Ok(());
                }
                (j.name.clone(), j.timeout_secs)
            }
            None => {
                eprintln!(
                    "crony exec: job {} not found in jobs.toml — proceeding without name or timeout",
                    job_id
                );
                (job_id.to_string(), None)
            }
        },
        Err(e) => {
            eprintln!("crony exec: failed to load jobs: {}", e);
            (job_id.to_string(), None)
        }
    };

    let (exit_code, stdout_str, stderr_str, timed_out) =
        run_shell_command(&shell_command, timeout_secs)?;

    let duration_ms = start_instant.elapsed().as_millis() as u64;

    let stdout = truncate_output(stdout_str);
    let stderr = truncate_output(stderr_str);

    let entry = LogEntry {
        ts: start,
        exit: exit_code,
        duration_ms,
        stdout,
        stderr,
        timed_out,
    };

    if let Err(e) = append_entry(&job_id, &entry) {
        eprintln!("crony exec: failed to write log: {}", e);
    }

    let success = exit_code == 0 && !timed_out;
    if let Err(e) = notify::send_notification(&job_name, success, exit_code) {
        eprintln!("crony exec: notification error: {}", e);
    }

    Ok(())
}

fn run_shell_command(
    shell_command: &str,
    timeout_secs: Option<u64>,
) -> Result<(i32, String, String, bool)> {
    match timeout_secs {
        None => {
            let out = Command::new("/bin/sh")
                .arg("-lc")
                .arg(shell_command)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(Stdio::null())
                .output()
                .context("spawn /bin/sh")?;

            let exit_code = out.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            Ok((exit_code, stdout, stderr, false))
        }
        Some(limit_secs) => {
            let mut child = Command::new("/bin/sh")
                .arg("-lc")
                .arg(shell_command)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(Stdio::null())
                .spawn()
                .context("spawn /bin/sh")?;

            let start = Instant::now();
            loop {
                match child.try_wait().context("try_wait")? {
                    Some(_) => {
                        let out = child.wait_with_output().context("wait_with_output")?;
                        let exit_code = out.status.code().unwrap_or(-1);
                        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                        return Ok((exit_code, stdout, stderr, false));
                    }
                    None => {
                        if start.elapsed().as_secs() >= limit_secs {
                            let _ = child.kill();
                            let out = child
                                .wait_with_output()
                                .context("wait_with_output after kill")?;
                            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                            return Ok((-1, stdout, stderr, true));
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
    }
}

// ── TUI mode ─────────────────────────────────────────────────────────────────

struct CleanupGuard;

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

fn run_tui(show_advanced: bool) -> Result<()> {
    enable_raw_mode().context("enable raw mode")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).context("enter alternate screen")?;
    let _cleanup = CleanupGuard;

    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend).context("create terminal")?;

    let mut app = App::load(show_advanced).context("load app")?;

    loop {
        terminal.draw(|f| ui::render(f, &app))?;
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                app.handle_key(key)?;
            }
        }
        if app.should_quit {
            break;
        }
    }

    Ok(())
}
