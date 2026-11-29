use duta_core::model::RequestSlot;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

use super::theme::{self, dim, panel};
use crate::state::{AppState, Focus};

/// Method badge width: "DELETE" plus a space.
const BADGE: usize = 7;

/// Sidebar width: fits the longest request name and a status code, between 24 and
/// 40 columns.
pub fn width(state: &AppState) -> u16 {
    let longest = state
        .project
        .iter()
        .flat_map(|p| &p.requests)
        .map(|r| r.name().chars().count())
        .max()
        .unwrap_or(0);
    (longest + BADGE + 10).clamp(24, 40) as u16
}

pub fn render(state: &AppState, frame: &mut Frame, area: Rect) {
    // While the URL field has the keyboard, it is the only focused pane.
    let focused =
        state.focus == Focus::Sidebar && state.modal.is_none() && state.url_edit.is_none();
    let title = match state.list_filter.as_ref().filter(|f| !f.query.is_empty()) {
        Some(f) => format!(" APIs · /{} ", f.query),
        None => " APIs ".to_string(),
    };
    let block = panel(focused).title(title.bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let list_area = if focused && crate::keymap::navigating(state) {
        let hints = crate::keymap::pane_hints(state, crate::keymap::Pane::Requests);
        super::pane_footer(frame, inner, &hints)
    } else {
        inner
    };

    let Some(project) = &state.project else {
        let text = if state.workspace.projects.is_empty() {
            vec![
                Line::styled("No projects yet.", dim().italic()),
                Line::raw(""),
                Line::from(vec![
                    Span::raw("n").bold(),
                    Span::styled(" create one", dim()),
                ]),
            ]
        } else {
            vec![
                Line::styled("No project open.", dim().italic()),
                Line::raw(""),
                Line::from(vec![
                    Span::raw("p").bold(),
                    Span::styled(" open one", dim()),
                ]),
            ]
        };
        frame.render_widget(Paragraph::new(text), list_area);
        return;
    };

    if project.requests.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::styled("No requests yet.", dim().italic())),
            list_area,
        );
        return;
    }

    let visible = state.visible_requests();
    if visible.is_empty() {
        let query = state.list_filter.as_ref().map_or("", |f| f.query.as_str());
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(format!("No requests match /{query}"), dim().italic()),
                Line::raw(""),
                Line::styled("Esc clears the search", dim()),
            ]),
            list_area,
        );
        return;
    }
    let items: Vec<ListItem> = visible
        .iter()
        .map(|&i| item(state, &project.requests[i]))
        .collect();
    let selected = visible.iter().position(|&i| i == state.selected);
    let list = List::new(items).highlight_style(theme::selected(focused));
    let mut list_state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, list_area, &mut list_state);
}

fn item(state: &AppState, slot: &RequestSlot) -> ListItem<'static> {
    let line = match slot {
        RequestSlot::Ok { name, spec, .. } => {
            let spec = state.spec_of(name).unwrap_or(spec);
            let mut spans = vec![
                Span::styled(
                    format!("{:<BADGE$}", spec.method.as_str()),
                    theme::method(spec.method),
                ),
                Span::raw(name.clone()),
            ];
            if state.is_modified(name) {
                spans.push(Span::styled(" ●", theme::warn()));
            }
            // In flight: a spinner. Otherwise the last result, if any.
            if state.runs.active.contains_key(name) {
                spans.push(Span::styled(
                    format!(" {}", super::response::spinner(state)),
                    theme::info(),
                ));
            } else if let Some(record) = state.runs.latest(name) {
                spans.push(match &record.outcome {
                    Ok(resp) => {
                        Span::styled(format!(" {}", resp.status), theme::status(resp.status))
                    }
                    Err(_) => Span::styled(" ✗", theme::error()),
                });
            }
            Line::from(spans)
        }
        RequestSlot::Invalid { name, .. } => Line::from(vec![
            Span::styled(format!("{:<BADGE$}", "⚠"), theme::warn()),
            Span::styled(name.clone(), theme::warn()),
        ]),
    };
    ListItem::new(line)
}
