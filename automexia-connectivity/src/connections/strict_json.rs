//! JSON decoding that rejects duplicate object member names at every depth.
//!
//! Serde's ordinary struct decoder rejects unknown fields but, like many JSON
//! receivers, accepts a repeated known field and keeps one value. Connection
//! records cross trust and persistence boundaries, so ambiguous objects are
//! rejected before they can reach a typed model. The decoder is shared with the
//! ecosystem crate in `automexia-strict-json`.

#[doc(hidden)]
pub use automexia_strict_json::from_slice_unbounded as from_json_slice_without_duplicate_keys;

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::from_json_slice_without_duplicate_keys;

    #[derive(Debug, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct Fixture {
        name: String,
    }

    #[test]
    fn connection_records_reject_duplicates_and_trailing_data() {
        assert!(from_json_slice_without_duplicate_keys::<Fixture>(
            br#"{"name":"one","name":"two"}"#
        )
        .is_err());
        assert!(from_json_slice_without_duplicate_keys::<Fixture>(
            br#"{"name":"one"} null"#
        )
        .is_err());
        assert_eq!(
            from_json_slice_without_duplicate_keys::<Fixture>(br#"{"name":"one"}"#)
                .unwrap(),
            Fixture { name: "one".into() }
        );
    }
}
