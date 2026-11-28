//! Setting and removing one variable in an env file, keeping the rest of the file
//! (comments, order, formatting) as it is.
//!
//! The edit is line-based: it changes, inserts or deletes one line under the
//! top-level `variables:` map. The result is then parsed and checked. If the file
//! has a shape the line edit can't handle safely (a flow map with entries,
//! multi-line values…) or the check fails, the file is rewritten from its parsed
//! form instead. That is still correct but drops comments.

use std::fs;
use std::path::{Path, PathBuf};

use serde_yaml::{Mapping, Value};

use super::create::validate_name;
use super::request::write_atomic;
use super::{ENVS_DIR, SECRET_SUFFIX};
use crate::error::StoreError;
use crate::model::{EnvFile, SecretFile};

/// Sets (`Some`) or removes (`None`) `name` in `envs/<env>.yaml`, or in
/// `envs/<env>.secret.yaml` when `secret` is true (created if needed). Returns
/// the file written.
pub fn set_env_var(
    project_dir: &Path,
    env: &str,
    name: &str,
    value: Option<&str>,
    secret: bool,
) -> Result<PathBuf, StoreError> {
    validate_name(env)?;
    if !crate::vars::is_identifier(name) {
        return Err(StoreError::InvalidName {
            name: name.into(),
            reason: "variable names use letters, digits, '_', '.' and '-'".into(),
        });
    }
    let dir = project_dir.join(ENVS_DIR);
    let path = if secret {
        dir.join(format!("{env}{SECRET_SUFFIX}.yaml"))
    } else {
        dir.join(format!("{env}.yaml"))
    };
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if value.is_none() {
                return Ok(path); // nothing to remove
            }
            fs::create_dir_all(&dir).map_err(|e| StoreError::io(&dir, e))?;
            if secret {
                format!(
                    "# Secret values for the {env:?} environment. Keep this file out of git.\n\
                     variables: {{}}\n"
                )
            } else {
                "variables: {}\n".into()
            }
        }
        Err(e) => return Err(StoreError::io(&path, e)),
    };
    let updated = edit(&text, name, value, secret).map_err(|message| StoreError::Parse {
        path: path.clone(),
        message,
    })?;
    write_atomic(&path, &updated)?;
    Ok(path)
}

/// The new file text: the line edit if it checks out, else a rewrite.
fn edit(text: &str, name: &str, value: Option<&str>, secret: bool) -> Result<String, String> {
    let original = parse(text)?;
    let mut expected = original.clone();
    let vars = variables_mut(&mut expected)?;
    match value {
        Some(v) => {
            // As it will read back: `7` is a number in YAML, `'007'` a string.
            let parsed = serde_yaml::from_str(&scalar(v)).unwrap_or(Value::String(v.into()));
            vars.insert(Value::String(name.into()), parsed);
        }
        None => {
            vars.remove(name);
        }
    }

    if let Some(edited) = edit_lines(text, name, value)
        && parse(&edited).ok().as_ref() == Some(&expected)
        && valid(&edited, secret)
    {
        return Ok(edited);
    }
    let rewritten = serde_yaml::to_string(&expected).map_err(|e| e.to_string())?;
    if valid(&rewritten, secret) {
        Ok(rewritten)
    } else {
        Err("the file could not be updated (unexpected structure)".into())
    }
}

fn parse(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(Value::Mapping(Mapping::new()));
    }
    let value: Value = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
    match value {
        Value::Null => Ok(Value::Mapping(Mapping::new())),
        v => Ok(v),
    }
}

fn variables_mut(doc: &mut Value) -> Result<&mut Mapping, String> {
    let Value::Mapping(root) = doc else {
        return Err("the file is not a YAML map".into());
    };
    let entry = root
        .entry(Value::String("variables".into()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if entry.is_null() {
        *entry = Value::Mapping(Mapping::new());
    }
    match entry {
        Value::Mapping(m) => Ok(m),
        _ => Err("`variables` is not a map".into()),
    }
}

/// The file still loads as an env (or secret) file.
fn valid(text: &str, secret: bool) -> bool {
    if text.trim().is_empty() {
        return true;
    }
    if secret {
        serde_yaml::from_str::<SecretFile>(text).is_ok()
    } else {
        serde_yaml::from_str::<EnvFile>(text).is_ok()
    }
}

/// A YAML scalar for `s`, quoted only when needed (`'8080'`, `'{{x}}'`).
/// A YAML scalar for `s`, written like the rest of duta's files: `7` and `true`
/// plain, other text quoted only when needed (`'{{x}}'`).
fn scalar(s: &str) -> String {
    serde_yaml::to_string(&crate::model::Scalar(s.to_owned()))
        .map(|y| y.trim_end().to_owned())
        .unwrap_or_else(|_| format!("{s:?}"))
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// The key of a `key: value` line, without quotes.
fn key_of(line: &str) -> Option<String> {
    let body = line.trim_start();
    let (key, _) = body.split_once(':')?;
    let key = key.trim();
    let unquoted = key
        .strip_prefix('"')
        .and_then(|k| k.strip_suffix('"'))
        .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
        .unwrap_or(key);
    Some(unquoted.to_owned())
}

/// The line edit. `None` means "can't do this safely; rewrite instead".
fn edit_lines(text: &str, name: &str, value: Option<&str>) -> Option<String> {
    if value.is_some_and(|v| v.contains('\n')) {
        return None;
    }
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    if let Some(last) = lines.last_mut()
        && !last.ends_with('\n')
    {
        last.push('\n');
    }
    let entry = |indent: &str| {
        format!(
            "{indent}{}: {}\n",
            scalar(name),
            scalar(value.unwrap_or(""))
        )
    };

    let header = lines
        .iter()
        .position(|l| indent_of(l) == 0 && l.starts_with("variables:"));
    let Some(h) = header else {
        // No `variables:` key yet.
        value?;
        lines.push("variables:\n".into());
        lines.push(entry("  "));
        return Some(lines.concat());
    };

    let rest = lines[h]["variables:".len()..].trim();
    let rest = if rest.starts_with('#') { "" } else { rest };
    match rest {
        "" => {}
        "{}" => {
            value?;
            lines[h] = "variables:\n".into();
            lines.insert(h + 1, entry("  "));
            return Some(lines.concat());
        }
        _ => return None, // a flow map with entries
    }

    // The block under the header: indented lines, blank lines and comments.
    let mut child_indent: Option<usize> = None;
    let mut entries: Vec<usize> = Vec::new();
    let mut i = h + 1;
    while i < lines.len() {
        let l = &lines[i];
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            i += 1;
            continue;
        }
        let ind = indent_of(l);
        if ind == 0 {
            break;
        }
        match child_indent {
            None => {
                child_indent = Some(ind);
                entries.push(i);
            }
            Some(c) if ind == c => entries.push(i),
            Some(c) if ind > c => {
                // A continuation of the previous entry (a multi-line value).
                if entries.last().and_then(|&e| key_of(&lines[e])).as_deref() == Some(name) {
                    return None;
                }
            }
            Some(_) => return None, // odd indentation
        }
        i += 1;
    }
    let indent = " ".repeat(child_indent.unwrap_or(2));

    match entries
        .iter()
        .find(|&&e| key_of(&lines[e]).as_deref() == Some(name))
    {
        Some(&e) => match value {
            Some(_) => lines[e] = entry(&indent),
            None => {
                lines.remove(e);
                if entries.len() == 1 {
                    lines[h] = "variables: {}\n".into();
                }
            }
        },
        None => {
            value?;
            let at = entries.last().map_or(h + 1, |&e| e + 1);
            lines.insert(at, entry(&indent));
        }
    }
    Some(lines.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, name: &str, value: &str) -> String {
        edit(text, name, Some(value), false).unwrap()
    }

    #[test]
    fn replaces_a_value_and_keeps_comments() {
        let text = "# dev env\nvariables:\n  server: a.example # main\n  # the user\n  username: demo\nsecrets: [password]\n";
        assert_eq!(
            set(text, "username", "ann"),
            "# dev env\nvariables:\n  server: a.example # main\n  # the user\n  username: ann\nsecrets: [password]\n"
        );
    }

    #[test]
    fn numbers_are_plain_and_comments_stay() {
        let text = "# dev\nvariables:\n  port: 80 # http\n  host: x\n";
        assert_eq!(
            set(text, "port", "8080"),
            "# dev\nvariables:\n  port: 8080\n  host: x\n"
        );
        assert_eq!(
            set(text, "zip", "007"),
            "# dev\nvariables:\n  port: 80 # http\n  host: x\n  zip: '007'\n"
        );
    }

    #[test]
    fn adds_after_the_last_entry_with_the_same_indent() {
        let text = "variables:\n    server: a\n\n# trailing\nsecrets: []\n";
        assert_eq!(
            set(text, "token", "t1"),
            "variables:\n    server: a\n    token: t1\n\n# trailing\nsecrets: []\n"
        );
    }

    #[test]
    fn fills_an_empty_map_or_a_missing_key() {
        assert_eq!(
            set("# x\nvariables: {}\nsecrets: []\n", "a", "1"),
            "# x\nvariables:\n  a: 1\nsecrets: []\n"
        );
        assert_eq!(
            set("secrets: []", "a", "b"),
            "secrets: []\nvariables:\n  a: b\n"
        );
        assert_eq!(set("", "a", "b"), "variables:\n  a: b\n");
    }

    #[test]
    fn quotes_values_that_need_it() {
        let out = set("variables:\n  a: x\n", "a", "{{token}}");
        assert_eq!(out, "variables:\n  a: '{{token}}'\n");
        let out = set("variables:\n  a: x\n", "a", "true");
        assert_eq!(out, "variables:\n  a: true\n");
        let out = set("variables:\n  a: x\n", "a", "k: v # not a comment");
        assert_eq!(
            parse(&out).unwrap()["variables"]["a"],
            Value::from("k: v # not a comment")
        );
    }

    #[test]
    fn matches_quoted_keys() {
        assert_eq!(
            set("variables:\n  \"api-key\": old\n", "api-key", "new"),
            "variables:\n  api-key: new\n"
        );
    }

    #[test]
    fn removes_entries() {
        let text = "variables:\n  a: 1\n  b: 2 # keep\nsecrets: []\n";
        assert_eq!(
            edit(text, "a", None, false).unwrap(),
            "variables:\n  b: 2 # keep\nsecrets: []\n"
        );
        assert_eq!(
            edit("variables:\n  a: 1\n", "a", None, false).unwrap(),
            "variables: {}\n"
        );
        assert_eq!(
            edit("variables:\n  a: 1\n", "zzz", None, false).unwrap(),
            "variables:\n  a: 1\n"
        );
    }

    #[test]
    fn falls_back_to_a_rewrite_for_flow_maps_and_multiline_values() {
        let out = set("variables: {a: 1}\n", "b", "2");
        let doc = parse(&out).unwrap();
        assert_eq!(doc["variables"]["a"], Value::from(1));
        assert_eq!(doc["variables"]["b"], Value::from(2));

        let out = set("variables:\n  a: |\n    line1\n    line2\n", "a", "x");
        assert_eq!(parse(&out).unwrap()["variables"]["a"], Value::from("x"));
    }

    #[test]
    fn rejects_files_that_are_not_maps() {
        assert!(edit("- a\n- b\n", "a", Some("1"), false).is_err());
        assert!(edit("variables: [1]\n", "a", Some("1"), false).is_err());
    }
}
