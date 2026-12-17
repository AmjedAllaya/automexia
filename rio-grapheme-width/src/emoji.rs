// Forked verbatim (modulo module paths) from
// https://github.com/wezterm/wezterm/blob/main/wezterm-char-props/src/emoji.rs
// (MIT, Copyright (c) 2018-Present Wez Furlong).

use crate::emoji_variation::VARIATION_MAP;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Presentation {
    Text,
    Emoji,
}

impl Presentation {
    /// Returns the default presentation followed
    /// by the explicit presentation if specified
    /// by a variation selector
    pub fn for_grapheme(s: &str) -> (Self, Option<Self>) {
        if let Some((a, b)) = VARIATION_MAP.get(s) {
            return (*a, Some(*b));
        }
        let mut presentation = Self::Text;
        for c in s.chars() {
            if Self::for_char(c) == Self::Emoji {
                presentation = Self::Emoji;
                break;
            }
            // Note that `c` may be some other combining
            // sequence that doesn't definitively indicate
            // that we're text, so we only positively
            // change presentation when we identify an
            // emoji char.
        }
        (presentation, None)
    }

    pub fn for_char(c: char) -> Self {
        if crate::emoji_presentation::EMOJI_PRESENTATION.contains_u32(c as u32) {
            Self::Emoji
        } else {
            Self::Text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Presentation;
    use crate::emoji_variation::VARIATION_MAP;

    #[test]
    fn every_generated_variation_has_an_exact_lookup_and_rejects_suffixes() {
        let table = &crate::emoji_variation::VARIATION_MAP;
        // Enumerating the source entries is independent of the hash lookup:
        // the PHF 0.14 update compiled but silently lost known Unicode keys.
        assert_eq!(table.entries.len(), 742);
        for (key, expected) in table.entries {
            assert_eq!(table.get(key), Some(expected), "variation {key:?}");
            assert_eq!(
                Presentation::for_grapheme(key),
                (expected.0, Some(expected.1))
            );
            #[cfg(feature = "std")]
            assert_eq!(table.get(&format!("{key}x")), None);
        }
        for absent in ["", "plain", "\u{fe0e}", "\u{fe0f}", "a\u{fe0f}"] {
            assert_eq!(table.get(absent), None);
        }
    }

    fn sequence(base: char, selector: char, buf: &mut [u8; 8]) -> &str {
        let first = base.encode_utf8(buf).len();
        let second = selector.encode_utf8(&mut buf[first..]).len();
        core::str::from_utf8(&buf[..first + second]).unwrap()
    }

    #[test]
    fn variation_table_agrees_with_the_presentation_table() {
        // Both tables come from one Unicode release. A base's default
        // presentation in the variation table must be the one the
        // Emoji_Presentation set reports, or only one of them was refreshed.
        let mut text = 0;
        let mut emoji = 0;
        for (key, (default, explicit)) in VARIATION_MAP.entries() {
            let mut chars = key.chars();
            let base = chars.next().unwrap();
            let selector = chars.next().unwrap();
            assert_eq!(chars.next(), None, "{key:?} is a base and one selector");
            assert_eq!(
                *default,
                Presentation::for_char(base),
                "U+{:04X}",
                base as u32
            );
            match selector {
                '\u{FE0E}' => {
                    assert_eq!(*explicit, Presentation::Text);
                    text += 1;
                }
                '\u{FE0F}' => {
                    assert_eq!(*explicit, Presentation::Emoji);
                    emoji += 1;
                }
                other => panic!("U+{:04X} is not a presentation selector", other as u32),
            }
        }
        // Every base is listed with both selectors.
        assert_eq!((text, emoji), (371, 371));
    }

    #[test]
    fn emoji_added_after_unicode_16_default_to_emoji_presentation() {
        let added = [
            0x1F6D8, 0x1F6D9, 0x1FA8A, 0x1FA8B, 0x1FA8C, 0x1FA8D, 0x1FA8E, 0x1FAC8,
            0x1FACC, 0x1FACD, 0x1FADD, 0x1FAEA, 0x1FAEB, 0x1FAEF, 0x1FAF9, 0x1FAFA,
        ];
        for code in added {
            let c = char::from_u32(code).unwrap();
            assert_eq!(
                Presentation::for_char(c),
                Presentation::Emoji,
                "U+{code:04X}"
            );
            let mut buf = [0u8; 4];
            assert_eq!(
                Presentation::for_grapheme(c.encode_utf8(&mut buf)),
                (Presentation::Emoji, None),
                "U+{code:04X}"
            );
        }
        // Neighbours that are unassigned, text-default or not emoji at all
        // stay text. Update these when a later release assigns them.
        for code in [0x1FAC7, 0x1FADE, 0x1FAFB, 0x1FAFF, 0xA9, 0x2764, 0x61] {
            let c = char::from_u32(code).unwrap();
            assert_eq!(
                Presentation::for_char(c),
                Presentation::Text,
                "U+{code:04X}"
            );
        }
    }

    #[test]
    fn default_emoji_added_to_the_variation_file_in_unicode_16_have_sequences() {
        // These 17 default to emoji presentation. Unicode 16 lists both a text
        // and an emoji sequence for each; the table used to stop short of them.
        let bases = [
            0x23EB, 0x23EC, 0x23F0, 0x26CE, 0x2705, 0x270A, 0x270B, 0x2728, 0x274C,
            0x274E, 0x2754, 0x2755, 0x2795, 0x2796, 0x2797, 0x27B0, 0x27BF,
        ];
        for code in bases {
            let base = char::from_u32(code).unwrap();
            let mut buf = [0u8; 8];
            assert_eq!(
                Presentation::for_grapheme(sequence(base, '\u{FE0E}', &mut buf)),
                (Presentation::Emoji, Some(Presentation::Text)),
                "U+{code:04X} + VS15"
            );
            assert_eq!(
                Presentation::for_grapheme(sequence(base, '\u{FE0F}', &mut buf)),
                (Presentation::Emoji, Some(Presentation::Emoji)),
                "U+{code:04X} + VS16"
            );
        }
    }

    #[test]
    fn generated_variation_map_matches_its_phf_runtime() {
        assert_eq!(
            Presentation::for_grapheme("\u{1F39F}\u{FE0F}"),
            (Presentation::Text, Some(Presentation::Emoji))
        );
        assert_eq!(
            Presentation::for_grapheme("\u{1F44D}\u{FE0E}"),
            (Presentation::Emoji, Some(Presentation::Text))
        );
    }
}
