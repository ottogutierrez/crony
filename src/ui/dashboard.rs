use crate::app::App;
use crate::cron::nl_parser::describe_cron;
use crate::jobs::model::JobStatus;
use chrono::Utc;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState},
    Frame,
};

pub fn render_dashboard(f: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // header
            Constraint::Min(0),    // table
            Constraint::Length(1), // footer
        ])
        .split(area);

    render_header(f, app, chunks[0]);
    render_table(f, app, chunks[1]);
    render_footer(f, app, chunks[2]);
}

fn render_header(f: &mut Frame, app: &App, area: Rect) {
    let mut spans = vec![Span::styled(
        "crony",
        Style::default().add_modifier(Modifier::BOLD),
    )];

    if app.stale_binary_paths {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            "⚠ binary path changed [u] update",
            Style::default().fg(Color::Yellow),
        ));
    }

    if app.failure_count > 0 {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!("{} failing", app.failure_count),
            Style::default()
                .fg(Color::Red)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if !app.data_warnings.is_empty() {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!("⚠ {} data warning(s)", app.data_warnings.len()),
            Style::default().fg(Color::Yellow),
        ));
    }

    let header = Paragraph::new(Line::from(spans));
    f.render_widget(header, area);
}

fn render_table(f: &mut Frame, app: &App, area: Rect) {
    let header_cells = ["Name", "Tags", "Schedule", "Last Run", "Duration", "Status"]
        .iter()
        .map(|h| Cell::from(*h).style(Style::default().add_modifier(Modifier::BOLD)));
    let header = Row::new(header_cells).height(1);

    let rows: Vec<Row> = app
        .jobs
        .iter()
        .enumerate()
        .map(|(i, job)| {
            let status = app.job_statuses.get(&job.id).cloned().unwrap_or(JobStatus::NeverRun);
            let summary = app.run_summaries.get(&job.id);

            let tags = job.tags.join(", ");

            let schedule = if app.show_advanced {
                match describe_cron(&job.schedule) {
                    Some(desc) => format!("{} [{}]", desc, job.schedule),
                    None => format!("custom schedule [{}]", job.schedule),
                }
            } else {
                match describe_cron(&job.schedule) {
                    Some(desc) => desc,
                    None => "custom schedule".to_string(),
                }
            };

            let last_run = match summary {
                None => "never".to_string(),
                Some(s) => {
                    let secs = Utc::now().signed_duration_since(s.ts).num_seconds();
                    format_relative(secs)
                }
            };

            let duration = match summary {
                None => "—".to_string(),
                Some(s) => format_duration(s.duration_ms),
            };

            let (status_dot, status_style) = match status {
                JobStatus::Active => ("● Active", Style::default().fg(Color::Green)),
                JobStatus::Failing => ("● Failing", Style::default().fg(Color::Red)),
                JobStatus::NeverRun => ("● Never run", Style::default().fg(Color::DarkGray)),
                JobStatus::Paused => ("○ Paused", Style::default().add_modifier(Modifier::DIM)),
            };

            let row_style = if status == JobStatus::Failing {
                Style::default().bg(Color::Red).fg(Color::White)
            } else if i == app.selected_index {
                Style::default().bg(Color::Blue).fg(Color::White)
            } else {
                Style::default()
            };

            let selected_style = if i == app.selected_index && status != JobStatus::Failing {
                Style::default().bg(Color::Blue).fg(Color::White)
            } else {
                row_style
            };

            Row::new(vec![
                Cell::from(job.name.clone()),
                Cell::from(tags),
                Cell::from(schedule),
                Cell::from(last_run),
                Cell::from(duration),
                Cell::from(status_dot).style(status_style),
            ])
            .style(selected_style)
        })
        .collect();

    if app.delete_confirm && app.selected_index < app.jobs.len() {
        // Overlay confirmation — handled in footer
    }

    let widths = [
        Constraint::Percentage(20),
        Constraint::Percentage(15),
        Constraint::Percentage(25),
        Constraint::Percentage(15),
        Constraint::Percentage(10),
        Constraint::Percentage(15),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(Block::default().borders(Borders::NONE))
        .row_highlight_style(Style::default());

    let mut state = TableState::default();
    state.select(Some(app.selected_index));
    f.render_stateful_widget(table, area, &mut state);
}

fn render_footer(f: &mut Frame, app: &App, area: Rect) {
    let text = if app.delete_confirm {
        "Delete this job? [y] yes  [any] cancel".to_string()
    } else {
        let mut hints = "[n] new  [e] edit  [d] delete  [p] pause/resume  [l] logs  [f] failures  [q] quit".to_string();
        if app.stale_binary_paths {
            hints.push_str("  [u] update paths");
        }
        hints
    };
    let footer = Paragraph::new(text).style(Style::default().fg(Color::DarkGray));
    f.render_widget(footer, area);
}

fn format_relative(secs: i64) -> String {
    if secs < 60 {
        format!("{}s ago", secs)
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86400)
    }
}

fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{}ms", ms)
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}
