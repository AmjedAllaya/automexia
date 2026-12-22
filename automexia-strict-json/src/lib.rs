//! Strict JSON decoding for data that crosses a trust or persistence boundary.
//!
//! Serde's ordinary decoder keeps one value when an object repeats a member name,
//! ignores data after the first value when the caller does not check for it, and
//! accepts any size. A receiver that reads such an object can disagree with the
//! party that signed, hashed or reviewed it. This crate decodes in two steps. It
//! first reads the whole document into a [`serde_json::Value`] and rejects
//! duplicate member names at every depth, trailing data and non-finite numbers.
//! Optional [`Limits`] then bound the source size, the nesting depth and the
//! length of every string. Only then does it hand the value to the caller's type.
//!
//! The crate owns no filesystem, process, network or environment authority.

#![forbid(unsafe_code)]

use std::fmt;

use serde::{
    de::{self, DeserializeOwned, Error as _, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{Map, Number, Value};

/// Upper bound on the capacity reserved from a deserializer's size hint, so a
/// hostile hint cannot force a large allocation before any element is read.
const MAXIMUM_RESERVED_ELEMENTS: usize = 1024;

/// Bounds applied to a document. A field left as `None` is not checked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// Largest accepted source, in bytes. Checked before any parsing.
    pub source_bytes: Option<usize>,
    /// Deepest accepted nesting of arrays and objects. The top-level value is
    /// depth 1.
    pub depth: Option<usize>,
    /// Longest accepted string or object member name, in bytes.
    pub string_bytes: Option<usize>,
}

impl Limits {
    /// No bound beyond the duplicate-name and trailing-data rules.
    pub const NONE: Self = Self {
        source_bytes: None,
        depth: None,
        string_bytes: None,
    };
}

/// Why a document was rejected.
#[derive(Debug)]
pub enum StrictJsonError {
    /// The source is longer than [`Limits::source_bytes`].
    SourceTooLarge { actual: usize, maximum: usize },
    /// The document is not valid JSON, repeats an object member name, has
    /// trailing data, or does not fit the requested type.
    Decode(serde_json::Error),
    /// The document nests deeper than [`Limits::depth`].
    TooDeep { maximum: usize },
    /// A string or member name is longer than [`Limits::string_bytes`].
    StringTooLong { maximum: usize },
}

impl fmt::Display for StrictJsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceTooLarge { actual, maximum } => {
                write!(
                    formatter,
                    "JSON source is {actual} bytes; limit is {maximum}"
                )
            }
            Self::Decode(error) => write!(formatter, "strict JSON rejected: {error}"),
            Self::TooDeep { maximum } => {
                write!(formatter, "JSON depth exceeds {maximum}")
            }
            Self::StringTooLong { maximum } => {
                write!(formatter, "JSON string exceeds {maximum} bytes")
            }
        }
    }
}

impl std::error::Error for StrictJsonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Decode(error) => Some(error),
            _ => None,
        }
    }
}

/// A JSON value that was read with duplicate member names rejected.
struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueValueVisitor)
    }
}

struct UniqueValueVisitor;

impl<'de> Visitor<'de> for UniqueValueVisitor {
    type Value = UniqueValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value without duplicate object member names")
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Null))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Null))
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        UniqueValue::deserialize(deserializer)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Number(Number::from(value))))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::Number(Number::from(value))))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Number::from_f64(value)
            .map(|number| UniqueValue(Value::Number(number)))
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(UniqueValue(Value::String(value.to_owned())))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
        Ok(UniqueValue(Value::String(value)))
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let capacity = sequence
            .size_hint()
            .unwrap_or(0)
            .min(MAXIMUM_RESERVED_ELEMENTS);
        let mut values = Vec::with_capacity(capacity);
        while let Some(value) = sequence.next_element::<UniqueValue>()? {
            values.push(value.0);
        }
        Ok(UniqueValue(Value::Array(values)))
    }

    fn visit_map<A>(self, mut object: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut members = Map::new();
        while let Some(name) = object.next_key::<String>()? {
            if members.contains_key(&name) {
                return Err(A::Error::custom(format!(
                    "duplicate JSON object member name {name:?}"
                )));
            }
            let value = object.next_value::<UniqueValue>()?;
            members.insert(name, value.0);
        }
        Ok(UniqueValue(Value::Object(members)))
    }
}

/// Reads `source` as one JSON value with no duplicate member names, no
/// trailing data and the given bounds, without converting it to a type.
pub fn parse_value(source: &[u8], limits: &Limits) -> Result<Value, StrictJsonError> {
    if let Some(maximum) = limits.source_bytes {
        if source.len() > maximum {
            return Err(StrictJsonError::SourceTooLarge {
                actual: source.len(),
                maximum,
            });
        }
    }
    let mut deserializer = serde_json::Deserializer::from_slice(source);
    let value =
        UniqueValue::deserialize(&mut deserializer).map_err(StrictJsonError::Decode)?;
    deserializer.end().map_err(StrictJsonError::Decode)?;
    check_shape(&value.0, 1, limits)?;
    Ok(value.0)
}

/// Decodes `source` into `T` after the checks of [`parse_value`].
pub fn from_slice<T: DeserializeOwned>(
    source: &[u8],
    limits: &Limits,
) -> Result<T, StrictJsonError> {
    let value = parse_value(source, limits)?;
    serde_json::from_value(value).map_err(StrictJsonError::Decode)
}

/// Decodes `source` into `T` with no bound other than the duplicate-name and
/// trailing-data rules. Errors are plain `serde_json` errors.
pub fn from_slice_unbounded<T: DeserializeOwned>(
    source: &[u8],
) -> Result<T, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_slice(source);
    let value = UniqueValue::deserialize(&mut deserializer)?;
    deserializer.end()?;
    serde_json::from_value(value.0)
}

fn check_shape(
    value: &Value,
    depth: usize,
    limits: &Limits,
) -> Result<(), StrictJsonError> {
    if let Some(maximum) = limits.depth {
        if depth > maximum {
            return Err(StrictJsonError::TooDeep { maximum });
        }
    }
    match value {
        Value::String(text) => check_string(text, limits),
        Value::Array(values) => {
            for value in values {
                check_shape(value, depth + 1, limits)?;
            }
            Ok(())
        }
        Value::Object(members) => {
            for (name, value) in members {
                check_string(name, limits)?;
                check_shape(value, depth + 1, limits)?;
            }
            Ok(())
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => Ok(()),
    }
}

fn check_string(text: &str, limits: &Limits) -> Result<(), StrictJsonError> {
    match limits.string_bytes {
        Some(maximum) if text.len() > maximum => {
            Err(StrictJsonError::StringTooLong { maximum })
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct Fixture {
        name: String,
        nested: Nested,
    }

    #[derive(Debug, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct Nested {
        enabled: bool,
    }

    fn bounded() -> Limits {
        Limits {
            source_bytes: Some(256),
            depth: Some(4),
            string_bytes: Some(16),
        }
    }

    #[test]
    fn rejects_literal_escaped_and_nested_duplicates() {
        for source in [
            &br#"{"name":"one","name":"two","nested":{"enabled":true}}"#[..],
            &br#"{"name":"one","\u006eame":"two","nested":{"enabled":true}}"#[..],
            &br#"{"name":"one","nested":{"enabled":true,"enabled":false}}"#[..],
        ] {
            assert!(from_slice::<Fixture>(source, &Limits::NONE).is_err());
            assert!(from_slice_unbounded::<Fixture>(source).is_err());
        }
    }

    #[test]
    fn duplicates_inside_arrays_are_rejected() {
        assert!(parse_value(br#"[{"a":1,"a":2}]"#, &Limits::NONE).is_err());
    }

    #[test]
    fn preserves_unambiguous_typed_decoding() {
        let source = br#"{"name":"one","nested":{"enabled":true}}"#;
        let expected = Fixture {
            name: "one".into(),
            nested: Nested { enabled: true },
        };
        assert_eq!(from_slice::<Fixture>(source, &bounded()).unwrap(), expected);
        assert_eq!(from_slice_unbounded::<Fixture>(source).unwrap(), expected);
    }

    #[test]
    fn unknown_fields_and_trailing_data_are_rejected() {
        assert!(from_slice::<Fixture>(
            br#"{"name":"one","nested":{"enabled":true},"extra":1}"#,
            &Limits::NONE
        )
        .is_err());
        assert!(from_slice::<Fixture>(
            br#"{"name":"one","nested":{"enabled":true}} null"#,
            &Limits::NONE
        )
        .is_err());
        assert!(from_slice_unbounded::<Fixture>(
            br#"{"name":"one","nested":{"enabled":true}} null"#
        )
        .is_err());
    }

    #[test]
    fn oversized_sources_fail_before_parsing() {
        let limits = Limits {
            source_bytes: Some(2),
            ..Limits::NONE
        };
        assert!(matches!(
            parse_value(br#"{"id":"a"}"#, &limits),
            Err(StrictJsonError::SourceTooLarge {
                actual: 10,
                maximum: 2
            })
        ));
        // Not JSON at all: the size check still comes first.
        assert!(matches!(
            parse_value(b"\xff\xff\xff", &limits),
            Err(StrictJsonError::SourceTooLarge { .. })
        ));
    }

    #[test]
    fn depth_counts_the_top_level_value_as_one() {
        let limits = Limits {
            depth: Some(2),
            ..Limits::NONE
        };
        assert!(parse_value(br#"{"a":1}"#, &limits).is_ok());
        assert!(parse_value(br#"{"a":[1]}"#, &limits).is_err());
        assert!(matches!(
            parse_value(br#"[[[1]]]"#, &limits),
            Err(StrictJsonError::TooDeep { maximum: 2 })
        ));
    }

    #[test]
    fn strings_and_member_names_are_bounded_in_bytes() {
        let limits = Limits {
            string_bytes: Some(3),
            ..Limits::NONE
        };
        assert!(parse_value(br#"{"abc":"xyz"}"#, &limits).is_ok());
        assert!(matches!(
            parse_value(br#"{"abcd":"x"}"#, &limits),
            Err(StrictJsonError::StringTooLong { maximum: 3 })
        ));
        assert!(matches!(
            parse_value(br#"["abcd"]"#, &limits),
            Err(StrictJsonError::StringTooLong { maximum: 3 })
        ));
        // Two bytes per character: three characters exceed three bytes.
        assert!(parse_value("[\"éé\"]".as_bytes(), &limits).is_err());
    }

    #[test]
    fn non_finite_and_malformed_numbers_are_rejected() {
        assert!(parse_value(b"[1e999]", &Limits::NONE).is_err());
        assert!(parse_value(b"[NaN]", &Limits::NONE).is_err());
    }

    #[test]
    fn display_names_the_failed_rule() {
        let error = parse_value(br#"{"a":1,"a":2}"#, &Limits::NONE).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("duplicate"), "{text}");
        assert!(std::error::Error::source(&error).is_some());
        let error = parse_value(
            b"[1]",
            &Limits {
                source_bytes: Some(1),
                ..Limits::NONE
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "JSON source is 3 bytes; limit is 1");
    }

    fn json_value() -> impl Strategy<Value = serde_json::Value> {
        let leaf = prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::Bool),
            any::<i64>().prop_map(|number| serde_json::Value::Number(number.into())),
            "[a-z]{0,8}".prop_map(serde_json::Value::String),
        ];
        leaf.prop_recursive(4, 32, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4)
                    .prop_map(serde_json::Value::Array),
                prop::collection::btree_map("[a-z]{1,4}", inner, 0..4).prop_map(
                    |members| serde_json::Value::Object(members.into_iter().collect())
                ),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn documents_without_duplicates_decode_like_serde_json(value in json_value()) {
            let text = serde_json::to_vec(&value).unwrap();
            let strict = parse_value(&text, &Limits::NONE).unwrap();
            prop_assert_eq!(&strict, &value);
            let ordinary: serde_json::Value = serde_json::from_slice(&text).unwrap();
            prop_assert_eq!(strict, ordinary);
        }

        #[test]
        fn a_repeated_member_name_is_always_rejected(
            name in "[a-z]{1,6}",
            first in any::<i64>(),
            second in any::<i64>(),
            wrap in 0usize..3,
        ) {
            let object = format!(r#"{{"{name}":{first},"{name}":{second}}}"#);
            let source = match wrap {
                0 => object,
                1 => format!("[{object}]"),
                _ => format!(r#"{{"outer":{object}}}"#),
            };
            prop_assert!(parse_value(source.as_bytes(), &Limits::NONE).is_err());
            prop_assert!(from_slice_unbounded::<serde_json::Value>(source.as_bytes()).is_err());
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            let _ = parse_value(&bytes, &bounded());
        }
    }
}
