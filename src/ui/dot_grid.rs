use crate::app::App;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

const DAY_LABELS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub fn render_dot_grid(f: &mut Frame, app: &App, area: Rect) {
    let dg = &app.dot_grid;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // title
            Constraint::Length(1), // NL input
            Constraint::Min(0),    // grid or warning
            Constraint::Length(1), // cron preview
            Constraint::Length(1), // footer
        ])
        .split(area);

    // Title
    let title = Paragraph::new("Schedule Builder — [Esc] cancel  [Enter] confirm");
    f.render_widget(title, chunks[0]);

    // NL input
    let nl_line = format!("Schedule: {}_", dg.nl_input);
    let nl = Paragraph::new(nl_line);
    f.render_widget(nl, chunks[1]);

    if dg.incompatible_warning {
        let warn = Paragraph::new(Span::styled(
            "⚠ Sub-hourly or incompatible expression — type a new schedule above",
            Style::default().fg(Color::Yellow),
        ));
        f.render_widget(warn, chunks[2]);
    } else {
        render_grid(f, app, chunks[2]);
    }

    // Cron preview
    let preview = Paragraph::new(Span::styled(
        format!("Cron: {}", dg.cron_preview),
        Style::default().add_modifier(Modifier::DIM),
    ));
    f.render_widget(preview, chunks[3]);

    // Footer
    let footer = Paragraph::new(
        Span::styled(
            "Arrows: move  Space: toggle  Enter: confirm  Esc: cancel",
            Style::default().fg(Color::DarkGray),
        ),
    );
    f.render_widget(footer, chunks[4]);
}

fn render_grid(f: &mut Frame, app: &App, area: Rect) {
    let dg = &app.dot_grid;

    // Header row: day labels
    // Each day column is 4 chars wide ("Mon " etc.)
    // Hour label on left: 3 chars + space

    let mut lines: Vec<Line> = Vec::new();

    // Day header
    let mut header_spans: Vec<Span> = vec![Span::raw("    ")]; // 4 spaces for hour label
    for label in &DAY_LABELS {
        header_spans.push(Span::styled(
            format!("{:^4}", label),
            Style::default().add_modifier(Modifier::BOLD),
        ));
    }
    lines.push(Line::from(header_spans));

    // Rows = hours 0..23
    for hour in 0..24usize {
        let mut spans: Vec<Span> = vec![Span::raw(format!("{:02}  ", hour))];
        for day in 0..7usize {
            let active = dg.grid[day][hour];
            let is_cursor = day == dg.cursor_day && hour == dg.cursor_hour;
            let cell_str = if active { "■   " } else { "·   " };
            let style = if is_cursor {
                Style::default().bg(Color::Blue)
            } else if active {
                Style::default().fg(Color::Green)
            } else {
                Style::default().add_modifier(Modifier::DIM)
            };
            spans.push(Span::styled(cell_str, style));
        }
        lines.push(Line::from(spans));
    }

    let grid_widget = Paragraph::new(lines);
    f.render_widget(grid_widget, area);
}
