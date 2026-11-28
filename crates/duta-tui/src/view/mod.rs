//! `view`: renders the [`AppState`]. It only draws, with no I/O and no state
//! changes.
//!
//! The layout (derived from `docs/ux/main.png`):
//!
//! ```text
//! ┌ project ▾ · env ▾ ──────────────────────────────────────────────────┐
//! ├ APIs ──────┬ METHOD URL ────────────────────────────────────────────┤
//! │ requests…  ├ Request or Response ────────────────────────────────────┤
//! │            │                                                         │
//! │ pane keys  │ pane keys (in the focused pane)                         │
//! ├────────────┴─────────────────────────────────────────────────────────┤
//! │ status · common keys                                                 │
//! ```

mod json;
mod modal;
mod request;
mod response;
mod sidebar;
pub mod table;
mod theme;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

pub use modal::help_line_count;
pub use request::{main_line_count, request_row_lines};

/// Line numbers in the body editor.
pub fn line_number_style() -> ratatui::style::Style {
    theme::dim()
}
pub use response::{PRETTY_LIMIT, body_lines, line_texts};
use theme::{dim, panel};

use crate::keymap;
use crate::state::{AppState, Level};

/// Smallest terminal size duta will draw its layout in.
pub const MIN_WIDTH: u16 = 60;
pub const MIN_HEIGHT: u16 = 15;

pub fn view(state: &AppState, frame: &mut Frame) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return too_small(frame, area);
    }

    if state.zoom
        && state.modal.is_none()
        && let Some(name) = state.selected_name()
    {
        let [body, status] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
        response::render_zoom(state, name, frame, body);
        return status_bar(state, frame, status);
    }

    let [top, body, status] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    let [side, right] = Layout::horizontal([
        Constraint::Length(sidebar::width(state)),
        Constraint::Min(0),
    ])
    .areas(body);
    let [request_line, main] =
        Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(right);

    top_bar(state, frame, top);
    sidebar::render(state, frame, side);
    request::render_bar(state, frame, request_line);
    request::render_main(state, frame, main);
    status_bar(state, frame, status);
    if let Some(m) = &state.modal {
        modal::render(state, m, frame, area);
    }
}

fn too_small(frame: &mut Frame, area: Rect) {
    let msg = format!(
        "Terminal too small ({}×{}). duta needs at least {MIN_WIDTH}×{MIN_HEIGHT}.",
        area.width, area.height
    );
    frame.render_widget(
        Paragraph::new(msg)
            .alignment(Alignment::Center)
            .wrap(Default::default()),
        area,
    );
}

/// Renders `hints` as a wrapped footer at the bottom of `area` (at most three
/// lines) and returns the area above it.
fn pane_footer(frame: &mut Frame, area: Rect, hints: &[(String, &'static str)]) -> Rect {
    use ratatui::style::Stylize;
    if hints.is_empty() || area.height < 4 {
        return area;
    }
    let width = area.width as usize;
    let mut lines: Vec<Vec<Span<'static>>> = vec![vec![]];
    let mut used = 0;
    for (key, hint) in hints {
        let len = key.chars().count() + 1 + hint.chars().count();
        let gap = if used == 0 { 0 } else { 2 };
        if used > 0 && used + gap + len > width {
            lines.push(vec![]);
            used = 0;
        }
        let line = lines.last_mut().expect("at least one line");
        if used > 0 {
            line.push(Span::raw("  "));
            used += 2;
        }
        line.push(Span::raw(key.clone()).bold());
        line.push(Span::styled(format!(" {hint}"), dim()));
        used += len;
    }
    lines.truncate(3);
    let rows = lines.len() as u16;
    let [content, footer] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(rows)]).areas(area);
    frame.render_widget(
        Paragraph::new(lines.into_iter().map(Line::from).collect::<Vec<_>>()),
        footer,
    );
    content
}

fn top_bar(state: &AppState, frame: &mut Frame, area: Rect) {
    use ratatui::style::Stylize;
    let block = panel(false).title(" duta ".bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let project = state.project.as_ref().map_or("—", |p| p.display_name());
    let env = state.env.as_deref().unwrap_or("—");
    let selectors = Line::from(vec![
        Span::styled("project: ", dim()),
        Span::raw(format!("{project} ▾")).bold(),
        Span::raw("   "),
        Span::styled("env: ", dim()),
        Span::raw(format!("{env} ▾")).bold(),
    ]);
    frame.render_widget(Paragraph::new(selectors), inner);
}

fn status_bar(state: &AppState, frame: &mut Frame, area: Rect) {
    // Whole hints only, within two thirds of the width. Errors and warnings
    // come first: the hints get only the space the message leaves.
    let width = area.width as usize;
    let budget = match state.status.level {
        Level::Error | Level::Warn if !state.status.text.is_empty() => {
            width.saturating_sub(state.status.text.chars().count() + 3)
        }
        _ => width * 2 / 3,
    };
    let mut hint_spans = Vec::new();
    let mut used = 1;
    for (key, hint) in keymap::hints(state) {
        let width = key.chars().count() + hint.chars().count() + 3;
        if used + width > budget {
            break;
        }
        used += width;
        hint_spans.push(Span::raw("  "));
        hint_spans.push(Span::styled(key, theme::key_hint()));
        hint_spans.push(Span::styled(format!(" {hint}"), dim()));
    }
    hint_spans.push(Span::raw(" "));
    let hints = Line::from(hint_spans);
    let hints_width = hints.width() as u16;

    let [left, right] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(hints_width)]).areas(area);
    let status = if let Some(filter) = state.list_filter.as_ref().filter(|f| f.editing) {
        use ratatui::style::Stylize;
        let shown = state.visible_requests().len();
        let total = state.project.as_ref().map_or(0, |p| p.requests.len());
        return frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" /").bold(),
                Span::raw(filter.query.clone()),
                Span::raw("▏").slow_blink(),
                Span::styled(format!("  {shown} of {total} requests"), dim()),
            ])),
            area,
        );
    } else if let Some(search) = state.search.as_ref().filter(|s| s.editing) {
        use ratatui::style::Stylize;
        let count = match (search.query.is_empty(), search.total) {
            (true, _) => String::new(),
            (false, 0) => "  no matches".into(),
            (false, n) => format!("  {} of {n}", search.position),
        };
        return frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" /").bold(),
                Span::raw(search.query.clone()),
                Span::raw("▏").slow_blink(),
                Span::styled(count, dim()),
            ])),
            area,
        );
    } else if state.status.text.is_empty() {
        Span::styled(
            format!(
                " duta v{} · workspace: {}",
                env!("CARGO_PKG_VERSION"),
                state.workspace.root.display()
            ),
            dim(),
        )
    } else {
        let style = match state.status.level {
            Level::Info => theme::info(),
            Level::Ok => theme::ok(),
            Level::Warn => theme::warn(),
            Level::Error => theme::error(),
        };
        Span::styled(format!(" {}", state.status.text), style)
    };
    frame.render_widget(Paragraph::new(status), left);
    frame.render_widget(Paragraph::new(hints).alignment(Alignment::Right), right);
}
