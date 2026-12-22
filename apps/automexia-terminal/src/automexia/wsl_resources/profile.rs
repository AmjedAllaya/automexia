//! Resource profiles for the WSL virtual machine, as changes to `.wslconfig`.
//!
//! Every profile leaves WSL running, so keep-warm and start-up time are not
//! affected; they differ in what the running VM holds on to. Automexia writes
//! only `[experimental] autoMemoryReclaim` and, for Low memory, `[wsl2]
//! memory`. It remembers a limit it wrote so that another profile takes back
//! only its own limit, never one the person set. This module performs no I/O.
#![cfg_attr(not(windows), allow(dead_code))]

use super::config::{ConfigFile, Encoding, Key};
use serde::{Deserialize, Serialize};

/// `.wslconfig` settings appeared in the WSL package that answers
/// `wsl --version`; automatic memory reclaim is part of it from 2.0.0.
pub const MINIMUM_VERSION: [u32; 3] = [2, 0, 0];

pub const RECLAIM: Key = Key {
    section: "experimental",
    name: "autoMemoryReclaim",
};
pub const MEMORY: Key = Key {
    section: "wsl2",
    name: "memory",
};

const GIB: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Balanced,
    Fast,
    LowMemory,
}

impl Profile {
    pub const ALL: [Self; 3] = [Self::Balanced, Self::Fast, Self::LowMemory];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced",
            Self::Fast => "Fast",
            Self::LowMemory => "Low memory",
        }
    }

    const fn reclaim(self) -> &'static str {
        match self {
            Self::Balanced | Self::LowMemory => "dropCache",
            Self::Fast => "disabled",
        }
    }
}

/// A memory limit Automexia wrote, and what was there before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owned {
    pub written: String,
    pub previous: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: Key,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// What applying a profile would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub owned: Option<Owned>,
    pub after: ConfigFile,
}

/// A memory size as WSL reads it: bytes, or a number with B, KB, MB, GB or TB
/// (or their first letter).
pub fn memory_bytes(value: &str) -> Option<u64> {
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let number: u64 = value[..digits].parse().ok()?;
    let factor = match &value[digits..] {
        "" | "B" => 1,
        "K" | "KB" => 1 << 10,
        "M" | "MB" => 1 << 20,
        "G" | "GB" => GIB,
        "T" | "TB" => 1 << 40,
        _ => return None,
    };
    number.checked_mul(factor)
}

/// The PC's memory in whole gigabytes. Windows reports slightly less than the
/// installed size.
pub fn host_gib(host_bytes: u64) -> u64 {
    host_bytes.saturating_add(GIB / 2) / GIB
}

/// The Low memory limit suggested for a PC with this much memory: a quarter of
/// it, at least 2 GB. None when WSL's own default, half of the memory, is
/// already that small.
pub fn memory_limit_gib(host_bytes: u64) -> Option<u64> {
    let host = host_gib(host_bytes);
    let limit = (host / 4).max(2);
    (limit < host / 2).then_some(limit)
}

/// The limit Low memory leaves in the file, and whether Automexia owns it.
/// `chosen` is a size the person picked, in gigabytes. None when no size is
/// picked and this PC has no lower one to suggest.
fn low_memory(
    current: Option<String>,
    mine: Option<&Owned>,
    chosen: Option<u64>,
    host_bytes: Option<u64>,
) -> Option<(Option<String>, Option<Owned>)> {
    // A limit Automexia wrote stands until another size is picked.
    if chosen.is_none() && mine.is_some() {
        return Some((current, mine.cloned()));
    }
    let gib = match chosen {
        Some(gib) => gib,
        None => memory_limit_gib(host_bytes?)?,
    };
    let target = gib.checked_mul(GIB)?;
    // Without a picked size, a lower limit of the person's own stays.
    let keep = current
        .as_deref()
        .and_then(memory_bytes)
        .is_some_and(|bytes| {
            bytes == target || (chosen.is_none() && bytes > 0 && bytes < target)
        });
    if keep {
        return Some((current, mine.cloned()));
    }
    let written = format!("{gib}GB");
    let previous = match mine {
        Some(mine) => mine.previous.clone(),
        None => current,
    };
    let owned = (previous.as_ref() != Some(&written)).then(|| Owned {
        written: written.clone(),
        previous,
    });
    Some((Some(written), owned))
}

/// The limit in the file that Automexia may take back: it still holds what
/// Automexia wrote.
fn mine<'a>(current: Option<&str>, owned: Option<&'a Owned>) -> Option<&'a Owned> {
    owned.filter(|owned| current == Some(owned.written.as_str()))
}

/// The size in gigabytes to show for the person to adjust: what Low memory
/// would set, else the limit in place, else WSL's default of half.
pub fn low_memory_gib(
    config: &ConfigFile,
    owned: Option<&Owned>,
    chosen: Option<u64>,
    host_bytes: u64,
) -> u64 {
    let host = host_gib(host_bytes).max(1);
    let current = config.get(MEMORY);
    let mine = mine(current.as_deref(), owned);
    let limit = low_memory(current.clone(), mine, chosen, Some(host_bytes))
        .map_or(current, |(limit, _)| limit);
    chosen
        .or_else(|| {
            limit
                .as_deref()
                .and_then(memory_bytes)
                .filter(|bytes| *bytes > 0)
                .map(host_gib)
        })
        .unwrap_or(host / 2)
        .clamp(1, host)
}

/// None only for Low memory when no size is picked and no lower limit would
/// help, or the PC's memory is unknown.
pub fn plan(
    config: &ConfigFile,
    owned: Option<&Owned>,
    profile: Profile,
    host_bytes: Option<u64>,
    chosen: Option<u64>,
) -> Option<Plan> {
    let current = config.get(MEMORY);
    let mine = mine(current.as_deref(), owned);
    let (memory, owned) = if profile == Profile::LowMemory {
        low_memory(current.clone(), mine, chosen, host_bytes)?
    } else {
        match mine {
            Some(mine) => (mine.previous.clone(), None),
            None => (current.clone(), None),
        }
    };

    let mut after = config.clone();
    let mut changes = Vec::new();
    if memory != current {
        match &memory {
            Some(value) => after.set(MEMORY, value),
            None => after.remove(MEMORY),
        }
        changes.push(Change {
            key: MEMORY,
            from: current,
            to: memory,
        });
    }
    let reclaim = config.get(RECLAIM);
    if !reclaim
        .as_deref()
        .is_some_and(|value| value.eq_ignore_ascii_case(profile.reclaim()))
    {
        after.set(RECLAIM, profile.reclaim());
        changes.push(Change {
            key: RECLAIM,
            from: reclaim,
            to: Some(profile.reclaim().to_owned()),
        });
    }
    Some(Plan {
        changes,
        owned,
        after,
    })
}

/// The profile the file already amounts to, if any. A limit at or below the
/// Low memory one makes it Low memory, although Balanced would change nothing
/// either.
pub fn active(
    config: &ConfigFile,
    owned: Option<&Owned>,
    host_bytes: Option<u64>,
) -> Option<Profile> {
    let unchanged = |profile| {
        plan(config, owned, profile, host_bytes, None)
            .is_some_and(|plan| plan.changes.is_empty())
    };
    [Profile::LowMemory, Profile::Balanced, Profile::Fast]
        .into_iter()
        .find(|profile| {
            unchanged(*profile)
                && (*profile != Profile::LowMemory || config.get(MEMORY).is_some())
        })
}

/// The last change Automexia made, kept so it can be undone exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    pub encoding: Encoding,
    /// Whether there was a file before the change.
    pub existed: bool,
    pub before: String,
    pub after: String,
    pub owned_before: Option<Owned>,
}

/// Automexia's private note of what it wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub owned: Option<Owned>,
    pub undo: Option<Undo>,
}

impl Undo {
    /// Undo only while the file is exactly what Automexia wrote, so that a
    /// later edit is never lost. Some(None) means the file should be removed.
    pub fn restore(&self, current: Option<&[u8]>) -> Option<Option<Vec<u8>>> {
        let written = ConfigFile::from_parts(self.encoding, self.after.clone());
        (current == Some(written.encode().as_slice())).then(|| {
            self.existed.then(|| {
                ConfigFile::from_parts(self.encoding, self.before.clone()).encode()
            })
        })
    }
}

/// The first dotted version number of `wsl --version`, whose labels are
/// translated but whose first line is the WSL package.
pub fn parse_version(text: &str) -> Option<[u32; 3]> {
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    line.split(|character: char| !(character.is_ascii_digit() || character == '.'))
        .find_map(|token| {
            let mut parts = token.split('.');
            let mut next = || parts.next()?.parse().ok();
            Some([next()?, next()?, next()?])
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST_32: u64 = 34_000_000_000;

    fn file(text: &str) -> ConfigFile {
        ConfigFile::decode(text.as_bytes()).unwrap()
    }

    fn apply(
        config: &ConfigFile,
        owned: Option<&Owned>,
        profile: Profile,
    ) -> (ConfigFile, Option<Owned>) {
        let plan = plan(config, owned, profile, Some(HOST_32), None).unwrap();
        (plan.after, plan.owned)
    }

    #[test]
    fn memory_limit_is_a_quarter_and_never_looser_than_the_default() {
        for (host, limit) in [
            (4 * GIB, None),
            (8 * GIB - 200_000_000, Some(2)),
            (16 * GIB - 300_000_000, Some(4)),
            (HOST_32, Some(8)),
            (64 * GIB, Some(16)),
        ] {
            assert_eq!(memory_limit_gib(host), limit, "{host}");
        }
    }

    #[test]
    fn memory_sizes_are_read_as_wsl_reads_them() {
        assert_eq!(memory_bytes("8GB"), Some(8 * GIB));
        assert_eq!(memory_bytes("512M"), Some(512 << 20));
        assert_eq!(memory_bytes("4096"), Some(4096));
        for value in ["", "8gb", "8 GB", "GB", "8GiB", "99999999999TB"] {
            assert_eq!(memory_bytes(value), None, "{value}");
        }
    }

    #[test]
    fn switching_profiles_takes_back_only_automexias_own_limit() {
        let start = file("[wsl2]\nprocessors=4\n");
        let (low, owned) = apply(&start, None, Profile::LowMemory);
        assert_eq!(low.get(MEMORY).as_deref(), Some("8GB"));
        assert_eq!(low.get(RECLAIM).as_deref(), Some("dropCache"));
        assert_eq!(
            active(&low, owned.as_ref(), Some(HOST_32)),
            Some(Profile::LowMemory)
        );
        let (fast, owned) = apply(&low, owned.as_ref(), Profile::Fast);
        assert_eq!(fast.get(MEMORY), None);
        assert_eq!(fast.get(RECLAIM).as_deref(), Some("disabled"));
        assert_eq!(owned, None);
        assert_eq!(active(&fast, None, Some(HOST_32)), Some(Profile::Fast));
    }

    #[test]
    fn a_limit_the_person_set_is_restored_or_left_alone() {
        // Higher than the profile's: lowered, then put back.
        let start = file("[wsl2]\nmemory=12GB\n");
        let (low, owned) = apply(&start, None, Profile::LowMemory);
        assert_eq!(low.get(MEMORY).as_deref(), Some("8GB"));
        let (balanced, _) = apply(&low, owned.as_ref(), Profile::Balanced);
        assert_eq!(balanced.get(MEMORY).as_deref(), Some("12GB"));
        // Lower than the profile's: theirs stays.
        let start = file("[wsl2]\nmemory=2GB\n");
        let (low, owned) = apply(&start, None, Profile::LowMemory);
        assert_eq!(low.get(MEMORY).as_deref(), Some("2GB"));
        assert_eq!(owned, None);
        // Edited after Automexia wrote it: theirs stays.
        let stale = Owned {
            written: "8GB".into(),
            previous: None,
        };
        let edited = file("[wsl2]\nmemory=12GB\n");
        let (balanced, owned) = apply(&edited, Some(&stale), Profile::Balanced);
        assert_eq!(balanced.get(MEMORY).as_deref(), Some("12GB"));
        assert_eq!(owned, None);
    }

    #[test]
    fn a_picked_size_is_written_as_picked_and_stays() {
        let pick = |config: &ConfigFile, owned: Option<&Owned>, gib| {
            let plan =
                plan(config, owned, Profile::LowMemory, Some(HOST_32), gib).unwrap();
            (plan.after, plan.owned)
        };
        // Above the suggestion, and above a lower limit of the person's own.
        let start = file("[wsl2]\nmemory=4GB\n");
        let (low, owned) = pick(&start, None, Some(12));
        assert_eq!(low.get(MEMORY).as_deref(), Some("12GB"));
        assert_eq!(owned.as_ref().unwrap().previous.as_deref(), Some("4GB"));
        // Without a new pick the size stays, not the suggestion of 8 GB.
        let (again, kept) = pick(&low, owned.as_ref(), None);
        assert_eq!(again.get(MEMORY).as_deref(), Some("12GB"));
        assert_eq!(kept, owned);
        assert_eq!(
            active(&low, owned.as_ref(), Some(HOST_32)),
            Some(Profile::LowMemory)
        );
        assert_eq!(low_memory_gib(&low, owned.as_ref(), None, HOST_32), 12);
        // Another pick keeps what was there before Automexia.
        let (lower, owned) = pick(&low, owned.as_ref(), Some(3));
        assert_eq!(lower.get(MEMORY).as_deref(), Some("3GB"));
        let (balanced, _) = apply(&lower, owned.as_ref(), Profile::Balanced);
        assert_eq!(balanced.get(MEMORY).as_deref(), Some("4GB"));
        // A pick the file already holds is left as it is written.
        let same = file("[wsl2]\nmemory=12288MB\n");
        let (unchanged, owned) = pick(&same, None, Some(12));
        assert_eq!(unchanged.get(MEMORY).as_deref(), Some("12288MB"));
        assert_eq!(owned, None);
    }

    #[test]
    fn a_small_pc_has_no_low_memory_profile() {
        let empty = ConfigFile::default();
        assert_eq!(
            plan(&empty, None, Profile::LowMemory, Some(4 * GIB), None),
            None
        );
        assert_eq!(plan(&empty, None, Profile::LowMemory, None, None), None);
        assert!(plan(&empty, None, Profile::Balanced, None, None).is_some());
    }

    #[test]
    fn a_profile_already_in_the_file_changes_nothing() {
        let config = file("[experimental]\nautomemoryreclaim=DROPCACHE\n");
        assert_eq!(
            active(&config, None, Some(HOST_32)),
            Some(Profile::Balanced)
        );
        assert_eq!(active(&ConfigFile::default(), None, Some(HOST_32)), None);
        let custom = file("[experimental]\nautoMemoryReclaim=gradual\n");
        assert_eq!(active(&custom, None, Some(HOST_32)), None);
    }

    #[test]
    fn undo_restores_the_earlier_file_only_while_untouched() {
        let before = "[wsl2]\r\n";
        let after = "[wsl2]\r\nmemory=8GB\r\n";
        let mut undo = Undo {
            encoding: Encoding::Utf8,
            existed: true,
            before: before.into(),
            after: after.into(),
            owned_before: None,
        };
        assert_eq!(
            undo.restore(Some(after.as_bytes())),
            Some(Some(before.as_bytes().to_vec()))
        );
        assert_eq!(undo.restore(Some(b"[wsl2]\r\nmemory=9GB\r\n")), None);
        assert_eq!(undo.restore(None), None);
        undo.existed = false;
        assert_eq!(undo.restore(Some(after.as_bytes())), Some(None));
    }

    #[test]
    fn version_is_read_whatever_language_wsl_speaks() {
        for text in [
            "WSL version: 2.4.13.0\r\nKernel version: 5.15.167.4-1\r\n",
            "\r\nWSL-Version\u{ff1a} 2.4.13.0\r\n",
        ] {
            assert_eq!(parse_version(text), Some([2, 4, 13]));
        }
        for text in ["", "Invalid command line option: --version\r\n", "2.4\n"] {
            assert_eq!(parse_version(text), None, "{text:?}");
        }
    }
}
