//! Decisions taken in a review, kept with the code they are about: one short
//! Markdown file each, committed to the pull request's branch.

use std::fmt::Write as _;

use crate::pull::PullRequest;

/// Where they are kept in the repository.
pub const FOLDER: &str = "docs/decisions";
/// Longest of what is written about one.
pub const MAX_WRITTEN: usize = 8 * 1024;
pub const THERE: &str =
    "A decision with this name is there already; change its first line.";
/// Longest of its first line and of the name made from it, in characters.
const MAX_TITLE: usize = 100;
const MAX_NAME: usize = 60;
/// Most files of the pull request a decision names.
const NAMED_FILES: usize = 20;

/// The file that records one decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// What was decided, in one line.
    pub title: String,
    pub path: String,
    pub content: String,
}

/// `2026-12-23` for the day `seconds` after 1970 falls in, in UTC.
pub fn date(seconds: u64) -> String {
    // Howard Hinnant's days-to-civil-date arithmetic.
    let days = i64::try_from(seconds / 86_400).unwrap_or(0) + 719_468;
    let era = days / 146_097;
    let of_era = days - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A file name made of the words of `title`, in any language.
fn name(title: &str) -> String {
    let mut name = String::new();
    let words = title
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty());
    for word in words {
        let next = name.chars().count() + word.chars().count() + 1;
        if next > MAX_NAME && !name.is_empty() {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.extend(word.chars().take(MAX_NAME).flat_map(char::to_lowercase));
    }
    if name.is_empty() {
        name.push_str("decision");
    }
    name
}

/// The record of `written` about `pull` on the day of `now`: its first line
/// says what was decided, the rest why. `None` when nothing was written.
pub fn record(pull: &PullRequest, written: &str, now: u64) -> Option<Record> {
    let written = written.trim();
    let (first, why) = written.split_once('\n').unwrap_or((written, ""));
    let title: String = first
        .trim_start_matches('#')
        .trim()
        .chars()
        .take(MAX_TITLE)
        .collect();
    if title.is_empty() || written.len() > MAX_WRITTEN {
        return None;
    }
    let day = date(now);
    let mut content = format!(
        "# {title}\n\n- Date: {day}\n- Pull request: {}\n",
        pull.reference()
    );
    let files: Vec<&str> = pull
        .files
        .iter()
        .take(NAMED_FILES)
        .map(|file| file.path.as_str())
        .collect();
    if !files.is_empty() {
        let more = pull.files.len() - files.len();
        let _ = write!(content, "- Files: {}", files.join(", "));
        if more > 0 {
            let _ = write!(content, " and {more} more");
        }
        content.push('\n');
    }
    let why = why.trim();
    if !why.is_empty() {
        let _ = write!(content, "\n{why}\n");
    }
    let path = format!("{FOLDER}/{day}-{}.md", name(&title));
    Some(Record {
        title,
        path,
        content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_written_as_the_calendar_has_them() {
        for (seconds, day) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (1_735_689_599, "2024-12-31"),
            (1_798_016_400, "2026-12-23"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(date(seconds), day);
        }
    }

    #[test]
    fn a_name_is_made_of_the_words_in_any_language() {
        assert_eq!(
            name("Use passkeys, keep e-mail!"),
            "use-passkeys-keep-e-mail"
        );
        assert_eq!(name("Garder la clé à côté"), "garder-la-clé-à-côté");
        assert_eq!(name("../../etc"), "etc");
        assert_eq!(name("?!"), "decision");
        assert!(name(&"long words ".repeat(20)).chars().count() <= MAX_NAME);
        assert_eq!(name(&"x".repeat(200)).chars().count(), MAX_NAME);
    }
}
