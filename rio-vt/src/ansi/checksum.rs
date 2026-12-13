//! DECRQCRA (request checksum of a rectangular area) and XTCHECKSUM (choose how
//! that checksum is calculated).
//!
//! A program can ask the terminal for a 16-bit checksum of any rectangle of the
//! screen. Asked one cell at a time, the checksum reads the screen back, which is
//! how terminal conformance suites check what a sequence drew. It is also how
//! text a program did not write could be read out of the screen, so the terminal
//! answers only when the host has opted in; this module holds the arithmetic and
//! leaves that decision to the owner of the terminal.
//!
//! The calculation follows xterm's `xtermCheckRect`, which this repository
//! cannot compare with a real VT420 either. Two things differ from xterm and are
//! worth knowing when reading a result:
//!
//! - Blink and character protection (DECSCA) are not stored by this terminal,
//!   so their attribute bits are never added.
//! - Combining marks are not added to the DEC (8-bit) sum.

use crate::crosswords::style::StyleFlags;
use bitflags::bitflags;

bitflags! {
    /// The XTCHECKSUM (`CSI Ps # y`) bits, xterm's `checksumExtension`. The
    /// empty set is the DEC checksum, which is also what a full reset restores.
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct ChecksumFlags: u8 {
        /// Do not negate the result.
        const POSITIVE      = 1 << 0;
        /// Do not add the VT100 video attributes to each cell.
        const NO_ATTRIBUTES = 1 << 1;
        /// Do not omit blanks. The DEC checksum counts a plain space only when
        /// it is the first cell of the rectangle.
        const NO_TRIM       = 1 << 2;
        /// Count cells that were never written as spaces instead of skipping
        /// them.
        const UNDRAWN       = 1 << 3;
        /// Use the whole code point instead of the DEC 8-bit value. The right
        /// half of a wide character is skipped.
        const FULL          = 1 << 4;
    }
}

impl ChecksumFlags {
    /// The flags selected by an XTCHECKSUM parameter. Bits beyond the five
    /// known ones are ignored, as in xterm.
    pub fn from_param(param: u16) -> Self {
        Self::from_bits_truncate((param & 0x1f) as u8)
    }
}

/// What a cell contributes before attributes are added.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellValue {
    /// Not counted at all.
    Skip,
    /// The cell was never written.
    Undrawn,
    /// The value of the character.
    Value(u16),
}

/// The value of a cell's character.
///
/// `spacer_tail` is the right half of a wide character. xterm stores a
/// placeholder outside 8 bits there, so the DEC checksum counts it as ESC.
pub fn cell_value(c: char, spacer_tail: bool, flags: ChecksumFlags) -> CellValue {
    if spacer_tail {
        return if flags.contains(ChecksumFlags::FULL) {
            CellValue::Skip
        } else {
            CellValue::Value(0x1b)
        };
    }
    if c == '\0' {
        return CellValue::Undrawn;
    }

    let code_point = c as u32;
    if flags.contains(ChecksumFlags::FULL) {
        return CellValue::Value(code_point as u16);
    }

    // The DEC 8-bit value, as xterm's `xtermCharSetDec` yields it for the ASCII
    // set. Anything outside 8 bits counts as ESC.
    CellValue::Value(match code_point {
        0x7f | 0xff => 0,
        0x20..=0x7e | 0x80..=0x9f | 0xa1..=0xfe => (code_point & 0x7f) as u16,
        _ => 0x1b,
    })
}

/// The VT100 video attributes xterm adds to each cell. Blink and protection
/// are not stored by this terminal and so are never added.
pub fn attribute_bits(style: StyleFlags) -> u16 {
    let mut bits = 0;
    if style.contains(StyleFlags::HIDDEN) {
        bits += 0x08;
    }
    if style.intersects(StyleFlags::ALL_UNDERLINES) {
        bits += 0x10;
    }
    if style.contains(StyleFlags::INVERSE) {
        bits += 0x20;
    }
    if style.contains(StyleFlags::BOLD) {
        bits += 0x80;
    }
    bits
}

/// Attributes that xterm does not add to the sum but that still keep a space
/// from being trimmed.
pub fn keeps_blank(style: StyleFlags) -> bool {
    style.intersects(
        StyleFlags::DIM
            | StyleFlags::ITALIC
            | StyleFlags::STRIKEOUT
            | StyleFlags::DOUBLE_UNDERLINE,
    )
}

/// A running checksum over the cells of a rectangle, in reading order.
#[derive(Clone, Copy, Debug)]
pub struct Checksum {
    flags: ChecksumFlags,
    sum: u16,
    first: bool,
}

impl Checksum {
    pub fn new(flags: ChecksumFlags) -> Self {
        Self {
            flags,
            sum: 0,
            first: true,
        }
    }

    /// Add the next cell. `style` is the cell's style flags and `spacer_tail`
    /// marks the right half of a wide character.
    pub fn add(&mut self, c: char, spacer_tail: bool, style: StyleFlags) {
        let flags = self.flags;
        let mut value = match cell_value(c, spacer_tail, flags) {
            CellValue::Skip => return,
            CellValue::Undrawn => {
                if flags.intersects(ChecksumFlags::NO_TRIM | ChecksumFlags::UNDRAWN) {
                    u16::from(b' ')
                } else {
                    return;
                }
            }
            CellValue::Value(value) => value,
        };
        if !flags.contains(ChecksumFlags::NO_ATTRIBUTES) {
            value = value.wrapping_add(attribute_bits(style));
        }

        // The DEC checksum omits plain spaces except the first cell counted.
        if flags.contains(ChecksumFlags::NO_TRIM)
            || self.first
            || value != u16::from(b' ')
            || keeps_blank(style)
        {
            self.sum = self.sum.wrapping_add(value);
        }
        self.first = false;
    }

    /// The 16-bit checksum.
    pub fn finish(self) -> u16 {
        if self.flags.contains(ChecksumFlags::POSITIVE) {
            self.sum
        } else {
            0u16.wrapping_sub(self.sum)
        }
    }
}

/// The reply to DECRQCRA: `DCS Pi ! ~ XXXX ST`.
pub fn report(id: u16, sum: u16) -> String {
    format!("\x1bP{id}!~{sum:04X}\x1b\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(flags: ChecksumFlags, cells: &[(char, StyleFlags)]) -> u16 {
        let mut checksum = Checksum::new(flags);
        for &(c, style) in cells {
            checksum.add(c, false, style);
        }
        checksum.finish()
    }

    fn plain(text: &str) -> Vec<(char, StyleFlags)> {
        text.chars().map(|c| (c, StyleFlags::empty())).collect()
    }

    #[test]
    fn the_dec_checksum_is_the_negated_sum() {
        // "hello" sums to 0x214; the DEC checksum negates it.
        assert_eq!(sum(ChecksumFlags::empty(), &plain("hello")), 0xfdec);
    }

    #[test]
    fn the_positive_flag_keeps_the_sum() {
        assert_eq!(sum(ChecksumFlags::POSITIVE, &plain("hello")), 0x0214);
    }

    #[test]
    fn dec_trims_blanks_except_the_first_cell() {
        // Only the leading space and the letter count.
        assert_eq!(sum(ChecksumFlags::POSITIVE, &plain(" a  b ")), 32 + 97 + 98);
        assert_eq!(sum(ChecksumFlags::POSITIVE, &plain("a  b ")), 97 + 98);
        // With no trimming, every blank counts.
        let flags = ChecksumFlags::POSITIVE | ChecksumFlags::NO_TRIM;
        assert_eq!(sum(flags, &plain("a  b ")), 97 + 32 + 32 + 98 + 32);
    }

    #[test]
    fn attributes_are_added_unless_suppressed() {
        let bold = [('a', StyleFlags::BOLD)];
        assert_eq!(sum(ChecksumFlags::POSITIVE, &bold), 97 + 0x80);
        let flags = ChecksumFlags::POSITIVE | ChecksumFlags::NO_ATTRIBUTES;
        assert_eq!(sum(flags, &bold), 97);
    }

    #[test]
    fn each_video_attribute_has_its_bit() {
        assert_eq!(attribute_bits(StyleFlags::HIDDEN), 0x08);
        assert_eq!(attribute_bits(StyleFlags::UNDERLINE), 0x10);
        assert_eq!(attribute_bits(StyleFlags::DOUBLE_UNDERLINE), 0x10);
        assert_eq!(attribute_bits(StyleFlags::UNDERCURL), 0x10);
        assert_eq!(attribute_bits(StyleFlags::INVERSE), 0x20);
        assert_eq!(attribute_bits(StyleFlags::BOLD), 0x80);
        assert_eq!(
            attribute_bits(StyleFlags::BOLD | StyleFlags::INVERSE | StyleFlags::HIDDEN),
            0xa8
        );
        // Attributes xterm does not encode.
        assert_eq!(attribute_bits(StyleFlags::ITALIC | StyleFlags::DIM), 0);
        assert_eq!(attribute_bits(StyleFlags::empty()), 0);
    }

    #[test]
    fn an_attributed_blank_is_not_trimmed() {
        // The second space carries inverse video, so it is no longer a plain
        // space and counts with its attribute.
        let cells = [('a', StyleFlags::empty()), (' ', StyleFlags::INVERSE)];
        assert_eq!(sum(ChecksumFlags::POSITIVE, &cells), 97 + 32 + 0x20);
    }

    #[test]
    fn a_styled_blank_without_a_checksum_attribute_is_kept() {
        let cells = [('a', StyleFlags::empty()), (' ', StyleFlags::ITALIC)];
        assert_eq!(sum(ChecksumFlags::POSITIVE, &cells), 97 + 32);
        let cells = [('a', StyleFlags::empty()), (' ', StyleFlags::empty())];
        assert_eq!(sum(ChecksumFlags::POSITIVE, &cells), 97);
    }

    #[test]
    fn undrawn_cells_are_skipped_unless_asked_for() {
        let cells = [('a', StyleFlags::empty()), ('\0', StyleFlags::empty())];
        assert_eq!(sum(ChecksumFlags::POSITIVE, &cells), 97);
        assert_eq!(
            sum(ChecksumFlags::POSITIVE | ChecksumFlags::UNDRAWN, &cells),
            97
        );
        // The undrawn cell counts as a space, which DEC still trims; no-trim
        // keeps it.
        assert_eq!(
            sum(ChecksumFlags::POSITIVE | ChecksumFlags::NO_TRIM, &cells),
            97 + 32
        );
        // As the first cell it counts as the leading space.
        let leading = [('\0', StyleFlags::empty()), ('a', StyleFlags::empty())];
        assert_eq!(
            sum(ChecksumFlags::POSITIVE | ChecksumFlags::UNDRAWN, &leading),
            32 + 97
        );
    }

    #[test]
    fn dec_values_follow_the_eight_bit_rules() {
        let dec = ChecksumFlags::empty();
        assert_eq!(cell_value('a', false, dec), CellValue::Value(97));
        // The delete character and 0xff count as zero.
        assert_eq!(cell_value('\u{7f}', false, dec), CellValue::Value(0));
        assert_eq!(cell_value('\u{ff}', false, dec), CellValue::Value(0));
        // The upper half is masked to 7 bits.
        assert_eq!(cell_value('\u{a1}', false, dec), CellValue::Value(0x21));
        assert_eq!(cell_value('\u{fe}', false, dec), CellValue::Value(0x7e));
        // Anything outside 8 bits counts as ESC.
        assert_eq!(cell_value('λ', false, dec), CellValue::Value(0x1b));
        assert_eq!(cell_value('😀', false, dec), CellValue::Value(0x1b));
        // A control character below space is not text.
        assert_eq!(cell_value('\u{01}', false, dec), CellValue::Value(0x1b));
    }

    #[test]
    fn full_values_use_the_code_point() {
        let full = ChecksumFlags::FULL;
        assert_eq!(cell_value('a', false, full), CellValue::Value(97));
        assert_eq!(cell_value('λ', false, full), CellValue::Value(0x3bb));
        // Truncated to 16 bits for code points above the BMP.
        assert_eq!(cell_value('😀', false, full), CellValue::Value(0xf600));
    }

    #[test]
    fn the_right_half_of_a_wide_character_depends_on_the_mode() {
        assert_eq!(
            cell_value(' ', true, ChecksumFlags::empty()),
            CellValue::Value(0x1b)
        );
        assert_eq!(cell_value(' ', true, ChecksumFlags::FULL), CellValue::Skip);
    }

    #[test]
    fn the_sum_wraps_at_sixteen_bits() {
        let flags =
            ChecksumFlags::POSITIVE | ChecksumFlags::FULL | ChecksumFlags::NO_TRIM;
        let cells = vec![('\u{ffff}', StyleFlags::empty()); 3];
        assert_eq!(sum(flags, &cells), 0xfffd);
        // And negation wraps too: the negation of zero is zero.
        assert_eq!(sum(ChecksumFlags::empty(), &[]), 0);
    }

    #[test]
    fn xterm_flags_ignore_bits_beyond_the_known_five() {
        assert_eq!(ChecksumFlags::from_param(0), ChecksumFlags::empty());
        assert_eq!(ChecksumFlags::from_param(0x1f), ChecksumFlags::all());
        assert_eq!(ChecksumFlags::from_param(0x20), ChecksumFlags::empty());
        assert_eq!(ChecksumFlags::from_param(0xffff), ChecksumFlags::all());
        // The set esctest asks xterm for: positive, no attributes, no trim,
        // full.
        assert_eq!(
            ChecksumFlags::from_param(23),
            ChecksumFlags::POSITIVE
                | ChecksumFlags::NO_ATTRIBUTES
                | ChecksumFlags::NO_TRIM
                | ChecksumFlags::FULL
        );
    }

    #[test]
    fn the_report_is_a_dcs_with_four_hex_digits() {
        assert_eq!(report(1, 0x1a), "\x1bP1!~001A\x1b\\");
        assert_eq!(report(65535, 0xffff), "\x1bP65535!~FFFF\x1b\\");
        assert_eq!(report(0, 0), "\x1bP0!~0000\x1b\\");
    }
}
