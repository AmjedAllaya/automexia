//! Install a waiting package over this installation, or take it back.
//!
//! Nothing from the staging folder is trusted because it is there: the signed
//! files are verified again, the package is hashed again, and the new program has
//! to start before a single file is replaced.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use automexia_update::protocol::{ApplyReport, ApplyResult, Failure};
use automexia_update::{verify_release, Channel, ReleaseKey, Version};

use crate::bundle::{Bundle, DiskImages};
use crate::portable::{Folder, Format};
use crate::stage::{matches_signature, package, supported, Installation};
use crate::system_package::Elevated;
use crate::{bundle, installer, system_package};

/// How long the new program may take to say its version.
const START_LIMIT: Duration = Duration::from_secs(30);

/// Answers the version a program reports, or `None` if it does not start.
pub type VersionOf<'a> = &'a dyn Fn(&Path) -> Option<Version>;

/// What installing needs from the system, passed in so that it can be tested.
pub struct System<'a> {
    pub version_of: VersionOf<'a>,
    /// The running helper, a copy of which runs a Windows installer.
    pub helper: &'a Path,
    /// Starts a program that keeps running after this one has ended.
    pub start: &'a dyn Fn(&Path, &str) -> io::Result<()>,
    /// Where the system's packages put their programs.
    pub system_programs: &'a Path,
    /// Runs the helper with administrator rights on a staging folder.
    pub elevate: &'a dyn Fn(&Path, &Path) -> io::Result<Elevated>,
    /// Reads the disk image a macOS update arrives in.
    pub images: &'a dyn DiskImages,
}

/// Replaces this installation with the waiting package.
pub fn apply(
    installation: &dyn Installation,
    installed: Version,
    keys: &[ReleaseKey],
    system: &System,
) -> ApplyReport {
    let result = try_apply(installation, installed, keys, system)
        .unwrap_or_else(|failure| ApplyResult::Failed { failure });
    ApplyReport::new(installed, result)
}

/// Puts back the version the last [`apply`] replaced.
pub fn rollback(
    installation: &dyn Installation,
    installed: Version,
    system: &System,
) -> ApplyReport {
    let result = try_rollback(installation, installed, system)
        .unwrap_or_else(|failure| ApplyResult::Failed { failure });
    ApplyReport::new(installed, result)
}

/// The folder and archive format of an installation that is replaced by moving
/// files, or `None` when it is updated some other way.
fn portable(installation: &dyn Installation) -> Option<(PathBuf, Format)> {
    let format = Format::of(package(installation)?)?;
    Some((installation.program()?, format))
}

fn try_apply(
    installation: &dyn Installation,
    installed: Version,
    keys: &[ReleaseKey],
    system: &System,
) -> Result<ApplyResult, Failure> {
    let Some(kind) = package(installation).filter(|kind| supported(*kind)) else {
        return Ok(ApplyResult::Manual);
    };
    let Some(proof) = installation.proof().map_err(|_| Failure::Storage)? else {
        return Ok(ApplyResult::Nothing);
    };
    let release =
        verify_release(keys, proof.release()).map_err(|_| Failure::VerificationFailed)?;
    let version = release.version();
    if !Channel::of(installed).offers(installed, version) {
        return Ok(ApplyResult::Nothing);
    }
    let Some(artifact) = release.package(kind) else {
        return Ok(ApplyResult::Manual);
    };
    let Some(mut waiting) = installation
        .staged(artifact.name())
        .map_err(|_| Failure::Storage)?
    else {
        return Ok(ApplyResult::Nothing);
    };
    if !matches_signature(&mut waiting, artifact) {
        return Err(Failure::DownloadMismatch);
    }
    if bundle::takes(kind) {
        drop(waiting);
        let Some(bundle) = installation.program().as_deref().and_then(Bundle::of) else {
            return Ok(ApplyResult::Manual);
        };
        // The image is verified from the same handle whose path is mounted.
        let mut held = installation
            .held(artifact.name())
            .map_err(|_| Failure::Storage)?
            .ok_or(Failure::Storage)?;
        if !matches_signature(&mut held.file, artifact) {
            return Err(Failure::DownloadMismatch);
        }
        bundle.update(
            system.images,
            &held.path,
            version,
            installed,
            system.version_of,
        )?;
        return Ok(ApplyResult::Applied {
            version: version.to_string(),
        });
    }
    if installer::takes(kind) {
        drop(waiting);
        installer::hand_over(installation, system.helper, system.start)?;
        return Ok(ApplyResult::Installer {
            version: version.to_string(),
        });
    }
    if system_package::takes(kind) {
        drop(waiting);
        // Only the packaged copy, in the system's own folder, is replaced by the
        // package tool, and only that copy is run with administrator rights.
        let program = installation.program();
        let Some(name) = system
            .helper
            .file_name()
            .filter(|_| program.as_deref() == Some(system.system_programs))
        else {
            return Ok(ApplyResult::Manual);
        };
        let staging = installation
            .staging_folder()
            .map_err(|_| Failure::Storage)?;
        return system_package::hand_over(
            &system.system_programs.join(name),
            &staging,
            version,
            system.elevate,
        );
    }
    let Some((program, format)) = portable(installation) else {
        return Ok(ApplyResult::Manual);
    };
    let folder = Folder::open(&program)?;
    // The same open file that was just checked is the one unpacked.
    waiting
        .seek(SeekFrom::Start(0))
        .map_err(|_| Failure::Storage)?;
    let swapped = folder.unpack(format, &mut waiting).and_then(|files| {
        if (system.version_of)(&folder.unpacked_program(format)) != Some(version) {
            return Err(Failure::Unstartable);
        }
        folder.swap(installed, version, files)
    });
    folder.discard_unpacked();
    swapped?;
    Ok(ApplyResult::Applied {
        version: version.to_string(),
    })
}

fn try_rollback(
    installation: &dyn Installation,
    installed: Version,
    system: &System,
) -> Result<ApplyResult, Failure> {
    let restored = if package(installation).is_some_and(bundle::takes) {
        let Some(bundle) = installation.program().as_deref().and_then(Bundle::of) else {
            return Ok(ApplyResult::Manual);
        };
        bundle.rollback(installed, system.version_of)?
    } else {
        let Some((program, _)) = portable(installation) else {
            return Ok(ApplyResult::Manual);
        };
        Folder::open(&program)?.restore(installed)?
    };
    Ok(match restored {
        Some(version) => ApplyResult::Restored {
            version: version.to_string(),
        },
        None => ApplyResult::Nothing,
    })
}

/// Runs `program --version` once, bounded in time and output.
pub fn started_version(program: &Path) -> Option<Version> {
    version_within(program, START_LIMIT)
}

fn version_within(program: &Path, limit: Duration) -> Option<Version> {
    let mut command = Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    // The answer is one short line, far below what a pipe holds unread.
    let mut answer = String::new();
    child
        .stdout
        .take()?
        .take(256)
        .read_to_string(&mut answer)
        .ok()?;
    let version = answer.trim().strip_prefix("automexia ")?;
    Version::parse(version).ok().filter(|_| status.success())
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn program(folder: &Path, name: &str, script: &str) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn only_a_program_that_answers_and_succeeds_in_time_has_started() {
        let folder = tempfile::tempdir().unwrap();
        let limit = Duration::from_secs(10);
        let answers =
            |name, script| version_within(&program(folder.path(), name, script), limit);
        assert_eq!(
            answers("good", "[ \"$1\" = --version ] && echo automexia 9.9.9"),
            Version::parse("9.9.9").ok()
        );
        assert_eq!(answers("fails", "echo automexia 9.9.9; exit 1"), None);
        assert_eq!(answers("other", "echo other 9.9.9"), None);
        assert_eq!(answers("silent", "true"), None);
        assert_eq!(version_within(&folder.path().join("absent"), limit), None);
        let hangs = program(folder.path(), "hangs", "exec sleep 30");
        let started = Instant::now();
        assert_eq!(version_within(&hangs, Duration::from_millis(200)), None);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
