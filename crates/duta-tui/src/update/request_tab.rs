//! The editable Request tab: query, headers, body, captures and settings.
//!
//! Every change goes into the selected request's draft, like URL and method edits,
//! so `r` runs it, `Ctrl+S` saves it and `u` reverts it.

use duta_core::capture::parse_capture;
use duta_core::model::{Body, RequestSpec, Scalar};
use duta_core::vars::{Template, is_identifier};
use indexmap::IndexMap;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui_textarea::TextArea;

use super::edit::{draft_mut, line_key, not_editable};
use crate::action::Action;
use crate::state::{
    AppState, BodyEdit, Level, LineEdit, MainTab, ReqRow, RowEdit, Section, Setting, VarField,
    request_rows,
};

/// Rows moved by PgUp / PgDn.
const PAGE: usize = 10;

fn rows(state: &AppState) -> Vec<ReqRow> {
    state.selected_spec().map(request_rows).unwrap_or_default()
}

pub(super) fn selected_row(state: &AppState) -> Option<ReqRow> {
    rows(state).get(state.req_cursor).copied()
}

/// Moves the cursor (`j`/`k`, `g`/`G`, PgUp/PgDn) and keeps it on screen.
pub(super) fn move_cursor(state: &mut AppState, action: Action) {
    let n = rows(state).len();
    if n == 0 {
        return;
    }
    let c = state.req_cursor.min(n - 1);
    state.req_cursor = match action {
        Action::Up => c.saturating_sub(1),
        Action::Down => (c + 1).min(n - 1),
        Action::PageUp => c.saturating_sub(PAGE),
        Action::PageDown => (c + PAGE).min(n - 1),
        Action::Top => 0,
        Action::Bottom => n - 1,
        _ => c,
    };
    reveal(state);
}

/// Scrolls so that the cursor row is visible.
pub(super) fn reveal(state: &mut AppState) {
    let starts = crate::view::request_row_lines(state);
    let Some(&start) = starts.get(state.req_cursor) else {
        return;
    };
    let total = crate::view::main_line_count(state);
    let end = starts.get(state.req_cursor + 1).copied().unwrap_or(total);
    let top = state.main_scroll as usize;
    state.main_scroll = match state.pane_height() {
        Some(_) if start < top => start.saturating_sub(1),
        Some(h) if end > top + h => end.saturating_sub(h).min(start),
        Some(_) => top,
        None => start.saturating_sub(2),
    } as u16;
}

/// The current entries of a section, as (key, value) text.
fn entries(spec: &RequestSpec, section: Section) -> Vec<(String, String)> {
    let scalars = |m: &IndexMap<String, Scalar>| {
        m.iter()
            .map(|(k, v)| (k.clone(), v.0.clone()))
            .collect::<Vec<_>>()
    };
    match section {
        Section::Query => scalars(&spec.query),
        Section::Headers => scalars(&spec.headers),
        Section::Form => match &spec.body {
            Some(Body::Form(f)) => scalars(f),
            _ => vec![],
        },
        Section::Capture => spec
            .capture
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    }
}

fn setting_value(spec: &RequestSpec, s: Setting) -> String {
    match s {
        Setting::Description => spec.description.clone().unwrap_or_default(),
        Setting::Timeout => spec.timeout_ms.map(|t| t.to_string()).unwrap_or_default(),
    }
}

/// `Enter` / `e`.
pub(super) fn edit_row(state: &mut AppState) {
    if not_editable(state) {
        return;
    }
    let (Some(row), Some(spec)) = (selected_row(state), state.selected_spec().cloned()) else {
        return;
    };
    match row {
        ReqRow::Item(section, i) => {
            let Some((k, v)) = entries(&spec, section).into_iter().nth(i) else {
                return;
            };
            state.row_edit = Some(RowEdit {
                row,
                key: LineEdit::new(&k),
                value: LineEdit::new(&v),
                field: VarField::Value,
                error: None,
                pick: None,
            });
        }
        ReqRow::Add(section) => add_row(state, Some(section)),
        ReqRow::BodyKind => cycle_body_kind(state),
        ReqRow::BodyText => open_body_editor(state),
        ReqRow::Setting(s) => {
            state.row_edit = Some(RowEdit {
                row,
                key: LineEdit::default(),
                value: LineEdit::new(&setting_value(&spec, s)),
                field: VarField::Value,
                error: None,
                pick: None,
            });
        }
    }
}

/// The section the cursor is in, for `a`.
fn current_section(row: ReqRow, spec: &RequestSpec) -> Option<Section> {
    match row {
        ReqRow::Item(s, _) | ReqRow::Add(s) => Some(s),
        ReqRow::BodyKind | ReqRow::BodyText => {
            matches!(spec.body, Some(Body::Form(_))).then_some(Section::Form)
        }
        ReqRow::Setting(_) => None,
    }
}

/// `a`: a new entry in the current section, typed in place on its `+ add` row.
pub(super) fn add_row(state: &mut AppState, section: Option<Section>) {
    if not_editable(state) {
        return;
    }
    let (Some(row), Some(spec)) = (selected_row(state), state.selected_spec()) else {
        return;
    };
    let Some(section) = section.or_else(|| current_section(row, spec)) else {
        state.set_status(
            Level::Info,
            "a adds query parameters, headers, form fields and captures: move to one of those",
        );
        return;
    };
    let rows = request_rows(spec);
    if let Some(i) = rows.iter().position(|r| *r == ReqRow::Add(section)) {
        state.req_cursor = i;
    }
    state.row_edit = Some(RowEdit {
        row: ReqRow::Add(section),
        key: LineEdit::default(),
        value: LineEdit::default(),
        field: VarField::Name,
        error: None,
        pick: None,
    });
    reveal(state);
}

/// Keys while a row is being edited. Returns false for keys it doesn't handle.
/// Headers the request already has, other than the one being edited.
fn other_headers(state: &AppState, edit: &RowEdit) -> Vec<String> {
    let editing = match edit.row {
        ReqRow::Item(Section::Headers, i) => Some(i),
        _ => None,
    };
    state
        .selected_spec()
        .map(|s| {
            s.headers
                .keys()
                .enumerate()
                .filter(|(i, _)| Some(*i) != editing)
                .map(|(_, k)| k.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// The suggestions for the row being edited (header names and values).
pub fn suggestions(state: &AppState) -> Vec<&'static str> {
    match &state.row_edit {
        Some(edit) => crate::suggest::for_row(edit, &other_headers(state, edit)),
        None => vec![],
    }
}

pub(super) fn row_action(state: &mut AppState, action: Action) -> bool {
    let options = suggestions(state);
    let Some(mut edit) = state.row_edit.take() else {
        return false;
    };
    // Suggestions: ↓/↑ highlight one; Tab or Enter takes it (Tab takes the
    // first one when none is highlighted) and moves on to the value.
    if !options.is_empty() {
        let take = match action {
            Action::Down => {
                edit.pick = Some(edit.pick.map_or(0, |p| (p + 1).min(options.len() - 1)));
                None
            }
            Action::Up => {
                edit.pick = edit.pick.and_then(|p| p.checked_sub(1));
                None
            }
            // Without a highlight, Tab picks the first name; on a value it keeps
            // meaning "back to the name".
            Action::FocusNext if edit.field == VarField::Name => Some(edit.pick.unwrap_or(0)),
            Action::FocusNext => edit.pick,
            Action::Confirm => edit.pick,
            _ => None,
        };
        if matches!(action, Action::Down | Action::Up) {
            state.row_edit = Some(edit);
            return true;
        }
        if let Some(i) = take {
            *edit.active() = LineEdit::new(options[i.min(options.len() - 1)]);
            edit.pick = None;
            edit.field = VarField::Value;
            state.row_edit = Some(edit);
            return true;
        }
    }
    edit.pick = None;
    match action {
        Action::Cancel => return true,
        // No suggestions: ↓/↑ do nothing (and don't end the edit).
        Action::Down | Action::Up => {}
        Action::FocusNext | Action::FocusPrev if edit.has_key() => {
            edit.field = match edit.field {
                VarField::Name => VarField::Value,
                VarField::Value => VarField::Name,
            };
        }
        Action::Confirm => {
            if edit.has_key() && edit.field == VarField::Name && matches!(edit.row, ReqRow::Add(_))
            {
                edit.field = VarField::Value; // Enter on a new name moves to the value
            } else {
                match commit_row(state, &edit) {
                    Ok(()) => {
                        reveal(state);
                        return true;
                    }
                    Err(e) => edit.error = Some(e),
                }
            }
        }
        _ => {
            state.row_edit = Some(edit);
            return false;
        }
    }
    state.row_edit = Some(edit);
    true
}

/// Typing, arrows and paste in the field being edited.
pub(super) fn row_key(state: &mut AppState, key: &KeyEvent) -> bool {
    let Some(edit) = &mut state.row_edit else {
        return false;
    };
    let handled = line_key(edit.active(), key);
    if handled {
        edit.error = None;
        edit.pick = None; // the list changes as you type
    }
    handled
}

pub(super) fn row_paste(state: &mut AppState, text: &str) {
    if let Some(edit) = &mut state.row_edit {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        edit.active().insert(&clean);
        edit.error = None;
    }
}

/// `(key, value)` must be a valid entry for `section`.
fn check(section: Section, key: &str, value: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("enter a name".into());
    }
    if let Err(e) = Template::parse(key) {
        return Err(format!("name: {e}"));
    }
    match section {
        Section::Capture => {
            if !is_identifier(key) {
                return Err("variable names use letters, digits, '_', '.' and '-'".into());
            }
            parse_capture(value).map_err(|e| e.to_string())?;
        }
        Section::Headers if !key.contains("{{") => {
            let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
            if !key.chars().all(token) {
                return Err(format!("{key:?} is not a valid header name"));
            }
            Template::parse(value).map_err(|e| format!("value: {e}"))?;
        }
        _ => {
            Template::parse(value).map_err(|e| format!("value: {e}"))?;
        }
    }
    Ok(())
}

/// Inserts or replaces an entry, keeping its position when renamed.
fn put<V>(
    map: &mut IndexMap<String, V>,
    old: Option<usize>,
    key: String,
    value: V,
) -> Result<(), String> {
    if let Some((i, _, _)) = map.get_full(&key)
        && Some(i) != old
    {
        return Err(format!("{key:?} already exists"));
    }
    match old {
        Some(i) if i < map.len() => {
            map.shift_remove_index(i);
            map.shift_insert(i, key, value);
        }
        _ => {
            map.insert(key, value);
        }
    }
    Ok(())
}

fn commit_row(state: &mut AppState, edit: &RowEdit) -> Result<(), String> {
    let key = edit.key.text.trim().to_owned();
    let value = edit.value.text.clone();
    let Some(draft) = draft_mut(state) else {
        return Err("no request selected".into());
    };
    let (section, old) = match edit.row {
        ReqRow::Item(s, i) => (s, Some(i)),
        ReqRow::Add(s) => (s, None),
        ReqRow::Setting(Setting::Description) => {
            let v = value.trim();
            draft.description = (!v.is_empty()).then(|| v.to_owned());
            changed(state);
            return Ok(());
        }
        ReqRow::Setting(Setting::Timeout) => {
            let v = value.trim();
            draft.timeout_ms = if v.is_empty() {
                None
            } else {
                match v.parse::<u64>() {
                    Ok(ms) if ms > 0 => Some(ms),
                    _ => return Err("a number of milliseconds, or empty for the default".into()),
                }
            };
            changed(state);
            return Ok(());
        }
        ReqRow::BodyKind | ReqRow::BodyText => return Ok(()),
    };
    check(section, &key, &value)?;
    match section {
        Section::Query => put(&mut draft.query, old, key, Scalar(value))?,
        Section::Headers => put(&mut draft.headers, old, key, Scalar(value))?,
        Section::Capture => put(&mut draft.capture, old, key, value.trim().to_owned())?,
        Section::Form => {
            if !matches!(draft.body, Some(Body::Form(_))) {
                draft.body = Some(Body::Form(IndexMap::new()));
            }
            if let Some(Body::Form(form)) = &mut draft.body {
                put(form, old, key, Scalar(value))?;
            }
        }
    }
    // A new entry: the cursor follows it.
    if old.is_none()
        && let Some(spec) = state.selected_spec()
    {
        let n = entries(spec, section).len();
        if let Some(i) = request_rows(spec)
            .iter()
            .position(|r| *r == ReqRow::Item(section, n - 1))
        {
            state.req_cursor = i;
        }
    }
    changed(state);
    Ok(())
}

fn changed(state: &mut AppState) {
    if let Some(name) = state.selected_name().map(str::to_owned) {
        state.set_status(Level::Info, format!("{name} changed · s saves, u reverts"));
    }
}

/// `d`: removes the entry (or clears a setting, or removes the body).
pub(super) fn remove_row(state: &mut AppState) {
    if not_editable(state) {
        return;
    }
    let Some(row) = selected_row(state) else {
        return;
    };
    let Some(draft) = draft_mut(state) else {
        return;
    };
    match row {
        ReqRow::Item(section, i) => match section {
            Section::Query => {
                draft.query.shift_remove_index(i);
            }
            Section::Headers => {
                draft.headers.shift_remove_index(i);
            }
            Section::Capture => {
                draft.capture.shift_remove_index(i);
            }
            Section::Form => {
                if let Some(Body::Form(form)) = &mut draft.body {
                    form.shift_remove_index(i);
                }
            }
        },
        ReqRow::BodyKind | ReqRow::BodyText => draft.body = None,
        ReqRow::Setting(Setting::Description) => draft.description = None,
        ReqRow::Setting(Setting::Timeout) => draft.timeout_ms = None,
        ReqRow::Add(_) => return,
    }
    let n = rows(state).len();
    state.req_cursor = state.req_cursor.min(n.saturating_sub(1));
    changed(state);
}

/// `t` (or `Enter` on the body type): none → json → text → form → none.
pub(super) fn cycle_body_kind(state: &mut AppState) {
    if not_editable(state) {
        return;
    }
    let Some(draft) = draft_mut(state) else {
        return;
    };
    let (next, dropped) = match draft.body.take() {
        None => (Some(Body::Json(serde_json::json!({}))), false),
        Some(Body::Json(v)) => (
            Some(Body::Text(
                serde_json::to_string_pretty(&v).unwrap_or_default(),
            )),
            false,
        ),
        Some(Body::Text(t)) => (Some(Body::Form(IndexMap::new())), !t.trim().is_empty()),
        Some(Body::Form(f)) => (None, !f.is_empty()),
    };
    let kind = next.as_ref().map_or("none", Body::kind);
    draft.body = next;
    if let Some(i) = rows(state).iter().position(|r| *r == ReqRow::BodyKind) {
        state.req_cursor = i;
    }
    let note = if dropped {
        " (the previous body was dropped; u reverts all unsaved changes)"
    } else {
        ""
    };
    state.set_status(Level::Info, format!("Body: {kind}{note}"));
}

/// `Enter` on the body: the multi-line editor fills the pane.
fn open_body_editor(state: &mut AppState) {
    let Some(spec) = state.selected_spec() else {
        return;
    };
    let (text, json) = match &spec.body {
        Some(Body::Json(v)) => (serde_json::to_string_pretty(v).unwrap_or_default(), true),
        Some(Body::Text(t)) => (t.clone(), false),
        _ => return,
    };
    let mut area = TextArea::new(text.lines().map(str::to_owned).collect());
    area.set_tab_length(2);
    area.set_hard_tab_indent(false);
    area.set_cursor_line_style(ratatui::style::Style::new());
    area.set_line_number_style(crate::view::line_number_style());
    state.body_edit = Some(BodyEdit {
        area,
        json,
        error: None,
        discard_armed: false,
    });
}

/// Applies the editor's text to the draft. Fails (and keeps the editor open) on
/// invalid JSON.
pub(super) fn commit_body(state: &mut AppState) -> Result<(), String> {
    let Some(edit) = &mut state.body_edit else {
        return Ok(());
    };
    let text = edit.area.lines().join("\n");
    let body = if edit.json {
        if text.trim().is_empty() {
            None
        } else {
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) => Some(Body::Json(v)),
                Err(e) => {
                    let msg = format!(
                        "body: invalid JSON at line {}, column {}: {}",
                        e.line(),
                        e.column(),
                        e.to_string().split(" at line").next().unwrap_or_default()
                    );
                    edit.error = Some(msg.clone());
                    return Err(msg);
                }
            }
        }
    } else {
        Some(Body::Text(text))
    };
    state.body_edit = None;
    if let Some(draft) = draft_mut(state)
        && draft.body != body
    {
        draft.body = body;
        changed(state);
    }
    Ok(())
}

/// `Esc` in the body editor: apply, or on an error warn once, then discard.
pub(super) fn close_body_editor(state: &mut AppState) {
    if state.body_edit.as_ref().is_some_and(|e| e.discard_armed) {
        state.body_edit = None;
        state.set_status(Level::Warn, "Body edits discarded");
        return;
    }
    if let Err(msg) = commit_body(state) {
        if let Some(edit) = &mut state.body_edit {
            edit.discard_armed = true;
        }
        state.set_status(
            Level::Error,
            format!("{msg} · Esc again discards your edits"),
        );
    }
}

/// Every other key goes to the editor.
pub(super) fn body_key(state: &mut AppState, key: KeyEvent) -> bool {
    let Some(edit) = &mut state.body_edit else {
        return false;
    };
    if key.code == KeyCode::Esc {
        return false;
    }
    edit.area.input(key);
    edit.error = None;
    edit.discard_armed = false;
    true
}

pub(super) fn body_paste(state: &mut AppState, text: &str) {
    if let Some(edit) = &mut state.body_edit {
        edit.area
            .insert_str(text.replace("\r\n", "\n").replace('\r', "\n"));
        edit.error = None;
        edit.discard_armed = false;
    }
}

/// Whether the Request tab's own keys apply.
pub(super) fn active(state: &AppState) -> bool {
    state.main_tab == MainTab::Request
}
