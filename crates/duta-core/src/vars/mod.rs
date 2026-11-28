//! Variables: `{{name}}` templates, the layered [`VarScope`] they are resolved
//! against, and [`resolve`], which turns a request spec into a concrete request.

mod resolve;
mod scope;
mod template;

pub use resolve::{MAX_DEPTH, ResolvedBody, ResolvedRequest, resolve, unresolved};
pub use scope::{EffectiveVar, Layer, RuntimeVars, VarScope, secret_env_var, value_to_string};
pub use template::{Builtin, Segment, Template, VarRef};

/// What secrets are shown as.
pub const MASK: &str = "••••";

/// `[A-Za-z_][A-Za-z0-9_.-]*`: a valid variable name.
pub fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}
