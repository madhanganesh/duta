//! The new-project form: a name, and optionally Postman exports to import.

use duta_core::StoreError;
use duta_core::import::{ImportReport, NOTES_FILE};
use duta_core::store::validate_name;
use ratatui::crossterm::event::KeyEvent;

use super::edit::line_key;
use super::load_project;
use crate::action::Action;
use crate::effect::Effect;
use crate::state::{AppState, Level, LineEdit, Modal, Pending, ProjectField, ProjectForm};

/// Opens the form, with `name` prefilled (from a picker's filter).
pub(super) fn open(state: &mut AppState, name: String) {
    if state.workspace.is_single_project() {
        state.modal = None;
        state.set_status(
            Level::Error,
            "This workspace is a single project. Start duta with --dir <parent> to add projects.",
        );
        return;
    }
    state.modal = Some(Modal::ProjectForm(ProjectForm {
        name: LineEdit::new(&name),
        import: LineEdit::default(),
        field: ProjectField::Name,
        error: None,
    }));
}

pub(super) fn apply(state: &mut AppState, mut form: ProjectForm, action: Action) -> Vec<Effect> {
    match action {
        Action::Cancel => return vec![],
        Action::FocusNext | Action::FocusPrev | Action::Up | Action::Down => {
            form.field = match form.field {
                ProjectField::Name => ProjectField::Import,
                ProjectField::Import => ProjectField::Name,
            };
        }
        Action::Confirm => match submit(state, &form) {
            Ok(effects) => return effects,
            Err(e) => form.error = Some(e),
        },
        _ => {}
    }
    state.modal = Some(Modal::ProjectForm(form));
    vec![]
}

/// Typing and editing keys for the active field.
pub(super) fn key(state: &mut AppState, key: &KeyEvent) -> bool {
    let Some(Modal::ProjectForm(form)) = &mut state.modal else {
        return false;
    };
    let field = match form.field {
        ProjectField::Name => &mut form.name,
        ProjectField::Import => &mut form.import,
    };
    let handled = line_key(field, key);
    if handled {
        form.error = None;
    }
    handled
}

/// Paste: handy for paths dragged in from a file manager.
pub(super) fn paste(state: &mut AppState, text: &str) {
    if let Some(Modal::ProjectForm(form)) = &mut state.modal {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        match form.field {
            ProjectField::Name => form.name.insert(clean.trim()),
            ProjectField::Import => form.import.insert(clean.trim()),
        }
        form.error = None;
    }
}

fn submit(state: &mut AppState, form: &ProjectForm) -> Result<Vec<Effect>, String> {
    let name = form.name.text.trim().to_owned();
    let import = form.import.text.trim().to_owned();
    if name.is_empty() && import.is_empty() {
        return Err("enter a name (or a file to import)".into());
    }
    if !name.is_empty() {
        validate_name(&name).map_err(|e| e.to_string())?;
        if state.workspace.find(&name).is_some() {
            return Err(format!("{name:?} already exists"));
        }
    }
    let root = state.workspace.root.clone();
    if import.is_empty() {
        state.set_status(Level::Info, format!("Creating project {name}…"));
        return Ok(vec![Effect::CreateProject { root, name }]);
    }
    state.set_status(Level::Info, "Importing…");
    Ok(vec![Effect::Import {
        root,
        name: (!name.is_empty()).then_some(name),
        sources: import,
    }])
}

pub(super) fn on_imported(
    state: &mut AppState,
    result: Result<ImportReport, StoreError>,
) -> Vec<Effect> {
    let report = match result {
        Ok(r) => r,
        Err(e) => {
            state.set_status(Level::Error, format!("Could not import: {e}"));
            return vec![];
        }
    };
    if state.workspace.find(&report.project.name).is_none() {
        state.workspace.projects.push(report.project.clone());
        state.workspace.projects.sort();
    }
    let envs = match report.envs.len() {
        1 => "1 environment".to_string(),
        n => format!("{n} environments"),
    };
    let mut text = format!(
        "Imported {}: {} requests, {envs}",
        report.project.name, report.requests
    );
    let level = if report.notes.is_empty() {
        Level::Ok
    } else {
        let notes = match report.notes.len() {
            1 => "1 note".to_string(),
            n => format!("{n} notes"),
        };
        text.push_str(&format!(" · {notes} in {NOTES_FILE}"));
        Level::Warn
    };
    load_project(
        state,
        report.project.dir,
        Pending {
            env: None,
            request: None,
            status: Some((level, text)),
        },
    )
}
