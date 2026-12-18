//! Emoji presentation data and the engine's use of it.
//!
//! A variation selector is kept with its base only when the base is an emoji
//! in the Unicode data the engine ships. Emoji added in later Unicode releases
//! must therefore be recognised, or a program that writes them with U+FE0F
//! would lose the selector from the copied or serialized text.

use super::*;
use crate::event::VoidListener;
use crate::performer::handler::Processor;

fn terminal() -> (Crosswords<VoidListener>, Processor) {
    let term = Crosswords::new(
        CrosswordsSize::new(10, 3),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        128,
    );
    (term, Processor::default())
}

fn kept_selectors(base: char, selector: char) -> Option<Vec<char>> {
    let (mut term, mut parser) = terminal();
    let text: String = [base, selector].iter().collect();
    parser.advance(&mut term, text.as_bytes());
    let cell = term.grid[Line(0)][Column(0)];
    assert_eq!(cell.c(), base, "the base stays in the first cell");
    let id = cell.extras_id()?;
    Some(term.grid.extras_table.get(id)?.zerowidth.to_vec())
}

/// Code points that gained `Emoji_Presentation` after Unicode 16.
const ADDED_AFTER_UNICODE_16: [char; 16] = [
    '\u{1F6D8}',
    '\u{1F6D9}',
    '\u{1FA8A}',
    '\u{1FA8B}',
    '\u{1FA8C}',
    '\u{1FA8D}',
    '\u{1FA8E}',
    '\u{1FAC8}',
    '\u{1FACC}',
    '\u{1FACD}',
    '\u{1FADD}',
    '\u{1FAEA}',
    '\u{1FAEB}',
    '\u{1FAEF}',
    '\u{1FAF9}',
    '\u{1FAFA}',
];

#[test]
fn emoji_added_after_unicode_16_keep_an_emoji_selector() {
    for base in ADDED_AFTER_UNICODE_16 {
        assert_eq!(
            kept_selectors(base, '\u{FE0F}'),
            Some(vec!['\u{FE0F}']),
            "U+{:04X} + VS16",
            base as u32
        );
    }
}

#[test]
fn emoji_added_after_unicode_16_keep_a_text_selector() {
    for base in ADDED_AFTER_UNICODE_16 {
        assert_eq!(
            kept_selectors(base, '\u{FE0E}'),
            Some(vec!['\u{FE0E}']),
            "U+{:04X} + VS15",
            base as u32
        );
    }
}

#[test]
fn emoji_that_default_to_emoji_keep_both_selectors() {
    // Unicode 16 lists a text and an emoji sequence for each of these 17. They
    // already counted as emoji bases through Emoji_Presentation, so this pins
    // behaviour that must survive a table refresh rather than a change in it.
    for base in [
        '\u{23EB}', '\u{23EC}', '\u{23F0}', '\u{26CE}', '\u{2705}', '\u{270A}',
        '\u{270B}', '\u{2728}', '\u{274C}', '\u{274E}', '\u{2754}', '\u{2755}',
        '\u{2795}', '\u{2796}', '\u{2797}', '\u{27B0}', '\u{27BF}',
    ] {
        for selector in ['\u{FE0E}', '\u{FE0F}'] {
            assert_eq!(
                kept_selectors(base, selector),
                Some(vec![selector]),
                "U+{:04X} + U+{:04X}",
                base as u32,
                selector as u32
            );
        }
    }
}

#[test]
fn a_selector_after_plain_text_is_still_dropped() {
    // None of these is an emoji base, so the selector must not be stored.
    for base in ['a', ' ', '\u{4E2D}'] {
        assert_eq!(
            kept_selectors(base, '\u{FE0F}'),
            None,
            "U+{:04X}",
            base as u32
        );
    }
}
