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

/// Deletes a request's file (`file`, as loaded) and its entry in the manifest's
/// `order:` list. Works for files with errors too.
pub fn delete_request(project_dir: &Path, name: &str, file: &Path) -> Result<(), StoreError> {
    match fs::remove_file(file) {
        Ok(()) => {}
        // Already gone (deleted outside duta): still tidy up the order list.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(StoreError::io(file, e)),
    }
    remove_from_order(project_dir, name)
}

/// Removes `name` from `duta.yaml`'s `order:` list, editing only that list so
/// comments stay. Falls back to rewriting the manifest if needed.
fn remove_from_order(project_dir: &Path, name: &str) -> Result<(), StoreError> {
    use crate::model::ProjectManifest;
    let path = project_dir.join(super::MANIFEST);
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(());
    };
    let parse = |t: &str| serde_yaml::from_str::<ProjectManifest>(t).ok();
    let Some(mut expected) = parse(&text) else {
        return Ok(());
    };
    if !expected.order.iter().any(|n| n == name) {
        return Ok(());
    }
    expected.order.retain(|n| n != name);

    let item = |s: &str| s.trim().trim_matches(['"', '\'']).to_owned();
    let mut in_order = false;
    let mut edited = String::new();
    for line in text.split_inclusive('\n') {
        let top_level = !line.starts_with([' ', '\t', '-']) && !line.trim().is_empty();
        if top_level {
            in_order = line.starts_with("order:");
        }
        if !in_order {
            edited.push_str(line);
            continue;
        }
        let (content, comment) = match line.find(" #") {
            Some(i) => (&line[..i], &line[i..]),
            None => (line.trim_end_matches('\n'), ""),
        };
        let newline = if line.ends_with('\n') { "\n" } else { "" };
        // Block list: drop the `- name` line.
        if let Some(entry) = content.trim_start().strip_prefix('-')
            && item(entry) == name
        {
            continue;
        }
        // Flow list on the `order:` line: rebuild the brackets without `name`.
        if let (Some(open), Some(close)) = (content.find('['), content.rfind(']')) {
            let kept: Vec<&str> = content[open + 1..close]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty() && item(s) != name)
                .collect();
            edited.push_str(&format!(
                "{}[{}]{}{}",
                &content[..open],
                kept.join(", "),
                &content[close + 1..],
                comment.trim_end_matches('\n')
            ));
            edited.push_str(newline);
            continue;
        }
        edited.push_str(line);
    }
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
