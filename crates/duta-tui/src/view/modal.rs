//! Modals: pickers, name prompts, the Variables panel and help.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Paragraph, Wrap};

use super::theme::{self, dim, panel};
use crate::keymap;
use duta_core::vars::{EffectiveVar, Layer, MASK};

use duta_core::model::Method;

use crate::state::{
    AppState, FormField, Input, InputPurpose, LineEdit, Modal, Picker, PickerKind, PickerRow,
    ProjectField, ProjectForm, RequestForm, VarField, VarsModal,
};

/// Most rows a picker shows at once.
const PICKER_ROWS: u16 = 12;

pub fn render(state: &AppState, modal: &Modal, frame: &mut Frame, area: Rect) {
    match modal {
        Modal::Picker(p) => picker(p, frame, area),
        Modal::Input(i) => input(state, i, frame, area),
        Modal::Variables(v) => variables(state, v, frame, area),
        Modal::RequestForm(f) => request_form(state, f, frame, area),
        Modal::ProjectForm(f) => project_form(state, f, frame, area),
        Modal::ConfirmQuit { names } => confirm_quit(names, frame, area),
        Modal::ConfirmDelete { name, file } => confirm_delete(state, name, file, frame, area),
        Modal::Help { scroll } => help(*scroll, frame, area),
    }
}

/// A `width × height` rectangle centred in `area`, shrunk to fit.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn cursor() -> Span<'static> {
    Span::raw("▏").slow_blink()
}

fn picker(p: &Picker, frame: &mut Frame, area: Rect) {
    let rows = p.rows();
    let list_height = (rows.len() as u16).clamp(1, PICKER_ROWS);
    let rect = centered(area, 56, list_height + 4);
    let title = match p.kind {
        PickerKind::Project => " Projects ",
        PickerKind::Env => " Environments ",
    };
    let block = panel(true).title(title.bold());
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);

    let [filter_area, _, list_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);
    let filter = if p.filter.is_empty() {
        Line::from(vec![
            Span::raw("› "),
            cursor(),
            Span::styled("type to filter", dim().italic()),
        ])
    } else {
        Line::from(vec![Span::raw("› "), Span::raw(p.filter.clone()), cursor()])
    };
    frame.render_widget(Paragraph::new(filter), filter_area);

    if rows.is_empty() {
        let what = match p.kind {
            PickerKind::Project => "No projects yet",
            PickerKind::Env => "No environments yet",
        };
        let line = Line::from(vec![
            Span::styled(format!("{what}. "), dim().italic()),
            Span::raw("Ctrl+N").bold(),
            Span::styled(" to create one.", dim().italic()),
        ]);
        frame.render_widget(Paragraph::new(line), list_area);
        return;
    }

    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| match row {
            PickerRow::Item(name) => {
                let mark = if p.current.as_deref() == Some(name) {
                    "● "
                } else {
                    "  "
                };
                ListItem::new(Line::from(vec![
                    Span::styled(mark, theme::ok()),
                    Span::raw(name.clone()),
                ]))
            }
            PickerRow::Create(name) => {
                ListItem::new(Line::styled(format!("+ Create \"{name}\""), theme::ok()))
            }
        })
        .collect();
    let list = List::new(items).highlight_style(theme::selected(true));
    let mut list_state = ListState::default().with_selected(Some(p.selected));
    frame.render_stateful_widget(list, list_area, &mut list_state);
}

fn input(state: &AppState, i: &Input, frame: &mut Frame, area: Rect) {
    let (title, context) = match i.purpose {
        InputPurpose::NewEnv => (
            " New environment ",
            format!(
                "In project {}",
                state.project.as_ref().map_or("—", |p| p.display_name())
            ),
        ),
    };
    let rect = centered(area, 56, 8);
    let block = panel(true).title(title.bold());
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled("Name: ", dim()),
            Span::raw(i.value.clone()),
            cursor(),
        ]),
        match &i.error {
            Some(e) => Line::styled(e.clone(), theme::error()),
            None => Line::styled("letters, digits, '_' and '-'", dim().italic()),
        },
        Line::raw(""),
        Line::styled(context, dim()),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        rect,
    );
}

fn project_form(state: &AppState, f: &ProjectForm, frame: &mut Frame, area: Rect) {
    let rect = centered(area, 76, 9);
    let block = panel(true).title(" New project ".bold());
    frame.render_widget(Clear, rect);
    let row =
        |label: &'static str, edit: &LineEdit, field: ProjectField, placeholder: &'static str| {
            let active = f.field == field;
            let style = if active {
                theme::variable().bold()
            } else {
                dim()
            };
            let mut spans = vec![Span::styled(format!("{label:<13}"), style)];
            if active {
                spans.extend(super::request::edit_spans(edit, 58));
            } else if edit.text.is_empty() {
                spans.push(Span::styled(placeholder, dim().italic()));
            } else {
                spans.push(Span::raw(edit.text.clone()));
            }
            Line::from(spans)
        };
    let importing = !f.import.text.trim().is_empty();
    let note = match (&f.error, f.field) {
        (Some(e), _) => Line::styled(e.clone(), theme::error()),
        (None, ProjectField::Import) => Line::styled(
            "Postman collection, OpenAPI / Swagger spec (JSON or YAML), or a folder",
            dim().italic(),
        ),
        (None, ProjectField::Name) if importing => Line::styled(
            "Leave the name empty to use the collection's name",
            dim().italic(),
        ),
        (None, ProjectField::Name) => Line::styled(
            "letters, digits, '_' and '-' · Tab: import Postman / OpenAPI",
            dim().italic(),
        ),
    };
    let lines = vec![
        row(
            "Name",
            &f.name,
            ProjectField::Name,
            "(from the collection, when importing)",
        ),
        row(
            "Import from",
            &f.import,
            ProjectField::Import,
            "optional: Postman export or OpenAPI spec",
        ),
        Line::raw(""),
        note,
        Line::styled(
            format!("Created in {}", state.workspace.root.display()),
            dim(),
        ),
    ];
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        rect,
    );
}

fn confirm_delete(
    state: &AppState,
    name: &str,
    file: &std::path::Path,
    frame: &mut Frame,
    area: Rect,
) {
    let shown = state
        .project
        .as_ref()
        .and_then(|p| file.strip_prefix(&p.dir).ok())
        .unwrap_or(file);
    let rect = centered(area, 56, 7);
    let block = panel(true).title(" Delete request ".bold());
    frame.render_widget(Clear, rect);
    let choice = |key: &'static str, text: &'static str| {
        Line::from(vec![
            Span::raw(format!(" {key:<4}")).bold(),
            Span::raw(text),
        ])
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::raw("Delete "),
                Span::raw(name.to_owned()).bold(),
                Span::raw("? This removes "),
                Span::raw(shown.display().to_string()),
                Span::raw("."),
            ]),
            Line::raw(""),
            choice("y", "delete"),
            choice("n", "keep it"),
        ])
        .block(block)
        .wrap(Wrap { trim: false }),
        rect,
    );
}

fn confirm_quit(names: &[String], frame: &mut Frame, area: Rect) {
    let list = match names {
        [one] => format!("{one} has unsaved changes."),
        [rest @ .., last] => format!("{} and {last} have unsaved changes.", rest.join(", ")),
        [] => String::new(),
    };
    let rect = centered(area, 56, 8);
    let block = panel(true).title(" Unsaved changes ".bold());
    frame.render_widget(Clear, rect);
    let choice = |key: &'static str, text: &'static str| {
        Line::from(vec![
            Span::raw(format!(" {key:<4}")).bold(),
            Span::raw(text),
        ])
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::raw(list),
            Line::raw(""),
            choice("s", "save all and quit"),
            choice("d", "discard and quit"),
            choice("Esc", "go back"),
        ])
        .block(block)
        .wrap(Wrap { trim: false }),
        rect,
    );
}

fn request_form(state: &AppState, f: &RequestForm, frame: &mut Frame, area: Rect) {
    let title = match (&f.original, &f.copy_of) {
        (None, Some(source)) => format!(" Duplicate {source} "),
        (None, None) => " New request ".to_string(),
        (Some(name), _) => format!(" Edit {name} "),
    };
    let rect = centered(area, 72, if f.curl.is_some() { 10 } else { 9 });
    let block = panel(true).title(title.bold());
    frame.render_widget(Clear, rect);
    let label = |text: &'static str, field: FormField| {
        let style = if f.field == field {
            theme::variable().bold()
        } else {
            dim()
        };
        Span::styled(format!("{text:<8}"), style)
    };
    let text_field = |edit: &LineEdit, field: FormField| -> Vec<Span<'static>> {
        if f.field == field {
            super::request::edit_spans(edit, 58)
        } else {
            vec![Span::raw(edit.text.clone())]
        }
    };

    let mut name = vec![label("Name", FormField::Name)];
    name.extend(text_field(&f.name, FormField::Name));
    let methods: Vec<Span> = Method::ALL
        .iter()
        .flat_map(|m| {
            let style = if *m == f.method {
                theme::method(*m).reversed()
            } else {
                dim()
            };
            [
                Span::styled(format!(" {} ", m.as_str()), style),
                Span::raw(" "),
            ]
        })
        .collect();
    let mut method = vec![label("Method", FormField::Method)];
    method.extend(methods);
    let mut url = vec![label("URL", FormField::Url)];
    url.extend(text_field(&f.url, FormField::Url));

    let note = match (&f.error, f.field) {
        (Some(e), _) => Line::styled(e.clone(), theme::error()),
        (None, FormField::Method) => Line::styled(
            "←/→ or a letter (g, p, d, h, o) picks the method",
            dim().italic(),
        ),
        (None, _) => Line::styled("Tab / ↑↓ move between fields · Enter saves", dim().italic()),
    };
    // What a pasted cURL brought in, and what it couldn't.
    let curl_lines: Vec<Line> = match &f.curl {
        None if f.copy_of.is_some() => vec![Line::styled(
            "Headers, body and captures are copied too",
            dim().italic(),
        )],
        None => vec![Line::styled(
            "Tip: paste a curl command to fill this in",
            dim().italic(),
        )],
        Some(c) => {
            let mut parts = vec![match c.spec.headers.len() {
                1 => "1 header".to_string(),
                n => format!("{n} headers"),
            }];
            if let Some(body) = &c.spec.body {
                parts.push(format!("{} body", body.kind()));
            }
            if let Some(ms) = c.spec.timeout_ms {
                parts.push(format!("timeout {ms} ms"));
            }
            let mut lines = vec![Line::styled(
                format!("From cURL: {}", parts.join(" · ")),
                theme::ok(),
            )];
            lines.push(match c.notes.as_slice() {
                [] => Line::raw(""),
                [one] => Line::styled(one.clone(), theme::warn()),
                [first, rest @ ..] => {
                    Line::styled(format!("{first} (+{} more)", rest.len()), theme::warn())
                }
            });
            lines
        }
    };
    let target = f.name.text.trim();
    let target = if target.is_empty() { "<name>" } else { target };
    let context = match &f.original {
        None => format!(
            "Saved as requests/{target}.yaml in {}",
            state.project.as_ref().map_or("—", |p| p.display_name())
        ),
        Some(orig) if orig != target => format!("Renames requests/{orig}.yaml to {target}.yaml"),
        Some(_) => "Method and URL changes are unsaved until s (save)".into(),
    };
    let lines = vec![
        Line::from(name),
        Line::from(method),
        Line::from(url),
        Line::raw(""),
    ];
    let mut lines = lines;
    lines.extend(curl_lines);
    lines.push(note);
    lines.push(Line::styled(context, dim()));
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}

/// Most variable rows shown at once.
const VAR_ROWS: u16 = 16;

fn variables(state: &AppState, v: &VarsModal, frame: &mut Frame, area: Rect) {
    let list_height = (v.rows.len() as u16).clamp(1, VAR_ROWS);
    // A blank line and three edit lines below the list while editing.
    let edit_height = if v.edit.is_some() { 4 } else { 0 };
    let rect = centered(area, 84, list_height + edit_height + 2);
    let env = state.env.as_deref().unwrap_or("no env");
    let block = panel(true)
        .title(format!(" Variables · {env} ").bold())
        .title_bottom(Line::styled(
            format!(" saved to envs/{env}.yaml · secrets to {env}.secret.yaml "),
            dim(),
        ));
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);

    let [list_area, edit_area] = Layout::vertical([
        Constraint::Length(list_height),
        Constraint::Length(edit_height),
    ])
    .areas(inner);
    // Skip the blank line between the list and the edit fields.
    let edit_area = Rect {
        y: edit_area.y.saturating_add(1),
        height: edit_area.height.saturating_sub(1),
        ..edit_area
    };

    if v.rows.is_empty() {
        let line = Line::from(vec![
            Span::styled("No variables yet. ", dim().italic()),
            Span::raw("a").bold(),
            Span::styled(" to add one.", dim().italic()),
        ]);
        frame.render_widget(Paragraph::new(line), list_area);
    } else {
        let name_w = v
            .rows
            .iter()
            .map(|r| r.name.chars().count())
            .max()
            .unwrap_or(0)
            .clamp(8, 24);
        let value_w = (inner.width as usize).saturating_sub(name_w + 12).max(8);
        let items: Vec<ListItem> = v
            .rows
            .iter()
            .map(|r| ListItem::new(var_line(r, name_w, value_w)))
            .collect();
        let focused = v.edit.is_none();
        let list = List::new(items).highlight_style(theme::selected(focused));
        let mut list_state = ListState::default().with_selected(Some(v.selected));
        frame.render_stateful_widget(list, list_area, &mut list_state);
    }

    if let Some(edit) = &v.edit {
        let secret = v
            .rows
            .iter()
            .any(|r| r.name == edit.name.trim() && r.secret);
        let value = if secret {
            "•".repeat(edit.value.chars().count())
        } else {
            edit.value.clone()
        };
        let field = |label: &'static str, text: String, active: bool| {
            let mut spans = vec![Span::styled(label, dim()), Span::raw(text)];
            if active {
                spans.push(cursor());
            }
            Line::from(spans)
        };
        let mut lines = Vec::new();
        if edit.new {
            lines.push(field(
                "Name:  ",
                edit.name.clone(),
                edit.field == VarField::Name,
            ));
        } else {
            lines.push(Line::from(vec![
                Span::styled("Set ", dim()),
                Span::styled(edit.name.clone(), theme::variable()),
            ]));
        }
        lines.push(field("Value: ", value, edit.field == VarField::Value));
        lines.push(match &edit.error {
            Some(e) => Line::styled(e.clone(), theme::error()),
            None if edit.new => Line::styled(
                "Tab switches field · Enter saves to the env file",
                dim().italic(),
            ),
            None => Line::styled("Enter saves to the env file · Esc cancels", dim().italic()),
        });
        frame.render_widget(Paragraph::new(lines), edit_area);
    }
}

fn var_line(r: &EffectiveVar, name_w: usize, value_w: usize) -> Line<'static> {
    let name = format!("{:<name_w$}  ", ellipsize(&r.name, name_w));
    let (value, value_style) = if r.missing {
        ("missing".to_string(), theme::error())
    } else if r.secret {
        (MASK.to_string(), dim())
    } else {
        (ellipsize(&r.display, value_w), ratatui::style::Style::new())
    };
    let source = match r.layer {
        Some(Layer::Runtime) => Span::styled("captured", theme::ok()),
        Some(l) => Span::styled(l.label(), dim()),
        None if r.secret => Span::styled("secret", theme::warn()),
        None => Span::styled("—", dim()),
    };
    Line::from(vec![
        Span::styled(name, theme::variable()),
        Span::styled(format!("{value:<value_w$}  "), value_style),
        source,
    ])
}

fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

fn help_column(sections: Vec<keymap::HelpSection>) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (ctx, rows) in sections {
        if rows.is_empty() {
            continue;
        }
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        lines.push(Line::styled(ctx.title(), theme::heading()));
        for (keys, help) in rows {
            // Long key lists get a line of their own.
            if keys.chars().count() > 12 {
                lines.push(Line::from(Span::raw(format!("  {keys}")).bold()));
                lines.push(Line::raw(format!("  {:13}{help}", "")));
            } else {
                lines.push(Line::from(vec![
                    Span::raw(format!("  {keys:<13}")).bold(),
                    Span::raw(help),
                ]));
            }
        }
    }
    lines
}

/// Height of the taller Help column, used to clamp scrolling.
pub fn help_line_count() -> usize {
    keymap::help_columns()
        .map(|c| help_column(c).len())
        .into_iter()
        .max()
        .unwrap_or(0)
}

fn help(scroll: u16, frame: &mut Frame, area: Rect) {
    let [left, right] = keymap::help_columns().map(help_column);
    let height = left.len().max(right.len()) as u16 + 2;
    let rect = centered(area, 100, height);
    let block = panel(true)
        .title(" Keys ".bold())
        .title_bottom(" j/k scroll · Esc close ");
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    let [l, r] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(inner);
    frame.render_widget(Paragraph::new(left).scroll((scroll, 0)), l);
    frame.render_widget(Paragraph::new(right).scroll((scroll, 0)), r);
}
