//! The commits a pull request is made of.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::forge::Error;
use crate::gh::Host;
use crate::inbox::{is_repository, login, seconds, Person};
use crate::pull::{changed_file, ChangedFile, File, PullRequest};

/// Most commits listed, which is one page of either service.
pub const PAGE: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    /// The first line of its message.
    pub title: String,
    pub author: String,
    /// Seconds since 1970 it was made, zero when unknown.
    pub when: u64,
}

/// Whether `sha` can be a commit, so that it can be part of a request path.
pub(crate) fn is_commit(sha: &str) -> bool {
    !sha.is_empty() && sha.len() <= 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A commit from what a service said, unless its name cannot be one.
pub(crate) fn commit(
    sha: String,
    message: &str,
    author: &str,
    date: Option<&str>,
) -> Option<Commit> {
    is_commit(&sha).then(|| Commit {
        sha,
        title: printable(message.lines().next().unwrap_or_default().as_bytes()),
        author: printable(author.as_bytes()),
        when: date.map_or(0, seconds),
    })
}

#[derive(Deserialize)]
struct Listed {
    sha: String,
    commit: Message,
    author: Option<Person>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    message: String,
    author: Option<Signed>,
}

#[derive(Deserialize)]
struct Signed {
    name: Option<String>,
    date: Option<String>,
}

/// The commits of `pull` on GitHub, oldest first.
pub(crate) fn list(host: &dyn Host, pull: &PullRequest) -> Result<Vec<Commit>, Error> {
    if !is_repository(&pull.repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let path = format!("repos/{}/pulls/{}/commits", pull.repository, pull.number);
    let answer = host.get(&path, &[("per_page", "100")])?;
    let listed: Vec<Listed> =
        serde_json::from_slice(&answer).map_err(|_| Error::Unreadable("the commits"))?;
    Ok(listed
        .into_iter()
        .filter_map(|one| {
            let signed = one.commit.author;
            let date = signed.as_ref().and_then(|signed| signed.date.clone());
            // The account when there is one, else the name in the commit.
            let author = match one.author {
                Some(person) => login(Some(person)),
                None => signed.and_then(|signed| signed.name).unwrap_or_default(),
            };
            commit(one.sha, &one.commit.message, &author, date.as_deref())
        })
        .collect())
}

#[derive(Deserialize)]
struct Changed {
    #[serde(default)]
    files: Vec<File>,
}

/// What commit `sha` of `pull` changed on GitHub.
pub(crate) fn files(
    host: &dyn Host,
    pull: &PullRequest,
    sha: &str,
) -> Result<Vec<ChangedFile>, Error> {
    if !is_repository(&pull.repository) || !is_commit(sha) {
        return Err(Error::Unreadable("the commit"));
    }
    let path = format!("repos/{}/commits/{sha}", pull.repository);
    let answer = host.get(&path, &[("per_page", "100")])?;
    let changed: Changed =
        serde_json::from_slice(&answer).map_err(|_| Error::Unreadable("the commit"))?;
    Ok(changed.files.into_iter().map(changed_file).collect())
}
