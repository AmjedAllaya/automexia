//! Reads WSL's state and applies resource profiles to `.wslconfig`.
//!
//! Call only from a background worker. Nothing here starts a distribution or
//! restarts WSL, and the file changes only through [`apply`] and [`undo`],
//! which refuse when it differs from what the person was shown.
use crate::automexia::private_fs;
use config::{ConfigError, ConfigFile, CONFIG_LIMIT};
use profile::{Profile, Record, Undo};
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub mod after_close;
pub mod config;
pub mod profile;

/// A distribution name Automexia may pass to `wsl.exe --distribution`. It lives
/// here, outside the Windows-only WSL adapter, because every platform reads it.
pub(crate) fn valid_distribution_name(name: &str) -> bool {
    name.len() <= 96
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
        })
}

const RECORD_FILE: &str = "wsl-profile-v1.json";
/// Two copies of the largest file, with room for JSON escapes.
const RECORD_LIMIT: usize = 16 * CONFIG_LIMIT;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// `%UserProfile%\.wslconfig`.
    config: PathBuf,
    /// Automexia's private state directory, under `root`.
    root: PathBuf,
}

impl Paths {
    pub fn new(home: &Path, root: &Path) -> Self {
        Self {
            config: home.join(".wslconfig"),
            root: root.to_owned(),
        }
    }

    fn state(&self) -> PathBuf {
        self.root.join("state")
    }

    fn record(&self) -> PathBuf {
        self.state().join(RECORD_FILE)
    }
}

/// Why profiles cannot be offered here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsupported {
    NotWindows,
    /// No registered distribution.
    NotInstalled,
    /// The WSL package is older than profiles need, or too old to say.
    OldWsl(Option<[u32; 3]>),
    /// `wsl.exe` did not answer within its limits.
    NoAnswer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigState {
    Loaded { exists: bool, file: ConfigFile },
    Unusable(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub version: [u32; 3],
    pub distributions: usize,
    pub running: usize,
    pub host_bytes: Option<u64>,
    pub config: ConfigState,
    pub record: Record,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Snapshot {
    Checking,
    Unsupported(Unsupported),
    Ready(Box<Ready>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The file is no longer what the person was shown.
    Changed,
    Unreadable(&'static str),
    Write,
    /// There is no change to undo, or no profile to apply.
    Nothing,
}

impl Failure {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Changed => ".wslconfig changed since it was read. Nothing was written; review and try again.",
            Self::Unreadable(reason) => reason,
            Self::Write => "Automexia could not write .wslconfig. Check that it is not read-only, then try again.",
            Self::Nothing => "There is nothing to change.",
        }
    }
}

/// The file as it is now: None when there is none.
fn read_config(paths: &Paths) -> Result<Option<Vec<u8>>, &'static str> {
    private_fs::read_bounded_untrusted_regular(&paths.config, CONFIG_LIMIT).map_err(
        |_| {
            "Automexia cannot read .wslconfig safely (a link, cloud placeholder or very large file). Edit it yourself."
        },
    )
}

fn parse_config(bytes: Option<&[u8]>) -> Result<ConfigFile, &'static str> {
    bytes.map_or_else(
        || Ok(ConfigFile::default()),
        |bytes| {
            ConfigFile::decode(bytes).map_err(|error| match error {
                ConfigError::TooLarge => {
                    ".wslconfig is too large for Automexia to edit."
                }
                ConfigError::NotText => {
                    ".wslconfig is not UTF-8 or UTF-16 text, so Automexia will not rewrite it."
                }
            })
        },
    )
}

/// A damaged record reads as none: Automexia then owns nothing and has nothing
/// to undo, which never removes a setting it did not write.
fn read_record(paths: &Paths) -> Record {
    if private_fs::inspect_directory(&paths.state()).is_err() {
        return Record::default();
    }
    private_fs::read_bounded_regular(&paths.record(), RECORD_LIMIT)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_record(paths: &Paths, record: &Record) -> bool {
    let state = paths.state();
    let Ok(bytes) = serde_json::to_vec(record) else {
        return false;
    };
    std::fs::create_dir_all(&paths.root).is_ok()
        && private_fs::ensure_private_child_directory(&state).is_ok()
        && private_fs::atomic_write_private(
            &state,
            &paths.record(),
            &bytes,
            RECORD_LIMIT,
            ".wsl-profile-",
        )
        .is_ok()
}

/// Replace the file at once, so that WSL never reads half of it. It keeps the
/// default permissions of its directory, as the person's own file.
fn write_config(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let mut staged = tempfile::Builder::new()
        .prefix(".wslconfig-")
        .tempfile_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    private_fs::reject_link_or_non_file(path)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub fn load(paths: &Paths) -> (ConfigState, Record) {
    let config = match read_config(paths).and_then(|bytes| {
        parse_config(bytes.as_deref()).map(|file| (bytes.is_some(), file))
    }) {
        Ok((exists, file)) => ConfigState::Loaded { exists, file },
        Err(reason) => ConfigState::Unusable(reason),
    };
    (config, read_record(paths))
}

/// Apply a profile to the file the person saw: `shown` holds its bytes, or
/// None when there was no file.
pub fn apply(
    paths: &Paths,
    shown: Option<&[u8]>,
    profile: Profile,
    host_bytes: Option<u64>,
    chosen_gib: Option<u64>,
) -> Result<(), Failure> {
    let current = read_config(paths).map_err(Failure::Unreadable)?;
    if current.as_deref() != shown {
        return Err(Failure::Changed);
    }
    let file = parse_config(current.as_deref()).map_err(Failure::Unreadable)?;
    let record = read_record(paths);
    let owned = record.owned.as_ref();
    let plan = profile::plan(&file, owned, profile, host_bytes, chosen_gib)
        .filter(|plan| !plan.changes.is_empty())
        .ok_or(Failure::Nothing)?;
    let next = Record {
        owned: plan.owned,
        undo: Some(Undo {
            encoding: file.encoding(),
            existed: current.is_some(),
            before: file.text().to_owned(),
            after: plan.after.text().to_owned(),
            owned_before: record.owned.clone(),
        }),
    };
    // The record goes first: a change that cannot be undone is not made.
    if !write_record(paths, &next) {
        return Err(Failure::Write);
    }
    if write_config(&paths.config, &plan.after.encode()).is_err() {
        write_record(paths, &record);
        return Err(Failure::Write);
    }
    Ok(())
}

/// Put back what the last change replaced.
pub fn undo(paths: &Paths, shown: Option<&[u8]>) -> Result<(), Failure> {
    let current = read_config(paths).map_err(Failure::Unreadable)?;
    if current.as_deref() != shown {
        return Err(Failure::Changed);
    }
    let record = read_record(paths);
    let undo = record.undo.as_ref().ok_or(Failure::Nothing)?;
    match undo.restore(current.as_deref()).ok_or(Failure::Changed)? {
        Some(before) => {
            write_config(&paths.config, &before).map_err(|_| Failure::Write)?
        }
        None => std::fs::remove_file(&paths.config).map_err(|_| Failure::Write)?,
    }
    write_record(
        paths,
        &Record {
            owned: undo.owned_before.clone(),
            undo: None,
        },
    );
    Ok(())
}

/// Ask Windows and `wsl.exe`, at `program`. It starts no distribution.
#[cfg(windows)]
pub fn probe(root: &Path, program: Option<&Path>) -> Snapshot {
    use crate::automexia::wsl::{
        decode_inventory, default_distribution_registered, query,
    };

    let unsupported = |reason| Snapshot::Unsupported(reason);
    // Without a registered distribution `wsl.exe` offers to install WSL.
    if !default_distribution_registered() {
        return unsupported(Unsupported::NotInstalled);
    }
    let Some(program) = program else {
        return unsupported(Unsupported::NotInstalled);
    };
    let Ok((answered, version)) = query(program, &["--version"]) else {
        return unsupported(Unsupported::NoAnswer);
    };
    let version = decode_inventory(&version)
        .ok()
        .filter(|_| answered)
        .and_then(|text| profile::parse_version(&text));
    let Some(version) = version.filter(|version| *version >= profile::MINIMUM_VERSION)
    else {
        return unsupported(Unsupported::OldWsl(version));
    };
    let names = |arguments: &[&str]| {
        let (answered, output) = query(program, arguments).ok()?;
        let text = decode_inventory(&output).ok()?;
        let names: Vec<String> = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .filter(|name| valid_distribution_name(name))
            .map(str::to_owned)
            .collect();
        Some((answered, names))
    };
    let Some((true, registered)) = names(&["--list", "--quiet"]) else {
        return unsupported(Unsupported::NoAnswer);
    };
    // With none running, WSL prints a translated sentence instead of names.
    let running = names(&["--list", "--running", "--quiet"]).map_or(0, |(_, running)| {
        running
            .iter()
            .filter(|name| registered.contains(name))
            .count()
    });
    let Some(home) = dirs::home_dir() else {
        return unsupported(Unsupported::NoAnswer);
    };
    let (config, record) = load(&Paths::new(&home, root));
    Snapshot::Ready(Box::new(Ready {
        version,
        distributions: registered.len(),
        running,
        host_bytes: host_bytes(),
        config,
        record,
    }))
}

#[cfg(windows)]
fn host_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{
        GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    // SAFETY: an all-zero MEMORYSTATUSEX is valid; its length is set before the
    // call, which writes only within it.
    let status = unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then_some(status)
    };
    status.map(|status| status.ullTotalPhys)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: Option<u64> = Some(34_000_000_000);

    fn fixture() -> (tempfile::TempDir, Paths) {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let paths = Paths::new(&home, &directory.path().join("automexia"));
        (directory, paths)
    }

    fn contents(paths: &Paths) -> Option<String> {
        std::fs::read_to_string(&paths.config).ok()
    }

    #[test]
    fn applies_and_undoes_exactly() {
        let (_directory, paths) = fixture();
        let original = "# mine\r\n[wsl2]\r\nprocessors=4\r\n";
        std::fs::write(&paths.config, original).unwrap();
        apply(
            &paths,
            Some(original.as_bytes()),
            Profile::LowMemory,
            HOST,
            None,
        )
        .unwrap();
        let written = contents(&paths).unwrap();
        assert_eq!(
            written,
            "# mine\r\n[wsl2]\r\nprocessors=4\r\nmemory=8GB\r\n\r\n[experimental]\r\nautoMemoryReclaim=dropCache\r\n"
        );
        let (config, record) = load(&paths);
        assert!(matches!(config, ConfigState::Loaded { exists: true, .. }));
        assert_eq!(record.owned.unwrap().written, "8GB");
        undo(&paths, Some(written.as_bytes())).unwrap();
        assert_eq!(contents(&paths).as_deref(), Some(original));
        assert_eq!(load(&paths).1, Record::default());
        assert_eq!(
            undo(&paths, Some(original.as_bytes())),
            Err(Failure::Nothing)
        );
    }

    #[test]
    fn undo_removes_a_file_automexia_created() {
        let (_directory, paths) = fixture();
        apply(&paths, None, Profile::Fast, HOST, None).unwrap();
        let written = contents(&paths).unwrap();
        assert_eq!(written, "[experimental]\r\nautoMemoryReclaim=disabled\r\n");
        undo(&paths, Some(written.as_bytes())).unwrap();
        assert_eq!(contents(&paths), None);
    }

    #[test]
    fn a_file_edited_in_between_is_never_overwritten() {
        let (_directory, paths) = fixture();
        std::fs::write(&paths.config, "[wsl2]\nswap=0\n").unwrap();
        assert_eq!(
            apply(&paths, None, Profile::Fast, HOST, None),
            Err(Failure::Changed)
        );
        assert_eq!(contents(&paths).as_deref(), Some("[wsl2]\nswap=0\n"));
        apply(&paths, Some(b"[wsl2]\nswap=0\n"), Profile::Fast, HOST, None).unwrap();
        let edited = contents(&paths).unwrap() + "# later\n";
        std::fs::write(&paths.config, &edited).unwrap();
        assert_eq!(undo(&paths, Some(edited.as_bytes())), Err(Failure::Changed));
        assert_eq!(contents(&paths), Some(edited));
    }

    #[test]
    fn a_profile_already_in_place_writes_nothing() {
        let (_directory, paths) = fixture();
        let text = "[experimental]\nautoMemoryReclaim=disabled\n";
        std::fs::write(&paths.config, text).unwrap();
        assert_eq!(
            apply(&paths, Some(text.as_bytes()), Profile::Fast, HOST, None),
            Err(Failure::Nothing)
        );
        assert!(!paths.record().exists());
    }

    #[test]
    fn a_file_it_cannot_rewrite_is_left_alone() {
        let (_directory, paths) = fixture();
        let bytes = b"# caf\xe9\n";
        std::fs::write(&paths.config, bytes).unwrap();
        assert!(matches!(load(&paths).0, ConfigState::Unusable(_)));
        assert!(matches!(
            apply(&paths, Some(bytes), Profile::Fast, HOST, None),
            Err(Failure::Unreadable(_))
        ));
        assert_eq!(std::fs::read(&paths.config).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_not_replaced() {
        let (directory, paths) = fixture();
        let target = directory.path().join("dotfiles");
        std::fs::write(&target, "[wsl2]\n").unwrap();
        std::os::unix::fs::symlink(&target, &paths.config).unwrap();
        assert!(matches!(load(&paths).0, ConfigState::Unusable(_)));
        assert!(matches!(
            apply(&paths, Some(b"[wsl2]\n"), Profile::Fast, HOST, None),
            Err(Failure::Unreadable(_))
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "[wsl2]\n");
    }
}
