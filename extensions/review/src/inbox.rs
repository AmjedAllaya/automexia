//! The pull requests that concern you across every account, in the order to
//! deal with them, and the search for others.

use std::collections::BTreeSet;
use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::forge::{Error, Forge, Found, Kind, Source};
use crate::pull::PullRequest;

/// Most pull requests listed in one group.
pub(crate) const PER_GROUP: &str = "50";

/// The words of a GitHub search that say where to look. Without one of them a
/// search would cover all of GitHub.
const SCOPES: [&str; 11] = [
    "assignee:",
    "author:",
    "commenter:",
    "involves:",
    "mentions:",
    "org:",
    "repo:",
    "review-requested:",
    "reviewed-by:",
    "team-review-requested:",
    "user:",
];

/// Why a pull request is listed, most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    ReviewRequested,
    Yours,
    Involved,
    /// The results of a search.
    Found,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::ReviewRequested => "Waiting for your review",
            Self::Yours => "Yours",
            Self::Involved => "You take part in",
            Self::Found => "Found",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Merged,
    Closed,
}

/// One pull request in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub group: Group,
    pub kind: Kind,
    /// `owner/name`, or a GitLab project's path, checked to be safe in a
    /// request path.
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    pub state: State,
    /// Seconds since 1970 of its last change.
    pub updated: u64,
    /// Which of the accounts it was found with.
    pub account: usize,
    /// That account's name, empty when there is only one.
    pub label: String,
}

impl Item {
    /// Such as `acme/web#41` or `acme/web!41`.
    pub fn reference(&self) -> String {
        self.kind.reference(&self.repository, self.number)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inbox {
    pub items: Vec<Item>,
    /// A group had more than are listed.
    pub more: bool,
    /// Accounts that could not be asked, and why.
    pub problems: Vec<String>,
}

/// An account in one of GitHub's answers.
#[derive(Deserialize)]
pub(crate) struct Person {
    pub(crate) login: String,
}

/// The login of an account, or what GitHub shows for a removed one.
pub(crate) fn login(person: Option<Person>) -> String {
    person.map_or_else(
        || "ghost".to_owned(),
        |person| printable(person.login.as_bytes()),
    )
}

/// Whether `repository` is an owner and a name that are safe in a request path.
pub fn is_repository(repository: &str) -> bool {
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    repository
        .split_once('/')
        .is_some_and(|(owner, name)| safe(owner) && safe(name))
}

/// Seconds since 1970 of a time such as `2026-12-22T10:11:12Z`.
pub(crate) fn seconds(time: &str) -> u64 {
    let number =
        |from: usize, to: usize| -> Option<i64> { time.get(from..to)?.parse().ok() };
    let parsed = || -> Option<i64> {
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
        // Days since 1970 of a civil date, counting years from March.
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let month = (month + 9) % 12;
        let of_year = (153 * month + 2) / 5 + day - 1;
        let days =
            era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
        Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
    };
    parsed()
        .and_then(|seconds| u64::try_from(seconds).ok())
        .unwrap_or(0)
}

/// Put together what several questions to one account answered: the pull
/// requests and whether there are more of each. It is a failure only when
/// every question failed.
pub(crate) fn gather(
    answers: impl Iterator<Item = Result<(Vec<Item>, bool), Error>>,
) -> Result<Found, Error> {
    let mut found = Found::default();
    let mut answered = false;
    for answer in answers {
        match answer {
            Ok((items, more)) => {
                answered = true;
                found.items.extend(items);
                found.more |= more;
            }
            Err(error) => {
                found.failed.get_or_insert(error);
            }
        }
    }
    match found.failed.take() {
        Some(error) if !answered => Err(error),
        failed => {
            found.failed = failed;
            Ok(found)
        }
    }
}

/// Ask every account at once. One that fails is named in the result, unless
/// none answered.
fn ask_all(
    sources: &[Source],
    ask: impl Fn(&dyn Forge) -> Result<Found, Error> + Sync,
) -> Result<Inbox, Error> {
    if sources.is_empty() {
        return Err(Error::Refused(
            "Not signed in. Run `gh auth login`, `glab auth login` or `az login`, \
             then open Reviews again."
                .to_owned(),
        ));
    }
    let answers = thread::scope(|scope| {
        let ask = &ask;
        let asked: Vec<_> = sources
            .iter()
            .map(|source| scope.spawn(move || ask(source.forge.as_ref())))
            .collect();
        asked
            .into_iter()
            .map(|question| {
                question
                    .join()
                    .unwrap_or(Err(Error::Unreadable("your pull requests")))
            })
            .collect::<Vec<_>>()
    });
    let mut inbox = Inbox::default();
    let mut first = None;
    let mut answered = false;
    for (account, (source, answer)) in sources.iter().zip(answers).enumerate() {
        let who = if source.label.is_empty() {
            source.forge.kind().name()
        } else {
            &source.label
        };
        match answer {
            Ok(found) => {
                answered = true;
                inbox.more |= found.more;
                if let Some(error) = found.failed {
                    inbox.problems.push(format!("{who}: {error}"));
                }
                inbox.items.extend(found.items.into_iter().map(|item| Item {
                    account,
                    label: source.label.clone(),
                    ..item
                }));
            }
            Err(error) => {
                inbox.problems.push(format!("{who}: {error}"));
                first.get_or_insert(error);
            }
        }
    }
    if let (false, Some(error)) = (answered, first) {
        return Err(error);
    }
    // Who has waited longest for you comes first; elsewhere the newest.
    inbox.items.sort_by_key(|item| {
        let waiting = item.group == Group::ReviewRequested;
        let age = if waiting {
            item.updated
        } else {
            u64::MAX - item.updated
        };
        (item.group, age)
    });
    // Two accounts on one server may both know a pull request. It is listed
    // once, where it presses most.
    let mut seen = BTreeSet::new();
    inbox.items.retain(|item| {
        let host = sources.get(item.account).map(|source| source.host.as_str());
        seen.insert((host, item.repository.clone(), item.number))
    });
    Ok(inbox)
}

/// The three groups of every account.
pub fn load(sources: &[Source]) -> Result<Inbox, Error> {
    ask_all(sources, |forge| forge.inbox())
}

/// Whether `typed` says where to look.
pub fn is_scoped(typed: &str) -> bool {
    typed.split_whitespace().any(|word| {
        let word = word.trim_start_matches('-');
        SCOPES.iter().any(|scope| word.starts_with(scope))
    })
}

/// Pull requests matching `typed`, in the words of each account's service.
pub fn search(sources: &[Source], typed: &str) -> Result<Inbox, Error> {
    ask_all(sources, |forge| forge.search(typed))
}

/// Whether `path` is a GitLab project: two or more names, each safe in a
/// request path.
pub fn is_project(path: &str) -> bool {
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.starts_with('-')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    path.contains('/') && path.split('/').all(safe)
}

/// Whether `path` is an Azure DevOps project and repository. Their names may
/// hold spaces and letters of any language, and are encoded in a request.
pub fn is_azure_repository(path: &str) -> bool {
    path.split_once('/')
        .is_some_and(|(project, name)| is_azure_name(project) && is_azure_name(name))
}

/// Whether `name` can be an Azure DevOps project's or repository's.
pub(crate) fn is_azure_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 256
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|one| one.is_control() || r#"\/:~&%;@'"<>|#$*}{,+=[]?"#.contains(one))
}

/// A pull request someone named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The server, when an address said which.
    pub host: Option<String>,
    pub kind: Kind,
    pub repository: String,
    pub number: u64,
}

/// A part of a web address as it was before it was encoded.
fn decoded(part: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(part.len());
    let mut rest = part.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digits = [rest.next()?, rest.next()?];
        let digits = std::str::from_utf8(&digits).ok()?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

/// An Azure DevOps web address: `dev.azure.com/org/project/_git/repo/…`, or
/// the older `org.visualstudio.com/project/_git/repo/…`.
fn azure_address(host: &str, path: &str) -> Option<Named> {
    let host = host.to_ascii_lowercase();
    let (organization, path) = match host.strip_suffix(".visualstudio.com") {
        Some(organization) => {
            let path = path.strip_prefix("DefaultCollection/").unwrap_or(path);
            (organization.to_owned(), path)
        }
        None if host == "dev.azure.com" => {
            let (organization, path) = path.split_once('/')?;
            (organization.to_owned(), path)
        }
        None => return None,
    };
    let (before, after) = path.split_once("_git/")?;
    let (name, rest) = after.split_once("/pullrequest/")?;
    // A project's first repository has its name, which is then left out.
    let project = match before.strip_suffix('/') {
        Some(project) => project,
        None if before.is_empty() => name,
        None => return None,
    };
    Some(Named {
        host: Some(format!("dev.azure.com/{organization}")),
        kind: Kind::AzureDevOps,
        repository: format!("{}/{}", decoded(project)?, decoded(name)?),
        number: rest.split('/').next()?.parse().ok()?,
    })
}

/// A pull request's web address, without its `https://`.
fn address(address: &str) -> Option<Named> {
    let address = address.split(['?', '#']).next()?;
    let (host, path) = address.split_once('/')?;
    if let Some(named) = azure_address(host, path) {
        return Some(named);
    }
    let (kind, repository, rest) = match path.split_once("/-/merge_requests/") {
        Some((project, rest)) => (Kind::GitLab, project, rest),
        None => {
            let (repository, rest) = path.split_once("/pull/")?;
            (Kind::GitHub, repository, rest)
        }
    };
    let number = rest.split('/').next()?.parse().ok()?;
    Some(Named {
        host: Some(host.to_owned()),
        kind,
        repository: repository.to_owned(),
        number,
    })
}

/// The pull request `typed` names: `owner/name#12`, `group/project!12`,
/// `project/repository!12` or its web address.
pub fn reference(typed: &str) -> Option<Named> {
    let typed = typed.trim();
    let named = match typed.strip_prefix("https://") {
        Some(rest) => address(rest)?,
        None => {
            let (kind, (repository, number)) = match typed.split_once('#') {
                Some(parts) => (Kind::GitHub, parts),
                None => {
                    let parts = typed.split_once('!')?;
                    // Only Azure DevOps has such names; a plainer one may be
                    // on either, and whoever opens it asks both.
                    let plain = parts.0.is_ascii() && !parts.0.contains(' ');
                    let kind = if plain {
                        Kind::GitLab
                    } else {
                        Kind::AzureDevOps
                    };
                    (kind, parts)
                }
            };
            Named {
                host: None,
                kind,
                repository: repository.to_owned(),
                number: number.parse().ok()?,
            }
        }
    };
    let safe = match named.kind {
        Kind::GitHub => is_repository(&named.repository),
        Kind::GitLab => is_project(&named.repository),
        Kind::AzureDevOps => is_azure_repository(&named.repository),
    };
    safe.then_some(named)
}

/// Read a pull request that was named, with the first account of its service
/// that can, on its server when an address said which. Returns the account too.
pub fn load_named(
    sources: &[Source],
    named: &Named,
) -> Result<(usize, PullRequest), Error> {
    let host = named.host.as_deref();
    let mut first = None;
    for (account, source) in sources.iter().enumerate() {
        // `name/name!12` is written the same on GitLab and Azure DevOps.
        let kind = source.forge.kind();
        let either =
            host.is_none() && named.kind == Kind::GitLab && kind == Kind::AzureDevOps;
        if (kind != named.kind && !either)
            || host.is_some_and(|host| !source.host.eq_ignore_ascii_case(host))
        {
            continue;
        }
        match source.forge.load(&named.repository, named.number) {
            Ok(found) => return Ok((account, found)),
            Err(error) => {
                first.get_or_insert(error);
            }
        }
    }
    Err(first.unwrap_or_else(|| match host {
        Some(host) => Error::Refused(format!(
            "{}: no account is signed in to {}.",
            named.kind.name(),
            printable(host.as_bytes())
        )),
        None => Error::SignedOut(named.kind),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), 0);
        assert_eq!(seconds("2000-03-01T00:00:01Z"), 951_868_801);
        assert_eq!(seconds("2026-12-23T08:53:00Z"), 1_798_015_980);
        assert_eq!(seconds("yesterday"), 0);
    }

    fn named(host: Option<&str>, kind: Kind, repository: &str) -> Option<Named> {
        Some(Named {
            host: host.map(str::to_owned),
            kind,
            repository: repository.to_owned(),
            number: 41,
        })
    }

    #[test]
    fn a_pull_request_can_be_named_or_linked() {
        assert_eq!(
            reference(" acme/web#41 "),
            named(None, Kind::GitHub, "acme/web")
        );
        assert_eq!(
            reference("acme/tools/web!41"),
            named(None, Kind::GitLab, "acme/tools/web")
        );
        let linked = named(Some("github.com"), Kind::GitHub, "acme/web");
        for address in [
            "https://github.com/acme/web/pull/41",
            "https://github.com/acme/web/pull/41/files?w=1",
            "https://github.com/acme/web/pull/41#discussion_r1",
        ] {
            assert_eq!(reference(address), linked, "{address}");
        }
        let merge = named(Some("git.corp.test"), Kind::GitLab, "a/b/c");
        for address in [
            "https://git.corp.test/a/b/c/-/merge_requests/41",
            "https://git.corp.test/a/b/c/-/merge_requests/41/diffs#note_2",
        ] {
            assert_eq!(reference(address), merge, "{address}");
        }
        assert_eq!(
            reference("Web Shop/api!41"),
            named(None, Kind::AzureDevOps, "Web Shop/api")
        );
        let pull = named(
            Some("dev.azure.com/acme"),
            Kind::AzureDevOps,
            "Web Shop/api",
        );
        for address in [
            "https://dev.azure.com/acme/Web%20Shop/_git/api/pullrequest/41",
            "https://acme.visualstudio.com/Web%20Shop/_git/api/pullrequest/41?a=1",
            "https://acme.visualstudio.com/DefaultCollection/Web%20Shop/_git/api/pullrequest/41",
        ] {
            assert_eq!(reference(address), pull, "{address}");
        }
        // A project's first repository has its name, which is left out.
        assert_eq!(
            reference("https://dev.azure.com/acme/_git/web/pullrequest/41"),
            named(Some("dev.azure.com/acme"), Kind::AzureDevOps, "web/web")
        );
        for not in [
            "Web Shop/..!1",
            "https://dev.azure.com/acme/Web%2/_git/api/pullrequest/41",
            "https://dev.azure.com/acme/%2E%2E/_git/api/pullrequest/41",
            "token refresh",
            "#41",
            "fix this!",
            "acme/web#",
            "acme/web#x",
            "acme/..#1",
            "a/../c!1",
            "a/--repo!1",
            "web!1",
            "https://github.com/acme/web/issues/41",
            "https://github.com/acme/web",
        ] {
            assert_eq!(reference(not), None, "{not}");
        }
    }

    #[test]
    fn a_search_stays_close_unless_it_says_where() {
        assert!(!is_scoped("token refresh is:merged"));
        for wide in ["repo:acme/web token", "org:acme", "-author:dana x"] {
            assert!(is_scoped(wide), "{wide}");
        }
    }

    #[test]
    fn only_plain_repository_names_reach_a_request() {
        assert!(is_repository("acme/web-app_2.0"));
        for bad in ["acme", "acme/..", "../x", "a/b/c", "a/b?x=1", "a/ b", "/b"] {
            assert!(!is_repository(bad), "{bad}");
        }
    }
}
