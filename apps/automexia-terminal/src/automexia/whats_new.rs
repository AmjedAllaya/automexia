//! What changed in the releases an update crossed, laid out for the list that
//! shows it. The notes are already bounded plain text.

use automexia_update::{ReleaseNotes, Version};
use unicode_width_ui::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns that fit one row of the list.
const WIDTH: usize = 56;
/// What does not fit in this many rows is left to the release pages.
const MAX_LINES: usize = 400;
const INDENT: &str = "  ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLine {
    pub text: String,
    /// Names what the lines below it belong to.
    pub heading: bool,
}

impl NoteLine {
    pub fn heading(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            heading: true,
        }
    }
}

/// The kept releases that this run crossed: none newer than `running`, and none
/// the person has already seen.
pub fn crossed(
    kept: Vec<ReleaseNotes>,
    running: Version,
    seen: Option<Version>,
) -> Vec<ReleaseNotes> {
    kept.into_iter()
        .filter(|notes| {
            notes.version().is_some_and(|version| {
                version <= running && seen.is_none_or(|seen| version > seen)
            })
        })
        .collect()
}

/// One row per line, each release under its own heading.
pub fn lines(releases: &[ReleaseNotes]) -> Vec<NoteLine> {
    let mut lines = Vec::new();
    for notes in releases {
        let Some(version) = notes.version() else {
            continue;
        };
        let security = if notes.security() {
            " · security update"
        } else {
            ""
        };
        lines.push(NoteLine::heading(format!("Automexia {version}{security}")));
        wrap(notes.summary(), "", "", &mut lines);
        for change in notes.changes() {
            let text = match &change.title {
                Some(title) => format!("{title}: {}", change.text),
                None => change.text.clone(),
            };
            wrap(&text, "• ", INDENT, &mut lines);
        }
        if lines.len() >= MAX_LINES {
            break;
        }
    }
    lines.truncate(MAX_LINES);
    lines
}

/// Breaks `text` between words, and inside a word too long for a row of its own.
fn wrap(text: &str, first: &str, rest: &str, lines: &mut Vec<NoteLine>) {
    let mut line = first.to_owned();
    let mut empty = true;
    let mut push = |line: &mut String| {
        lines.push(NoteLine {
            text: std::mem::replace(line, rest.to_owned()),
            heading: false,
        });
    };
    for word in text.split_whitespace() {
        let gap = usize::from(!empty);
        if !empty && line.width() + gap + word.width() > WIDTH {
            push(&mut line);
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        for character in word.chars() {
            if line.width() + character.width().unwrap_or(0) > WIDTH {
                push(&mut line);
            }
            line.push(character);
        }
        empty = false;
    }
    if !empty {
        push(&mut line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_update::notes::parse_kept;

    /// A version, whether it is a security update, its summary and its changes.
    type Release<'a> = (&'a str, bool, &'a str, &'a [(Option<&'a str>, &'a str)]);

    fn kept(releases: &[Release<'_>]) -> Vec<ReleaseNotes> {
        let releases: Vec<_> = releases
            .iter()
            .map(|(version, security, summary, changes)| {
                let changes: Vec<_> = changes
                    .iter()
                    .map(
                        |(title, text)| serde_json::json!({"title": title, "text": text}),
                    )
                    .collect();
                serde_json::json!({
                    "version": version,
                    "security": security,
                    "summary": summary,
                    "changes": changes,
                })
            })
            .collect();
        let bytes = serde_json::json!({"schema": 1, "releases": releases});
        parse_kept(bytes.to_string().as_bytes()).unwrap()
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn texts(lines: &[NoteLine]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn each_release_has_a_heading_and_its_changes() {
        let lines = lines(&kept(&[
            (
                "1.2.3-alpha",
                true,
                "Safer and quicker.",
                &[(Some("Themes"), "Adds two."), (None, "Fixes one crash.")],
            ),
            ("1.2.2-alpha", false, "The one before.", &[]),
        ]));
        assert_eq!(
            texts(&lines),
            [
                "Automexia 1.2.3-alpha · security update",
                "Safer and quicker.",
                "• Themes: Adds two.",
                "• Fixes one crash.",
                "Automexia 1.2.2-alpha",
                "The one before.",
            ]
        );
        let headings: Vec<bool> = lines.iter().map(|line| line.heading).collect();
        assert_eq!(headings, [true, false, false, false, true, false]);
    }

    #[test]
    fn long_text_is_broken_to_fit_and_loses_nothing() {
        let sentence = "word ".repeat(40);
        let unbroken = "x".repeat(130);
        let wide = "改".repeat(60);
        for text in [sentence.trim_end(), &unbroken, &wide] {
            let lines = lines(&kept(&[("1.2.3-alpha", false, "S.", &[(None, text)])]));
            let rows = texts(&lines)[2..].to_vec();
            assert!(rows.len() > 1);
            assert!(rows.iter().all(|row| row.width() <= WIDTH), "{rows:?}");
            assert!(rows[0].starts_with("• "));
            assert!(rows[1..].iter().all(|row| row.starts_with(INDENT)));
            let joined: String = rows
                .iter()
                .map(|row| row.trim_start_matches("• ").trim_start())
                .collect::<Vec<_>>()
                .join("")
                .replace(' ', "");
            assert_eq!(joined, text.replace(' ', ""));
        }
    }

    #[test]
    fn the_rows_are_bounded() {
        let text = "word ".repeat(700);
        let changes: Vec<(Option<&str>, &str)> = vec![(None, text.trim_end()); 30];
        let release = ("1.2.3-alpha", false, "S.", changes.as_slice());
        assert_eq!(lines(&kept(&[release; 3])).len(), MAX_LINES);
    }

    #[test]
    fn only_unseen_releases_up_to_the_running_one_are_shown() {
        let all = kept(&[
            ("1.2.4-alpha", false, "D", &[]),
            ("1.2.3-alpha", false, "C", &[]),
            ("1.2.2-alpha", false, "B", &[]),
        ]);
        let crossed_to = |running: &str, seen: Option<&str>| -> Vec<String> {
            crossed(all.clone(), version(running), seen.map(version))
                .iter()
                .map(|notes| notes.summary().to_owned())
                .collect()
        };
        assert_eq!(crossed_to("1.2.3-alpha", None), ["C", "B"]);
        assert_eq!(crossed_to("1.2.4-alpha", Some("1.2.2-alpha")), ["D", "C"]);
        assert!(crossed_to("1.2.3-alpha", Some("1.2.3-alpha")).is_empty());
        // Going back to an older version shows nothing newer than it.
        assert!(crossed_to("1.2.1-alpha", None).is_empty());
    }
}
