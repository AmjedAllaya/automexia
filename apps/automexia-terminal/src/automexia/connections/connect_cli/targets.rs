//! Which saved servers a list or a tag stands for.
//!
//! Pure. A command sent to several machines is not the place to guess, so names
//! in a list are written in full.
use super::{typed_destination, ConnectError};
use crate::automexia::connections::saved_servers::{find, NameMatch, SavedServer};
use std::{collections::BTreeSet, fmt};

/// The most servers one command runs on.
pub(super) const MAX_TARGETS: usize = 256;
/// Names shown in a message before the rest is only counted.
const MAX_NAMES_SHOWN: usize = 8;

/// Why a command was not run on a list, or did not succeed on all of it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ListError {
    /// A name that is only part of a saved one.
    NotInFull {
        typed: String,
        names: String,
    },
    NoSuchTag {
        wanted: String,
        known: String,
    },
    TooManyServers(usize),
    CommandMissing,
    TerminalForSeveral,
    Production(String),
    SomeFailed(String),
    Interrupted,
}

impl fmt::Display for ListError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInFull { typed, names } => write!(
                formatter,
                "in a list each name is written in full; {typed} fits {names}"
            ),
            Self::NoSuchTag { wanted, known } if known.is_empty() => write!(
                formatter,
                "no saved server has the tag {wanted}; give servers a tag with amx connect add --tag, or in the Connection Hub"
            ),
            Self::NoSuchTag { wanted, known } => write!(
                formatter,
                "no saved server has the tag {wanted}; tags in use: {known}"
            ),
            Self::TooManyServers(count) => write!(
                formatter,
                "that is {count} servers; one command runs on at most {} at a time",
                MAX_TARGETS
            ),
            Self::CommandMissing => formatter.write_str(
                "several servers need a command to run, such as: amx connect web-01,web-02 uptime",
            ),
            Self::TerminalForSeveral => formatter.write_str(
                "--tty gives one server a terminal; it does not work for a list or a tag",
            ),
            Self::Production(marked) => write!(
                formatter,
                "nothing was run, because {marked}; add --yes to run it without being asked"
            ),
            Self::SomeFailed(summary) => formatter.write_str(summary),
            Self::Interrupted => formatter.write_str("the run was stopped"),
        }
    }
}

impl std::error::Error for ListError {}

/// One server of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick<'a> {
    Saved(&'a SavedServer),
    /// An address, or a host from the person's OpenSSH configuration.
    Typed(&'a str),
}

impl Pick<'_> {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Saved(server) => &server.name,
            Self::Typed(typed) => typed,
        }
    }
}

/// The tag a word stands for. PowerShell reads `@web` as its own and drops it, so
/// `tag:web` means the same and passes through every shell.
fn tag(word: &str) -> Option<&str> {
    word.strip_prefix('@').or_else(|| word.strip_prefix("tag:"))
}

/// Whether the text has the form of a list, such as `web-01,web-02` or `@web`.
pub(super) fn reads_as_list(typed: &str) -> bool {
    tag(typed).is_some() || typed.contains(',')
}

/// Read a list of names, addresses and tags, separated by commas. `None`
/// means that the text stands for one server. Each server counts once.
pub(super) fn several<'a>(
    servers: &'a [SavedServer],
    typed: &'a str,
) -> Result<Option<Vec<Pick<'a>>>, ConnectError> {
    if !reads_as_list(typed) || matches!(find(servers, typed), NameMatch::Exact(_)) {
        return Ok(None);
    }
    let mut picks = Vec::new();
    for part in typed
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if let Some(tag) = tag(part) {
            let tagged = tagged(servers, &[tag])?;
            picks.extend(tagged.into_iter().map(Pick::Saved));
            continue;
        }
        picks.push(match find(servers, part) {
            NameMatch::Exact(server) => Pick::Saved(server),
            NameMatch::Partial(server) => return Err(not_in_full(part, &[server]).into()),
            NameMatch::Several(matches) => {
                let same_name = matches
                    .iter()
                    .all(|server| server.name.eq_ignore_ascii_case(part));
                return Err(if same_name {
                    super::ambiguous(&matches)
                } else {
                    not_in_full(part, &matches).into()
                });
            }
            NameMatch::Unknown => {
                typed_destination(part)?;
                Pick::Typed(part)
            }
        });
    }
    let mut seen = BTreeSet::new();
    picks.retain(|pick| {
        seen.insert(match pick {
            Pick::Saved(server) => (true, server.id.as_str()),
            Pick::Typed(typed) => (false, *typed),
        })
    });
    if picks.is_empty() {
        return Err(ConnectError::NotADestination);
    }
    check_count(picks.len())?;
    Ok(Some(picks))
}

/// The saved servers that have every one of these tags, by name.
pub(super) fn tagged<'a>(
    servers: &'a [SavedServer],
    tags: &[impl AsRef<str>],
) -> Result<Vec<&'a SavedServer>, ListError> {
    let mut found = servers
        .iter()
        .filter(|server| tags.iter().all(|tag| has_tag(server, tag.as_ref())))
        .collect::<Vec<_>>();
    if found.is_empty() {
        let wanted = tags.iter().map(AsRef::as_ref).collect::<Vec<_>>();
        return Err(ListError::NoSuchTag {
            wanted: wanted.join(" and "),
            known: shown(&known_tags(servers)),
        });
    }
    check_count(found.len())?;
    found.sort_by_cached_key(|server| (server.name.to_lowercase(), server.id.clone()));
    Ok(found)
}

/// A server can also be production by its stored environment, without the tag.
fn has_tag(server: &SavedServer, wanted: &str) -> bool {
    server
        .tags
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case(wanted))
        || (server.production && wanted.eq_ignore_ascii_case("production"))
}

pub(super) fn known_tags(servers: &[SavedServer]) -> Vec<&str> {
    servers
        .iter()
        .flat_map(|server| server.tags.iter().map(String::as_str))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn check_count(count: usize) -> Result<(), ListError> {
    if count > MAX_TARGETS {
        return Err(ListError::TooManyServers(count));
    }
    Ok(())
}

fn not_in_full(typed: &str, servers: &[&SavedServer]) -> ListError {
    let names = servers
        .iter()
        .map(|server| server.name.as_str())
        .collect::<Vec<_>>();
    ListError::NotInFull {
        typed: typed.to_owned(),
        names: shown(&names),
    }
}

/// Names for a message: the first few, and how many more there are.
pub(super) fn shown(names: &[&str]) -> String {
    let mut text = names[..names.len().min(MAX_NAMES_SHOWN)].join(", ");
    if names.len() > MAX_NAMES_SHOWN {
        text.push_str(&format!(" and {} more", names.len() - MAX_NAMES_SHOWN));
    }
    text
}
