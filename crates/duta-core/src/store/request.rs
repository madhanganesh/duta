//! Creating and saving request files.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::REQUESTS_DIR;
use super::create::validate_name;
use crate::error::StoreError;
use crate::model::RequestSpec;

/// Writes a new `requests/<name>.yaml`. Fails if it already exists.
pub fn create_request(
    project_dir: &Path,
    name: &str,
    spec: &RequestSpec,
) -> Result<PathBuf, StoreError> {
    validate_name(name)?;
    let dir = project_dir.join(REQUESTS_DIR);
    fs::create_dir_all(&dir).map_err(|e| StoreError::io(&dir, e))?;
    let path = dir.join(format!("{name}.yaml"));
    if path.exists() {
        return Err(StoreError::AlreadyExists(path));
    }
    write_atomic(&path, &to_yaml(spec, &path)?)?;
    Ok(path)
}

/// Overwrites a request file atomically: a temporary file in the same directory is
/// written, then renamed over the original, so a crash never leaves half a file.
///
/// The file is rewritten from `spec`, so comments in it are not kept.
pub fn save_request(path: &Path, spec: &RequestSpec) -> Result<(), StoreError> {
    write_atomic(path, &to_yaml(spec, path)?)
}

fn to_yaml(spec: &RequestSpec, path: &Path) -> Result<String, StoreError> {
    serde_yaml::to_string(spec).map_err(|e| StoreError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

pub(super) fn write_atomic(path: &Path, contents: &str) -> Result<(), StoreError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{file_name}.tmp"));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(StoreError::io(path, e));
    }
    Ok(())
}

/// Renames `requests/<old>.yaml` to `requests/<new>.yaml`, and the entry in the
/// manifest's `order:` list if it is there. Returns the new path.
pub fn rename_request(project_dir: &Path, old: &str, new: &str) -> Result<PathBuf, StoreError> {
    validate_name(new)?;
    let dir = project_dir.join(REQUESTS_DIR);
    let from = dir.join(format!("{old}.yaml"));
    let to = dir.join(format!("{new}.yaml"));
    if to.exists() && old != new {
        return Err(StoreError::AlreadyExists(to));
    }
    fs::rename(&from, &to).map_err(|e| StoreError::io(&from, e))?;
    rename_in_order(project_dir, old, new)?;
    Ok(to)
}

/// Replaces `old` with `new` in `duta.yaml`'s `order:` list, editing only that
/// list so comments stay. Falls back to rewriting the manifest if needed.
fn rename_in_order(project_dir: &Path, old: &str, new: &str) -> Result<(), StoreError> {
    use crate::model::ProjectManifest;
    let path = project_dir.join(super::MANIFEST);
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(()); // no manifest, nothing to update
    };
    let parse = |t: &str| serde_yaml::from_str::<ProjectManifest>(t).ok();
    let Some(mut expected) = parse(&text) else {
        return Ok(()); // a broken manifest is reported on load; leave it alone
    };
    if !expected.order.iter().any(|n| n == old) {
        return Ok(());
    }
    for n in &mut expected.order {
        if n == old {
            *n = new.to_owned();
        }
    }

    // Whole-word replacement on the `order:` line and the `- item` lines under it.
    let word = |line: &str| -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(i) = rest.find(old) {
            let before = rest[..i].chars().last();
            let after = rest[i + old.len()..].chars().next();
            let boundary = |c: Option<char>| {
                c.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            };
            out.push_str(&rest[..i]);
            out.push_str(if boundary(before) && boundary(after) {
                new
            } else {
                old
            });
            rest = &rest[i + old.len()..];
        }
        out.push_str(rest);
        out
    };
    let mut in_order = false;
    let edited: String = text
        .split_inclusive('\n')
        .map(|line| {
            let top_level = !line.starts_with([' ', '\t', '-']) && !line.trim().is_empty();
            if top_level {
                in_order = line.starts_with("order:");
            }
            if in_order && !line.trim_start().starts_with('#') {
                word(line)
            } else {
                line.to_owned()
            }
        })
        .collect();
    let updated = if parse(&edited).as_ref() == Some(&expected) {
        edited
    } else {
        serde_yaml::to_string(&expected).map_err(|e| StoreError::Parse {
            path: path.clone(),
            message: e.to_string(),
        })?
    };
    write_atomic(&path, &updated)
}
