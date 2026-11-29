mod common;

use common::*;
use duta_core::model::RequestSlot;
use duta_tui::state::{AppState, Focus, MainTab};
use duta_tui::update::update;
use duta_tui::view::view;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::KeyCode;

fn render(state: &AppState, width: u16, height: u16) -> TestBackend {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| view(state, f)).unwrap();
    terminal.backend().clone()
}

#[test]
fn empty_workspace() {
    let state = AppState::new(workspace(&[]));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn no_project_open() {
    let state = AppState::new(workspace(&["shop", "todopad"]));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn todopad_default_request_view() {
    let state = todopad_state();
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn todopad_request_tab_focused() {
    let mut state = todopad_state();
    state.selected = 2; // create_todo
    state.main_tab = MainTab::Request;
    state.focus = Focus::Main;
    insta::assert_snapshot!(render(&state, 100, 30));
}

#[test]
fn invalid_request() {
    let mut state = todopad_state();
    let project = state.project.as_mut().unwrap();
    project.requests.push(RequestSlot::Invalid {
        name: "broken".into(),
        file: "requests/broken.yaml".into(),
        error: "url: unclosed '{{' at offset 8".into(),
    });
    state.selected = 4;
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn project_picker() {
    let mut state = todopad_state();
    update(&mut state, ctrl('p'));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn picker_create_row() {
    let mut state = todopad_state();
    update(&mut state, ctrl('p'));
    for c in "blog".chars() {
        update(&mut state, ch(c));
    }
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn new_project_prompt_with_error() {
    let mut state = todopad_state();
    for e in [
        ctrl('p'),
        ctrl('n'),
        ch('a'),
        ch(' '),
        ch('b'),
        key(KeyCode::Enter),
    ] {
        update(&mut state, e);
    }
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn help() {
    let mut state = todopad_state();
    update(&mut state, ch('?'));
    insta::assert_snapshot!(render(&state, 100, 30));
}

#[test]
fn too_small() {
    let state = AppState::new(workspace(&[]));
    insta::assert_snapshot!(render(&state, 50, 10));
}

/// todopad with `auth` sent and answered.
fn with_auth_response(status: u16, body: &str) -> AppState {
    let mut state = todopad_state();
    update(&mut state, ctrl('r'));
    let run = state.runs.active["auth"].run;
    update(
        &mut state,
        http_ok(run, "auth", json_response(status, body)),
    );
    state
}

#[test]
fn response_json_highlighted() {
    let state = with_auth_response(
        200,
        r#"{"json":{"access_token":"demo-42","username":"demo"},"method":"POST","n":[1,true,null]}"#,
    );
    insta::assert_snapshot!(render(&state, 100, 30));
}

#[test]
fn response_with_headers() {
    let mut state = with_auth_response(401, r#"{"error":"nope"}"#);
    update(&mut state, ch('H'));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn response_in_flight() {
    let mut state = todopad_state();
    update(&mut state, ctrl('r'));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn response_error() {
    let mut state = todopad_state();
    update(&mut state, ctrl('r'));
    let run = state.runs.active["auth"].run;
    update(
        &mut state,
        duta_tui::event::Event::Http {
            run,
            request: "auth".into(),
            result: Err(duta_core::HttpError::Connect(
                "tcp connect error: Connection refused (os error 61)".into(),
            )),
        },
    );
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn response_json_colours() {
    use ratatui::style::Color;
    let state = with_auth_response(200, r#"{"id":7}"#);
    let buf = render(&state, 100, 24).buffer().clone();
    // Find the `"id"` key and the `7` and check their colours.
    let find = |needle: &str| {
        (0..buf.area.height)
            .find_map(|y| {
                let row: String = (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect();
                row.find(needle)
                    .map(|x| (row[..x].chars().count() as u16, y))
            })
            .unwrap()
    };
    let (x, y) = find("\"id\"");
    assert_eq!(buf[(x + 1, y)].fg, Color::Cyan);
    let (x, y) = find(": 7");
    assert_eq!(buf[(x + 2, y)].fg, Color::Magenta);
}

#[test]
fn variables_panel() {
    let mut state = todopad_state();
    state.selected = 1; // get_todos: token is missing
    state.runtime_vars_mut().insert("todo_id".into(), 7.into());
    update(&mut state, ch('v'));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn variables_panel_adding() {
    let mut state = todopad_state();
    update(&mut state, ch('v'));
    update(&mut state, ch('a'));
    for c in "page".chars() {
        update(&mut state, ch(c));
    }
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn unsaved_changes_marked() {
    let mut state = todopad_state();
    for e in [ch('e'), key(KeyCode::Tab), ch('2'), key(KeyCode::Enter)] {
        update(&mut state, e);
    }
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn new_request_form() {
    let mut state = todopad_state();
    update(&mut state, ch('a'));
    for c in "add_user".chars() {
        update(&mut state, ch(c));
    }
    update(&mut state, key(KeyCode::Tab));
    update(&mut state, ch('p'));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn edit_request_form_renaming() {
    let mut state = todopad_state();
    update(&mut state, ch('e'));
    update(&mut state, key(KeyCode::Up));
    for c in "_v2".chars() {
        update(&mut state, ch(c));
    }
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn response_full_screen() {
    let mut state = with_auth_response(
        200,
        r#"{"json":{"access_token":"demo-42"},"method":"POST"}"#,
    );
    update(&mut state, ch('z'));
    insta::assert_snapshot!(render(&state, 80, 16));
}

#[test]
fn response_table_view() {
    let mut state = with_auth_response(
        200,
        r#"[{"id":1,"title":"delectus aut autem","completed":false},{"id":2,"title":"quis ut nam","completed":true,"tags":["x"]}]"#,
    );
    state.focus = duta_tui::state::Focus::Main;
    update(&mut state, ch('t'));
    insta::assert_snapshot!(render(&state, 100, 20));
}

#[test]
fn response_search_prompt_and_highlight() {
    use ratatui::style::Color;
    let mut state = with_auth_response(200, r#"{"title":"milk","note":"more milk"}"#);
    state.size = (100, 20);
    state.focus = duta_tui::state::Focus::Main;
    update(&mut state, ch('/'));
    for c in "milk".chars() {
        update(&mut state, ch(c));
    }
    let backend = render(&state, 100, 20);
    insta::assert_snapshot!(backend);
    // The current match is yellow, the other one cyan.
    let buf = backend.buffer();
    let bgs: Vec<Color> = (0..buf.area.height)
        .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
        .filter(|&(x, y)| buf[(x, y)].symbol() == "m" && buf[(x, y)].bg != Color::Reset)
        .map(|(x, y)| buf[(x, y)].bg)
        .collect();
    assert_eq!(bgs, [Color::Yellow, Color::Cyan]);
}

fn request_tab_state() -> AppState {
    let mut state = todopad_state();
    state.selected = 2; // create_todo
    state.main_tab = MainTab::Request;
    state.focus = Focus::Main;
    state.size = (100, 30);
    state
}

#[test]
fn request_tab_rows_with_cursor() {
    let mut state = request_tab_state();
    update(&mut state, ch('j'));
    insta::assert_snapshot!(render(&state, 100, 30));
}

#[test]
fn request_tab_editing_a_row() {
    let mut state = request_tab_state();
    update(&mut state, ch('j'));
    update(&mut state, ch('j'));
    update(&mut state, ch('j'));
    update(&mut state, ch('a'));
    for c in "X-Trace".chars() {
        update(&mut state, ch(c));
    }
    insta::assert_snapshot!(render(&state, 100, 30));
}

#[test]
fn request_tab_body_editor() {
    let mut state = request_tab_state();
    for _ in 0..5 {
        update(&mut state, ch('j'));
    }
    update(&mut state, key(KeyCode::Enter));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn focused_pane_title_is_highlighted() {
    use ratatui::style::Color;
    let mut state = todopad_state();
    let find = |buf: &ratatui::buffer::Buffer, needle: &str| {
        (0..buf.area.height)
            .find_map(|y| {
                let row: String = (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect();
                row.find(needle)
                    .map(|x| (row[..x].chars().count() as u16, y))
            })
            .unwrap()
    };
    // The request list has focus: its title is on cyan, the main pane's isn't.
    let buf = render(&state, 100, 24).buffer().clone();
    // The pane title, not "APIs…" in the top bar: anchored on the thick corner.
    let (x, y) = find(&buf, "┏ APIs");
    assert_eq!(buf[(x + 2, y)].bg, Color::Cyan);
    let (x, y) = find(&buf, "┌ Request ");
    assert_eq!(buf[(x + 2, y)].bg, Color::Reset);

    state.focus = Focus::Main;
    let buf = render(&state, 100, 24).buffer().clone();
    let (x, y) = find(&buf, "┏ Request ");
    assert_eq!(buf[(x + 2, y)].bg, Color::Cyan);
}

#[test]
fn request_list_filter() {
    let mut state = todopad_state();
    update(&mut state, ch('/'));
    for c in "todo".chars() {
        update(&mut state, ch(c));
    }
    insta::assert_snapshot!(render(&state, 100, 20));
}

#[test]
fn editing_the_url_in_place() {
    let mut state = todopad_state();
    state.selected = 1; // get_todos, with a query
    update(&mut state, ch('i'));
    insta::assert_snapshot!(render(&state, 100, 16));
}

#[test]
fn quit_prompt() {
    let mut state = todopad_state();
    for e in [
        ch('e'),
        key(KeyCode::Tab),
        ch('2'),
        key(KeyCode::Enter),
        ch('q'),
    ] {
        update(&mut state, e);
    }
    insta::assert_snapshot!(render(&state, 100, 20));
}

#[test]
fn new_project_form_with_import() {
    let mut state = todopad_state();
    for e in [ctrl('p'), ctrl('n'), key(KeyCode::Tab)] {
        update(&mut state, e);
    }
    update(
        &mut state,
        duta_tui::event::Event::Term(ratatui::crossterm::event::Event::Paste(
            "~/Downloads/todo-api.postman_collection.json".into(),
        )),
    );
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn request_form_from_curl() {
    let mut state = todopad_state();
    update(&mut state, ch('a'));
    update(
        &mut state,
        duta_tui::event::Event::Term(ratatui::crossterm::event::Event::Paste(
            "curl -k 'https://api.example.com/v1/users?page=2' -H 'Authorization: Bearer x' --json '{\"name\":\"Ann\"}'".into(),
        )),
    );
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn delete_prompt() {
    let mut state = todopad_state();
    update(&mut state, ch('j'));
    update(&mut state, ch('d'));
    insta::assert_snapshot!(render(&state, 100, 20));
}

#[test]
fn duplicate_form() {
    let mut state = todopad_state();
    update(&mut state, ch('c'));
    insta::assert_snapshot!(render(&state, 100, 24));
}

#[test]
fn only_the_url_bar_is_focused_while_editing_it() {
    use ratatui::style::Color;
    let mut state = todopad_state();
    update(&mut state, ch('i'));
    let buf = render(&state, 100, 24).buffer().clone();
    let row = |y: u16| -> String {
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect()
    };
    let y = (0..buf.area.height)
        .find(|&y| row(y).contains("APIs"))
        .unwrap();
    assert!(
        row(y).starts_with("┌ APIs"),
        "the list is not focused: {}",
        row(y)
    );
    assert!(
        row(y).contains("┏ editing URL"),
        "the URL bar is: {}",
        row(y)
    );
    assert_eq!(buf[(2, y)].bg, Color::Reset);
}

#[test]
fn header_name_suggestions() {
    let mut state = todopad_state();
    state.main_tab = MainTab::Request;
    state.focus = Focus::Main;
    state.size = (100, 30);
    for _ in 0..2 {
        update(&mut state, ch('j'));
    }
    update(&mut state, key(KeyCode::Enter));
    for c in "co".chars() {
        update(&mut state, ch(c));
    }
    update(&mut state, key(KeyCode::Down));
    insta::assert_snapshot!(render(&state, 100, 30));
}
