//! Modal handling: pickers, name prompts, the Variables panel and help.

use duta_core::store::validate_name;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::load_project;
use crate::action::Action;
use crate::effect::Effect;
use crate::state::{
    AppState, Input, InputPurpose, Level, Modal, Pending, Picker, PickerKind, PickerRow,
};

pub(super) fn open_picker(state: &mut AppState, kind: PickerKind) {
    let picker = match kind {
        PickerKind::Project => Picker::new(
            kind,
            state
                .workspace
                .projects
                .iter()
                .map(|p| p.name.clone())
                .collect(),
            state.project.as_ref().map(|p| p.name.clone()),
        ),
        PickerKind::Env => {
            let Some(project) = &state.project else {
                state.set_status(Level::Warn, "Open a project first (Ctrl+P)");
                return;
            };
            Picker::new(
                kind,
                project.env_names().map(str::to_owned).collect(),
                state.env.clone(),
            )
        }
    };
    state.modal = Some(Modal::Picker(picker));
}

pub(super) fn open_new_project(state: &mut AppState) {
    super::project_form::open(state, String::new());
}

pub(super) fn open_input(state: &mut AppState, purpose: InputPurpose, value: String) {
    if purpose == InputPurpose::NewEnv && state.project.is_none() {
        state.modal = None;
        state.set_status(Level::Warn, "Open a project first (Ctrl+P)");
        return;
    }
    state.modal = Some(Modal::Input(Input {
        purpose,
        value,
        error: None,
    }));
}

pub(super) fn apply(state: &mut AppState, action: Action) -> Vec<Effect> {
    // Global actions work from inside modals too.
    match action {
        Action::Quit => return vec![Effect::Quit],
        Action::OpenPicker(kind) => {
            open_picker(state, kind);
            return vec![];
        }
        _ => {}
    }
    match state.modal.take() {
        Some(Modal::Picker(picker)) => picker_action(state, picker, action),
        Some(Modal::Input(input)) => input_action(state, input, action),
        Some(Modal::RequestForm(form)) => super::form::apply(state, form, action),
        Some(Modal::ProjectForm(form)) => super::project_form::apply(state, form, action),
        Some(Modal::ConfirmDelete { name, file }) => match action {
            Action::Confirm => super::form::delete(state, name, file),
            Action::Cancel => vec![],
            _ => {
                state.modal = Some(Modal::ConfirmDelete { name, file });
                vec![]
            }
        },
        Some(Modal::ConfirmQuit { names }) => match action {
            Action::Confirm => super::save_all_and_quit(state, names),
            Action::DiscardAndQuit => vec![Effect::Quit],
            Action::Cancel => vec![],
            _ => {
                state.modal = Some(Modal::ConfirmQuit { names });
                vec![]
            }
        },
        Some(Modal::Variables(vars)) => super::vars::apply(state, vars, action),
        Some(Modal::Help { scroll }) => {
            let scroll = match action {
                Action::Cancel => return vec![],
                Action::Down => scroll
                    .saturating_add(1)
                    .min(crate::view::help_line_count() as u16),
                Action::Up => scroll.saturating_sub(1),
                _ => scroll,
            };
            state.modal = Some(Modal::Help { scroll });
            vec![]
        }
        None => vec![],
    }
}

fn picker_action(state: &mut AppState, mut picker: Picker, action: Action) -> Vec<Effect> {
    let rows = picker.rows().len();
    match action {
        Action::Up => picker.selected = picker.selected.saturating_sub(1),
        Action::Down => picker.selected = (picker.selected + 1).min(rows.saturating_sub(1)),
        Action::DeleteChar => {
            picker.filter.pop();
            picker.selected = 0;
        }
        Action::Cancel => return vec![],
        Action::Create => {
            create_from_picker(state, picker.kind, picker.filter.trim().to_owned());
            return vec![];
        }
        Action::Confirm => return picker_confirm(state, picker),
        _ => {}
    }
    state.modal = Some(Modal::Picker(picker));
    vec![]
}

/// `Ctrl+N` (or the `+ Create` row) in a picker.
fn create_from_picker(state: &mut AppState, kind: PickerKind, name: String) {
    match kind {
        PickerKind::Project => super::project_form::open(state, name),
        PickerKind::Env => open_input(state, InputPurpose::NewEnv, name),
    }
}

fn picker_confirm(state: &mut AppState, picker: Picker) -> Vec<Effect> {
    match (picker.selected_row(), picker.kind) {
        (None, _) => {
            state.modal = Some(Modal::Picker(picker));
            vec![]
        }
        (Some(PickerRow::Create(name)), kind) => {
            create_from_picker(state, kind, name);
            vec![]
        }
        (Some(PickerRow::Item(name)), PickerKind::Project) => {
            if picker.current.as_deref() == Some(&name) {
                return vec![];
            }
            let modified = state.modified();
            if !modified.is_empty() {
                state.set_status(
                    Level::Warn,
                    format!(
                        "Unsaved changes in {}: save (Ctrl+S) or revert (u) before switching",
                        modified.join(", ")
                    ),
                );
                return vec![];
            }
            let Some(project) = state.workspace.find(&name) else {
                return vec![];
            };
            let dir = project.dir.clone();
            state.set_status(Level::Info, format!("Opening {name}…"));
            let env = state.env.clone();
            load_project(
                state,
                dir,
                Pending {
                    env,
                    ..Default::default()
                },
            )
        }
        (Some(PickerRow::Item(name)), PickerKind::Env) => {
            state.set_status(Level::Ok, format!("Environment: {name}"));
            state.env = Some(name);
            vec![]
        }
    }
}

fn input_action(state: &mut AppState, mut input: Input, action: Action) -> Vec<Effect> {
    match action {
        Action::DeleteChar => {
            input.value.pop();
            input.error = None;
        }
        Action::Cancel => return vec![],
        Action::Confirm => {
            let name = input.value.trim().to_owned();
            if let Err(e) = validate_name(&name) {
                input.error = Some(e.to_string());
            } else if let Some(err) = duplicate(state, input.purpose, &name) {
                input.error = Some(err);
            } else {
                return create(state, input.purpose, name);
            }
        }
        _ => {}
    }
    state.modal = Some(Modal::Input(input));
    vec![]
}

fn duplicate(state: &AppState, purpose: InputPurpose, name: &str) -> Option<String> {
    let exists = match purpose {
        InputPurpose::NewEnv => state
            .project
            .as_ref()
            .is_some_and(|p| p.envs.contains_key(name)),
    };
    exists.then(|| format!("{name:?} already exists"))
}

fn create(state: &mut AppState, purpose: InputPurpose, name: String) -> Vec<Effect> {
    match purpose {
        InputPurpose::NewEnv => {
            let Some(project) = &state.project else {
                return vec![];
            };
            let dir = project.dir.clone();
            state.set_status(Level::Info, format!("Creating environment {name}…"));
            vec![Effect::CreateEnv { dir, name }]
        }
    }
}

/// Typed characters go into the open picker filter or name prompt.
pub(super) fn type_key(state: &mut AppState, key: &KeyEvent) {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return;
    }
    if let KeyCode::Char(c) = key.code {
        type_text(state, &c.to_string());
    }
}

/// Appends text (typed or pasted) to the open text field, dropping control characters.
pub(super) fn type_text(state: &mut AppState, text: &str) {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    match &mut state.modal {
        Some(Modal::Picker(p)) => {
            p.filter.push_str(&clean);
            p.selected = 0;
        }
        Some(Modal::Input(i)) => {
            i.value.push_str(&clean);
            i.error = None;
        }
        Some(Modal::Variables(v)) => super::vars::type_text(v, &clean),
        _ => {}
    }
}
