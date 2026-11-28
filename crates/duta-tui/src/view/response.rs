//! The Response tab: the latest run of the selected request.

use duta_core::http::{Response, format_elapsed, format_size};
use duta_core::vars::value_to_string;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::json;
use super::theme::{self, dim};
use crate::state::{AppState, RunRecord, Search, find_all};

/// Bodies larger than this are shown as plain text, without pretty printing.
pub const PRETTY_LIMIT: usize = 2 * 1024 * 1024;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn spinner(state: &AppState) -> &'static str {
    SPINNER[(state.ticks % SPINNER.len() as u64) as usize]
}

/// Formats a response body for display. Called once per response, in `update`.
pub fn body_lines(resp: &Response) -> Vec<Line<'static>> {
    if resp.body.is_empty() {
        return vec![Line::styled("(empty body)", dim().italic())];
    }
    let text = match std::str::from_utf8(&resp.body) {
        Ok(t) => t,
        // A truncated body may end inside a multi-byte character.
        Err(e) if resp.truncated && e.error_len().is_none() => {
            std::str::from_utf8(&resp.body[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => {
            return vec![Line::styled(
                format!("<binary, {}>", format_size(resp.body.len())),
                dim().italic(),
            )];
        }
    };
    if resp.body.len() <= PRETTY_LIMIT
        && looks_like_json(resp, text)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
        && let Ok(pretty) = serde_json::to_string_pretty(&value)
    {
        return json::highlight(&pretty);
    }
    text.lines()
        .map(|l| Line::raw(l.trim_end_matches('\r').replace('\t', "    ")))
        .collect()
}

fn looks_like_json(resp: &Response, text: &str) -> bool {
    resp.content_type().is_some_and(|ct| ct.contains("json"))
        || matches!(text.trim_start().as_bytes().first(), Some(b'{' | b'['))
}

/// The lines above and below the body.
struct Parts<'a> {
    head: Vec<Line<'static>>,
    body: &'a [Line<'static>],
    foot: Vec<Line<'static>>,
}

fn parts<'a>(state: &'a AppState, name: &str) -> Parts<'a> {
    let mut head = Vec::new();
    let mut foot = Vec::new();
    let mut body: &[Line<'static>] = &[];

    if let Some(active) = state.runs.active.get(name) {
        head.push(Line::from(vec![
            Span::styled(format!("{} ", spinner(state)), theme::info().bold()),
            Span::raw("Sending… ").bold(),
            Span::raw(format_elapsed(state.elapsed(active))),
            Span::styled("   x cancel", dim()),
        ]));
        head.push(Line::styled(active.summary.clone(), dim()));
        head.push(Line::raw(""));
    }

    match state.runs.latest(name) {
        None if state.runs.active.contains_key(name) => {}
        None => {
            head.push(Line::styled("No response yet.", dim().italic()));
            head.push(Line::raw(""));
            head.push(Line::from(vec![
                Span::styled("Press ", dim()),
                Span::raw("Ctrl+R").bold(),
                Span::styled(format!(" to run {name}."), dim()),
            ]));
        }
        Some(record) => {
            record_head(state, record, &mut head);
            if let Ok(resp) = &record.outcome {
                body = match (&record.table, state.table_view) {
                    (Some(_), true) => &record.table_lines,
                    _ => &record.body_lines,
                };
                if resp.truncated {
                    foot.push(Line::raw(""));
                    foot.push(Line::styled(
                        format!("(body truncated at {})", format_size(resp.body.len())),
                        theme::warn(),
                    ));
                }
            }
        }
    }
    Parts { head, body, foot }
}

fn record_head(state: &AppState, record: &RunRecord, head: &mut Vec<Line<'static>>) {
    match &record.outcome {
        Ok(resp) => {
            let mut meta = vec![
                Span::styled(resp.status_line(), theme::status(resp.status)),
                Span::styled(" · ", dim()),
                Span::raw(resp.version.clone()),
                Span::styled(" · ", dim()),
                Span::raw(format_elapsed(resp.elapsed)),
                Span::styled(" · ", dim()),
                Span::raw(format_size(resp.body.len())),
            ];
            if let Some(ct) = resp.content_type() {
                meta.push(Span::styled(" · ", dim()));
                meta.push(Span::raw(ct.to_owned()));
            }
            head.push(Line::from(meta));
            head.push(Line::styled(record.summary.clone(), dim()));
            for (var, value) in &record.captured {
                head.push(Line::from(vec![
                    Span::styled("captured ", dim()),
                    Span::styled(var.clone(), theme::variable()),
                    Span::styled(" = ", dim()),
                    Span::raw(ellipsize(&value_to_string(value), 60)),
                ]));
            }
            for err in &record.capture_errors {
                head.push(Line::styled(
                    format!("capture failed: {err}"),
                    theme::warn(),
                ));
            }
            head.push(Line::raw(""));
            if state.show_headers {
                head.push(Line::styled(
                    format!("Headers ({})", resp.headers.len()),
                    theme::heading(),
                ));
                for (k, v) in &resp.headers {
                    head.push(Line::from(vec![
                        Span::raw(format!("  {k}")),
                        Span::styled(": ", dim()),
                        Span::raw(v.clone()),
                    ]));
                }
                head.push(Line::raw(""));
            }
        }
        Err(e) => {
            head.push(Line::styled("✗ Request failed", theme::error().bold()));
            head.push(Line::styled(record.summary.clone(), dim()));
            head.push(Line::raw(""));
            head.push(Line::styled(e.to_string(), theme::error()));
        }
    }
}

fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max - 1).collect();
        format!("{cut}…")
    }
}

impl<'a> Parts<'a> {
    /// The pane's lines in order: everything, or only the body when full-screen.
    fn iter(&self, zoom: bool) -> impl Iterator<Item = &Line<'static>> {
        let head: &[Line<'static>] = if zoom { &[] } else { &self.head };
        head.iter().chain(self.body.iter()).chain(self.foot.iter())
    }
}

/// The number of lines in the Response tab, used to clamp scrolling.
pub fn line_count(state: &AppState, name: &str) -> usize {
    parts(state, name).iter(state.zoom).count()
}

/// The text of every line in the pane, for search. Indices match scrolling.
pub fn line_texts(state: &AppState) -> Vec<String> {
    let Some(name) = state.selected_name() else {
        return vec![];
    };
    parts(state, name)
        .iter(state.zoom)
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

/// Full-screen body (`z`): no borders, padding or other panes, so that the
/// terminal's own mouse selection picks up only the body.
pub fn render_zoom(state: &AppState, name: &str, frame: &mut Frame, area: Rect) {
    render(state, name, frame, area);
}

/// Renders the visible window only; bodies can have hundreds of thousands of lines.
/// Search matches are highlighted. The table view doesn't wrap and scrolls
/// sideways instead.
pub fn render(state: &AppState, name: &str, frame: &mut Frame, area: Rect) {
    let p = parts(state, name);
    let start = state.main_scroll as usize;
    let search = state.search.as_ref().filter(|s| !s.query.is_empty());
    let lines: Vec<Line> = p
        .iter(state.zoom)
        .skip(start)
        .take(area.height as usize)
        .enumerate()
        .map(|(i, line)| match search {
            Some(s) => highlight(line, s, start + i),
            None => line.clone(),
        })
        .collect();
    let table = state.table_view
        && state
            .runs
            .latest(name)
            .is_some_and(|r| r.table.is_some() && r.outcome.is_ok());
    let paragraph = if table {
        Paragraph::new(lines).scroll((0, state.table_x))
    } else {
        Paragraph::new(lines).wrap(Wrap { trim: false })
    };
    frame.render_widget(paragraph, area);
}

/// `line` (number `index` in the pane) with every match of the search marked.
fn highlight(line: &Line<'static>, search: &Search, index: usize) -> Line<'static> {
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    let matches = find_all(&text, &search.query, search.case_sensitive());
    if matches.is_empty() {
        return line.clone();
    }
    let mut spans = Vec::new();
    let mut offset = 0; // character offset of the current span
    for span in &line.spans {
        let chars: Vec<char> = span.content.chars().collect();
        let end = offset + chars.len();
        let mut cut = offset;
        for &(m_start, m_end) in &matches {
            let (a, b) = (m_start.max(offset), m_end.min(end));
            if a >= b {
                continue;
            }
            if a > cut {
                spans.push(Span::styled(
                    chars[cut - offset..a - offset].iter().collect::<String>(),
                    span.style,
                ));
            }
            let current = search.current == Some((index, m_start));
            spans.push(Span::styled(
                chars[a - offset..b - offset].iter().collect::<String>(),
                theme::search_match(current),
            ));
            cut = b;
        }
        if cut < end {
            spans.push(Span::styled(
                chars[cut - offset..].iter().collect::<String>(),
                span.style,
            ));
        }
        offset = end;
    }
    Line::from(spans)
}
