//! Bounded record of the destinations whose remote terminal definition was
//! checked, so an opt-in install never repeats on every connection.
//!
//! The record is a private text file under the product's `state` directory. It
//! holds destinations (`user@host`, with `:port` when the port is not 22) and
//! timestamps only: no credentials, keys, commands or remote output. A file that
//! is missing, oversized, from another format or from another terminfo revision
//! is treated as empty and replaced by the next write. Failing to read or write
//! it never blocks a connection; the install check simply runs again.
use super::private_fs;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// State directory entry that holds the record.
pub(crate) const FILE: &str = "ssh-terminfo-cache";
const STAGING_PREFIX: &str = ".ssh-terminfo-cache-";
const FORMAT: &str = "automexia-ssh-terminfo-cache 1";
const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 96 * 1024;
const MAX_DESTINATION: usize = 300;
const DAY: u64 = 24 * 60 * 60;

/// A destination that has the definition stays trusted for this long. A rebuilt
/// host that reuses its name shows "unknown terminal type" until then, or until
/// the entry is removed.
pub(crate) const INSTALLED_TTL: Duration = Duration::from_secs(30 * DAY);
/// A destination that cannot take the definition (no `tic`, no `sh`, a
/// read-only home) is retried after a day.
pub(crate) const UNSUPPORTED_TTL: Duration = Duration::from_secs(DAY);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Installed,
    Unsupported,
}

impl State {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Unsupported => "unsupported",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Installed, Self::Unsupported]
            .into_iter()
            .find(|state| state.name() == name)
    }

    const fn ttl(self) -> Duration {
        match self {
            Self::Installed => INSTALLED_TTL,
            Self::Unsupported => UNSUPPORTED_TTL,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub seconds: u64,
    pub state: State,
    pub destination: String,
}

impl Entry {
    /// Whether the record may still be acted on at `now`.
    pub(crate) fn current(&self, now: SystemTime) -> bool {
        self.fresh(seconds(now))
    }

    fn fresh(&self, now: u64) -> bool {
        // A timestamp from the future (a clock that moved back) is not trusted.
        self.seconds <= now.saturating_add(DAY)
            && now.saturating_sub(self.seconds) < self.state.ttl().as_secs()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cache {
    entries: Vec<Entry>,
}

/// Identifies the terminal definition the record vouches for. A new definition
/// invalidates every earlier record.
fn revision() -> String {
    let digest = Sha256::digest(super::ssh_terminfo::SOURCE.as_bytes());
    digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Whether the text can be one field of the record.
fn valid_destination(destination: &str) -> bool {
    !destination.is_empty()
        && destination.len() <= MAX_DESTINATION
        && destination
            .chars()
            .all(|ch| !ch.is_control() && !ch.is_whitespace())
}

pub(crate) fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl Cache {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn parse(bytes: &[u8]) -> Self {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Self::default();
        };
        let mut lines = text.lines();
        if lines.next() != Some(format!("{FORMAT} {}", revision()).as_str()) {
            return Self::default();
        }
        let mut cache = Self::default();
        for line in lines {
            let mut fields = line.splitn(3, '\t');
            let (Some(seconds), Some(state), Some(destination)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let (Ok(seconds), Some(state)) =
                (seconds.parse::<u64>(), State::parse(state))
            else {
                continue;
            };
            if !valid_destination(destination) || cache.entries.len() >= MAX_ENTRIES {
                continue;
            }
            cache.record_at(destination, state, seconds);
        }
        cache
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut text = format!("{FORMAT} {}\n", revision());
        for entry in &self.entries {
            text.push_str(&format!(
                "{}\t{}\t{}\n",
                entry.seconds,
                entry.state.name(),
                entry.destination
            ));
        }
        text.into_bytes()
    }

    /// The state to act on for this destination, when its record is current.
    pub(crate) fn status(&self, destination: &str, now: SystemTime) -> Option<State> {
        let now = seconds(now);
        self.entries
            .iter()
            .find(|entry| entry.destination == destination && entry.fresh(now))
            .map(|entry| entry.state)
    }

    pub(crate) fn record(&mut self, destination: &str, state: State, now: SystemTime) {
        if valid_destination(destination) {
            self.record_at(destination, state, seconds(now));
        }
    }

    fn record_at(&mut self, destination: &str, state: State, seconds: u64) {
        self.entries
            .retain(|entry| entry.destination != destination);
        self.entries.push(Entry {
            seconds,
            state,
            destination: destination.to_owned(),
        });
        if self.entries.len() > MAX_ENTRIES {
            // Keep the most recently confirmed destinations.
            self.entries
                .sort_by_key(|entry| std::cmp::Reverse(entry.seconds));
            self.entries.truncate(MAX_ENTRIES);
        }
    }

    pub(crate) fn remove(&mut self, destination: &str) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| entry.destination != destination);
        self.entries.len() != before
    }

    pub(crate) fn clear(&mut self) -> usize {
        std::mem::take(&mut self.entries).len()
    }

    /// Drops the records that are no longer current. Returns how many.
    pub(crate) fn prune(&mut self, now: SystemTime) -> usize {
        let now = seconds(now);
        let before = self.entries.len();
        self.entries.retain(|entry| entry.fresh(now));
        before - self.entries.len()
    }
}

/// The record's place on disk. Absent when the product directory is unknown.
pub(crate) struct Store {
    state: PathBuf,
    path: PathBuf,
}

impl Store {
    pub(crate) fn at(root: &Path) -> Self {
        let state = root.join("state");
        let path = state.join(FILE);
        Self { state, path }
    }

    pub(crate) fn default_location() -> Option<Self> {
        rio_backend::config::product::try_config_dir_path().map(|root| Self::at(&root))
    }

    pub(crate) fn load(&self) -> Cache {
        private_fs::inspect_directory(&self.state)
            .ok()
            .and_then(|()| private_fs::read_bounded_regular(&self.path, MAX_BYTES).ok())
            .flatten()
            .map_or_else(Cache::default, |bytes| Cache::parse(&bytes))
    }

    /// False when the record could not be replaced; the previous one stays.
    pub(crate) fn save(&self, cache: &Cache) -> bool {
        let Some(root) = self.state.parent() else {
            return false;
        };
        private_fs::inspect_directory(root).is_ok()
            && private_fs::ensure_private_child_directory(&self.state).is_ok()
            && private_fs::atomic_write_private(
                &self.state,
                &self.path,
                &cache.encode(),
                MAX_BYTES,
                STAGING_PREFIX,
            )
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn records_expire_by_state_and_future_timestamps_are_not_trusted() {
        let mut cache = Cache::default();
        let start = 1_700_000_000;
        cache.record("alice@one.invalid", State::Installed, at(start));
        cache.record("alice@two.invalid:2222", State::Unsupported, at(start));
        let day = DAY;
        assert_eq!(
            cache.status("alice@one.invalid", at(start + 29 * day)),
            Some(State::Installed)
        );
        assert_eq!(
            cache.status("alice@one.invalid", at(start + 30 * day)),
            None
        );
        assert_eq!(
            cache.status("alice@two.invalid:2222", at(start + day - 1)),
            Some(State::Unsupported)
        );
        assert_eq!(
            cache.status("alice@two.invalid:2222", at(start + day)),
            None
        );
        assert_eq!(cache.status("alice@three.invalid", at(start)), None);
        // The clock moved back by more than a day: the record is not current.
        assert_eq!(cache.status("alice@one.invalid", at(start - 2 * day)), None);
        assert_eq!(cache.prune(at(start + 2 * day)), 1);
        assert_eq!(cache.entries().len(), 1);
        assert_eq!(cache.clear(), 1);
        assert!(cache.entries().is_empty());
    }

    #[test]
    fn the_record_round_trips_and_ignores_damaged_or_foreign_content() {
        let mut cache = Cache::default();
        cache.record("alice@one.invalid", State::Installed, at(10));
        cache.record("bob@[2001:db8::1]:2222", State::Unsupported, at(20));
        let encoded = cache.encode();
        assert_eq!(Cache::parse(&encoded), cache);

        let text = String::from_utf8(encoded).unwrap();
        let header = text.lines().next().unwrap().to_owned();
        let damaged = format!(
            "{header}\nnot-a-number\tinstalled\tx@y\n5\tbogus\tx@y\n6\tinstalled\n7\tinstalled\twith space\n8\tinstalled\tok@host.invalid\n"
        );
        let parsed = Cache::parse(damaged.as_bytes());
        assert_eq!(parsed.entries().len(), 1);
        assert_eq!(parsed.entries()[0].destination, "ok@host.invalid");

        for foreign in [
            "".to_owned(),
            "automexia-ssh-terminfo-cache 1 000000000000\n8\tinstalled\ta@b\n".to_owned(),
            "automexia-ssh-terminfo-cache 2\n8\tinstalled\ta@b\n".to_owned(),
            format!("{header}\n").replace(&header, "other"),
        ] {
            assert!(Cache::parse(foreign.as_bytes()).entries().is_empty());
        }
        assert!(Cache::parse(&[0xff, 0xfe, b'\n']).entries().is_empty());
    }

    #[test]
    fn the_record_is_bounded_and_keeps_the_newest_destinations() {
        let mut cache = Cache::default();
        for index in 0..(MAX_ENTRIES + 20) {
            cache.record(
                &format!("u@host{index}.invalid"),
                State::Installed,
                at(1_000 + index as u64),
            );
        }
        assert_eq!(cache.entries().len(), MAX_ENTRIES);
        assert!(cache.status("u@host0.invalid", at(2_000)).is_none());
        assert!(cache
            .status(&format!("u@host{}.invalid", MAX_ENTRIES + 19), at(2_000))
            .is_some());
        assert!(cache.encode().len() < MAX_BYTES);
        // Recording a destination again replaces it instead of duplicating it.
        cache.record("u@host300.invalid", State::Unsupported, at(3_000));
        assert_eq!(
            cache
                .entries()
                .iter()
                .filter(|entry| entry.destination == "u@host300.invalid")
                .count(),
            1
        );
        // Fields that would break the line format are never recorded.
        let before = cache.entries().len();
        for bad in [
            "",
            "a b@c",
            "a\tb@c",
            "a\nb@c",
            &"x".repeat(MAX_DESTINATION + 1),
        ] {
            cache.record(bad, State::Installed, at(4_000));
        }
        assert_eq!(cache.entries().len(), before);
        assert!(cache.remove("u@host300.invalid"));
        assert!(!cache.remove("u@host300.invalid"));
    }

    #[test]
    fn the_store_writes_a_private_replaceable_file_and_survives_missing_state() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::at(root.path());
        assert!(store.load().entries().is_empty());
        let mut cache = Cache::default();
        cache.record("alice@one.invalid", State::Installed, at(50));
        assert!(store.save(&cache));
        assert_eq!(store.load(), cache);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(root.path().join("state").join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{mode:o}");
        }
        cache.clear();
        assert!(store.save(&cache));
        assert!(store.load().entries().is_empty());
        // An oversized or non-regular file is ignored, never read whole.
        std::fs::write(
            root.path().join("state").join(FILE),
            vec![b'x'; MAX_BYTES + 1],
        )
        .unwrap();
        assert!(store.load().entries().is_empty());
        // A product directory that does not exist cannot hold the record.
        let missing = Store::at(&root.path().join("absent"));
        assert!(!missing.save(&cache));
        assert!(missing.load().entries().is_empty());
    }
}
