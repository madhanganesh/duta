//! Resolution: turning a templated [`RequestSpec`] into a concrete request.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::Url;
use reqwest::header::{HeaderName, HeaderValue};
use serde_json::Value;

use super::scope::value_to_string;
use super::{Builtin, MASK, Segment, Template, VarRef, VarScope};
use crate::error::ResolveError;
use crate::model::{Body, Method, RequestSpec};

/// How deeply variables may reference other variables.
pub const MAX_DEPTH: usize = 8;

/// A request with every variable substituted, ready to send.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRequest {
    pub name: String,
    pub method: Method,
    /// Query parameters already appended.
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: ResolvedBody,
    pub timeout: Option<Duration>,
    /// Secret values in scope, for [`ResolvedRequest::redacted`].
    secret_values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedBody {
    None,
    Json(Value),
    Text(String),
    Form(Vec<(String, String)>),
}

impl ResolvedRequest {
    /// Replaces every secret value in `text` with `••••`.
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for secret in &self.secret_values {
            out = out.replace(secret.as_str(), MASK);
        }
        out
    }

    /// The method and URL with secrets masked: `GET https://…`.
    pub fn summary(&self) -> String {
        format!("{} {}", self.method, self.redact(self.url.as_str()))
    }

    /// A copy safe to log or display: secrets in the URL, headers and body are
    /// replaced with `••••`.
    pub fn redacted(&self) -> ResolvedRequest {
        let r = |s: &str| self.redact(s);
        ResolvedRequest {
            name: self.name.clone(),
            method: self.method,
            url: Url::parse(&r(self.url.as_str())).unwrap_or_else(|_| self.url.clone()),
            headers: self.headers.iter().map(|(k, v)| (r(k), r(v))).collect(),
            body: match &self.body {
                ResolvedBody::None => ResolvedBody::None,
                ResolvedBody::Json(v) => ResolvedBody::Json(redact_json(v, &r)),
                ResolvedBody::Text(t) => ResolvedBody::Text(r(t)),
                ResolvedBody::Form(f) => {
                    ResolvedBody::Form(f.iter().map(|(k, v)| (r(k), r(v))).collect())
                }
            },
            timeout: self.timeout,
            secret_values: Vec::new(),
        }
    }
}

fn redact_json(value: &Value, r: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::String(s) => Value::String(r(s)),
        Value::Array(items) => Value::Array(items.iter().map(|v| redact_json(v, r)).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (r(k), redact_json(v, r))).collect())
        }
        other => other.clone(),
    }
}

/// Resolves `spec` against `scope`. Missing variables are collected across the whole
/// request and reported together.
pub fn resolve(
    name: &str,
    spec: &RequestSpec,
    scope: &VarScope,
) -> Result<ResolvedRequest, ResolveError> {
    let mut r = Renderer {
        scope,
        missing: BTreeSet::new(),
    };

    let url = r.render("url", &spec.url)?;
    let mut query = Vec::with_capacity(spec.query.len());
    for (k, v) in &spec.query {
        let at = format!("query.{k}");
        query.push((r.render(&at, k)?, r.render(&at, v.as_str())?));
    }
    let mut headers = Vec::with_capacity(spec.headers.len());
    for (k, v) in &spec.headers {
        let at = format!("headers.{k}");
        headers.push((r.render(&at, k)?, r.render(&at, v.as_str())?));
    }
    let body = match &spec.body {
        None => ResolvedBody::None,
        Some(Body::Json(v)) => ResolvedBody::Json(r.render_json("body.json", v)?),
        Some(Body::Text(t)) => ResolvedBody::Text(r.render("body.text", t)?),
        Some(Body::Form(form)) => {
            let mut pairs = Vec::with_capacity(form.len());
            for (k, v) in form {
                let at = format!("body.form.{k}");
                pairs.push((r.render(&at, k)?, r.render(&at, v.as_str())?));
            }
            ResolvedBody::Form(pairs)
        }
    };

    if !r.missing.is_empty() {
        return Err(ResolveError::Missing(r.missing.into_iter().collect()));
    }

    let url = parse_url(&url, &query)?;
    for (k, v) in &headers {
        HeaderName::from_bytes(k.as_bytes()).map_err(|e| ResolveError::InvalidHeader {
            name: k.clone(),
            message: e.to_string(),
        })?;
        HeaderValue::from_str(v).map_err(|e| ResolveError::InvalidHeader {
            name: k.clone(),
            message: e.to_string(),
        })?;
    }

    Ok(ResolvedRequest {
        name: name.to_owned(),
        method: spec.method,
        url,
        headers,
        body,
        timeout: spec.timeout_ms.map(Duration::from_millis),
        secret_values: scope.secret_values(),
    })
}

/// The variables `spec` needs that `scope` can't provide, for UI hints.
pub fn unresolved(spec: &RequestSpec, scope: &VarScope) -> Vec<String> {
    match resolve("", spec, scope) {
        Err(ResolveError::Missing(names)) => names,
        _ => Vec::new(),
    }
}

fn parse_url(url: &str, query: &[(String, String)]) -> Result<Url, ResolveError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(ResolveError::InvalidUrl {
            url: url.into(),
            message: "the URL is empty".into(),
        });
    }
    let full = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let mut parsed = Url::parse(&full).map_err(|e| ResolveError::InvalidUrl {
        url: full.clone(),
        message: e.to_string(),
    })?;
    if !query.is_empty() {
        let mut pairs = parsed.query_pairs_mut();
        for (k, v) in query {
            pairs.append_pair(k, v);
        }
    }
    Ok(parsed)
}

struct Renderer<'a> {
    scope: &'a VarScope,
    missing: BTreeSet<String>,
}

impl Renderer<'_> {
    /// Renders a template string. `at` names the field for error messages.
    fn render(&mut self, at: &str, text: &str) -> Result<String, ResolveError> {
        let template = parse(at, text)?;
        self.render_template(at, &template, &mut Vec::new())
    }

    fn render_template(
        &mut self,
        at: &str,
        template: &Template,
        stack: &mut Vec<String>,
    ) -> Result<String, ResolveError> {
        let mut out = String::new();
        for segment in template.segments() {
            match segment {
                Segment::Lit(s) => out.push_str(s),
                Segment::Var { var, .. } => out.push_str(&self.render_var(at, var, stack)?),
            }
        }
        Ok(out)
    }

    /// The text of one variable. Missing variables are recorded and render as "".
    fn render_var(
        &mut self,
        at: &str,
        var: &VarRef,
        stack: &mut Vec<String>,
    ) -> Result<String, ResolveError> {
        match var {
            VarRef::User(name) => match self.lookup(name)? {
                Some(Value::String(s)) => self.expand(at, name, &s, stack),
                Some(other) => Ok(value_to_string(&other)),
                None => Ok(String::new()),
            },
            VarRef::ProcessEnv(name) => Ok(self.scope.process_var(name).unwrap_or_else(|| {
                self.missing.insert(format!("$env.{name}"));
                String::new()
            })),
            VarRef::Builtin(b) => Ok(builtin(*b)),
        }
    }

    /// Looks a user variable up, recording it as missing if absent.
    fn lookup(&mut self, name: &str) -> Result<Option<Value>, ResolveError> {
        match self.scope.lookup(name) {
            Some((v, _)) => Ok(Some(v.clone())),
            None => {
                self.missing.insert(name.to_owned());
                Ok(None)
            }
        }
    }

    /// Renders a variable's string value, which may itself contain templates.
    fn expand(
        &mut self,
        at: &str,
        name: &str,
        value: &str,
        stack: &mut Vec<String>,
    ) -> Result<String, ResolveError> {
        if !value.contains("{{") {
            return Ok(value.replace(r"\{{", "{{"));
        }
        if stack.iter().any(|s| s == name) {
            let mut cycle = stack.clone();
            cycle.push(name.to_owned());
            let start = cycle.iter().position(|s| s == name).unwrap_or(0);
            return Err(ResolveError::Cycle(cycle.split_off(start)));
        }
        if stack.len() >= MAX_DEPTH {
            return Err(ResolveError::TooDeep(name.to_owned()));
        }
        let template = parse(&format!("variable {name}"), value)?;
        stack.push(name.to_owned());
        let result = self.render_template(at, &template, stack);
        stack.pop();
        result
    }

    /// Walks a JSON body. String leaves are rendered; a leaf that is exactly
    /// `"{{x:json}}"` becomes the typed JSON value of `x`.
    fn render_json(&mut self, at: &str, value: &Value) -> Result<Value, ResolveError> {
        Ok(match value {
            Value::String(s) => {
                let template = parse(at, s)?;
                match template.segments() {
                    [Segment::Var { var, json: true }] => self.typed(at, var)?,
                    _ => Value::String(self.render_template(at, &template, &mut Vec::new())?),
                }
            }
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| self.render_json(&format!("{at}[{i}]"), v))
                    .collect::<Result<_, _>>()?,
            ),
            Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    let child = format!("{at}.{k}");
                    let key = self.render(&child, k)?;
                    out.insert(key, self.render_json(&child, v)?);
                }
                Value::Object(out)
            }
            other => other.clone(),
        })
    }

    /// The value of `{{x:json}}`: a non-string value is used as is; a string is
    /// rendered and parsed as JSON.
    fn typed(&mut self, at: &str, var: &VarRef) -> Result<Value, ResolveError> {
        if let VarRef::User(name) = var
            && let Some((value, _)) = self.scope.lookup(name)
            && !value.is_string()
        {
            return Ok(value.clone());
        }
        let missing_before = self.missing.len();
        let text = self.render_var(at, var, &mut Vec::new())?;
        if self.missing.len() > missing_before {
            return Ok(Value::Null); // reported as missing
        }
        serde_json::from_str(&text).map_err(|_| {
            ResolveError::NotJson(match var {
                VarRef::User(n) => n.clone(),
                VarRef::ProcessEnv(n) => format!("$env.{n}"),
                VarRef::Builtin(b) => builtin_name(*b).to_owned(),
            })
        })
    }
}

fn parse(at: &str, text: &str) -> Result<Template, ResolveError> {
    Template::parse(text).map_err(|error| ResolveError::Template {
        at: at.to_owned(),
        error,
    })
}

fn builtin(b: Builtin) -> String {
    match b {
        Builtin::Uuid => uuid::Uuid::new_v4().to_string(),
        Builtin::Timestamp => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .to_string(),
        Builtin::NowIso => jiff::Timestamp::now()
            .round(jiff::Unit::Second)
            .map_or_else(|_| jiff::Timestamp::now().to_string(), |t| t.to_string()),
    }
}

fn builtin_name(b: Builtin) -> &'static str {
    match b {
        Builtin::Uuid => "$uuid",
        Builtin::Timestamp => "$timestamp",
        Builtin::NowIso => "$now_iso",
    }
}
