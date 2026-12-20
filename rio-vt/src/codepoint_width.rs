//! Fast codepoint width lookup, on Unicode 18 data.
//!
//! Flat table indexed by `u32` codepoint over the BMP plus plane 1
//! (`U+0000..U+20000`, so CJK and emoji both hit it), computed once at
//! first use, used for the bulk per-codepoint width queries the parser
//! emits via [`Handler::input_codepoints`]. The table is 128 KiB of `u8`
//! and amortises to zero on subsequent calls.
//!
//! For codepoints above plane 1 we fall back to the same scalar rule
//! (`scalar_width`); those are rare in real terminal traffic.
//!
//! The width of one character is the current `unicode-width` answer, with two
//! guards: the few code points listed in `compat` keep the width they had
//! before the Unicode 17 and 18 refresh, and no character is ever wider than
//! two cells.
//!
//! Encoding in the table:
//! - `0xFF` → width undefined (control / surrogate / unassigned).
//! - `0` / `1` / `2` → cell width.
//!
//! [`Handler::input_codepoints`]: crate::performer::handler::Handler::input_codepoints

mod compat;

use std::sync::OnceLock;
use unicode_width::UnicodeWidthChar;

const TABLE_LEN: usize = 0x2_0000;
const SENTINEL_NONE: u8 = 0xFF;

static WIDTH_TABLE: OnceLock<Box<[u8]>> = OnceLock::new();

/// The width lookup table. Callers doing bulk lookups should grab this
/// once and use [`width_in`], hoisting the `OnceLock` access out of
/// their loop.
#[inline]
pub fn width_table() -> &'static [u8] {
    WIDTH_TABLE.get_or_init(build_table)
}

/// The cell width of one scalar value: the pinned answer from `compat` if
/// there is one, otherwise the current `unicode-width` data, never more than
/// two cells.
fn scalar_width(c: char) -> Option<u8> {
    if let Some(width) = compat::kept_width(c as u32) {
        return Some(width);
    }
    UnicodeWidthChar::width(c).map(|w| w.min(2) as u8)
}

fn build_table() -> Box<[u8]> {
    let mut table = vec![SENTINEL_NONE; TABLE_LEN].into_boxed_slice();
    for cp in 0..TABLE_LEN as u32 {
        if let Some(c) = char::from_u32(cp) {
            if let Some(w) = scalar_width(c) {
                table[cp as usize] = w;
            }
        }
    }
    table
}

/// Lookup the cell width for a codepoint through an already-resolved
/// table reference (see [`width_table`]).
#[inline]
pub fn width_in(table: &[u8], cp: u32) -> Option<u8> {
    if (cp as usize) < TABLE_LEN {
        match table[cp as usize] {
            SENTINEL_NONE => None,
            w => Some(w),
        }
    } else {
        scalar_width(char::from_u32(cp)?)
    }
}

/// Lookup the cell width for a Unicode codepoint.
///
/// Returns `None` for codepoints with no defined width (controls,
/// unassigned, surrogates). Codepoints above plane 1 fall back to a
/// scalar lookup; everything else is a single indexed load from a
/// 128 KiB table populated on first call.
#[inline]
pub fn codepoint_width(cp: u32) -> Option<u8> {
    width_in(width_table(), cp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_printable_is_one() {
        for cp in 0x20u32..=0x7E {
            assert_eq!(codepoint_width(cp), Some(1), "cp = U+{cp:04X}");
        }
    }

    #[test]
    fn ascii_control_matches_unicode_width() {
        // Whatever `unicode-width` decides for control bytes, our table
        // must agree with it. They don't reach this code path in the
        // parser (controls are dispatched as `execute`, not `print`), but
        // table consistency matters for any caller that probes them.
        for cp in [0x1Bu32, 0x7F] {
            let scalar = char::from_u32(cp)
                .and_then(UnicodeWidthChar::width)
                .map(|w| w as u8);
            assert_eq!(codepoint_width(cp), scalar, "cp = U+{cp:04X}");
        }
    }

    #[test]
    fn nul_stays_zero_width_not_undefined() {
        // The older width data gave NUL a width of zero, the newer data
        // gives it none. The grid keeps the older answer.
        assert_eq!(UnicodeWidthChar::width('\0'), None);
        assert_eq!(codepoint_width(0), Some(0));
    }

    #[test]
    fn cjk_ideograph_is_wide() {
        assert_eq!(codepoint_width(0x4E2D), Some(2)); // 中
        assert_eq!(codepoint_width(0x65E5), Some(2)); // 日
    }

    #[test]
    fn vs15_vs16_zero_width() {
        assert_eq!(codepoint_width(0xFE0E), Some(0));
        assert_eq!(codepoint_width(0xFE0F), Some(0));
    }

    #[test]
    fn supplementary_plane_emoji_wide() {
        // 🎉 U+1F389
        assert_eq!(codepoint_width(0x1F389), Some(2));
    }

    #[test]
    fn surrogate_is_none() {
        assert_eq!(codepoint_width(0xD800), None);
        assert_eq!(codepoint_width(0xDFFF), None);
    }

    #[test]
    fn invalid_codepoint_is_none() {
        assert_eq!(codepoint_width(0x11_0000), None);
    }

    #[test]
    fn matches_unicode_width_crate_for_bmp_sample() {
        // Spot-check that the table produces identical results to the
        // scalar crate across a range we care about (printable BMP), except
        // for the code points that deliberately keep an older width.
        for cp in (0x20u32..0xFFFF).step_by(7) {
            if compat::kept_width(cp).is_some() {
                continue;
            }
            let table = codepoint_width(cp);
            let scalar = char::from_u32(cp)
                .and_then(UnicodeWidthChar::width)
                .map(|w| w as u8);
            assert_eq!(table, scalar, "cp = U+{cp:04X}");
        }
    }

    #[test]
    fn table_and_scalar_rule_agree_for_every_code_point() {
        for cp in 0..=0x10_FFFFu32 {
            let expected = char::from_u32(cp).and_then(scalar_width);
            assert_eq!(codepoint_width(cp), expected, "cp = U+{cp:04X}");
        }
    }

    #[test]
    fn no_character_is_wider_than_two_cells() {
        // The newer data gives U+17D8 a width of three. The grid, the cursor
        // arithmetic and the renderer all assume a character spans at most
        // two cells.
        assert!(UnicodeWidthChar::width('\u{17D8}').is_some_and(|w| w > 2));
        for cp in 0..=0x10_FFFFu32 {
            if let Some(width) = codepoint_width(cp) {
                assert!(width <= 2, "cp = U+{cp:04X} is {width} cells");
            }
        }
    }

    #[test]
    fn characters_that_older_programs_count_keep_their_cells() {
        // A program that sizes its output with libc `wcwidth` or an older
        // Unicode table counts these the way they were counted before the
        // refresh. If the grid disagreed, the cursor would drift.
        assert_eq!(codepoint_width(0x00AD), Some(1)); // SOFT HYPHEN
        assert_eq!(codepoint_width(0x3164), Some(2)); // HANGUL FILLER
        assert_eq!(codepoint_width(0xFFA0), Some(1)); // HALFWIDTH HANGUL FILLER
        assert_eq!(codepoint_width(0x17A4), Some(1)); // KHMER INDEPENDENT VOWEL QAA
        assert_eq!(codepoint_width(0x17D8), Some(1)); // KHMER SIGN BEYYAL
        assert_eq!(codepoint_width(0x09BE), Some(1)); // BENGALI VOWEL SIGN AA
        assert_eq!(codepoint_width(0x0600), Some(0)); // ARABIC NUMBER SIGN
        assert_eq!(codepoint_width(0x13430), Some(0)); // EGYPTIAN HIEROGLYPH VERTICAL JOINER
    }

    #[test]
    fn characters_assigned_in_unicode_17_and_18_take_current_widths() {
        // Newly assigned wide characters: Tangut, Khitan and emoji.
        for cp in [0x16FF2u32, 0x18D09, 0x18CD6, 0x18E00, 0x1FA8A, 0x1FAF9] {
            assert_eq!(codepoint_width(cp), Some(2), "cp = U+{cp:04X}");
        }
        // Newly assigned combining marks.
        for cp in [0x1ACFu32, 0x1AEC, 0x05C8, 0x10EF0] {
            assert_eq!(codepoint_width(cp), Some(0), "cp = U+{cp:04X}");
        }
    }

    #[test]
    fn code_points_above_the_table_use_the_same_rule() {
        assert_eq!(codepoint_width(0x2_0000), Some(2)); // CJK Extension B
        assert_eq!(codepoint_width(0xE0100), Some(0)); // VARIATION SELECTOR-17
        assert_eq!(codepoint_width(0xE0020), Some(0)); // TAG SPACE
    }

    #[test]
    fn kept_widths_are_sorted_disjoint_and_still_needed() {
        let mut previous_last = None;
        for &(first, last, width) in compat::KEPT {
            assert!(first <= last, "U+{first:04X}..U+{last:04X} is reversed");
            if let Some(before) = previous_last {
                assert!(first > before, "U+{first:04X} overlaps or is out of order");
            }
            previous_last = Some(last);
            assert!(width <= 2);
            for cp in first..=last {
                let current = char::from_u32(cp)
                    .and_then(UnicodeWidthChar::width)
                    .map(|w| w.min(2) as u8);
                assert_ne!(
                    current,
                    Some(width),
                    "U+{cp:04X} no longer differs from the current data; drop it from \
                     codepoint_width/compat.rs"
                );
            }
        }
    }
}
