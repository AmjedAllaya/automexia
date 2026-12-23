//! What an administrator allows on this machine. A policy only takes away: it
//! wins over the person's own setting, and one that cannot be read or
//! understood turns updates off rather than guessing what was meant.
//!
//! Linux and BSD read `/etc/automexia/update-policy.toml`, macOS
//! `/Library/Application Support/Automexia/update-policy.toml`, and Windows the
//! `SOFTWARE\Policies\Automexia` registry key, which Group Policy writes.

#[cfg(any(not(windows), test))]
use std::fs::File;
#[cfg(any(not(windows), test))]
use std::io::{self, Read};
#[cfg(any(not(windows), test))]
use std::path::Path;

/// Larger files are refused.
#[cfg(any(not(windows), test))]
const MAX_POLICY_BYTES: u64 = 4 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Whether this machine may ask GitHub for releases.
    pub check: bool,
    /// Whether an installation may be changed: an update or going back.
    pub install: bool,
}

impl Policy {
    /// What holds where no policy is set.
    pub const OPEN: Self = Self {
        check: true,
        install: true,
    };
    pub const CLOSED: Self = Self {
        check: false,
        install: false,
    };

    /// Nothing can be installed where nothing may be asked for.
    fn new(check: bool, install: bool) -> Self {
        Self {
            check,
            install: check && install,
        }
    }
}

/// The policy of this machine, read again each time.
pub fn machine_policy() -> Policy {
    #[cfg(windows)]
    {
        registry_policy()
    }
    #[cfg(target_os = "macos")]
    {
        file_policy(Path::new(
            "/Library/Application Support/Automexia/update-policy.toml",
        ))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        file_policy(Path::new("/etc/automexia/update-policy.toml"))
    }
}

#[cfg(any(not(windows), test))]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(default = "allowed")]
    check: bool,
    #[serde(default = "allowed")]
    install: bool,
}

#[cfg(any(not(windows), test))]
fn allowed() -> bool {
    true
}

/// A file that is absent sets nothing. A link is followed, because some systems
/// manage `/etc` through links.
#[cfg(any(not(windows), test))]
fn file_policy(path: &Path) -> Policy {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Policy::OPEN
        }
        Err(_) => return Policy::CLOSED,
    };
    let mut text = String::new();
    // Anything but a small text file, a device for one, is not a policy.
    let readable = file.metadata().is_ok_and(|entry| entry.is_file())
        && file
            .take(MAX_POLICY_BYTES + 1)
            .read_to_string(&mut text)
            .is_ok_and(|read| read as u64 <= MAX_POLICY_BYTES);
    if !readable {
        return Policy::CLOSED;
    }
    toml::from_str::<Written>(&text).map_or(Policy::CLOSED, |written| {
        Policy::new(written.check, written.install)
    })
}

/// Values `UpdateCheck` and `UpdateInstall`, each a DWORD: 0 turns off.
#[cfg(windows)]
fn registry_policy() -> Policy {
    use std::io;
    use winreg::enums::{KEY_READ, KEY_WOW64_64KEY};

    let key = match winreg::HKLM.open_subkey_with_flags(
        r"SOFTWARE\Policies\Automexia",
        KEY_READ | KEY_WOW64_64KEY,
    ) {
        Ok(key) => key,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Policy::OPEN,
        Err(_) => return Policy::CLOSED,
    };
    // A value of another type or number is not understood, so it forbids.
    let allows = |name: &str| match key.get_value::<u32, _>(name) {
        Ok(value) => value == 1,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    };
    Policy::new(allows("UpdateCheck"), allows("UpdateInstall"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &[u8]) -> Policy {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("update-policy.toml");
        std::fs::write(&path, text).unwrap();
        file_policy(&path)
    }

    #[test]
    fn a_machine_without_a_policy_is_open() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(file_policy(&folder.path().join("none.toml")), Policy::OPEN);
        assert_eq!(written(b""), Policy::OPEN);
        assert_eq!(written(b"# nothing set\n"), Policy::OPEN);
    }

    #[test]
    fn each_permission_can_be_taken_away() {
        let no_install = Policy {
            check: true,
            install: false,
        };
        assert_eq!(written(b"install = false\n"), no_install);
        assert_eq!(written(b"check = false\n"), Policy::CLOSED);
        // Installing needs asking, whatever the second line says.
        assert_eq!(written(b"check = false\ninstall = true\n"), Policy::CLOSED);
        assert_eq!(written(b"check = true\ninstall = true\n"), Policy::OPEN);
    }

    #[test]
    fn a_policy_that_is_not_understood_turns_updates_off() {
        for text in [
            &b"instal = false\n"[..],
            b"check = \"no\"\n",
            b"check = 0\n",
            b"[updates]\ncheck = false\n",
            b"check = false\ncheck = true\n",
            b"\xff\xfe",
            &[b'#'; MAX_POLICY_BYTES as usize + 1],
        ] {
            assert_eq!(written(text), Policy::CLOSED, "{text:?}");
        }
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(file_policy(folder.path()), Policy::CLOSED);
    }
}
