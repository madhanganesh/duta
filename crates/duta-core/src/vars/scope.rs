//! Variable scopes: the layered set of values a request is resolved against.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::Value;

use crate::model::{Environment, Project};

/// Where a variable's value came from, highest precedence first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layer {
    /// Captured from a response, or set by hand at runtime.
    Runtime,
    /// `<env>.secret.yaml` or a `DUTA_<NAME>` process variable.
    Secret,
    /// `envs/<env>.yaml`.
    Env,
    /// `duta.yaml`.
    Project,
}

impl Layer {
    pub fn label(self) -> &'static str {
        match self {
            Layer::Runtime => "runtime",
            Layer::Secret => "secret",
            Layer::Env => "env",
            Layer::Project => "project",
        }
    }
}

/// Runtime values, per environment. Values may be any JSON (a captured id is a
/// number, for example).
pub type RuntimeVars = IndexMap<String, Value>;

/// How `{{$env.X}}` and `DUTA_*` secrets are read. Tests substitute a map.
#[derive(Debug, Clone, Default)]
enum ProcessEnv {
    #[default]
    Real,
    Fake(HashMap<String, String>),
}

impl ProcessEnv {
    fn get(&self, name: &str) -> Option<String> {
        match self {
            ProcessEnv::Real => std::env::var(name).ok(),
            ProcessEnv::Fake(map) => map.get(name).cloned(),
        }
    }
}

/// An owned snapshot of every variable layer for one project and environment.
#[derive(Debug, Clone, Default)]
pub struct VarScope {
    vars: IndexMap<String, (Value, Layer)>,
    secret_names: HashSet<String>,
    missing_secrets: Vec<String>,
    process: ProcessEnv,
}

/// One row of the effective variable table (for the Variables modal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveVar {
    pub name: String,
    /// The value as text, or `••••` for secrets.
    pub display: String,
    pub layer: Option<Layer>,
    pub secret: bool,
    /// A declared secret with no value.
    pub missing: bool,
}

/// The process variable that overrides a secret: `DUTA_` plus the name in upper
/// snake case (`api-key` → `DUTA_API_KEY`).
pub fn secret_env_var(name: &str) -> String {
    let snake: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("DUTA_{snake}")
}

impl VarScope {
    /// Builds the scope from the real process environment.
    pub fn build(project: &Project, env: Option<&Environment>, runtime: &RuntimeVars) -> Self {
        Self::build_inner(project, env, runtime, ProcessEnv::Real)
    }

    /// Like [`VarScope::build`], but reads process variables from `process`.
    pub fn build_with_process_env(
        project: &Project,
        env: Option<&Environment>,
        runtime: &RuntimeVars,
        process: HashMap<String, String>,
    ) -> Self {
        Self::build_inner(project, env, runtime, ProcessEnv::Fake(process))
    }

    fn build_inner(
        project: &Project,
        env: Option<&Environment>,
        runtime: &RuntimeVars,
        process: ProcessEnv,
    ) -> Self {
        let mut scope = VarScope {
            process,
            ..Default::default()
        };
        // Lowest precedence first; later layers overwrite.
        for (k, v) in &project.manifest.variables {
            scope.set(k, Value::String(v.0.clone()), Layer::Project);
        }
        if let Some(env) = env {
            for (k, v) in &env.variables {
                scope.set(k, Value::String(v.0.clone()), Layer::Env);
            }
            // A secret's value: DUTA_<NAME>, then <env>.secret.yaml.
            let mut secrets: Vec<&str> = env.secret_names.iter().map(String::as_str).collect();
            secrets.extend(env.secret_values.keys().map(String::as_str));
            for name in secrets {
                if !scope.secret_names.insert(name.to_owned()) {
                    continue;
                }
                let value = scope
                    .process
                    .get(&secret_env_var(name))
                    .or_else(|| env.secret_values.get(name).map(|v| v.0.clone()));
                match value {
                    Some(v) => scope.set(name, Value::String(v), Layer::Secret),
                    None => scope.missing_secrets.push(name.to_owned()),
                }
            }
        }
        for (k, v) in runtime {
            scope.set(k, v.clone(), Layer::Runtime);
        }
        scope
    }

    fn set(&mut self, name: &str, value: Value, layer: Layer) {
        self.vars.insert(name.to_owned(), (value, layer));
    }

    pub fn lookup(&self, name: &str) -> Option<(&Value, Layer)> {
        self.vars.get(name).map(|(v, l)| (v, *l))
    }

    pub fn is_secret(&self, name: &str) -> bool {
        self.secret_names.contains(name)
    }

    /// Reads a process variable (for `{{$env.X}}`).
    pub fn process_var(&self, name: &str) -> Option<String> {
        self.process.get(name)
    }

    /// Values of every secret in scope, for redaction.
    pub fn secret_values(&self) -> Vec<String> {
        self.secret_names
            .iter()
            .filter_map(|n| self.vars.get(n))
            .map(|(v, _)| value_to_string(v))
            .filter(|v| !v.is_empty())
            .collect()
    }

    /// Every variable with its winning value, sorted by name.
    pub fn effective(&self) -> Vec<EffectiveVar> {
        let mut rows: Vec<EffectiveVar> = self
            .vars
            .iter()
            .map(|(name, (value, layer))| {
                let secret = self.is_secret(name);
                EffectiveVar {
                    name: name.clone(),
                    display: if secret {
                        crate::vars::MASK.to_owned()
                    } else {
                        value_to_string(value)
                    },
                    layer: Some(*layer),
                    secret,
                    missing: false,
                }
            })
            .collect();
        rows.extend(
            self.missing_secrets
                .iter()
                .filter(|n| !self.vars.contains_key(*n))
                .map(|name| EffectiveVar {
                    name: name.clone(),
                    display: String::new(),
                    layer: None,
                    secret: true,
                    missing: true,
                }),
        );
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        rows
    }
}

/// A string is inserted raw; anything else in its compact JSON form.
pub fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
