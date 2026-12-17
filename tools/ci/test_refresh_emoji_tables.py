#!/usr/bin/env python3
"""Tests for the emoji table generator: parsing, validation and rendering."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

import refresh_emoji_tables as tables

EMOJI_DATA = """\
# Emoji Data
# Version: 18.0.0
0023          ; Emoji                # E0.0   [1] (#️)       NUMBER SIGN
231A..231B    ; Emoji_Presentation   # E0.6   [2] (⌚..⌛)    watch..hourglass done
1F6D8         ; Emoji_Presentation   # E17.0  [1] (🛘)       landslide
1F600         ; Extended_Pictographic # E1.0
"""

VARIATIONS = """\
# Emoji variation sequences
0023 FE0E  ; text style;  # (1.1) NUMBER SIGN
0023 FE0F  ; emoji style; # (1.1) NUMBER SIGN
231A FE0F  ; emoji style; # (1.1) WATCH
231A FE0E  ; text style;  # (1.1) WATCH
"""


class ParsingTests(unittest.TestCase):
    def test_emoji_presentation_reads_single_points_and_ranges_only(self):
        found = tables.parse_emoji_presentation(EMOJI_DATA)
        self.assertEqual(found, {0x231A, 0x231B, 0x1F6D8})

    def test_emoji_presentation_rejects_a_reversed_range(self):
        with self.assertRaises(tables.DataError):
            tables.parse_emoji_presentation("231B..231A ; Emoji_Presentation\n")

    def test_emoji_presentation_rejects_surrogates_and_out_of_range(self):
        for token in ("D800", "110000", "zz", "12"):
            with self.assertRaises(tables.DataError, msg=token):
                tables.parse_emoji_presentation(f"{token} ; Emoji_Presentation\n")

    def test_variation_pairs_are_sorted_with_the_text_selector_first(self):
        self.assertEqual(
            tables.parse_variation_sequences(VARIATIONS),
            [(0x23, 0xFE0E), (0x23, 0xFE0F), (0x231A, 0xFE0E), (0x231A, 0xFE0F)],
        )

    def test_variation_style_must_match_its_selector(self):
        with self.assertRaises(tables.DataError):
            tables.parse_variation_sequences("0023 FE0E ; emoji style;\n")

    def test_variation_rejects_unknown_selectors_and_extra_fields(self):
        for line in (
            "0023 FE00 ; text style;\n",
            "0023 ; text style;\n",
            "0023 FE0E 0020 ; text style;\n",
        ):
            with self.assertRaises(tables.DataError, msg=line):
                tables.parse_variation_sequences(line)

    def test_variation_rejects_a_duplicate_sequence(self):
        with self.assertRaises(tables.DataError):
            tables.parse_variation_sequences(
                "0023 FE0E ; text style;\n0023 FE0E ; text style;\n"
            )

    def test_both_version_header_styles_are_understood(self):
        self.assertEqual(tables.declared_version("# Version: 18.0.0\n"), (18, 0))
        self.assertEqual(
            tables.declared_version(
                "# Emoji Data\n# Used with Emoji Version 16.0 and subsequent\n"
            ),
            (16, 0),
        )
        with self.assertRaises(tables.DataError):
            tables.declared_version("# nothing to see\n")

    def test_oversized_input_is_refused_before_it_is_read(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "big.txt"
            path.write_bytes(b"#" * (tables.MAX_INPUT_BYTES + 1))
            with self.assertRaises(tables.DataError):
                tables.read_bounded(path)


class RenderingTests(unittest.TestCase):
    def test_entries_carry_default_and_explicit_presentation(self):
        presentation = tables.parse_emoji_presentation(EMOJI_DATA)
        pairs = tables.parse_variation_sequences(VARIATIONS)
        text = tables.render_variation_map(pairs, presentation, "18.0.0")
        self.assertIn("Unicode version 18.0.0", text)
        self.assertIn(
            '    "#\\u{fe0e}" => (Presentation::Text, Presentation::Text),\n', text
        )
        self.assertIn(
            '    "#\\u{fe0f}" => (Presentation::Text, Presentation::Emoji),\n', text
        )
        self.assertIn(
            '    "\u231a\\u{fe0e}" => (Presentation::Emoji, Presentation::Text),\n',
            text,
        )
        self.assertIn(
            '    "\u231a\\u{fe0f}" => (Presentation::Emoji, Presentation::Emoji),\n',
            text,
        )
        self.assertTrue(text.endswith("};\n"))
        self.assertEqual(text.count(" => "), 4)

    def test_keys_that_need_escaping_are_refused(self):
        for base in (0x22, 0x5C, 0x0A, 0x7F):
            with self.assertRaises(tables.DataError, msg=hex(base)):
                tables.rust_string_key(base, tables.TEXT_SELECTOR)


if __name__ == "__main__":
    unittest.main()
