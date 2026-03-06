pub mod dashboard;
pub mod dot_grid;
pub mod failures;
pub mod job_form;
pub mod log_view;

use crate::app::{App, Mode};
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();
    match app.mode {
        Mode::Dashboard => dashboard::render_dashboard(f, app, area),
        Mode::JobForm => job_form::render_job_form(f, app, area),
        Mode::DotGrid => dot_grid::render_dot_grid(f, app, area),
        Mode::Failures => failures::render_failures(f, app, area),
        Mode::LogView => log_view::render_log_view(f, app, area),
    }
}
