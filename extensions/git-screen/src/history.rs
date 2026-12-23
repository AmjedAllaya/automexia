//! The repository's commits: a page of the log, and what one commit changed.

use std::ffi::OsString;

use crate::actions::Failure;
use crate::diff::{self, Diff, DiffLine, LineKind, MAX_DIFF_BYTES};
use crate::git::{Git, MAX_ANSWER_BYTES};
use crate::text::printable;

/// Commits read at a time.
pub const PAGE: usize = 300;
/// Most bytes of one page of the log.
const MAX_LOG_BYTES: usize = 4 * 1024 * 1024;
/// How far back a search through changed lines looks.
pub const LINE_SEARCH_DEPTH: usize = 5_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub merge: bool,
    /// Seconds since 1970.
    pub at: u64,
    pub author: String,
    pub title: String,
    /// Branches and tags that point here.
    pub names: String,
}

/// One line of the log: a commit, or only the graph between two of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub graph: String,
    pub commit: Option<Commit>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    pub entries: Vec<Entry>,
    /// Older commits exist than the ones read.
    pub more: bool,
}

/// What a search asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query<'a> {
    Everything,
    /// Words of the message, or the start of a commit's hash.
    Words(&'a str),
    Author(&'a str),
    /// Part of a file's path.
    File(&'a str),
    /// Text that a commit added or removed.
    Line(&'a str),
}

impl<'a> Query<'a> {
    pub fn parse(typed: &'a str) -> Self {
        let typed = typed.trim();
        let after = |start: &str| typed.strip_prefix(start).map(str::trim);
        let query = if let Some(name) = after("author:") {
            Self::Author(name)
        } else if let Some(path) = after("file:") {
            Self::File(path)
        } else if let Some(text) = after("line:") {
            Self::Line(text)
        } else {
            Self::Words(typed)
        };
        match query {
            Self::Words("") | Self::Author("") | Self::File("") | Self::Line("") => {
                Self::Everything
            }
            other => other,
        }
    }
}

/// Parse `git log` output written with [`FORMAT`], with or without `--graph`.
pub fn parse_log(output: &[u8], limit: usize) -> Log {
    let mut log = Log::default();
    let mut commits = 0;
    for line in output.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let mut fields = line.split(|byte| *byte == 0);
        let graph = printable(fields.next().unwrap_or_default());
        let text = |field: Option<&[u8]>| field.map(printable);
        let commit = (|| {
            let hash = text(fields.next())?;
            let short = text(fields.next())?;
            let at = text(fields.next())?.parse().ok()?;
            let parents = text(fields.next())?;
            Some(Commit {
                hash,
                short,
                merge: parents.contains(' '),
                at,
                author: text(fields.next())?,
                names: text(fields.next())?,
                title: text(fields.next())?,
            })
        })();
        if commit.is_some() {
            if commits == limit {
                log.more = true;
                break;
            }
            commits += 1;
        }
        log.entries.push(Entry { graph, commit });
    }
    log
}

/// Hash, short hash, time, parents, author, names and title, each after a NUL.
const FORMAT: &str = "--pretty=format:%x00%H%x00%h%x00%at%x00%P%x00%an%x00%D%x00%s";

/// A glob that matches any path holding `part`.
fn path_holding(part: &str) -> String {
    let mut pattern = String::from(":(icase)*");
    for character in part.chars() {
        if matches!(character, '*' | '?' | '[' | '\\') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('*');
    pattern
}

fn verified(git: &Git, name: &str) -> Result<Option<String>, Failure> {
    let name = format!("{name}^{{commit}}");
    Ok(git.answer([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &name,
    ])?)
}

/// The newest `limit` commits that match `typed`, of this branch and its
/// remote branch, or of every branch.
pub fn read(git: &Git, typed: &str, every: bool, limit: usize) -> Result<Log, Failure> {
    if verified(git, "HEAD")?.is_none() {
        return Ok(Log::default());
    }
    let query = Query::parse(typed);
    let mut arguments: Vec<OsString> = [
        "log",
        "--no-color",
        "--no-show-signature",
        "--decorate=short",
        FORMAT,
    ]
    .map(OsString::from)
    .to_vec();
    arguments.push(format!("--max-count={}", limit.saturating_add(1)).into());
    // A commit's hash typed as the words shows that commit.
    if let Query::Words(words) = query {
        let hexadecimal =
            words.len() >= 4 && words.bytes().all(|b| b.is_ascii_hexdigit());
        if let Some(hash) = verified(git, words)?.filter(|_| hexadecimal) {
            arguments.extend(["--no-walk".into(), hash.into()]);
            let captured = git.read(arguments, MAX_LOG_BYTES)?;
            return Ok(parse_log(&captured.stdout, limit));
        }
    }
    let mut paths = None;
    match query {
        Query::Everything => arguments.push("--graph".into()),
        Query::Words(words) => arguments.extend([
            "--regexp-ignore-case".into(),
            "--fixed-strings".into(),
            format!("--grep={words}").into(),
        ]),
        Query::Author(name) => arguments.extend([
            "--regexp-ignore-case".into(),
            "--fixed-strings".into(),
            format!("--author={name}").into(),
        ]),
        Query::File(part) => paths = Some(path_holding(part)),
        Query::Line(text) => arguments.push(format!("-S{text}").into()),
    }
    arguments.push("HEAD".into());
    if every {
        arguments.extend(["--branches".into(), "--remotes".into()]);
    } else if verified(git, "@{upstream}")?.is_some() {
        arguments.push("@{upstream}".into());
    }
    if matches!(query, Query::Line(_)) {
        let beyond = format!("--skip={LINE_SEARCH_DEPTH}");
        if let Some(old) = git.answer(["rev-list", "--max-count=1", &beyond, "HEAD"])? {
            arguments.push(format!("^{old}").into());
        }
    }
    arguments.push("--".into());
    arguments.extend(paths.map(OsString::from));
    let captured = git.read(arguments, MAX_LOG_BYTES)?;
    let mut log = parse_log(&captured.stdout, limit);
    log.more |= captured.truncated;
    Ok(log)
}

/// A commit's message and what it changed, compared with its first parent.
pub fn show(git: &Git, commit: &Commit) -> Result<Diff, Failure> {
    let about = git.read(
        [
            "log",
            "--max-count=1",
            "--no-color",
            "--no-show-signature",
            "--date=format:%Y-%m-%d %H:%M",
            "--pretty=format:commit %H%n%an <%ae>   %ad%n%n%B",
            &commit.hash,
            "--",
        ],
        MAX_ANSWER_BYTES,
    )?;
    let mut shown = Diff::default();
    for line in about.stdout.trim_ascii_end().split(|byte| *byte == b'\n') {
        shown.lines.push(DiffLine {
            kind: LineKind::Context,
            text: printable(line),
        });
    }
    let mut arguments: Vec<OsString> = [
        "diff-tree",
        "--patch",
        "--stat=100",
        "--root",
        "--no-commit-id",
        "-M",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
    ]
    .map(OsString::from)
    .to_vec();
    if commit.merge {
        arguments.push(format!("{}^1", commit.hash).into());
    }
    arguments.push((&commit.hash).into());
    arguments.push("--".into());
    let captured = git.read(arguments, MAX_DIFF_BYTES)?;
    shown.lines.push(DiffLine {
        kind: LineKind::Context,
        text: String::new(),
    });
    shown
        .lines
        .extend(diff::parse_files(&captured.stdout, captured.truncated).lines);
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_is_read_with_and_without_a_graph() {
        let output = b"* \0aaaa\0aa\x007\0bbbb cccc\0Dana\0HEAD -> main\0Merge\n\
                       |\\  \n\
                       | * \0bbbb\0bb\x006\0\0Ko\0\0Fix \x1b[31m\n";
        let log = parse_log(output, 10);
        assert_eq!(log.entries.len(), 3);
        let first = log.entries[0].commit.as_ref().expect("a commit");
        assert!(first.merge);
        assert_eq!((first.at, first.title.as_str()), (7, "Merge"));
        assert_eq!(log.entries[1].commit, None);
        assert_eq!(log.entries[1].graph, "|\\  ");
        let last = log.entries[2].commit.as_ref().expect("a commit");
        assert_eq!(last.title, "Fix ·[31m");
        assert!(!log.more);
        let short = parse_log(output, 1);
        assert!(short.more);
        assert_eq!(short.entries.len(), 2);
    }

    #[test]
    fn what_is_typed_says_where_to_look() {
        assert_eq!(Query::parse("  "), Query::Everything);
        assert_eq!(Query::parse("author:  "), Query::Everything);
        assert_eq!(Query::parse("fix login"), Query::Words("fix login"));
        assert_eq!(Query::parse("author: Dana"), Query::Author("Dana"));
        assert_eq!(Query::parse("file:src/a.rs"), Query::File("src/a.rs"));
        assert_eq!(Query::parse("line:ttl = "), Query::Line("ttl ="));
        assert_eq!(path_holding("a*[b"), ":(icase)*a\\*\\[b*");
    }
}
