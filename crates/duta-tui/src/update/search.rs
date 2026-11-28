//! Searching the response pane (`/`, `n`, `N`) and the table view (`t`).

use crate::action::Action;
use crate::state::{AppState, Level, MainTab, Search, find_all};

/// Lines kept above a match when scrolling to it.
const CONTEXT: usize = 3;

/// `/`: opens the search prompt in the status bar.
pub(super) fn start(state: &mut AppState) {
    if state.main_tab != MainTab::Response {
        state.set_status(Level::Warn, "Search works in the response view");
        return;
    }
    state.search = Some(Search {
        editing: true,
        ..Default::default()
    });
}

/// Keys while the prompt is open. Returns false for keys it doesn't handle.
pub(super) fn apply(state: &mut AppState, action: Action) -> bool {
    let Some(search) = &mut state.search else {
        return false;
    };
    match action {
        Action::Confirm => {
            search.editing = false;
            if search.query.is_empty() {
                state.search = None;
            } else {
                report(state);
            }
        }
        Action::Cancel => state.search = None,
        Action::DeleteChar => {
            search.query.pop();
            jump_from_view(state);
        }
        _ => return false,
    }
    true
}

/// Typed or pasted text goes into the query; the view jumps to the first match.
pub(super) fn type_text(state: &mut AppState, text: &str) {
    if let Some(search) = &mut state.search {
        search
            .query
            .extend(text.chars().filter(|c| !c.is_control()));
        jump_from_view(state);
    }
}

/// `n` / `N`.
pub(super) fn step(state: &mut AppState, forward: bool) {
    let Some(search) = &state.search else {
        state.set_status(Level::Info, "No search yet: press / to search");
        return;
    };
    let from = search.current.unwrap_or((state.main_scroll as usize, 0));
    jump(state, from, forward, search.current.is_none());
    report(state);
}

/// Clears the search (`Esc` in the response pane). Returns false if none.
pub(super) fn clear(state: &mut AppState) -> bool {
    state.search.take().is_some()
}

/// The first match at or after the top of the view.
fn jump_from_view(state: &mut AppState) {
    jump(state, (state.main_scroll as usize, 0), true, true);
}

/// Moves to the next (or previous) match from `from`, wrapping around.
fn jump(state: &mut AppState, from: (usize, usize), forward: bool, inclusive: bool) {
    let Some(search) = &state.search else {
        return;
    };
    let (query, sensitive) = (search.query.clone(), search.case_sensitive());
    let matches: Vec<(usize, usize)> = crate::view::line_texts(state)
        .iter()
        .enumerate()
        .flat_map(|(line, text)| {
            find_all(text, &query, sensitive)
                .into_iter()
                .map(move |(start, _)| (line, start))
        })
        .collect();
    let Some(search) = &mut state.search else {
        return;
    };
    search.total = matches.len();
    if matches.is_empty() {
        search.current = None;
        search.position = 0;
        return;
    }
    let index = if forward {
        matches
            .iter()
            .position(|m| if inclusive { *m >= from } else { *m > from })
            .unwrap_or(0)
    } else {
        matches
            .iter()
            .rposition(|m| if inclusive { *m <= from } else { *m < from })
            .unwrap_or(matches.len() - 1)
    };
    let (line, col) = matches[index];
    search.current = Some((line, col));
    search.position = index + 1;
    // Scroll only if the match is off-screen (or the pane height is unknown).
    let top = state.main_scroll as usize;
    let visible = state
        .pane_height()
        .is_some_and(|h| line >= top && line < top + h);
    if !visible {
        state.main_scroll = line.saturating_sub(CONTEXT) as u16;
    }
}

fn report(state: &mut AppState) {
    let Some(search) = &state.search else {
        return;
    };
    let text = match search.total {
        0 => format!("No matches for {:?}", search.query),
        n => format!(
            "Match {} of {n} for {:?} · n next, N previous",
            search.position, search.query
        ),
    };
    let level = if search.total == 0 {
        Level::Warn
    } else {
        Level::Info
    };
    state.set_status(level, text);
}

/// `t`: the table view of a JSON response, or back.
pub(super) fn toggle_table(state: &mut AppState) {
    if state.main_tab != MainTab::Response {
        state.set_status(Level::Warn, "The table view is for responses");
        return;
    }
    if state.table_view {
        state.table_view = false;
        state.set_status(Level::Info, "JSON view");
    } else {
        let tabular = state
            .selected_name()
            .and_then(|n| state.runs.latest(n))
            .is_some_and(|r| r.table.is_some());
        if !tabular {
            state.set_status(
                Level::Warn,
                "The table view needs a JSON array or object response",
            );
            return;
        }
        state.table_view = true;
        state.set_status(
            Level::Info,
            "Table view · ←/→ scroll · y copies as TSV · t back",
        );
    }
    state.table_x = 0;
    state.main_scroll = 0;
    state.search = None;
}

/// `←` / `→` in the table view.
pub(super) fn scroll_x(state: &mut AppState, right: bool) {
    if !state.table_view {
        return;
    }
    state.table_x = if right {
        state.table_x.saturating_add(8)
    } else {
        state.table_x.saturating_sub(8)
    };
}
