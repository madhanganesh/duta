//! The Variables panel: view every variable for the current env, and set or
//! remove values.
//!
//! Values set here are saved to `envs/<env>.yaml`, or to `envs/<env>.secret.yaml`
//! for secrets, with a one-line edit that keeps the rest of the file. Captured
//! (runtime) values stay in memory; `d` on one drops it.

use std::path::PathBuf;

use duta_core::StoreError;
use duta_core::vars::{EffectiveVar, Layer, VarScope, is_identifier, unresolved};

use super::load_project;
use crate::action::Action;
use crate::effect::Effect;
use crate::state::{AppState, Level, Modal, Pending, VarEdit, VarField, VarsModal};

/// Opens the panel. Variables the selected request needs but can't resolve are
/// listed first, marked missing, and the first one is selected.
pub(super) fn open(state: &mut AppState) {
    if state.project.is_none() {
        state.set_status(Level::Warn, "Open a project first (Ctrl+P)");
        return;
    }
    let rows = rows(state);
    let selected = rows.iter().position(|r| r.missing).unwrap_or(0);
    state.modal = Some(Modal::Variables(VarsModal {
        rows,
        selected,
        edit: None,
    }));
}

/// The effective variables plus the selected request's missing ones.
fn rows(state: &AppState) -> Vec<EffectiveVar> {
    let Some(project) = &state.project else {
        return vec![];
    };
    let env = state.env.as_deref().and_then(|e| project.envs.get(e));
    let empty = Default::default();
    let scope = VarScope::build(project, env, state.runtime_vars().unwrap_or(&empty));
    let mut rows = scope.effective();
    if let Some(spec) = state.selected_spec() {
        for name in unresolved(spec, &scope) {
            // `$env.X` comes from the shell; it can't be set here.
            if !name.starts_with('$') && !rows.iter().any(|r| r.name == name) {
                rows.push(EffectiveVar {
                    name,
                    display: String::new(),
                    layer: None,
                    secret: false,
                    missing: true,
                });
            }
        }
    }
    // Missing first (they block sending), then by name.
    rows.sort_by(|a, b| b.missing.cmp(&a.missing).then_with(|| a.name.cmp(&b.name)));
    rows
}

/// Rebuilds the rows after a change, keeping `name` selected.
fn refresh(state: &AppState, modal: &mut VarsModal, name: &str) {
    modal.rows = rows(state);
    modal.selected = modal
        .rows
        .iter()
        .position(|r| r.name == name)
        .unwrap_or(0)
        .min(modal.rows.len().saturating_sub(1));
}

pub(super) fn apply(state: &mut AppState, mut modal: VarsModal, action: Action) -> Vec<Effect> {
    let mut effects = vec![];
    match modal.edit.take() {
        Some(edit) => effects = edit_action(state, &mut modal, edit, action),
        None => match action {
            Action::Cancel => return vec![],
            Action::Up => modal.selected = modal.selected.saturating_sub(1),
            Action::Down => {
                modal.selected = (modal.selected + 1).min(modal.rows.len().saturating_sub(1))
            }
            Action::Confirm => {
                if let Some(row) = modal.selected_row() {
                    // Secrets start empty rather than revealing the value.
                    let value = if row.secret || row.missing {
                        String::new()
                    } else {
                        row.display.clone()
                    };
                    modal.edit = Some(VarEdit {
                        name: row.name.clone(),
                        value,
                        new: false,
                        field: VarField::Value,
                        error: None,
                    });
                }
            }
            Action::Create => {
                modal.edit = Some(VarEdit {
                    name: String::new(),
                    value: String::new(),
                    new: true,
                    field: VarField::Name,
                    error: None,
                })
            }
            Action::Remove => effects = remove(state, &mut modal),
            _ => {}
        },
    }
    state.modal = Some(Modal::Variables(modal));
    effects
}

fn edit_action(
    state: &mut AppState,
    modal: &mut VarsModal,
    mut edit: VarEdit,
    action: Action,
) -> Vec<Effect> {
    match action {
        Action::Cancel => return vec![],
        Action::DeleteChar => {
            match edit.field {
                VarField::Name => edit.name.pop(),
                VarField::Value => edit.value.pop(),
            };
            edit.error = None;
        }
        Action::FocusNext | Action::FocusPrev if edit.new => {
            edit.field = match edit.field {
                VarField::Name => VarField::Value,
                VarField::Value => VarField::Name,
            };
        }
        Action::Confirm => {
            let name = edit.name.trim().to_owned();
            if name.is_empty() {
                edit.error = Some("enter a name".into());
            } else if !is_identifier(&name) {
                edit.error = Some("names use letters, digits, '_', '.' and '-'".into());
            } else if edit.new && edit.field == VarField::Name {
                edit.field = VarField::Value; // Enter on the name moves to the value
            } else {
                let secret = modal.rows.iter().any(|r| r.name == name && r.secret);
                match save_effect(state, &name, Some(edit.value.clone()), secret) {
                    Ok(effect) => return vec![effect],
                    Err(msg) => edit.error = Some(msg),
                }
            }
        }
        _ => {}
    }
    modal.edit = Some(edit);
    vec![]
}

/// The effect that writes `name` to the current env's file.
fn save_effect(
    state: &mut AppState,
    name: &str,
    value: Option<String>,
    secret: bool,
) -> Result<Effect, String> {
    let (Some(project), Some(env)) = (&state.project, &state.env) else {
        return Err("this project has no environment; create one with Ctrl+E".into());
    };
    let effect = Effect::SetVariable {
        dir: project.dir.clone(),
        env: env.clone(),
        name: name.to_owned(),
        value: value.clone(),
        secret,
    };
    let file = if secret {
        format!("envs/{env}.secret.yaml")
    } else {
        format!("envs/{env}.yaml")
    };
    let verb = if value.is_some() {
        "Saving"
    } else {
        "Removing"
    };
    state.set_status(Level::Info, format!("{verb} {name} in {file}…"));
    Ok(effect)
}

/// `d`: drops a captured value, or removes the variable from the env file.
fn remove(state: &mut AppState, modal: &mut VarsModal) -> Vec<Effect> {
    let Some(row) = modal.selected_row().cloned() else {
        return vec![];
    };
    match row.layer {
        Some(Layer::Runtime) => {
            if let Some(r) = state.runtime.get_mut(state.env.as_deref().unwrap_or("")) {
                r.shift_remove(&row.name);
            }
            state.set_status(
                Level::Ok,
                format!("Dropped the captured value of {}", row.name),
            );
            refresh(state, modal, &row.name);
            vec![]
        }
        Some(Layer::Env) | Some(Layer::Secret) => {
            match save_effect(state, &row.name, None, row.layer == Some(Layer::Secret)) {
                Ok(effect) => vec![effect],
                Err(msg) => {
                    state.set_status(Level::Warn, msg);
                    vec![]
                }
            }
        }
        Some(Layer::Project) => {
            state.set_status(
                Level::Warn,
                format!(
                    "{} is a project default in duta.yaml; edit it there",
                    row.name
                ),
            );
            vec![]
        }
        None => {
            state.set_status(Level::Info, format!("{} has no value to remove", row.name));
            vec![]
        }
    }
}

pub(super) fn on_saved(
    state: &mut AppState,
    name: String,
    removed: bool,
    result: Result<PathBuf, StoreError>,
) -> Vec<Effect> {
    let path = match result {
        Ok(path) => path,
        Err(e) => {
            state.set_status(Level::Error, format!("Could not save {name}: {e}"));
            return vec![];
        }
    };
    let Some(project) = &state.project else {
        return vec![];
    };
    let dir = project.dir.clone();
    let shown = path
        .strip_prefix(&dir)
        .unwrap_or(&path)
        .display()
        .to_string();
    // The file value takes over from any captured value of the same name.
    if let Some(r) = state.runtime.get_mut(state.env.as_deref().unwrap_or("")) {
        r.shift_remove(&name);
    }
    let text = if removed {
        format!("Removed {name} from {shown}")
    } else {
        format!("Saved {name} to {shown}")
    };
    let pending = Pending {
        env: state.env.clone(),
        request: state.selected_name().map(str::to_owned),
        status: Some((Level::Ok, text)),
    };
    load_project(state, dir, pending)
}

/// Rebuilds the open panel's rows after a reload, keeping the selection.
pub(super) fn refresh_open(state: &mut AppState) {
    if let Some(Modal::Variables(mut modal)) = state.modal.take() {
        let name = modal
            .selected_row()
            .map(|r| r.name.clone())
            .unwrap_or_default();
        refresh(state, &mut modal, &name);
        state.modal = Some(Modal::Variables(modal));
    }
}

/// Typed or pasted text goes into the field being edited.
pub(super) fn type_text(modal: &mut VarsModal, text: &str) {
    if let Some(edit) = &mut modal.edit {
        match edit.field {
            VarField::Name => edit.name.push_str(text),
            VarField::Value => edit.value.push_str(text),
        }
        edit.error = None;
    }
}
