//! The Windows side of the default terminal: the registry, finding Windows
//! Terminal, and keeping the session that Windows hands over.

mod handoff;

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

pub use handoff::Session;

use super::registry::{self, Computer, Edition, Registry, State, EDITIONS};
use super::{Action, Standing};

/// The classes that carry calls between a console host and a terminal, one for
/// each of `EDITIONS`, in the same order.
const PROXY_CLASSES: [u128; 2] = [
    0x3171de52_6efa_4aef_8a9f_d02bd67e7a4f,
    0x1833e661_cc81_4dd0_87c6_c2f74bd39efa,
];
/// How long to wait for the session after Windows started this process.
const WAIT_FOR_SESSION: Duration = Duration::from_secs(30);
/// More installed versions of one package than this means a bad answer.
const MAX_PACKAGES: u32 = 16;
const MAX_PACKAGE_UNITS: u32 = 4096;

static INCOMING: Mutex<Option<Session>> = Mutex::new(None);
static HOSTS_HANDOFF: AtomicBool = AtomicBool::new(false);

pub(super) fn hosts_handoff() -> bool {
    HOSTS_HANDOFF.load(Ordering::Relaxed)
}

fn incoming() -> std::sync::MutexGuard<'static, Option<Session>> {
    INCOMING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Wait for the session that Windows started this process to show, and keep it
/// for the first tab. Without one, Windows shows the program in its own console
/// window.
pub(super) fn receive_session() -> bool {
    let proxies = EDITIONS
        .iter()
        .zip(PROXY_CLASSES)
        .filter_map(|(edition, class)| Some((class, package_folder(edition)?)))
        .collect();
    let copies = rio_backend::config::config_dir_path()
        .join("state")
        .join("handoff");
    match handoff::receive(WAIT_FOR_SESSION, proxies, copies) {
        Ok(session) => {
            *incoming() = Some(session);
            HOSTS_HANDOFF.store(true, Ordering::Relaxed);
            true
        }
        Err(error) => {
            tracing::warn!("no session was handed over: {error}");
            false
        }
    }
}

/// The handed-over session, once, for the tab that will show it.
pub fn take_session() -> Option<Session> {
    incoming().take()
}

fn missing_is_fine(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn program() -> io::Result<String> {
    std::env::current_exe()?
        .into_os_string()
        .into_string()
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Automexia's folder name cannot be written to the registry.",
            )
        })
}

pub(super) fn standing() -> io::Result<Standing> {
    if registry::state(&CurrentUser, &program()?)? == State::Active {
        return Ok(Standing::Chosen);
    }
    Ok(match registry::edition_for(&computer()) {
        Ok(_) => Standing::Other,
        Err(blocker) => Standing::Unavailable(blocker.message()),
    })
}

pub(super) fn repair() {
    let spawned = std::thread::Builder::new()
        .name("default-terminal".into())
        .spawn(|| {
            // Only a file that is certainly absent counts, not one that cannot be read.
            let repaired = program().and_then(|program| {
                registry::repair(&mut CurrentUser, &program, |path| {
                    matches!(std::path::Path::new(path).try_exists(), Ok(false))
                })
            });
            if let Err(error) = repaired {
                tracing::warn!("could not repair the default terminal: {error}");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("could not check the default terminal: {error}");
    }
}

pub(super) fn perform(action: Action) -> io::Result<String> {
    registry::apply(&mut CurrentUser, action, &program()?, || {
        registry::edition_for(&computer()).map(|edition| edition.console_class)
    })
}

struct CurrentUser;

impl Registry for CurrentUser {
    fn read(&self, key: &str, value: &str) -> io::Result<Option<String>> {
        let found = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(key)
            .and_then(|key| key.get_value::<String, _>(value));
        match found {
            Ok(data) => Ok(Some(data)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&mut self, key: &str, value: &str, data: &str) -> io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key)?;
        key.set_value(value, &data)
    }

    fn remove_value(&mut self, key: &str, value: &str) -> io::Result<()> {
        missing_is_fine(
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(key, winreg::enums::KEY_SET_VALUE)
                .and_then(|key| key.delete_value(value)),
        )
    }

    fn remove_key(&mut self, key: &str) -> io::Result<()> {
        missing_is_fine(RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(key))
    }
}

fn windows_build() -> Option<(u32, u32)> {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()?;
    let build: String = key.get_value("CurrentBuildNumber").ok()?;
    let revision: u32 = key.get_value("UBR").unwrap_or(0);
    Some((build.parse().ok()?, revision))
}

fn computer() -> Computer {
    Computer {
        windows: windows_build(),
        console_files: teletypewriter::console_handoff_available(),
        packages: EDITIONS
            .iter()
            .flat_map(|edition| package_names(edition.family))
            .collect(),
    }
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(Some(0)).collect()
}

/// The full names of the packages of one family that this person has.
fn package_names(family: &str) -> Vec<String> {
    let family = wide(family);
    let mut count = 0;
    let mut length = 0;
    // SAFETY: a size query; both counts are writable and the buffers are null.
    let sized = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            std::ptr::null_mut(),
            &mut length,
            std::ptr::null_mut(),
        )
    };
    if sized != ERROR_INSUFFICIENT_BUFFER
        || count > MAX_PACKAGES
        || length > MAX_PACKAGE_UNITS
    {
        return Vec::new();
    }
    let mut names = vec![std::ptr::null_mut(); count as usize];
    let mut buffer = vec![0_u16; length as usize];
    // SAFETY: both buffers have exactly the sizes that are passed with them.
    let read = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut length,
            buffer.as_mut_ptr(),
        )
    };
    if read != ERROR_SUCCESS {
        return Vec::new();
    }
    // The buffer holds the names, each ended by a zero.
    buffer
        .split(|&unit| unit == 0)
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Where an installed edition keeps its files.
fn package_folder(edition: &Edition) -> Option<PathBuf> {
    let name = wide(package_names(edition.family).first()?);
    let mut path = [0_u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer and its length describe the same writable array.
    let read = unsafe {
        GetPackagePathByFullName(name.as_ptr(), &mut length, path.as_mut_ptr())
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let length = path.iter().position(|&unit| unit == 0)?;
    Some(std::ffi::OsString::from_wide(&path[..length]).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of this test's own; the real choice is never touched.
    const SCRATCH: &str = r"Software\AutomexiaTest\DefaultTerminalRegistry";

    #[test]
    fn values_are_written_read_and_removed_in_the_user_registry() {
        let mut registry = CurrentUser;
        let key = format!(r"{SCRATCH}\{}", std::process::id());
        assert_eq!(registry.read(&key, "Missing").unwrap(), None);
        registry.remove_value(&key, "Missing").unwrap();
        registry.remove_key(&key).unwrap();

        registry.write(&key, "", "default value").unwrap();
        registry
            .write(&format!(r"{key}\Below"), "Name", "data")
            .unwrap();
        assert_eq!(
            registry.read(&key, "").unwrap().as_deref(),
            Some("default value")
        );
        registry.remove_value(&key, "").unwrap();
        assert_eq!(registry.read(&key, "").unwrap(), None);
        registry.remove_key(&key).unwrap();
        assert_eq!(
            registry.read(&format!(r"{key}\Below"), "Name").unwrap(),
            None
        );
    }

    #[test]
    fn this_windows_reports_its_build_and_packages_without_failing() {
        let (build, _) = windows_build().expect("Windows records its build");
        assert!(build > 10_000);
        assert!(package_names("Automexia.NoSuchPackage_0000000000000").is_empty());
        for name in computer().packages {
            assert!(
                super::super::registry::package_version(&name).is_some(),
                "{name}"
            );
        }
    }

    /// A package's files cannot be loaded by this unpackaged process where
    /// they are, so this fails without the copy.
    #[test]
    fn the_proxy_of_an_installed_terminal_loads() {
        use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        // SAFETY: COM stays initialized for the life of the test process.
        let initialized =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
        assert!(initialized >= 0);
        let copies = tempfile::tempdir().unwrap();
        for (edition, class) in EDITIONS.iter().zip(PROXY_CLASSES) {
            let Some(folder) = package_folder(edition) else {
                eprintln!("not installed, so not checked: {}", edition.family);
                continue;
            };
            handoff::load_proxy(class, &folder, &copies.path().join("handoff")).unwrap();
        }
    }

    #[test]
    fn an_ordinary_process_holds_no_session() {
        assert!(take_session().is_none());
        assert!(!hosts_handoff());
    }
}
