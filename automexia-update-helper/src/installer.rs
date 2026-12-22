//! Hand a verified Windows installer package to Windows Installer.
//!
//! The installer replaces every program file, so what starts it is a copy of the
//! helper outside the installation. The copy verifies the package again, holds it
//! open so it cannot be changed, and waits for the installer to finish.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use automexia_update::protocol::Failure;
use automexia_update::{verify_release, Arch, Channel, Package, ReleaseKey, Version};

use crate::stage::{matches_signature, Installation};

/// The command the copy is started with.
pub(crate) const FINISH: &str = "finish";

/// Whether `package` is installed by Windows Installer.
pub(crate) fn takes(package: Package) -> bool {
    matches!(package, Package::WindowsMsi(_))
}

/// Copies `helper` out of the installation and starts it to finish the install.
pub(crate) fn hand_over(
    installation: &dyn Installation,
    helper: &Path,
    start: &dyn Fn(&Path, &str) -> io::Result<()>,
) -> Result<(), Failure> {
    let folder = installation
        .finisher_folder()
        .map_err(|_| Failure::Storage)?;
    let copy = folder.join(helper.file_name().ok_or(Failure::Installer)?);
    // A copy that cannot be removed is still running.
    match fs::remove_file(&copy) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(Failure::Busy),
    }
    fs::copy(helper, &copy).map_err(|_| Failure::Storage)?;
    start(&copy, FINISH).map_err(|_| Failure::Installer)
}

/// What the copy does: verify the waiting package once more and give it to
/// `install`, returning the installer's exit code.
pub fn finish(
    installation: &dyn Installation,
    installed: Version,
    arch: Arch,
    keys: &[ReleaseKey],
    install: &dyn Fn(&Path) -> io::Result<i32>,
) -> Result<i32, Failure> {
    let proof = installation
        .proof()
        .map_err(|_| Failure::Storage)?
        .ok_or(Failure::Storage)?;
    let release =
        verify_release(keys, proof.release()).map_err(|_| Failure::VerificationFailed)?;
    if !Channel::of(installed).offers(installed, release.version()) {
        return Err(Failure::VerificationFailed);
    }
    let artifact = release
        .package(Package::WindowsMsi(arch))
        .ok_or(Failure::VerificationFailed)?;
    let mut held = installation
        .held(artifact.name())
        .map_err(|_| Failure::Storage)?
        .ok_or(Failure::Storage)?;
    if !matches_signature(&mut held.file, artifact) {
        return Err(Failure::DownloadMismatch);
    }
    // The package stays held, and so unchanged, until the installer is done.
    let code = install(&held.path).map_err(|_| Failure::Installer)?;
    drop(held);
    Ok(code)
}

/// Opens a file so that, on Windows, nobody can change, replace or remove it
/// until the handle is closed. Other programs can still read it.
pub fn open_unchangeable(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

/// Runs Windows Installer on `package` and waits for it. Windows shows the
/// progress and asks for approval. The computer is not restarted.
pub fn run_installer(package: &Path) -> io::Result<i32> {
    let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let status = Command::new(Path::new(&root).join("System32").join("msiexec.exe"))
        .arg("/i")
        .arg(installer_path(package))
        .args(["/passive", "/norestart"])
        .status()?;
    status.code().ok_or_else(|| io::ErrorKind::Other.into())
}

/// Windows Installer does not read the `\\?\` form that canonical paths have.
fn installer_path(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(OsString::from(format!(r"\\{share}")));
    }
    match text.strip_prefix(r"\\?\") {
        Some(plain) if plain.as_bytes().get(1) == Some(&b':') => PathBuf::from(plain),
        _ => path.to_path_buf(),
    }
}

/// Starts `program` so that it keeps running after this process and its
/// terminal have ended.
pub fn start_detached(program: &Path, argument: &str) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .arg(argument)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        command.creation_flags(
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB,
        );
        // A job that forbids leaving it refuses the whole start.
        if command.spawn().is_ok() {
            return Ok(());
        }
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_installer_is_given_a_path_it_reads() {
        for (given, expected) in [
            (r"\\?\C:\Users\A B\x.msi", r"C:\Users\A B\x.msi"),
            (r"\\?\UNC\server\share\x.msi", r"\\server\share\x.msi"),
            (r"C:\plain\x.msi", r"C:\plain\x.msi"),
            (r"\\?\Volume{1}\x.msi", r"\\?\Volume{1}\x.msi"),
        ] {
            assert_eq!(
                installer_path(Path::new(given)),
                Path::new(expected),
                "{given}"
            );
        }
    }
}
