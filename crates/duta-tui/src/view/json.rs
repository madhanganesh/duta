//! A small JSON highlighter for pretty-printed text. It works line by line, which
//! is enough for `serde_json::to_string_pretty` output, where strings never span
//! lines.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::theme;

pub fn highlight(pretty: &str) -> Vec<Line<'static>> {
    pretty.lines().map(highlight_line).collect()
}

fn highlight_line(line: &str) -> Line<'static> {
    let bytes = line.as_bytes();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut i = 0;
    let push = |spans: &mut Vec<Span<'static>>, text: &str, style: Style| {
        spans.push(Span::styled(text.to_owned(), style));
    };
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'"' => {
                let end = string_end(bytes, i);
                let rest = line[end..].trim_start();
                let style = if rest.starts_with(':') {
                    theme::json_key()
                } else {
                    theme::json_string()
                };
                push(&mut spans, &line[i..end], style);
                i = end;
            }
            b'-' | b'0'..=b'9' => {
                let end = scan(bytes, i, |c| {
                    c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-')
                });
                push(&mut spans, &line[i..end], theme::json_number());
                i = end;
            }
            b't' | b'f' | b'n' => {
                let end = scan(bytes, i, |c| c.is_ascii_alphabetic());
                push(&mut spans, &line[i..end], theme::json_literal());
                i = end;
            }
            b'{' | b'}' | b'[' | b']' | b',' | b':' => {
                push(&mut spans, &line[i..i + 1], theme::json_punct());
                i += 1;
            }
            _ => {
                // Whitespace or anything unexpected: one character plus any spaces.
                let width = line[i..].chars().next().map_or(1, char::len_utf8);
                let end = scan(bytes, i + width, |c| c == b' ');
                spans.push(Span::raw(line[i..end].to_owned()));
                i = end;
            }
        }
    }
    Line::from(spans)
}

/// The index just past the closing quote of the string starting at `start`.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn scan(bytes: &[u8], start: usize, keep: impl Fn(u8) -> bool) -> usize {
    let mut i = start;
    while i < bytes.len() && keep(bytes[i]) {
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &Line) -> Vec<String> {
        line.spans.iter().map(|s| s.content.to_string()).collect()
    }

    #[test]
    fn tokenizes_a_pretty_line() {
        let lines = highlight("  \"title\": \"a \\\"b\\\" c\",\n  \"n\": -1.5e3,\n  \"ok\": true");
        assert_eq!(
            texts(&lines[0]),
            ["  ", "\"title\"", ":", " ", "\"a \\\"b\\\" c\"", ","]
        );
        assert_eq!(lines[0].spans[1].style, theme::json_key());
        assert_eq!(lines[0].spans[4].style, theme::json_string());
        assert_eq!(texts(&lines[1])[4], "-1.5e3");
        assert_eq!(lines[2].spans.last().unwrap().style, theme::json_literal());
    }

    #[test]
    fn keeps_all_text_including_unicode() {
        let src = "{\n  \"name\": \"Zoë ☕\",\n  \"list\": [\n    null\n  ]\n}";
        let rebuilt: Vec<String> = highlight(src).iter().map(|l| texts(l).concat()).collect();
        assert_eq!(rebuilt.join("\n"), src);
    }
}
