//! The request form: name, method and URL, for a new request (`a`) or the
//! selected one (`e`).
//!
//! - A new request is written to `requests/<name>.yaml` straight away.
//! - For an existing one, method and URL changes go into its draft (`Ctrl+S`
//!   saves them, `u` reverts), and a new name renames the file at once.

use std::path::PathBuf;

use duta_core::StoreError;
use duta_core::model::{Method, RequestSlot};
use duta_core::store::validate_name;
use duta_core::vars::Template;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::edit::{draft_mut, full_url, line_key, new_spec, split_url};
use super::load_project;
use crate::action::Action;
use crate::effect::Effect;
use crate::state::{AppState, FormField, Level, LineEdit, Modal, Pending, RequestForm};

/// `a`: an empty form.
pub(super) fn open_new(state: &mut AppState) {
    if state.project.is_none() {
        state.set_status(Level::Warn, "Open a project first (Ctrl+P)");
        return;
    }
    let spec = new_spec(state);
    state.modal = Some(Modal::RequestForm(RequestForm {
        original: None,
        name: LineEdit::default(),
        method: spec.method,
        url: LineEdit::new(&spec.url),
        field: FormField::Name,
        error: None,
    }));
}

/// `e`: the form for the selected request. A file with errors opens in the
/// external editor instead, since there is no request to fill the form with.
pub(super) fn open_edit(state: &mut AppState) -> Vec<Effect> {
    match state.selected_slot() {
        Some(RequestSlot::Ok { name, .. }) => {
            let name = name.clone();
            let Some(spec) = state.spec_of(&name) else {
                return vec![];
            };
            state.modal = Some(Modal::RequestForm(RequestForm {
                original: Some(name.clone()),
                name: LineEdit::new(&name),
                method: spec.method,
                url: LineEdit::new(&full_url(spec)),
                field: FormField::Method,
                error: None,
            }));
            vec![]
        }
        Some(RequestSlot::Invalid { name, file, .. }) => {
            let msg = format!("{name} has errors: opening it in your editor");
            let file = file.clone();
            state.set_status(Level::Warn, msg);
            vec![Effect::OpenInEditor(file)]
        }
        None => {
            state.set_status(Level::Warn, "No request selected (a adds one)");
            vec![]
        }
    }
}

const FIELDS: [FormField; 3] = [FormField::Name, FormField::Method, FormField::Url];

fn step_field(field: FormField, forward: bool) -> FormField {
    let i = FIELDS.iter().position(|f| *f == field).unwrap_or(0);
    let n = FIELDS.len();
    FIELDS[if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    }]
}

fn step_method(m: Method, forward: bool) -> Method {
    let i = Method::ALL.iter().position(|x| *x == m).unwrap_or(0);
    let n = Method::ALL.len();
    Method::ALL[if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    }]
}

/// Typing a letter on the method field: the next method starting with it, so `p`
/// cycles POST, PUT and PATCH.
fn method_by_letter(current: Method, c: char) -> Option<Method> {
    let c = c.to_ascii_uppercase();
    let start = Method::ALL.iter().position(|x| *x == current).unwrap_or(0);
    (1..=Method::ALL.len())
        .map(|k| Method::ALL[(start + k) % Method::ALL.len()])
        .find(|m| m.as_str().starts_with(c))
}

pub(super) fn apply(state: &mut AppState, mut form: RequestForm, action: Action) -> Vec<Effect> {
    match action {
        Action::Cancel => return vec![],
        Action::FocusNext | Action::Down => form.field = step_field(form.field, true),
        Action::FocusPrev | Action::Up => form.field = step_field(form.field, false),
        Action::ScrollLeft | Action::ScrollRight => {
            let right = action == Action::ScrollRight;
            match form.field {
                FormField::Method => form.method = step_method(form.method, right),
                FormField::Name if right => form.name.right(),
                FormField::Name => form.name.left(),
                FormField::Url if right => form.url.right(),
                FormField::Url => form.url.left(),
            }
        }
        Action::Confirm => match submit(state, &form) {
            Ok(effects) => return effects,
            Err(e) => form.error = Some(e),
        },
        _ => {}
    }
    state.modal = Some(Modal::RequestForm(form));
    vec![]
}

/// Typing and editing keys for the active field.
pub(super) fn key(state: &mut AppState, key: &KeyEvent) -> bool {
    let Some(Modal::RequestForm(form)) = &mut state.modal else {
        return false;
    };
    let handled = match form.field {
        FormField::Name => line_key(&mut form.name, key),
        FormField::Url => line_key(&mut form.url, key),
        FormField::Method => match key.code {
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(m) = method_by_letter(form.method, c) {
                    form.method = m;
                }
                true
            }
            _ => false,
        },
    };
    if handled {
        form.error = None;
    }
    handled
}

pub(super) fn paste(state: &mut AppState, text: &str) {
    if let Some(Modal::RequestForm(form)) = &mut state.modal {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        match form.field {
            FormField::Name => form.name.insert(clean.trim()),
            FormField::Url => form.url.insert(clean.trim()),
            FormField::Method => {}
        }
        form.error = None;
    }
}

fn submit(state: &mut AppState, form: &RequestForm) -> Result<Vec<Effect>, String> {
    let name = form.name.text.trim().to_owned();
    let url = form.url.text.trim().to_owned();
    validate_name(&name).map_err(|e| e.to_string())?;
    let taken = state
        .project
        .as_ref()
        .is_some_and(|p| p.request_index(&name).is_some());
    if taken && form.original.as_deref() != Some(name.as_str()) {
        return Err(format!("{name:?} already exists"));
    }
    if url.is_empty() {
        return Err("enter a URL".into());
    }
    Template::parse(&url).map_err(|e| format!("URL: {e}"))?;
    let Some(project) = &state.project else {
        return Err("no project open".into());
    };
    let dir = project.dir.clone();

    let (base, query) = split_url(&url);
    let Some(original) = form.original.clone() else {
        let mut spec = new_spec(state);
        spec.method = form.method;
        spec.url = base;
        spec.query = query;
        state.set_status(Level::Info, format!("Creating {name}…"));
        return Ok(vec![Effect::CreateRequest {
            dir,
            name,
            spec: Box::new(spec),
        }]);
    };

    // Method and URL go into the draft, like any other edit.
    let changed = state
        .spec_of(&original)
        .is_some_and(|s| s.method != form.method || full_url(s) != url);
    if changed && let Some(draft) = draft_mut(state) {
        draft.method = form.method;
        draft.url = base;
        draft.query = query;
    }
    if name != original {
        state.set_status(Level::Info, format!("Renaming {original} to {name}…"));
        return Ok(vec![Effect::RenameRequest {
            dir,
            old: original,
            new: name,
        }]);
    }
    if changed {
        state.set_status(
            Level::Info,
            format!("{name} changed · Ctrl+S saves, u reverts"),
        );
    }
    Ok(vec![])
}

pub(super) fn on_renamed(
    state: &mut AppState,
    old: String,
    new: String,
    result: Result<PathBuf, StoreError>,
) -> Vec<Effect> {
    if let Err(e) = result {
        state.set_status(Level::Error, format!("Could not rename {old}: {e}"));
        return vec![];
    }
    // Everything kept per request name follows the rename.
    if let Some(draft) = state.drafts.remove(&old) {
        state.drafts.insert(new.clone(), draft);
    }
    if let Some(runs) = state.runs.history.remove(&old) {
        state.runs.history.insert(new.clone(), runs);
    }
    if let Some(active) = state.runs.active.remove(&old) {
        state.runs.active.insert(new.clone(), active);
    }
    let Some(project) = &state.project else {
        return vec![];
    };
    let dir = project.dir.clone();
    let pending = Pending {
        env: state.env.clone(),
        request: Some(new.clone()),
        status: Some((Level::Ok, format!("Renamed {old} to {new}"))),
    };
    load_project(state, dir, pending)
}
