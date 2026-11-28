//! Template parsing.
//!
//! ```text
//! template := (literal | "\{{" | var)*
//! var      := "{{" ws? ref (":json")? ws? "}}"
//! ref      := ident | "$env." ident | "$uuid" | "$timestamp" | "$now_iso"
//! ```

use super::is_identifier;
use crate::error::TemplateError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Uuid,
    Timestamp,
    NowIso,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarRef {
    /// `{{name}}`
    User(String),
    /// `{{$env.NAME}}`
    ProcessEnv(String),
    /// `{{$uuid}}` and friends.
    Builtin(Builtin),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Lit(String),
    /// `json` is set by the `:json` suffix (insert as a typed JSON value).
    Var {
        var: VarRef,
        json: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Template {
    segments: Vec<Segment>,
}

impl Template {
    pub fn parse(input: &str) -> Result<Template, TemplateError> {
        let mut segments = Vec::new();
        let mut lit = String::new();
        let mut rest = input;
        let mut offset = 0;

        while let Some(pos) = rest.find("{{") {
            // `\{{` is a literal `{{`.
            if rest[..pos].ends_with('\\') {
                lit.push_str(&rest[..pos - 1]);
                lit.push_str("{{");
                offset += pos + 2;
                rest = &rest[pos + 2..];
                continue;
            }
            lit.push_str(&rest[..pos]);
            let start = offset + pos;
            let after = &rest[pos + 2..];
            let end = after
                .find("}}")
                .ok_or(TemplateError::Unclosed { offset: start })?;
            let var = parse_var(&after[..end], start)?;
            if !lit.is_empty() {
                segments.push(Segment::Lit(std::mem::take(&mut lit)));
            }
            segments.push(var);
            offset = start + 2 + end + 2;
            rest = &after[end + 2..];
        }
        lit.push_str(rest);
        if !lit.is_empty() {
            segments.push(Segment::Lit(lit));
        }
        Ok(Template { segments })
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Every variable reference, in order of appearance.
    pub fn vars(&self) -> impl Iterator<Item = &VarRef> {
        self.segments.iter().filter_map(|s| match s {
            Segment::Var { var, .. } => Some(var),
            Segment::Lit(_) => None,
        })
    }
}

fn parse_var(inner: &str, offset: usize) -> Result<Segment, TemplateError> {
    let inner = inner.trim();
    if inner.is_empty() {
        return Err(TemplateError::Empty { offset });
    }
    let (name, json) = match inner.strip_suffix(":json") {
        Some(n) => (n.trim_end(), true),
        None => (inner, false),
    };
    let var = if let Some(env) = name.strip_prefix("$env.") {
        if !is_identifier(env) {
            return Err(TemplateError::InvalidName {
                name: name.into(),
                offset,
            });
        }
        VarRef::ProcessEnv(env.into())
    } else if let Some(builtin) = name.strip_prefix('$') {
        VarRef::Builtin(match builtin {
            "uuid" => Builtin::Uuid,
            "timestamp" => Builtin::Timestamp,
            "now_iso" => Builtin::NowIso,
            _ => {
                return Err(TemplateError::UnknownBuiltin {
                    name: name.into(),
                    offset,
                });
            }
        })
    } else if is_identifier(name) {
        VarRef::User(name.into())
    } else {
        return Err(TemplateError::InvalidName {
            name: name.into(),
            offset,
        });
    };
    Ok(Segment::Var { var, json })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(n: &str) -> Segment {
        Segment::Var {
            var: VarRef::User(n.into()),
            json: false,
        }
    }
    fn lit(s: &str) -> Segment {
        Segment::Lit(s.into())
    }

    #[test]
    fn plain_literal() {
        assert_eq!(Template::parse("abc").unwrap().segments(), [lit("abc")]);
        assert!(Template::parse("").unwrap().segments().is_empty());
    }

    #[test]
    fn variables_and_literals() {
        let t = Template::parse("https://{{server}}/api/{{ version }}").unwrap();
        assert_eq!(
            t.segments(),
            [
                lit("https://"),
                user("server"),
                lit("/api/"),
                user("version")
            ]
        );
    }

    #[test]
    fn builtins_env_and_json() {
        let t =
            Template::parse("{{$uuid}}{{$timestamp}}{{$now_iso}}{{$env.HOME}}{{n:json}}").unwrap();
        assert_eq!(
            t.segments(),
            [
                Segment::Var {
                    var: VarRef::Builtin(Builtin::Uuid),
                    json: false
                },
                Segment::Var {
                    var: VarRef::Builtin(Builtin::Timestamp),
                    json: false
                },
                Segment::Var {
                    var: VarRef::Builtin(Builtin::NowIso),
                    json: false
                },
                Segment::Var {
                    var: VarRef::ProcessEnv("HOME".into()),
                    json: false
                },
                Segment::Var {
                    var: VarRef::User("n".into()),
                    json: true
                },
            ]
        );
    }

    #[test]
    fn escaped_braces() {
        let t = Template::parse(r"a\{{b}}c{{x}}").unwrap();
        assert_eq!(t.segments(), [lit("a{{b}}c"), user("x")]);
    }

    #[test]
    fn errors() {
        assert_eq!(
            Template::parse("ab{{x").unwrap_err(),
            TemplateError::Unclosed { offset: 2 }
        );
        assert_eq!(
            Template::parse("{{ }}").unwrap_err(),
            TemplateError::Empty { offset: 0 }
        );
        assert!(matches!(
            Template::parse("x{{a b}}").unwrap_err(),
            TemplateError::InvalidName { offset: 1, .. }
        ));
        assert!(matches!(
            Template::parse("{{$nope}}").unwrap_err(),
            TemplateError::UnknownBuiltin { .. }
        ));
        assert!(matches!(
            Template::parse("{{$env.}}").unwrap_err(),
            TemplateError::InvalidName { .. }
        ));
    }

    #[test]
    fn offsets_after_earlier_vars() {
        assert_eq!(
            Template::parse("{{a}}--{{").unwrap_err(),
            TemplateError::Unclosed { offset: 7 }
        );
    }

    #[test]
    fn vars_iterator() {
        let t = Template::parse("{{a}}-{{$uuid}}-{{b}}").unwrap();
        assert_eq!(t.vars().count(), 3);
    }
}
