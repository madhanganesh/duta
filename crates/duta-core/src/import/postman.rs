//! Postman collection (v2.0 / v2.1) and environment import.
//!
//! [`convert`] is pure: JSON in, duta model out, plus notes about anything that
//! couldn't be converted. [`super::import_project`] reads the files and writes the
//! project.

use std::collections::HashSet;

use indexmap::IndexMap;
use serde_json::Value;

use super::{Converted, ConvertedEnv, slug};
use crate::model::{Body, Method, ProjectManifest, RequestSpec, Scalar};

/// Whether a parsed file is a Postman collection or environment export.
pub fn is_collection(v: &Value) -> bool {
    v.get("info").is_some() && v.get("item").is_some_and(Value::is_array)
}

pub fn is_environment(v: &Value) -> bool {
    v.get("values").is_some_and(Value::is_array)
        && (v.get("_postman_variable_scope").and_then(Value::as_str) == Some("environment")
            || v.get("name").is_some())
}

/// Converts a collection and any number of environments.
pub fn convert(collection: &Value, environments: &[Value]) -> Converted {
    let mut c = Converter::default();
    let name = collection
        .pointer("/info/name")
        .and_then(Value::as_str)
        .unwrap_or("postman")
        .to_owned();

    // Collection variables become project defaults.
    for var in array(collection.get("variable")) {
        if let Some((k, v)) = key_value(var) {
            let v = c.map_dynamic(&v, "collection variable");
            c.manifest_vars.insert(k, Scalar(v));
        }
    }
    let auth = collection.get("auth").cloned();
    if let Some(events) = collection.get("event") {
        c.note_scripts("the collection", events);
    }
    c.walk(array(collection.get("item")), &[], auth.as_ref());

    let envs: Vec<ConvertedEnv> = environments.iter().map(|e| c.environment(e)).collect();
    let order = c.requests.iter().map(|(n, _)| n.clone()).collect();
    Converted {
        source: format!("the Postman collection {name:?}"),
        name,
        manifest: ProjectManifest {
            name: None,
            default_env: envs.first().map(|e| e.name.clone()),
            variables: c.manifest_vars,
            order,
        },
        requests: c.requests,
        envs,
        notes: c.notes,
    }
}

#[derive(Default)]
struct Converter {
    requests: Vec<(String, RequestSpec)>,
    used: HashSet<String>,
    manifest_vars: IndexMap<String, Scalar>,
    notes: Vec<String>,
}

fn array(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

fn enabled(v: &Value) -> bool {
    !v.get("disabled").and_then(Value::as_bool).unwrap_or(false)
        && v.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

/// `{key, value}` of an enabled entry.
fn key_value(v: &Value) -> Option<(String, String)> {
    if !enabled(v) {
        return None;
    }
    let key = text(v.get("key"))?;
    if key.is_empty() {
        return None;
    }
    Some((key, text(v.get("value")).unwrap_or_default()))
}

impl Converter {
    fn unique(&mut self, base: String) -> String {
        let mut name = base.clone();
        let mut n = 2;
        while !self.used.insert(name.clone()) {
            let suffix = format!("_{n}");
            let mut b = base.clone();
            b.truncate(64 - suffix.len());
            name = format!("{b}{suffix}");
            n += 1;
        }
        name
    }

    /// Postman dynamic variables → duta built-ins; unknown ones become plain
    /// variables (so sending reports them as missing) with a note.
    fn map_dynamic(&mut self, s: &str, at: &str) -> String {
        if !s.contains("{{$") {
            return s.to_owned();
        }
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("{{$") {
            out.push_str(&rest[..i]);
            let after = &rest[i + 3..];
            let Some(end) = after.find("}}") else {
                out.push_str(&rest[i..]);
                return out;
            };
            let name = after[..end].trim();
            let mapped = match name {
                "guid" | "randomUUID" => "{{$uuid}}".to_owned(),
                "timestamp" => "{{$timestamp}}".to_owned(),
                "isoTimestamp" => "{{$now_iso}}".to_owned(),
                other => {
                    self.notes.push(format!(
                        "{at}: {{{{${other}}}}} has no duta equivalent; it is now {{{{{other}}}}}, \
                         a variable you set yourself"
                    ));
                    format!("{{{{{other}}}}}")
                }
            };
            out.push_str(&mapped);
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        out
    }

    fn walk(&mut self, items: &[Value], path: &[String], auth: Option<&Value>) {
        for item in items {
            let name = text(item.get("name")).unwrap_or_else(|| "request".into());
            // A folder may set its own auth for everything inside it.
            let auth = match item.get("auth") {
                Some(a) if a.get("type").and_then(Value::as_str) != Some("inherit") => Some(a),
                _ => auth,
            };
            if let Some(children) = item.get("item").and_then(Value::as_array) {
                if let Some(events) = item.get("event") {
                    self.note_scripts(&format!("folder {name}"), events);
                }
                let mut p = path.to_vec();
                p.push(name);
                self.walk(children, &p, auth);
            } else if let Some(req) = item.get("request") {
                let mut full = path.to_vec();
                full.push(name.clone());
                let file = self.unique(slug(&full.join(" "), '_'));
                let spec = self.request(&file, req, item.get("event"), auth);
                self.requests.push((file, spec));
            }
        }
    }

    fn request(
        &mut self,
        name: &str,
        req: &Value,
        events: Option<&Value>,
        inherited: Option<&Value>,
    ) -> RequestSpec {
        // A request can be just a URL string.
        let req = match req {
            Value::String(url) => &serde_json::json!({ "method": "GET", "url": url }),
            other => other,
        };
        let method = match req
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_uppercase)
        {
            Some(m) => Method::ALL
                .into_iter()
                .find(|x| x.as_str() == m)
                .unwrap_or_else(|| {
                    self.notes
                        .push(format!("{name}: method {m} is not supported; using GET"));
                    Method::Get
                }),
            None => Method::Get,
        };
        let (url, query) = self.url(name, req.get("url"));
        let mut spec = RequestSpec {
            name: None,
            description: description(req.get("description")),
            method,
            url,
            query,
            headers: IndexMap::new(),
            body: None,
            capture: IndexMap::new(),
            timeout_ms: None,
        };
        for h in array(req.get("header")) {
            if let Some((k, v)) = key_value(h) {
                let v = self.map_dynamic(&v, name);
                spec.headers.insert(k, Scalar(v));
            }
        }
        let auth = match req.get("auth") {
            Some(a) if a.get("type").and_then(Value::as_str) != Some("inherit") => Some(a),
            _ => inherited,
        };
        if let Some(auth) = auth {
            self.auth(name, auth, &mut spec);
        }
        spec.body = self.body(name, req.get("body"), &mut spec.headers);
        if let Some(events) = events {
            self.captures(name, events, &mut spec.capture);
        }
        spec
    }

    /// The URL without its query string, and the enabled query parameters. Path
    /// variables (`:id`) become `{{id}}`, with their values as project defaults.
    fn url(&mut self, name: &str, url: Option<&Value>) -> (String, IndexMap<String, Scalar>) {
        let mut query = IndexMap::new();
        let raw = match url {
            Some(Value::String(s)) => s.clone(),
            Some(obj @ Value::Object(_)) => {
                for q in array(obj.get("query")) {
                    if let Some((k, v)) = key_value(q) {
                        let v = self.map_dynamic(&v, name);
                        query.insert(k, Scalar(v));
                    }
                }
                for var in array(obj.get("variable")) {
                    if let Some((k, v)) = key_value(var)
                        && !v.is_empty()
                    {
                        self.manifest_vars.entry(k).or_insert(Scalar(v));
                    }
                }
                text(obj.get("raw")).unwrap_or_default()
            }
            _ => String::new(),
        };
        // The query object wins over the raw string; parse the raw one only
        // when there is no object.
        let (base, raw_query) = match raw.split_once('?') {
            Some((b, q)) => (b.to_owned(), Some(q.to_owned())),
            None => (raw.clone(), None),
        };
        if query.is_empty()
            && let Some(q) = raw_query
        {
            for pair in q.split('&').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                query.insert(k.to_owned(), Scalar(v.to_owned()));
            }
        }
        // `:id` path segments → `{{id}}`.
        let base = base
            .split('/')
            .map(|seg| match seg.strip_prefix(':') {
                Some(var) if crate::vars::is_identifier(var) => format!("{{{{{var}}}}}"),
                _ => seg.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("/");
        (self.map_dynamic(&base, name), query)
    }

    fn auth(&mut self, name: &str, auth: &Value, spec: &mut RequestSpec) {
        let kind = auth.get("type").and_then(Value::as_str).unwrap_or("noauth");
        // v2.1 stores the settings as [{key, value}]; v2.0 as an object.
        let field = |key: &str| -> Option<String> {
            match auth.get(kind)? {
                Value::Array(items) => items
                    .iter()
                    .find(|i| i.get("key").and_then(Value::as_str) == Some(key))
                    .and_then(|i| text(i.get("value"))),
                Value::Object(map) => text(map.get(key)),
                _ => None,
            }
        };
        match kind {
            "noauth" => {}
            "bearer" => {
                let token = field("token").unwrap_or_default();
                spec.headers
                    .entry("Authorization".into())
                    .or_insert(Scalar(format!("Bearer {token}")));
            }
            "apikey" => {
                let key = field("key").unwrap_or_else(|| "X-API-Key".into());
                let value = field("value").unwrap_or_default();
                if field("in").as_deref() == Some("query") {
                    spec.query.entry(key).or_insert(Scalar(value));
                } else {
                    spec.headers.entry(key).or_insert(Scalar(value));
                }
            }
            "basic" => {
                let user = field("username").unwrap_or_default();
                let pass = field("password").unwrap_or_default();
                if user.contains("{{") || pass.contains("{{") {
                    self.notes.push(format!(
                        "{name}: Basic auth uses variables, which duta can't base64-encode at \
                         send time; add an Authorization header with the encoded value"
                    ));
                } else {
                    let encoded = base64(format!("{user}:{pass}").as_bytes());
                    spec.headers
                        .entry("Authorization".into())
                        .or_insert(Scalar(format!("Basic {encoded}")));
                }
            }
            other => self.notes.push(format!(
                "{name}: {other} auth is not supported; add the header by hand"
            )),
        }
    }

    fn body(
        &mut self,
        name: &str,
        body: Option<&Value>,
        headers: &mut IndexMap<String, Scalar>,
    ) -> Option<Body> {
        let body = body?;
        if body.get("disabled").and_then(Value::as_bool) == Some(true) {
            return None;
        }
        match body.get("mode").and_then(Value::as_str)? {
            "raw" => {
                let raw = self.map_dynamic(&text(body.get("raw")).unwrap_or_default(), name);
                if raw.trim().is_empty() {
                    return None;
                }
                let language = body
                    .pointer("/options/raw/language")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let looks_json = language == "json"
                    || headers.iter().any(|(k, v)| {
                        k.eq_ignore_ascii_case("content-type") && v.0.contains("json")
                    })
                    || matches!(raw.trim_start().chars().next(), Some('{' | '['));
                match serde_json::from_str::<Value>(&raw) {
                    Ok(v) if looks_json => {
                        if !headers
                            .keys()
                            .any(|k| k.eq_ignore_ascii_case("content-type"))
                        {
                            headers.insert("Content-Type".into(), "application/json".into());
                        }
                        Some(Body::Json(v))
                    }
                    _ => {
                        if looks_json {
                            self.notes.push(format!(
                                "{name}: the JSON body isn't valid JSON as written (unquoted \
                                 {{{{var}}}}?); kept as text, so use \"{{{{var:json}}}}\" to \
                                 make it JSON"
                            ));
                        }
                        Some(Body::Text(raw))
                    }
                }
            }
            mode @ ("urlencoded" | "formdata") => {
                let mut form = IndexMap::new();
                for f in array(body.get(mode)) {
                    if f.get("type").and_then(Value::as_str) == Some("file") {
                        self.notes
                            .push(format!("{name}: file upload field skipped (not supported)"));
                        continue;
                    }
                    if let Some((k, v)) = key_value(f) {
                        let v = self.map_dynamic(&v, name);
                        form.insert(k, Scalar(v));
                    }
                }
                if mode == "formdata" && !form.is_empty() {
                    self.notes.push(format!(
                        "{name}: multipart form-data is sent as a URL-encoded form"
                    ));
                }
                Some(Body::Form(form))
            }
            "graphql" => {
                let query = text(body.pointer("/graphql/query")).unwrap_or_default();
                let vars = text(body.pointer("/graphql/variables"))
                    .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                    .unwrap_or(Value::Null);
                if !headers
                    .keys()
                    .any(|k| k.eq_ignore_ascii_case("content-type"))
                {
                    headers.insert("Content-Type".into(), "application/json".into());
                }
                Some(Body::Json(
                    serde_json::json!({ "query": query, "variables": vars }),
                ))
            }
            "file" => {
                self.notes
                    .push(format!("{name}: binary file body skipped (not supported)"));
                None
            }
            _ => None,
        }
    }

    /// Turns `pm.environment.set("token", pm.response.json().data.token)` (and the
    /// `var data = pm.response.json(); …set("x", data.a.b)` form) into captures.
    /// Anything else in scripts is reported.
    fn captures(&mut self, name: &str, events: &Value, capture: &mut IndexMap<String, String>) {
        let mut other_lines = 0;
        for event in array(Some(events)) {
            let listen = event.get("listen").and_then(Value::as_str).unwrap_or("");
            let lines: Vec<String> = match event.pointer("/script/exec") {
                Some(Value::Array(l)) => l
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                Some(Value::String(s)) => s.lines().map(str::to_owned).collect(),
                _ => vec![],
            };
            if listen != "test" {
                if lines
                    .iter()
                    .any(|l| !l.trim().is_empty() && !l.trim().starts_with("//"))
                {
                    self.notes
                        .push(format!("{name}: pre-request script not converted"));
                }
                continue;
            }
            // Variables that hold the parsed response body.
            let mut json_vars: Vec<String> = Vec::new();
            for line in &lines {
                let l = line.trim();
                if let Some(var) = json_alias(l) {
                    json_vars.push(var);
                    continue;
                }
                match set_call(l) {
                    Some((var, expr)) => match capture_path(expr, &json_vars) {
                        Some(path) if crate::vars::is_identifier(&var) => {
                            capture.insert(var, path);
                        }
                        _ => other_lines += 1,
                    },
                    None if l.is_empty() || l.starts_with("//") => {}
                    None => other_lines += 1,
                }
            }
        }
        if other_lines > 0 {
            self.notes.push(format!(
                "{name}: {other_lines} line(s) of test script not converted (only \
                 `pm.environment.set(\"x\", <response JSON path>)` becomes a capture)"
            ));
        }
    }

    fn note_scripts(&mut self, at: &str, events: &Value) {
        let has_code = array(Some(events))
            .iter()
            .any(|e| match e.pointer("/script/exec") {
                Some(Value::Array(l)) => l
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|s| !s.trim().is_empty() && !s.trim().starts_with("//")),
                Some(Value::String(s)) => !s.trim().is_empty(),
                _ => false,
            });
        if has_code {
            self.notes.push(format!("{at}: scripts are not converted"));
        }
    }

    fn environment(&mut self, env: &Value) -> ConvertedEnv {
        let raw_name = text(env.get("name")).unwrap_or_else(|| "env".into());
        let name = slug(&raw_name, '-');
        let mut out = ConvertedEnv {
            name: name.clone(),
            ..Default::default()
        };
        for v in array(env.get("values")) {
            let Some((k, value)) = key_value(v) else {
                continue;
            };
            let value = self.map_dynamic(&value, &format!("env {name}"));
            if v.get("type").and_then(Value::as_str) == Some("secret") {
                out.file.secrets.push(k.clone());
                out.secrets.variables.insert(k, Scalar(value));
            } else {
                out.file.variables.insert(k, Scalar(value));
            }
        }
        out
    }
}

fn description(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => s.clone(),
        Value::Object(o) => text(o.get("content"))?,
        _ => return None,
    };
    // One line is enough for the request view.
    let first = s.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(first.chars().take(200).collect())
}

/// `var data = pm.response.json();` or `= JSON.parse(responseBody)` → `data`.
fn json_alias(line: &str) -> Option<String> {
    let line = line.trim_end_matches(';');
    let rest = ["var ", "let ", "const "]
        .iter()
        .find_map(|kw| line.strip_prefix(kw))?;
    let (var, expr) = rest.split_once('=')?;
    let expr = expr.trim();
    (expr == "pm.response.json()" || expr == "JSON.parse(responseBody)")
        .then(|| var.trim().to_owned())
}

/// `pm.environment.set("x", expr)` (also collectionVariables / globals /
/// variables, and the old `postman.setEnvironmentVariable`) → `("x", "expr")`.
fn set_call(line: &str) -> Option<(String, &str)> {
    let line = line.trim_end_matches(';');
    let prefixes = [
        "pm.environment.set(",
        "pm.collectionVariables.set(",
        "pm.globals.set(",
        "pm.variables.set(",
        "postman.setEnvironmentVariable(",
        "postman.setGlobalVariable(",
    ];
    let args = prefixes
        .iter()
        .find_map(|p| line.strip_prefix(p))?
        .strip_suffix(')')?;
    let (name, expr) = args.split_once(',')?;
    let name = name.trim().trim_matches(['"', '\'', '`']).to_owned();
    Some((name, expr.trim()))
}

/// `pm.response.json().a.b[0]` or `data.a.b` (an alias) → `$.a.b[0]`.
fn capture_path(expr: &str, aliases: &[String]) -> Option<String> {
    let rest = ["pm.response.json()", "JSON.parse(responseBody)"]
        .iter()
        .find_map(|p| expr.strip_prefix(p))
        .or_else(|| aliases.iter().find_map(|a| expr.strip_prefix(a.as_str())))?;
    let valid = rest.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '[' | ']' | '"' | '\'' | '-')
    });
    if !valid || (!rest.is_empty() && !rest.starts_with(['.', '['])) {
        return None;
    }
    let path = format!("${rest}");
    crate::capture::parse_capture(&path).ok()?;
    Some(path)
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                TABLE[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("listTasks", '_'), "list_tasks");
        assert_eq!(slug("ApiKeyAuth", '_'), "api_key_auth");
        assert_eq!(slug("getUserById", '_'), "get_user_by_id");
        assert_eq!(slug("Search (GraphQL)", '_'), "search_graphql");
        assert_eq!(slug("Users / Get user by ID", '_'), "users_get_user_by_id");
        assert_eq!(slug("  Todo API (v2) ", '-'), "todo-api-v2");
        assert_eq!(slug("***", '_'), "request");
    }

    #[test]
    fn script_patterns() {
        assert_eq!(
            set_call(r#"pm.environment.set("token", pm.response.json().access_token);"#),
            Some(("token".into(), "pm.response.json().access_token"))
        );
        assert_eq!(
            json_alias("var jsonData = pm.response.json();"),
            Some("jsonData".into())
        );
        let aliases = vec!["jsonData".to_string()];
        assert_eq!(
            capture_path("jsonData.data[0].id", &aliases),
            Some("$.data[0].id".into())
        );
        assert_eq!(
            capture_path("pm.response.json()", &aliases),
            Some("$".into())
        );
        assert_eq!(capture_path("pm.response.headers.get('x')", &aliases), None);
        assert_eq!(capture_path("jsonData.a + 1", &aliases), None);
    }

    #[test]
    fn basic_auth_encoding() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
    }
}
