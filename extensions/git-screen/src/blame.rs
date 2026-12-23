//! Who last changed each line of a file, from `git blame --porcelain`.

use std::collections::HashMap;
use std::ffi::OsString;

use crate::actions::Failure;
use crate::git::Git;
use crate::status::RepoPath;
use crate::text::printable;

/// Most bytes of Git's answer read; a longer file is shown cut.
const MAX_BLAME_BYTES: usize = 8 * 1024 * 1024;
/// Most lines shown.
pub const MAX_LINES: usize = 20_000;

/// The commit that last changed some lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    pub hash: String,
    pub author: String,
    /// Seconds since 1970.
    pub at: u64,
    pub summary: String,
}

impl Origin {
    /// Lines that are only in the working files have no commit.
    pub fn uncommitted(&self) -> bool {
        self.hash.bytes().all(|byte| byte == b'0')
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLine {
    /// Index into [`Blame::origins`].
    pub origin: usize,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blame {
    pub name: String,
    pub origins: Vec<Origin>,
    pub lines: Vec<BlameLine>,
    pub cut: bool,
}

impl Blame {
    pub fn origin(&self, line: usize) -> Option<&Origin> {
        self.origins.get(self.lines.get(line)?.origin)
    }
}

fn parse(output: &[u8]) -> Blame {
    let mut blame = Blame::default();
    let mut known: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut current = None;
    for line in output.split(|byte| *byte == b'\n') {
        if let Some(text) = line.strip_prefix(b"\t") {
            let Some(origin) = current else {
                continue;
            };
            if blame.lines.len() >= MAX_LINES {
                blame.cut = true;
                break;
            }
            let text = printable(text);
            blame.lines.push(BlameLine { origin, text });
            continue;
        }
        let mut words = line.splitn(2, |byte| *byte == b' ');
        let (key, value) = (words.next(), words.next().unwrap_or_default());
        let Some(key) = key else {
            continue;
        };
        // A header starts with the commit's whole name.
        if key.len() >= 40 && key.iter().all(u8::is_ascii_hexdigit) {
            let next = blame.origins.len();
            let index = *known.entry(key.to_vec()).or_insert(next);
            if index == next {
                blame.origins.push(Origin {
                    hash: String::from_utf8_lossy(key).into_owned(),
                    ..Origin::default()
                });
            }
            current = Some(index);
            continue;
        }
        let Some(origin) = current.and_then(|index| blame.origins.get_mut(index)) else {
            continue;
        };
        match key {
            b"author" => origin.author = printable(value),
            b"author-time" => {
                origin.at = std::str::from_utf8(value)
                    .ok()
                    .and_then(|at| at.parse().ok())
                    .unwrap_or_default();
            }
            b"summary" => origin.summary = printable(value),
            _ => {}
        }
    }
    blame
}

/// Blame `path` as it is on disk, or as it was at `commit`.
pub fn read(git: &Git, path: &RepoPath, commit: Option<&str>) -> Result<Blame, Failure> {
    let mut arguments: Vec<OsString> = ["blame", "--porcelain", "--no-textconv"]
        .map(OsString::from)
        .to_vec();
    if let Some(commit) = commit {
        arguments.push(commit.into());
    }
    arguments.push("--".into());
    arguments.push(path.to_path().into_os_string());
    let answer = git.read(arguments, MAX_BLAME_BYTES)?;
    let mut blame = parse(&answer.stdout);
    blame.name = path.shown();
    blame.cut |= answer.truncated;
    Ok(blame)
}

/// The files a commit changed, in the order its diff shows them.
pub fn changed_files(
    git: &Git,
    commit: &str,
    merge: bool,
) -> Result<Vec<RepoPath>, Failure> {
    let mut arguments: Vec<OsString> = [
        "diff-tree",
        "--name-only",
        "-r",
        "-z",
        "--root",
        "--no-commit-id",
        "-M",
    ]
    .map(OsString::from)
    .to_vec();
    if merge {
        arguments.push(format!("{commit}^1").into());
    }
    arguments.push(commit.into());
    arguments.push("--".into());
    let answer = git.read(arguments, MAX_BLAME_BYTES)?;
    Ok(answer
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| RepoPath(name.to_vec()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "benchmark: run with --release -- --ignored --nocapture"]
    fn benchmark_reading_the_longest_file_shown() {
        let mut output = String::new();
        for line in 0..MAX_LINES {
            let hash = format!("{:040x}", line % 500 + 1);
            output.push_str(&format!(
                "{hash} {line} {line} 1\nauthor Dana\nauthor-time 100\n\
                 summary A change\nfilename a\n\tlet value = {line};\n"
            ));
        }
        let rounds: u32 = 20;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            let blame = parse(std::hint::black_box(output.as_bytes()));
            assert_eq!(blame.lines.len(), MAX_LINES);
        }
        println!(
            "{} bytes, {MAX_LINES} lines: {:?} to read",
            output.len(),
            start.elapsed() / rounds
        );
    }

    #[test]
    fn each_line_keeps_the_commit_that_wrote_it() {
        let first = "a".repeat(40);
        let none = "0".repeat(40);
        let output = format!(
            "{first} 1 1 1\nauthor Dana\nauthor-time 100\nsummary Start\n\
             filename a\n\tone\n{none} 2 2 1\nauthor Not Committed Yet\n\
             author-time 200\nsummary x\n\ttwo \x1b[2J\n{first} 3 3\n\tthree\n"
        );
        let blame = parse(output.as_bytes());
        assert_eq!(blame.origins.len(), 2);
        assert_eq!(blame.lines.len(), 3);
        let author = |line| blame.origin(line).map(|origin| origin.author.as_str());
        assert_eq!(author(0), Some("Dana"));
        assert_eq!(author(2), Some("Dana"));
        assert!(blame.origin(1).is_some_and(Origin::uncommitted));
        assert_eq!(blame.lines[1].text, "two ·[2J");
        assert_eq!(blame.origins[0].summary, "Start");
    }
}
