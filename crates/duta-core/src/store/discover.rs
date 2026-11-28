use std::fs;
use std::path::{Path, PathBuf};

use super::MANIFEST;
use crate::error::StoreError;
use crate::model::{ProjectRef, Workspace};

/// Finds the workspace root and scans it.
pub fn discover(explicit: Option<&Path>) -> Result<Workspace, StoreError> {
    scan(&resolve_root(explicit)?)
}

/// Picks the workspace root: `explicit` (from `--dir`), then `./.duta`, then
/// [`default_root`], which is created if missing.
pub fn resolve_root(explicit: Option<&Path>) -> Result<PathBuf, StoreError> {
    if let Some(dir) = explicit {
        return if dir.is_dir() {
            Ok(dir.to_path_buf())
        } else {
            Err(StoreError::WorkspaceNotFound(dir.to_path_buf()))
        };
    }
    let local = Path::new(".duta");
    if local.is_dir() {
        return Ok(local.to_path_buf());
    }
    let root = default_root().ok_or(StoreError::NoConfigDir)?;
    fs::create_dir_all(&root).map_err(|e| StoreError::io(&root, e))?;
    Ok(root)
}

/// The global workspace: `$XDG_CONFIG_HOME/duta` or `~/.config/duta` on Unix
/// (macOS included, because these are user-edited files), and `%APPDATA%\duta` on
/// Windows.
pub fn default_root() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        dirs::config_dir()
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
    };
    base.map(|b| b.join("duta"))
}

/// Lists the projects in `root`. If `root` contains `duta.yaml`, it is a
/// single-project workspace. Otherwise every non-hidden subdirectory containing
/// `duta.yaml` is a project.
pub fn scan(root: &Path) -> Result<Workspace, StoreError> {
    if !root.is_dir() {
        return Err(StoreError::WorkspaceNotFound(root.to_path_buf()));
    }
    let mut projects = Vec::new();
    if root.join(MANIFEST).is_file() {
        projects.push(ProjectRef {
            name: dir_name(root),
            dir: root.to_path_buf(),
        });
    } else {
        for entry in fs::read_dir(root).map_err(|e| StoreError::io(root, e))? {
            let dir = entry.map_err(|e| StoreError::io(root, e))?.path();
            let name = dir_name(&dir);
            if !name.starts_with('.') && dir.is_dir() && dir.join(MANIFEST).is_file() {
                projects.push(ProjectRef { name, dir });
            }
        }
        projects.sort();
    }
    Ok(Workspace {
        root: root.to_path_buf(),
        projects,
    })
}

pub(crate) fn dir_name(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
