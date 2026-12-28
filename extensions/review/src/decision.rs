//! Decisions taken in a review, kept with the code they are about: one short
//! Markdown file each, committed to the pull request's branch.

use std::fmt::Write as _;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::forge::Error;
use crate::gh::Host;
use crate::inbox::is_repository;
use crate::pull::{ChangedFile, PullRequest};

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

/// Recorded decisions read for one pull request, the newest ones.
pub const READ: usize = 30;
/// Shown of why one was made, in characters.
const MAX_WHY: usize = 300;

/// A decision recorded before, about files a pull request changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub title: String,
    pub path: String,
    /// The start of why.
    pub why: String,
    /// The files both are about.
    pub shared: Vec<String>,
}

/// The newest record files among `names`: each starts with its date.
pub fn newest(mut names: Vec<String>) -> Vec<String> {
    names.retain(|name| name.ends_with(".md"));
    names.sort_unstable_by(|a, b| b.cmp(a));
    names.truncate(READ);
    names
}

/// What the record at `path` says, when it names a file among `changed`.
fn about(path: &str, content: &str, changed: &[ChangedFile]) -> Option<Earlier> {
    let mut title = None;
    let mut files = None;
    let mut why = "";
    for line in content.lines() {
        if title.is_none() {
            title = line.strip_prefix("# ");
        } else if let Some(listed) = line.strip_prefix("- Files: ") {
            files = Some(listed);
        } else if files.is_some() && !line.trim().is_empty() && !line.starts_with("- ") {
            why = line.trim();
            break;
        }
    }
    let files = files?;
    // The list ends in `and 4 more` when it was cut.
    let files = files
        .rsplit_once(" and ")
        .filter(|(_, rest)| rest.ends_with(" more"))
        .map_or(files, |(listed, _)| listed);
    let named: Vec<&str> = files.split(", ").collect();
    let shared: Vec<String> = changed
        .iter()
        .filter(|file| {
            named.contains(&file.path.as_str())
                || file
                    .previous
                    .as_deref()
                    .is_some_and(|previous| named.contains(&previous))
        })
        .map(|file| printable(file.path.as_bytes()))
        .collect();
    let cut = |text: &str, most: usize| {
        printable(text.chars().take(most).collect::<String>().as_bytes())
    };
    (!shared.is_empty()).then(|| Earlier {
        title: cut(title.unwrap_or("A decision"), MAX_TITLE),
        path: printable(path.as_bytes()),
        why: cut(why, MAX_WHY),
        shared,
    })
}

/// The records, newest first, that are about files among `changed`.
pub fn matching(records: &[(String, String)], changed: &[ChangedFile]) -> Vec<Earlier> {
    records
        .iter()
        .filter_map(|(path, content)| about(path, content, changed))
        .collect()
}

/// Every record on the base branch comes back with one question.
const RECORDS: &str = "query($owner:String!,$name:String!,$at:String!){\
repository(owner:$owner,name:$name){object(expression:$at){... on Tree{\
entries{name object{... on Blob{text}}}}}}}";

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: Repository,
}

#[derive(Deserialize)]
struct Repository {
    object: Option<Tree>,
}

#[derive(Default, Deserialize)]
struct Tree {
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    object: Option<Blob>,
}

#[derive(Deserialize)]
struct Blob {
    text: Option<String>,
}

/// The newest records on `base`, as `(path, content)`.
pub(crate) fn on_github(
    host: &dyn Host,
    repository: &str,
    base: &str,
) -> Result<Vec<(String, String)>, Error> {
    let unreadable = || Error::Unreadable("the recorded decisions");
    let (owner, name) = repository
        .split_once('/')
        .filter(|_| is_repository(repository))
        .ok_or_else(unreadable)?;
    let at = format!("{base}:{FOLDER}");
    let answer = host.graphql(
        RECORDS,
        &[("owner", owner), ("name", name), ("at", &at)],
        &[],
    )?;
    let answer: Answer = serde_json::from_slice(&answer).map_err(|_| unreadable())?;
    let entries = answer.data.repository.object.unwrap_or_default().entries;
    let mut texts: std::collections::BTreeMap<String, String> = entries
        .into_iter()
        .filter_map(|entry| Some((entry.name, entry.object?.text?)))
        .collect();
    Ok(newest(texts.keys().cloned().collect())
        .into_iter()
        .filter_map(|name| {
            let text = texts.remove(&name)?;
            Some((format!("{FOLDER}/{name}"), text))
        })
        .collect())
}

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

    fn changed(path: &str, previous: Option<&str>) -> ChangedFile {
        ChangedFile {
            path: path.to_owned(),
            previous: previous.map(str::to_owned),
            added: false,
            removed: false,
            additions: 1,
            deletions: 0,
            patch: None,
        }
    }

    #[test]
    fn a_record_counts_when_it_names_a_changed_file() {
        let record = "# Use passkeys\n\n- Date: 2026-12-23\n- Files: a.rs, b and c.rs and 4 more\n\nFewer\u{1b} requests.\n\nMore.\n";
        let files = [
            changed("moved.rs", Some("a.rs")),
            changed("b and c.rs", None),
        ];
        let found = about("docs/decisions/x.md", record, &files).expect("about them");
        assert_eq!(found.title, "Use passkeys");
        assert_eq!(found.why, "Fewer· requests.");
        assert_eq!(found.shared, ["moved.rs", "b and c.rs"]);
        for silent in ["# No files\n\nWhy.\n", "# Other\n\n- Files: z.rs\n", ""] {
            assert_eq!(about("p", silent, &files), None, "{silent}");
        }
    }

    #[test]
    fn the_newest_records_are_the_ones_read() {
        let mut names: Vec<String> = (0..READ + 5)
            .map(|number| format!("2026-01-01-{number:03}.md"))
            .collect();
        names.push("2027-01-01-latest.md".to_owned());
        names.push("2028-01-01-picture.png".to_owned());
        let kept = newest(names);
        assert_eq!(kept.len(), READ);
        assert_eq!(kept[0], "2027-01-01-latest.md");
    }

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
