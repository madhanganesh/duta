//! OpenAPI 3.x and Swagger 2.0 specs.
//!
//! - Each operation becomes a request: `{{baseUrl}}` plus the path, with `{id}`
//!   path parameters as `{{id}}` (their examples become project defaults).
//! - Required query and header parameters are filled in (examples, defaults or
//!   `{{name}}` placeholders); optional ones are listed in the description.
//! - Request bodies use the spec's example, or a skeleton built from the schema.
//! - Each server becomes an environment with its own `baseUrl`.
//! - Security schemes become headers or query parameters whose values (`token`,
//!   API keys) are declared as secrets of every environment, to be set with `v`.

use std::collections::HashSet;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use super::{Converted, ConvertedEnv, slug};
use crate::model::{Body, Method, ProjectManifest, RequestSpec, Scalar};
use crate::vars::value_to_string;

/// Whether a parsed document is an OpenAPI 3 or Swagger 2 spec.
pub fn is_spec(v: &Value) -> bool {
    (v.get("openapi").is_some() || v.get("swagger").is_some())
        && v.get("paths").is_some_and(Value::is_object)
}

const METHODS: [(&str, Method); 7] = [
    ("get", Method::Get),
    ("post", Method::Post),
    ("put", Method::Put),
    ("patch", Method::Patch),
    ("delete", Method::Delete),
    ("head", Method::Head),
    ("options", Method::Options),
];

/// How deep schema skeletons go (deeper levels become `null`).
const MAX_DEPTH: usize = 6;

pub fn convert(spec: &Value) -> Converted {
    let swagger = spec.get("swagger").is_some();
    let title = spec
        .pointer("/info/title")
        .and_then(Value::as_str)
        .unwrap_or("api")
        .to_owned();
    let version = if swagger {
        format!("Swagger {}", text(spec.get("swagger")))
    } else {
        format!("OpenAPI {}", text(spec.get("openapi")))
    };
    let mut c = Conv {
        spec,
        swagger,
        requests: Vec::new(),
        used: HashSet::new(),
        manifest_vars: IndexMap::new(),
        secrets: Vec::new(),
        notes: Vec::new(),
        noted: HashSet::new(),
    };
    let servers = c.servers();

    if let Some(paths) = spec.get("paths").and_then(Value::as_object) {
        for (path, item) in paths {
            let item = c.resolve(item);
            let shared = c.parameters(item.get("parameters"));
            let Some(ops) = item.as_object() else {
                continue;
            };
            for (key, op) in ops {
                match METHODS.iter().find(|(m, _)| m == key) {
                    Some(&(_, method)) => {
                        let (name, req) = c.operation(path, method, op, &shared);
                        c.requests.push((name, req));
                    }
                    None if key == "trace" => {
                        c.note(format!("TRACE {path}: not supported, skipped"));
                    }
                    None => {}
                }
            }
        }
    }

    // One environment per server, each with its own baseUrl and the auth values
    // declared as secrets.
    let mut env_names: Vec<String> = Vec::new();
    let envs = servers
        .iter()
        .enumerate()
        .map(|(i, (url, description))| {
            let base = match description {
                Some(d) => slug(d, '-'),
                None if servers.len() == 1 => "default".into(),
                None => format!("server-{}", i + 1),
            };
            let mut name = base.clone();
            let mut n = 2;
            while env_names.contains(&name) {
                name = format!("{base}-{n}");
                n += 1;
            }
            env_names.push(name.clone());
            let mut env = ConvertedEnv {
                name,
                ..Default::default()
            };
            env.file
                .variables
                .insert("baseUrl".into(), Scalar(url.clone()));
            env.file.secrets = c.secrets.clone();
            env
        })
        .collect::<Vec<_>>();
    if !c.secrets.is_empty() {
        c.notes.push(format!(
            "set the auth value(s) {} for each environment with v (they are kept as secrets)",
            c.secrets.join(", ")
        ));
    }

    let order = c.requests.iter().map(|(n, _)| n.clone()).collect();
    Converted {
        source: format!("the {version} spec {title:?}"),
        name: title,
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

struct Conv<'a> {
    spec: &'a Value,
    swagger: bool,
    requests: Vec<(String, RequestSpec)>,
    used: HashSet<String>,
    manifest_vars: IndexMap<String, Scalar>,
    /// Variables that hold credentials (`token`, API keys).
    secrets: Vec<String>,
    notes: Vec<String>,
    noted: HashSet<String>,
}

fn text(v: Option<&Value>) -> String {
    v.map(value_to_string).unwrap_or_default()
}

/// One parameter, resolved.
#[derive(Clone)]
struct Param {
    name: String,
    location: String,
    required: bool,
    example: Option<Value>,
    schema: Option<Value>,
}

impl<'a> Conv<'a> {
    fn note(&mut self, line: String) {
        if self.noted.insert(line.clone()) {
            self.notes.push(line);
        }
    }

    /// Follows local `$ref`s (`#/components/…`, `#/definitions/…`).
    fn resolve<'v>(&mut self, v: &'v Value) -> &'v Value
    where
        'a: 'v,
    {
        let mut current = v;
        for _ in 0..16 {
            let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
                return current;
            };
            match reference
                .strip_prefix('#')
                .and_then(|p| self.spec.pointer(p))
            {
                Some(target) => current = target,
                None => {
                    self.note(format!("reference {reference} could not be resolved"));
                    return current;
                }
            }
        }
        current
    }

    /// Server URLs (with `{variables}` filled from their defaults) and their
    /// descriptions.
    fn servers(&mut self) -> Vec<(String, Option<String>)> {
        let mut out = Vec::new();
        if self.swagger {
            let scheme = self
                .spec
                .pointer("/schemes/0")
                .and_then(Value::as_str)
                .unwrap_or("https");
            let host = self.spec.get("host").and_then(Value::as_str);
            let base = self
                .spec
                .get("basePath")
                .and_then(Value::as_str)
                .unwrap_or("");
            match host {
                Some(h) => out.push((format!("{scheme}://{h}{base}"), None)),
                None => {
                    self.note("the spec has no host; baseUrl is http://localhost".into());
                    out.push((format!("http://localhost{base}"), None));
                }
            }
            return out;
        }
        for server in self
            .spec
            .get("servers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let mut url = text(server.get("url"));
            if let Some(vars) = server.get("variables").and_then(Value::as_object) {
                for (k, v) in vars {
                    url = url.replace(&format!("{{{k}}}"), &text(v.get("default")));
                }
            }
            if url.starts_with('/') {
                self.note(format!(
                    "server {url} is relative; its baseUrl is http://localhost{url}, change it with v"
                ));
                url = format!("http://localhost{url}");
            }
            let url = url.trim_end_matches('/').to_owned();
            let description = server
                .get("description")
                .and_then(Value::as_str)
                .filter(|d| !d.trim().is_empty())
                .map(str::to_owned);
            out.push((url, description));
        }
        if out.is_empty() {
            self.note("the spec lists no servers; baseUrl is http://localhost".into());
            out.push(("http://localhost".into(), None));
        }
        out
    }

    fn parameters(&mut self, list: Option<&Value>) -> Vec<Param> {
        let Some(items) = list.and_then(Value::as_array) else {
            return vec![];
        };
        items
            .iter()
            .filter_map(|p| {
                let p = self.resolve(p).clone();
                let name = p.get("name")?.as_str()?.to_owned();
                let location = p.get("in")?.as_str()?.to_owned();
                let schema = p.get("schema").map(|s| self.resolve(s).clone());
                let example = p
                    .get("example")
                    .or_else(|| p.get("x-example"))
                    .or_else(|| {
                        p.get("examples")
                            .and_then(Value::as_object)
                            .and_then(|m| m.values().next())
                            .and_then(|e| e.get("value"))
                    })
                    .or_else(|| schema.as_ref().and_then(|s| s.get("example")))
                    .or_else(|| p.get("default"))
                    .or_else(|| schema.as_ref().and_then(|s| s.get("default")))
                    .or_else(|| p.pointer("/enum/0"))
                    .or_else(|| schema.as_ref().and_then(|s| s.pointer("/enum/0")))
                    .cloned();
                Some(Param {
                    required: p.get("required").and_then(Value::as_bool).unwrap_or(false)
                        || location == "path",
                    name,
                    location,
                    example,
                    schema: schema.or_else(|| Some(p.clone())),
                })
            })
            .collect()
    }

    fn operation(
        &mut self,
        path: &str,
        method: Method,
        op: &Value,
        shared: &[Param],
    ) -> (String, RequestSpec) {
        let base = match op.get("operationId").and_then(Value::as_str) {
            Some(id) => slug(id, '_'),
            None => slug(&format!("{} {path}", method.as_str()), '_'),
        };
        let name = self.unique(base);

        // Operation parameters override path-level ones with the same name and place.
        let mut params: Vec<Param> = shared.to_vec();
        for p in self.parameters(op.get("parameters")) {
            params.retain(|q| !(q.name == p.name && q.location == p.location));
            params.push(p);
        }

        let mut spec = RequestSpec {
            name: None,
            description: None,
            method,
            url: format!("{{{{baseUrl}}}}{}", path_template(path)),
            query: IndexMap::new(),
            headers: IndexMap::new(),
            body: None,
            capture: IndexMap::new(),
            timeout_ms: None,
        };
        let mut optional = Vec::new();
        let mut form: IndexMap<String, Scalar> = IndexMap::new();
        for p in &params {
            let value = p
                .example
                .as_ref()
                .map(value_to_string)
                .unwrap_or_else(|| format!("{{{{{}}}}}", p.name));
            match p.location.as_str() {
                "path" => {
                    if let Some(example) = &p.example {
                        self.manifest_vars
                            .entry(p.name.clone())
                            .or_insert(Scalar(value_to_string(example)));
                    }
                }
                "query" if p.required => {
                    spec.query.insert(p.name.clone(), Scalar(value));
                }
                "query" => optional.push(p.name.clone()),
                "header" => {
                    let standard = ["authorization", "content-type", "accept"];
                    if p.required && !standard.contains(&p.name.to_lowercase().as_str()) {
                        spec.headers.insert(p.name.clone(), Scalar(value));
                    }
                }
                "cookie" => self.note(format!("{name}: cookie parameter {} skipped", p.name)),
                // Swagger 2 bodies.
                "body" => {
                    let schema = p.schema.clone().unwrap_or(Value::Null);
                    let body = p
                        .example
                        .clone()
                        .unwrap_or_else(|| self.skeleton(&schema, 0));
                    spec.body = Some(Body::Json(body));
                }
                "formData" => {
                    if p.schema
                        .as_ref()
                        .and_then(|s| s.get("type"))
                        .and_then(Value::as_str)
                        == Some("file")
                    {
                        self.note(format!("{name}: file field {} skipped", p.name));
                    } else {
                        form.insert(p.name.clone(), Scalar(value));
                    }
                }
                _ => {}
            }
        }
        if !form.is_empty() {
            spec.body = Some(Body::Form(form));
        }
        if let Some(body) = op.get("requestBody") {
            let body = self.resolve(body).clone();
            spec.body = self.request_body(&name, &body);
        }
        self.security(&name, op, &mut spec);

        let summary = op
            .get("summary")
            .or_else(|| op.get("description"))
            .and_then(Value::as_str)
            .and_then(|s| s.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(str::to_owned);
        let optional =
            (!optional.is_empty()).then(|| format!("optional query: {}", optional.join(", ")));
        let description = match (summary, optional) {
            (Some(s), Some(o)) => Some(format!("{s} · {o}")),
            (s, o) => s.or(o),
        };
        spec.description = description.map(|d| d.chars().take(200).collect());
        if op.get("deprecated").and_then(Value::as_bool) == Some(true) {
            self.note(format!("{name}: marked deprecated in the spec"));
        }
        (name, spec)
    }

    fn request_body(&mut self, name: &str, body: &Value) -> Option<Body> {
        let content = body.get("content").and_then(Value::as_object)?;
        let pick = |pred: &dyn Fn(&str) -> bool| content.iter().find(|(ct, _)| pred(ct));
        let (ct, media) = pick(&|ct| ct == "application/json" || ct.ends_with("+json"))
            .or_else(|| pick(&|ct| ct == "application/x-www-form-urlencoded"))
            .or_else(|| pick(&|ct| ct == "multipart/form-data"))
            .or_else(|| pick(&|ct| ct.starts_with("text/")))
            .or_else(|| content.iter().next())?;
        let media = media.clone();
        let schema = media
            .get("schema")
            .map(|s| self.resolve(s).clone())
            .unwrap_or(Value::Null);
        let example = media.get("example").cloned().or_else(|| {
            let first = media
                .get("examples")
                .and_then(Value::as_object)
                .and_then(|m| m.values().next())?
                .clone();
            self.resolve(&first).get("value").cloned()
        });
        let value = example.unwrap_or_else(|| self.skeleton(&schema, 0));
        if ct.contains("json") {
            // Some specs give the example as a JSON string.
            let value = match &value {
                Value::String(s) => serde_json::from_str(s).unwrap_or(value),
                _ => value,
            };
            return Some(Body::Json(value));
        }
        if ct == "application/x-www-form-urlencoded" || ct == "multipart/form-data" {
            if ct == "multipart/form-data" {
                self.note(format!(
                    "{name}: multipart form-data is sent as a URL-encoded form"
                ));
            }
            let mut form = IndexMap::new();
            if let Value::Object(map) = &value {
                for (k, v) in map {
                    let binary = schema
                        .pointer(&format!("/properties/{k}/format"))
                        .and_then(Value::as_str)
                        == Some("binary");
                    if binary {
                        self.note(format!("{name}: file field {k} skipped"));
                    } else {
                        form.insert(k.clone(), Scalar(value_to_string(v)));
                    }
                }
            }
            return Some(Body::Form(form));
        }
        if ct.starts_with("text/") {
            return Some(Body::Text(value_to_string(&value)));
        }
        self.note(format!("{name}: {ct} request bodies are not supported"));
        None
    }

    /// An example value shaped like `schema`.
    fn skeleton(&mut self, schema: &Value, depth: usize) -> Value {
        if depth > MAX_DEPTH {
            return Value::Null;
        }
        let schema = self.resolve(schema).clone();
        if let Some(example) = schema.get("example") {
            return example.clone();
        }
        if let Some(default) = schema.get("default") {
            return default.clone();
        }
        if let Some(all) = schema.get("allOf").and_then(Value::as_array) {
            let mut merged = Map::new();
            for part in all {
                if let Value::Object(m) = self.skeleton(part, depth + 1) {
                    merged.extend(m);
                }
            }
            return Value::Object(merged);
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(first) = schema.get(key).and_then(|v| v.get(0)) {
                return self.skeleton(first, depth + 1);
            }
        }
        if let Some(first) = schema.pointer("/enum/0") {
            return first.clone();
        }
        let kind = schema.get("type").and_then(|t| match t {
            Value::String(s) => Some(s.clone()),
            // OpenAPI 3.1: ["string", "null"].
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .find(|s| *s != "null")
                .map(str::to_owned),
            _ => None,
        });
        match kind.as_deref() {
            Some("object") | None if schema.get("properties").is_some() => {
                let mut out = Map::new();
                if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                    for (k, v) in props {
                        let v = self.resolve(v).clone();
                        if v.get("readOnly").and_then(Value::as_bool) == Some(true) {
                            continue;
                        }
                        out.insert(k.clone(), self.skeleton(&v, depth + 1));
                    }
                }
                Value::Object(out)
            }
            Some("object") => json!({}),
            Some("array") => {
                let items = schema.get("items").cloned().unwrap_or(Value::Null);
                json!([self.skeleton(&items, depth + 1)])
            }
            Some("string") => {
                let format = schema.get("format").and_then(Value::as_str).unwrap_or("");
                Value::String(
                    match format {
                        "date-time" => "2024-01-01T00:00:00Z",
                        "date" => "2024-01-01",
                        "email" => "user@example.com",
                        "uuid" => "00000000-0000-0000-0000-000000000000",
                        "uri" | "url" => "https://example.com",
                        "binary" | "byte" => "",
                        _ => "string",
                    }
                    .into(),
                )
            }
            Some("integer") | Some("number") => json!(0),
            Some("boolean") => json!(false),
            _ => Value::Null,
        }
    }

    /// The operation's security (or the spec's), as a header or query parameter.
    fn security(&mut self, name: &str, op: &Value, spec: &mut RequestSpec) {
        let requirements = op.get("security").or_else(|| self.spec.get("security"));
        let Some(first) = requirements
            .and_then(Value::as_array)
            .and_then(|r| r.iter().find_map(Value::as_object))
            .and_then(|o| o.keys().next())
        else {
            return; // none, or explicitly `security: []`
        };
        let scheme_path = if self.swagger {
            format!("/securityDefinitions/{first}")
        } else {
            format!("/components/securitySchemes/{first}")
        };
        let Some(scheme) = self.spec.pointer(&scheme_path).cloned() else {
            self.note(format!("security scheme {first} is not defined"));
            return;
        };
        let scheme = self.resolve(&scheme).clone();
        let kind = scheme.get("type").and_then(Value::as_str).unwrap_or("");
        let http = scheme
            .get("scheme")
            .and_then(Value::as_str)
            .map(str::to_lowercase);
        match (kind, http.as_deref()) {
            ("http", Some("bearer")) | ("oauth2", _) | ("openIdConnect", _) => {
                if kind != "http" {
                    self.note(format!(
                        "{first} is {kind}: duta sends Authorization: Bearer {{{{token}}}}; get a \
                         token yourself (or with a request that captures it)"
                    ));
                }
                self.secret("token");
                spec.headers
                    .entry("Authorization".into())
                    .or_insert(Scalar("Bearer {{token}}".into()));
            }
            ("http", Some("basic")) | ("basic", _) => {
                self.secret("basic_credentials");
                self.note(format!(
                    "{first} is Basic auth: set basic_credentials to base64(user:password)"
                ));
                spec.headers
                    .entry("Authorization".into())
                    .or_insert(Scalar("Basic {{basic_credentials}}".into()));
            }
            ("apiKey", _) => {
                let key = text(scheme.get("name"));
                let var = slug(first, '_');
                self.secret(&var);
                let value = Scalar(format!("{{{{{var}}}}}"));
                match scheme.get("in").and_then(Value::as_str) {
                    Some("query") => {
                        spec.query.entry(key).or_insert(value);
                    }
                    Some("header") => {
                        spec.headers.entry(key).or_insert(value);
                    }
                    _ => self.note(format!("{name}: API key in a cookie is not supported")),
                }
            }
            _ => self.note(format!("{first}: {kind} security is not supported")),
        }
    }

    fn secret(&mut self, var: &str) {
        if !self.secrets.iter().any(|s| s == var) {
            self.secrets.push(var.to_owned());
        }
    }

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
}

/// `/tasks/{id}` → `/tasks/{{id}}`.
fn path_template(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str(&format!("{{{{{}}}}}", &rest[start + 1..start + len]));
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_templates() {
        assert_eq!(
            path_template("/tasks/{id}/notes/{noteId}"),
            "/tasks/{{id}}/notes/{{noteId}}"
        );
        assert_eq!(path_template("/tasks"), "/tasks");
    }
}
