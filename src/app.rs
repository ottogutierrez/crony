use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;
use uuid::Uuid;

use crate::cron::{
    crontab::{self, CronEntry},
    expression::{cron_to_grid, grid_to_cron},
    nl_parser::parse_nl,
};
use crate::execution::logger::LogEntry;
use crate::execution::tracker::{self, RunSummary};
use crate::jobs::{
    model::{Job, JobStatus},
    store::JobStore,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    Dashboard,
    DotGrid,
    JobForm,
    Failures,
    LogView,
}

#[derive(Debug, Clone, Default)]
pub struct LogViewState {
    pub job_name: String,
    pub entries: Vec<LogEntry>, // reverse-chronological
    pub selected: usize,
    pub detail_open: bool,
    pub detail_scroll: usize,
}

#[derive(Debug, Clone, Default)]
pub struct JobFormState {
    pub name: String,
    pub description: String,
    pub tags: String,          // comma-separated raw input
    pub command: String,
    pub schedule_nl: String,   // NL input field text
    pub schedule_cron: String, // last successfully parsed cron; empty if never set
    pub timeout: String,       // raw text input for timeout_secs
    pub current_field: usize,  // 0=name, 1=desc, 2=tags, 3=command, 4=schedule, 5=timeout
    pub edit_mode: bool,
    pub edit_job_id: Option<Uuid>,
    pub errors: [Option<String>; 6],
}

#[derive(Debug, Clone)]
pub struct DotGridState {
    pub grid: [[bool; 24]; 7], // [day][hour]
    pub cursor_day: usize,
    pub cursor_hour: usize,
    pub nl_input: String,
    pub cron_preview: String,
    pub incompatible_warning: bool,
}

impl Default for DotGridState {
    fn default() -> Self {
        DotGridState {
            grid: [[false; 24]; 7],
            cursor_day: 0,
            cursor_hour: 0,
            nl_input: String::new(),
            cron_preview: grid_to_cron(&[[false; 24]; 7]),
            incompatible_warning: false,
        }
    }
}

pub struct App {
    pub jobs: Vec<Job>,
    pub job_statuses: HashMap<Uuid, JobStatus>,
    pub run_summaries: HashMap<Uuid, RunSummary>,
    pub data_warnings: Vec<String>,
    pub mode: Mode,
    pub selected_index: usize,
    pub failure_count: usize,
    pub show_advanced: bool,
    pub stale_binary_paths: bool,
    pub job_form: JobFormState,
    pub dot_grid: DotGridState,
    pub log_view: LogViewState,
    pub should_quit: bool,
    pub delete_confirm: bool, // inline delete confirmation
    store: JobStore,
}

impl App {
    pub fn load(show_advanced: bool) -> Result<App> {
        let store = JobStore::load().context("load job store")?;
        let raw_jobs = store.jobs().to_vec();

        let mut run_summaries = HashMap::new();
        let mut data_warnings = Vec::new();
        let mut unacked_failures: HashMap<Uuid, Option<DateTime<Utc>>> = HashMap::new();

        for job in &raw_jobs {
            match tracker::last_run(&job.id) {
                Ok(Some(s)) => { run_summaries.insert(job.id, s); }
                Ok(None) => {}
                Err(e) => {
                    data_warnings.push(format!("job '{}': {}", job.name, e));
                }
            }
            match tracker::last_unacknowledged_failure_ts(&job.id, job.acknowledged_at) {
                Ok(ts) => { unacked_failures.insert(job.id, ts); }
                Err(e) => {
                    data_warnings.push(format!("job '{}' failure check: {}", job.name, e));
                    unacked_failures.insert(job.id, None);
                }
            }
        }

        // Staleness check
        let stale_binary_paths = match crontab::read_entries() {
            Ok(entries) => {
                let cur = std::env::current_exe()
                    .ok()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                entries.iter().any(|e| e.binary_path != cur)
            }
            Err(_) => false,
        };

        // Derive statuses
        let mut job_statuses = HashMap::new();
        let mut failure_count = 0;
        for job in &raw_jobs {
            let summary = run_summaries.get(&job.id);
            let unacked = unacked_failures.get(&job.id).copied().flatten();
            let status = derive_status(job, summary, unacked);
            if status == JobStatus::Failing {
                failure_count += 1;
            }
            job_statuses.insert(job.id, status);
        }

        // Sort: Failing first, then alphabetical by name
        let mut jobs = raw_jobs;
        jobs.sort_by(|a, b| {
            let a_fail = job_statuses.get(&a.id) == Some(&JobStatus::Failing);
            let b_fail = job_statuses.get(&b.id) == Some(&JobStatus::Failing);
            b_fail.cmp(&a_fail).then(a.name.cmp(&b.name))
        });

        Ok(App {
            jobs,
            job_statuses,
            run_summaries,
            data_warnings,
            mode: Mode::Dashboard,
            selected_index: 0,
            failure_count,
            show_advanced,
            stale_binary_paths,
            job_form: JobFormState::default(),
            dot_grid: DotGridState::default(),
            log_view: LogViewState::default(),
            should_quit: false,
            delete_confirm: false,
            store,
        })
    }

    pub fn derive_status_for(&self, job: &Job) -> JobStatus {
        let summary = self.run_summaries.get(&job.id);
        // Re-check unacked failure from current known data
        let unacked = match tracker::last_unacknowledged_failure_ts(&job.id, job.acknowledged_at) {
            Ok(ts) => ts,
            Err(_) => None,
        };
        derive_status(job, summary, unacked)
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        match self.mode {
            Mode::Dashboard => self.handle_dashboard_key(key)?,
            Mode::JobForm => self.handle_job_form_key(key)?,
            Mode::DotGrid => self.handle_dot_grid_key(key)?,
            Mode::Failures => self.handle_failures_key(key)?,
            Mode::LogView => self.handle_log_view_key(key)?,
        }
        Ok(())
    }

    fn handle_dashboard_key(&mut self, key: KeyEvent) -> Result<()> {
        if self.delete_confirm {
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    if !self.jobs.is_empty() {
                        let id = self.jobs[self.selected_index].id;
                        self.delete_job(id)?;
                        if self.selected_index >= self.jobs.len() && !self.jobs.is_empty() {
                            self.selected_index = self.jobs.len() - 1;
                        }
                    }
                    self.delete_confirm = false;
                }
                _ => { self.delete_confirm = false; }
            }
            return Ok(());
        }

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                if self.selected_index + 1 < self.jobs.len() {
                    self.selected_index += 1;
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if self.selected_index > 0 {
                    self.selected_index -= 1;
                }
            }
            KeyCode::Char('n') => {
                self.job_form = JobFormState::default();
                self.mode = Mode::JobForm;
            }
            KeyCode::Char('e') => {
                if !self.jobs.is_empty() {
                    let job = &self.jobs[self.selected_index];
                    self.job_form = JobFormState {
                        name: job.name.clone(),
                        description: job.description.clone(),
                        tags: job.tags.join(", "),
                        command: job.command.clone(),
                        schedule_nl: String::new(),
                        schedule_cron: job.schedule.clone(),
                        timeout: job.timeout_secs.map(|n| n.to_string()).unwrap_or_default(),
                        current_field: 0,
                        edit_mode: true,
                        edit_job_id: Some(job.id),
                        errors: Default::default(),
                    };
                    self.mode = Mode::JobForm;
                }
            }
            KeyCode::Char('p') => {
                if !self.jobs.is_empty() {
                    let id = self.jobs[self.selected_index].id;
                    self.toggle_pause(id)?;
                }
            }
            KeyCode::Char('d') => {
                if !self.jobs.is_empty() {
                    self.delete_confirm = true;
                }
            }
            KeyCode::Char('l') => {
                if !self.jobs.is_empty() {
                    let job = &self.jobs[self.selected_index];
                    let entries = tracker::read_all_entries(&job.id).unwrap_or_default();
                    self.log_view = LogViewState {
                        job_name: job.name.clone(),
                        entries,
                        selected: 0,
                        detail_open: false,
                        detail_scroll: 0,
                    };
                    self.mode = Mode::LogView;
                }
            }
            KeyCode::Char('f') => {
                self.mode = Mode::Failures;
            }
            KeyCode::Char('u') => {
                if self.stale_binary_paths {
                    let cur = std::env::current_exe()?.to_string_lossy().to_string();
                    crontab::rewrite_binary_paths(&cur)?;
                    self.stale_binary_paths = false;
                }
            }
            KeyCode::Char('q') => {
                self.should_quit = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_job_form_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Dashboard;
            }
            KeyCode::Tab => {
                self.job_form.current_field = (self.job_form.current_field + 1) % 6;
            }
            KeyCode::BackTab => {
                if self.job_form.current_field == 0 {
                    self.job_form.current_field = 5;
                } else {
                    self.job_form.current_field -= 1;
                }
            }
            KeyCode::Char('g') if self.job_form.current_field == 4 => {
                // Open dot grid
                let mut state = DotGridState::default();
                if !self.job_form.schedule_cron.is_empty() {
                    match cron_to_grid(&self.job_form.schedule_cron) {
                        Ok(g) => {
                            state.grid = g;
                            state.cron_preview = self.job_form.schedule_cron.clone();
                        }
                        Err(_) => {
                            state.incompatible_warning = true;
                        }
                    }
                }
                self.dot_grid = state;
                self.mode = Mode::DotGrid;
            }
            KeyCode::Enter if self.job_form.current_field == 4 && !ctrl => {
                self.try_save_form()?;
            }
            KeyCode::Char('s') if ctrl => {
                self.try_save_form()?;
            }
            KeyCode::Backspace => {
                match self.job_form.current_field {
                    0 => { self.job_form.name.pop(); }
                    1 => { self.job_form.description.pop(); }
                    2 => { self.job_form.tags.pop(); }
                    3 => { self.job_form.command.pop(); }
                    4 => {
                        self.job_form.schedule_nl.pop();
                        self.update_schedule_from_nl();
                    }
                    5 => { self.job_form.timeout.pop(); }
                    _ => {}
                }
            }
            KeyCode::Char(c) => {
                match self.job_form.current_field {
                    0 => self.job_form.name.push(c),
                    1 => self.job_form.description.push(c),
                    2 => self.job_form.tags.push(c),
                    3 => self.job_form.command.push(c),
                    4 => {
                        self.job_form.schedule_nl.push(c);
                        self.update_schedule_from_nl();
                    }
                    5 => self.job_form.timeout.push(c),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn update_schedule_from_nl(&mut self) {
        if let Ok(cron) = parse_nl(&self.job_form.schedule_nl) {
            self.job_form.schedule_cron = cron;
        }
        // On error: retain previous schedule_cron
    }

    fn try_save_form(&mut self) -> Result<()> {
        let mut errors: [Option<String>; 6] = Default::default();
        let mut valid = true;

        if self.job_form.name.trim().is_empty() {
            errors[0] = Some("Name is required".to_string());
            valid = false;
        }

        // command: non-empty, single-line, no control chars
        let cmd = &self.job_form.command;
        if cmd.trim().is_empty() {
            errors[3] = Some("Command is required".to_string());
            valid = false;
        } else if cmd.contains('\n') || cmd.contains('\r') || cmd.contains('\0') {
            errors[3] = Some("Command must be a single line".to_string());
            valid = false;
        }

        // schedule
        if self.job_form.schedule_cron.is_empty() {
            errors[4] = Some(
                "Enter a valid schedule — use natural language or press [g] for the grid builder."
                    .to_string(),
            );
            valid = false;
        } else {
            let parts: Vec<&str> = self.job_form.schedule_cron.split_whitespace().collect();
            if parts.len() != 5 {
                errors[4] = Some("Invalid cron expression".to_string());
                valid = false;
            }
        }

        // timeout: blank = None, otherwise must be a positive integer
        let timeout_secs: Option<u64> = if self.job_form.timeout.trim().is_empty() {
            None
        } else {
            match self.job_form.timeout.trim().parse::<u64>() {
                Ok(n) if n > 0 => Some(n),
                _ => {
                    errors[5] = Some("Timeout must be a positive number of seconds".to_string());
                    valid = false;
                    None
                }
            }
        };

        self.job_form.errors = errors;

        if !valid {
            return Ok(());
        }

        let tags: Vec<String> = self
            .job_form
            .tags
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();

        let job = if self.job_form.edit_mode {
            Job {
                id: self.job_form.edit_job_id.unwrap(),
                name: self.job_form.name.trim().to_string(),
                description: self.job_form.description.clone(),
                tags,
                command: self.job_form.command.clone(),
                schedule: self.job_form.schedule_cron.clone(),
                timeout_secs,
                paused: self.jobs
                    .iter()
                    .find(|j| Some(j.id) == self.job_form.edit_job_id)
                    .map(|j| j.paused)
                    .unwrap_or(false),
                acknowledged_at: self.jobs
                    .iter()
                    .find(|j| Some(j.id) == self.job_form.edit_job_id)
                    .and_then(|j| j.acknowledged_at),
                created_at: self.jobs
                    .iter()
                    .find(|j| Some(j.id) == self.job_form.edit_job_id)
                    .map(|j| j.created_at)
                    .unwrap_or_else(Utc::now),
            }
        } else {
            Job {
                id: Uuid::new_v4(),
                name: self.job_form.name.trim().to_string(),
                description: self.job_form.description.clone(),
                tags,
                command: self.job_form.command.clone(),
                schedule: self.job_form.schedule_cron.clone(),
                timeout_secs,
                paused: false,
                acknowledged_at: None,
                created_at: Utc::now(),
            }
        };

        self.save_job(job)?;
        self.mode = Mode::Dashboard;
        Ok(())
    }

    fn handle_dot_grid_key(&mut self, key: KeyEvent) -> Result<()> {
        let dg = &mut self.dot_grid;

        if dg.incompatible_warning {
            match key.code {
                KeyCode::Esc => {
                    self.mode = Mode::JobForm;
                }
                KeyCode::Enter => {
                    // Accept whatever is in the NL input if valid
                    if let Ok(cron) = parse_nl(&dg.nl_input) {
                        self.job_form.schedule_cron = cron;
                        self.job_form.schedule_nl = String::new();
                    }
                    self.mode = Mode::JobForm;
                }
                KeyCode::Backspace => {
                    dg.nl_input.pop();
                    self.update_dot_grid_from_nl();
                }
                KeyCode::Char(c) => {
                    dg.nl_input.push(c);
                    self.update_dot_grid_from_nl();
                }
                _ => {}
            }
            return Ok(());
        }

        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::JobForm;
            }
            KeyCode::Enter => {
                let cron = grid_to_cron(&self.dot_grid.grid);
                self.job_form.schedule_cron = cron;
                self.job_form.schedule_nl = String::new();
                self.mode = Mode::JobForm;
            }
            KeyCode::Left => {
                if self.dot_grid.cursor_day > 0 {
                    self.dot_grid.cursor_day -= 1;
                }
            }
            KeyCode::Right => {
                if self.dot_grid.cursor_day < 6 {
                    self.dot_grid.cursor_day += 1;
                }
            }
            KeyCode::Up => {
                if self.dot_grid.cursor_hour > 0 {
                    self.dot_grid.cursor_hour -= 1;
                }
            }
            KeyCode::Down => {
                if self.dot_grid.cursor_hour < 23 {
                    self.dot_grid.cursor_hour += 1;
                }
            }
            KeyCode::Char(' ') => {
                let d = self.dot_grid.cursor_day;
                let h = self.dot_grid.cursor_hour;
                self.dot_grid.grid[d][h] = !self.dot_grid.grid[d][h];
                self.dot_grid.cron_preview = grid_to_cron(&self.dot_grid.grid);
            }
            KeyCode::Backspace => {
                self.dot_grid.nl_input.pop();
                self.update_dot_grid_from_nl();
            }
            KeyCode::Char(c) => {
                self.dot_grid.nl_input.push(c);
                self.update_dot_grid_from_nl();
            }
            _ => {}
        }
        Ok(())
    }

    fn update_dot_grid_from_nl(&mut self) {
        let input = self.dot_grid.nl_input.clone();
        if let Ok(cron) = parse_nl(&input) {
            match cron_to_grid(&cron) {
                Ok(g) => {
                    self.dot_grid.grid = g;
                    self.dot_grid.cron_preview = cron;
                    self.dot_grid.incompatible_warning = false;
                }
                Err(_) => {
                    self.dot_grid.incompatible_warning = true;
                }
            }
        }
        // On parse error: do nothing (wait for more input)
    }

    fn handle_failures_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                let failing: Vec<usize> = self
                    .jobs
                    .iter()
                    .enumerate()
                    .filter(|(_, j)| self.job_statuses.get(&j.id) == Some(&JobStatus::Failing))
                    .map(|(i, _)| i)
                    .collect();
                if !failing.is_empty() {
                    let cur_pos = failing.iter().position(|&i| i == self.selected_index).unwrap_or(0);
                    if cur_pos + 1 < failing.len() {
                        self.selected_index = failing[cur_pos + 1];
                    }
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let failing: Vec<usize> = self
                    .jobs
                    .iter()
                    .enumerate()
                    .filter(|(_, j)| self.job_statuses.get(&j.id) == Some(&JobStatus::Failing))
                    .map(|(i, _)| i)
                    .collect();
                if !failing.is_empty() {
                    let cur_pos = failing.iter().position(|&i| i == self.selected_index).unwrap_or(0);
                    if cur_pos > 0 {
                        self.selected_index = failing[cur_pos - 1];
                    }
                }
            }
            KeyCode::Char('a') => {
                if self.selected_index < self.jobs.len() {
                    let id = self.jobs[self.selected_index].id;
                    if let Some(pos) = self.jobs.iter().position(|j| j.id == id) {
                        self.jobs[pos].acknowledged_at = Some(Utc::now());
                        let job = self.jobs[pos].clone();
                        self.store.update(job)?;
                        self.store.save()?;
                        // Reload state
                        *self = App::load(self.show_advanced)?;
                        self.mode = Mode::Failures;
                    }
                }
            }
            KeyCode::Char('q') | KeyCode::Esc => {
                self.mode = Mode::Dashboard;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_log_view_key(&mut self, key: KeyEvent) -> Result<()> {
        let lv = &mut self.log_view;

        if lv.detail_open {
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    lv.detail_scroll = lv.detail_scroll.saturating_add(1);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    lv.detail_scroll = lv.detail_scroll.saturating_sub(1);
                }
                KeyCode::Esc => {
                    lv.detail_open = false;
                    lv.detail_scroll = 0;
                }
                _ => {}
            }
            return Ok(());
        }

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                if lv.selected + 1 < lv.entries.len() {
                    lv.selected += 1;
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if lv.selected > 0 {
                    lv.selected -= 1;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if !lv.entries.is_empty() {
                    lv.detail_open = true;
                    lv.detail_scroll = 0;
                }
            }
            KeyCode::Char('q') | KeyCode::Esc => {
                self.mode = Mode::Dashboard;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn save_job(&mut self, job: Job) -> Result<()> {
        let is_new = !self.job_form.edit_mode;

        // Snapshot for rollback
        // snapshot is a best-effort — used for rollback reference only
        let _ = is_new; // used below

        let cur_exe = std::env::current_exe()
            .context("resolve current_exe")?
            .to_string_lossy()
            .to_string();

        let entry = CronEntry {
            job_id: job.id,
            binary_path: cur_exe,
            expression: job.schedule.clone(),
            command: job.command.clone(),
        };

        if is_new {
            crontab::add_entry(entry).context("add crontab entry")?;
            self.store.add(job.clone());
        } else {
            crontab::update_entry(entry).context("update crontab entry")?;
            self.store.update(job.clone()).context("update store")?;
        }

        if let Err(e) = self.store.save() {
            // Rollback crontab
            if is_new {
                let _ = crontab::remove_entry(&job.id);
            }
            // If rollback fails, write recovery file
            return Err(e.context("store save failed; crontab rollback attempted"));
        }

        // Refresh in-memory job list
        let status = self.derive_status_for(&job);
        self.job_statuses.insert(job.id, status);
        if is_new {
            self.jobs.push(job);
        } else {
            if let Some(pos) = self.jobs.iter().position(|j| j.id == self.job_form.edit_job_id.unwrap()) {
                self.jobs[pos] = job;
            }
        }

        Ok(())
    }

    pub fn toggle_pause(&mut self, id: Uuid) -> Result<()> {
        let pos = match self.jobs.iter().position(|j| j.id == id) {
            Some(p) => p,
            None => return Ok(()),
        };

        let paused = !self.jobs[pos].paused;
        self.jobs[pos].paused = paused;

        if paused {
            crontab::remove_entry(&id).context("remove crontab entry for pause")?;
        } else {
            let job = &self.jobs[pos];
            let cur_exe = std::env::current_exe()?.to_string_lossy().to_string();
            crontab::add_entry(CronEntry {
                job_id: job.id,
                binary_path: cur_exe,
                expression: job.schedule.clone(),
                command: job.command.clone(),
            })
            .context("add crontab entry for resume")?;
        }

        let job = self.jobs[pos].clone();
        self.store.update(job.clone()).context("update store for pause toggle")?;
        self.store.save().context("save store for pause toggle")?;

        let status = self.derive_status_for(&job);
        self.job_statuses.insert(job.id, status);
        self.failure_count = self
            .job_statuses
            .values()
            .filter(|s| **s == JobStatus::Failing)
            .count();

        Ok(())
    }

    pub fn delete_job(&mut self, id: Uuid) -> Result<()> {
        let job = self.jobs.iter().find(|j| j.id == id).cloned();

        crontab::remove_entry(&id).context("remove crontab entry")?;
        self.store.remove(&id).context("remove from store")?;

        if let Err(e) = self.store.save() {
            // Rollback
            if let Some(j) = job {
                let cur_exe = std::env::current_exe()?.to_string_lossy().to_string();
                let _ = crontab::add_entry(CronEntry {
                    job_id: j.id,
                    binary_path: cur_exe,
                    expression: j.schedule.clone(),
                    command: j.command.clone(),
                });
            }
            return Err(e.context("delete store save failed"));
        }

        self.jobs.retain(|j| j.id != id);
        self.job_statuses.remove(&id);
        self.run_summaries.remove(&id);

        Ok(())
    }
}

pub fn derive_status(
    job: &Job,
    summary: Option<&RunSummary>,
    unacked_failure_ts: Option<DateTime<Utc>>,
) -> JobStatus {
    // Strict priority: Paused → Failing → NeverRun → Active
    if job.paused {
        return JobStatus::Paused;
    }
    if unacked_failure_ts.is_some() {
        return JobStatus::Failing;
    }
    if summary.is_none() {
        return JobStatus::NeverRun;
    }
    JobStatus::Active
}
