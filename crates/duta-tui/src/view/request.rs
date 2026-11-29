//! The request line, the main pane and its tabs.

use duta_core::model::{Body, RequestSlot, RequestSpec};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::response;
use super::theme::{self, dim, panel};
use crate::keymap::{self, Pane};
use crate::state::{
    AppState, Focus, LineEdit, MainTab, ReqRow, RowEdit, Section, Setting, VarField, request_rows,
};

pub fn render_bar(state: &AppState, frame: &mut Frame, area: Rect) {
    let editing = state.url_edit.is_some() && state.modal.is_none();
    let mut block = panel(editing);
    if editing {
        block = block.title(" editing URL · Enter fetch · Esc done ".bold());
    } else if state.selected_name().is_some_and(|n| state.is_modified(n)) {
        block = block.title(Line::styled(" ● unsaved · s save ", theme::warn()));
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let url_area = inner;
    let line = match (state.selected_slot(), state.selected_spec()) {
        (Some(RequestSlot::Ok { .. }), Some(spec)) => {
            let mut spans = vec![
                Span::styled(spec.method.as_str(), theme::method(spec.method)),
                Span::raw("  "),
            ];
            match &state.url_edit {
                Some(edit) if state.modal.is_none() => {
                    let used = spec.method.as_str().len() + 2;
                    let width = (url_area.width as usize).saturating_sub(used);
                    spans.extend(edit_spans(edit, width));
                }
                _ => {
                    spans.extend(highlight_vars(&spec.url));
                    if !spec.query.is_empty() {
                        let full = crate::update::full_url(spec);
                        let query = &full[spec.url.len()..];
                        spans.push(Span::styled(query.to_owned(), dim()));
                    }
                }
            }
            Line::from(spans)
        }
        (Some(RequestSlot::Invalid { .. }), _) => {
            Line::styled("⚠  invalid request file (see the main pane)", theme::warn())
        }
        _ => Line::styled("select a request to see its URL", dim().italic()),
    };
    frame.render_widget(Paragraph::new(line), url_area);
}

/// The URL text with a block cursor, scrolled so the cursor stays visible.
pub(super) fn edit_spans(edit: &LineEdit, width: usize) -> Vec<Span<'static>> {
    let chars: Vec<char> = edit.text.chars().collect();
    let width = width.max(2);
    let start = (edit.cursor + 1).saturating_sub(width);
    let before: String = chars[start..edit.cursor].iter().collect();
    let at: String = chars.get(edit.cursor).map_or(" ".into(), |c| c.to_string());
    let end = (start + width).min(chars.len());
    let after: String = chars
        .get(edit.cursor + 1..end)
        .map_or(String::new(), |c| c.iter().collect());
    vec![
        Span::raw(before),
        Span::raw(at).reversed(),
        Span::raw(after),
    ]
}

pub fn render_main(state: &AppState, frame: &mut Frame, area: Rect) {
    // While the URL field has the keyboard, it is the only focused pane.
    let focused = state.focus == Focus::Main && state.modal.is_none() && state.url_edit.is_none();
    let title = match (state.selected_slot(), state.main_tab) {
        (Some(RequestSlot::Invalid { .. }), _) => " ⚠ Invalid request ",
        (None, _) => " Request ",
        (_, MainTab::Response) => " Response ",
        (_, MainTab::Request) => " Request ",
    };
    if let (Some(edit), MainTab::Request) = (&state.body_edit, state.main_tab) {
        let kind = if edit.json { "json" } else { "text" };
        let mut block = panel(true).title(format!(" Body · {kind} · editing · Esc done ").bold());
        if let Some(err) = &edit.error {
            block = block.title_bottom(Line::styled(format!(" {err} "), theme::error()));
        }
        let inner = block.inner(area);
        frame.render_widget(block, area);
        frame.render_widget(&edit.area, inner);
        return;
    }
    let block = panel(focused).title(title.bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    // The focused pane lists its own keys at the bottom.
    let content = if focused && keymap::navigating(state) {
        let pane = match state.main_tab {
            MainTab::Request => Pane::Request,
            MainTab::Response => Pane::Response,
        };
        super::pane_footer(frame, inner, &keymap::pane_hints(state, pane))
    } else {
        inner
    };
    if let (Some(RequestSlot::Ok { name, .. }), MainTab::Response) =
        (state.selected_slot(), state.main_tab)
    {
        return response::render(state, name, frame, content);
    }
    // The request view doesn't wrap, so that rows map to lines for the cursor.
    let paragraph = Paragraph::new(main_lines(state));
    let paragraph = match (state.selected_slot(), state.main_tab) {
        (Some(RequestSlot::Ok { .. }), MainTab::Request) => paragraph,
        _ => paragraph.wrap(Wrap { trim: false }),
    };
    frame.render_widget(paragraph.scroll((state.main_scroll, 0)), content);
}

/// The number of lines in the main pane, used to clamp scrolling.
pub fn main_line_count(state: &AppState) -> usize {
    match (state.selected_slot(), state.main_tab) {
        (Some(RequestSlot::Ok { name, .. }), MainTab::Response) => {
            response::line_count(state, name)
        }
        _ => main_lines(state).len(),
    }
}

fn main_lines(state: &AppState) -> Vec<Line<'static>> {
    match state.selected_slot() {
        None if state.project.is_some() => {
            vec![Line::styled(
                "This project has no requests yet.",
                dim().italic(),
            )]
        }
        None => vec![Line::styled(
            "Open a project to get started.",
            dim().italic(),
        )],
        Some(RequestSlot::Invalid { file, error, .. }) => {
            let shown = state
                .project
                .as_ref()
                .and_then(|p| file.strip_prefix(&p.dir).ok())
                .unwrap_or(file);
            let mut lines = vec![
                Line::styled(format!("Could not load {}", shown.display()), theme::warn()),
                Line::raw(""),
            ];
            lines.extend(
                error
                    .lines()
                    .map(|l| Line::styled(l.to_owned(), theme::error())),
            );
            lines
        }
        // The Response tab is rendered by `response`, a window at a time.
        Some(RequestSlot::Ok { name, spec, .. }) => {
            request_view(state, state.spec_of(name).unwrap_or(spec)).0
        }
    }
}

/// The Request tab: sections of selectable rows. Returns the lines and, for each
/// row of [`request_rows`], the index of its first line.
fn request_view(state: &AppState, spec: &RequestSpec) -> (Vec<Line<'static>>, Vec<usize>) {
    // While the URL field has the keyboard, it is the only focused pane.
    let focused = state.focus == Focus::Main && state.modal.is_none() && state.url_edit.is_none();
    let rows = request_rows(spec);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut starts = Vec::with_capacity(rows.len());
    let mut last_section: Option<&'static str> = None;

    for (i, row) in rows.iter().enumerate() {
        let selected = focused && i == state.req_cursor;
        let editing = state
            .row_edit
            .as_ref()
            .filter(|e| e.row == *row && selected);
        // A heading before each section.
        let heading = match row {
            ReqRow::Item(s, _) | ReqRow::Add(s) if *s != Section::Form => Some(s.title()),
            ReqRow::Setting(_) => Some("Settings"),
            _ => None,
        };
        if let Some(h) = heading
            && last_section != Some(h)
        {
            if !lines.is_empty() {
                lines.push(Line::raw(""));
            }
            lines.push(Line::styled(h, theme::heading()));
            last_section = Some(h);
        }
        if *row == ReqRow::BodyKind {
            if !lines.is_empty() {
                lines.push(Line::raw(""));
            }
            last_section = Some("Body");
        }
        starts.push(lines.len());

        let mut row_lines = match (row, editing) {
            (_, Some(edit)) => {
                let mut lines = vec![edit_line(edit, *row)];
                lines.extend(suggestion_lines(edit, &crate::update::suggestions(state)));
                lines
            }
            (ReqRow::Item(section, n), None) => vec![item_line(spec, *section, *n)],
            (ReqRow::Add(section), None) => {
                vec![Line::styled(format!("  + add {}", section.noun()), dim())]
            }
            (ReqRow::BodyKind, None) => {
                let kind = spec.body.as_ref().map_or("none", Body::kind);
                vec![Line::from(vec![
                    Span::styled("Body", theme::heading()),
                    Span::styled(" · ", dim()),
                    Span::raw(kind.to_owned()).bold(),
                    Span::styled("   t changes the type", dim()),
                ])]
            }
            (ReqRow::BodyText, None) => body_lines(spec),
            (ReqRow::Setting(s), None) => vec![setting_line(spec, *s)],
        };
        if selected && editing.is_none() {
            let style = if matches!(row, ReqRow::BodyText) {
                theme::selected(false)
            } else {
                theme::selected(true)
            };
            for line in &mut row_lines {
                *line = line.clone().patch_style(style);
            }
        }
        lines.extend(row_lines);
    }
    (lines, starts)
}

fn item_line(spec: &RequestSpec, section: Section, n: usize) -> Line<'static> {
    let scalar = |m: &indexmap::IndexMap<String, duta_core::model::Scalar>| {
        m.get_index(n).map(|(k, v)| (k.clone(), v.0.clone()))
    };
    let (sep, entry) = match section {
        Section::Query => (" = ", scalar(&spec.query)),
        Section::Headers => (": ", scalar(&spec.headers)),
        Section::Form => (
            " = ",
            match &spec.body {
                Some(Body::Form(f)) => scalar(f),
                _ => None,
            },
        ),
        Section::Capture => {
            let Some((var, expr)) = spec.capture.get_index(n) else {
                return Line::raw("");
            };
            return Line::from(vec![
                Span::raw("  "),
                Span::styled(var.clone(), theme::variable()),
                Span::styled(" ← ", dim()),
                Span::raw(expr.clone()),
            ]);
        }
    };
    match entry {
        Some((k, v)) => kv_line(&k, sep, &v),
        None => Line::raw(""),
    }
}

fn body_lines(spec: &RequestSpec) -> Vec<Line<'static>> {
    let text = match &spec.body {
        Some(Body::Json(v)) => serde_json::to_string_pretty(v).unwrap_or_default(),
        Some(Body::Text(t)) => t.clone(),
        _ => String::new(),
    };
    if text.trim().is_empty() {
        return vec![Line::styled("  (empty) · Enter to edit", dim().italic())];
    }
    text.lines().map(indented).collect()
}

fn setting_line(spec: &RequestSpec, s: Setting) -> Line<'static> {
    let (label, value) = match s {
        Setting::Description => ("description", spec.description.clone()),
        Setting::Timeout => ("timeout", spec.timeout_ms.map(|t| format!("{t} ms"))),
    };
    let mut spans = vec![Span::raw(format!("  {label}")), Span::styled(": ", dim())];
    match value {
        Some(v) => spans.extend(highlight_vars(&v)),
        None if s == Setting::Timeout => spans.push(Span::styled("default (30 s)", dim())),
        None => spans.push(Span::styled("none", dim())),
    }
    Line::from(spans)
}

/// The suggestion list under a header being typed: the highlighted one reversed.
fn suggestion_lines(edit: &RowEdit, options: &[&str]) -> Vec<Line<'static>> {
    if options.is_empty() {
        return vec![];
    }
    let mut lines: Vec<Line> = options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            if edit.pick == Some(i) {
                Line::from(vec![
                    Span::raw("    "),
                    Span::raw(format!(" {o} ")).reversed(),
                ])
            } else {
                Line::from(vec![
                    Span::raw("    "),
                    Span::styled(format!(" {o} "), dim()),
                ])
            }
        })
        .collect();
    lines.push(Line::styled(
        "    ↓↑ choose · Tab or Enter take",
        dim().italic(),
    ));
    lines
}

/// A row being edited: its name and value fields, the active one with a cursor.
fn edit_line(edit: &RowEdit, row: ReqRow) -> Line<'static> {
    let field = |e: &LineEdit, active: bool| -> Vec<Span<'static>> {
        if active {
            edit_spans(e, 48)
        } else {
            vec![Span::raw(e.text.clone()).underlined()]
        }
    };
    let mut spans = vec![Span::raw("  ")];
    match row {
        ReqRow::Setting(s) => {
            let label = match s {
                Setting::Description => "description",
                Setting::Timeout => "timeout (ms)",
            };
            spans.push(Span::raw(format!("{label}: ")));
            spans.extend(field(&edit.value, true));
        }
        ReqRow::Item(section, _) | ReqRow::Add(section) => {
            let sep = match section {
                Section::Headers => ": ",
                Section::Capture => " ← ",
                _ => " = ",
            };
            spans.extend(field(&edit.key, edit.field == VarField::Name));
            spans.push(Span::styled(sep, dim()));
            spans.extend(field(&edit.value, edit.field == VarField::Value));
        }
        ReqRow::BodyKind | ReqRow::BodyText => {}
    }
    if let Some(err) = &edit.error {
        spans.push(Span::styled(format!("   {err}"), theme::error()));
    }
    Line::from(spans)
}

/// Line indices where each Request tab row starts, for scrolling to the cursor.
pub fn request_row_lines(state: &AppState) -> Vec<usize> {
    match (state.selected_slot(), state.selected_spec()) {
        (Some(RequestSlot::Ok { .. }), Some(spec)) => request_view(state, spec).1,
        _ => vec![],
    }
}

fn indented(text: &str) -> Line<'static> {
    let mut spans = vec![Span::raw("  ")];
    spans.extend(highlight_vars(text));
    Line::from(spans)
}

fn kv_line(key: &str, sep: &str, value: &str) -> Line<'static> {
    let mut spans = vec![
        Span::raw(format!("  {key}")),
        Span::styled(sep.to_owned(), dim()),
    ];
    spans.extend(highlight_vars(value));
    Line::from(spans)
}

/// Splits text into spans, colouring each `{{…}}`.
fn highlight_vars(text: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        let end = start + len + 2;
        if start > 0 {
            spans.push(Span::raw(rest[..start].to_owned()));
        }
        spans.push(Span::styled(rest[start..end].to_owned(), theme::variable()));
        rest = &rest[end..];
    }
    if !rest.is_empty() {
        spans.push(Span::raw(rest.to_owned()));
    }
    spans
}
