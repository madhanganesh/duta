#![allow(dead_code)]

use std::path::{Path, PathBuf};

use duta_core::model::{ProjectRef, Workspace};
use duta_core::store;
use duta_tui::event::Event;
use duta_tui::state::AppState;
use ratatui::crossterm::event::{Event as CtEvent, KeyCode, KeyEvent, KeyModifiers};

pub fn todopad_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/todopad")
}

/// A workspace with a fake root (so snapshots don't contain machine paths) and the
/// given project names. Only `todopad` points at a real directory.
pub fn workspace(names: &[&str]) -> Workspace {
    Workspace {
        root: PathBuf::from("workspace"),
        projects: names
            .iter()
            .map(|n| ProjectRef {
                name: n.to_string(),
                dir: if *n == "todopad" {
                    todopad_dir()
                } else {
                    PathBuf::from(n)
                },
            })
            .collect(),
    }
}

/// A state with `examples/todopad` open on its default env.
pub fn todopad_state() -> AppState {
    let mut s = AppState::new(workspace(&["shop", "todopad"]));
    s.install_project(store::load_project(&todopad_dir()).unwrap(), None, None);
    s.dirty = false;
    s
}

pub fn key(code: KeyCode) -> Event {
    Event::Term(CtEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}

pub fn ch(c: char) -> Event {
    key(KeyCode::Char(c))
}

pub fn ctrl(c: char) -> Event {
    Event::Term(CtEvent::Key(KeyEvent::new(
        KeyCode::Char(c),
        KeyModifiers::CONTROL,
    )))
}

/// A response with a JSON body.
pub fn json_response(status: u16, body: &str) -> duta_core::http::Response {
    duta_core::http::Response {
        status,
        reason: Some(if status < 300 { "OK" } else { "Unauthorized" }.into()),
        version: "HTTP/1.1".into(),
        url: "https://example.test/".into(),
        headers: vec![
            ("content-type".into(), "application/json".into()),
            ("x-request-id".into(), "r-1".into()),
        ],
        body: body.to_owned().into(),
        truncated: false,
        elapsed: std::time::Duration::from_millis(42),
    }
}

pub fn http_ok(run: u64, request: &str, resp: duta_core::http::Response) -> Event {
    Event::Http {
        run,
        request: request.into(),
        result: Ok(Box::new(resp)),
    }
}
