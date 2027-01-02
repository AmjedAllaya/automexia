//! Saved servers as the command line sees them: one flat list built from the
//! private library and its metadata, and the rule that turns what a person types
//! into one of them.
//!
//! Pure: callers load and store the documents.
use super::runtime::saved_profile_id;
use super::ConnectionLibraryDocument;
use automexia_connectivity::connections::{
    ConnectionProfileV1, EnvironmentKind, OpaqueReference, SourceKind,
    TunnelDefinitionV1, MAX_PROFILES,
};
use automexia_devops_ssh::{ConnectionMetadata, MetadataDocument};
use std::collections::{BTreeMap, BTreeSet};

/// The longest name, in bytes; the Connection Hub's form has the same limit.
pub const MAX_SERVER_NAME_BYTES: usize = 256;
/// Words `amx connect` reads as its own, which a new server may not be called.
pub const RESERVED_NAMES: [&str; 5] = ["add", "help", "list", "open", "remove"];

/// One saved server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedServer {
    /// The identifier the Connection Hub gives it, which shortcuts also store.
    pub id: String,
    pub name: String,
    pub address: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub production: bool,
    pub last_used_at_ms: Option<u64>,
    /// Position in the library's profile list.
    pub(super) index: usize,
}

/// Every saved server, the ones used last first, then favorites, then by name.
pub fn saved_servers(
    library: &ConnectionLibraryDocument,
    metadata: &MetadataDocument,
) -> Vec<SavedServer> {
    let metadata = metadata
        .connections
        .iter()
        .map(|item| (item.connection_id.as_str(), item))
        .collect::<BTreeMap<_, _>>();
    let mut servers = library
        .profiles
        .profiles
        .iter()
        .enumerate()
        .map(|(index, profile)| {
            let id = saved_profile_id(profile);
            let item = metadata.get(id.as_str()).copied();
            let tags =
                item.map_or_else(|| profile.tags.clone(), |item| item.tags.clone());
            SavedServer {
                name: item
                    .and_then(|item| item.display_name.clone())
                    .unwrap_or_else(|| profile.display_name.clone()),
                address: profile.public_target.clone(),
                favorite: item.map_or(profile.favorite, |item| item.favorite),
                production: is_production(profile, &tags),
                last_used_at_ms: item
                    .and_then(|item| item.last_used_at_ms)
                    .or(profile.last_used_at_ms),
                tags,
                id,
                index,
            }
        })
        .collect::<Vec<_>>();
    servers.sort_by_cached_key(|server| {
        (
            std::cmp::Reverse(server.last_used_at_ms),
            !server.favorite,
            server.name.to_lowercase(),
            server.id.clone(),
        )
    });
    servers
}

/// A person marks a server as production with that tag. The stored risk does not
/// say it: an unclassified server is stored with the highest risk.
fn is_production(profile: &ConnectionProfileV1, tags: &[String]) -> bool {
    profile.environment.kind == EnvironmentKind::Production
        || tags
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case("production"))
}

/// Set when a connection was last used. Nothing else about it changes.
pub(super) fn mark_used(
    document: &mut MetadataDocument,
    id: &str,
    tags: &[String],
    favorite: bool,
    now_ms: u64,
) {
    if let Some(item) = document
        .connections
        .iter_mut()
        .find(|item| item.connection_id == id)
    {
        item.last_used_at_ms = Some(now_ms);
        return;
    }
    // A record hides the profile's own marks, so it starts as a copy of them.
    document.connections.push(ConnectionMetadata {
        connection_id: id.to_owned(),
        display_name: None,
        tags: tags.to_vec(),
        favorite,
        last_used_at_ms: Some(now_ms),
    });
    document
        .connections
        .sort_by(|left, right| left.connection_id.cmp(&right.connection_id));
}

/// A name for a server that was given none: the first part of its host name, or
/// the whole host when that is an address or the first part is not `free`.
pub(super) fn suggested_name(host: &str, free: impl Fn(&str) -> bool) -> Option<&str> {
    let first = host
        .split('.')
        .next()
        .filter(|_| host.parse::<std::net::IpAddr>().is_err())
        .unwrap_or(host);
    [first, host].into_iter().find(|name| free(name))
}

/// What a typed name stands for.
#[derive(Debug, PartialEq, Eq)]
pub enum NameMatch<'a> {
    /// The full name, in any case, or the identifier.
    Exact(&'a SavedServer),
    /// The beginning of one name, or of a word inside it.
    Partial(&'a SavedServer),
    Several(Vec<&'a SavedServer>),
    Unknown,
}

/// Find the server a person means. A full name always wins; then the one name
/// that starts with the text; then the one name that has a word starting with
/// it. Text that reads as an address only ever matches a full name, so
/// `db.example.com` never opens another server.
pub fn find<'a>(servers: &'a [SavedServer], typed: &str) -> NameMatch<'a> {
    let exact = |matches: Vec<&'a SavedServer>| match matches.as_slice() {
        [] => None,
        [server] => Some(NameMatch::Exact(server)),
        _ => Some(NameMatch::Several(matches)),
    };
    let wanted = typed.to_lowercase();
    let same_case = select(servers, |server| server.name == typed || server.id == typed);
    let any_case = select(servers, |server| server.name.to_lowercase() == wanted);
    if let Some(found) = exact(same_case).or_else(|| exact(any_case)) {
        return found;
    }
    if wanted.is_empty() || wanted.contains(['@', ':', '.', '/']) {
        return NameMatch::Unknown;
    }
    for matches in [
        select(servers, |server| {
            server.name.to_lowercase().starts_with(&wanted)
        }),
        select(servers, |server| {
            server
                .name
                .to_lowercase()
                .split(|character: char| !character.is_alphanumeric())
                .any(|word| word.starts_with(&wanted))
        }),
    ] {
        match matches.as_slice() {
            [] => {}
            [server] => return NameMatch::Partial(server),
            _ => return NameMatch::Several(matches),
        }
    }
    NameMatch::Unknown
}

fn select(
    servers: &[SavedServer],
    wanted: impl Fn(&SavedServer) -> bool,
) -> Vec<&SavedServer> {
    servers.iter().filter(|server| wanted(server)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuildError {
    Full,
    RevisionLimit,
    NoFreeId,
}

impl BuildError {
    pub(super) const fn diagnostic(self) -> &'static str {
        match self {
            Self::Full => "Saved connection limit reached.",
            Self::RevisionLimit => "Connection revision limit reached.",
            Self::NoFreeId => "The connection library has no free identifier left.",
        }
    }
}

/// The library edit that stores `prepared` under `name`: a new entry, or the
/// next revision of `original`. The Connection Hub's form and the command line
/// both save through here, so a server saved by one is editable in the other.
pub(super) fn save_edit(
    library: &ConnectionLibraryDocument,
    original: Option<&ConnectionProfileV1>,
    prepared: &ConnectionProfileV1,
    name: &str,
    tunnels: Vec<TunnelDefinitionV1>,
) -> Result<(Option<u64>, ConnectionProfileV1), BuildError> {
    let mut profile = original.cloned().unwrap_or_else(|| prepared.clone());
    let expected = original.map(|profile| profile.revision);
    if let Some(revision) = expected {
        profile.revision = revision.checked_add(1).ok_or(BuildError::RevisionLimit)?;
    } else {
        if library.profiles.profiles.len() >= MAX_PROFILES {
            return Err(BuildError::Full);
        }
        // Revisions only increase, but an imported entry may hold the same id.
        let taken = library
            .profiles
            .profiles
            .iter()
            .map(|profile| profile.id.as_str())
            .collect::<BTreeSet<_>>();
        profile.id = (0..=MAX_PROFILES)
            .map(|number| format!("saved-{}-{number}", library.revision))
            .find(|id| !taken.contains(id.as_str()))
            .ok_or(BuildError::NoFreeId)?;
        profile.description.clear();
    }
    profile.display_name = name.to_owned();
    profile.tunnels = tunnels;
    profile.transport = prepared.transport.clone();
    profile.public_target = prepared.public_target.clone();
    profile.identity = prepared.identity.clone();
    profile.source.kind = SourceKind::User;
    profile.source.reference = OpaqueReference::new("user-library");
    profile.source.revision = profile.revision.to_string();
    profile.approval_fingerprint = None;
    Ok((expected, profile))
}

#[cfg(test)]
mod tests;
