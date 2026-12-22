//! Manifest-sized strict JSON decoding. The decoder itself lives in
//! `automexia-strict-json`; this module fixes the manifest depth and string
//! limits so every ecosystem document is bounded the same way.

use serde::de::DeserializeOwned;

pub use automexia_strict_json::StrictJsonError;

use crate::Limits;

/// Decodes a document of at most `maximum_bytes`. Duplicate object member
/// names, trailing data, unknown fields on `deny_unknown_fields` types, nesting
/// deeper than [`Limits::MANIFEST_DEPTH`] and strings longer than
/// [`Limits::MANIFEST_STRING_BYTES`] are all rejected.
pub fn decode_strict_json<T: DeserializeOwned>(
    source: &[u8],
    maximum_bytes: usize,
) -> Result<T, StrictJsonError> {
    automexia_strict_json::from_slice(
        source,
        &automexia_strict_json::Limits {
            source_bytes: Some(maximum_bytes),
            depth: Some(Limits::MANIFEST_DEPTH),
            string_bytes: Some(Limits::MANIFEST_STRING_BYTES),
        },
    )
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Wire {
        id: String,
    }

    #[test]
    fn duplicate_unknown_trailing_and_oversized_inputs_fail_closed() {
        assert!(decode_strict_json::<Wire>(br#"{"id":"a","id":"b"}"#, 64).is_err());
        assert!(decode_strict_json::<Wire>(br#"{"id":"a","extra":1}"#, 64).is_err());
        assert!(decode_strict_json::<Wire>(br#"{"id":"a"} false"#, 64).is_err());
        assert!(matches!(
            decode_strict_json::<Wire>(br#"{"id":"a"}"#, 2),
            Err(StrictJsonError::SourceTooLarge { .. })
        ));
    }

    #[test]
    fn manifest_depth_and_string_limits_apply() {
        let deep = format!(
            "{}1{}",
            "[".repeat(Limits::MANIFEST_DEPTH + 1),
            "]".repeat(Limits::MANIFEST_DEPTH + 1)
        );
        assert!(matches!(
            decode_strict_json::<serde_json::Value>(deep.as_bytes(), 1024),
            Err(StrictJsonError::TooDeep { .. })
        ));
        let long = format!(
            r#"{{"id":"{}"}}"#,
            "a".repeat(Limits::MANIFEST_STRING_BYTES + 1)
        );
        assert!(matches!(
            decode_strict_json::<Wire>(long.as_bytes(), 1 << 20),
            Err(StrictJsonError::StringTooLong { .. })
        ));
    }
}
