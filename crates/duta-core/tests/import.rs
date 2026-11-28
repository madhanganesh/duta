use std::fs;
use std::path::{Path, PathBuf};

use duta_core::StoreError;
use duta_core::import::{NOTES_FILE, import_project};
use duta_core::model::{Body, Method};
use duta_core::store::load_project;
use serde_json::json;

fn postman_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/postman")
}

#[test]
fn imports_the_sample_collection_with_its_environments() {
    let tmp = tempfile::tempdir().unwrap();
    let report = import_project(tmp.path(), None, postman_dir().to_str().unwrap()).unwrap();

    // The name comes from the collection; envs from the environment files.
    assert_eq!(report.project.name, "todo-api");
    assert_eq!(report.requests, 8);
    assert_eq!(report.envs, ["dev", "production-eu"]);

    let p = load_project(&report.project.dir).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    let names: Vec<_> = p.requests.iter().map(|r| r.name()).collect();
    assert_eq!(
        names,
        [
            "auth_login",
            "todos_list_todos",
            "todos_get_todo",
            "todos_create_todo",
            "todos_update_todo_form",
            "todos_delete_todo",
            "upload_avatar",
            "search_graphql",
        ],
        "collection order, folders flattened"
    );
    assert!(
        p.requests.iter().all(|r| r.spec().is_some()),
        "every file loads"
    );
    let spec = |n: &str| p.requests[p.request_index(n).unwrap()].spec().unwrap();

    // Login: no auth, JSON body with $guid → $uuid, the test script → a capture.
    let login = spec("auth_login");
    assert_eq!(login.method, Method::Post);
    assert!(!login.headers.contains_key("Authorization"));
    assert_eq!(
        login.body,
        Some(Body::Json(
            json!({"username": "{{username}}", "access_token": "demo-{{$uuid}}"})
        ))
    );
    assert_eq!(login.capture["token"], "$.json.access_token");
    assert_eq!(
        login.description.as_deref(),
        Some("Log in and keep the token for the other requests.")
    );

    // List: collection bearer auth inherited, disabled query param skipped.
    let list = spec("todos_list_todos");
    assert_eq!(list.url, "{{baseUrl}}/todos");
    assert_eq!(list.headers["Authorization"].as_str(), "Bearer {{token}}");
    let query: Vec<_> = list
        .query
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(query, [("_limit", "{{pageSize}}")]);

    // Path variable :id → {{id}} with its value as a project default.
    assert_eq!(spec("todos_get_todo").url, "{{baseUrl}}/todos/{{id}}");
    assert_eq!(p.manifest.variables["id"].as_str(), "1");
    // Unknown dynamic variable → a plain variable.
    assert_eq!(
        spec("todos_get_todo").headers["X-Request-Id"].as_str(),
        "{{randomInt}}"
    );

    // Invalid JSON (unquoted {{userId}}) is kept as text.
    assert!(
        matches!(&spec("todos_create_todo").body, Some(Body::Text(t)) if t.contains("{{userId}},"))
    );
    assert!(
        matches!(&spec("todos_update_todo_form").body, Some(Body::Form(f)) if f["completed"].as_str() == "true")
    );
    assert!(matches!(&spec("upload_avatar").body, Some(Body::Form(f)) if f.len() == 1));
    assert_eq!(
        spec("search_graphql").body,
        Some(Body::Json(
            json!({"query": "query { todos { id title } }", "variables": {"limit": 5}})
        ))
    );

    // Collection variables and environments, with the secret kept apart.
    assert_eq!(
        p.manifest.variables["baseUrl"].as_str(),
        "https://jsonplaceholder.typicode.com"
    );
    assert_eq!(p.manifest.default_env.as_deref(), Some("dev"));
    assert_eq!(p.envs["dev"].variables["userId"].as_str(), "1");
    assert!(
        !p.envs["dev"].variables.contains_key("unused"),
        "disabled values are skipped"
    );
    let prod = &p.envs["production-eu"];
    assert_eq!(
        prod.variables["baseUrl"].as_str(),
        "https://api.todopad.example"
    );
    assert_eq!(prod.secret_names, ["password"]);
    assert_eq!(prod.secret_values["password"].as_str(), "s3cr3t");
    let prod_file = fs::read_to_string(report.project.dir.join("envs/production-eu.yaml")).unwrap();
    assert!(
        !prod_file.contains("s3cr3t"),
        "secrets stay out of the env file"
    );
    assert_eq!(
        fs::read_to_string(report.project.dir.join(".gitignore")).unwrap(),
        "envs/*.secret.yaml\n"
    );

    // What couldn't be converted is listed.
    let notes = fs::read_to_string(report.project.dir.join(NOTES_FILE)).unwrap();
    for expected in [
        "{{$randomInt}} has no duta equivalent",
        "isn't valid JSON as written",
        "file upload field skipped",
        "multipart form-data is sent as a URL-encoded form",
        "pre-request script not converted",
        "auth_login: 3 line(s) of test script not converted",
    ] {
        assert!(
            notes.contains(expected),
            "missing note {expected:?} in:\n{notes}"
        );
    }
    assert_eq!(
        report.notes.len(),
        notes.lines().filter(|l| l.starts_with("- ")).count()
    );
}

#[test]
fn a_name_can_be_given_and_sources_can_be_a_list_of_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = postman_dir();
    let sources = format!(
        "{}, {}",
        dir.join("todo-api.postman_collection.json").display(),
        dir.join("prod.postman_environment.json").display()
    );
    let report = import_project(tmp.path(), Some("work"), &sources).unwrap();
    assert_eq!(report.project.name, "work");
    assert_eq!(report.envs, ["production-eu"]);
}

#[test]
fn a_collection_alone_gets_a_dev_env() {
    let tmp = tempfile::tempdir().unwrap();
    let file = postman_dir().join("todo-api.postman_collection.json");
    let report = import_project(tmp.path(), None, file.to_str().unwrap()).unwrap();
    assert_eq!(report.envs, ["dev"]);
    assert!(
        load_project(&report.project.dir)
            .unwrap()
            .envs
            .contains_key("dev")
    );
}

#[test]
fn errors_leave_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    // No collection in the source.
    let env_only = postman_dir().join("dev.postman_environment.json");
    let err = import_project(tmp.path(), Some("x"), env_only.to_str().unwrap()).unwrap_err();
    assert!(
        err.to_string()
            .contains("no Postman collection or OpenAPI spec found"),
        "{err}"
    );
    // A missing path.
    assert!(import_project(tmp.path(), Some("x"), "/nope/nothing.json").is_err());
    // An existing project name.
    fs::create_dir(tmp.path().join("taken")).unwrap();
    let dir = postman_dir();
    assert!(matches!(
        import_project(tmp.path(), Some("taken"), dir.to_str().unwrap()),
        Err(StoreError::AlreadyExists(_))
    ));
    // Nothing else was created.
    let entries: Vec<_> = fs::read_dir(tmp.path()).unwrap().collect();
    assert_eq!(entries.len(), 1);
}

fn openapi_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/openapi/tasks-api.yaml")
}

#[test]
fn imports_an_openapi_spec() {
    let tmp = tempfile::tempdir().unwrap();
    let report = import_project(tmp.path(), None, openapi_file().to_str().unwrap()).unwrap();
    assert_eq!(report.project.name, "tasks-api");
    assert_eq!(report.envs, ["development", "production"]);

    let p = load_project(&report.project.dir).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    let names: Vec<_> = p.requests.iter().map(|r| r.name()).collect();
    assert_eq!(
        names,
        [
            "list_tasks",
            "create_task",
            "get_task",
            "delete_todos_id",
            "get_health"
        ],
        "operationId, else method and path; spec order"
    );
    let spec = |n: &str| p.requests[p.request_index(n).unwrap()].spec().unwrap();

    // Required query with its example; optional ones in the description.
    let list = spec("list_tasks");
    assert_eq!(list.url, "{{baseUrl}}/todos");
    assert_eq!(list.query["_limit"].as_str(), "5");
    assert!(!list.query.contains_key("completed"));
    assert_eq!(
        list.description.as_deref(),
        Some("List tasks · optional query: completed")
    );
    // Global security: the first scheme, bearer.
    assert_eq!(list.headers["Authorization"].as_str(), "Bearer {{token}}");

    // Body skeleton from a $ref schema, with examples and defaults.
    assert_eq!(
        spec("create_task").body,
        Some(Body::Json(json!({
            "title": "Buy milk", "completed": false, "due": "2024-01-01", "tags": ["string"]
        })))
    );
    assert_eq!(spec("create_task").method, Method::Post);

    // Path parameters from the path item, with the example as a default.
    assert_eq!(spec("get_task").url, "{{baseUrl}}/todos/{{id}}");
    assert_eq!(p.manifest.variables["id"].as_str(), "1");
    // Operation security overrides the global one; `security: []` means none.
    let delete = spec("delete_todos_id");
    assert_eq!(delete.headers["X-API-Key"].as_str(), "{{api_key_auth}}");
    assert!(!delete.headers.contains_key("Authorization"));
    assert!(spec("get_health").headers.is_empty());

    // Servers become environments, server variables filled in; auth values are
    // declared secrets, so `v` lists them as missing until set.
    assert_eq!(
        p.envs["development"].variables["baseUrl"].as_str(),
        "https://jsonplaceholder.typicode.com"
    );
    assert_eq!(
        p.envs["production"].variables["baseUrl"].as_str(),
        "https://eu.tasks.example/v1"
    );
    assert_eq!(p.envs["production"].secret_names, ["token", "api_key_auth"]);
    assert_eq!(p.manifest.default_env.as_deref(), Some("development"));

    let manifest = fs::read_to_string(report.project.dir.join("duta.yaml")).unwrap();
    assert!(manifest.starts_with("# Imported from the OpenAPI 3.0.3 spec \"Tasks API\"."));
    let notes = fs::read_to_string(report.project.dir.join(NOTES_FILE)).unwrap();
    assert!(
        notes.contains("set the auth value(s) token, api_key_auth"),
        "{notes}"
    );
}

#[test]
fn imports_a_swagger_2_spec_in_json() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("pets.json");
    fs::write(
        &file,
        json!({
            "swagger": "2.0",
            "info": {"title": "Pets", "version": "1"},
            "host": "petstore.example",
            "basePath": "/v2",
            "schemes": ["https"],
            "securityDefinitions": {"key": {"type": "apiKey", "in": "query", "name": "api_key"}},
            "security": [{"key": []}],
            "paths": {
                "/pets/{petId}": {
                    "get": {"operationId": "getPet",
                            "parameters": [{"name": "petId", "in": "path", "required": true,
                                            "type": "integer", "x-example": 7}]}
                },
                "/pets": {
                    "post": {"parameters": [{"name": "body", "in": "body",
                             "schema": {"$ref": "#/definitions/Pet"}}]}
                }
            },
            "definitions": {"Pet": {"type": "object", "properties": {"name": {"type": "string"}}}}
        })
        .to_string(),
    )
    .unwrap();
    let out = tempfile::tempdir().unwrap();
    let report = import_project(out.path(), Some("pets"), file.to_str().unwrap()).unwrap();
    let p = load_project(&report.project.dir).unwrap();
    assert_eq!(
        p.envs["default"].variables["baseUrl"].as_str(),
        "https://petstore.example/v2"
    );
    let get = p.requests[p.request_index("get_pet").unwrap()]
        .spec()
        .unwrap();
    assert_eq!(get.url, "{{baseUrl}}/pets/{{petId}}");
    assert_eq!(get.query["api_key"].as_str(), "{{key}}");
    assert_eq!(p.manifest.variables["petId"].as_str(), "7");
    let post = p.requests[p.request_index("post_pets").unwrap()]
        .spec()
        .unwrap();
    assert_eq!(post.body, Some(Body::Json(json!({"name": "string"}))));
}
