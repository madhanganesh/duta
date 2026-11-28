//! Builds the initial [`AppState`] from the command line, before the terminal is
//! taken over, so that mistakes like an unknown `--project` print a plain error.

use anyhow::{Context, bail};
use duta_core::store;

use crate::cli::Cli;
use crate::state::{AppState, Level, Modal, Picker, PickerKind};

pub fn initial_state(cli: &Cli) -> anyhow::Result<AppState> {
    let root = store::resolve_root(cli.dir.as_deref())?;
    let workspace = store::scan(&root)?;
    let mut state = AppState::new(workspace);

    let chosen = match &cli.project {
        Some(name) => Some(state.workspace.find(name).cloned().with_context(|| {
            let available: Vec<_> = state
                .workspace
                .projects
                .iter()
                .map(|p| p.name.as_str())
                .collect();
            format!(
                "no project named {name:?} in {} (available: {})",
                root.display(),
                if available.is_empty() {
                    "none".into()
                } else {
                    available.join(", ")
                }
            )
        })?),
        None if state.workspace.projects.len() == 1 => state.workspace.projects.first().cloned(),
        None => None,
    };

    let Some(project_ref) = chosen else {
        if cli.env.is_some() {
            bail!("--env needs a project; pass --project as well");
        }
        if state.workspace.projects.len() > 1 {
            let names = state
                .workspace
                .projects
                .iter()
                .map(|p| p.name.clone())
                .collect();
            state.modal = Some(Modal::Picker(Picker::new(PickerKind::Project, names, None)));
        }
        return Ok(state);
    };

    match store::load_project(&project_ref.dir) {
        Ok(project) => {
            if let Some(env) = &cli.env
                && !project.envs.contains_key(env)
            {
                let available: Vec<_> = project.env_names().collect();
                bail!(
                    "project {:?} has no environment {env:?} (available: {})",
                    project.name,
                    available.join(", ")
                );
            }
            let warnings = project.warnings.clone();
            state.install_project(project, cli.env.as_deref(), None);
            if let Some(first) = warnings.first() {
                state.set_status(Level::Warn, first.clone());
            }
        }
        Err(e) if cli.project.is_some() => return Err(e.into()),
        Err(e) => state.set_status(Level::Error, format!("Could not open project: {e}")),
    }
    Ok(state)
}
