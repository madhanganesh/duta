use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use duta_core::HttpError;
use duta_core::http::{Runner, RunnerConfig};
use duta_core::model::{Body, Method, Project, ProjectManifest, RequestSpec, Scalar};
use duta_core::vars::{ResolvedRequest, RuntimeVars, VarScope, resolve};
use indexmap::IndexMap;
use serde_json::json;
use wiremock::matchers::{body_json, body_string, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn spec(m: Method, url: &str) -> RequestSpec {
    RequestSpec {
        name: None,
        description: None,
        method: m,
        url: url.into(),
        query: IndexMap::new(),
        headers: IndexMap::new(),
        body: None,
        capture: IndexMap::new(),
        timeout_ms: None,
    }
}

fn map(pairs: &[(&str, &str)]) -> IndexMap<String, Scalar> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), (*v).into()))
        .collect()
}

/// Resolves `spec` with `server` set to the mock server's address.
fn resolved(server: &MockServer, spec: &RequestSpec) -> ResolvedRequest {
    let project = Project {
        dir: PathBuf::from("p"),
        name: "p".into(),
        manifest: ProjectManifest {
            variables: map(&[("server", &server.uri())]),
            ..Default::default()
        },
        envs: IndexMap::new(),
        requests: vec![],
        warnings: vec![],
    };
    let scope =
        VarScope::build_with_process_env(&project, None, &RuntimeVars::new(), HashMap::new());
    resolve("t", spec, &scope).unwrap()
}

fn runner() -> Runner {
    Runner::new(RunnerConfig::default()).unwrap()
}

#[tokio::test]
async fn get_with_query_and_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/todos"))
        .and(query_param("_limit", "5"))
        .and(header("authorization", "Bearer abc"))
        .and(header(
            "user-agent",
            format!("duta/{}", duta_core::VERSION).as_str(),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([{"id": 1}]))
                .insert_header("x-request-id", "r1"),
        )
        .mount(&server)
        .await;

    let mut s = spec(Method::Get, "{{server}}/todos");
    s.query = map(&[("_limit", "5")]);
    s.headers = map(&[("Authorization", "Bearer abc")]);
    let resp = runner().send(resolved(&server, &s)).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.status_line(), "200 OK");
    assert_eq!(resp.version, "HTTP/1.1");
    assert_eq!(resp.header("X-Request-Id"), Some("r1"));
    assert_eq!(resp.content_type(), Some("application/json"));
    assert_eq!(resp.json(), Some(json!([{"id": 1}])));
    assert!(!resp.truncated);
}

#[tokio::test]
async fn post_json_sets_content_type() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(header("content-type", "application/json"))
        .and(body_json(json!({"title": "milk"})))
        .respond_with(ResponseTemplate::new(201))
        .mount(&server)
        .await;
    let mut s = spec(Method::Post, "{{server}}/todos");
    s.body = Some(Body::Json(json!({"title": "milk"})));
    let resp = runner().send(resolved(&server, &s)).await.unwrap();
    assert_eq!(resp.status_line(), "201 Created");
}

#[tokio::test]
async fn post_text_and_user_content_type_wins() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(header("content-type", "application/xml"))
        .and(body_string("<a/>"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let mut s = spec(Method::Put, "{{server}}/doc");
    s.headers = map(&[("Content-Type", "application/xml")]);
    s.body = Some(Body::Text("<a/>".into()));
    let resp = runner().send(resolved(&server, &s)).await.unwrap();
    assert_eq!(resp.status, 204);
    assert!(resp.body.is_empty());
}

#[tokio::test]
async fn post_form() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string("user=ann&scope=a+b"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let mut s = spec(Method::Post, "{{server}}/login");
    s.body = Some(Body::Form(map(&[("user", "ann"), ("scope", "a b")])));
    assert_eq!(
        runner().send(resolved(&server, &s)).await.unwrap().status,
        200
    );
}

#[tokio::test]
async fn non_2xx_is_a_response_not_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_body_string("nope"))
        .mount(&server)
        .await;
    let resp = runner()
        .send(resolved(&server, &spec(Method::Get, "{{server}}/x")))
        .await
        .unwrap();
    assert_eq!(resp.status_line(), "404 Not Found");
    assert!(!resp.is_success());
    assert_eq!(&resp.body[..], b"nope");
}

#[tokio::test]
async fn timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let mut s = spec(Method::Get, "{{server}}/slow");
    s.timeout_ms = Some(200);
    let err = runner().send(resolved(&server, &s)).await.unwrap_err();
    assert_eq!(err, HttpError::Timeout(Duration::from_millis(200)));
    assert_eq!(err.to_string(), "request timed out after 200 ms");
}

#[tokio::test]
async fn body_cap_truncates() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("x".repeat(5000)))
        .mount(&server)
        .await;
    let runner = Runner::new(RunnerConfig {
        max_body_bytes: 1000,
        ..Default::default()
    })
    .unwrap();
    let resp = runner
        .send(resolved(&server, &spec(Method::Get, "{{server}}/big")))
        .await
        .unwrap();
    assert!(resp.truncated);
    assert_eq!(resp.body.len(), 1000);
}

#[tokio::test]
async fn follows_redirects() {
    let server = MockServer::start().await;
    Mock::given(path("/old"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/new"))
        .mount(&server)
        .await;
    Mock::given(path("/new"))
        .respond_with(ResponseTemplate::new(200).set_body_string("here"))
        .mount(&server)
        .await;
    let resp = runner()
        .send(resolved(&server, &spec(Method::Get, "{{server}}/old")))
        .await
        .unwrap();
    assert_eq!(resp.status, 200);
    assert!(resp.url.ends_with("/new"), "{}", resp.url);
}

#[tokio::test]
async fn connection_refused() {
    // Bind and drop a listener to get a port that nothing listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let project = Project {
        dir: PathBuf::from("p"),
        name: "p".into(),
        manifest: ProjectManifest::default(),
        envs: IndexMap::new(),
        requests: vec![],
        warnings: vec![],
    };
    let scope =
        VarScope::build_with_process_env(&project, None, &RuntimeVars::new(), HashMap::new());
    let req = resolve(
        "t",
        &spec(Method::Get, &format!("127.0.0.1:{port}/")),
        &scope,
    )
    .unwrap();
    let err = runner().send(req).await.unwrap_err();
    let HttpError::Connect(msg) = &err else {
        panic!("expected Connect, got {err:?}");
    };
    assert!(msg.to_lowercase().contains("refused"), "{msg}");
    assert!(!msg.contains("error sending request"), "{msg}");
}
