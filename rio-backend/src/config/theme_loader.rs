//! The one way a theme name becomes a palette. `theme`, `adaptive-theme`,
//! platform overrides and named profiles all resolve through [`load`], so a
//! name means the same palette everywhere.

use super::{
    builtin_themes, product, read_bounded_utf8,
    theme::{is_color_key, Theme},
};
use std::{fmt, path::Path};

const MAX_SHOWN_NAME_CHARS: usize = 64;
const MAX_SHOWN_DETAIL_CHARS: usize = 120;

/// Why a named theme cannot be used, in words a user can act on. File contents
/// are never quoted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeLoadError {
    name: String,
    problem: ThemeProblem,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ThemeProblem {
    NotFound,
    Unreadable(String),
    Invalid {
        line: Option<usize>,
        color: Option<String>,
        detail: String,
    },
}

impl fmt::Display for ThemeLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = shown(&self.name, MAX_SHOWN_NAME_CHARS);
        match &self.problem {
            ThemeProblem::NotFound => {
                let builtins: Vec<_> = builtin_themes::BUILTIN_THEMES
                    .iter()
                    .map(|theme| theme.id)
                    .collect();
                write!(
                    formatter,
                    "Theme \"{name}\" was not found. Add themes/{name}.toml to the \
                     configuration folder, or use a built-in theme: {}.",
                    builtins.join(", ")
                )
            }
            ThemeProblem::Unreadable(reason) => {
                write!(formatter, "Theme \"{name}\": {reason}")
            }
            ThemeProblem::Invalid {
                line,
                color,
                detail,
            } => {
                write!(formatter, "Theme \"{name}\"")?;
                if let Some(line) = line {
                    write!(formatter, ", line {line}")?;
                }
                match color {
                    Some(color) => write!(
                        formatter,
                        ": `{color}` must be a color such as \"#1e90ff\" or \"#1e90ff80\"."
                    ),
                    None => write!(formatter, ": {detail}."),
                }
            }
        }
    }
}

impl std::error::Error for ThemeLoadError {}

/// Bounded text without control or direction-override characters.
fn shown(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|ch| {
            !ch.is_control()
                && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect()
}

/// A name as configuration may write it: dots belong to the name, and a
/// trailing `.toml` is accepted.
fn file_stem(name: &str) -> &str {
    const SUFFIX: &str = ".toml";
    name.len()
        .checked_sub(SUFFIX.len())
        .filter(|split| *split > 0 && name.is_char_boundary(*split))
        .filter(|split| name[*split..].eq_ignore_ascii_case(SUFFIX))
        .map_or(name, |split| &name[..split])
}

/// Load the theme called `name`. A file in `theme_root` wins over the built-in
/// theme of the same name, so an edited copy keeps working. Anything found
/// there, even a dangling link, is reported instead of being replaced by the
/// bundled palette.
pub fn load(theme_root: &Path, name: &str) -> Result<Theme, ThemeLoadError> {
    let stem = file_stem(name);
    let failed = |problem| ThemeLoadError {
        name: stem.to_owned(),
        problem,
    };
    if stem.is_empty() {
        return Err(failed(ThemeProblem::NotFound));
    }
    let path = theme_root.join(format!("{stem}.toml"));
    if std::fs::symlink_metadata(&path).is_ok() {
        let text = read_bounded_utf8(&path, product::MAX_THEME_FILE_BYTES, "theme")
            .map_err(|reason| failed(ThemeProblem::Unreadable(reason)))?;
        return Theme::parse(&text).map_err(|_| failed(diagnose(&text)));
    }
    let builtin =
        builtin_themes::find(stem).ok_or_else(|| failed(ThemeProblem::NotFound))?;
    Theme::parse(builtin.source).map_err(|_| failed(diagnose(builtin.source)))
}

/// Locate the fault in a palette that [`Theme::parse`] rejected.
fn diagnose(text: &str) -> ThemeProblem {
    let Err(error) = toml::from_str::<Theme>(text) else {
        return ThemeProblem::Invalid {
            line: None,
            color: None,
            detail: "not a valid theme".into(),
        };
    };
    let line = error.span().map(|span| {
        let end = span.start.min(text.len());
        1 + text.as_bytes()[..end]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
    });
    let detail = error.message();
    // The color decoder and a non-string value are the two faults that are
    // about one color; syntax and duplicate keys keep the parser's words.
    let color = (detail.starts_with("Error:") || detail.starts_with("invalid type"))
        .then(|| line.and_then(|line| text.lines().nth(line - 1)))
        .flatten()
        .and_then(|line| line.split('=').next())
        .map(|key| key.trim().trim_matches(['"', '\'']))
        .filter(|key| is_color_key(key))
        .map(str::to_owned);
    ThemeProblem::Invalid {
        line,
        color,
        detail: shown(detail, MAX_SHOWN_DETAIL_CHARS),
    }
}

#[cfg(test)]
#[path = "theme_loader_tests.rs"]
mod tests;
