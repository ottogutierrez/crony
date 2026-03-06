use crate::app::App;
use crate::execution::tracker;
use crate::jobs::model::JobStatus;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

pub fn render_failures(f: &mut Frame, app: &App, area: Rect) {
    let failing: Vec<&crate::jobs::model::Job> = app
        .jobs
        .iter()
        .filter(|j| app.job_statuses.get(&j.id) == Some(&JobStatus::Failing))
        .collect();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // header
            Constraint::Min(0),    // list
            Constraint::Length(1), // footer
        ])
        .split(area);

    // Header
    let header = Paragraph::new(Span::styled(
        format!("Failures ({})", failing.len()),
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
    ));
    f.render_widget(header, chunks[0]);

    // Body: list of failing jobs
    let mut lines: Vec<Line> = Vec::new();

    for job in &failing {
        let is_selected = app
            .jobs
            .iter()
            .position(|j| j.id == job.id)
            .map(|i| i == app.selected_index)
            .unwrap_or(false);

        let name_style = if is_selected {
            Style::default()
                .fg(Color::Red)
                .add_modifier(Modifier::BOLD)
                .bg(Color::Blue)
        } else {
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
        };

        lines.push(Line::from(Span::styled(job.name.clone(), name_style)));

        // Last failure time from run summary
        if let Some(summary) = app.run_summaries.get(&job.id) {
            lines.push(Line::from(Span::raw(format!(
                "  Last failed: {}",
                summary.ts.format("%Y-%m-%d %H:%M:%S UTC")
            ))));
        }

        // Last 10 stderr lines (backwards scan)
        match tracker::last_stderr_lines(&job.id, 10) {
            Ok(stderr_lines) if !stderr_lines.is_empty() => {
                lines.push(Line::from(Span::styled(
                    "  stderr:",
                    Style::default().add_modifier(Modifier::DIM),
                )));
                for stderr_line in &stderr_lines {
                    lines.push(Line::from(Span::raw(format!("    {}", stderr_line))));
                }
            }
            _ => {
                lines.push(Line::from(Span::styled(
                    "  (no stderr available)",
                    Style::default().add_modifier(Modifier::DIM),
                )));
            }
        }

        lines.push(Line::from(Span::raw(""))); // spacer
    }

    let body = Paragraph::new(lines);
    f.render_widget(body, chunks[1]);

    // Footer
    let footer = Paragraph::new(Span::styled(
        "[j/k] navigate  [a] acknowledge  [q/Esc] back",
        Style::default().fg(Color::DarkGray),
    ));
    f.render_widget(footer, chunks[2]);
}
