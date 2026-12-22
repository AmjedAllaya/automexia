//! The saved SSH hosts a Quick Action may point at.
//!
//! The SSH manager (the Connection Hub) owns saved hosts: their names,
//! addresses, users, ports, jumps and identities. A Quick Action keeps only an
//! opaque identifier and asks for the rest each time it is used, so a host is
//! described in one place and a change there reaches every shortcut.
//!
//! This module only reads. It adds, changes and removes nothing, never opens a
//! connection, and builds the command through the same preparation the manager
//! uses for its own **Insert command**, so the two can never disagree about how
//! a host is reached. Every call reads in-memory state the manager already
//! holds, and none touches the disk or the network, so it is safe on the
//! interface thread.

use automexia_command_productivity::actions::ResolvedSshHost;
use automexia_connectivity::connections::EnvironmentRisk;
use automexia_ui_model::connection_hub::HubCatalogSource;

use crate::automexia::connections::{
    ConnectionHubRuntime, HubRuntimeErrorCode, HubRuntimeState,
};

/// One host saved in the SSH manager, as a person chooses it from a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedHost {
    /// The manager's opaque identifier. This is what a shortcut stores.
    pub id: String,
    /// The name the person gave the host in the manager.
    pub name: String,
    /// The destination as the manager shows it, for telling hosts apart.
    pub target: String,
    pub favorite: bool,
    pub last_used_at_ms: Option<u64>,
    /// Whether the manager marks the host as production.
    pub production: bool,
}

/// A saved host ready to be used, or the reason it is not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostLookup {
    Ready(ReadyHost),
    /// The manager has no saved host with this identifier, for example because
    /// it was removed there.
    Missing,
    /// The host exists but its login is not one a command can show, such as a
    /// connection that takes its key from an external vault.
    Unsupported,
    /// The manager is still loading its saved hosts.
    NotReady,
    /// The manager's saved hosts cannot be read at all.
    Unavailable,
}

/// Whether a shortcut's host can be found, for describing the shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostStanding {
    /// The manager has the host under this name.
    Saved(String),
    /// The manager has loaded and no longer has the host.
    NotSaved,
    /// The manager has not loaded yet, so nothing is known about the host.
    Unknown,
}

/// A saved host with the command that opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyHost {
    pub host: ResolvedSshHost,
    pub production: bool,
}

/// Read-only access to the hosts saved in the SSH manager.
#[derive(Clone)]
pub struct SshHosts {
    runtime: ConnectionHubRuntime,
}

impl SshHosts {
    pub fn new(runtime: ConnectionHubRuntime) -> Self {
        Self { runtime }
    }

    /// Every saved host, favorites first, then the most recently used, then by
    /// name, so the host a person reaches for most is on top.
    pub fn hosts(&self) -> Vec<SavedHost> {
        let mut hosts: Vec<SavedHost> = self
            .runtime
            .catalog()
            .iter()
            .filter(|entry| is_saved(entry.source))
            .map(|entry| SavedHost {
                id: entry.summary.id.clone(),
                name: entry.summary.display_name.clone(),
                target: entry.summary.target.clone(),
                favorite: entry.summary.favorite,
                last_used_at_ms: entry.last_used_at_ms,
                production: entry.summary.risk == EnvironmentRisk::Production,
            })
            .collect();
        hosts.sort_by(|left, right| {
            right
                .favorite
                .cmp(&left.favorite)
                .then_with(|| right.last_used_at_ms.cmp(&left.last_used_at_ms))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.id.cmp(&right.id))
        });
        hosts
    }

    /// The name the manager gives a saved host, for showing beside a shortcut.
    pub fn name_of(&self, id: &str) -> Option<String> {
        self.runtime
            .catalog()
            .iter()
            .find(|entry| is_saved(entry.source) && entry.summary.id == id)
            .map(|entry| entry.summary.display_name.clone())
    }

    /// Whether a host can be found, without preparing a command. A manager that
    /// has not finished loading is "unknown", never "not saved", so a shortcut
    /// is not called broken while its hosts are still on their way.
    pub fn standing(&self, id: &str) -> HostStanding {
        match self.name_of(id) {
            Some(name) => HostStanding::Saved(name),
            None => match self.absent() {
                HostLookup::Missing => HostStanding::NotSaved,
                _ => HostStanding::Unknown,
            },
        }
    }

    /// Looks a saved host up and prepares the command that opens it.
    pub fn lookup(&self, id: &str) -> HostLookup {
        let catalog = self.runtime.catalog();
        let Some(entry) = catalog
            .iter()
            .find(|entry| is_saved(entry.source) && entry.summary.id == id)
        else {
            return self.absent();
        };
        match self.runtime.prepare_direct_openssh(id) {
            Ok(preparation) => HostLookup::Ready(ReadyHost {
                host: ResolvedSshHost {
                    display_name: entry.summary.display_name.clone(),
                    command: preparation.user_owned_command(),
                },
                production: entry.summary.risk == EnvironmentRisk::Production,
            }),
            Err(HubRuntimeErrorCode::UnsupportedConnectionRoute) => {
                HostLookup::Unsupported
            }
            Err(HubRuntimeErrorCode::ConnectionNotReady) => HostLookup::NotReady,
            Err(HubRuntimeErrorCode::UnknownConnection) => HostLookup::Missing,
            Err(_) => HostLookup::Unavailable,
        }
    }

    /// Why a host that is not in the list is not there: the manager is still
    /// starting, cannot be read, or simply no longer has it.
    fn absent(&self) -> HostLookup {
        match self.runtime.state() {
            HubRuntimeState::Initializing => HostLookup::NotReady,
            HubRuntimeState::Error { .. } | HubRuntimeState::Shutdown => {
                HostLookup::Unavailable
            }
            HubRuntimeState::InitialSetup
            | HubRuntimeState::Loading { .. }
            | HubRuntimeState::Ready { .. }
            | HubRuntimeState::Stale { .. } => HostLookup::Missing,
        }
    }
}

/// Only hosts the person saved in the manager can be pointed at. Hosts read from
/// an OpenSSH configuration file exist only while the file is scanned, so a
/// shortcut to one would stop working at the next start.
const fn is_saved(source: HubCatalogSource) -> bool {
    matches!(
        source,
        HubCatalogSource::SavedProfile | HubCatalogSource::ImportedProfile
    )
}
