//! Filtering the request list (`/` in the list).

use crate::action::Action;
use crate::state::{AppState, Level, ListFilter};

/// `/` in the request list: opens the filter prompt in the status bar.
pub(super) fn start(state: &mut AppState) {
    if state.project.as_ref().is_none_or(|p| p.requests.is_empty()) {
        state.set_status(Level::Info, "No requests to search");
        return;
    }
    let query = state
        .list_filter
        .take()
        .map(|f| f.query)
        .unwrap_or_default();
    state.list_filter = Some(ListFilter {
        query,
        editing: true,
    });
}

/// Keys while the prompt is open. Returns false for keys it doesn't handle.
pub(super) fn apply(state: &mut AppState, action: Action) -> bool {
    let Some(filter) = &mut state.list_filter else {
        return false;
    };
    match action {
        Action::Confirm => {
            filter.editing = false;
            if filter.query.trim().is_empty() {
                state.list_filter = None;
            }
        }
        Action::Cancel => {
            state.list_filter = None;
        }
        Action::DeleteChar => {
            filter.query.pop();
            follow(state);
        }
        Action::Up | Action::Down => super::move_selection(state, action),
        _ => return false,
    }
    true
}

/// Typed or pasted text narrows the list; the selection moves to a match.
pub(super) fn type_text(state: &mut AppState, text: &str) {
    if let Some(filter) = &mut state.list_filter {
        filter
            .query
            .extend(text.chars().filter(|c| !c.is_control()));
        follow(state);
    }
}

/// `Esc` in the list clears the filter. Returns false if there was none.
pub(super) fn clear(state: &mut AppState) -> bool {
    state.list_filter.take().is_some()
}

/// Keeps the selection on a visible request.
fn follow(state: &mut AppState) {
    let visible = state.visible_requests();
    if !visible.contains(&state.selected)
        && let Some(&first) = visible.first()
    {
        state.selected = first;
        state.search = None;
        state.show_default_view();
    }
}
