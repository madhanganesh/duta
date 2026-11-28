use std::fs;
use std::path::{Path, PathBuf};

use duta_core::StoreError;
use duta_core::model::{Body, Method, RequestSlot, RequestSpec};
use duta_core::store::{self, create_env, create_project, load_project, scan, validate_name};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// Copies `examples/todopad` into a temp workspace so that tests can modify it.
fn temp_todopad() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dst = tmp.path().join("todopad");
    copy_dir(&examples().join("todopad"), &dst);
    (tmp, dst)
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        let target = dst.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn scan_examples_finds_todopad() {
    let ws = scan(&examples()).unwrap();
    let names: Vec<_> = ws.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["todopad"]);
    assert!(!ws.is_single_project());
}

#[test]
fn scan_project_dir_is_single_project() {
    let ws = scan(&examples().join("todopad")).unwrap();
    assert!(ws.is_single_project());
    assert_eq!(ws.projects[0].name, "todopad");
}

#[test]
fn scan_missing_dir_fails() {
    assert!(matches!(
        scan(Path::new("/definitely/not/here")),
        Err(StoreError::WorkspaceNotFound(_))
    ));
}

#[test]
fn load_todopad() {
    let p = load_project(&examples().join("todopad")).unwrap();
    assert_eq!(p.name, "todopad");
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(p.env_names().collect::<Vec<_>>(), ["dev", "prod"]);
    assert_eq!(p.default_env(), Some("dev"));
    let names: Vec<_> = p.requests.iter().map(RequestSlot::name).collect();
    assert_eq!(names, ["auth", "get_todos", "create_todo", "delete_todo"]);

    let get = p.requests[1].spec().unwrap();
    assert_eq!(get.method, Method::Get);
    assert_eq!(get.url, "https://{{server}}/todos");
    assert_eq!(get.query["_limit"].as_str(), "5"); // numbers become strings
    assert_eq!(p.manifest.variables["todo_id"].as_str(), "1");
    assert_eq!(p.envs["prod"].secret_names, ["password"]);

    let create = p.requests[2].spec().unwrap();
    assert!(matches!(&create.body, Some(Body::Json(v)) if v["title"] == "Buy milk"));
}

#[test]
fn broken_request_is_invalid_and_others_still_load() {
    let (_tmp, dir) = temp_todopad();
    fs::write(
        dir.join("requests/broken.yaml"),
        "method: GET\nurl: [oops\n",
    )
    .unwrap();
    fs::write(
        dir.join("requests/bad_template.yaml"),
        "method: GET\nurl: https://{{server\n",
    )
    .unwrap();
    fs::write(
        dir.join("requests/bad capture.yaml"),
        "method: GET\nurl: x\n",
    )
    .unwrap();

    let p = load_project(&dir).unwrap();
    assert_eq!(p.requests.len(), 7);
    let invalid: Vec<_> = p
        .requests
        .iter()
        .filter_map(|r| match r {
            RequestSlot::Invalid { name, error, .. } => Some((name.as_str(), error.clone())),
            RequestSlot::Ok { .. } => None,
        })
        .collect();
    assert_eq!(invalid.len(), 3, "{invalid:?}");
    assert!(
        invalid
            .iter()
            .any(|(n, e)| *n == "bad_template" && e.contains("url: unclosed"))
    );
    assert!(
        invalid
            .iter()
            .any(|(n, e)| *n == "bad capture" && e.contains("invalid name"))
    );
    assert!(invalid.iter().any(|(n, _)| *n == "broken"));
}

#[test]
fn invalid_capture_is_reported() {
    let (_tmp, dir) = temp_todopad();
    fs::write(
        dir.join("requests/x.yaml"),
        "method: GET\nurl: u\ncapture:\n  id: nope\n",
    )
    .unwrap();
    let p = load_project(&dir).unwrap();
    let slot = &p.requests[p.request_index("x").unwrap()];
    assert!(matches!(slot, RequestSlot::Invalid { error, .. } if error.contains("capture.id")));
}

#[test]
fn unknown_fields_and_methods_are_rejected() {
    let (_tmp, dir) = temp_todopad();
    fs::write(
        dir.join("requests/a.yaml"),
        "method: GET\nurl: u\nheadrs: {}\n",
    )
    .unwrap();
    fs::write(dir.join("requests/b.yaml"), "method: FETCH\nurl: u\n").unwrap();
    fs::write(dir.join("requests/c.yaml"), "method: get\nurl: u\n").unwrap(); // lowercase is fine
    let p = load_project(&dir).unwrap();
    let get = |n: &str| &p.requests[p.request_index(n).unwrap()];
    assert!(matches!(get("a"), RequestSlot::Invalid { error, .. } if error.contains("headrs")));
    assert!(matches!(get("b"), RequestSlot::Invalid { .. }));
    assert!(matches!(get("c"), RequestSlot::Ok { .. }));
}

#[test]
fn warnings_do_not_block_loading() {
    let (_tmp, dir) = temp_todopad();
    fs::write(
        dir.join("duta.yaml"),
        "default_env: staging\norder: [get_todos, missing]\n",
    )
    .unwrap();
    fs::write(dir.join("envs/broken.yaml"), "variables: [1, 2]\n").unwrap();
    fs::write(
        dir.join("requests/auth.yaml"),
        "name: login\nmethod: POST\nurl: u\n",
    )
    .unwrap();

    let p = load_project(&dir).unwrap();
    assert_eq!(p.requests[0].name(), "get_todos");
    assert_eq!(p.requests[1].name(), "auth"); // then alphabetical
    assert_eq!(p.env_names().collect::<Vec<_>>(), ["dev", "prod"]);
    assert_eq!(p.default_env(), Some("dev")); // falls back to the first env
    let w = p.warnings.join("\n");
    assert!(w.contains("default_env \"staging\""), "{w}");
    assert!(w.contains("unknown request \"missing\""), "{w}");
    assert!(w.contains("skipped env broken"), "{w}");
    assert!(w.contains("differs from the file name"), "{w}");
}

#[test]
fn secret_file_is_merged() {
    let (_tmp, dir) = temp_todopad();
    fs::write(
        dir.join("envs/prod.secret.yaml"),
        "variables:\n  password: hunter2\n",
    )
    .unwrap();
    let p = load_project(&dir).unwrap();
    assert_eq!(p.envs["prod"].secret_values["password"].as_str(), "hunter2");
    assert!(!p.envs.contains_key("prod.secret"));
}

#[test]
fn bad_manifest_is_fatal() {
    let (_tmp, dir) = temp_todopad();
    fs::write(dir.join("duta.yaml"), "name: [x\n").unwrap();
    assert!(matches!(load_project(&dir), Err(StoreError::Parse { .. })));
}

#[test]
fn empty_files_are_allowed() {
    let (_tmp, dir) = temp_todopad();
    fs::write(dir.join("duta.yaml"), "").unwrap();
    fs::write(dir.join("envs/dev.yaml"), "").unwrap();
    let p = load_project(&dir).unwrap();
    assert!(p.envs["dev"].variables.is_empty());
}

#[test]
fn create_project_and_env_then_load() {
    let tmp = tempfile::tempdir().unwrap();
    let r = create_project(tmp.path(), "shop").unwrap();
    assert_eq!(r.name, "shop");
    assert!(r.dir.join(".gitignore").is_file());

    let ws = scan(tmp.path()).unwrap();
    assert_eq!(ws.projects, std::slice::from_ref(&r));

    let p = load_project(&r.dir).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(p.default_env(), Some("dev"));
    assert!(p.requests.is_empty());

    create_env(&r.dir, "staging").unwrap();
    let p = load_project(&r.dir).unwrap();
    assert_eq!(p.env_names().collect::<Vec<_>>(), ["dev", "staging"]);

    assert!(matches!(
        create_project(tmp.path(), "shop"),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(matches!(
        create_env(&r.dir, "staging"),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(matches!(
        create_project(&r.dir, "nested"),
        Err(StoreError::SingleProjectWorkspace(_))
    ));
}

#[test]
fn name_validation() {
    for ok in ["a", "get_todos", "v2-api", "9lives"] {
        assert!(validate_name(ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "_x",
        "-x",
        "has space",
        "dot.ted",
        "slash/x",
        &"a".repeat(65),
    ] {
        assert!(validate_name(bad).is_err(), "{bad}");
    }
}

#[test]
fn body_round_trips_as_single_key_map() {
    let yaml = "method: POST\nurl: u\nbody:\n  json:\n    a: 1\n";
    let spec: RequestSpec = serde_yaml::from_str(yaml).unwrap();
    let out = serde_yaml::to_string(&spec).unwrap();
    assert!(out.contains("body:\n  json:\n    a: 1"), "{out}");
    assert!(!out.contains('!'), "no YAML tags expected: {out}");
    let text: RequestSpec =
        serde_yaml::from_str("method: POST\nurl: u\nbody:\n  text: hi\n").unwrap();
    assert_eq!(text.body, Some(Body::Text("hi".into())));
}

#[test]
fn resolve_root_prefers_explicit_dir() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(store::resolve_root(Some(tmp.path())).unwrap(), tmp.path());
    assert!(store::resolve_root(Some(Path::new("/nope/nope"))).is_err());
}

fn blank(method: Method, url: &str) -> RequestSpec {
    RequestSpec {
        name: None,
        description: None,
        method,
        url: url.into(),
        query: Default::default(),
        headers: Default::default(),
        body: None,
        capture: Default::default(),
        timeout_ms: None,
    }
}

#[test]
fn create_request_writes_a_clean_file_that_loads() {
    let (_tmp, dir) = temp_todopad();
    let spec = blank(Method::Get, "https://{{server}}/users");
    let path = store::create_request(&dir, "list_users", &spec).unwrap();
    assert_eq!(path, dir.join("requests/list_users.yaml"));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "method: GET\nurl: https://{{server}}/users\n"
    );
    let project = load_project(&dir).unwrap();
    let slot = &project.requests[project.request_index("list_users").unwrap()];
    assert_eq!(slot.spec(), Some(&spec));

    // Existing names and invalid names are refused.
    assert!(matches!(
        store::create_request(&dir, "list_users", &spec),
        Err(StoreError::AlreadyExists(_))
    ));
    assert!(matches!(
        store::create_request(&dir, "../evil", &spec),
        Err(StoreError::InvalidName { .. })
    ));
}

#[test]
fn save_request_overwrites_atomically() {
    let (_tmp, dir) = temp_todopad();
    let path = dir.join("requests/get_todos.yaml");
    let mut spec = load_project(&dir).unwrap().requests[1]
        .spec()
        .unwrap()
        .clone();
    spec.method = Method::Post;
    spec.url = "https://{{server}}/todos/{{todo_id}}".into();
    store::save_request(&path, &spec).unwrap();

    let reloaded = load_project(&dir).unwrap();
    assert_eq!(reloaded.requests[1].spec(), Some(&spec));
    // No temporary file is left behind.
    let leftovers: Vec<_> = fs::read_dir(dir.join("requests"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn set_env_var_persists_values_and_secrets() {
    let (_tmp, dir) = temp_todopad();
    let dev = dir.join("envs/dev.yaml");
    let before = fs::read_to_string(&dev).unwrap();

    assert_eq!(
        store::set_env_var(&dir, "dev", "token", Some("abc"), false).unwrap(),
        dev
    );
    let after = fs::read_to_string(&dev).unwrap();
    assert_eq!(
        after,
        format!("{}  token: abc\n", before),
        "one line appended"
    );
    let p = load_project(&dir).unwrap();
    assert_eq!(p.envs["dev"].variables["token"].as_str(), "abc");

    // Secrets go to the gitignored secret file, created on demand.
    let path = store::set_env_var(&dir, "prod", "password", Some("hunter2"), true).unwrap();
    assert_eq!(path, dir.join("envs/prod.secret.yaml"));
    let p = load_project(&dir).unwrap();
    assert_eq!(p.envs["prod"].secret_values["password"].as_str(), "hunter2");
    assert!(
        !fs::read_to_string(dir.join("envs/prod.yaml"))
            .unwrap()
            .contains("hunter2")
    );

    // Removing restores the original file.
    store::set_env_var(&dir, "dev", "token", None, false).unwrap();
    assert_eq!(fs::read_to_string(&dev).unwrap(), before);

    assert!(matches!(
        store::set_env_var(&dir, "dev", "bad name", Some("x"), false),
        Err(StoreError::InvalidName { .. })
    ));
}

#[test]
fn rename_request_moves_the_file_and_updates_order() {
    let (_tmp, dir) = temp_todopad();
    let manifest = dir.join("duta.yaml");
    let before = fs::read_to_string(&manifest).unwrap();

    let path = store::rename_request(&dir, "get_todos", "list_todos").unwrap();
    assert_eq!(path, dir.join("requests/list_todos.yaml"));
    assert!(!dir.join("requests/get_todos.yaml").exists());
    // Only the order entry changed; comments are kept.
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        before.replace("get_todos", "list_todos")
    );
    let p = load_project(&dir).unwrap();
    let names: Vec<_> = p.requests.iter().map(|r| r.name()).collect();
    assert_eq!(names, ["auth", "list_todos", "create_todo", "delete_todo"]);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);

    // Block-style lists and names that contain the old name as a part.
    fs::write(&manifest, "order:\n  - auth\n  - auth_extra # keep\n").unwrap();
    store::rename_request(&dir, "auth", "login").unwrap();
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        "order:\n  - login\n  - auth_extra # keep\n"
    );

    assert!(matches!(
        store::rename_request(&dir, "login", "create_todo"),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn delete_request_removes_the_file_and_the_order_entry() {
    let (_tmp, dir) = temp_todopad();
    let manifest = dir.join("duta.yaml");
    let before = fs::read_to_string(&manifest).unwrap();

    store::delete_request(&dir, "get_todos", &dir.join("requests/get_todos.yaml")).unwrap();
    assert!(!dir.join("requests/get_todos.yaml").exists());
    // Only the order list changed; comments are kept.
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        before.replace("get_todos, ", "")
    );
    let p = load_project(&dir).unwrap();
    let names: Vec<_> = p.requests.iter().map(|r| r.name()).collect();
    assert_eq!(names, ["auth", "create_todo", "delete_todo"]);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);

    // Block-style lists, and a file that is already gone.
    fs::write(&manifest, "order:\n  - auth # first\n  - create_todo\n").unwrap();
    store::delete_request(&dir, "create_todo", &dir.join("requests/create_todo.yaml")).unwrap();
    store::delete_request(&dir, "create_todo", &dir.join("requests/create_todo.yaml")).unwrap();
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        "order:\n  - auth # first\n"
    );
}
