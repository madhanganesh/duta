mod common;

use std::path::PathBuf;

use common::*;
use duta_core::StoreError;
use duta_core::store;
use duta_tui::effect::Effect;
use duta_tui::event::Event;
use duta_tui::state::{AppState, Focus, Level, MainTab, Modal, PickerKind, PickerRow};
use duta_tui::update::update;
use ratatui::crossterm::event::{
    Event as CtEvent, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers,
};

fn send(s: &mut AppState, events: impl IntoIterator<Item = Event>) -> Vec<Effect> {
    events.into_iter().flat_map(|e| update(s, e)).collect()
}

fn typed(text: &str) -> Vec<Event> {
    text.chars().map(ch).collect()
}

/// The hint for `key` in the request list's footer.
/// Makes an unsaved change to the selected request through the form: `e`, Tab to
/// the URL, append `2`, Enter.
fn modify(s: &mut AppState) {
    s.focus = Focus::Sidebar;
    send(
        s,
        [ch('e'), key(KeyCode::Tab), ch('2'), key(KeyCode::Enter)],
    );
    assert!(s.modal.is_none());
}

fn hint(s: &AppState, key: &str) -> Option<&'static str> {
    duta_tui::keymap::pane_hints(s, duta_tui::keymap::Pane::Requests)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, h)| h)
}

fn project_form(s: &AppState) -> &duta_tui::state::ProjectForm {
    match &s.modal {
        Some(Modal::ProjectForm(f)) => f,
        other => panic!("expected the new-project form, got {other:?}"),
    }
}

fn picker(s: &AppState) -> &duta_tui::state::Picker {
    match &s.modal {
        Some(Modal::Picker(p)) => p,
        other => panic!("expected a picker, got {other:?}"),
    }
}

// ── Quitting and basics ──────────────────────────────────────────────────────

#[test]
fn q_and_ctrl_c_quit() {
    let mut s = todopad_state();
    assert_eq!(update(&mut s, ch('q')), [Effect::Quit]);
    assert_eq!(update(&mut s, ctrl('c')), [Effect::Quit]);
}

#[test]
fn ctrl_c_quits_from_a_modal_but_q_types() {
    let mut s = todopad_state();
    update(&mut s, ctrl('p'));
    assert!(update(&mut s, ch('q')).is_empty());
    assert_eq!(picker(&s).filter, "q");
    assert_eq!(update(&mut s, ctrl('c')), [Effect::Quit]);
}

#[test]
fn key_release_is_ignored() {
    let mut s = todopad_state();
    let release = KeyEvent {
        code: KeyCode::Char('q'),
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Release,
        state: KeyEventState::NONE,
    };
    assert!(update(&mut s, Event::Term(CtEvent::Key(release))).is_empty());
    assert!(!s.dirty);
}

#[test]
fn resize_redraws_but_idle_tick_does_not() {
    let mut s = todopad_state();
    update(&mut s, Event::Tick);
    assert!(!s.dirty);
    update(&mut s, Event::Term(CtEvent::Resize(120, 40)));
    assert!(s.dirty);
}

// ── Sidebar, focus and tabs ──────────────────────────────────────────────────

#[test]
fn sidebar_navigation_is_clamped() {
    let mut s = todopad_state();
    send(&mut s, [ch('k')]);
    assert_eq!(s.selected, 0);
    send(&mut s, [ch('j'), key(KeyCode::Down)]);
    assert_eq!(s.selected_slot().unwrap().name(), "create_todo");
    send(&mut s, [ch('G')]);
    assert_eq!(s.selected, 3);
    send(&mut s, [ch('j')]);
    assert_eq!(s.selected, 3);
    send(&mut s, [ch('g')]);
    assert_eq!(s.selected, 0);
}

#[test]
fn shifted_letters_match_with_or_without_shift_flag() {
    let mut s = todopad_state();
    let shifted = Event::Term(CtEvent::Key(KeyEvent::new(
        KeyCode::Char('G'),
        KeyModifiers::SHIFT,
    )));
    update(&mut s, shifted);
    assert_eq!(s.selected, 3);
}

#[test]
fn focus_and_moving_in_the_request_view() {
    let mut s = todopad_state();
    send(&mut s, [ch('j'), ch('j')]); // create_todo
    assert_eq!(
        s.main_tab,
        MainTab::Request,
        "the request view is the default"
    );
    send(&mut s, [key(KeyCode::Enter)]);
    assert_eq!(s.focus, Focus::Main);
    // In the request view, j/k move the row cursor.
    send(&mut s, [ch('j'), ch('j')]);
    assert_eq!(s.req_cursor, 2);
    send(
        &mut s,
        [
            key(KeyCode::PageDown),
            key(KeyCode::PageDown),
            key(KeyCode::PageDown),
        ],
    );
    let rows = duta_tui::state::request_rows(s.selected_spec().unwrap()).len();
    assert_eq!(s.req_cursor, rows - 1, "clamped to the last row");
    send(&mut s, [ch('g')]);
    assert_eq!(s.req_cursor, 0);
    assert_eq!(s.main_scroll, 0);
    send(&mut s, [key(KeyCode::Esc)]);
    assert_eq!(s.focus, Focus::Sidebar);
    send(&mut s, [key(KeyCode::Tab)]);
    assert_eq!(s.focus, Focus::Main);
}

#[test]
fn ctrl_r_runs_and_r_only_switches_views() {
    let mut s = todopad_state();
    assert_eq!(s.main_tab, MainTab::Request);
    assert_eq!(hint(&s, "f"), Some("fetch"));
    assert_eq!(
        hint(&s, "^R"),
        None,
        "Ctrl+R still works but isn't advertised"
    );
    assert_eq!(hint(&s, "r"), Some("req/res"));

    // r never runs: before any run it shows the empty response view.
    assert!(update(&mut s, ch('r')).is_empty());
    assert_eq!(s.main_tab, MainTab::Response);
    assert_eq!(hint(&s, "r"), Some("req/res"));
    assert!(update(&mut s, ch('r')).is_empty());
    assert_eq!(s.main_tab, MainTab::Request);

    // Ctrl+R runs and shows the response.
    let run = sent(&update(&mut s, ctrl('r'))).0;
    assert_eq!(s.main_tab, MainTab::Response);
    // While it runs, r toggles back and forth without sending again.
    for _ in 0..3 {
        assert!(update(&mut s, ch('r')).is_empty());
    }
    assert_eq!(s.main_tab, MainTab::Request);
    assert!(s.runs.active.get("auth").is_some_and(|a| a.run == run));
    assert_eq!(s.runs.active.len(), 1);
}

#[test]
fn hints_are_split_between_panes_and_the_status_bar() {
    use duta_tui::keymap::{Pane, hints, pane_hints};
    let keys = |v: Vec<(String, &'static str)>| v.into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    let mut s = todopad_state();
    // The status bar has only keys that work everywhere.
    assert_eq!(keys(hints(&s)), ["Tab", "v", "s", "p", "n", "?", "q"]);
    // Each pane lists its own.
    assert_eq!(
        keys(pane_hints(&s, Pane::Requests)),
        ["f", "a", "e", "c", "d", "i", "r", "/"]
    );
    assert_eq!(
        keys(pane_hints(&s, Pane::Request)),
        ["f", "Enter", "a", "d", "t", "i", "r"]
    );
    // Response keys appear once there is a response; cancel while it runs.
    update(&mut s, ctrl('r'));
    assert_eq!(keys(pane_hints(&s, Pane::Response)), ["f", "i", "r", "x"]);
    let run = s.runs.active["auth"].run;
    update(&mut s, http_ok(run, "auth", json_response(200, "{}")));
    assert_eq!(
        keys(pane_hints(&s, Pane::Response)),
        ["f", "t", "y", "z", "H", "i", "r", "/"]
    );
    // Revert shows up with unsaved changes.
    modify(&mut s);
    assert!(keys(pane_hints(&s, Pane::Requests)).contains(&"u".to_string()));
    // While a popup has the keyboard, the status bar shows its keys.
    update(&mut s, ch('e'));
    assert_eq!(keys(hints(&s))[0], "Enter");
}

#[test]
fn selecting_a_request_shows_its_last_response_if_any() {
    let mut s = answered("{}"); // auth has a response
    send(&mut s, [ch('j')]); // get_todos never ran
    assert_eq!(s.main_tab, MainTab::Request);
    send(&mut s, [ch('k')]); // back to auth
    assert_eq!(s.main_tab, MainTab::Response, "no need to re-run it");
}

#[test]
fn changing_request_resets_scroll() {
    let mut s = todopad_state();
    send(
        &mut s,
        [key(KeyCode::Tab), ch('j'), key(KeyCode::Tab), ch('j')],
    );
    assert_eq!(s.main_scroll, 0);
    assert_eq!(s.selected, 1);
}

#[test]
fn help_opens_and_closes() {
    let mut s = todopad_state();
    send(&mut s, [ch('?')]);
    assert_eq!(s.modal, Some(Modal::Help { scroll: 0 }));
    send(&mut s, [ch('j'), ch('j'), ch('k')]);
    assert_eq!(s.modal, Some(Modal::Help { scroll: 1 }), "j/k scroll help");
    send(&mut s, [ch('x')]);
    assert!(s.modal.is_some(), "other keys keep help open");
    send(&mut s, [key(KeyCode::Esc)]);
    assert_eq!(s.modal, None);
}

// ── Project picker ───────────────────────────────────────────────────────────

#[test]
fn ctrl_p_opens_picker_on_current_project() {
    let mut s = todopad_state();
    update(&mut s, ctrl('p'));
    let p = picker(&s);
    assert_eq!(p.kind, PickerKind::Project);
    assert_eq!(p.items, ["shop", "todopad"]);
    assert_eq!(p.current.as_deref(), Some("todopad"));
    assert_eq!(p.selected, 1);
}

#[test]
fn picker_switches_project_and_keeps_env() {
    let mut s = todopad_state();
    let effects = send(&mut s, [ctrl('p'), key(KeyCode::Up), key(KeyCode::Enter)]);
    assert_eq!(effects, [Effect::LoadProject(PathBuf::from("shop"))]);
    assert_eq!(s.modal, None);
    assert_eq!(s.loading, Some(PathBuf::from("shop")));
    assert_eq!(s.pending.env.as_deref(), Some("dev"));
}

#[test]
fn picker_on_current_project_just_closes() {
    let mut s = todopad_state();
    assert!(send(&mut s, [ctrl('p'), key(KeyCode::Enter)]).is_empty());
    assert_eq!(s.modal, None);
}

#[test]
fn picker_filter_and_create_row() {
    let mut s = todopad_state();
    send(&mut s, [ctrl('p')]);
    send(&mut s, typed("TOD"));
    assert_eq!(picker(&s).rows(), [PickerRow::Item("todopad".into())]);
    send(
        &mut s,
        [
            key(KeyCode::Backspace),
            key(KeyCode::Backspace),
            key(KeyCode::Backspace),
        ],
    );
    send(&mut s, typed("blog"));
    assert_eq!(picker(&s).rows(), [PickerRow::Create("blog".into())]);

    // Enter on the create row opens the new-project form, pre-filled.
    send(&mut s, [key(KeyCode::Enter)]);
    assert_eq!(project_form(&s).name.text, "blog");
    let effects = send(&mut s, [key(KeyCode::Enter)]);
    assert_eq!(
        effects,
        [Effect::CreateProject {
            root: PathBuf::from("workspace"),
            name: "blog".into()
        }]
    );
    assert_eq!(s.modal, None);
}

#[test]
fn ctrl_n_in_picker_validates_names() {
    let mut s = todopad_state();
    send(&mut s, [ctrl('p'), ctrl('n')]);
    send(&mut s, typed("bad name"));
    assert!(send(&mut s, [key(KeyCode::Enter)]).is_empty());
    assert!(
        project_form(&s)
            .error
            .as_deref()
            .unwrap()
            .contains("letters, digits")
    );

    // Editing clears the error; a duplicate is refused.
    send(&mut s, (0..8).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("shop"));
    assert!(send(&mut s, [key(KeyCode::Enter)]).is_empty());
    assert!(
        project_form(&s)
            .error
            .as_deref()
            .unwrap()
            .contains("already exists")
    );

    send(&mut s, [key(KeyCode::Esc)]);
    assert_eq!(s.modal, None);
}

#[test]
fn paste_goes_into_the_filter() {
    let mut s = todopad_state();
    send(
        &mut s,
        [ctrl('p'), Event::Term(CtEvent::Paste("sh\nop".into()))],
    );
    assert_eq!(picker(&s).filter, "shop");
}

// ── Env picker ───────────────────────────────────────────────────────────────

#[test]
fn env_picker_switches_env() {
    let mut s = todopad_state();
    assert_eq!(s.env.as_deref(), Some("dev"));
    let effects = send(&mut s, [ctrl('e'), ch('p'), key(KeyCode::Enter)]);
    assert!(effects.is_empty());
    assert_eq!(s.env.as_deref(), Some("prod"));
    assert_eq!(s.status.level, Level::Ok);
}

#[test]
fn env_picker_creates_env() {
    let mut s = todopad_state();
    let effects = send(
        &mut s,
        [ctrl('e'), ctrl('n')]
            .into_iter()
            .chain(typed("staging"))
            .chain([key(KeyCode::Enter)]),
    );
    assert_eq!(
        effects,
        [Effect::CreateEnv {
            dir: todopad_dir(),
            name: "staging".into()
        }]
    );
}

#[test]
fn env_picker_needs_a_project() {
    let mut s = AppState::new(workspace(&["a", "b"]));
    update(&mut s, ctrl('e'));
    assert_eq!(s.modal, None);
    assert_eq!(s.status.level, Level::Warn);
}

// ── Load / create results ────────────────────────────────────────────────────

#[test]
fn project_loaded_selects_pending_env_and_request() {
    let mut s = AppState::new(workspace(&["todopad"]));
    let dir = todopad_dir();
    s.loading = Some(dir.clone());
    s.pending.env = Some("prod".into());
    s.pending.request = Some("delete_todo".into());
    update(
        &mut s,
        Event::ProjectLoaded {
            dir,
            result: store::load_project(&todopad_dir()).map(Box::new),
        },
    );
    assert_eq!(s.env.as_deref(), Some("prod"));
    assert_eq!(s.selected_slot().unwrap().name(), "delete_todo");
    assert_eq!(s.status.level, Level::Ok);
    assert_eq!(s.loading, None);
}

#[test]
fn unknown_pending_env_falls_back_to_default() {
    let mut s = AppState::new(workspace(&["todopad"]));
    s.loading = Some(todopad_dir());
    s.pending.env = Some("qa".into());
    update(
        &mut s,
        Event::ProjectLoaded {
            dir: todopad_dir(),
            result: store::load_project(&todopad_dir()).map(Box::new),
        },
    );
    assert_eq!(s.env.as_deref(), Some("dev"));
}

#[test]
fn stale_project_load_is_ignored() {
    let mut s = AppState::new(workspace(&["todopad"]));
    s.loading = Some(PathBuf::from("other"));
    update(
        &mut s,
        Event::ProjectLoaded {
            dir: todopad_dir(),
            result: store::load_project(&todopad_dir()).map(Box::new),
        },
    );
    assert!(s.project.is_none());
}

#[test]
fn failed_load_shows_error() {
    let mut s = todopad_state();
    s.loading = Some(PathBuf::from("x"));
    let err = StoreError::Parse {
        path: "x/duta.yaml".into(),
        message: "bad".into(),
    };
    update(
        &mut s,
        Event::ProjectLoaded {
            dir: PathBuf::from("x"),
            result: Err(err),
        },
    );
    assert_eq!(s.status.level, Level::Error);
    assert_eq!(
        s.project.as_ref().unwrap().name,
        "todopad",
        "current project is kept"
    );
}

#[test]
fn project_created_is_added_and_opened() {
    let mut s = todopad_state();
    let r = duta_core::model::ProjectRef {
        name: "blog".into(),
        dir: PathBuf::from("blog"),
    };
    let effects = update(&mut s, Event::ProjectCreated(Ok(r)));
    assert_eq!(effects, [Effect::LoadProject(PathBuf::from("blog"))]);
    let names: Vec<_> = s
        .workspace
        .projects
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["blog", "shop", "todopad"]);
}

#[test]
fn env_created_reloads_and_selects_it() {
    let mut s = todopad_state();
    send(&mut s, [ch('j')]);
    let effects = update(
        &mut s,
        Event::EnvCreated {
            name: "staging".into(),
            result: Ok(PathBuf::from("x")),
        },
    );
    assert_eq!(effects, [Effect::LoadProject(todopad_dir())]);
    assert_eq!(s.pending.env.as_deref(), Some("staging"));
    assert_eq!(s.pending.request.as_deref(), Some("get_todos"));
}

// ── Empty and single-project workspaces ──────────────────────────────────────

#[test]
fn n_creates_a_project_only_in_an_empty_workspace() {
    let mut s = AppState::new(workspace(&[]));
    update(&mut s, ch('n'));
    assert!(matches!(&s.modal, Some(Modal::ProjectForm(_))));

    // With projects, n is the environment picker instead.
    let mut s = todopad_state();
    update(&mut s, ch('n'));
    assert!(matches!(&s.modal, Some(Modal::Picker(p)) if p.kind == PickerKind::Env));
}

#[test]
fn single_project_workspace_refuses_new_projects() {
    let dir = todopad_dir();
    let mut s = AppState::new(store::scan(&dir).unwrap());
    update(&mut s, ctrl('n'));
    assert_eq!(s.modal, None);
    assert_eq!(s.status.level, Level::Error);
}

// ── Sending ──────────────────────────────────────────────────────────────────

/// todopad order: auth, get_todos, create_todo, delete_todo.
const AUTH: usize = 0;
const GET_TODOS: usize = 1;

fn sent(effects: &[Effect]) -> (u64, &duta_core::vars::ResolvedRequest) {
    effects
        .iter()
        .find_map(|e| match e {
            Effect::SendHttp { run, req, .. } => Some((*run, req.as_ref())),
            _ => None,
        })
        .expect("a SendHttp effect")
}

#[test]
fn ctrl_r_sends_the_selected_request() {
    let mut s = todopad_state();
    s.selected = AUTH;
    let effects = update(&mut s, ctrl('r'));
    let (run, req) = sent(&effects);
    assert_eq!(effects.len(), 1);
    assert_eq!(req.url.as_str(), "https://httpbin.org/anything/login");
    assert!(s.runs.active.get("auth").is_some_and(|a| a.run == run));
    assert_eq!(s.main_tab, MainTab::Response, "switches to the response");
    assert!(
        s.status
            .text
            .starts_with("Sending POST https://httpbin.org")
    );
}

#[test]
fn missing_variables_block_the_send() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    assert!(update(&mut s, ctrl('r')).is_empty());
    assert_eq!(s.status.level, Level::Error);
    assert_eq!(
        s.status.text,
        "Can't send get_todos: missing token (v to set)"
    );
    assert!(s.runs.active.is_empty());
}

#[test]
fn invalid_request_cannot_be_sent() {
    let mut s = todopad_state();
    s.project.as_mut().unwrap().requests[0] = duta_core::model::RequestSlot::Invalid {
        name: "auth".into(),
        file: "requests/auth.yaml".into(),
        error: "bad".into(),
    };
    assert!(update(&mut s, ctrl('r')).is_empty());
    assert_eq!(s.status.level, Level::Error);
}

#[test]
fn send_is_ignored_inside_modals() {
    let mut s = todopad_state();
    update(&mut s, ch('?'));
    assert!(update(&mut s, ctrl('r')).is_empty());
}

#[test]
fn resend_cancels_the_previous_run_and_drops_its_result() {
    let mut s = todopad_state();
    let first = sent(&update(&mut s, ctrl('r'))).0;
    let effects = update(&mut s, ctrl('r'));
    assert_eq!(effects[0], Effect::Cancel(first));
    let second = sent(&effects).0;
    assert_ne!(first, second);

    // The superseded result arrives late: ignored.
    update(&mut s, http_ok(first, "auth", json_response(200, "{}")));
    assert!(s.runs.latest("auth").is_none());
    assert!(s.runs.active.contains_key("auth"));

    update(&mut s, http_ok(second, "auth", json_response(200, "{}")));
    assert_eq!(s.runs.latest("auth").unwrap().run, second);
    assert!(s.runs.active.is_empty());
}

#[test]
fn captures_chain_into_the_next_request() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    update(
        &mut s,
        http_ok(
            run,
            "auth",
            json_response(200, r#"{"json":{"access_token":"demo-42"}}"#),
        ),
    );
    assert_eq!(s.status.level, Level::Ok);
    assert_eq!(
        s.status.text,
        "auth: 200 OK · 42 ms · 35 B · captured token"
    );
    assert_eq!(
        s.runtime["dev"]["token"],
        serde_json::Value::from("demo-42")
    );

    // get_todos now resolves, with the captured token.
    s.selected = GET_TODOS;
    let effects = update(&mut s, ctrl('r'));
    let (_, req) = sent(&effects);
    assert!(
        req.headers
            .contains(&("Authorization".into(), "Bearer demo-42".into()))
    );
    assert_eq!(
        req.url.as_str(),
        "https://jsonplaceholder.typicode.com/todos?_limit=5"
    );
}

#[test]
fn captures_are_skipped_for_non_2xx() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    update(
        &mut s,
        http_ok(
            run,
            "auth",
            json_response(401, r#"{"json":{"access_token":"x"}}"#),
        ),
    );
    assert!(s.runtime_vars().is_none_or(|r| r.is_empty()));
    assert_eq!(s.status.level, Level::Warn);
    assert!(
        s.status.text.ends_with("captures skipped (401)"),
        "{}",
        s.status.text
    );
}

#[test]
fn capture_failures_are_reported() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    update(
        &mut s,
        http_ok(run, "auth", json_response(200, r#"{"other":1}"#)),
    );
    assert_eq!(s.status.level, Level::Warn);
    assert!(
        s.status
            .text
            .contains("capture failed: token: $.json.access_token matched nothing"),
        "{}",
        s.status.text
    );
    assert_eq!(s.runs.latest("auth").unwrap().capture_errors.len(), 1);
}

#[test]
fn http_errors_are_recorded() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    update(
        &mut s,
        Event::Http {
            run,
            request: "auth".into(),
            result: Err(duta_core::HttpError::Timeout(
                std::time::Duration::from_secs(30),
            )),
        },
    );
    assert_eq!(s.status.level, Level::Error);
    assert_eq!(s.status.text, "auth failed: request timed out after 30.0 s");
    assert!(s.runs.latest("auth").unwrap().outcome.is_err());
}

#[test]
fn x_cancels_the_running_request() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    assert_eq!(update(&mut s, ch('x')), [Effect::Cancel(run)]);
    assert!(s.runs.active.is_empty());
    // A result racing the cancel is dropped.
    update(&mut s, http_ok(run, "auth", json_response(200, "{}")));
    assert!(s.runs.latest("auth").is_none());
    // Nothing left to cancel.
    assert!(update(&mut s, ch('x')).is_empty());
}

#[test]
fn history_keeps_the_last_ten_runs() {
    let mut s = todopad_state();
    for _ in 0..12 {
        let run = sent(&update(&mut s, ctrl('r'))).0;
        update(&mut s, http_ok(run, "auth", json_response(200, "{}")));
    }
    let runs = &s.runs.history["auth"];
    assert_eq!(runs.len(), duta_tui::state::HISTORY_LEN);
    assert_eq!(runs.front().unwrap().run, 12, "newest first");
}

#[test]
fn ticks_redraw_only_while_running() {
    let mut s = todopad_state();
    update(&mut s, Event::Tick);
    assert!(!s.dirty);
    update(&mut s, ctrl('r'));
    s.dirty = false;
    update(&mut s, Event::Tick);
    assert!(s.dirty);
    assert_eq!(s.ticks, 1);
}

#[test]
fn elapsed_starts_at_zero_even_after_idle_time() {
    let mut s = todopad_state();
    s.now -= std::time::Duration::from_secs(5); // a stale clock from long ago
    update(&mut s, ctrl('r'));
    let active = &s.runs.active["auth"];
    assert!(s.elapsed(active) < std::time::Duration::from_secs(1));
    assert!(active.started.elapsed() < std::time::Duration::from_secs(1));
}

#[test]
fn shift_h_toggles_response_headers() {
    let mut s = todopad_state();
    update(&mut s, ch('H'));
    assert!(s.show_headers);
    update(&mut s, ch('H'));
    assert!(!s.show_headers);
}

#[test]
fn switching_projects_cancels_runs_and_clears_captures() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    s.runtime_vars_mut().insert("token".into(), "t".into());

    // Load a different project (a copy of todopad in another directory).
    let mut other = store::load_project(&todopad_dir()).unwrap();
    other.dir = PathBuf::from("shop");
    s.loading = Some(PathBuf::from("shop"));
    let effects = update(
        &mut s,
        Event::ProjectLoaded {
            dir: PathBuf::from("shop"),
            result: Ok(Box::new(other)),
        },
    );
    assert_eq!(effects, [Effect::Cancel(run)]);
    assert!(s.runs.active.is_empty());
    assert!(s.runtime.is_empty());
}

// ── Variables panel ──────────────────────────────────────────────────────────

fn vars(s: &AppState) -> &duta_tui::state::VarsModal {
    match &s.modal {
        Some(Modal::Variables(v)) => v,
        other => panic!("expected the Variables panel, got {other:?}"),
    }
}

#[test]
fn v_lists_variables_with_missing_ones_first() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    update(&mut s, ch('v'));
    let v = vars(&s);
    let names: Vec<_> = v.rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["token", "server", "todo_id", "username"]);
    assert!(v.rows[0].missing);
    assert_eq!(v.selected, 0, "the missing variable is selected");
    assert_eq!(v.rows[1].layer, Some(duta_core::vars::Layer::Env));
    assert_eq!(v.rows[2].layer, Some(duta_core::vars::Layer::Project));
}

/// The `SetVariable` effect in `effects`, as (env, name, value, secret).
fn set_var(effects: &[Effect]) -> (String, String, Option<String>, bool) {
    match effects {
        [
            Effect::SetVariable {
                dir,
                env,
                name,
                value,
                secret,
            },
        ] => {
            assert_eq!(dir, &todopad_dir());
            (env.clone(), name.clone(), value.clone(), *secret)
        }
        other => panic!("expected SetVariable, got {other:?}"),
    }
}

/// Moves the panel selection to `name`.
fn select_var(s: &mut AppState, name: &str) {
    let at = vars(s).rows.iter().position(|r| r.name == name).unwrap();
    while vars(s).selected > at {
        update(s, ch('k'));
    }
    while vars(s).selected < at {
        update(s, ch('j'));
    }
}

/// Simulates the save finishing and the project reloading with `edit` applied to
/// the dev env.
fn finish_save(s: &mut AppState, name: &str, edit: impl FnOnce(&mut duta_core::model::Project)) {
    let effects = update(
        s,
        Event::VariableSaved {
            name: name.into(),
            removed: false,
            result: Ok(todopad_dir().join("envs/dev.yaml")),
        },
    );
    assert_eq!(effects, [Effect::LoadProject(todopad_dir())]);
    let mut project = store::load_project(&todopad_dir()).unwrap();
    edit(&mut project);
    update(
        s,
        Event::ProjectLoaded {
            dir: todopad_dir(),
            result: Ok(Box::new(project)),
        },
    );
}

#[test]
fn setting_a_variable_saves_it_to_the_env_file() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    send(&mut s, [ch('v'), key(KeyCode::Enter)]);
    send(&mut s, typed("tok-q")); // `q` types instead of closing while editing
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        set_var(&effects),
        ("dev".into(), "token".into(), Some("tok-q".into()), false)
    );
    assert_eq!(s.status.text, "Saving token in envs/dev.yaml…");
    assert!(vars(&s).edit.is_none());

    finish_save(&mut s, "token", |p| {
        let dev = p.envs.get_mut("dev").unwrap();
        dev.variables.insert("token".into(), "tok-q".into());
    });
    assert_eq!(s.status.text, "Saved token to envs/dev.yaml");
    // The panel is still open, refreshed, with token selected and from the file.
    let v = vars(&s);
    let row = v.selected_row().unwrap();
    assert_eq!(
        (row.name.as_str(), row.display.as_str()),
        ("token", "tok-q")
    );
    assert_eq!(row.layer, Some(duta_core::vars::Layer::Env));
    assert_eq!(s.selected_name(), Some("get_todos"));

    update(&mut s, key(KeyCode::Esc));
    let effects = update(&mut s, ctrl('r'));
    assert!(
        sent(&effects)
            .1
            .headers
            .contains(&("Authorization".into(), "Bearer tok-q".into()))
    );
}

#[test]
fn a_saved_value_replaces_a_captured_one() {
    let mut s = todopad_state();
    s.runtime_vars_mut()
        .insert("token".into(), "captured".into());
    finish_save(&mut s, "token", |p| {
        let dev = p.envs.get_mut("dev").unwrap();
        dev.variables.insert("token".into(), "typed".into());
    });
    assert!(!s.runtime["dev"].contains_key("token"));
}

#[test]
fn editing_prefills_the_current_value() {
    let mut s = todopad_state();
    update(&mut s, ch('v'));
    select_var(&mut s, "server");
    update(&mut s, key(KeyCode::Enter));
    let edit = vars(&s).edit.clone().unwrap();
    assert_eq!(edit.value, "jsonplaceholder.typicode.com");

    send(
        &mut s,
        (0..edit.value.len()).map(|_| key(KeyCode::Backspace)),
    );
    send(&mut s, typed("localhost:3000"));
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(set_var(&effects).2.as_deref(), Some("localhost:3000"));
}

#[test]
fn adding_a_variable_validates_the_name() {
    let mut s = todopad_state();
    send(&mut s, [ch('v'), ch('a')]);
    send(&mut s, typed("bad name"));
    assert!(update(&mut s, key(KeyCode::Enter)).is_empty());
    assert!(vars(&s).edit.as_ref().unwrap().error.is_some());

    send(&mut s, (0..8).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("page"));
    assert!(
        update(&mut s, key(KeyCode::Enter)).is_empty(),
        "moves to the value"
    );
    assert_eq!(
        vars(&s).edit.as_ref().unwrap().field,
        duta_tui::state::VarField::Value
    );
    send(&mut s, typed("2"));
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        set_var(&effects),
        ("dev".into(), "page".into(), Some("2".into()), false)
    );
}

#[test]
fn esc_cancels_an_edit_without_saving() {
    let mut s = todopad_state();
    send(&mut s, [ch('v'), ch('a')]);
    send(&mut s, typed("x"));
    assert!(update(&mut s, key(KeyCode::Esc)).is_empty());
    assert!(
        vars(&s).edit.is_none(),
        "Esc leaves the edit, the panel stays"
    );
}

#[test]
fn d_removes_from_the_file_or_drops_a_captured_value() {
    let mut s = todopad_state();
    s.runtime_vars_mut().insert("token".into(), "t".into());
    update(&mut s, ch('v'));

    // A captured value is dropped in memory.
    select_var(&mut s, "token");
    assert!(update(&mut s, ch('d')).is_empty());
    assert!(!s.runtime["dev"].contains_key("token"));

    // An env value is removed from the file.
    select_var(&mut s, "username");
    let effects = update(&mut s, ch('d'));
    assert_eq!(
        set_var(&effects),
        ("dev".into(), "username".into(), None, false)
    );

    // A project default is left alone.
    select_var(&mut s, "todo_id");
    assert!(update(&mut s, ch('d')).is_empty());
    assert_eq!(s.status.level, Level::Warn);
    assert!(s.status.text.contains("duta.yaml"));
}

#[test]
fn secrets_are_saved_to_the_secret_file_and_stay_masked() {
    let mut s = todopad_state();
    s.env = Some("prod".into());
    update(&mut s, ch('v'));
    let v = vars(&s);
    let pw = v.rows.iter().find(|r| r.name == "password").unwrap();
    assert!(pw.secret && pw.missing);
    select_var(&mut s, "password");
    update(&mut s, key(KeyCode::Enter));
    assert_eq!(vars(&s).edit.as_ref().unwrap().value, "", "starts empty");
    send(&mut s, typed("hunter2"));
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        set_var(&effects),
        (
            "prod".into(),
            "password".into(),
            Some("hunter2".into()),
            true
        )
    );
    assert_eq!(s.status.text, "Saving password in envs/prod.secret.yaml…");
}

#[test]
fn save_errors_are_shown() {
    let mut s = todopad_state();
    update(
        &mut s,
        Event::VariableSaved {
            name: "token".into(),
            removed: false,
            result: Err(StoreError::Io {
                path: "envs/dev.yaml".into(),
                message: "permission denied".into(),
            }),
        },
    );
    assert_eq!(s.status.level, Level::Error);
    assert!(s.status.text.starts_with("Could not save token"));
}

#[test]
fn a_project_without_envs_cannot_save_variables() {
    let mut s = todopad_state();
    s.env = None;
    send(&mut s, [ch('v'), ch('a')]);
    send(&mut s, typed("x"));
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("1"));
    assert!(update(&mut s, key(KeyCode::Enter)).is_empty());
    let err = vars(&s).edit.as_ref().unwrap().error.clone().unwrap();
    assert!(err.contains("create one with n"), "{err}");
}

#[test]
fn variables_need_a_project() {
    let mut s = AppState::new(workspace(&["todopad"]));
    update(&mut s, ch('v'));
    assert!(s.modal.is_none());
    assert_eq!(s.status.level, Level::Warn);
}

#[test]
fn paste_goes_into_the_variable_value() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    send(&mut s, [ch('v'), key(KeyCode::Enter)]);
    update(&mut s, Event::Term(CtEvent::Paste("eyJhbGci\n".into())));
    assert_eq!(vars(&s).edit.as_ref().unwrap().value, "eyJhbGci");
}

// ── Adding and editing requests ──────────────────────────────────────────────

fn form(s: &AppState) -> &duta_tui::state::RequestForm {
    match &s.modal {
        Some(Modal::RequestForm(f)) => f,
        other => panic!("expected the request form, got {other:?}"),
    }
}

#[test]
fn a_opens_the_form_and_creates_the_request_with_its_method() {
    use duta_core::model::Method;
    let mut s = todopad_state();
    update(&mut s, ch('a'));
    let f = form(&s);
    assert_eq!(f.original, None);
    assert_eq!(f.field, duta_tui::state::FormField::Name);
    // dev defines `server`, so the URL starts from it.
    assert_eq!(f.url.text, "https://{{server}}/");

    // Existing names are refused.
    send(&mut s, typed("auth"));
    assert!(update(&mut s, key(KeyCode::Enter)).is_empty());
    assert_eq!(form(&s).error.as_deref(), Some("\"auth\" already exists"));
    send(&mut s, (0..4).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("add_user"));

    // Method: → steps through the list; letters jump (p: POST, then PUT).
    send(&mut s, [key(KeyCode::Tab), key(KeyCode::Right)]);
    assert_eq!(form(&s).method, Method::Post);
    send(&mut s, [ch('p')]);
    assert_eq!(form(&s).method, Method::Put);
    send(&mut s, [ch('p'), ch('p')]);
    assert_eq!(form(&s).method, Method::Post, "p cycles POST, PUT, PATCH");
    send(&mut s, [key(KeyCode::Left)]);
    assert_eq!(form(&s).method, Method::Get);
    send(&mut s, [ch('P')]);

    // URL: ↓ moves to it; typing appends.
    send(&mut s, [key(KeyCode::Down)]);
    send(&mut s, typed("users"));
    let effects = update(&mut s, key(KeyCode::Enter));
    let [Effect::CreateRequest { dir, name, spec }] = effects.as_slice() else {
        panic!("expected CreateRequest, got {effects:?}");
    };
    assert_eq!((dir, name.as_str()), (&todopad_dir(), "add_user"));
    assert_eq!(spec.method, Method::Post);
    assert_eq!(spec.url, "https://{{server}}/users");
    assert!(s.modal.is_none());
}

#[test]
fn the_form_validates_name_and_url() {
    let mut s = todopad_state();
    send(&mut s, [ch('a')]);
    send(&mut s, typed("bad name"));
    update(&mut s, key(KeyCode::Enter));
    assert!(form(&s).error.as_ref().unwrap().contains("invalid name"));
    send(&mut s, (0..8).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("ok"));
    send(&mut s, [key(KeyCode::BackTab), ctrl('u')]); // Shift+Tab wraps to the URL
    send(&mut s, typed("https://{{oops"));
    update(&mut s, key(KeyCode::Enter));
    assert!(
        form(&s)
            .error
            .as_ref()
            .unwrap()
            .starts_with("URL: unclosed")
    );
    update(&mut s, key(KeyCode::Esc));
    assert!(s.modal.is_none());
}

#[test]
fn a_created_request_is_selected_in_the_request_view() {
    let mut s = answered("{}");
    let effects = update(
        &mut s,
        Event::RequestCreated {
            name: "get_user".into(),
            result: Ok(todopad_dir().join("requests/get_user.yaml")),
        },
    );
    assert_eq!(effects, [Effect::LoadProject(todopad_dir())]);

    let mut project = store::load_project(&todopad_dir()).unwrap();
    let mut spec = project.requests[1].spec().unwrap().clone();
    spec.url = "https://{{server}}/users".into();
    project.requests.push(duta_core::model::RequestSlot::Ok {
        name: "get_user".into(),
        file: todopad_dir().join("requests/get_user.yaml"),
        spec: Box::new(spec),
    });
    update(
        &mut s,
        Event::ProjectLoaded {
            dir: todopad_dir(),
            result: Ok(Box::new(project)),
        },
    );
    assert_eq!(s.selected_name(), Some("get_user"));
    assert_eq!(s.main_tab, MainTab::Request);
    assert_eq!(s.status.text, "Created get_user · f runs it");
}

#[test]
fn e_edits_method_and_url_into_the_draft() {
    use duta_core::model::Method;
    let mut s = todopad_state();
    update(&mut s, ch('e'));
    let f = form(&s);
    assert_eq!(f.original.as_deref(), Some("auth"));
    assert_eq!(
        f.field,
        duta_tui::state::FormField::Method,
        "starts on the method"
    );
    assert_eq!(f.method, Method::Post);
    send(&mut s, [ch('g'), key(KeyCode::Tab)]);
    send(&mut s, typed("/v2"));
    assert!(
        update(&mut s, key(KeyCode::Enter)).is_empty(),
        "no rename, no effect"
    );
    assert!(s.modal.is_none());
    let spec = s.spec_of("auth").unwrap();
    assert_eq!(spec.method, Method::Get);
    assert_eq!(spec.url, "https://httpbin.org/anything/login/v2");
    assert!(s.is_modified("auth"));
}

#[test]
fn e_renames_and_everything_follows_the_new_name() {
    let mut s = answered("{}");
    s.drafts
        .insert("auth".into(), s.spec_of("auth").unwrap().clone());
    update(&mut s, ch('e'));
    send(&mut s, [key(KeyCode::Up)]); // to the name
    send(&mut s, [key(KeyCode::End), ctrl('u')]);
    send(&mut s, typed("login"));
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        effects,
        [Effect::RenameRequest {
            dir: todopad_dir(),
            old: "auth".into(),
            new: "login".into(),
        }]
    );
    let effects = update(
        &mut s,
        Event::RequestRenamed {
            old: "auth".into(),
            new: "login".into(),
            result: Ok(todopad_dir().join("requests/login.yaml")),
        },
    );
    assert_eq!(effects, [Effect::LoadProject(todopad_dir())]);
    assert!(s.runs.latest("login").is_some(), "history moved");
    assert!(s.drafts.contains_key("login") && !s.drafts.contains_key("auth"));
    assert_eq!(s.pending.request.as_deref(), Some("login"));
    assert_eq!(
        s.pending.status,
        Some((Level::Ok, "Renamed auth to login".into()))
    );
}

#[test]
fn a_failed_rename_is_reported() {
    let mut s = todopad_state();
    update(
        &mut s,
        Event::RequestRenamed {
            old: "auth".into(),
            new: "x".into(),
            result: Err(StoreError::AlreadyExists("requests/x.yaml".into())),
        },
    );
    assert_eq!(s.status.level, Level::Error);
}

#[test]
fn ctrl_s_saves_the_draft_and_saved_clears_it() {
    let mut s = todopad_state();
    modify(&mut s);
    let effects = update(&mut s, ctrl('s'));
    let [Effect::SaveRequest { name, file, spec }] = effects.as_slice() else {
        panic!("expected SaveRequest, got {effects:?}");
    };
    assert_eq!(name, "auth");
    assert_eq!(file, &todopad_dir().join("requests/auth.yaml"));
    assert!(spec.url.ends_with("login2"));

    update(
        &mut s,
        Event::Saved {
            name: name.clone(),
            spec: spec.clone(),
            result: Ok(()),
        },
    );
    assert!(!s.is_modified("auth"));
    assert!(s.drafts.is_empty());
    assert_eq!(s.status.text, "Saved auth to requests/auth.yaml");
    assert!(
        s.selected_slot()
            .unwrap()
            .spec()
            .unwrap()
            .url
            .ends_with("login2")
    );

    // Nothing left to save.
    assert!(update(&mut s, ctrl('s')).is_empty());
    assert_eq!(s.status.text, "auth: no changes to save");
}

#[test]
fn failed_save_keeps_the_draft() {
    let mut s = todopad_state();
    modify(&mut s);
    let spec = Box::new(s.spec_of("auth").unwrap().clone());
    update(
        &mut s,
        Event::Saved {
            name: "auth".into(),
            spec,
            result: Err(StoreError::Io {
                path: "requests/auth.yaml".into(),
                message: "read-only".into(),
            }),
        },
    );
    assert_eq!(s.status.level, Level::Error);
    assert!(s.is_modified("auth"));
}

#[test]
fn u_reverts_unsaved_changes() {
    let mut s = todopad_state();
    modify(&mut s);
    update(&mut s, ch('u'));
    assert!(!s.is_modified("auth"));
    assert_eq!(s.status.text, "Reverted auth to the saved file");
}

#[test]
fn quitting_with_unsaved_changes_asks_first() {
    let mut s = todopad_state();
    modify(&mut s);
    assert!(update(&mut s, ch('q')).is_empty());
    assert!(
        matches!(&s.modal, Some(Modal::ConfirmQuit { names }) if names == &["auth".to_string()])
    );
    // Esc goes back; nothing is lost.
    update(&mut s, key(KeyCode::Esc));
    assert!(s.modal.is_none());
    assert!(s.is_modified("auth"));
    // d discards and quits.
    update(&mut s, ch('q'));
    assert_eq!(update(&mut s, ch('d')), [Effect::Quit]);
}

#[test]
fn save_all_and_quit_waits_for_every_save() {
    let mut s = todopad_state();
    modify(&mut s);
    s.selected = GET_TODOS;
    modify(&mut s);
    update(&mut s, ch('q'));
    let effects = update(&mut s, ch('s'));
    let saved: Vec<_> = effects
        .iter()
        .map(|e| match e {
            Effect::SaveRequest { name, .. } => name.clone(),
            other => panic!("expected only saves, got {other:?}"),
        })
        .collect();
    assert_eq!(saved, ["auth", "get_todos"]);
    let spec = |s: &AppState, n: &str| Box::new(s.spec_of(n).unwrap().clone());

    let first = Event::Saved {
        name: "auth".into(),
        spec: spec(&s, "auth"),
        result: Ok(()),
    };
    assert!(
        update(&mut s, first).is_empty(),
        "still waiting for get_todos"
    );
    let second = Event::Saved {
        name: "get_todos".into(),
        spec: spec(&s, "get_todos"),
        result: Ok(()),
    };
    assert_eq!(update(&mut s, second), [Effect::Quit]);
}

#[test]
fn a_failed_save_cancels_the_quit() {
    let mut s = todopad_state();
    modify(&mut s);
    update(&mut s, ch('q'));
    update(&mut s, ch('s'));
    let spec = Box::new(s.spec_of("auth").unwrap().clone());
    let failed = Event::Saved {
        name: "auth".into(),
        spec,
        result: Err(StoreError::Io {
            path: "requests/auth.yaml".into(),
            message: "read-only".into(),
        }),
    };
    assert!(update(&mut s, failed).is_empty());
    assert!(s.status.text.ends_with("· not quitting"));
    assert!(s.quitting.is_none());
}

#[test]
fn ctrl_c_at_the_prompt_quits_without_saving() {
    let mut s = todopad_state();
    modify(&mut s);
    update(&mut s, ctrl('c'));
    assert!(matches!(s.modal, Some(Modal::ConfirmQuit { .. })));
    assert_eq!(update(&mut s, ctrl('c')), [Effect::Quit]);
}

#[test]
fn quitting_without_changes_is_immediate() {
    let mut s = todopad_state();
    assert_eq!(update(&mut s, ch('q')), [Effect::Quit]);
}

#[test]
fn switching_projects_with_unsaved_changes_is_refused() {
    let mut s = todopad_state();
    modify(&mut s);
    send(&mut s, [ctrl('p')]);
    send(&mut s, typed("shop"));
    assert!(update(&mut s, key(KeyCode::Enter)).is_empty());
    assert!(
        s.status
            .text
            .contains("save (s) or revert (u) before switching")
    );
}

#[test]
fn shift_e_opens_the_file_in_the_editor_and_reloads_after() {
    let mut s = todopad_state();
    assert_eq!(
        update(&mut s, ch('E')),
        [Effect::OpenInEditor(
            todopad_dir().join("requests/auth.yaml")
        )]
    );
    let effects = update(
        &mut s,
        Event::EditorClosed {
            path: todopad_dir().join("requests/auth.yaml"),
            result: Ok(()),
        },
    );
    assert_eq!(effects, [Effect::LoadProject(todopad_dir())]);
    assert_eq!(s.pending.request.as_deref(), Some("auth"));
}

#[test]
fn the_editor_is_refused_with_unsaved_changes_and_e_on_a_broken_file_opens_it() {
    let mut s = todopad_state();
    modify(&mut s);
    assert!(update(&mut s, ch('E')).is_empty());
    assert_eq!(s.status.level, Level::Warn);

    let mut s = todopad_state();
    s.project.as_mut().unwrap().requests[0] = duta_core::model::RequestSlot::Invalid {
        name: "auth".into(),
        file: "requests/auth.yaml".into(),
        error: "bad".into(),
    };
    // There is nothing to fill the form with: `e` goes to the editor.
    assert_eq!(
        update(&mut s, ch('e')),
        [Effect::OpenInEditor("requests/auth.yaml".into())]
    );
}

// ── Copy and full-screen response ────────────────────────────────────────────

fn answered(body: &str) -> AppState {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    update(&mut s, http_ok(run, "auth", json_response(200, body)));
    s.focus = Focus::Sidebar; // Ctrl+R focused the response; start from the list
    s
}

#[test]
fn y_copies_the_pretty_printed_body() {
    let mut s = answered(r#"{"id":1,"tags":["a"]}"#);
    assert_eq!(
        update(&mut s, ch('y')),
        [Effect::Copy(
            "{\n  \"id\": 1,\n  \"tags\": [\n    \"a\"\n  ]\n}".into()
        )]
    );
    update(
        &mut s,
        Event::Copied {
            bytes: 2048,
            result: Ok("pbcopy"),
        },
    );
    assert_eq!(s.status.text, "Copied 2.0 KB to the clipboard (pbcopy)");
}

#[test]
fn y_and_z_need_a_response() {
    let mut s = todopad_state();
    assert!(update(&mut s, ch('y')).is_empty());
    assert!(s.status.text.contains("no response yet"));
    update(&mut s, ch('z'));
    assert!(!s.zoom);
}

#[test]
fn z_shows_the_body_full_screen_and_scrolls() {
    let body = format!(
        "[{}]",
        (0..50).map(|i| i.to_string()).collect::<Vec<_>>().join(",")
    );
    let mut s = answered(&body);
    s.focus = Focus::Sidebar;
    update(&mut s, ch('z'));
    assert!(s.zoom);
    send(&mut s, [ch('j'), ch('j'), ch(' ')]);
    assert_eq!(s.main_scroll, 12, "j, j and a page");
    assert_eq!(s.selected, 0, "keys scroll the body, not the request list");
    // `q` leaves full-screen instead of quitting.
    assert!(update(&mut s, ch('q')).is_empty());
    assert!(!s.zoom);
}

#[test]
fn copy_failures_are_shown() {
    let mut s = todopad_state();
    update(
        &mut s,
        Event::Copied {
            bytes: 1,
            result: Err("no clipboard".into()),
        },
    );
    assert_eq!(s.status.level, Level::Error);
}

// ── Search and table view ────────────────────────────────────────────────────

const TODOS: &str = r#"[{"id":1,"title":"buy Milk","done":false},{"id":2,"title":"walk","done":true},{"id":3,"title":"milk again","done":false}]"#;

fn searching(s: &AppState) -> &duta_tui::state::Search {
    s.search.as_ref().expect("a search")
}

#[test]
fn slash_searches_the_response_and_n_moves_between_matches() {
    let mut s = answered(TODOS);
    s.focus = Focus::Main;
    update(&mut s, ch('/'));
    assert!(searching(&s).editing);
    // `n`, `q` and `j` type into the prompt.
    send(&mut s, typed("milk"));
    let found = searching(&s).clone();
    assert_eq!(
        (found.position, found.total),
        (1, 2),
        "smart case: milk matches Milk"
    );
    let (line, _) = found.current.unwrap();
    assert!(crate_line(&s, line).contains("buy Milk"));

    update(&mut s, key(KeyCode::Enter));
    assert!(!searching(&s).editing);
    assert_eq!(
        s.status.text,
        "Match 1 of 2 for \"milk\" · n next, N previous"
    );

    update(&mut s, ch('n'));
    assert_eq!(searching(&s).position, 2);
    assert!(crate_line(&s, searching(&s).current.unwrap().0).contains("milk again"));
    update(&mut s, ch('n'));
    assert_eq!(searching(&s).position, 1, "wraps around");
    update(&mut s, ch('N'));
    assert_eq!(searching(&s).position, 2, "wraps backwards");
}

fn crate_line(s: &AppState, line: usize) -> String {
    duta_tui::view::line_texts(s)[line].clone()
}

#[test]
fn upper_case_makes_the_search_case_sensitive() {
    let mut s = answered(TODOS);
    s.focus = Focus::Main;
    send(&mut s, [ch('/')]);
    send(&mut s, typed("Milk"));
    assert_eq!(searching(&s).total, 1);
    update(&mut s, key(KeyCode::Backspace));
    assert_eq!(searching(&s).query, "Mil");
}

#[test]
fn esc_cancels_the_prompt_then_clears_then_leaves_the_pane() {
    let mut s = answered(TODOS);
    s.focus = Focus::Main;
    send(&mut s, [ch('/'), ch('x'), key(KeyCode::Esc)]);
    assert!(s.search.is_none(), "Esc in the prompt cancels");

    send(&mut s, [ch('/'), ch('w'), key(KeyCode::Enter)]);
    update(&mut s, key(KeyCode::Esc));
    assert!(s.search.is_none(), "Esc clears the search");
    assert_eq!(s.focus, Focus::Main);
    update(&mut s, key(KeyCode::Esc));
    assert_eq!(s.focus, Focus::Sidebar);
}

#[test]
fn no_matches_and_search_needs_the_response_pane() {
    let mut s = answered(TODOS);
    s.focus = Focus::Main;
    send(&mut s, [ch('/')]);
    send(&mut s, typed("zzz"));
    update(&mut s, key(KeyCode::Enter));
    assert_eq!(s.status.text, "No matches for \"zzz\"");

    // In the request list, `/` filters the list instead of searching the response.
    let mut s = answered(TODOS);
    update(&mut s, ch('/'));
    assert!(s.search.is_none());
    assert!(s.list_filter.is_some());
}

#[test]
fn search_works_full_screen_and_scrolls_to_the_match() {
    let body = format!(
        "[{}]",
        (0..80)
            .map(|i| format!("\"item{i}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut s = answered(&body);
    update(&mut s, ch('z'));
    send(&mut s, [ch('/')]);
    send(&mut s, typed("item60"));
    let (line, _) = searching(&s).current.unwrap();
    assert_eq!(line, 61, "the line in the full-screen body ('[' is line 0)");
    assert_eq!(s.main_scroll, 58, "scrolled with three lines of context");
}

#[test]
fn a_match_already_on_screen_does_not_scroll() {
    let mut s = answered(TODOS);
    s.size = (100, 40);
    s.focus = Focus::Main;
    send(&mut s, [ch('/')]);
    send(&mut s, typed("walk"));
    assert!(searching(&s).current.is_some());
    assert_eq!(s.main_scroll, 0);
}

#[test]
fn changing_request_clears_the_search() {
    let mut s = answered(TODOS);
    s.focus = Focus::Main;
    send(&mut s, [ch('/'), ch('w'), key(KeyCode::Enter)]);
    s.focus = Focus::Sidebar;
    update(&mut s, ch('j'));
    assert!(s.search.is_none());
}

#[test]
fn t_toggles_the_table_view_and_y_copies_tsv() {
    let mut s = answered(TODOS);
    s.focus = Focus::Main;
    update(&mut s, ch('t'));
    assert!(s.table_view);
    assert_eq!(
        update(&mut s, ch('y')),
        [Effect::Copy(
            "#\tid\ttitle\tdone\n0\t1\tbuy Milk\tfalse\n1\t2\twalk\ttrue\n2\t3\tmilk again\tfalse"
                .into()
        )]
    );
    send(
        &mut s,
        [key(KeyCode::Right), key(KeyCode::Right), key(KeyCode::Left)],
    );
    assert_eq!(s.table_x, 8);
    update(&mut s, ch('t'));
    assert!(!s.table_view);
    assert_eq!(s.table_x, 0);
}

#[test]
fn t_needs_a_json_array_or_object() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    let mut resp = json_response(200, "plain text");
    resp.headers[0].1 = "text/plain".into();
    update(&mut s, http_ok(run, "auth", resp));
    s.focus = Focus::Main;
    update(&mut s, ch('t'));
    assert!(!s.table_view);
    assert!(s.status.text.contains("needs a JSON array or object"));
}

// ── Request tab ──────────────────────────────────────────────────────────────

/// create_todo on the Request tab, focused. Its rows:
/// 0 + add query · 1 Authorization · 2 Content-Type · 3 + add header · 4 Body · json
/// 5 body text · 6 todo_id ← $.id · 7 + add capture · 8 description · 9 timeout
fn request_tab() -> AppState {
    let mut s = todopad_state();
    s.selected = 2;
    s.main_tab = MainTab::Request;
    s.focus = Focus::Main;
    s
}

fn go(s: &mut AppState, row: usize) {
    send(s, [ch('g')]);
    send(s, (0..row).map(|_| ch('j')));
    assert_eq!(s.req_cursor, row);
}

fn spec(s: &AppState) -> duta_core::model::RequestSpec {
    s.selected_spec().unwrap().clone()
}

fn clear_field(s: &mut AppState) {
    send(s, [key(KeyCode::End), ctrl('u')]);
}

#[test]
fn edit_a_header_value_in_place() {
    let mut s = request_tab();
    go(&mut s, 1);
    update(&mut s, key(KeyCode::Enter));
    let edit = s.row_edit.clone().unwrap();
    assert_eq!(
        (edit.key.text.as_str(), edit.value.text.as_str()),
        ("Authorization", "Bearer {{token}}")
    );
    clear_field(&mut s);
    send(&mut s, typed("Basic abc"));
    update(&mut s, key(KeyCode::Enter));
    assert!(s.row_edit.is_none());
    assert_eq!(spec(&s).headers["Authorization"].as_str(), "Basic abc");
    assert!(s.is_modified("create_todo"));
}

#[test]
fn renaming_keeps_the_position() {
    let mut s = request_tab();
    go(&mut s, 1);
    send(&mut s, [key(KeyCode::Enter), key(KeyCode::Tab)]);
    clear_field(&mut s);
    send(&mut s, typed("X-Auth"));
    update(&mut s, key(KeyCode::Enter));
    let keys: Vec<_> = spec(&s).headers.keys().cloned().collect();
    assert_eq!(keys, ["X-Auth", "Content-Type"]);
}

#[test]
fn a_adds_to_the_current_section() {
    let mut s = request_tab();
    go(&mut s, 0); // + add query parameter
    update(&mut s, ch('a'));
    send(&mut s, typed("page"));
    update(&mut s, key(KeyCode::Enter)); // to the value
    send(&mut s, typed("{{page}}"));
    update(&mut s, key(KeyCode::Enter));
    assert_eq!(spec(&s).query["page"].as_str(), "{{page}}");
    assert_eq!(
        duta_tui::state::request_rows(&spec(&s))[s.req_cursor],
        duta_tui::state::ReqRow::Item(duta_tui::state::Section::Query, 0),
        "the cursor follows the new row"
    );

    // From a header row, `a` adds a header; duplicates are refused.
    go(&mut s, 2);
    update(&mut s, ch('a'));
    send(&mut s, typed("Content-Type"));
    send(&mut s, [key(KeyCode::Tab)]);
    send(&mut s, typed("text/plain"));
    update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        s.row_edit.as_ref().unwrap().error.as_deref(),
        Some("\"Content-Type\" already exists")
    );
}

#[test]
fn rows_are_validated() {
    let mut s = request_tab();
    go(&mut s, 3); // + add header
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("bad name"));
    send(&mut s, [key(KeyCode::Tab), ch('x'), key(KeyCode::Enter)]);
    assert!(
        s.row_edit
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("not a valid header name")
    );
    update(&mut s, key(KeyCode::Esc));
    assert!(s.row_edit.is_none(), "Esc cancels");
    assert!(!s.is_modified("create_todo"));

    // Captures need a valid expression.
    go(&mut s, 6);
    send(&mut s, [key(KeyCode::Enter)]);
    clear_field(&mut s);
    send(&mut s, typed("id"));
    update(&mut s, key(KeyCode::Enter));
    assert!(
        s.row_edit
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("invalid capture")
    );
}

#[test]
fn settings_description_and_timeout() {
    let mut s = request_tab();
    go(&mut s, 9);
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("soon"));
    update(&mut s, key(KeyCode::Enter));
    assert!(s.row_edit.as_ref().unwrap().error.is_some());
    clear_field(&mut s);
    send(&mut s, typed("5000"));
    update(&mut s, key(KeyCode::Enter));
    assert_eq!(spec(&s).timeout_ms, Some(5000));

    go(&mut s, 8);
    send(&mut s, [key(KeyCode::Enter)]);
    clear_field(&mut s);
    update(&mut s, key(KeyCode::Enter));
    assert_eq!(spec(&s).description, None, "empty clears it");
    update(&mut s, ch('d'));
    go(&mut s, 9);
    update(&mut s, ch('d'));
    assert_eq!(spec(&s).timeout_ms, None);
}

#[test]
fn d_deletes_rows_and_the_body() {
    let mut s = request_tab();
    go(&mut s, 1);
    update(&mut s, ch('d'));
    assert_eq!(
        spec(&s).headers.keys().collect::<Vec<_>>(),
        ["Content-Type"]
    );
    go(&mut s, 3); // Body · json now
    update(&mut s, ch('d'));
    assert_eq!(spec(&s).body, None);
}

#[test]
fn t_cycles_the_body_type() {
    use duta_core::model::Body;
    let mut s = request_tab();
    update(&mut s, ch('t'));
    assert!(matches!(&spec(&s).body, Some(Body::Text(t)) if t.contains("\"title\": \"Buy milk\"")));
    update(&mut s, ch('t'));
    assert!(matches!(&spec(&s).body, Some(Body::Form(f)) if f.is_empty()));
    assert!(s.status.text.contains("previous body was dropped"));

    // With a form body, `a` on the body adds a form field.
    update(&mut s, ch('a'));
    send(&mut s, typed("user"));
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("ann"));
    update(&mut s, key(KeyCode::Enter));
    assert!(matches!(&spec(&s).body, Some(Body::Form(f)) if f["user"].as_str() == "ann"));

    update(&mut s, ch('t'));
    assert_eq!(spec(&s).body, None);
    update(&mut s, ch('t'));
    assert_eq!(spec(&s).body, Some(Body::Json(serde_json::json!({}))));
}

#[test]
fn body_editor_applies_valid_json() {
    let mut s = request_tab();
    go(&mut s, 5);
    update(&mut s, key(KeyCode::Enter));
    assert!(s.body_edit.is_some());
    // Replace everything: select all is not bound, so clear line by line.
    let lines = s.body_edit.as_ref().unwrap().area.lines().len();
    for _ in 0..lines {
        send(&mut s, [ctrl('k'), key(KeyCode::Delete)]);
    }
    update(
        &mut s,
        Event::Term(CtEvent::Paste(
            "{\"title\": \"{{title}}\",\n \"n\": \"{{n:json}}\"}".into(),
        )),
    );
    send(&mut s, typed("q")); // q types into the editor
    send(&mut s, [key(KeyCode::Backspace)]);
    update(&mut s, key(KeyCode::Esc));
    assert!(s.body_edit.is_none());
    assert_eq!(
        spec(&s).body,
        Some(duta_core::model::Body::Json(
            serde_json::json!({"title": "{{title}}", "n": "{{n:json}}"})
        ))
    );
}

#[test]
fn invalid_json_keeps_the_editor_then_esc_again_discards() {
    let mut s = request_tab();
    let before = spec(&s).body;
    go(&mut s, 5);
    update(&mut s, key(KeyCode::Enter));
    update(&mut s, Event::Term(CtEvent::Paste("oops ".into())));
    update(&mut s, key(KeyCode::Esc));
    let edit = s.body_edit.as_ref().expect("still editing");
    assert!(
        edit.error
            .as_ref()
            .unwrap()
            .starts_with("body: invalid JSON at line 1, column 1")
    );
    assert!(s.status.text.ends_with("Esc again discards your edits"));

    // Sending refuses while the JSON is invalid.
    assert!(update(&mut s, ctrl('r')).is_empty());
    assert!(s.body_edit.is_some());

    update(&mut s, key(KeyCode::Esc));
    assert!(s.body_edit.is_none());
    assert_eq!(spec(&s).body, before);
}

#[test]
fn ctrl_s_in_the_body_editor_applies_and_saves() {
    let mut s = request_tab();
    go(&mut s, 5);
    update(&mut s, key(KeyCode::Enter));
    // Turn `{` into `{"x": 1, ` at the start.
    send(&mut s, [key(KeyCode::Right)]);
    update(&mut s, Event::Term(CtEvent::Paste("\"x\": 1, ".into())));
    let effects = update(&mut s, ctrl('s'));
    let [Effect::SaveRequest { spec, .. }] = effects.as_slice() else {
        panic!("expected SaveRequest, got {effects:?}");
    };
    let Some(duta_core::model::Body::Json(body)) = &spec.body else {
        panic!("json body");
    };
    assert_eq!(body["x"], serde_json::json!(1));
    assert!(s.body_edit.is_none());
}

#[test]
fn sending_while_editing_a_row_applies_it_first() {
    let mut s = request_tab();
    s.runtime_vars_mut().insert("token".into(), "t".into());
    go(&mut s, 3);
    update(&mut s, ch('a'));
    send(&mut s, typed("X-Trace"));
    send(&mut s, [key(KeyCode::Tab)]);
    send(&mut s, typed("1"));
    let effects = update(&mut s, ctrl('r'));
    assert!(
        sent(&effects)
            .1
            .headers
            .contains(&("X-Trace".into(), "1".into()))
    );
    assert!(s.row_edit.is_none());
}

#[test]
fn the_request_tab_needs_focus_for_its_keys() {
    let mut s = request_tab();
    s.focus = Focus::Sidebar;
    update(&mut s, ch('d')); // in the list, d deletes the *request* (asks first)
    assert!(matches!(&s.modal, Some(Modal::ConfirmDelete { .. })));
    update(&mut s, key(KeyCode::Esc));
    assert!(!s.is_modified("create_todo"));
    update(&mut s, ch('a')); // a adds a *request* from the list
    assert!(matches!(&s.modal, Some(Modal::RequestForm(_))));
}

#[test]
fn saving_refuses_broken_templates() {
    let mut s = todopad_state();
    let mut spec = s.spec_of("auth").unwrap().clone();
    spec.url.push_str("/{{oops");
    s.drafts.insert("auth".into(), spec);
    assert!(update(&mut s, ctrl('s')).is_empty());
    assert_eq!(s.status.level, Level::Error);
    assert!(s.status.text.starts_with("Can't save auth: url: unclosed"));
}

#[test]
fn ctrl_r_focuses_the_response_pane() {
    let mut s = todopad_state();
    assert_eq!(s.focus, Focus::Sidebar);
    update(&mut s, ctrl('r'));
    assert_eq!(s.focus, Focus::Main);
    assert_eq!(s.main_tab, MainTab::Response);
}

// ── Request list filter ──────────────────────────────────────────────────────

fn visible_names(s: &AppState) -> Vec<String> {
    let p = s.project.as_ref().unwrap();
    s.visible_requests()
        .into_iter()
        .map(|i| p.requests[i].name().to_owned())
        .collect()
}

#[test]
fn slash_in_the_list_filters_by_name_method_and_url() {
    let mut s = todopad_state();
    update(&mut s, ch('/'));
    assert!(s.list_filter.as_ref().unwrap().editing);
    send(&mut s, typed("todo"));
    assert_eq!(
        visible_names(&s),
        ["get_todos", "create_todo", "delete_todo"]
    );
    assert_eq!(
        s.selected_name(),
        Some("get_todos"),
        "selection follows the matches"
    );
    // ↓ moves among matches; letters type into the filter.
    update(&mut s, key(KeyCode::Down));
    assert_eq!(s.selected_name(), Some("create_todo"));
    send(&mut s, (0..4).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("delete"));
    assert_eq!(visible_names(&s), ["delete_todo"]);
    assert_eq!(s.selected_name(), Some("delete_todo"));
    // By URL (httpbin is only in auth) and method (case-insensitive).
    send(&mut s, (0..6).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("httpbin"));
    assert_eq!(visible_names(&s), ["auth"]);
    send(&mut s, (0..7).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("post"));
    assert_eq!(visible_names(&s), ["auth", "create_todo"]);
}

#[test]
fn enter_keeps_the_filter_and_esc_clears_it() {
    let mut s = todopad_state();
    send(&mut s, [ch('/')]);
    send(&mut s, typed("todo"));
    update(&mut s, key(KeyCode::Enter));
    let f = s.list_filter.clone().unwrap();
    assert!(!f.editing);
    // j/k move within the filtered list.
    send(&mut s, [ch('G')]);
    assert_eq!(s.selected_name(), Some("delete_todo"));
    send(&mut s, [ch('g')]);
    assert_eq!(s.selected_name(), Some("get_todos"));
    update(&mut s, key(KeyCode::Esc));
    assert!(s.list_filter.is_none());
    assert_eq!(visible_names(&s).len(), 4);

    // Esc while typing clears it too.
    send(&mut s, [ch('/'), ch('z'), key(KeyCode::Esc)]);
    assert!(s.list_filter.is_none());
}

#[test]
fn a_filter_with_no_matches_keeps_the_selection() {
    let mut s = todopad_state();
    send(&mut s, [ch('/')]);
    send(&mut s, typed("zzz"));
    assert!(s.visible_requests().is_empty());
    assert_eq!(s.selected_name(), Some("auth"));
}

// ── Editing the URL in place (`i`) ───────────────────────────────────────────

fn url_text(s: &AppState) -> String {
    s.url_edit.as_ref().expect("editing the URL").text.clone()
}

#[test]
fn i_edits_the_url_with_the_cursor_at_the_end() {
    let mut s = todopad_state();
    s.selected = 3; // delete_todo: DELETE https://{{server}}/todos/{{todo_id}}
    update(&mut s, ch('i'));
    let edit = s.url_edit.clone().unwrap();
    assert_eq!(edit.text, "https://{{server}}/todos/{{todo_id}}");
    assert_eq!(edit.cursor, edit.text.chars().count(), "cursor at the end");
    // Replace the id: 11 backspaces remove {{todo_id}}.
    send(&mut s, (0..11).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("2"));
    assert_eq!(
        s.spec_of("delete_todo").unwrap().url,
        "https://{{server}}/todos/2"
    );
    update(&mut s, key(KeyCode::Enter));
    assert!(s.url_edit.is_none());
    assert!(s.is_modified("delete_todo"));
}

#[test]
fn i_edits_query_parameters_too() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    update(&mut s, ch('i'));
    assert_eq!(url_text(&s), "https://{{server}}/todos?_limit=5");
    // `q` and `j` type into the field.
    send(&mut s, [key(KeyCode::Backspace)]);
    send(&mut s, typed("10&q=j"));
    let spec = s.spec_of("get_todos").unwrap();
    assert_eq!(spec.url, "https://{{server}}/todos");
    let query: Vec<_> = spec
        .query
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(query, [("_limit", "10"), ("q", "j")]);
    // Removing the `?` part empties the query section.
    send(&mut s, [key(KeyCode::Home), ctrl('u'), key(KeyCode::End)]);
    let len = url_text(&s).len();
    send(&mut s, (0..len).map(|_| key(KeyCode::Backspace)));
    send(&mut s, typed("https://x/y"));
    assert!(s.spec_of("get_todos").unwrap().query.is_empty());
}

#[test]
fn ctrl_r_while_editing_the_url_sends_it_and_ends_editing() {
    let mut s = answered("{}");
    update(&mut s, ch('i'));
    assert_eq!(s.main_tab, MainTab::Response, "the response stays in view");
    send(&mut s, typed("/2"));
    let effects = update(&mut s, ctrl('r'));
    assert_eq!(
        sent(&effects).1.url.as_str(),
        "https://httpbin.org/anything/login/2"
    );
    assert!(s.url_edit.is_none());
    assert_eq!(s.focus, Focus::Main);
}

#[test]
fn ctrl_s_while_editing_the_url_saves_and_keeps_editing() {
    let mut s = todopad_state();
    send(&mut s, [ch('i'), ch('2')]);
    let effects = update(&mut s, ctrl('s'));
    assert!(matches!(effects.as_slice(), [Effect::SaveRequest { .. }]));
    assert!(s.url_edit.is_some());
}

#[test]
fn the_form_url_includes_the_query() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    update(&mut s, ch('e'));
    assert_eq!(form(&s).url.text, "https://{{server}}/todos?_limit=5");
    send(
        &mut s,
        [
            key(KeyCode::Tab),
            key(KeyCode::Backspace),
            ch('9'),
            key(KeyCode::Enter),
        ],
    );
    assert_eq!(
        s.spec_of("get_todos").unwrap().query["_limit"].as_str(),
        "9"
    );
}

#[test]
fn m_is_gone() {
    let mut s = todopad_state();
    assert!(update(&mut s, ch('m')).is_empty());
    assert!(s.modal.is_none());
}

// ── Postman import ───────────────────────────────────────────────────────────

fn postman_dir() -> PathBuf {
    todopad_dir().join("../postman")
}

#[test]
fn the_project_form_imports_from_postman() {
    let mut s = todopad_state();
    send(&mut s, [ctrl('p'), ctrl('n'), key(KeyCode::Tab)]);
    assert_eq!(
        project_form(&s).field,
        duta_tui::state::ProjectField::Import
    );
    let dir = postman_dir().display().to_string();
    update(&mut s, Event::Term(CtEvent::Paste(dir.clone())));
    // No name: it comes from the collection.
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        effects,
        [Effect::Import {
            root: PathBuf::from("workspace"),
            name: None,
            sources: dir,
        }]
    );
    assert!(s.modal.is_none());
}

#[test]
fn the_project_form_needs_a_name_or_an_import() {
    let mut s = todopad_state();
    send(&mut s, [ctrl('p'), ctrl('n')]);
    assert!(update(&mut s, key(KeyCode::Enter)).is_empty());
    assert!(
        project_form(&s)
            .error
            .as_ref()
            .unwrap()
            .contains("enter a name")
    );
    // A name alone creates an empty project, as before.
    send(&mut s, typed("blog"));
    assert!(matches!(
        update(&mut s, key(KeyCode::Enter)).as_slice(),
        [Effect::CreateProject { .. }]
    ));
}

#[test]
fn an_import_is_added_and_opened_with_a_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let report =
        duta_core::import::import_project(tmp.path(), None, postman_dir().to_str().unwrap())
            .unwrap();
    let dir = report.project.dir.clone();
    let mut s = todopad_state();
    let effects = update(&mut s, Event::ProjectImported(Ok(report)));
    assert_eq!(effects, [Effect::LoadProject(dir.clone())]);
    assert!(s.workspace.find("todo-api").is_some());
    update(
        &mut s,
        Event::ProjectLoaded {
            dir: dir.clone(),
            result: store::load_project(&dir).map(Box::new),
        },
    );
    assert_eq!(s.project.as_ref().unwrap().name, "todo-api");
    assert_eq!(s.env.as_deref(), Some("dev"));
    assert_eq!(s.status.level, Level::Warn);
    assert!(
        s.status
            .text
            .starts_with("Imported todo-api: 8 requests, 2 environments · "),
        "{}",
        s.status.text
    );
    assert!(s.status.text.ends_with("notes in import-notes.txt"));
}

#[test]
fn import_errors_are_shown() {
    let mut s = todopad_state();
    update(
        &mut s,
        Event::ProjectImported(Err(StoreError::Parse {
            path: "x.json".into(),
            message: "no Postman collection found".into(),
        })),
    );
    assert_eq!(s.status.level, Level::Error);
    assert!(s.status.text.starts_with("Could not import"));
}

// ── Paste a cURL into the request form ───────────────────────────────────────

const CURL: &str = "curl 'https://httpbin.org/anything/users?page=2' \\\n  -H 'accept: application/json' \\\n  -H 'authorization: Bearer abc' \\\n  -H 'content-type: application/json' \\\n  --data-raw '{\"name\":\"Ann\"}' \\\n  --compressed";

fn paste(s: &mut AppState, text: &str) {
    update(s, Event::Term(CtEvent::Paste(text.into())));
}

#[test]
fn pasting_a_curl_fills_the_new_request_form() {
    use duta_core::model::{Body, Method};
    let mut s = todopad_state();
    update(&mut s, ch('a'));
    paste(&mut s, CURL);
    let f = form(&s);
    assert_eq!(f.method, Method::Post);
    assert_eq!(f.url.text, "https://httpbin.org/anything/users?page=2");
    assert_eq!(
        f.name.text, "post_anything_users",
        "suggested from method and path"
    );
    assert!(f.curl.is_some());

    let effects = update(&mut s, key(KeyCode::Enter));
    let [Effect::CreateRequest { name, spec, .. }] = effects.as_slice() else {
        panic!("expected CreateRequest, got {effects:?}");
    };
    assert_eq!(name, "post_anything_users");
    assert_eq!(spec.url, "https://httpbin.org/anything/users");
    assert_eq!(spec.query["page"].as_str(), "2");
    assert_eq!(spec.headers["authorization"].as_str(), "Bearer abc");
    assert_eq!(
        spec.body,
        Some(Body::Json(serde_json::json!({"name": "Ann"})))
    );
}

#[test]
fn form_fields_edited_after_the_paste_win() {
    use duta_core::model::Method;
    let mut s = todopad_state();
    update(&mut s, ch('a'));
    paste(&mut s, CURL);
    // Change the name and the method after pasting.
    send(&mut s, [key(KeyCode::End), ctrl('u')]);
    send(&mut s, typed("create_user"));
    send(&mut s, [key(KeyCode::Tab), ch('p')]); // POST → PUT
    let effects = update(&mut s, key(KeyCode::Enter));
    let [Effect::CreateRequest { name, spec, .. }] = effects.as_slice() else {
        panic!("expected CreateRequest, got {effects:?}");
    };
    assert_eq!(name, "create_user");
    assert_eq!(spec.method, Method::Put);
    assert!(
        spec.headers.contains_key("authorization"),
        "headers still come from the cURL"
    );
}

#[test]
fn a_suggested_name_avoids_existing_requests() {
    let mut s = todopad_state();
    update(&mut s, ch('a'));
    paste(&mut s, "curl -X POST https://example.test/auth -d 'a=1'");
    assert_eq!(form(&s).name.text, "post_auth");
    let mut s = todopad_state();
    s.project.as_mut().unwrap().requests[0] = duta_core::model::RequestSlot::Ok {
        name: "post_auth".into(),
        file: "requests/post_auth.yaml".into(),
        spec: Box::new(s.spec_of("auth").unwrap().clone()),
    };
    update(&mut s, ch('a'));
    paste(&mut s, "curl -X POST https://example.test/auth -d 'a=1'");
    assert_eq!(form(&s).name.text, "post_auth_2");
}

#[test]
fn pasting_a_curl_into_the_edit_form_replaces_headers_and_body() {
    let mut s = todopad_state();
    update(&mut s, ch('e')); // auth
    paste(&mut s, CURL);
    assert_eq!(
        form(&s).name.text,
        "auth",
        "an existing request keeps its name"
    );
    assert!(update(&mut s, key(KeyCode::Enter)).is_empty());
    let spec = s.spec_of("auth").unwrap();
    assert_eq!(spec.url, "https://httpbin.org/anything/users");
    assert_eq!(spec.headers["authorization"].as_str(), "Bearer abc");
    assert!(
        !spec.headers.contains_key("Content-Type"),
        "replaced, not merged"
    );
    assert_eq!(
        spec.capture["token"], "$.json.access_token",
        "captures are kept"
    );
    assert!(s.is_modified("auth"));
}

#[test]
fn a_broken_curl_shows_an_error() {
    let mut s = todopad_state();
    update(&mut s, ch('a'));
    paste(&mut s, "curl -H 'x: y' 'https://unclosed");
    assert_eq!(form(&s).error.as_deref(), Some("cURL: unclosed ' quote"));
    assert!(form(&s).curl.is_none());
}

// ── Deleting a request (`d` in the list) ─────────────────────────────────────

#[test]
fn d_asks_before_deleting() {
    let mut s = todopad_state();
    s.selected = GET_TODOS;
    update(&mut s, ch('d'));
    assert!(matches!(&s.modal, Some(Modal::ConfirmDelete { name, .. }) if name == "get_todos"));
    // n keeps it.
    assert!(update(&mut s, ch('n')).is_empty());
    assert!(s.modal.is_none());
    // y deletes.
    update(&mut s, ch('d'));
    assert_eq!(
        update(&mut s, ch('y')),
        [Effect::DeleteRequest {
            dir: todopad_dir(),
            name: "get_todos".into(),
            file: todopad_dir().join("requests/get_todos.yaml"),
        }]
    );
    // The Delete key works too, and Enter confirms.
    update(&mut s, key(KeyCode::Delete));
    assert!(matches!(
        update(&mut s, key(KeyCode::Enter)).as_slice(),
        [Effect::DeleteRequest { .. }]
    ));
}

#[test]
fn after_deleting_the_next_request_is_selected_and_its_state_is_dropped() {
    let mut s = answered("{}"); // auth has a response
    modify(&mut s); // and unsaved changes
    let effects = update(
        &mut s,
        Event::RequestDeleted {
            name: "auth".into(),
            result: Ok(()),
        },
    );
    assert_eq!(effects, [Effect::LoadProject(todopad_dir())]);
    assert_eq!(
        s.pending.request.as_deref(),
        Some("get_todos"),
        "the next one"
    );
    assert_eq!(s.pending.status, Some((Level::Ok, "Deleted auth".into())));
    assert!(!s.drafts.contains_key("auth"));
    assert!(s.runs.latest("auth").is_none());
}

#[test]
fn deleting_the_last_request_selects_the_previous_one() {
    let mut s = todopad_state();
    s.selected = 3; // delete_todo, the last
    update(
        &mut s,
        Event::RequestDeleted {
            name: "delete_todo".into(),
            result: Ok(()),
        },
    );
    assert_eq!(s.pending.request.as_deref(), Some("create_todo"));
}

#[test]
fn deleting_a_running_request_cancels_it() {
    let mut s = todopad_state();
    let run = sent(&update(&mut s, ctrl('r'))).0;
    let effects = update(
        &mut s,
        Event::RequestDeleted {
            name: "auth".into(),
            result: Ok(()),
        },
    );
    assert_eq!(effects[0], Effect::Cancel(run));
}

#[test]
fn broken_files_can_be_deleted_and_errors_are_shown() {
    let mut s = todopad_state();
    s.project.as_mut().unwrap().requests[0] = duta_core::model::RequestSlot::Invalid {
        name: "auth".into(),
        file: todopad_dir().join("requests/auth.yaml"),
        error: "bad".into(),
    };
    update(&mut s, ch('d'));
    assert!(
        matches!(update(&mut s, ch('y')).as_slice(), [Effect::DeleteRequest { name, .. }] if name == "auth")
    );

    update(
        &mut s,
        Event::RequestDeleted {
            name: "auth".into(),
            result: Err(StoreError::Io {
                path: "requests/auth.yaml".into(),
                message: "permission denied".into(),
            }),
        },
    );
    assert_eq!(s.status.level, Level::Error);
    assert!(s.status.text.starts_with("Could not delete auth"));
}

#[test]
fn d_in_the_request_view_still_deletes_a_row_not_the_request() {
    let mut s = request_tab(); // focus on the main pane
    go(&mut s, 1);
    update(&mut s, ch('d'));
    assert!(s.modal.is_none());
    assert_eq!(spec(&s).headers.len(), 1);
}

// ── Duplicating a request (`c` in the list) ──────────────────────────────────

#[test]
fn c_duplicates_the_request_with_everything_in_it() {
    let mut s = todopad_state(); // auth: POST, a header, a JSON body, a capture
    update(&mut s, ch('c'));
    let f = form(&s);
    assert_eq!(f.copy_of.as_deref(), Some("auth"));
    assert_eq!(f.name.text, "auth_copy");
    assert_eq!(f.url.text, "https://httpbin.org/anything/login");
    let effects = update(&mut s, key(KeyCode::Enter));
    let [Effect::CreateRequest { name, spec, .. }] = effects.as_slice() else {
        panic!("expected CreateRequest, got {effects:?}");
    };
    assert_eq!(name, "auth_copy");
    assert_eq!(spec.as_ref(), s.spec_of("auth").unwrap(), "an exact copy");
}

#[test]
fn a_duplicate_takes_the_form_edits_and_unsaved_changes() {
    use duta_core::model::Method;
    let mut s = todopad_state();
    modify(&mut s); // auth's URL now ends in "2", unsaved
    update(&mut s, ch('c'));
    send(&mut s, [key(KeyCode::End), ctrl('u')]);
    send(&mut s, typed("login_v2"));
    send(&mut s, [key(KeyCode::Tab), ch('g')]); // POST → GET
    let effects = update(&mut s, key(KeyCode::Enter));
    let [Effect::CreateRequest { name, spec, .. }] = effects.as_slice() else {
        panic!("expected CreateRequest, got {effects:?}");
    };
    assert_eq!(name, "login_v2");
    assert_eq!(spec.method, Method::Get);
    assert!(spec.url.ends_with("login2"), "includes the unsaved change");
    assert_eq!(spec.capture["token"], "$.json.access_token");
}

#[test]
fn duplicate_names_count_up_and_broken_files_are_refused() {
    let mut s = todopad_state();
    let auth = s.spec_of("auth").unwrap().clone();
    s.project
        .as_mut()
        .unwrap()
        .requests
        .push(duta_core::model::RequestSlot::Ok {
            name: "auth_copy".into(),
            file: "requests/auth_copy.yaml".into(),
            spec: Box::new(auth),
        });
    update(&mut s, ch('c'));
    assert_eq!(form(&s).name.text, "auth_copy_2");

    let mut s = todopad_state();
    s.project.as_mut().unwrap().requests[0] = duta_core::model::RequestSlot::Invalid {
        name: "auth".into(),
        file: "requests/auth.yaml".into(),
        error: "bad".into(),
    };
    update(&mut s, ch('c'));
    assert!(s.modal.is_none());
    assert_eq!(s.status.level, Level::Warn);
}

// ── f runs ───────────────────────────────────────────────────────────────────

#[test]
fn f_runs_from_the_list_the_request_view_and_full_screen() {
    let mut s = todopad_state();
    let effects = update(&mut s, ch('f'));
    assert_eq!(
        sent(&effects).1.url.as_str(),
        "https://httpbin.org/anything/login"
    );
    assert_eq!(s.main_tab, MainTab::Response);
    assert_eq!(s.focus, Focus::Main);

    let mut s = request_tab(); // focus on the request view (create_todo needs a token)
    s.runtime_vars_mut().insert("token".into(), "t".into());
    assert!(matches!(
        update(&mut s, ch('f')).as_slice(),
        [Effect::SendHttp { .. }]
    ));

    let mut s = answered("{}");
    update(&mut s, ch('z'));
    assert!(s.zoom);
    assert!(matches!(
        update(&mut s, ch('f')).as_slice(),
        [Effect::SendHttp { .. }]
    ));
}

#[test]
fn in_text_fields_f_types_and_ctrl_r_runs() {
    let mut s = todopad_state();
    update(&mut s, ch('i'));
    assert!(update(&mut s, ch('f')).is_empty());
    assert!(s.url_edit.as_ref().unwrap().text.ends_with("loginf"));
    let effects = update(&mut s, ctrl('r'));
    assert!(sent(&effects).1.url.as_str().ends_with("loginf"));
}

// ── Single-key s and p ───────────────────────────────────────────────────────

#[test]
fn s_saves_and_p_opens_projects_but_both_type_in_fields() {
    let mut s = todopad_state();
    modify(&mut s);
    assert!(matches!(
        update(&mut s, ch('s')).as_slice(),
        [Effect::SaveRequest { .. }]
    ));
    update(&mut s, ch('p'));
    assert!(matches!(&s.modal, Some(Modal::Picker(p)) if p.kind == PickerKind::Project));
    update(&mut s, key(KeyCode::Esc));

    // In the URL field they type; Ctrl+S still saves.
    update(&mut s, ch('i'));
    send(&mut s, [ch('s'), ch('p')]);
    assert!(s.url_edit.as_ref().unwrap().text.ends_with("sp"));
    assert!(matches!(
        update(&mut s, ctrl('s')).as_slice(),
        [Effect::SaveRequest { .. }]
    ));
}

#[test]
fn the_status_bar_advertises_s_p_and_n() {
    let s = todopad_state();
    let keys: Vec<String> = duta_tui::keymap::hints(&s)
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(keys, ["Tab", "v", "s", "p", "n", "?", "q"]);
}

#[test]
fn n_opens_environments_except_while_searching() {
    // In the list and the request view.
    let mut s = todopad_state();
    update(&mut s, ch('n'));
    assert!(matches!(&s.modal, Some(Modal::Picker(p)) if p.kind == PickerKind::Env));

    // In the response view: environments without a search, next match with one.
    let mut s = answered(r#"[{"a":"x"},{"a":"x"}]"#);
    s.focus = Focus::Main;
    update(&mut s, ch('n'));
    assert!(matches!(&s.modal, Some(Modal::Picker(p)) if p.kind == PickerKind::Env));
    update(&mut s, key(KeyCode::Esc));
    send(&mut s, [ch('/'), ch('x'), key(KeyCode::Enter)]);
    let before = searching(&s).position;
    update(&mut s, ch('n'));
    assert!(s.modal.is_none());
    assert_ne!(searching(&s).position, before, "moved to the next match");
}

// ── Enter in the URL field fetches ───────────────────────────────────────────

#[test]
fn enter_in_the_url_field_fetches_and_esc_just_finishes() {
    let mut s = todopad_state();
    send(&mut s, [ch('i')]);
    send(&mut s, typed("/2"));
    let effects = update(&mut s, key(KeyCode::Enter));
    assert_eq!(
        sent(&effects).1.url.as_str(),
        "https://httpbin.org/anything/login/2"
    );
    assert!(s.url_edit.is_none());
    assert_eq!(s.main_tab, MainTab::Response);
    assert_eq!(s.focus, Focus::Main);

    let mut s = todopad_state();
    send(&mut s, [ch('i'), ch('x')]);
    assert!(
        update(&mut s, key(KeyCode::Esc)).is_empty(),
        "Esc doesn't fetch"
    );
    assert!(s.url_edit.is_none());
    assert!(s.is_modified("auth"));
}

#[test]
fn field_status_bars_show_only_the_fields_keys() {
    let keys = |s: &AppState| -> Vec<String> {
        duta_tui::keymap::hints(s)
            .into_iter()
            .map(|(k, _)| k)
            .collect()
    };
    let mut s = todopad_state();
    update(&mut s, ch('i'));
    assert_eq!(keys(&s), ["Enter", "Esc"]);
    update(&mut s, key(KeyCode::Esc));
    update(&mut s, ch('a'));
    assert!(
        keys(&s).iter().all(|k| !k.starts_with('^')),
        "{:?}",
        keys(&s)
    );
}

// ── Header suggestions in the request view ───────────────────────────────────

fn suggestions(s: &AppState) -> Vec<&'static str> {
    duta_tui::update::suggestions(s)
}

#[test]
fn typing_a_header_name_suggests_known_headers() {
    let mut s = request_tab(); // create_todo: Authorization and Content-Type already set
    go(&mut s, 3); // + add header
    update(&mut s, key(KeyCode::Enter));
    assert!(suggestions(&s).is_empty(), "nothing before typing");
    send(&mut s, typed("co"));
    let got = suggestions(&s);
    assert_eq!(got[0], "Connection");
    assert!(
        !got.contains(&"Content-Type"),
        "already in the request: {got:?}"
    );

    // ↓ highlights, Tab takes it and moves to the value.
    send(&mut s, [key(KeyCode::Down), key(KeyCode::Down)]);
    assert_eq!(s.row_edit.as_ref().unwrap().pick, Some(1));
    update(&mut s, key(KeyCode::Tab));
    let edit = s.row_edit.clone().unwrap();
    assert_eq!(edit.key.text, got[1]);
    assert_eq!(edit.field, duta_tui::state::VarField::Value);
}

#[test]
fn tab_takes_the_first_name_and_values_are_suggested_too() {
    let mut s = todopad_state(); // auth has only Content-Type
    s.main_tab = MainTab::Request;
    s.focus = Focus::Main;
    go(&mut s, 2); // + add header
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("acc"));
    update(&mut s, key(KeyCode::Tab));
    assert_eq!(s.row_edit.as_ref().unwrap().key.text, "Accept");
    // Values for Accept, all of them while empty.
    assert_eq!(suggestions(&s)[0], "application/json");
    send(
        &mut s,
        [key(KeyCode::Down), key(KeyCode::Down), key(KeyCode::Enter)],
    );
    assert_eq!(
        s.row_edit.as_ref().unwrap().value.text,
        "*/*",
        "Enter takes the highlighted one"
    );
    update(&mut s, key(KeyCode::Enter)); // and Enter again applies the row
    assert!(s.row_edit.is_none());
    assert_eq!(spec(&s).headers["Accept"].as_str(), "*/*");
}

#[test]
fn arrows_without_suggestions_keep_the_edit() {
    let mut s = request_tab();
    go(&mut s, 3);
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("X-Team"));
    assert!(suggestions(&s).is_empty());
    send(&mut s, [key(KeyCode::Down), key(KeyCode::Up)]);
    assert_eq!(s.row_edit.as_ref().unwrap().key.text, "X-Team");
    // Tab on the name still moves to the value as before.
    update(&mut s, key(KeyCode::Tab));
    assert_eq!(
        s.row_edit.as_ref().unwrap().field,
        duta_tui::state::VarField::Value
    );
}

#[test]
fn query_parameters_get_no_suggestions() {
    let mut s = request_tab();
    go(&mut s, 0); // + add query parameter
    update(&mut s, key(KeyCode::Enter));
    send(&mut s, typed("co"));
    assert!(suggestions(&s).is_empty());
}
