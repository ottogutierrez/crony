use crate::app::App;
use crate::cron::nl_parser::parse_nl;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

const FIELD_LABELS: [&str; 6] = ["Name", "Description", "Tags", "Command", "Schedule", "Timeout (seconds)"];

pub fn render_job_form(f: &mut Frame, app: &App, area: Rect) {
    let form = &app.job_form;
    let title = if form.edit_mode { "Edit Job" } else { "New Job" };

    // Calculate layout: title + 6 fields (each 2 lines: label+input, error), + footer
    let mut constraints = vec![Constraint::Length(1)]; // title
    for _ in 0..6 {
        constraints.push(Constraint::Length(1)); // label + input
        constraints.push(Constraint::Length(1)); // error or hint
    }
    constraints.push(Constraint::Length(1)); // footer

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let title_widget = Paragraph::new(Span::styled(title, Style::default().add_modifier(Modifier::BOLD)));
    f.render_widget(title_widget, chunks[0]);

    let values = [
        form.name.clone(),
        form.description.clone(),
        form.tags.clone(),
        form.command.clone(),
        // Schedule field: show NL input
        form.schedule_nl.clone(),
        form.timeout.clone(),
    ];

    for i in 0..6 {
        let label_chunk = chunks[1 + i * 2];
        let error_chunk = chunks[2 + i * 2];

        let is_active = form.current_field == i;
        let label_style = if is_active {
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };

        let mut field_spans = vec![
            Span::styled(format!("{}: ", FIELD_LABELS[i]), label_style),
            Span::raw(values[i].clone()),
        ];
        if is_active {
            field_spans.push(Span::styled("_", Style::default().add_modifier(Modifier::RAPID_BLINK)));
        }
        if i == 4 && is_active {
            field_spans.push(Span::raw("  [g] grid builder"));
        }

        let field_widget = Paragraph::new(Line::from(field_spans));
        f.render_widget(field_widget, label_chunk);

        // Error or schedule/timeout hint
        if let Some(ref err) = form.errors[i] {
            let err_widget =
                Paragraph::new(Span::styled(err.as_str(), Style::default().fg(Color::Red)));
            f.render_widget(err_widget, error_chunk);
        } else if i == 4 {
            // Schedule field: show parsed cron or NL error hint
            let hint = if !form.schedule_cron.is_empty() {
                // Show last valid schedule
                let nl_currently_valid = parse_nl(&form.schedule_nl).is_ok() || form.schedule_nl.is_empty();
                if !nl_currently_valid && !form.schedule_nl.is_empty() {
                    Span::styled(
                        format!("Using last valid schedule: {}", form.schedule_cron),
                        Style::default().fg(Color::Yellow),
                    )
                } else {
                    Span::styled(
                        format!("→ {}", form.schedule_cron),
                        Style::default().fg(Color::Green),
                    )
                }
            } else if !form.schedule_nl.is_empty() {
                // NL input exists but no valid cron yet
                Span::styled("Invalid schedule", Style::default().fg(Color::Red))
            } else {
                Span::raw("")
            };
            f.render_widget(Paragraph::new(hint), error_chunk);
        } else if i == 5 && form.timeout.is_empty() {
            let hint = Span::styled("blank = no timeout", Style::default().fg(Color::DarkGray));
            f.render_widget(Paragraph::new(hint), error_chunk);
        }
    }

    let footer_chunk = chunks[1 + 6 * 2];
    let footer = Paragraph::new(Span::styled(
        "Tab: next field  Shift+Tab: prev  Ctrl+S: save  Esc: cancel",
        Style::default().fg(Color::DarkGray),
    ));
    f.render_widget(footer, footer_chunk);
}
