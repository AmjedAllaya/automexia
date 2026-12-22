//! Replace a macOS application bundle with the one in a verified disk image.
//!
//! The new bundle is copied beside the installed one, so that swapping them is
//! two renames, and the old one is kept for one step back. Nothing needs
//! administrator rights: a folder this user cannot change is left alone.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use automexia_update::protocol::Failure;
use automexia_update::{Package, Version};
use serde::{Deserialize, Serialize};

use crate::apply::VersionOf;

const NEW: &str = "new.app";
const PREVIOUS: &str = "previous.app";
const IMAGE: &str = "image";
const JOURNAL: &str = "journal.json";
const LOCK: &str = "lock";
const MAX_JOURNAL_BYTES: u64 = 1024;

/// Whether `package` replaces an application bundle.
pub(crate) fn takes(package: Package) -> bool {
    matches!(package, Package::MacOsDmg)
}

/// What replacing a bundle needs from the system, passed in so that it can be
/// tested where there are no disk images.
pub trait DiskImages {
    /// Makes the contents of `image` readable at the empty folder `at`.
    fn mount(&self, image: &Path, at: &Path) -> io::Result<()>;
    fn unmount(&self, at: &Path) -> io::Result<()>;
    /// Copies a bundle, with everything its signature covers.
    fn copy(&self, bundle: &Path, to: &Path) -> io::Result<()>;
}

/// The tools macOS ships.
pub struct HostDiskImages;

impl DiskImages for HostDiskImages {
    fn mount(&self, image: &Path, at: &Path) -> io::Result<()> {
        run(Command::new("/usr/bin/hdiutil")
            .args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen"])
            .arg("-mountpoint")
            .arg(at)
            .arg(image))
    }

    fn unmount(&self, at: &Path) -> io::Result<()> {
        let detach = |force: bool| {
            let mut command = Command::new("/usr/bin/hdiutil");
            command.args(["detach", "-quiet"]).arg(at);
            if force {
                command.arg("-force");
            }
            run(&mut command)
        };
        detach(false).or_else(|_| detach(true))
    }

    fn copy(&self, bundle: &Path, to: &Path) -> io::Result<()> {
        run(Command::new("/usr/bin/ditto").arg(bundle).arg(to))
    }
}

fn run(command: &mut Command) -> io::Result<()> {
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| io::ErrorKind::Other.into())
}

/// What the last swap did, so that it can be taken back.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: String,
    previous: String,
}

/// An installed bundle and the folder the updater keeps beside it.
pub(crate) struct Bundle {
    path: PathBuf,
    state: PathBuf,
}

impl Bundle {
    /// The bundle whose programs are in `program`, or `None` when this copy is
    /// not in one that can be replaced.
    pub(crate) fn of(program: &Path) -> Option<Self> {
        let contents = program.parent()?;
        let path = contents.parent()?;
        if program.file_name()? != OsStr::new("MacOS")
            || contents.file_name()? != OsStr::new("Contents")
            || path.extension()? != OsStr::new("app")
        {
            return None;
        }
        // macOS runs a downloaded application that was never moved from a
        // read-only copy of it. Replacing that copy would change nothing.
        if path
            .components()
            .any(|part| part.as_os_str() == OsStr::new("AppTranslocation"))
        {
            return None;
        }
        let mut name = OsString::from(".");
        name.push(path.file_name()?);
        name.push(".update");
        Some(Self {
            path: path.to_path_buf(),
            state: path.parent()?.join(name),
        })
    }

    /// Replaces this bundle with the one in `image`, which has to start and
    /// report `version`.
    pub(crate) fn update(
        &self,
        images: &dyn DiskImages,
        image: &Path,
        version: Version,
        installed: Version,
        version_of: VersionOf,
    ) -> Result<(), Failure> {
        let _lock = self.open()?;
        let new = self.state.join(NEW);
        remove(&new)?;
        self.copy_out(images, image, &new)?;
        if version_of(&program_of(&new)) != Some(version) {
            let _ = remove(&new);
            return Err(Failure::Unstartable);
        }
        let previous = self.state.join(PREVIOUS);
        remove(&previous)?;
        self.write_journal(&Journal {
            version: version.to_string(),
            previous: installed.to_string(),
        })?;
        fs::rename(&self.path, &previous).map_err(|_| Failure::NotWritable)?;
        if fs::rename(&new, &self.path).is_err() {
            let _ = fs::rename(&previous, &self.path);
            return Err(Failure::Storage);
        }
        Ok(())
    }

    /// Puts back the bundle the last update replaced and says which version it
    /// is, or `None` when there is none that belongs to what is running.
    pub(crate) fn rollback(
        &self,
        installed: Version,
        version_of: VersionOf,
    ) -> Result<Option<Version>, Failure> {
        let _lock = self.open()?;
        let previous = self.state.join(PREVIOUS);
        let Some(journal) = self.read_journal() else {
            return Ok(None);
        };
        // Someone may have installed another version over the updated one.
        if journal.version != installed.to_string()
            || !previous.is_dir()
            || version_of(&program_of(&self.path)) != Some(installed)
        {
            return Ok(None);
        }
        let earlier = version_of(&program_of(&previous))
            .filter(|version| version.to_string() == journal.previous)
            .ok_or(Failure::Unstartable)?;
        let replaced = self.state.join(NEW);
        remove(&replaced)?;
        fs::rename(&self.path, &replaced).map_err(|_| Failure::NotWritable)?;
        if fs::rename(&previous, &self.path).is_err() {
            let _ = fs::rename(&replaced, &self.path);
            return Err(Failure::Storage);
        }
        let _ = fs::remove_file(self.state.join(JOURNAL));
        let _ = remove(&replaced);
        Ok(Some(earlier))
    }

    /// Takes the folder beside the bundle, alone, and finishes what an
    /// interrupted swap left behind.
    fn open(&self) -> Result<File, Failure> {
        match fs::create_dir(&self.state) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(Failure::NotWritable),
        }
        if !fs::symlink_metadata(&self.state).is_ok_and(|state| state.is_dir()) {
            return Err(Failure::Storage);
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.state.join(LOCK))
            .map_err(|_| Failure::NotWritable)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Failure::Busy),
            Err(TryLockError::Error(_)) => return Err(Failure::Storage),
        }
        let previous = self.state.join(PREVIOUS);
        if !self.path.exists() && previous.is_dir() {
            fs::rename(&previous, &self.path).map_err(|_| Failure::Storage)?;
        }
        Ok(lock)
    }

    /// Copies the one bundle the image holds to `to`.
    fn copy_out(
        &self,
        images: &dyn DiskImages,
        image: &Path,
        to: &Path,
    ) -> Result<(), Failure> {
        let at = self.state.join(IMAGE);
        // An image left mounted by a stopped run is released first.
        if at.exists() {
            let _ = images.unmount(&at);
            let _ = fs::remove_dir(&at);
        }
        fs::create_dir(&at).map_err(|_| Failure::Storage)?;
        let copied = images
            .mount(image, &at)
            .map_err(|_| Failure::BadPackage)
            .and_then(|()| {
                let bundle = only_bundle(&at).ok_or(Failure::BadPackage)?;
                images.copy(&bundle, to).map_err(|_| Failure::Storage)
            });
        let _ = images.unmount(&at);
        // Only an empty folder is removed, never what is still mounted in it.
        let _ = fs::remove_dir(&at);
        copied
    }

    fn write_journal(&self, journal: &Journal) -> Result<(), Failure> {
        let text = serde_json::to_vec(journal).map_err(|_| Failure::Storage)?;
        let temporary = self.state.join("journal.new");
        fs::write(&temporary, text)
            .and_then(|()| fs::rename(&temporary, self.state.join(JOURNAL)))
            .map_err(|_| Failure::Storage)
    }

    fn read_journal(&self) -> Option<Journal> {
        let mut text = Vec::new();
        File::open(self.state.join(JOURNAL))
            .ok()?
            .take(MAX_JOURNAL_BYTES)
            .read_to_end(&mut text)
            .ok()?;
        serde_json::from_slice(&text).ok()
    }
}

/// The program that says which version a bundle is.
fn program_of(bundle: &Path) -> PathBuf {
    bundle.join("Contents").join("MacOS").join("automexia")
}

/// The single application folder at the top of a mounted image.
fn only_bundle(at: &Path) -> Option<PathBuf> {
    let mut found = None;
    for entry in fs::read_dir(at).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        // A link to a folder, such as the usual one to Applications, is not one.
        if path.extension() == Some(OsStr::new("app"))
            && entry.file_type().ok()?.is_dir()
            && found.replace(path).is_some()
        {
            return None;
        }
    }
    found
}

/// Removes a folder the updater made, if it is there.
fn remove(folder: &Path) -> Result<(), Failure> {
    match fs::remove_dir_all(folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Failure::Storage),
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::started_version;

    fn write_app(app: &Path, version: &str) {
        let programs = app.join("Contents").join("MacOS");
        fs::create_dir_all(&programs).unwrap();
        let program = programs.join("automexia");
        fs::write(&program, format!("#!/bin/sh\necho automexia {version}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The only check that the system's own tools do what the updater needs. CI
    /// runs it on a disposable machine.
    #[test]
    #[ignore = "creates and mounts a disk image"]
    fn the_system_tools_replace_a_bundle_from_a_real_disk_image() {
        let folder = tempfile::tempdir().unwrap();
        let version = |text| Version::parse(text).unwrap();
        // A space in the names is deliberate: the real bundle has one.
        let source = folder.path().join("image source");
        write_app(&source.join("Automexia Terminal.app"), "1.2.3-alpha");
        let image = folder.path().join("test image.dmg");
        run(Command::new("/usr/bin/hdiutil")
            .args(["create", "-quiet", "-format", "UDZO", "-srcfolder"])
            .arg(&source)
            .arg(&image))
        .unwrap();

        let app = folder.path().join("Applications/Automexia Terminal.app");
        write_app(&app, "1.0.0-alpha");
        let bundle = Bundle::of(&app.join("Contents").join("MacOS")).unwrap();
        bundle
            .update(
                &HostDiskImages,
                &image,
                version("1.2.3-alpha"),
                version("1.0.0-alpha"),
                &started_version,
            )
            .unwrap();
        assert_eq!(
            started_version(&program_of(&app)),
            Some(version("1.2.3-alpha"))
        );

        let restored = bundle.rollback(version("1.2.3-alpha"), &started_version);
        assert_eq!(restored, Ok(Some(version("1.0.0-alpha"))));
        assert_eq!(
            started_version(&program_of(&app)),
            Some(version("1.0.0-alpha"))
        );
    }
}
