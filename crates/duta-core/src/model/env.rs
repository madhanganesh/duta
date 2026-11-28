use std::path::PathBuf;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::Scalar;

/// The contents of `envs/<name>.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvFile {
    #[serde(default)]
    pub variables: IndexMap<String, Scalar>,
    /// Names whose values must come from `<name>.secret.yaml` or `DUTA_<NAME>`.
    #[serde(default)]
    pub secrets: Vec<String>,
}

/// The contents of `envs/<name>.secret.yaml` (gitignored).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretFile {
    #[serde(default)]
    pub variables: IndexMap<String, Scalar>,
}

/// A loaded environment, with its secret file merged in.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub name: String,
    pub file: PathBuf,
    pub variables: IndexMap<String, Scalar>,
    pub secret_names: Vec<String>,
    pub secret_values: IndexMap<String, Scalar>,
}
