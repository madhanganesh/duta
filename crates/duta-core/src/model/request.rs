use std::fmt;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::Scalar;
use crate::capture::parse_capture;
use crate::vars::Template;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Method {
    #[serde(rename = "GET", alias = "get")]
    Get,
    #[serde(rename = "POST", alias = "post")]
    Post,
    #[serde(rename = "PUT", alias = "put")]
    Put,
    #[serde(rename = "PATCH", alias = "patch")]
    Patch,
    #[serde(rename = "DELETE", alias = "delete")]
    Delete,
    #[serde(rename = "HEAD", alias = "head")]
    Head,
    #[serde(rename = "OPTIONS", alias = "options")]
    Options,
}

impl Method {
    pub const ALL: [Method; 7] = [
        Method::Get,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
        Method::Head,
        Method::Options,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A request body. In YAML it is a single-key map: `json:`, `text:` or `form:`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Body {
    Json(serde_json::Value),
    Text(String),
    Form(IndexMap<String, Scalar>),
}

impl Body {
    pub fn kind(&self) -> &'static str {
        match self {
            Body::Json(_) => "json",
            Body::Text(_) => "text",
            Body::Form(_) => "form",
        }
    }
}

/// A saved, templated request: the contents of `requests/<name>.yaml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestSpec {
    /// Optional. The file stem is authoritative; a mismatch produces a warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub method: Method,
    pub url: String,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub query: IndexMap<String, Scalar>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub headers: IndexMap<String, Scalar>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "serde_yaml::with::singleton_map"
    )]
    pub body: Option<Body>,
    /// Variable name → capture expression (`$.json.path`, `header:<Name>` or `status`).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub capture: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl RequestSpec {
    /// Checks every template and capture expression. Variables don't have to exist,
    /// because they may be captured at runtime. Returns one message per problem.
    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut check = |at: &str, text: &str| {
            if let Err(e) = Template::parse(text) {
                errors.push(format!("{at}: {e}"));
            }
        };
        check("url", &self.url);
        for (k, v) in &self.query {
            check(&format!("query.{k} (name)"), k);
            check(&format!("query.{k}"), v.as_str());
        }
        for (k, v) in &self.headers {
            check(&format!("headers.{k} (name)"), k);
            check(&format!("headers.{k}"), v.as_str());
        }
        match &self.body {
            Some(Body::Json(value)) => check_json(&mut check, "body.json", value),
            Some(Body::Text(text)) => check("body.text", text),
            Some(Body::Form(form)) => {
                for (k, v) in form {
                    check(&format!("body.form.{k}"), v.as_str());
                }
            }
            None => {}
        }
        for (var, expr) in &self.capture {
            if !crate::vars::is_identifier(var) {
                errors.push(format!("capture.{var}: invalid variable name"));
            }
            if let Err(e) = parse_capture(expr) {
                errors.push(format!("capture.{var}: {e}"));
            }
        }
        errors
    }
}

fn check_json(check: &mut impl FnMut(&str, &str), at: &str, value: &serde_json::Value) {
    match value {
        serde_json::Value::String(s) => check(at, s),
        serde_json::Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                check_json(check, &format!("{at}[{i}]"), v);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                check(&format!("{at}.{k} (key)"), k);
                check_json(check, &format!("{at}.{k}"), v);
            }
        }
        _ => {}
    }
}

/// One sidebar entry. A broken file is kept as `Invalid` so that the other requests
/// still load.
#[derive(Debug, Clone, PartialEq)]
pub enum RequestSlot {
    Ok {
        name: String,
        file: PathBuf,
        spec: Box<RequestSpec>,
    },
    Invalid {
        name: String,
        file: PathBuf,
        error: String,
    },
}

impl RequestSlot {
    pub fn name(&self) -> &str {
        match self {
            RequestSlot::Ok { name, .. } | RequestSlot::Invalid { name, .. } => name,
        }
    }

    pub fn file(&self) -> &Path {
        match self {
            RequestSlot::Ok { file, .. } | RequestSlot::Invalid { file, .. } => file,
        }
    }

    pub fn spec(&self) -> Option<&RequestSpec> {
        match self {
            RequestSlot::Ok { spec, .. } => Some(spec),
            RequestSlot::Invalid { .. } => None,
        }
    }
}
