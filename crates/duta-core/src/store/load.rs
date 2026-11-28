use std::fs;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde::de::DeserializeOwned;

use super::discover::dir_name;
use super::{ENVS_DIR, MANIFEST, REQUESTS_DIR, SECRET_SUFFIX, validate_name};
use crate::error::StoreError;
use crate::model::{
    EnvFile, Environment, Project, ProjectManifest, RequestSlot, RequestSpec, SecretFile,
};

/// Loads a project directory.
///
/// Only an unreadable directory or an invalid `duta.yaml` is fatal. A broken request
/// file becomes [`RequestSlot::Invalid`], and a broken env file is skipped with a
/// warning.
pub fn load_project(dir: &Path) -> Result<Project, StoreError> {
    let manifest: ProjectManifest = read_yaml(&dir.join(MANIFEST))?;
    let mut warnings = Vec::new();

    let envs = load_envs(&dir.join(ENVS_DIR), &mut warnings)?;
    if let Some(default) = &manifest.default_env
        && !envs.contains_key(default)
    {
        warnings.push(format!(
            "{MANIFEST}: default_env {default:?} does not exist"
        ));
    }

    let mut requests = load_requests(&dir.join(REQUESTS_DIR), &mut warnings)?;
    order_requests(&mut requests, &manifest.order, &mut warnings);

    Ok(Project {
        dir: dir.to_path_buf(),
        name: dir_name(dir),
        manifest,
        envs,
        requests,
        warnings,
    })
}

/// Reads and parses a YAML file. An empty file parses as `T::default()`.
fn read_yaml<T: DeserializeOwned + Default>(path: &Path) -> Result<T, StoreError> {
    let text = fs::read_to_string(path).map_err(|e| StoreError::io(path, e))?;
    if text.trim().is_empty() {
        return Ok(T::default());
    }
    serde_yaml::from_str(&text).map_err(|e| StoreError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

/// The `*.yaml` files in `dir`, sorted, skipping hidden files. A missing directory
/// is treated as empty.
fn yaml_files(dir: &Path) -> Result<Vec<PathBuf>, StoreError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| StoreError::io(dir, e))? {
        let path = entry.map_err(|e| StoreError::io(dir, e))?.path();
        let hidden = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if !hidden && path.is_file() && path.extension().is_some_and(|e| e == "yaml") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn load_envs(
    dir: &Path,
    warnings: &mut Vec<String>,
) -> Result<IndexMap<String, Environment>, StoreError> {
    let mut envs = IndexMap::new();
    for file in yaml_files(dir)? {
        let name = stem(&file);
        if name.ends_with(SECRET_SUFFIX) {
            continue;
        }
        if let Err(e) = validate_name(&name) {
            warnings.push(format!("{}: {e}", file.display()));
            continue;
        }
        let env: EnvFile = match read_yaml(&file) {
            Ok(env) => env,
            Err(e) => {
                warnings.push(format!("skipped env {name}: {e}"));
                continue;
            }
        };
        let secret_path = dir.join(format!("{name}{SECRET_SUFFIX}.yaml"));
        let secrets: SecretFile = if secret_path.is_file() {
            read_yaml(&secret_path).unwrap_or_else(|e| {
                warnings.push(format!("ignored secrets for {name}: {e}"));
                SecretFile::default()
            })
        } else {
            SecretFile::default()
        };
        envs.insert(
            name.clone(),
            Environment {
                name,
                file,
                variables: env.variables,
                secret_names: env.secrets,
                secret_values: secrets.variables,
            },
        );
    }
    Ok(envs)
}

fn load_requests(dir: &Path, warnings: &mut Vec<String>) -> Result<Vec<RequestSlot>, StoreError> {
    let mut slots = Vec::new();
    for file in yaml_files(dir)? {
        let name = stem(&file);
        slots.push(load_request(name, file, warnings));
    }
    Ok(slots)
}

fn load_request(name: String, file: PathBuf, warnings: &mut Vec<String>) -> RequestSlot {
    let invalid = |file: PathBuf, error: String| RequestSlot::Invalid {
        name: name.clone(),
        file,
        error,
    };
    if let Err(e) = validate_name(&name) {
        return invalid(file, e.to_string());
    }
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => return invalid(file, e.to_string()),
    };
    let spec: RequestSpec = match serde_yaml::from_str(&text) {
        Ok(spec) => spec,
        Err(e) => return invalid(file, e.to_string()),
    };
    let problems = spec.validate();
    if !problems.is_empty() {
        return invalid(file, problems.join("\n"));
    }
    if let Some(declared) = &spec.name
        && *declared != name
    {
        warnings.push(format!(
            "requests/{name}.yaml: name {declared:?} differs from the file name; using {name:?}"
        ));
    }
    RequestSlot::Ok {
        name,
        file,
        spec: Box::new(spec),
    }
}

/// Puts the requests named in `order` first, in that order. The rest keep their
/// alphabetical order.
fn order_requests(requests: &mut Vec<RequestSlot>, order: &[String], warnings: &mut Vec<String>) {
    let mut ordered = Vec::with_capacity(requests.len());
    for name in order {
        match requests.iter().position(|r| r.name() == name) {
            Some(i) => ordered.push(requests.remove(i)),
            None => warnings.push(format!("{MANIFEST}: order lists unknown request {name:?}")),
        }
    }
    ordered.append(requests);
    *requests = ordered;
}
