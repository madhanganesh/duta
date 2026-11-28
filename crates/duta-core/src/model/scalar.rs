use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A YAML scalar stored as text: variable values, header, query and form values.
///
/// `8080`, `true` and `"x"` are all accepted and kept in their string form, so users
/// don't need to quote numbers. Sequences, maps and null are rejected.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Scalar(pub String);

impl Scalar {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Scalar {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

impl fmt::Display for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Written as a plain YAML number or boolean when that reads back as exactly the
/// same text (`7`, `true`), so files look hand-written; otherwise as a string
/// (`'007'`, `'1.50'`, `'{{x}}'`). Either way it loads back as the same `Scalar`.
impl Serialize for Scalar {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let t = self.0.as_str();
        if let Ok(n) = t.parse::<i64>()
            && n.to_string() == t
        {
            return s.serialize_i64(n);
        }
        if let Ok(n) = t.parse::<u64>()
            && n.to_string() == t
        {
            return s.serialize_u64(n);
        }
        if let Ok(f) = t.parse::<f64>()
            && f.is_finite()
            && t.contains('.')
            && f.to_string() == t
        {
            return s.serialize_f64(f);
        }
        match t {
            "true" => s.serialize_bool(true),
            "false" => s.serialize_bool(false),
            _ => s.serialize_str(t),
        }
    }
}

impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = Scalar;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string, number or boolean")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Scalar, E> {
                Ok(Scalar(v.to_owned()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Scalar, E> {
                Ok(Scalar(v))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Scalar, E> {
                Ok(Scalar(v.to_string()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Scalar, E> {
                Ok(Scalar(v.to_string()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Scalar, E> {
                Ok(Scalar(v.to_string()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Scalar, E> {
                Ok(Scalar(v.to_string()))
            }
        }
        d.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::Scalar;

    #[test]
    fn numbers_and_booleans_are_written_plain_when_they_round_trip() {
        let yaml = |v: &str| {
            serde_yaml::to_string(&Scalar(v.into()))
                .unwrap()
                .trim()
                .to_owned()
        };
        assert_eq!(yaml("7"), "7");
        assert_eq!(yaml("-3"), "-3");
        assert_eq!(yaml("1.5"), "1.5");
        assert_eq!(yaml("true"), "true");
        // Would read back differently, so they stay strings.
        assert_eq!(yaml("007"), "'007'");
        assert_eq!(yaml("1.50"), "'1.50'");
        assert_eq!(yaml("1e3"), "'1e3'");
        assert_eq!(yaml("{{x}}"), "'{{x}}'");
        assert_eq!(yaml("yes"), "yes", "YAML 1.2: plain text");
        assert_eq!(yaml("demo"), "demo");
        for v in ["7", "1.5", "true", "007", "1.50", "{{x}}", "yes", "demo"] {
            let back: Scalar = serde_yaml::from_str(&yaml(v)).unwrap();
            assert_eq!(back.0, v, "round trip of {v:?}");
        }
    }
}
