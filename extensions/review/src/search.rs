//! What a search finds beside pull requests: commits and recorded decisions of
//! the clone the screen was started in, and saved chats.

use std::fs;
use std::io::Read as _;
use std::path::Path;

use automexia_git_screen::git::Git;
use automexia_git_screen::text::printable;

use crate::decision;
use crate::inbox;

/// Most hits of one place.
pub const MAX_HITS: usize = 10;
/// Most bytes of a commit or a record that are read.
const MAX_BYTES: usize = 256 * 1024;
/// Most record files looked through.
const MAX_RECORDS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Commit,
    Decision,
    Chat,
}

impl Place {
    pub fn title(self) -> &'static str {
        match self {
            Self::Commit => "Commits in this folder",
            Self::Decision => "Decisions in this folder",
            Self::Chat => "Saved chats",
        }
    }
}

/// One thing found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub place: Place,
    /// What it is opened by: a commit, a record's file name or a chat's name.
    pub key: String,
    pub title: String,
    pub about: String,
}

/// The saved chats, which the application reaches for the screen. Both say
/// nothing while chats are turned off.
#[derive(Clone, Copy, Debug)]
pub struct Chats {
    pub search: fn(words: &[String]) -> Vec<Hit>,
    pub read: fn(key: &str) -> Result<Vec<String>, String>,
}

/// The plain words of a search, without what only a service understands, such
/// as `repo:acme/web`.
pub fn words(query: &str) -> Vec<String> {
    if inbox::reference(query).is_some() {
        return Vec::new();
    }
    let plain = query.split_whitespace().filter(|word| !word.contains(':'));
    plain.map(str::to_lowercase).collect()
}

/// Commits on any branch whose message holds every word.
fn commits(git: &Git, words: &[String]) -> Vec<Hit> {
    let limit = format!("--max-count={MAX_HITS}");
    let mut arguments = vec![
        "log".to_owned(),
        "--all".to_owned(),
        "--regexp-ignore-case".to_owned(),
        "--fixed-strings".to_owned(),
        "--all-match".to_owned(),
        "--no-show-signature".to_owned(),
        limit,
        "--format=%H%x1f%s%x1f%an%x1f%as".to_owned(),
    ];
    arguments.extend(words.iter().map(|word| format!("--grep={word}")));
    let Ok(listed) = git.read(&arguments, MAX_BYTES) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\u{1f}');
            let (key, title) = (parts.next()?, parts.next()?);
            let (who, when) = (parts.next()?, parts.next()?);
            let short = key.get(..7)?;
            let about = format!("{short} · {who} · {when}");
            Some(Hit {
                place: Place::Commit,
                key: key.to_owned(),
                title: printable(title.as_bytes()),
                about: printable(about.as_bytes()),
            })
        })
        .collect()
}

/// The start of a file, when it is an ordinary one.
fn start_of(path: &Path) -> Option<String> {
    // A link could lead anywhere on this computer.
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(MAX_BYTES as u64).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Recorded decisions holding every word, the newest first.
fn decisions(root: &Path, words: &[String]) -> Vec<Hit> {
    let folder = root.join(decision::FOLDER);
    let Ok(listed) = fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = listed
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".md"))
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    names
        .into_iter()
        .take(MAX_RECORDS)
        .filter_map(|name| {
            let content = start_of(&folder.join(&name))?;
            let lowered = content.to_lowercase();
            if !words.iter().all(|word| lowered.contains(word)) {
                return None;
            }
            let title = content.lines().find_map(|line| line.strip_prefix("# "));
            Some(Hit {
                place: Place::Decision,
                title: printable(title.unwrap_or(&name).as_bytes()),
                about: printable(name.as_bytes()),
                key: name,
            })
        })
        .take(MAX_HITS)
        .collect()
}

/// Everything beside pull requests that holds every word of `query`.
pub fn everywhere(here: Option<&Path>, chats: Option<Chats>, query: &str) -> Vec<Hit> {
    let words = words(query);
    if words.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    if let Some(git) = here.and_then(|here| Git::open(here).ok()) {
        found.extend(commits(&git, &words));
        found.extend(decisions(git.root(), &words));
    }
    if let Some(chats) = chats {
        // What was said in a chat is someone's writing, like the rest.
        let said = (chats.search)(&words).into_iter().take(MAX_HITS);
        found.extend(said.map(|hit| Hit {
            title: printable(hit.title.as_bytes()),
            about: printable(hit.about.as_bytes()),
            ..hit
        }));
    }
    found
}

/// The text of one hit, to read in the screen.
pub fn read(
    here: Option<&Path>,
    chats: Option<Chats>,
    hit: &Hit,
) -> Result<Vec<String>, String> {
    let gone = || "It is not there anymore.".to_owned();
    let git = || here.and_then(|here| Git::open(here).ok()).ok_or_else(gone);
    let text = match hit.place {
        Place::Chat => (chats.ok_or_else(gone)?.read)(&hit.key)?.join("\n"),
        Place::Commit => {
            let commit = &hit.key;
            if commit.is_empty() || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(gone());
            }
            let arguments = [
                "show",
                "--stat",
                "--patch",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-show-signature",
                commit,
                "--",
            ];
            let shown = git()?.read(arguments, MAX_BYTES);
            let shown = shown.map_err(|error| error.to_string())?;
            String::from_utf8_lossy(&shown.stdout).into_owned()
        }
        Place::Decision => {
            // A record's name is a file's, not a path.
            if hit.key.contains(['/', '\\']) {
                return Err(gone());
            }
            let folder = git()?.root().join(decision::FOLDER);
            start_of(&folder.join(&hit.key)).ok_or_else(gone)?
        }
    };
    Ok(text
        .lines()
        .map(|line| printable(line.trim_end().as_bytes()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_words_are_looked_for_here() {
        assert_eq!(
            words("Refresh repo:acme/web author:me TOKEN"),
            ["refresh", "token"]
        );
        assert!(words("is:open").is_empty());
        // A pull request that is named is opened, not searched for.
        assert!(words("acme/web#41").is_empty());
    }
}
