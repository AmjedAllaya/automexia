//! The WSL resource rows of the Settings sheet, built from the last reading of
//! WSL. The application reads WSL and writes `.wslconfig` off the UI thread.
use crate::automexia::wsl_resources::profile::{self, Change, Profile};
use crate::automexia::wsl_resources::{ConfigState, Ready, Snapshot, Unsupported};
use automexia_ui_model::settings::{
    Availability, ChangeScope, Section, SettingDescriptor, SettingId, SettingKind,
    SettingOwner, SettingValue, SettingsError, ValueOrigin,
};

pub(crate) const PREFIX: &str = "shell.wsl.";
const STATUS: &str = "shell.wsl.status";
const BALANCED: &str = "shell.wsl.balanced";
const FAST: &str = "shell.wsl.fast";
const LOW_MEMORY: &str = "shell.wsl.low-memory";
const UNDO: &str = "shell.wsl.undo";

/// What activating a row asks the application to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Check,
    Apply(Profile),
    Undo,
}

pub(crate) fn request(id: &str) -> Option<Request> {
    Some(match id {
        STATUS => Request::Check,
        BALANCED => Request::Apply(Profile::Balanced),
        FAST => Request::Apply(Profile::Fast),
        LOW_MEMORY => Request::Apply(Profile::LowMemory),
        UNDO => Request::Undo,
        _ => return None,
    })
}

pub(crate) fn caption(id: &str) -> &'static str {
    match request(id) {
        Some(Request::Apply(_)) => "Apply",
        Some(Request::Undo) => "Undo",
        _ => "Check",
    }
}

pub(crate) struct Confirmation {
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) accept: &'static str,
}

/// Writing `.wslconfig` is always confirmed; reading WSL again is not.
pub(crate) fn confirmation(entry: &SettingDescriptor) -> Option<Confirmation> {
    match request(entry.id.as_str())? {
        Request::Check => None,
        Request::Apply(profile) => Some(Confirmation {
            title: format!("Use the {} WSL profile?", profile.label()),
            description: format!(
                "{} It applies when WSL next starts.",
                entry.description
            ),
            accept: "Apply",
        }),
        Request::Undo => Some(Confirmation {
            title: "Undo the last WSL profile change?".into(),
            description: entry.description.clone(),
            accept: "Undo",
        }),
    }
}

fn row(
    id: &str,
    label: String,
    description: String,
    unavailable: Option<String>,
) -> Result<SettingDescriptor, SettingsError> {
    Ok(SettingDescriptor {
        id: SettingId::new(id)?,
        owner: SettingOwner::Core,
        section: Section::Shell,
        label,
        description,
        keywords: ["wsl", "memory", "vmmem", "resources", "profile"]
            .map(String::from)
            .to_vec(),
        kind: SettingKind::Action,
        value: SettingValue::Action,
        default: SettingValue::Action,
        origin: ValueOrigin::Default,
        availability: unavailable.map_or(Availability::Available, |reason| {
            Availability::Unavailable { reason }
        }),
        scope: ChangeScope::Immediate,
    })
}

fn version(version: [u32; 3]) -> String {
    format!("{}.{}.{}", version[0], version[1], version[2])
}

/// Why nothing can be changed, when nothing can.
fn unsupported(reason: &Unsupported) -> String {
    match reason {
        Unsupported::NotWindows => "WSL is only available on Windows.".into(),
        Unsupported::NotInstalled => {
            "No WSL distribution is installed. Install one with `wsl --install`, then reopen Settings."
                .into()
        }
        Unsupported::OldWsl(found) => {
            let found = found.map_or_else(
                || "This WSL".into(),
                |found| format!("WSL {}", version(found)),
            );
            format!(
                "{found} is too old for resource profiles (WSL {} or later). Run `wsl --update`, then reopen Settings.",
                version(profile::MINIMUM_VERSION)
            )
        }
        Unsupported::NoAnswer => "WSL did not answer. Check again.".into(),
    }
}

fn summary(changes: &[Change]) -> String {
    let written: Vec<String> = changes
        .iter()
        .filter_map(|change| {
            let value = change.to.as_ref()?;
            Some(format!("{}={value}", change.key.name))
        })
        .collect();
    let written = written.join(" and ");
    // The memory limit is the only setting a profile takes away.
    if changes.iter().all(|change| change.to.is_some()) {
        format!("Writes {written} to .wslconfig.")
    } else if written.is_empty() {
        "Removes the memory limit from .wslconfig.".into()
    } else {
        format!("Removes the memory limit and writes {written} in .wslconfig.")
    }
}

fn gigabytes(bytes: u64) -> u64 {
    bytes.saturating_add(1 << 29) >> 30
}

fn status(ready: &Ready, keep_warm: bool) -> String {
    let current = match &ready.config {
        ConfigState::Unusable(reason) => (*reason).to_owned(),
        ConfigState::Loaded { file, .. } => {
            match profile::active(file, ready.record.owned.as_ref(), ready.host_bytes) {
                Some(profile) => format!("Current profile: {}.", profile.label()),
                None if file.get(profile::RECLAIM).is_none()
                    && file.get(profile::MEMORY).is_none() =>
                {
                    "Current profile: none, WSL's own defaults.".into()
                }
                None => "Current profile: none, your own .wslconfig settings.".into(),
            }
        }
    };
    format!(
        "WSL {}. Distributions running: {} of {}. Keep-warm: {}. {current}",
        version(ready.version),
        ready.running,
        ready.distributions,
        if keep_warm { "on" } else { "off" },
    )
}

fn profile_row(
    ready: &Ready,
    profile: Profile,
) -> Result<SettingDescriptor, SettingsError> {
    let id = match profile {
        Profile::Balanced => BALANCED,
        Profile::Fast => FAST,
        Profile::LowMemory => LOW_MEMORY,
    };
    let mut label = format!("WSL profile: {}", profile.label());
    let mut description = match profile {
        Profile::Balanced => {
            "WSL gives cached memory back when idle, as recent WSL does by default."
                .to_owned()
        }
        Profile::Fast => {
            "WSL keeps Linux's file cache: repeat work is quicker, memory stays held."
                .to_owned()
        }
        Profile::LowMemory => {
            let limit = ready.host_bytes.and_then(|host| {
                profile::memory_limit_gib(host).map(|limit| (limit, gigabytes(host)))
            });
            limit.map_or_else(
                || "Limits how much memory WSL may use.".to_owned(),
                |(limit, host)| {
                    format!(
                        "Gives cached memory back and limits WSL to {limit} GB of this PC's {host} GB."
                    )
                },
            )
        }
    };
    let unavailable = match &ready.config {
        ConfigState::Unusable(reason) => Some((*reason).to_owned()),
        ConfigState::Loaded { file, .. } => {
            let owned = ready.record.owned.as_ref();
            let in_use = profile::active(file, owned, ready.host_bytes) == Some(profile);
            if in_use {
                label.push_str(" (in use)");
            }
            match profile::plan(file, owned, profile, ready.host_bytes) {
                None if ready.host_bytes.is_none() => {
                    Some("Windows did not report this PC's memory.".into())
                }
                None => Some("This PC has too little memory for a lower limit.".into()),
                Some(plan) if plan.changes.is_empty() => Some(if in_use {
                    "Already in use.".into()
                } else {
                    "Your .wslconfig already does this.".into()
                }),
                Some(plan) => {
                    description.push(' ');
                    description.push_str(&summary(&plan.changes));
                    None
                }
            }
        }
    };
    row(id, label, description, unavailable)
}

/// One greyed row explains why there is nothing to choose; with a supported
/// WSL, its state, the profiles and, after a change, Undo.
pub(crate) fn rows(
    snapshot: &Snapshot,
    keep_warm: bool,
) -> Result<Vec<SettingDescriptor>, SettingsError> {
    const TITLE: &str = "WSL resources";
    let ready = match snapshot {
        Snapshot::Ready(ready) => ready,
        Snapshot::Checking => {
            return Ok(vec![row(
                STATUS,
                TITLE.into(),
                "How much memory WSL holds while it runs.".into(),
                Some("Checking WSL…".into()),
            )?])
        }
        Snapshot::Unsupported(reason) => {
            // A WSL that did not answer can be asked again.
            let retry = *reason == Unsupported::NoAnswer;
            let why = unsupported(reason);
            return Ok(vec![row(
                STATUS,
                TITLE.into(),
                if retry {
                    why.clone()
                } else {
                    "How much memory WSL holds while it runs.".into()
                },
                (!retry).then_some(why),
            )?]);
        }
    };
    let mut rows = vec![row(STATUS, TITLE.into(), status(ready, keep_warm), None)?];
    for profile in Profile::ALL {
        rows.push(profile_row(ready, profile)?);
    }
    if let (Some(undo), ConfigState::Loaded { exists, file }) =
        (&ready.record.undo, &ready.config)
    {
        let shown = exists.then(|| file.encode());
        rows.push(row(
            UNDO,
            "Undo the last WSL profile change".into(),
            "Puts .wslconfig back as it was before Automexia's last change.".into(),
            undo.restore(shown.as_deref())
                .is_none()
                .then(|| ".wslconfig was edited since then.".into()),
        )?);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::wsl_resources::config::{ConfigFile, Encoding};
    use crate::automexia::wsl_resources::profile::{Record, Undo};
    use automexia_ui_model::settings::{Catalog, Change as SettingChange, Edit};

    fn ready(text: &str, record: Record) -> Snapshot {
        Snapshot::Ready(Box::new(Ready {
            version: [2, 4, 13],
            distributions: 2,
            running: 1,
            host_bytes: Some(34_000_000_000),
            config: ConfigState::Loaded {
                exists: true,
                file: ConfigFile::decode(text.as_bytes()).unwrap(),
            },
            record,
        }))
    }

    fn catalog(snapshot: &Snapshot) -> Catalog {
        // Every row must pass the catalogue's own bounds.
        Catalog::new(1, rows(snapshot, true).unwrap()).unwrap()
    }

    fn entry<'a>(catalog: &'a Catalog, id: &str) -> &'a SettingDescriptor {
        catalog.get(&SettingId::new(id).unwrap()).unwrap()
    }

    #[test]
    fn a_pc_without_usable_wsl_shows_one_greyed_row_with_the_reason() {
        for (snapshot, word) in [
            (Snapshot::Checking, "Checking"),
            (
                Snapshot::Unsupported(Unsupported::NotWindows),
                "only available on Windows",
            ),
            (
                Snapshot::Unsupported(Unsupported::NotInstalled),
                "wsl --install",
            ),
            (
                Snapshot::Unsupported(Unsupported::OldWsl(Some([1, 2, 5]))),
                "WSL 1.2.5 is too old",
            ),
            (
                Snapshot::Unsupported(Unsupported::OldWsl(None)),
                "wsl --update",
            ),
        ] {
            let catalog = catalog(&snapshot);
            assert_eq!(catalog.entries().len(), 1, "{snapshot:?}");
            let reason = catalog.entries()[0].availability.reason().unwrap();
            assert!(reason.contains(word), "{reason}");
        }
    }

    #[test]
    fn a_wsl_that_did_not_answer_can_be_asked_again() {
        let catalog = catalog(&Snapshot::Unsupported(Unsupported::NoAnswer));
        assert_eq!(catalog.entries()[0].availability, Availability::Available);
    }

    #[test]
    fn profiles_say_what_they_write_and_which_is_in_use() {
        let catalog = catalog(&ready("", Record::default()));
        assert!(entry(&catalog, STATUS)
            .description
            .contains("WSL 2.4.13. Distributions running: 1 of 2. Keep-warm: on."));
        let low = entry(&catalog, LOW_MEMORY);
        assert_eq!(low.availability, Availability::Available);
        assert!(
            low.description.contains(
                "Writes memory=8GB and autoMemoryReclaim=dropCache to .wslconfig."
            ),
            "{}",
            low.description
        );
        assert_eq!(catalog.entries().len(), 4);

        let fast = self::catalog(&ready(
            "[experimental]\nautoMemoryReclaim=disabled\n",
            Record::default(),
        ));
        let row = entry(&fast, FAST);
        assert_eq!(row.label, "WSL profile: Fast (in use)");
        assert_eq!(row.availability.reason(), Some("Already in use."));
    }

    #[test]
    fn undo_is_offered_after_a_change_and_greyed_once_the_file_was_edited() {
        let written = "[experimental]\nautoMemoryReclaim=disabled\n";
        let record = Record {
            owned: None,
            undo: Some(Undo {
                encoding: Encoding::Utf8,
                existed: false,
                before: String::new(),
                after: written.into(),
                owned_before: None,
            }),
        };
        let fresh = catalog(&ready(written, record.clone()));
        assert_eq!(entry(&fresh, UNDO).availability, Availability::Available);
        let edited = catalog(&ready("[wsl2]\nswap=0\n", record));
        assert!(entry(&edited, UNDO).availability.reason().is_some());
    }

    #[test]
    fn only_writes_are_confirmed() {
        let catalog = catalog(&ready("", Record::default()));
        assert!(confirmation(entry(&catalog, STATUS)).is_none());
        let asked = confirmation(entry(&catalog, LOW_MEMORY)).unwrap();
        assert_eq!(asked.title, "Use the Low memory WSL profile?");
        assert!(asked.description.contains("memory=8GB"));
        assert_eq!(asked.accept, "Apply");
        assert_eq!(caption(UNDO), "Undo");
        assert_eq!(request("shell.wsl.other"), None);
        let edit = Edit {
            revision: 1,
            id: SettingId::new(FAST).unwrap(),
            change: SettingChange::Activate,
        };
        assert!(catalog.validate_edit(&edit).is_ok());
    }
}
