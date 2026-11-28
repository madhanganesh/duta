//! Sending requests: resolve, send, cancel and record results.

use duta_core::http::{Response, format_elapsed, format_size};
use duta_core::model::RequestSlot;
use duta_core::vars::{VarScope, resolve};
use duta_core::{HttpError, ResolveError, capture};

use crate::effect::Effect;
use crate::state::{ActiveRun, AppState, Level, MainTab, RunId, RunRecord};

/// Runs the selected request (`r`, or `Ctrl+R` while typing).
pub(super) fn send(state: &mut AppState) -> Vec<Effect> {
    let (name, spec) = match state.selected_slot() {
        // Send what's on screen, including unsaved changes.
        Some(RequestSlot::Ok { name, spec, .. }) => (
            name.clone(),
            Box::new(state.spec_of(name).unwrap_or(spec).clone()),
        ),
        Some(RequestSlot::Invalid { name, .. }) => {
            let msg = format!("Can't send {name}: the request file is invalid");
            state.set_status(Level::Error, msg);
            return vec![];
        }
        None => {
            state.set_status(Level::Warn, "No request selected");
            return vec![];
        }
    };
    let Some(project) = &state.project else {
        return vec![];
    };
    let env = state.env.as_deref().and_then(|e| project.envs.get(e));
    let empty = Default::default();
    let runtime = state.runtime_vars().unwrap_or(&empty);
    let scope = VarScope::build(project, env, runtime);

    let req = match resolve(&name, &spec, &scope) {
        Ok(req) => req,
        Err(e) => {
            let msg = match e {
                ResolveError::Missing(names) => {
                    format!("Can't send {name}: missing {} (v to set)", names.join(", "))
                }
                other => format!("Can't send {name}: {other}"),
            };
            state.set_status(Level::Error, msg);
            return vec![];
        }
    };

    let mut effects = Vec::new();
    if let Some(old) = state.runs.active.remove(&name) {
        effects.push(Effect::Cancel(old.run)); // a resend supersedes the old run
    }
    let run = state.runs.next_id();
    let summary = req.summary();
    // `now` only advances on ticks while something is in flight, so refresh it.
    state.now = std::time::Instant::now();
    state.runs.active.insert(
        name.clone(),
        ActiveRun {
            run,
            started: state.now,
            summary: summary.clone(),
        },
    );
    // Show the response, with focus, so its keys (search, table…) work at once.
    state.main_tab = MainTab::Response;
    state.focus = crate::state::Focus::Main;
    state.main_scroll = 0;
    state.set_status(Level::Info, format!("Sending {summary}…"));
    effects.push(Effect::SendHttp {
        run,
        request: name,
        req: Box::new(req),
    });
    effects
}

/// Cancels the selected request's in-flight run (`x`).
pub(super) fn cancel(state: &mut AppState) -> Vec<Effect> {
    let Some(name) = state.selected_name().map(str::to_owned) else {
        return vec![];
    };
    match state.runs.active.remove(&name) {
        Some(active) => {
            state.set_status(Level::Warn, format!("Cancelled {name}"));
            vec![Effect::Cancel(active.run)]
        }
        None => {
            state.set_status(Level::Info, format!("{name} is not running"));
            vec![]
        }
    }
}

/// Cancels every in-flight run, e.g. when switching projects.
pub(super) fn cancel_all(state: &mut AppState) -> Vec<Effect> {
    state
        .runs
        .active
        .drain()
        .map(|(_, a)| Effect::Cancel(a.run))
        .collect()
}

pub(super) fn on_result(
    state: &mut AppState,
    run: RunId,
    request: String,
    result: Result<Box<Response>, HttpError>,
) -> Vec<Effect> {
    match state.runs.active.get(&request) {
        Some(active) if active.run == run => {}
        _ => return vec![], // cancelled or superseded
    }
    let Some(active) = state.runs.active.remove(&request) else {
        return vec![];
    };

    let record = match result {
        Ok(resp) => {
            let resp = *resp;
            let rules = state
                .spec_of(&request)
                .map(|spec| spec.capture.clone())
                .unwrap_or_default();
            let (captured, capture_errors) = if rules.is_empty() || !resp.is_success() {
                (vec![], vec![])
            } else {
                let outcome = capture::apply(&rules, &resp);
                let errors = outcome.errors.iter().map(ToString::to_string).collect();
                (outcome.values, errors)
            };
            let runtime = state.runtime_vars_mut();
            for (var, value) in &captured {
                runtime.insert(var.clone(), value.clone());
            }

            let mut text = format!(
                "{request}: {} · {} · {}",
                resp.status_line(),
                format_elapsed(resp.elapsed),
                format_size(resp.body.len())
            );
            let level = match resp.status {
                200..=399 => Level::Ok,
                _ => Level::Warn,
            };
            if !captured.is_empty() {
                let names: Vec<_> = captured.iter().map(|(k, _)| k.as_str()).collect();
                text.push_str(&format!(" · captured {}", names.join(", ")));
            }
            if !rules.is_empty() && !resp.is_success() {
                text.push_str(&format!(" · captures skipped ({})", resp.status));
            }
            let level = match capture_errors.first() {
                Some(first) => {
                    text.push_str(&format!(" · capture failed: {first}"));
                    Level::Warn
                }
                None => level,
            };
            state.set_status(level, text);

            let table = (resp.body.len() <= crate::view::PRETTY_LIMIT)
                .then(|| resp.json())
                .flatten()
                .and_then(|v| crate::view::table::Table::from_json(&v));
            RunRecord {
                run,
                summary: active.summary,
                body_lines: crate::view::body_lines(&resp),
                table: table.clone(),
                table_lines: table.map(|t| t.lines()).unwrap_or_default(),
                outcome: Ok(resp),
                captured,
                capture_errors,
            }
        }
        Err(e) => {
            state.set_status(Level::Error, format!("{request} failed: {e}"));
            RunRecord {
                run,
                summary: active.summary,
                body_lines: vec![],
                table: None,
                table_lines: vec![],
                outcome: Err(e),
                captured: vec![],
                capture_errors: vec![],
            }
        }
    };
    state.runs.push(&request, record);
    if state.selected_name() == Some(request.as_str()) && state.main_tab == MainTab::Response {
        state.main_scroll = 0;
    }
    vec![]
}

/// The selected request's latest response body as displayed (pretty-printed
/// JSON, or the text), or a reason there is none.
fn body_text(state: &AppState) -> Result<String, String> {
    let name = state.selected_name().ok_or("No request selected")?;
    let record = state
        .runs
        .latest(name)
        .ok_or_else(|| format!("{name} has no response yet (Ctrl+R runs it)"))?;
    let resp = record
        .outcome
        .as_ref()
        .map_err(|_| format!("{name}'s last run failed; there is no body"))?;
    if resp.body.is_empty() {
        return Err(format!("{name}'s response has an empty body"));
    }
    if std::str::from_utf8(&resp.body).is_err() && !resp.truncated {
        return Err(format!("{name}'s response body is binary"));
    }
    // In the table view, copy the table as tab-separated values.
    if state.table_view
        && let Some(table) = &record.table
    {
        return Ok(table.tsv());
    }
    let lines: Vec<String> = record
        .body_lines
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    Ok(lines.join("\n"))
}

/// `y`: copies the response body.
pub(super) fn copy_body(state: &mut AppState) -> Vec<Effect> {
    match body_text(state) {
        Ok(text) => vec![Effect::Copy(text)],
        Err(msg) => {
            state.set_status(Level::Warn, msg);
            vec![]
        }
    }
}

pub(super) fn on_copied(state: &mut AppState, bytes: usize, result: Result<&'static str, String>) {
    match result {
        Ok(how) => state.set_status(
            Level::Ok,
            format!("Copied {} to the clipboard ({how})", format_size(bytes)),
        ),
        Err(e) => state.set_status(Level::Error, format!("Could not copy: {e}")),
    }
}

/// `z`: the response body full-screen, or back.
pub(super) fn toggle_zoom(state: &mut AppState) {
    if state.zoom {
        state.zoom = false;
        return;
    }
    if let Err(msg) = body_text(state) {
        state.set_status(Level::Warn, msg);
        return;
    }
    state.zoom = true;
    state.main_tab = MainTab::Response;
    state.focus = crate::state::Focus::Main;
    state.main_scroll = 0;
    state.set_status(
        Level::Info,
        "Select with the mouse · y copies all · z goes back",
    );
}
