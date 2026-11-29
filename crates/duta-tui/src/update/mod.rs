//! `update`: applies an [`Event`] to the [`AppState`] and returns the [`Effect`]s
//! to run. It performs no I/O, which keeps it unit-testable.

mod edit;
pub(crate) use edit::full_url;
pub use request_tab::suggestions;
mod filter;
mod form;
mod modal;
mod project_form;
mod request_tab;
mod search;
mod send;
mod vars;

use std::path::PathBuf;

use duta_core::StoreError;
use duta_core::model::{Project, ProjectRef};
use ratatui::crossterm::event::{Event as CtEvent, KeyEvent, KeyEventKind};

use crate::action::Action;
use crate::effect::Effect;
use crate::event::Event;
use crate::keymap;
use crate::state::{AppState, Focus, Level, MainTab, Modal, Pending};

/// Lines scrolled by PgUp / PgDn.
const PAGE: u16 = 10;

pub fn update(state: &mut AppState, event: Event) -> Vec<Effect> {
    match event {
        Event::Term(CtEvent::Key(key)) if key.kind == KeyEventKind::Press => {
            state.dirty = true;
            on_key(state, key)
        }
        Event::Term(CtEvent::Paste(text)) => {
            state.dirty = true;
            if matches!(state.modal, Some(Modal::RequestForm(_))) {
                form::paste(state, &text);
            } else if matches!(state.modal, Some(Modal::ProjectForm(_))) {
                project_form::paste(state, &text);
            } else if state.modal.is_none() && state.body_edit.is_some() {
                request_tab::body_paste(state, &text);
            } else if state.modal.is_none() && state.url_edit.is_some() {
                edit::url_paste(state, &text);
            } else if state.modal.is_none() && state.row_edit.is_some() {
                request_tab::row_paste(state, &text);
            } else if state.modal.is_none() && state.list_filter.as_ref().is_some_and(|f| f.editing)
            {
                filter::type_text(state, &text);
            } else if state.modal.is_none() && state.search.as_ref().is_some_and(|s| s.editing) {
                search::type_text(state, &text);
            } else {
                modal::type_text(state, &text);
            }
            vec![]
        }
        Event::Term(CtEvent::Resize(w, h)) => {
            state.size = (w, h);
            state.dirty = true;
            vec![]
        }
        Event::Term(_) => vec![],
        // Ticks redraw only while a request is in flight (spinner and timer).
        Event::Tick => {
            if !state.runs.active.is_empty() {
                state.now = std::time::Instant::now();
                state.ticks = state.ticks.wrapping_add(1);
                state.dirty = true;
            }
            vec![]
        }
        Event::Http {
            run,
            request,
            result,
        } => {
            state.dirty = true;
            send::on_result(state, run, request, result)
        }
        Event::ProjectLoaded { dir, result } => {
            state.dirty = true;
            on_project_loaded(state, dir, result)
        }
        Event::ProjectImported(result) => {
            state.dirty = true;
            project_form::on_imported(state, result)
        }
        Event::ProjectCreated(result) => {
            state.dirty = true;
            on_project_created(state, result)
        }
        Event::EnvCreated { name, result } => {
            state.dirty = true;
            on_env_created(state, name, result)
        }
        Event::RequestCreated { name, result } => {
            state.dirty = true;
            edit::on_request_created(state, name, result)
        }
        Event::RequestDeleted { name, result } => {
            state.dirty = true;
            form::on_deleted(state, name, result)
        }
        Event::RequestRenamed { old, new, result } => {
            state.dirty = true;
            form::on_renamed(state, old, new, result)
        }
        Event::Saved { name, spec, result } => {
            state.dirty = true;
            edit::on_saved(state, name, *spec, result)
        }
        Event::VariableSaved {
            name,
            removed,
            result,
        } => {
            state.dirty = true;
            vars::on_saved(state, name, removed, result)
        }
        Event::Copied { bytes, result } => {
            state.dirty = true;
            send::on_copied(state, bytes, result);
            vec![]
        }
        Event::EditorClosed { result, .. } => {
            state.dirty = true;
            edit::on_editor_closed(state, result)
        }
    }
}

fn on_key(state: &mut AppState, key: KeyEvent) -> Vec<Effect> {
    match keymap::map(state, &key) {
        Some(Action::Quit) => quit(state),
        Some(action) => apply(state, action),
        None if form::key(state, &key) => vec![],
        None if project_form::key(state, &key) => vec![],
        None if state.modal.is_none() && request_tab::body_key(state, key) => vec![],
        None if state.modal.is_none() && request_tab::row_key(state, &key) => vec![],
        None if state.modal.is_none() && edit::url_key(state, &key) => vec![],
        None if state.modal.is_none() && state.list_filter.as_ref().is_some_and(|f| f.editing) => {
            if let ratatui::crossterm::event::KeyCode::Char(c) = key.code
                && !key.modifiers.intersects(
                    ratatui::crossterm::event::KeyModifiers::CONTROL
                        | ratatui::crossterm::event::KeyModifiers::ALT,
                )
            {
                filter::type_text(state, &c.to_string());
            }
            vec![]
        }
        None if state.modal.is_none() && state.search.as_ref().is_some_and(|s| s.editing) => {
            if let ratatui::crossterm::event::KeyCode::Char(c) = key.code
                && !key.modifiers.intersects(
                    ratatui::crossterm::event::KeyModifiers::CONTROL
                        | ratatui::crossterm::event::KeyModifiers::ALT,
                )
            {
                search::type_text(state, &c.to_string());
            }
            vec![]
        }
        None => {
            modal::type_key(state, &key);
            vec![]
        }
    }
}

/// Applies a semantic action. Keys reach this through the keymap. Later, AI tool
/// calls will too.
pub fn apply(state: &mut AppState, action: Action) -> Vec<Effect> {
    if state.url_edit.is_some() {
        match action {
            // Save keeps editing; running ends it (focus moves to the response).
            Action::Save => {}
            Action::Send => {
                state.url_edit = None;
            }
            Action::StopEdit => {
                edit::stop_url_edit(state);
                return vec![];
            }
            _ => edit::stop_url_edit(state),
        }
    }
    if state.modal.is_none()
        && state.search.as_ref().is_some_and(|s| s.editing)
        && search::apply(state, action)
    {
        return vec![];
    }
    if state.modal.is_none()
        && state.list_filter.as_ref().is_some_and(|f| f.editing)
        && filter::apply(state, action)
    {
        return vec![];
    }
    if state.modal.is_none() && state.body_edit.is_some() {
        if action == Action::StopEdit {
            request_tab::close_body_editor(state);
            return vec![];
        }
        // Anything else (send, save, pickers…) applies the body first.
        if let Err(msg) = request_tab::commit_body(state) {
            state.set_status(Level::Error, msg);
            return vec![];
        }
    }
    if state.modal.is_none() && state.row_edit.is_some() {
        if matches!(action, Action::Send | Action::Save) {
            // Apply the row being typed, so it is sent / saved too. If it can't be
            // applied yet, it stays open and nothing is sent.
            request_tab::row_action(state, Action::Confirm);
            if let Some(edit) = &state.row_edit {
                let msg = edit
                    .error
                    .clone()
                    .unwrap_or_else(|| "Finish the row you are editing first (Enter)".into());
                state.set_status(Level::Error, msg);
                return vec![];
            }
        } else if request_tab::row_action(state, action) {
            return vec![];
        } else {
            state.row_edit = None;
        }
    }
    if state.modal.is_none() {
        match action {
            Action::Send => return send::send(state),
            Action::Save => return edit::save(state),
            _ => {}
        }
    }
    if state.modal.is_some() {
        return modal::apply(state, action);
    }
    match action {
        Action::Quit => return vec![Effect::Quit],
        Action::Help => state.modal = Some(Modal::Help { scroll: 0 }),
        Action::OpenPicker(kind) => modal::open_picker(state, kind),
        Action::NewProject => modal::open_new_project(state),
        Action::FocusNext | Action::FocusPrev => {
            state.focus = match state.focus {
                Focus::Sidebar => Focus::Main,
                Focus::Main => Focus::Sidebar,
            }
        }
        Action::Select => state.focus = Focus::Main,
        Action::ToggleView => {
            state.main_tab = match state.main_tab {
                MainTab::Response => MainTab::Request,
                MainTab::Request => MainTab::Response,
            };
            state.main_scroll = 0;
            state.zoom = false;
        }
        Action::Up
        | Action::Down
        | Action::PageUp
        | Action::PageDown
        | Action::Top
        | Action::Bottom => match state.focus {
            Focus::Sidebar => move_selection(state, action),
            Focus::Main if request_tab::active(state) => request_tab::move_cursor(state, action),
            Focus::Main => scroll_main(state, action),
        },
        Action::EditRow => request_tab::edit_row(state),
        Action::AddRow => request_tab::add_row(state, None),
        Action::CycleBodyKind => request_tab::cycle_body_kind(state),
        Action::Remove if state.focus == Focus::Main && request_tab::active(state) => {
            request_tab::remove_row(state)
        }
        Action::CancelRun => return send::cancel(state),
        Action::OpenVariables => vars::open(state),
        Action::AddRequest => form::open_new(state),
        Action::EditRequest => return form::open_edit(state),
        Action::DeleteRequest => form::ask_delete(state),
        Action::DuplicateRequest => form::open_duplicate(state),
        Action::EditUrl => edit::start_url_edit(state),
        Action::Revert => edit::revert(state),
        Action::OpenEditor => return edit::open_editor(state),
        Action::ToggleZoom => send::toggle_zoom(state),
        Action::StartSearch => search::start(state),
        // `n` is "next match" while searching, otherwise environments.
        Action::SearchNext if state.search.is_none() => {
            modal::open_picker(state, crate::state::PickerKind::Env)
        }
        Action::SearchNext => search::step(state, true),
        Action::SearchPrev => search::step(state, false),
        Action::ToggleTable => search::toggle_table(state),
        Action::ScrollLeft => search::scroll_x(state, false),
        Action::ScrollRight => search::scroll_x(state, true),
        Action::Back => match state.focus {
            Focus::Sidebar => {
                filter::clear(state);
            }
            Focus::Main => {
                if !search::clear(state) {
                    state.focus = Focus::Sidebar;
                }
            }
        },
        Action::StartFilter => filter::start(state),
        Action::Copy => return send::copy_body(state),
        Action::ToggleHeaders => {
            state.show_headers = !state.show_headers;
            state.main_scroll = 0;
        }
        Action::Send
        | Action::Save
        | Action::StopEdit
        | Action::DiscardAndQuit
        | Action::Remove
        | Action::Confirm
        | Action::Cancel
        | Action::Create
        | Action::DeleteChar => {}
    }
    vec![]
}

/// `q` / `Ctrl+C`. With unsaved changes, asks first: save all, discard, or go
/// back. `Ctrl+C` at that prompt quits without saving.
fn quit(state: &mut AppState) -> Vec<Effect> {
    if matches!(state.modal, Some(Modal::ConfirmQuit { .. })) {
        return vec![Effect::Quit];
    }
    // Apply an open body editor first, so its text counts as a change.
    if state.body_edit.is_some() && request_tab::commit_body(state).is_err() {
        state.body_edit = None;
    }
    state.row_edit = None;
    state.url_edit = None;
    let names = state.modified();
    if names.is_empty() {
        return vec![Effect::Quit];
    }
    state.modal = Some(Modal::ConfirmQuit { names });
    vec![]
}

/// "Save all and quit": validates every changed request, saves them all, and quits
/// once the last save succeeds (see `edit::on_saved`).
pub(super) fn save_all_and_quit(state: &mut AppState, names: Vec<String>) -> Vec<Effect> {
    let mut effects = Vec::new();
    for name in &names {
        let (Some(spec), Some(slot)) = (
            state.drafts.get(name),
            state
                .project
                .as_ref()
                .and_then(|p| p.requests.iter().find(|r| r.name() == name)),
        ) else {
            continue;
        };
        if let Some(problem) = spec.validate().first() {
            state.set_status(
                Level::Error,
                format!("Can't save {name}: {problem} · fix it, or quit and discard"),
            );
            return vec![];
        }
        effects.push(Effect::SaveRequest {
            name: name.clone(),
            file: slot.file().to_path_buf(),
            spec: Box::new(spec.clone()),
        });
    }
    if effects.is_empty() {
        return vec![Effect::Quit];
    }
    state.quitting = Some(names.into_iter().collect());
    state.set_status(Level::Info, "Saving before quitting…");
    effects
}

/// Moves the selection among the requests the list shows (all, or the filtered
/// ones).
pub(super) fn move_selection(state: &mut AppState, action: Action) {
    let visible = state.visible_requests();
    if visible.is_empty() {
        return;
    }
    let pos = visible
        .iter()
        .position(|&i| i == state.selected)
        .unwrap_or(0);
    let last = visible.len() - 1;
    let next = visible[match action {
        Action::Up => pos.saturating_sub(1),
        Action::Down => (pos + 1).min(last),
        Action::Top => 0,
        Action::Bottom => last,
        _ => pos,
    }];
    if next != state.selected {
        state.selected = next;
        state.main_scroll = 0;
        state.table_x = 0;
        state.search = None; // matches belong to the old response
        state.show_default_view();
    }
}

fn scroll_main(state: &mut AppState, action: Action) {
    let max = crate::view::main_line_count(state).saturating_sub(1) as u16;
    let s = state.main_scroll;
    state.main_scroll = match action {
        Action::Up => s.saturating_sub(1),
        Action::Down => s.saturating_add(1),
        Action::PageUp => s.saturating_sub(PAGE),
        Action::PageDown => s.saturating_add(PAGE),
        Action::Top => 0,
        Action::Bottom => max,
        _ => s,
    }
    .min(max);
}

/// Starts loading `dir`. When it finishes, `pending` decides what gets reselected.
pub(crate) fn load_project(state: &mut AppState, dir: PathBuf, pending: Pending) -> Vec<Effect> {
    state.loading = Some(dir.clone());
    state.pending = pending;
    vec![Effect::LoadProject(dir)]
}

fn on_project_loaded(
    state: &mut AppState,
    dir: PathBuf,
    result: Result<Box<Project>, StoreError>,
) -> Vec<Effect> {
    if state.loading.as_ref() != Some(&dir) {
        return vec![]; // superseded by a later load
    }
    state.loading = None;
    let pending = std::mem::take(&mut state.pending);
    let mut effects = vec![];
    match result {
        Ok(project) => {
            let name = project.display_name().to_owned();
            let warnings = project.warnings.clone();
            let same_project = state.project.as_ref().is_some_and(|p| p.dir == project.dir);
            if !same_project {
                // Runs and captures belong to the old project.
                state.focus = Focus::Sidebar;
                effects = send::cancel_all(state);
                state.runs = Default::default();
                state.runtime.clear();
                state.drafts.clear();
                state.zoom = false;
                state.list_filter = None;
                state.main_tab = MainTab::Request;
            }
            state.install_project(*project, pending.env.as_deref(), pending.request.as_deref());
            let verb = if same_project { "Reloaded" } else { "Opened" };
            match warnings.as_slice() {
                [] => state.set_status(Level::Ok, format!("{verb} {name}")),
                [only] => state.set_status(Level::Warn, format!("{verb} {name} · {only}")),
                [first, rest @ ..] => state.set_status(
                    Level::Warn,
                    format!("{verb} {name} · {first} (+{} more warnings)", rest.len()),
                ),
            }
            if let Some((level, text)) = pending.status
                && warnings.is_empty()
            {
                state.set_status(level, text);
            }
            vars::refresh_open(state);
        }
        Err(e) => state.set_status(Level::Error, format!("Could not open project: {e}")),
    }
    effects
}

fn on_project_created(state: &mut AppState, result: Result<ProjectRef, StoreError>) -> Vec<Effect> {
    match result {
        Ok(project) => {
            if state.workspace.find(&project.name).is_none() {
                state.workspace.projects.push(project.clone());
                state.workspace.projects.sort();
            }
            state.set_status(Level::Info, format!("Created {}; opening…", project.name));
            load_project(state, project.dir, Pending::default())
        }
        Err(e) => {
            state.set_status(Level::Error, format!("Could not create project: {e}"));
            vec![]
        }
    }
}

fn on_env_created(
    state: &mut AppState,
    name: String,
    result: Result<PathBuf, StoreError>,
) -> Vec<Effect> {
    match (result, &state.project) {
        (Ok(_), Some(project)) => {
            let dir = project.dir.clone();
            let request = state.selected_slot().map(|r| r.name().to_owned());
            state.set_status(Level::Ok, format!("Created environment {name}"));
            load_project(
                state,
                dir,
                Pending {
                    env: Some(name),
                    request,
                    ..Default::default()
                },
            )
        }
        (Ok(_), None) => vec![],
        (Err(e), _) => {
            state.set_status(Level::Error, format!("Could not create environment: {e}"));
            vec![]
        }
    }
}
