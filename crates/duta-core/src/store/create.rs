use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{ENVS_DIR, MANIFEST, REQUESTS_DIR, SECRET_SUFFIX};
use crate::error::StoreError;
use crate::model::ProjectRef;

/// Names of projects, envs and requests: `^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$`. They
/// become file names, so the rules are strict.
pub fn validate_name(name: &str) -> Result<(), StoreError> {
    let fail = |reason: &str| {
        Err(StoreError::InvalidName {
            name: name.into(),
            reason: reason.into(),
        })
    };
    if name.is_empty() {
        return fail("must not be empty");
    }
    if name.len() > 64 {
        return fail("must be at most 64 characters");
    }
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return fail("must start with a letter or digit");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return fail("use only letters, digits, '_' and '-'");
    }
    Ok(())
}

/// Creates `<root>/<name>/` with a manifest, a `dev` env, an empty `requests/`
/// directory and a `.gitignore` for secret files.
pub fn create_project(root: &Path, name: &str) -> Result<ProjectRef, StoreError> {
    validate_name(name)?;
    if root.join(MANIFEST).is_file() {
        return Err(StoreError::SingleProjectWorkspace(root.to_path_buf()));
    }
    let dir = root.join(name);
    if dir.exists() {
        return Err(StoreError::AlreadyExists(dir));
    }
    fs::create_dir_all(dir.join(REQUESTS_DIR)).map_err(|e| StoreError::io(&dir, e))?;
    fs::create_dir_all(dir.join(ENVS_DIR)).map_err(|e| StoreError::io(&dir, e))?;
    write_new(
        &dir.join(MANIFEST),
        &format!(
            "# duta project manifest\n\
             name: {name}\n\
             default_env: dev\n\
             # Project-wide defaults, overridden by environment values.\n\
             variables: {{}}\n"
        ),
    )?;
    write_new(
        &dir.join(".gitignore"),
        &format!("{ENVS_DIR}/*{SECRET_SUFFIX}.yaml\n"),
    )?;
    write_env_file(&dir, "dev")?;
    Ok(ProjectRef {
        name: name.into(),
        dir,
    })
}

/// Creates `envs/<name>.yaml` in a project.
pub fn create_env(project_dir: &Path, name: &str) -> Result<PathBuf, StoreError> {
    validate_name(name)?;
    let envs = project_dir.join(ENVS_DIR);
    fs::create_dir_all(&envs).map_err(|e| StoreError::io(&envs, e))?;
    write_env_file(project_dir, name)
}

fn write_env_file(project_dir: &Path, name: &str) -> Result<PathBuf, StoreError> {
    let path = project_dir.join(ENVS_DIR).join(format!("{name}.yaml"));
    write_new(
        &path,
        &format!(
            "# Variables for the {name:?} environment. Use them in requests as {{{{name}}}}.\n\
             variables: {{}}\n\
             # Names listed here must come from {name}{SECRET_SUFFIX}.yaml or a DUTA_<NAME> env var.\n\
             secrets: []\n"
        ),
    )?;
    Ok(path)
}

/// Writes a file that must not exist yet.
fn write_new(path: &Path, contents: &str) -> Result<(), StoreError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                StoreError::AlreadyExists(path.to_path_buf())
            } else {
                StoreError::io(path, e)
            }
        })?;
    file.write_all(contents.as_bytes())
        .map_err(|e| StoreError::io(path, e))
}
