//! Table view of a JSON response (`t`).
//!
//! - An array of objects: one row per item, one column per key (in first-seen
//!   order), plus a `#` column.
//! - An array of other values: `#` and `value`.
//! - An object that holds an array of objects (`{"data": [...], "meta": …}`): the
//!   first such array, with a caption naming it.
//! - Any other object: `key` and `value` rows.
//!
//! Nested values are shown as compact JSON.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::theme::{self, dim};

/// Widest a column gets; longer cells end in `…`.
const MAX_COL: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Which part of the body is shown, when it isn't the whole body.
    pub caption: Option<String>,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Str,
    Num,
    Lit,
    Null,
    Nested,
    Missing,
}

fn cell(v: Option<&Value>) -> Cell {
    let (text, kind) = match v {
        None => (String::new(), Kind::Missing),
        Some(Value::Null) => ("null".into(), Kind::Null),
        Some(Value::Bool(b)) => (b.to_string(), Kind::Lit),
        Some(Value::Number(n)) => (n.to_string(), Kind::Num),
        Some(Value::String(s)) => (s.replace(['\n', '\r', '\t'], " "), Kind::Str),
        Some(other) => (other.to_string(), Kind::Nested),
    };
    Cell { text, kind }
}

fn is_object_array(v: &Value) -> bool {
    matches!(v, Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_object))
}

impl Table {
    /// A table for `value`, or `None` for a scalar.
    pub fn from_json(value: &Value) -> Option<Table> {
        match value {
            Value::Array(items) if is_object_array(value) => Some(Self::objects(items, None)),
            Value::Array(items) => Some(Table {
                caption: None,
                headers: vec!["#".into(), "value".into()],
                rows: items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| vec![index(i), cell(Some(v))])
                    .collect(),
            }),
            Value::Object(map) => {
                if let Some((key, Value::Array(items))) =
                    map.iter().find(|(_, v)| is_object_array(v))
                {
                    return Some(Self::objects(items, Some(format!(".{key}"))));
                }
                Some(Table {
                    caption: None,
                    headers: vec!["key".into(), "value".into()],
                    rows: map
                        .iter()
                        .map(|(k, v)| {
                            vec![
                                Cell {
                                    text: k.clone(),
                                    kind: Kind::Str,
                                },
                                cell(Some(v)),
                            ]
                        })
                        .collect(),
                })
            }
            _ => None,
        }
    }

    fn objects(items: &[Value], path: Option<String>) -> Table {
        let mut keys: Vec<String> = Vec::new();
        for item in items {
            if let Value::Object(map) = item {
                for k in map.keys() {
                    if !keys.contains(k) {
                        keys.push(k.clone());
                    }
                }
            }
        }
        let rows = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let mut row = vec![index(i)];
                row.extend(keys.iter().map(|k| cell(item.get(k))));
                row
            })
            .collect();
        let mut headers = vec!["#".to_string()];
        headers.extend(keys);
        Table {
            caption: path.map(|p| format!("{p} · {} rows", items.len())),
            headers,
            rows,
        }
    }

    /// The table as tab-separated values, for pasting into a spreadsheet.
    pub fn tsv(&self) -> String {
        let mut out = self.headers.join("\t");
        for row in &self.rows {
            out.push('\n');
            let cells: Vec<&str> = row.iter().map(|c| c.text.as_str()).collect();
            out.push_str(&cells.join("\t"));
        }
        out
    }

    /// Rendered lines: an optional caption, the header, a rule and the rows.
    pub fn lines(&self) -> Vec<Line<'static>> {
        let widths: Vec<usize> = (0..self.headers.len())
            .map(|c| {
                let head = self.headers[c].chars().count();
                let cells = self.rows.iter().map(|r| r[c].text.chars().count());
                cells.chain([head]).max().unwrap_or(0).min(MAX_COL)
            })
            .collect();
        let mut lines = Vec::with_capacity(self.rows.len() + 3);
        if let Some(caption) = &self.caption {
            lines.push(Line::styled(caption.clone(), dim().italic()));
        }
        lines.push(Line::from(
            self.headers
                .iter()
                .zip(&widths)
                .map(|(h, w)| Span::styled(pad(h, *w), theme::heading()))
                .collect::<Vec<_>>(),
        ));
        lines.push(Line::styled(
            widths
                .iter()
                .map(|w| "─".repeat(*w))
                .collect::<Vec<_>>()
                .join("  "),
            dim(),
        ));
        for row in &self.rows {
            lines.push(Line::from(
                row.iter()
                    .zip(&widths)
                    .map(|(c, w)| Span::styled(pad(&c.text, *w), style(c.kind)))
                    .collect::<Vec<_>>(),
            ));
        }
        lines
    }
}

fn index(i: usize) -> Cell {
    Cell {
        text: i.to_string(),
        kind: Kind::Missing,
    }
}

fn style(kind: Kind) -> Style {
    match kind {
        Kind::Str => Style::new(),
        Kind::Num => theme::json_number(),
        Kind::Lit => theme::json_literal(),
        Kind::Null | Kind::Missing => dim(),
        Kind::Nested => theme::json_key(),
    }
}

/// `text` cut or padded to `width`, plus two spaces between columns.
fn pad(text: &str, width: usize) -> String {
    let n = text.chars().count();
    if n > width {
        let cut: String = text.chars().take(width.saturating_sub(1)).collect();
        format!("{cut}…  ")
    } else {
        format!("{text}{}  ", " ".repeat(width - n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn array_of_objects_with_uneven_keys() {
        let t = Table::from_json(&json!([
            {"id": 1, "title": "milk", "done": false},
            {"id": 22, "title": "bread", "tags": ["a"]}
        ]))
        .unwrap();
        assert_eq!(t.headers, ["#", "id", "title", "done", "tags"]);
        assert_eq!(
            text(&t.lines()),
            [
                "#  id  title  done   tags",
                "─  ──  ─────  ─────  ─────",
                "0  1   milk   false",
                "1  22  bread         [\"a\"]",
            ]
        );
        assert_eq!(
            t.tsv(),
            "#\tid\ttitle\tdone\ttags\n0\t1\tmilk\tfalse\t\n1\t22\tbread\t\t[\"a\"]"
        );
    }

    #[test]
    fn object_wrapping_a_list_shows_the_list() {
        let t = Table::from_json(&json!({"meta": {"page": 1}, "data": [{"id": 1}]})).unwrap();
        assert_eq!(t.caption.as_deref(), Some(".data · 1 rows"));
        assert_eq!(t.headers, ["#", "id"]);
    }

    #[test]
    fn plain_object_is_key_value() {
        let t = Table::from_json(&json!({"id": 1, "geo": {"lat": "1"}, "x": null})).unwrap();
        assert_eq!(t.headers, ["key", "value"]);
        assert_eq!(
            text(&t.lines())[2..],
            ["id   1", "geo  {\"lat\":\"1\"}", "x    null"]
        );
    }

    #[test]
    fn scalars_and_long_cells() {
        assert!(Table::from_json(&json!(42)).is_none());
        let t = Table::from_json(&json!(["x".repeat(60)])).unwrap();
        let row = &text(&t.lines())[2];
        assert!(row.ends_with('…'), "{row}");
        assert_eq!(row.chars().count(), 3 + MAX_COL);
    }
}
