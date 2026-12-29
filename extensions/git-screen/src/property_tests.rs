//! What arrives from a repository or a terminal is not trusted: whatever the
//! bytes, reading them neither fails nor lets a control sequence through.

use proptest::collection::vec;
use proptest::prelude::*;

use crate::checks::secrets_in_diff;
use crate::diff;
use crate::screen::keys::{Key, Parser};
use crate::status;
use crate::text::{fit, printable, width};

/// Bytes biased towards the ones the readers give meaning to.
fn bytes() -> impl Strategy<Value = Vec<u8>> {
    let byte = prop_oneof![
        any::<u8>(),
        prop::sample::select(b"\x1b\0\n\r\t[]?>;:~u 12#@+-.ABM".to_vec()),
    ];
    vec(byte, 0..400)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn shown_text_never_controls_the_terminal(input in bytes(), columns in 0_usize..60) {
        let shown = printable(&input);
        prop_assert!(!shown.chars().any(char::is_control));
        prop_assert!(width(&fit(&shown, columns)) <= columns);
    }

    #[test]
    fn status_diff_and_scan_accept_any_bytes(input in bytes()) {
        for entry in &status::parse(&input).entries {
            prop_assert!(!entry.path.0.is_empty());
        }
        for line in &diff::parse(&input, false).lines {
            prop_assert!(!line.text.chars().any(char::is_control));
        }
        secrets_in_diff(&input);
    }

    #[test]
    fn keys_do_not_depend_on_how_the_bytes_arrive(input in bytes(), at in 0_usize..400) {
        let whole = Parser::default().feed(&input);
        let split = at.min(input.len());
        let mut parser = Parser::default();
        let mut pieces = parser.feed(&input[..split]);
        pieces.extend(parser.feed(&input[split..]));
        prop_assert_eq!(pieces, whole);
    }

    #[test]
    fn a_paste_never_presses_keys(body in "[a-zA-Z0-9 \r\n]{0,200}") {
        let mut input = b"\x1b[200~".to_vec();
        input.extend_from_slice(body.as_bytes());
        input.extend_from_slice(b"\x1b[201~");
        let keys = Parser::default().feed(&input);
        prop_assert!(matches!(keys.as_slice(), [Key::Paste(_)]), "{:?}", keys);
    }
}
