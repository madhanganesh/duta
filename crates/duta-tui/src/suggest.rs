//! Suggestions while typing a header in the request view: header names, and
//! well-known values for some of them.

use crate::state::{ReqRow, RowEdit, Section, VarField};

/// Most suggestions shown at once.
pub const MAX: usize = 6;

/// Common request headers.
const HEADERS: &[&str] = &[
    "Accept",
    "Accept-Charset",
    "Accept-Encoding",
    "Accept-Language",
    "Authorization",
    "Cache-Control",
    "Connection",
    "Content-Disposition",
    "Content-Encoding",
    "Content-Language",
    "Content-Type",
    "Cookie",
    "DNT",
    "Expect",
    "Forwarded",
    "From",
    "Idempotency-Key",
    "If-Match",
    "If-Modified-Since",
    "If-None-Match",
    "If-Range",
    "If-Unmodified-Since",
    "Origin",
    "Pragma",
    "Prefer",
    "Range",
    "Referer",
    "TE",
    "Traceparent",
    "Upgrade",
    "User-Agent",
    "Via",
    "X-API-Key",
    "X-Correlation-ID",
    "X-CSRF-Token",
    "X-Forwarded-For",
    "X-Forwarded-Host",
    "X-Forwarded-Proto",
    "X-Request-ID",
    "X-Requested-With",
];

/// Well-known values, by header name (lower case).
fn values_for(header: &str) -> &'static [&'static str] {
    match header.to_ascii_lowercase().as_str() {
        "content-type" => &[
            "application/json",
            "application/x-www-form-urlencoded",
            "multipart/form-data",
            "text/plain",
            "application/xml",
            "text/html",
        ],
        "accept" => &[
            "application/json",
            "*/*",
            "text/plain",
            "application/xml",
            "text/html",
        ],
        "authorization" => &["Bearer {{token}}", "Basic {{basic_credentials}}"],
        "cache-control" => &["no-cache", "no-store", "max-age=0"],
        "accept-encoding" => &["gzip, deflate, br", "identity"],
        "accept-language" => &["en-US,en;q=0.9"],
        "connection" => &["keep-alive", "close"],
        "prefer" => &["return=representation", "return=minimal"],
        "x-requested-with" => &["XMLHttpRequest"],
        _ => &[],
    }
}

/// Candidates matching `typed`: those starting with it first, then those
/// containing it (case-insensitive). What is already typed in full is left out.
fn matching(candidates: &[&'static str], typed: &str) -> Vec<&'static str> {
    let t = typed.trim().to_ascii_lowercase();
    let (mut prefix, mut contains): (Vec<_>, Vec<_>) = (Vec::new(), Vec::new());
    for c in candidates {
        let lc = c.to_ascii_lowercase();
        if lc == t {
            continue;
        }
        if lc.starts_with(&t) {
            prefix.push(*c);
        } else if !t.is_empty() && lc.contains(&t) {
            contains.push(*c);
        }
    }
    prefix.extend(contains);
    prefix.truncate(MAX);
    prefix
}

/// Suggestions for the field being edited, or none. Header names need at least
/// one typed character and leave out headers the request already has
/// (`existing`, other than the one being edited); values are offered for
/// known headers, all of them while the field is empty.
pub fn for_row(edit: &RowEdit, existing: &[String]) -> Vec<&'static str> {
    let headers = matches!(
        edit.row,
        ReqRow::Item(Section::Headers, _) | ReqRow::Add(Section::Headers)
    );
    if !headers {
        return vec![];
    }
    match edit.field {
        VarField::Name => {
            if edit.key.text.trim().is_empty() {
                return vec![];
            }
            let free: Vec<&'static str> = HEADERS
                .iter()
                .copied()
                .filter(|h| !existing.iter().any(|e| e.eq_ignore_ascii_case(h)))
                .collect();
            matching(&free, &edit.key.text)
        }
        VarField::Value => matching(values_for(edit.key.text.trim()), &edit.value.text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::LineEdit;

    fn edit(field: VarField, key: &str, value: &str) -> RowEdit {
        RowEdit {
            row: ReqRow::Add(Section::Headers),
            key: LineEdit::new(key),
            value: LineEdit::new(value),
            field,
            error: None,
            pick: None,
        }
    }

    #[test]
    fn names_by_prefix_then_substring() {
        let got = for_row(&edit(VarField::Name, "co", ""), &[]);
        assert_eq!(
            got,
            [
                "Connection",
                "Content-Disposition",
                "Content-Encoding",
                "Content-Language",
                "Content-Type",
                "Cookie"
            ]
        );
        // Substring matches follow prefix matches.
        let got = for_row(&edit(VarField::Name, "type", ""), &[]);
        assert_eq!(got, ["Content-Type"]);
        let got = for_row(&edit(VarField::Name, "auth", ""), &[]);
        assert_eq!(got, ["Authorization"]);
    }

    #[test]
    fn existing_headers_and_exact_matches_are_left_out() {
        let got = for_row(
            &edit(VarField::Name, "accept", ""),
            &["Accept-Encoding".into()],
        );
        assert_eq!(
            got,
            ["Accept-Charset", "Accept-Language"],
            "Accept itself is typed out in full"
        );
        assert!(for_row(&edit(VarField::Name, "", ""), &[]).is_empty());
    }

    #[test]
    fn values_for_known_headers() {
        let got = for_row(&edit(VarField::Value, "content-type", ""), &[]);
        assert_eq!(got.len(), 6);
        assert_eq!(got[0], "application/json");
        let got = for_row(&edit(VarField::Value, "Authorization", "be"), &[]);
        assert_eq!(got, ["Bearer {{token}}"]);
        assert!(for_row(&edit(VarField::Value, "X-Team", ""), &[]).is_empty());
    }

    #[test]
    fn only_for_headers() {
        let mut e = edit(VarField::Name, "co", "");
        e.row = ReqRow::Add(Section::Query);
        assert!(for_row(&e, &[]).is_empty());
    }
}
