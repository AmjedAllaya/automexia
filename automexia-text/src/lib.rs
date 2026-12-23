#![forbid(unsafe_code)]
//! The one rule for text that reaches Automexia from outside: files, providers,
//! remote hosts, shells and extensions.
//!
//! Such text must not move the cursor, ring the bell, start an escape sequence,
//! break a line where none is expected, or be read in another order than it is
//! stored. Callers reject it, drop the character or replace it; they do not
//! choose their own set of characters.

/// True for a character that untrusted text may not contain.
///
/// The set is every control character (Unicode `Cc`), the line and paragraph
/// separators, the bidirectional marks, embeddings, overrides and isolates, the
/// zero-width and invisible format characters including the joiners, the
/// deprecated format characters and the byte-order mark.
pub const fn is_forbidden(character: char) -> bool {
    matches!(
        character,
        '\0'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

/// [`is_forbidden`], except that tabs and line feeds are kept, for text that is laid
/// out in lines.
pub const fn is_forbidden_in_lines(character: char) -> bool {
    !matches!(character, '\t' | '\n') && is_forbidden(character)
}

/// The zero-width joiner and non-joiner. They shape emoji sequences and Persian and
/// Indic words, so real file names and real output contain them.
const fn is_joiner(character: char) -> bool {
    matches!(character, '\u{200c}' | '\u{200d}')
}

/// [`is_forbidden`], except that the joiners are kept, for file paths and for text
/// that is only shown to a person. Names, identities and commands use
/// [`is_forbidden`].
pub const fn is_forbidden_in_shown_text(character: char) -> bool {
    !is_joiner(character) && is_forbidden(character)
}

/// [`is_forbidden_in_shown_text`] that also keeps tabs and line feeds.
pub const fn is_forbidden_in_shown_lines(character: char) -> bool {
    !is_joiner(character) && is_forbidden_in_lines(character)
}

#[cfg(test)]
mod tests {
    use super::{
        is_forbidden, is_forbidden_in_lines, is_forbidden_in_shown_lines,
        is_forbidden_in_shown_text,
    };

    /// The set this crate replaced, as most copies spelled it.
    fn previous_rule(character: char) -> bool {
        character.is_control()
            || matches!(
                character,
                '\u{061c}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}'
                    | '\u{feff}'
            )
    }

    fn every_character() -> impl Iterator<Item = char> {
        (0..=u32::from(char::MAX)).filter_map(char::from_u32)
    }

    #[test]
    fn the_set_is_the_previous_rule_plus_the_two_separators() {
        let added: Vec<char> = every_character()
            .filter(|&character| is_forbidden(character) != previous_rule(character))
            .collect();
        assert_eq!(added, ['\u{2028}', '\u{2029}']);
    }

    #[test]
    fn every_control_character_is_unsafe() {
        assert!(every_character()
            .filter(|character| character.is_control())
            .all(is_forbidden));
    }

    #[test]
    fn lines_keep_only_tabs_and_line_feeds() {
        let kept: Vec<char> = every_character()
            .filter(|&character| {
                is_forbidden(character) != is_forbidden_in_lines(character)
            })
            .collect();
        assert_eq!(kept, ['\t', '\n']);
    }

    #[test]
    fn shown_text_keeps_only_the_two_joiners() {
        let kept = |strict: fn(char) -> bool, shown: fn(char) -> bool| {
            every_character()
                .filter(|&character| strict(character) != shown(character))
                .collect::<Vec<char>>()
        };
        let joiners = ['\u{200c}', '\u{200d}'];
        assert_eq!(kept(is_forbidden, is_forbidden_in_shown_text), joiners);
        assert_eq!(
            kept(is_forbidden_in_lines, is_forbidden_in_shown_lines),
            joiners
        );
    }

    #[test]
    fn ordinary_text_is_accepted() {
        assert!(!"Zoë 東京 — a1_./:@~ 🚀".chars().any(is_forbidden));
    }
}
