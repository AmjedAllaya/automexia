//! The pull requests that concern you, in the order to deal with them, and
//! the search for others.

use std::collections::BTreeSet;
use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::gh::{Error, Host, Source};

/// Most pull requests listed in one group.
const PER_GROUP: &str = "50";

/// The words of a search that say where to look. Without one of them a search
/// would cover all of GitHub.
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

/// What the inbox asks of each account.
const GROUPS: [(Group, &str); 3] = [
    (
        Group::ReviewRequested,
        "is:pr is:open archived:false review-requested:@me",
    ),
    (Group::Yours, "is:pr is:open archived:false author:@me"),
    (
        Group::Involved,
        "is:pr is:open archived:false involves:@me -author:@me -review-requested:@me",
    ),
];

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
    /// `owner/name`, checked to be safe in a request path.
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inbox {
    pub items: Vec<Item>,
    /// A group had more than are listed.
    pub more: bool,
    /// Accounts that could not be asked, and why.
    pub problems: Vec<String>,
}

#[derive(Deserialize)]
struct Found {
    total_count: u64,
    items: Vec<FoundItem>,
}

#[derive(Deserialize)]
struct FoundItem {
    number: u64,
    title: String,
    user: Option<Person>,
    repository_url: String,
    updated_at: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    state: String,
    pull_request: Option<Merge>,
}

#[derive(Deserialize)]
struct Merge {
    merged_at: Option<String>,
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

/// One question to one account: the pull requests, and whether there are
/// more than were answered.
fn ask(host: &dyn Host, query: &str) -> Result<(Vec<FoundItem>, bool), Error> {
    let answer = host.get("search/issues", &[("q", query), ("per_page", PER_GROUP)])?;
    let found: Found = serde_json::from_slice(&answer)
        .map_err(|_| Error::Unreadable("your pull requests"))?;
    let more = found.total_count > found.items.len() as u64;
    Ok((found.items, more))
}

fn item(found: FoundItem, group: Group, account: usize, label: &str) -> Option<Item> {
    let repository = found.repository_url.split_once("/repos/")?.1.to_owned();
    let merged = found
        .pull_request
        .is_some_and(|merge| merge.merged_at.is_some());
    is_repository(&repository).then(|| Item {
        group,
        repository,
        number: found.number,
        title: printable(found.title.as_bytes()),
        author: login(found.user),
        draft: found.draft,
        state: match (merged, found.state.as_str()) {
            (true, _) => State::Merged,
            (false, "closed") => State::Closed,
            _ => State::Open,
        },
        updated: seconds(&found.updated_at),
        account,
        label: label.to_owned(),
    })
}

/// Ask every account every query, all at once. One that fails is named in the
/// result, unless none answered.
fn ask_all(sources: &[Source], queries: &[(Group, &str)]) -> Result<Inbox, Error> {
    let answers = thread::scope(|scope| {
        let mut asked = Vec::new();
        for (account, source) in sources.iter().enumerate() {
            for &(group, query) in queries {
                let question = scope.spawn(move || ask(source.github.as_ref(), query));
                asked.push((group, account, question));
            }
        }
        asked
            .into_iter()
            .map(|(group, account, question)| {
                let answer = question
                    .join()
                    .unwrap_or(Err(Error::Unreadable("your pull requests")));
                (group, account, answer)
            })
            .collect::<Vec<_>>()
    });
    let mut inbox = Inbox::default();
    let mut items = Vec::new();
    let mut failed = BTreeSet::new();
    let mut first = None;
    let mut answered = false;
    for (group, account, answer) in answers {
        let label = sources.get(account).map_or("", |source| &source.label);
        match answer {
            Ok((found, more)) => {
                answered = true;
                inbox.more |= more;
                items.extend(
                    found
                        .into_iter()
                        .filter_map(|found| item(found, group, account, label)),
                );
            }
            Err(error) => {
                if failed.insert(account) {
                    let who = if label.is_empty() { "GitHub" } else { label };
                    inbox.problems.push(format!("{who}: {error}"));
                }
                first.get_or_insert(error);
            }
        }
    }
    if let (false, Some(error)) = (answered, first) {
        return Err(error);
    }
    // Who has waited longest for you comes first; elsewhere the newest.
    items.sort_by_key(|item| {
        let waiting = item.group == Group::ReviewRequested;
        let age = if waiting {
            item.updated
        } else {
            u64::MAX - item.updated
        };
        (item.group, age)
    });
    // Two accounts on one GitHub may both know a pull request. It is listed
    // once, where it presses most.
    let mut seen = BTreeSet::new();
    items.retain(|item| {
        let host = sources.get(item.account).map(|source| source.host.as_str());
        seen.insert((host, item.repository.clone(), item.number))
    });
    inbox.items = items;
    Ok(inbox)
}

/// The three groups of every account.
pub fn load(sources: &[Source]) -> Result<Inbox, Error> {
    ask_all(sources, &GROUPS)
}

/// Whether `typed` says where to look.
pub fn is_scoped(typed: &str) -> bool {
    typed.split_whitespace().any(|word| {
        let word = word.trim_start_matches('-');
        SCOPES.iter().any(|scope| word.starts_with(scope))
    })
}

/// Pull requests matching `typed`, in GitHub's search words. Unless it says
/// where to look, only those that involve the person.
pub fn search(sources: &[Source], typed: &str) -> Result<Inbox, Error> {
    let scope = if is_scoped(typed) {
        ""
    } else {
        "involves:@me "
    };
    let query = format!("is:pr {scope}{typed}");
    ask_all(sources, &[(Group::Found, &query)])
}

/// The pull request `typed` names, as `owner/name#12` or its web address, and
/// for an address the GitHub it is on.
pub fn reference(typed: &str) -> Option<(Option<String>, String, u64)> {
    let typed = typed.trim();
    let (host, repository, number) = match typed.strip_prefix("https://") {
        Some(address) => {
            let mut parts = address.split(['/', '?', '#']);
            let host = parts.next()?;
            let (owner, name) = (parts.next()?, parts.next()?);
            if parts.next()? != "pull" {
                return None;
            }
            let repository = format!("{owner}/{name}");
            (Some(host.to_owned()), repository, parts.next()?)
        }
        None => {
            let (repository, number) = typed.split_once('#')?;
            (None, repository.to_owned(), number)
        }
    };
    let number = number.parse().ok()?;
    is_repository(&repository).then_some((host, repository, number))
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

    #[test]
    fn a_pull_request_can_be_named_or_linked() {
        let named = Some((None, "acme/web".to_owned(), 41));
        assert_eq!(reference(" acme/web#41 "), named);
        let linked = Some((Some("github.com".to_owned()), "acme/web".to_owned(), 41));
        for address in [
            "https://github.com/acme/web/pull/41",
            "https://github.com/acme/web/pull/41/files?w=1",
            "https://github.com/acme/web/pull/41#discussion_r1",
        ] {
            assert_eq!(reference(address), linked, "{address}");
        }
        for not in [
            "token refresh",
            "#41",
            "acme/web#",
            "acme/web#x",
            "acme/..#1",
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
