//! Capture rules: extract values from a response into runtime variables.

use indexmap::IndexMap;
use serde_json::Value;
use serde_json_path::JsonPath;

use crate::error::CaptureError;
use crate::http::Response;

#[derive(Debug, Clone)]
pub enum CaptureExpr {
    /// `$.access_token`: an RFC 9535 JSONPath into the response body.
    JsonPath(JsonPath),
    /// `header:X-Request-Id`
    Header(String),
    /// `status`
    Status,
}

pub fn parse_capture(expr: &str) -> Result<CaptureExpr, CaptureError> {
    let expr = expr.trim();
    if expr.starts_with('$') {
        JsonPath::parse(expr)
            .map(CaptureExpr::JsonPath)
            .map_err(|e| CaptureError::InvalidJsonPath {
                expr: expr.into(),
                message: e.to_string(),
            })
    } else if let Some(name) = expr.strip_prefix("header:") {
        let name = name.trim();
        if name.is_empty() {
            Err(CaptureError::InvalidExpr(expr.into()))
        } else {
            Ok(CaptureExpr::Header(name.into()))
        }
    } else if expr == "status" {
        Ok(CaptureExpr::Status)
    } else {
        Err(CaptureError::InvalidExpr(expr.into()))
    }
}

/// The result of applying a request's capture rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptureOutcome {
    pub values: Vec<(String, Value)>,
    pub errors: Vec<CaptureError>,
}

/// Applies `rules` (variable → expression) to a response. Callers decide whether
/// the status allows it; duta applies captures only for 2xx responses. Each rule
/// succeeds or fails on its own.
pub fn apply(rules: &IndexMap<String, String>, resp: &Response) -> CaptureOutcome {
    let mut out = CaptureOutcome::default();
    let mut body: Option<Option<Value>> = None; // parsed lazily, once
    for (var, expr) in rules {
        let result = match parse_capture(expr) {
            Err(e) => Err(e),
            Ok(CaptureExpr::Status) => Ok(Value::from(resp.status)),
            Ok(CaptureExpr::Header(name)) => resp
                .header(&name)
                .map(|v| Value::String(v.to_owned()))
                .ok_or_else(|| CaptureError::NoHeader {
                    var: var.clone(),
                    header: name,
                }),
            Ok(CaptureExpr::JsonPath(path)) => match body.get_or_insert_with(|| resp.json()) {
                None => Err(CaptureError::NotJson { var: var.clone() }),
                Some(json) => {
                    let nodes = path.query(json).all();
                    match nodes.as_slice() {
                        [one] => Ok((*one).clone()),
                        [] => Err(CaptureError::NoMatch {
                            var: var.clone(),
                            expr: expr.clone(),
                        }),
                        many => Err(CaptureError::Ambiguous {
                            var: var.clone(),
                            expr: expr.clone(),
                            count: many.len(),
                        }),
                    }
                }
            },
        };
        match result {
            Ok(v) => out.values.push((var.clone(), v)),
            Err(e) => out.errors.push(e),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_kind() {
        assert!(matches!(
            parse_capture("$.access_token"),
            Ok(CaptureExpr::JsonPath(_))
        ));
        assert!(matches!(
            parse_capture("$[0].id"),
            Ok(CaptureExpr::JsonPath(_))
        ));
        assert!(matches!(parse_capture("header: X-Id"), Ok(CaptureExpr::Header(h)) if h == "X-Id"));
        assert!(matches!(parse_capture("status"), Ok(CaptureExpr::Status)));
    }

    fn response(status: u16, body: &str) -> Response {
        Response {
            status,
            reason: None,
            version: "HTTP/1.1".into(),
            url: "http://x/".into(),
            headers: vec![("X-Request-Id".into(), "abc".into())],
            body: body.to_owned().into(),
            truncated: false,
            elapsed: Default::default(),
        }
    }

    fn rules(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn applies_each_kind() {
        let resp = response(201, r#"{"json":{"token":"t1"},"items":[{"id":7}]}"#);
        let out = apply(
            &rules(&[
                ("token", "$.json.token"),
                ("id", "$.items[0].id"),
                ("rid", "header:x-request-id"),
                ("code", "status"),
            ]),
            &resp,
        );
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(
            out.values,
            vec![
                ("token".into(), Value::from("t1")),
                ("id".into(), Value::from(7)),
                ("rid".into(), Value::from("abc")),
                ("code".into(), Value::from(201)),
            ]
        );
    }

    #[test]
    fn reports_each_failure_and_keeps_successes() {
        let resp = response(200, r#"{"items":[{"id":1},{"id":2}]}"#);
        let out = apply(
            &rules(&[
                ("none", "$.missing"),
                ("many", "$.items[*].id"),
                ("hdr", "header:X-Nope"),
                ("ok", "$.items[1].id"),
            ]),
            &resp,
        );
        assert_eq!(out.values, vec![("ok".into(), Value::from(2))]);
        assert!(matches!(out.errors[0], CaptureError::NoMatch { .. }));
        assert!(matches!(
            out.errors[1],
            CaptureError::Ambiguous { count: 2, .. }
        ));
        assert!(matches!(out.errors[2], CaptureError::NoHeader { .. }));
    }

    #[test]
    fn non_json_body() {
        let out = apply(&rules(&[("t", "$.t")]), &response(200, "<html>"));
        assert!(matches!(out.errors[..], [CaptureError::NotJson { .. }]));
    }

    #[test]
    fn rejects_bad_expressions() {
        assert!(matches!(
            parse_capture("$.["),
            Err(CaptureError::InvalidJsonPath { .. })
        ));
        assert!(matches!(
            parse_capture("header:"),
            Err(CaptureError::InvalidExpr(_))
        ));
        assert!(matches!(
            parse_capture("token"),
            Err(CaptureError::InvalidExpr(_))
        ));
    }
}
