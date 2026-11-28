//! Importing projects from other tools: Postman collections (with their
//! environment exports) and OpenAPI 3 / Swagger 2 specs, as JSON or YAML.

pub mod curl;
pub mod openapi;
pub mod postman;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::StoreError;
use crate::model::ProjectRef;
use crate::store::{self, ENVS_DIR, MANIFEST, REQUESTS_DIR, SECRET_SUFFIX, validate_name};

/// A converted collection or spec, ready to write.
#[derive(Debug, Clone, Default)]
pub struct Converted {
    /// What it came from, for the manifest's header comment.
    pub source: String,
    /// The collection or API name, the default project name.
    pub name: String,
    pub manifest: crate::model::ProjectManifest,
    /// In source order, with unique file-safe names.
    pub requests: Vec<(String, crate::model::RequestSpec)>,
    pub envs: Vec<ConvertedEnv>,
    /// Things that were dropped or approximated, one line each.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ConvertedEnv {
    pub name: String,
    pub file: crate::model::EnvFile,
    pub secrets: crate::model::SecretFile,
}

/// A file-safe name: lower case, words joined by `sep`, at most 64 characters.
/// A capitalised word inside camelCase starts a new word (`listTasks` →
/// `list_tasks`); acronyms stay whole (`GraphQL` → `graphql`).
pub fn slug(s: &str, sep: char) -> String {
    let mut out = String::new();
    let mut gap = false;
    let mut prev_lower = false;
    let chars: Vec<char> = s.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_alphanumeric() {
            let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
            let new_word = ch.is_ascii_uppercase() && prev_lower && next_lower;
            if (gap || new_word) && !out.is_empty() {
                out.push(sep);
            }
            out.push(ch.to_ascii_lowercase());
            gap = false;
            prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        } else {
            gap = true;
            prev_lower = false;
        }
    }
    out.truncate(64);
    if out.is_empty() {
        "request".into()
    } else {
        out
    }
}

/// What an import created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub project: ProjectRef,
    pub requests: usize,
    /// Names of the environments created.
    pub envs: Vec<String>,
    /// Things that were not converted; also written to `import-notes.txt`.
    pub notes: Vec<String>,
}

/// The file that lists what an import couldn't convert.
pub const NOTES_FILE: &str = "import-notes.txt";

/// Creates project `name` (default: from the collection's or API's name) under
/// `root`. `sources` is one or more paths separated by commas; each is a file or
/// a folder of `*.json` / `*.yaml` / `*.yml` files. Recognised are Postman
/// collections and environment exports, and OpenAPI 3 / Swagger 2 specs.
pub fn import_project(
    root: &Path,
    name: Option<&str>,
    sources: &str,
) -> Result<ImportReport, StoreError> {
    let mut collections: Vec<(PathBuf, Value)> = Vec::new();
    let mut environments: Vec<Value> = Vec::new();
    let mut specs: Vec<(PathBuf, Value)> = Vec::new();
    for source in sources.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        // Paths dragged in from a file manager may be quoted or have escaped spaces.
        let cleaned = source.trim_matches(['"', '\'']).replace("\\ ", " ");
        let path = expand_home(&cleaned);
        let single = path.is_file();
        for file in import_files(&path)? {
            let value = match read_document(&file) {
                Ok(v) => v,
                // In a folder, skip files that aren't JSON or YAML documents.
                Err(_) if !single => continue,
                Err(e) => return Err(e),
            };
            if postman::is_collection(&value) {
                collections.push((file, value));
            } else if postman::is_environment(&value) {
                environments.push(value);
            } else if openapi::is_spec(&value) {
                specs.push((file, value));
            }
        }
    }

    let mut converted = if let Some((_, collection)) = collections.first() {
        postman::convert(collection, &environments)
    } else if let Some((_, spec)) = specs.first() {
        openapi::convert(spec)
    } else {
        return Err(StoreError::Parse {
            path: PathBuf::from(sources),
            message: "no Postman collection or OpenAPI spec found".into(),
        });
    };
    let others = collections
        .iter()
        .skip(1)
        .chain(specs.iter().skip(usize::from(collections.is_empty())));
    for (extra, _) in others {
        converted.notes.push(format!(
            "{} was not imported (only one collection or spec per project); import it as its \
             own project",
            extra.display()
        ));
    }
    if collections.is_empty() && !environments.is_empty() {
        converted
            .notes
            .push("Postman environment files are only used with a Postman collection".into());
    }

    let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_owned(),
        None => slug(&converted.name, '-'),
    };
    validate_name(&name)?;
    if root.join(MANIFEST).is_file() {
        return Err(StoreError::SingleProjectWorkspace(root.to_path_buf()));
    }
    let dir = root.join(&name);
    if dir.exists() {
        return Err(StoreError::AlreadyExists(dir));
    }
    // Write everything; on failure, remove the half-written project.
    match write_project(&dir, &converted) {
        Ok(envs) => Ok(ImportReport {
            project: ProjectRef { name, dir },
            requests: converted.requests.len(),
            envs,
            notes: converted.notes,
        }),
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

fn write_project(dir: &Path, c: &Converted) -> Result<Vec<String>, StoreError> {
    fs::create_dir_all(dir.join(REQUESTS_DIR)).map_err(|e| StoreError::io(dir, e))?;
    fs::create_dir_all(dir.join(ENVS_DIR)).map_err(|e| StoreError::io(dir, e))?;

    // Environments; a `dev` one when the import has none.
    let mut env_names = Vec::new();
    let mut envs = c.envs.clone();
    if envs.is_empty() {
        envs.push(ConvertedEnv {
            name: "dev".into(),
            ..Default::default()
        });
    }
    for env in &mut envs {
        let mut name = env.name.clone();
        let mut n = 2;
        while env_names.contains(&name) {
            name = format!("{}-{n}", env.name);
            n += 1;
        }
        let path = dir.join(ENVS_DIR).join(format!("{name}.yaml"));
        write(&path, &yaml(&path, &env.file)?)?;
        if !env.secrets.variables.is_empty() {
            let path = dir
                .join(ENVS_DIR)
                .join(format!("{name}{SECRET_SUFFIX}.yaml"));
            write(&path, &yaml(&path, &env.secrets)?)?;
        }
        env_names.push(name);
    }

    let mut manifest = c.manifest.clone();
    manifest.default_env = env_names.first().cloned();
    let path = dir.join(MANIFEST);
    write(
        &path,
        &format!("# Imported from {}.\n{}", c.source, yaml(&path, &manifest)?),
    )?;
    write(
        &dir.join(".gitignore"),
        &format!("{ENVS_DIR}/*{SECRET_SUFFIX}.yaml\n"),
    )?;
    for (name, spec) in &c.requests {
        store::create_request(dir, name, spec)?;
    }
    if !c.notes.is_empty() {
        let mut text = format!(
            "These parts of {} were not converted, or were changed:\n\n",
            c.source
        );
        for n in &c.notes {
            text.push_str(&format!("- {n}\n"));
        }
        write(&dir.join(NOTES_FILE), &text)?;
    }
    Ok(env_names)
}

fn write(path: &Path, text: &str) -> Result<(), StoreError> {
    fs::write(path, text).map_err(|e| StoreError::io(path, e))
}

/// `~/x` → `$HOME/x`.
fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(p),
    }
}

/// The file itself, or the JSON and YAML files directly inside a folder.
fn import_files(path: &Path) -> Result<Vec<PathBuf>, StoreError> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|e| StoreError::io(path, e))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x == "json" || x == "yaml" || x == "yml")
            })
            .collect();
        files.sort();
        Ok(files)
    } else if path.is_file() {
        Ok(vec![path.to_path_buf()])
    } else {
        Err(StoreError::Io {
            path: path.to_path_buf(),
            message: "no such file or folder".into(),
        })
    }
}

/// A JSON or YAML document (YAML is a superset of JSON, but JSON is tried first
/// for its better error messages).
fn read_document(file: &Path) -> Result<Value, StoreError> {
    let text = fs::read_to_string(file).map_err(|e| StoreError::io(file, e))?;
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str::<Value>(text) {
        Ok(v) => Ok(v),
        Err(json_err) => {
            let is_yaml = file.extension().is_some_and(|x| x == "yaml" || x == "yml");
            serde_yaml::from_str::<Value>(text).map_err(|yaml_err| StoreError::Parse {
                path: file.to_path_buf(),
                message: if is_yaml {
                    yaml_err.to_string()
                } else {
                    json_err.to_string()
                },
            })
        }
    }
}

fn yaml<T: serde::Serialize>(path: &Path, value: &T) -> Result<String, StoreError> {
    serde_yaml::to_string(value).map_err(|e| StoreError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}
