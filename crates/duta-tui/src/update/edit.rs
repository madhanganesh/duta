//! Adding and editing requests: the name prompt, the URL field, the method picker,
//! saving, reverting and the external editor.

use std::path::PathBuf;

use duta_core::StoreError;
use duta_core::model::{Method, RequestSlot, RequestSpec, Scalar};
use indexmap::IndexMap;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::load_project;
use crate::effect::Effect;
use crate::state::{AppState, Level, LineEdit, Pending};

/// The spec for a new request: `GET https://{{server}}/` when a `server`
/// variable exists, otherwise `GET https://`.
pub(super) fn new_spec(state: &AppState) -> RequestSpec {
    let has_server = state.project.as_ref().is_some_and(|p| {
        p.manifest.variables.contains_key("server")
            || state
                .env
                .as_deref()
                .and_then(|e| p.envs.get(e))
                .is_some_and(|e| e.variables.contains_key("server"))
    });
    RequestSpec {
        name: None,
        description: None,
        method: Method::Get,
        url: if has_server {
            "https://{{server}}/".into()
        } else {
            "https://".into()
        },
        query: Default::default(),
        headers: Default::default(),
        body: None,
        capture: Default::default(),
        timeout_ms: None,
    }
}

pub(super) fn on_request_created(
    state: &mut AppState,
    name: String,
    result: Result<PathBuf, StoreError>,
) -> Vec<Effect> {
    match (result, &state.project) {
        (Ok(_), Some(project)) => {
            let dir = project.dir.clone();
            state.main_tab = crate::state::MainTab::Request;
            let env = state.env.clone();
            load_project(
                state,
                dir,
                Pending {
                    env,
                    request: Some(name.clone()),
                    status: Some((Level::Ok, format!("Created {name} · Ctrl+R runs it"))),
                },
            )
        }
        (Ok(_), None) => vec![],
        (Err(e), _) => {
            state.set_status(Level::Error, format!("Could not create request: {e}"));
            vec![]
        }
    }
}

/// The selected request's draft, created from its file on first use. `None` if
/// nothing editable is selected.
pub(super) fn draft_mut(state: &mut AppState) -> Option<&mut RequestSpec> {
    let name = state.selected_name()?.to_owned();
    if !state.drafts.contains_key(&name) {
        let spec = state.selected_slot()?.spec()?.clone();
        state.drafts.insert(name.clone(), spec);
    }
    state.drafts.get_mut(&name)
}

/// Explains why the selected request can't be edited in place, if it can't.
pub(super) fn not_editable(state: &mut AppState) -> bool {
    match state.selected_slot() {
        Some(RequestSlot::Ok { .. }) => false,
        Some(RequestSlot::Invalid { name, .. }) => {
            let msg = format!("{name} has errors; press e to fix the file in your editor");
            state.set_status(Level::Warn, msg);
            true
        }
        None => {
            state.set_status(Level::Warn, "No request selected (a adds one)");
            true
        }
    }
}

/// The URL as shown and edited: `url` plus `?k=v&…` from the query section.
pub(crate) fn full_url(spec: &RequestSpec) -> String {
    if spec.query.is_empty() {
        return spec.url.clone();
    }
    let sep = if spec.url.contains('?') { '&' } else { '?' };
    let pairs: Vec<String> = spec
        .query
        .iter()
        .map(|(k, v)| {
            if v.0.is_empty() {
                k.clone()
            } else {
                format!("{k}={v}")
            }
        })
        .collect();
    format!("{}{sep}{}", spec.url, pairs.join("&"))
}

/// Splits an edited URL back into the URL and the query section: everything after
/// the first `?` becomes query entries, in order.
pub(super) fn split_url(text: &str) -> (String, IndexMap<String, Scalar>) {
    let Some((base, query)) = text.split_once('?') else {
        return (text.to_owned(), IndexMap::new());
    };
    let pairs = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.to_owned(), Scalar(v.to_owned())),
            None => (p.to_owned(), Scalar::default()),
        })
        .collect();
    (base.to_owned(), pairs)
}

/// `i`: the URL field takes the keyboard, with the cursor at the end, so a quick
/// change (an id, a query value) is a few keys followed by `Ctrl+R`.
pub(super) fn start_url_edit(state: &mut AppState) {
    if not_editable(state) {
        return;
    }
    let url = state.selected_spec().map(full_url).unwrap_or_default();
    state.url_edit = Some(LineEdit::new(&url));
}

/// Enter / Esc in the URL field. The change stays in the draft.
pub(super) fn stop_url_edit(state: &mut AppState) {
    if state.url_edit.take().is_some()
        && let Some(name) = state.selected_name().map(str::to_owned)
        && state.is_modified(&name)
    {
        state.set_status(
            Level::Info,
            format!("{name} changed · Ctrl+S saves, u reverts"),
        );
    }
}

/// Keys that edit the URL. Returns false if the key isn't an editing key.
pub(super) fn url_key(state: &mut AppState, key: &KeyEvent) -> bool {
    let Some(edit) = &mut state.url_edit else {
        return false;
    };
    if !line_key(edit, key) {
        return false;
    }
    sync_url(state);
    true
}

/// Pasted text goes into the URL field, without line breaks.
pub(super) fn url_paste(state: &mut AppState, text: &str) {
    if let Some(edit) = &mut state.url_edit {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        edit.insert(clean.trim());
        sync_url(state);
    }
}

/// Every keystroke updates the draft, so `Ctrl+R` sends what is on screen.
fn sync_url(state: &mut AppState) {
    let Some(text) = state.url_edit.as_ref().map(|e| e.text.clone()) else {
        return;
    };
    let (url, query) = split_url(&text);
    if let Some(draft) = draft_mut(state) {
        draft.url = url;
        draft.query = query;
    }
}

/// Applies an editing key to a one-line field. Returns false for other keys.
pub(super) fn line_key(edit: &mut LineEdit, key: &KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('u') if ctrl => edit.clear_to_start(),
        KeyCode::Char('a') if ctrl => edit.home(),
        KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
            edit.insert(&c.to_string())
        }
        KeyCode::Backspace => edit.backspace(),
        KeyCode::Delete => edit.delete(),
        KeyCode::Left => edit.left(),
        KeyCode::Right => edit.right(),
        KeyCode::Home => edit.home(),
        KeyCode::End => edit.end(),
        _ => return false,
    }
    true
}

/// `Ctrl+S`: writes the selected request's draft to its file.
pub(super) fn save(state: &mut AppState) -> Vec<Effect> {
    let Some(RequestSlot::Ok { name, file, .. }) = state.selected_slot() else {
        not_editable(state);
        return vec![];
    };
    let (name, file) = (name.clone(), file.clone());
    if !state.is_modified(&name) {
        state.set_status(Level::Info, format!("{name}: no changes to save"));
        return vec![];
    }
    let spec = state.drafts[&name].clone();
    let errors = spec.validate();
    if let Some(first) = errors.first() {
        state.set_status(Level::Error, format!("Can't save {name}: {first}"));
        return vec![];
    }
    state.set_status(Level::Info, format!("Saving {name}…"));
    vec![Effect::SaveRequest {
        name,
        file,
        spec: Box::new(spec),
    }]
}

pub(super) fn on_saved(
    state: &mut AppState,
    name: String,
    spec: RequestSpec,
    result: Result<(), StoreError>,
) -> Vec<Effect> {
    if let Err(e) = result {
        let note = if state.quitting.take().is_some() {
            " · not quitting"
        } else {
            ""
        };
        state.set_status(Level::Error, format!("Could not save {name}: {e}{note}"));
        return vec![];
    }
    // Part of "save all and quit": quit after the last one.
    if let Some(pending) = &mut state.quitting {
        pending.remove(&name);
        if pending.is_empty() {
            return vec![Effect::Quit];
        }
    }
    let Some(project) = &mut state.project else {
        return vec![];
    };
    if let Some(RequestSlot::Ok {
        spec: base, file, ..
    }) = project.requests.iter_mut().find(|r| r.name() == name)
    {
        let shown = file
            .strip_prefix(&project.dir)
            .unwrap_or(file)
            .display()
            .to_string();
        **base = spec.clone();
        // Edits made while saving stay as a draft.
        if state.drafts.get(&name) == Some(&spec) {
            state.drafts.remove(&name);
        }
        state.set_status(Level::Ok, format!("Saved {name} to {shown}"));
    }
    vec![]
}

/// `u`: drops the selected request's draft.
pub(super) fn revert(state: &mut AppState) {
    let Some(name) = state.selected_name().map(str::to_owned) else {
        return;
    };
    let modified = state.is_modified(&name);
    state.drafts.remove(&name);
    if modified {
        state.set_status(Level::Ok, format!("Reverted {name} to the saved file"));
    } else {
        state.set_status(Level::Info, format!("{name}: no unsaved changes"));
    }
}

/// `e`: opens the selected request's file in `$EDITOR`. Unsaved changes must be
/// saved or reverted first, because the editor works on the file.
pub(super) fn open_editor(state: &mut AppState) -> Vec<Effect> {
    let Some(slot) = state.selected_slot() else {
        state.set_status(Level::Warn, "No request selected (a adds one)");
        return vec![];
    };
    let (name, file) = (slot.name().to_owned(), slot.file().to_path_buf());
    if state.is_modified(&name) {
        state.set_status(
            Level::Warn,
            format!("{name} has unsaved changes: Ctrl+S saves, u reverts, then e"),
        );
        return vec![];
    }
    vec![Effect::OpenInEditor(file)]
}

/// After the editor exits, reload the project to pick up the changes.
pub(super) fn on_editor_closed(state: &mut AppState, result: Result<(), String>) -> Vec<Effect> {
    let Some(project) = &state.project else {
        return vec![];
    };
    let dir = project.dir.clone();
    let request = state.selected_name().map(str::to_owned);
    if let Some(name) = &request {
        state.drafts.remove(name); // the file is the source of truth now
    }
    match result {
        Ok(()) => state.set_status(Level::Info, "Reloading after editing…"),
        Err(e) => state.set_status(Level::Error, format!("Editor failed: {e}")),
    }
    let env = state.env.clone();
    load_project(
        state,
        dir,
        Pending {
            env,
            request,
            ..Default::default()
        },
    )
}
