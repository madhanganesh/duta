use std::collections::HashMap;
use std::path::PathBuf;

use duta_core::model::{Body, Environment, Method, Project, ProjectManifest, RequestSpec, Scalar};
use duta_core::vars::{Layer, ResolvedBody, RuntimeVars, VarScope, resolve, unresolved};
use duta_core::{ResolveError, TemplateError};
use indexmap::IndexMap;
use serde_json::{Value, json};

fn map(pairs: &[(&str, &str)]) -> IndexMap<String, Scalar> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), (*v).into()))
        .collect()
}

fn project(vars: &[(&str, &str)]) -> Project {
    Project {
        dir: PathBuf::from("p"),
        name: "p".into(),
        manifest: ProjectManifest {
            variables: map(vars),
            ..Default::default()
        },
        envs: IndexMap::new(),
        requests: vec![],
        warnings: vec![],
    }
}

fn env(vars: &[(&str, &str)], secrets: &[&str], secret_values: &[(&str, &str)]) -> Environment {
    Environment {
        name: "dev".into(),
        file: PathBuf::from("envs/dev.yaml"),
        variables: map(vars),
        secret_names: secrets.iter().map(|s| s.to_string()).collect(),
        secret_values: map(secret_values),
    }
}

fn get(url: &str) -> RequestSpec {
    RequestSpec {
        name: None,
        description: None,
        method: Method::Get,
        url: url.into(),
        query: IndexMap::new(),
        headers: IndexMap::new(),
        body: None,
        capture: IndexMap::new(),
        timeout_ms: None,
    }
}

fn scope(project: &Project, env: Option<&Environment>, runtime: &RuntimeVars) -> VarScope {
    VarScope::build_with_process_env(project, env, runtime, HashMap::new())
}

fn runtime(pairs: &[(&str, Value)]) -> RuntimeVars {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

#[test]
fn precedence_runtime_secret_env_project() {
    let p = project(&[
        ("a", "project"),
        ("b", "project"),
        ("c", "project"),
        ("d", "project"),
    ]);
    let e = env(
        &[("a", "env"), ("b", "env"), ("c", "env")],
        &["a", "b"],
        &[("a", "secret"), ("b", "secret")],
    );
    let rt = runtime(&[("a", json!("runtime"))]);
    let s = scope(&p, Some(&e), &rt);
    assert_eq!(s.lookup("a").unwrap(), (&json!("runtime"), Layer::Runtime));
    assert_eq!(s.lookup("b").unwrap(), (&json!("secret"), Layer::Secret));
    assert_eq!(s.lookup("c").unwrap(), (&json!("env"), Layer::Env));
    assert_eq!(s.lookup("d").unwrap(), (&json!("project"), Layer::Project));
    assert!(s.lookup("zzz").is_none());
}

#[test]
fn duta_env_var_overrides_secret_file_and_effective_masks() {
    let p = project(&[]);
    let e = env(&[], &["api-key", "password"], &[("api-key", "from-file")]);
    let process = HashMap::from([("DUTA_API_KEY".to_string(), "from-env".to_string())]);
    let s = VarScope::build_with_process_env(&p, Some(&e), &RuntimeVars::new(), process);
    assert_eq!(s.lookup("api-key").unwrap().0, &json!("from-env"));
    assert!(s.is_secret("api-key"));

    let rows = s.effective();
    let key = rows.iter().find(|r| r.name == "api-key").unwrap();
    assert_eq!(key.display, "••••");
    assert!(key.secret && !key.missing);
    let pw = rows.iter().find(|r| r.name == "password").unwrap();
    assert!(pw.missing && pw.layer.is_none());
}

#[test]
fn resolves_url_query_and_headers() {
    let p = project(&[("server", "api.local:8080"), ("ver", "v{{n}}"), ("n", "2")]);
    let mut spec = get("{{server}}/{{ver}}/todos");
    spec.query = map(&[("limit", "5"), ("q", "a b&c")]);
    spec.headers = map(&[("X-Ver", "{{ver}}")]);
    let r = resolve("t", &spec, &scope(&p, None, &RuntimeVars::new())).unwrap();
    // No scheme → http:// is assumed; query pairs are encoded and appended.
    assert_eq!(
        r.url.as_str(),
        "http://api.local:8080/v2/todos?limit=5&q=a+b%26c"
    );
    assert_eq!(r.headers, vec![("X-Ver".to_string(), "v2".to_string())]);
    assert_eq!(r.body, ResolvedBody::None);
}

#[test]
fn collects_all_missing_variables_sorted() {
    let p = project(&[]);
    let mut spec = get("https://{{server}}/x/{{id}}");
    spec.headers = map(&[("Authorization", "Bearer {{token}}"), ("X", "{{id}}")]);
    spec.body = Some(Body::Text("{{$env.NOPE}}".into()));
    let s = scope(&p, None, &RuntimeVars::new());
    let err = resolve("t", &spec, &s).unwrap_err();
    assert_eq!(
        err,
        ResolveError::Missing(vec![
            "$env.NOPE".into(),
            "id".into(),
            "server".into(),
            "token".into()
        ])
    );
    assert_eq!(unresolved(&spec, &s).len(), 4);
}

#[test]
fn nested_variable_missing_is_reported() {
    let p = project(&[("base", "https://{{host}}")]);
    let err = resolve(
        "t",
        &get("{{base}}/x"),
        &scope(&p, None, &RuntimeVars::new()),
    )
    .unwrap_err();
    assert_eq!(err, ResolveError::Missing(vec!["host".into()]));
}

#[test]
fn detects_cycles() {
    let p = project(&[("a", "{{b}}"), ("b", "x{{a}}")]);
    let err = resolve(
        "t",
        &get("http://h/{{a}}"),
        &scope(&p, None, &RuntimeVars::new()),
    )
    .unwrap_err();
    assert_eq!(
        err,
        ResolveError::Cycle(vec!["a".into(), "b".into(), "a".into()])
    );
}

#[test]
fn depth_limit() {
    let names: Vec<String> = (0..12).map(|i| format!("v{i}")).collect();
    let vars: Vec<(String, String)> = (0..12)
        .map(|i| {
            (
                names[i].clone(),
                if i == 11 {
                    "end".into()
                } else {
                    format!("{{{{v{}}}}}", i + 1)
                },
            )
        })
        .collect();
    let refs: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let p = project(&refs);
    let err = resolve(
        "t",
        &get("http://h/{{v0}}"),
        &scope(&p, None, &RuntimeVars::new()),
    )
    .unwrap_err();
    assert!(matches!(err, ResolveError::TooDeep(_)), "{err:?}");
}

#[test]
fn json_body_leaves_and_typed_values() {
    let p = project(&[("name", "Ann"), ("count", "3"), ("bad", "not json")]);
    let rt = runtime(&[("id", json!(42)), ("tags", json!(["a", "b"]))]);
    let s = scope(&p, None, &rt);
    let mut spec = get("http://h/");
    spec.method = Method::Post;
    spec.body = Some(Body::Json(json!({
        "greeting": "hi {{name}}",
        "count": "{{count:json}}",
        "id": "{{id:json}}",
        "id_text": "{{id}}",
        "tags": "{{tags:json}}",
        "nested": [{"{{name}}": true}],
        "n": 1
    })));
    let r = resolve("t", &spec, &s).unwrap();
    assert_eq!(
        r.body,
        ResolvedBody::Json(json!({
            "greeting": "hi Ann",
            "count": 3,
            "id": 42,
            "id_text": "42",
            "tags": ["a", "b"],
            "nested": [{"Ann": true}],
            "n": 1
        }))
    );

    spec.body = Some(Body::Json(json!({"x": "{{bad:json}}"})));
    assert_eq!(
        resolve("t", &spec, &s).unwrap_err(),
        ResolveError::NotJson("bad".into())
    );
}

#[test]
fn form_body() {
    let p = project(&[("user", "ann")]);
    let mut spec = get("http://h/");
    spec.body = Some(Body::Form(map(&[
        ("username", "{{user}}"),
        ("grant", "password"),
    ])));
    let r = resolve("t", &spec, &scope(&p, None, &RuntimeVars::new())).unwrap();
    assert_eq!(
        r.body,
        ResolvedBody::Form(vec![
            ("username".into(), "ann".into()),
            ("grant".into(), "password".into())
        ])
    );
}

#[test]
fn builtins_and_process_env() {
    let p = project(&[]);
    let process = HashMap::from([("HOME_DIR".to_string(), "/home/ann".to_string())]);
    let s = VarScope::build_with_process_env(&p, None, &RuntimeVars::new(), process);
    let mut spec = get("http://h/{{$uuid}}");
    spec.headers = map(&[
        ("X-Ts", "{{$timestamp}}"),
        ("X-Now", "{{$now_iso}}"),
        ("X-Home", "{{$env.HOME_DIR}}"),
    ]);
    let r = resolve("t", &spec, &s).unwrap();
    let id = r.url.path().trim_start_matches('/');
    assert_eq!(id.len(), 36, "{id}");
    assert!(r.headers[0].1.parse::<u64>().unwrap() > 1_600_000_000);
    assert!(r.headers[1].1.ends_with('Z'), "{}", r.headers[1].1);
    assert_eq!(r.headers[2].1, "/home/ann");
}

#[test]
fn invalid_url_and_header() {
    let s = scope(&project(&[]), None, &RuntimeVars::new());
    assert!(matches!(
        resolve("t", &get(""), &s),
        Err(ResolveError::InvalidUrl { .. })
    ));
    assert!(matches!(
        resolve("t", &get("http://exa mple.com"), &s),
        Err(ResolveError::InvalidUrl { .. })
    ));

    let mut spec = get("http://h/");
    spec.headers = map(&[("Bad Name", "x")]);
    assert!(matches!(
        resolve("t", &spec, &s),
        Err(ResolveError::InvalidHeader { .. })
    ));
    spec.headers = map(&[("X", "line\nbreak")]);
    assert!(matches!(
        resolve("t", &spec, &s),
        Err(ResolveError::InvalidHeader { .. })
    ));
}

#[test]
fn template_errors_name_the_field() {
    let s = scope(&project(&[]), None, &RuntimeVars::new());
    let err = resolve("t", &get("http://h/{{oops"), &s).unwrap_err();
    assert_eq!(
        err,
        ResolveError::Template {
            at: "url".into(),
            error: TemplateError::Unclosed { offset: 9 }
        }
    );
}

#[test]
fn redaction_masks_secrets() {
    let p = project(&[]);
    let e = env(&[], &["token"], &[("token", "s3cr3t")]);
    let s = scope(&p, Some(&e), &RuntimeVars::new());
    let mut spec = get("http://h/?key={{token}}");
    spec.headers = map(&[("Authorization", "Bearer {{token}}")]);
    spec.body = Some(Body::Json(json!({"t": "{{token}}"})));
    let r = resolve("t", &spec, &s).unwrap();
    assert_eq!(r.headers[0].1, "Bearer s3cr3t");

    let red = r.redacted();
    assert_eq!(red.headers[0].1, "Bearer ••••");
    assert_eq!(red.body, ResolvedBody::Json(json!({"t": "••••"})));
    assert!(!red.url.as_str().contains("s3cr3t"));
    assert!(!r.summary().contains("s3cr3t"));
}
