//! Error types. All of them are `Clone`, so they can travel inside UI events.

use std::path::PathBuf;

/// Errors from finding, loading or writing workspace files.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("workspace directory not found: {}", .0.display())]
    WorkspaceNotFound(PathBuf),
    #[error("could not determine a config directory; pass --dir")]
    NoConfigDir,
    #[error("{}: {message}", path.display())]
    Io { path: PathBuf, message: String },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error("invalid name {name:?}: {reason}")]
    InvalidName { name: String, reason: String },
    #[error("{} already exists", .0.display())]
    AlreadyExists(PathBuf),
    #[error(
        "{} is itself a project; to hold several projects, point --dir at a parent directory",
        .0.display()
    )]
    SingleProjectWorkspace(PathBuf),
}

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>, err: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            message: err.to_string(),
        }
    }
}

/// Errors from parsing a `{{…}}` template. Offsets are byte offsets into the input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("unclosed '{{{{' at offset {offset}")]
    Unclosed { offset: usize },
    #[error("empty '{{{{}}}}' at offset {offset}")]
    Empty { offset: usize },
    #[error("invalid variable name {name:?} at offset {offset}")]
    InvalidName { name: String, offset: usize },
    #[error(
        "unknown built-in {name:?} at offset {offset} (expected $uuid, $timestamp, $now_iso or $env.NAME)"
    )]
    UnknownBuiltin { name: String, offset: usize },
}

/// Errors from parsing or applying a capture rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    #[error("invalid JSONPath {expr:?}: {message}")]
    InvalidJsonPath { expr: String, message: String },
    #[error("invalid capture {0:?} (expected a JSONPath like $.id, header:<Name> or status)")]
    InvalidExpr(String),
    #[error("{var}: {expr} matched nothing")]
    NoMatch { var: String, expr: String },
    #[error("{var}: {expr} matched {count} values (expected one)")]
    Ambiguous {
        var: String,
        expr: String,
        count: usize,
    },
    #[error("{var}: the response body is not JSON")]
    NotJson { var: String },
    #[error("{var}: no {header} header in the response")]
    NoHeader { var: String, header: String },
}

/// Errors from resolving a request's `{{variables}}`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// Every missing variable, sorted and de-duplicated.
    #[error("missing variables: {}", .0.join(", "))]
    Missing(Vec<String>),
    #[error("variable cycle: {}", .0.join(" → "))]
    Cycle(Vec<String>),
    #[error("variable {0:?} nests more than 8 levels deep")]
    TooDeep(String),
    #[error("{{{{{0}:json}}}}: value is not valid JSON")]
    NotJson(String),
    #[error("{at}: {error}")]
    Template { at: String, error: TemplateError },
    #[error("invalid URL {url:?}: {message}")]
    InvalidUrl { url: String, message: String },
    #[error("invalid header {name:?}: {message}")]
    InvalidHeader { name: String, message: String },
}

/// Errors from sending a request. reqwest's error type stays out of the public API.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    #[error("request timed out after {}", crate::http::format_elapsed(*.0))]
    Timeout(std::time::Duration),
    #[error("could not connect: {0}")]
    Connect(String),
    #[error("redirect error: {0}")]
    Redirect(String),
    #[error("error reading body: {0}")]
    Body(String),
    #[error("request failed: {0}")]
    Other(String),
    #[error("http client setup failed: {0}")]
    Builder(String),
}
