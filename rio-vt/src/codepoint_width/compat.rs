//! Cell widths this terminal keeps from before `unicode-width` 0.2.1.
//!
//! The grid measured text with `unicode-width` 0.2.0 (Unicode 16). Taking
//! the Unicode 17 and 18 data means moving to 0.2.3, which also changed the
//! width of characters that already existed in Unicode 16, for reasons that
//! have nothing to do with new Unicode data. A terminal has to agree with
//! the programs that write to it (shells, editors, `wcwidth` in libc), so
//! each code point below keeps the width it had. Every other code point,
//! including every character assigned in Unicode 17 and 18, takes the
//! current `unicode-width` answer.
//!
//! What is kept, by kind:
//!
//! - `U+0000` stays a zero-width character instead of becoming undefined.
//! - `U+00AD` SOFT HYPHEN stays one cell wide, as in xterm and glibc.
//! - Format characters that stay zero width: the Arabic number signs
//!   (`U+0600..U+0604`, `U+06DD`), `U+2D7F`, the interlinear annotation
//!   marks (`U+FFF9..U+FFFB`), `U+110BD`, `U+110CD`, and the Egyptian
//!   hieroglyph format controls (`U+13430..U+1343F`).
//! - Hangul fillers keep their cells: `U+3164` and `U+302E..U+302F` stay two
//!   cells, `U+FFA0` and the Jamo Extended-B letters (`U+D7B0..U+D7C6`,
//!   `U+D7CB..U+D7FB`) stay one.
//! - Spacing vowel signs, viramas and similar marks of Indic and Southeast
//!   Asian scripts (`U+09BE` through `U+11F41`) and the musical symbols
//!   `U+1D165..U+1D166` and `U+1D16D..U+1D172` stay one cell wide instead of
//!   dropping to zero.
//! - `U+17A4` and `U+17D8` (Khmer) stay one cell. The newer data gives them
//!   two and three; a character that covers three cells would break the rule
//!   that one character spans at most two.
//! - `U+16FF0..U+16FF1` stay two cells.
//!
//! Unassigned default-ignorable code points (`U+2065`, `U+FFF0..U+FFF8`, and
//! the unused parts of the tag and variation selector blocks) are not listed:
//! they take the new zero width.
//!
//! Each entry is `(first, last, width)`, sorted and disjoint. The tests fail
//! when an entry stops differing from the current data, so the list shrinks
//! instead of rotting.

/// Code points whose width is pinned, as `(first, last, width)` ranges.
pub(super) const KEPT: &[(u32, u32, u8)] = &[
    (0x0000, 0x0000, 0),
    (0x00AD, 0x00AD, 1),
    (0x0600, 0x0604, 0),
    (0x06DD, 0x06DD, 0),
    (0x09BE, 0x09BE, 1),
    (0x09D7, 0x09D7, 1),
    (0x0B3E, 0x0B3E, 1),
    (0x0B57, 0x0B57, 1),
    (0x0BBE, 0x0BBE, 1),
    (0x0BD7, 0x0BD7, 1),
    (0x0CC0, 0x0CC0, 1),
    (0x0CC2, 0x0CC2, 1),
    (0x0CC7, 0x0CC8, 1),
    (0x0CCA, 0x0CCB, 1),
    (0x0CD5, 0x0CD6, 1),
    (0x0D3E, 0x0D3E, 1),
    (0x0D4E, 0x0D4E, 1),
    (0x0D57, 0x0D57, 1),
    (0x0DCF, 0x0DCF, 1),
    (0x0DDF, 0x0DDF, 1),
    (0x1715, 0x1715, 1),
    (0x1734, 0x1734, 1),
    (0x17A4, 0x17A4, 1),
    (0x17D8, 0x17D8, 1),
    (0x1B35, 0x1B35, 1),
    (0x1B3B, 0x1B3B, 1),
    (0x1B3D, 0x1B3D, 1),
    (0x1B43, 0x1B44, 1),
    (0x1BAA, 0x1BAA, 1),
    (0x1BF2, 0x1BF3, 1),
    (0x2D7F, 0x2D7F, 0),
    (0x302E, 0x302F, 2),
    (0x3164, 0x3164, 2),
    (0xA8FA, 0xA8FA, 1),
    (0xA953, 0xA953, 1),
    (0xA9C0, 0xA9C0, 1),
    (0xD7B0, 0xD7C6, 1),
    (0xD7CB, 0xD7FB, 1),
    (0xFFA0, 0xFFA0, 1),
    (0xFFF9, 0xFFFB, 0),
    (0x110BD, 0x110BD, 0),
    (0x110CD, 0x110CD, 0),
    (0x111C0, 0x111C0, 1),
    (0x111C2, 0x111C3, 1),
    (0x11235, 0x11235, 1),
    (0x1133E, 0x1133E, 1),
    (0x1134D, 0x1134D, 1),
    (0x11357, 0x11357, 1),
    (0x113B8, 0x113B8, 1),
    (0x113C2, 0x113C2, 1),
    (0x113C5, 0x113C5, 1),
    (0x113C7, 0x113C9, 1),
    (0x113CF, 0x113CF, 1),
    (0x113D1, 0x113D1, 1),
    (0x114B0, 0x114B0, 1),
    (0x114BD, 0x114BD, 1),
    (0x115AF, 0x115AF, 1),
    (0x116B6, 0x116B6, 1),
    (0x11930, 0x11930, 1),
    (0x1193D, 0x1193D, 1),
    (0x1193F, 0x1193F, 1),
    (0x11941, 0x11941, 1),
    (0x11A84, 0x11A89, 1),
    (0x11D46, 0x11D46, 1),
    (0x11F02, 0x11F02, 1),
    (0x11F41, 0x11F41, 1),
    (0x13430, 0x1343F, 0),
    (0x16FF0, 0x16FF1, 2),
    (0x1D165, 0x1D166, 1),
    (0x1D16D, 0x1D172, 1),
];

/// The pinned width of `cp`, if it has one.
#[inline]
pub(super) fn kept_width(cp: u32) -> Option<u8> {
    let index = KEPT.partition_point(|&(_, last, _)| last < cp);
    match KEPT.get(index) {
        Some(&(first, _, width)) if first <= cp => Some(width),
        _ => None,
    }
}
