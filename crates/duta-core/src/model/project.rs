use std::path::PathBuf;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::{Environment, RequestSlot, Scalar};

/// A directory holding one or more projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub root: PathBuf,
    /// Sorted by name.
    pub projects: Vec<ProjectRef>,
}

impl Workspace {
    /// True when the root directory is itself a project (it contains `duta.yaml`).
    pub fn is_single_project(&self) -> bool {
        self.projects.len() == 1 && self.projects[0].dir == self.root
    }

    pub fn find(&self, name: &str) -> Option<&ProjectRef> {
        self.projects.iter().find(|p| p.name == name)
    }
}

/// A project known to the workspace but not necessarily loaded. `name` is the
/// directory name, which is the project's identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectRef {
    pub name: String,
    pub dir: PathBuf,
}

/// The contents of `duta.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    /// Display name. Defaults to the directory name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_env: Option<String>,
    /// Project-level defaults, overridden by environment values.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub variables: IndexMap<String, Scalar>,
    /// Sidebar order. Requests not listed here follow alphabetically.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

/// A fully loaded project.
#[derive(Debug, Clone)]
pub struct Project {
    pub dir: PathBuf,
    /// The directory name, which is the project's identity.
    pub name: String,
    pub manifest: ProjectManifest,
    /// Sorted by name.
    pub envs: IndexMap<String, Environment>,
    /// Sidebar order.
    pub requests: Vec<RequestSlot>,
    /// Problems that didn't stop the load (unknown names in `order`, bad env files…).
    pub warnings: Vec<String>,
}

impl Project {
    pub fn display_name(&self) -> &str {
        self.manifest.name.as_deref().unwrap_or(&self.name)
    }

    pub fn env_names(&self) -> impl Iterator<Item = &str> {
        self.envs.keys().map(String::as_str)
    }

    pub fn request_index(&self, name: &str) -> Option<usize> {
        self.requests.iter().position(|r| r.name() == name)
    }

    /// The environment to select when none was chosen: `default_env` if it exists,
    /// otherwise the first one.
    pub fn default_env(&self) -> Option<&str> {
        self.manifest
            .default_env
            .as_deref()
            .filter(|e| self.envs.contains_key(*e))
            .or_else(|| self.envs.keys().next().map(String::as_str))
    }
}
