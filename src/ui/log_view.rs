use crate::app::App;
use chrono::Utc;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub fn render_log_view(f: &mut Frame, app: &App, area: Rect) {
    let lv = &app.log_view;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // header
            Constraint::Min(0),    // body
            Constraint::Length(1), // footer
        ])
        .split(area);

    // Header
    let header_text = format!(
        "Logs: {}  ({} entries)",
        lv.job_name,
        lv.entries.len()
    );
    let header = Paragraph::new(Span::styled(
        header_text,
        Style::default().add_modifier(Modifier::BOLD),
    ));
    f.render_widget(header, chunks[0]);

    // Body
    if lv.entries.is_empty() {
        let empty = Paragraph::new("No execution history for this job")
            .style(Style::default().fg(Color::DarkGray));
        f.render_widget(empty, chunks[1]);
    } else if lv.detail_open {
        render_detail(f, app, chunks[1]);
    } else {
        render_list(f, app, chunks[1]);
    }

    // Footer
    let footer_text = if lv.detail_open {
        "[j/k] scroll  [Esc] collapse"
    } else {
        "[j/k] select  [Enter] expand  [q/Esc] back"
    };
    let footer = Paragraph::new(Span::styled(
        footer_text,
        Style::default().fg(Color::DarkGray),
    ));
    f.render_widget(footer, chunks[2]);
}

fn render_list(f: &mut Frame, app: &App, area: Rect) {
    let lv = &app.log_view;
    let mut lines: Vec<Line> = Vec::new();

    for (i, entry) in lv.entries.iter().enumerate() {
        let is_selected = i == lv.selected;

        let secs = Utc::now().signed_duration_since(entry.ts).num_seconds();
        let ts = format_relative(secs);
        let exit_label = if entry.timed_out {
            "timed out".to_string()
        } else {
            format!("exit {}", entry.exit)
        };
        let duration = format_duration(entry.duration_ms);

        let row_style = if is_selected {
            Style::default().bg(Color::Blue).fg(Color::White)
        } else {
            Style::default()
        };

        // Summary line
        lines.push(Line::styled(
            format!("  {}  {}  {}", ts, exit_label, duration),
            if is_selected {
                row_style
            } else {
                Style::default().add_modifier(Modifier::BOLD)
            },
        ));

        // stdout preview: first 3 non-empty lines
        let stdout_lines: Vec<&str> = entry
            .stdout
            .lines()
            .filter(|l| !l.is_empty())
            .take(3)
            .collect();
        if !stdout_lines.is_empty() {
            lines.push(Line::styled(
                format!("  stdout: {}", stdout_lines[0]),
                row_style,
            ));
            for l in &stdout_lines[1..] {
                lines.push(Line::styled(format!("          {}", l), row_style));
            }
        }

        // stderr preview: first 3 non-empty lines
        let stderr_lines: Vec<&str> = entry
            .stderr
            .lines()
            .filter(|l| !l.is_empty())
            .take(3)
            .collect();
        if !stderr_lines.is_empty() {
            let stderr_style = if is_selected {
                row_style
            } else {
                Style::default().fg(Color::Red)
            };
            lines.push(Line::styled(
                format!("  stderr: {}", stderr_lines[0]),
                stderr_style,
            ));
            for l in &stderr_lines[1..] {
                lines.push(Line::styled(format!("          {}", l), stderr_style));
            }
        }

        // Separator between entries
        lines.push(Line::from(Span::styled(
            "  ─────────────────────────────────────",
            Style::default().fg(Color::DarkGray),
        )));
    }

    // Simple scroll: show lines starting from the selected entry's position
    // Find y-offset of selected entry
    let entry_height = 6usize; // max lines per entry (summary + 3 stdout + 3 stderr + separator)
    let scroll_offset = lv.selected * entry_height;
    let visible: Vec<Line> = lines
        .into_iter()
        .skip(scroll_offset)
        .collect();

    let list = Paragraph::new(visible).block(Block::default().borders(Borders::NONE));
    f.render_widget(list, area);
}

fn render_detail(f: &mut Frame, app: &App, area: Rect) {
    let lv = &app.log_view;
    let entry = &lv.entries[lv.selected];

    let secs = Utc::now().signed_duration_since(entry.ts).num_seconds();
    let mut lines: Vec<Line> = vec![
        Line::styled(
            format!(
                "  Timestamp: {}  |  Exit: {}{}  |  Duration: {}",
                entry.ts.format("%Y-%m-%d %H:%M:%S UTC"),
                entry.exit,
                if entry.timed_out { " (timed out)" } else { "" },
                format_duration(entry.duration_ms),
            ),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Line::styled(
            format!("  ({})", format_relative(secs)),
            Style::default().fg(Color::DarkGray),
        ),
        Line::from(""),
        Line::styled("  ── stdout ──", Style::default().fg(Color::DarkGray)),
    ];

    if entry.stdout.is_empty() {
        lines.push(Line::styled("  (empty)", Style::default().fg(Color::DarkGray)));
    } else {
        for l in entry.stdout.lines() {
            lines.push(Line::from(format!("  {}", l)));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::styled("  ── stderr ──", Style::default().fg(Color::DarkGray)));

    if entry.stderr.is_empty() {
        lines.push(Line::styled("  (empty)", Style::default().fg(Color::DarkGray)));
    } else {
        for l in entry.stderr.lines() {
            lines.push(Line::styled(
                format!("  {}", l),
                Style::default().fg(Color::Red),
            ));
        }
    }

    let visible: Vec<Line> = lines
        .into_iter()
        .skip(lv.detail_scroll)
        .collect();

    let detail = Paragraph::new(visible).block(Block::default().borders(Borders::NONE));
    f.render_widget(detail, area);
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
