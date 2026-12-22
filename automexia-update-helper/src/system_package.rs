//! Install a verified DEB or RPM with the system's own package tool.
//!
//! A package tool needs administrator rights, so the person approves it and a
//! second, privileged copy of the helper does the work. That copy trusts nothing
//! the first one said. It copies the waiting package into a folder only an
//! administrator can change, verifies the signed files and that copy, and
//! installs the copy.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_update::protocol::{ApplyResult, Failure};
use automexia_update::{verify_release, Artifact, Channel, Package, ReleaseKey, Version};

use crate::stage::{Proof, PROOF_FILES};

/// The command the privileged copy is started with.
pub(crate) const INSTALL_SYSTEM: &str = "install-system";

/// How the privileged copy says that it refused the files it was given.
pub(crate) const REFUSED: u8 = 3;

/// Where the system's packages put the programs, and so the only place a
/// packaged installation runs from.
pub const SYSTEM_PROGRAMS: &str = "/usr/bin";

/// Where the privileged copy works. Only an administrator can change it.
pub(crate) const PRIVATE_WORK: &str = "/var/cache";

const PKEXEC: &str = "/usr/bin/pkexec";

/// How asking for administrator rights ended.
pub enum Elevated {
    /// The privileged copy ran, or was not allowed to, and ended with this code.
    Ended(i32),
    /// This system has nothing that can ask.
    Unavailable,
}

/// Whether `package` is installed by the system's package tool.
pub(crate) fn takes(package: Package) -> bool {
    matches!(package, Package::LinuxDeb(_) | Package::LinuxRpm(_))
}

/// Has the privileged copy of `helper` install what waits in `staging`, or
/// answers with the command that does.
pub(crate) fn hand_over(
    helper: &Path,
    staging: &Path,
    version: Version,
    elevate: &dyn Fn(&Path, &Path) -> io::Result<Elevated>,
) -> Result<ApplyResult, Failure> {
    let version = version.to_string();
    let ended = elevate(helper, staging).map_err(|_| Failure::Installer)?;
    match ended {
        Elevated::Ended(0) => Ok(ApplyResult::SystemInstalled { version }),
        // polkit: the person closed the question.
        Elevated::Ended(126) => Err(Failure::NotApproved),
        Elevated::Ended(code) if code == i32::from(REFUSED) => {
            Err(Failure::VerificationFailed)
        }
        // polkit: it could not ask, or did not grant.
        Elevated::Ended(127) | Elevated::Unavailable => {
            match command_line(helper, staging) {
                Some(command) => Ok(ApplyResult::Command { version, command }),
                None => Ok(ApplyResult::Manual),
            }
        }
        Elevated::Ended(_) => Err(Failure::Installer),
    }
}

/// The command a person can run themselves, quoted for a POSIX shell. `None`
/// for a path that cannot be printed as it is.
fn command_line(helper: &Path, staging: &Path) -> Option<String> {
    let quoted = |path: &Path| {
        let text = path.to_str()?;
        (!text.chars().any(char::is_control))
            .then(|| format!("'{}'", text.replace('\'', r"'\''")))
    };
    Some(format!(
        "sudo {} {INSTALL_SYSTEM} {}",
        quoted(helper)?,
        quoted(staging)?
    ))
    .filter(|command| command.len() <= automexia_update::protocol::MAX_COMMAND_BYTES)
}

/// Runs the privileged copy through polkit, which asks the person.
pub fn elevate_with_pkexec(helper: &Path, staging: &Path) -> io::Result<Elevated> {
    if !Path::new(PKEXEC).is_file() {
        return Ok(Elevated::Unavailable);
    }
    let status = Command::new(PKEXEC)
        .arg(helper)
        .arg(INSTALL_SYSTEM)
        .arg(staging)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    Ok(Elevated::Ended(status.code().unwrap_or(-1)))
}

/// What the privileged copy does with the staging folder of the person who
/// asked. `install` is given a verified package that the person cannot change.
pub fn install_from(
    staging: &Path,
    package: Package,
    installed: Version,
    keys: &[ReleaseKey],
    private: &Path,
    install: &dyn Fn(&Path) -> io::Result<bool>,
) -> Result<Version, Failure> {
    let proof = read_proof(staging).map_err(|_| Failure::Storage)?;
    let release =
        verify_release(keys, proof.release()).map_err(|_| Failure::VerificationFailed)?;
    let version = release.version();
    if !Channel::of(installed).offers(installed, version) {
        return Err(Failure::VerificationFailed);
    }
    let artifact = release
        .package(package)
        .ok_or(Failure::VerificationFailed)?;
    let source =
        open_regular(&staging.join(artifact.name())).map_err(|_| Failure::Storage)?;
    let work = Work::new(private).map_err(|_| Failure::Storage)?;
    let copy = work.folder.join(artifact.name());
    copy_verified(source, &copy, artifact)?;
    match install(&copy) {
        Ok(true) => Ok(version),
        _ => Err(Failure::Installer),
    }
}

/// The command that installs `package` with this system's package tool, or
/// `None` when it has none for this kind.
pub fn package_install_command(kind: Package, package: &Path) -> Option<Command> {
    let (tool, arguments) = package_tool(kind, &|tool| Path::new(tool).is_file())?;
    let mut command = Command::new(tool);
    command
        .args(arguments)
        .arg(package)
        .stdin(Stdio::null())
        .env("DEBIAN_FRONTEND", "noninteractive");
    Some(command)
}

fn package_tool(
    kind: Package,
    exists: &dyn Fn(&str) -> bool,
) -> Option<(&'static str, &'static [&'static str])> {
    let tools: &[(&str, &[&str])] = match kind {
        Package::LinuxDeb(_) => &[
            (
                "/usr/bin/apt-get",
                // Wait for another installation instead of failing, and never
                // remove anything to make room.
                &[
                    "-o",
                    "DPkg::Lock::Timeout=120",
                    "install",
                    "--yes",
                    "--no-remove",
                ],
            ),
            ("/usr/bin/dpkg", &["--install"]),
        ],
        // The package is not RPM-signed; this program has already verified it.
        // rpm is used because skipping the check through a dependency solver
        // would skip it for packages from the system's repositories too.
        Package::LinuxRpm(_) => &[("/usr/bin/rpm", &["--upgrade", "--nosignature"])],
        _ => return None,
    };
    tools.iter().find(|(tool, _)| exists(tool)).copied()
}

fn read_proof(staging: &Path) -> io::Result<Proof> {
    let mut parts = Vec::with_capacity(PROOF_FILES.len());
    for (name, limit) in PROOF_FILES {
        let mut bytes = Vec::new();
        open_regular(&staging.join(name))?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        parts.push(bytes);
    }
    let mut parts = parts.into_iter();
    match (parts.next(), parts.next(), parts.next()) {
        (Some(checksums), Some(signature), Some(manifest)) => Ok(Proof {
            checksums,
            signature,
            manifest,
        }),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Opens a file the person controls, without following a link or waiting on a
/// pipe.
fn open_regular(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

/// Copies the package and verifies the bytes that were written, not the ones
/// that can still change.
fn copy_verified(
    source: File,
    destination: &Path,
    artifact: &Artifact,
) -> Result<(), Failure> {
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|_| Failure::Storage)?;
    // One byte past the signed size is enough to refuse a longer file.
    let mut source = source.take(artifact.size().saturating_add(1));
    let mut check = artifact.check();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Failure::Storage),
        };
        let bytes = buffer.get(..read).unwrap_or_default();
        check.update(bytes);
        copy.write_all(bytes).map_err(|_| Failure::Storage)?;
    }
    copy.flush().map_err(|_| Failure::Storage)?;
    check
        .matches()
        .then_some(())
        .ok_or(Failure::DownloadMismatch)
}

/// A new folder that is removed again.
struct Work {
    folder: PathBuf,
}

impl Work {
    fn new(parent: &Path) -> io::Result<Self> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |age| age.as_nanos());
        let folder =
            parent.join(format!("automexia-update-{}-{now}", std::process::id()));
        // Fails if it exists, so nothing planted there is ever used.
        fs::create_dir(&folder)?;
        Ok(Self { folder })
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_update::Arch;

    #[test]
    fn each_kind_uses_the_tool_the_system_has() {
        let deb = Package::LinuxDeb(Arch::X64);
        let rpm = Package::LinuxRpm(Arch::Arm64);
        let tool = |kind, present: &[&str]| {
            package_tool(kind, &|tool| present.contains(&tool)).map(|(tool, _)| tool)
        };
        assert_eq!(
            tool(deb, &["/usr/bin/apt-get", "/usr/bin/dpkg"]),
            Some("/usr/bin/apt-get")
        );
        assert_eq!(tool(deb, &["/usr/bin/dpkg"]), Some("/usr/bin/dpkg"));
        assert_eq!(tool(rpm, &["/usr/bin/rpm"]), Some("/usr/bin/rpm"));
        assert_eq!(tool(deb, &["/usr/bin/rpm"]), None);
        assert_eq!(tool(rpm, &["/usr/bin/apt-get"]), None);
        assert_eq!(tool(Package::MacOsDmg, &["/usr/bin/rpm"]), None);
    }

    #[test]
    fn the_printed_command_is_quoted_and_printable() {
        assert_eq!(
            command_line(
                Path::new("/usr/bin/automexia-update-helper"),
                Path::new("/home/a b/it's here")
            )
            .as_deref(),
            Some(
                r"sudo '/usr/bin/automexia-update-helper' install-system '/home/a b/it'\''s here'"
            )
        );
        assert_eq!(
            command_line(Path::new("/usr/bin/x"), Path::new("/tmp/a\nrm -rf")),
            None
        );
        let long = "a".repeat(4096);
        assert_eq!(
            command_line(Path::new("/usr/bin/x"), Path::new(&long)),
            None
        );
    }

    #[test]
    fn how_approval_ended_decides_the_answer() {
        let version = Version::parse("9.9.9").unwrap();
        let ask = |ended: fn() -> Elevated| {
            hand_over(
                Path::new("/usr/bin/automexia-update-helper"),
                Path::new("/tmp/staging"),
                version,
                &|_, _| Ok(ended()),
            )
        };
        assert_eq!(
            ask(|| Elevated::Ended(0)),
            Ok(ApplyResult::SystemInstalled {
                version: "9.9.9".to_owned()
            })
        );
        assert_eq!(ask(|| Elevated::Ended(126)), Err(Failure::NotApproved));
        assert_eq!(
            ask(|| Elevated::Ended(i32::from(REFUSED))),
            Err(Failure::VerificationFailed)
        );
        assert_eq!(ask(|| Elevated::Ended(1)), Err(Failure::Installer));
        for unasked in [(|| Elevated::Ended(127)) as fn() -> Elevated, || {
            Elevated::Unavailable
        }] {
            assert!(
                matches!(ask(unasked), Ok(ApplyResult::Command { command, .. })
                    if command.starts_with("sudo ") && command.ends_with("'/tmp/staging'"))
            );
        }
    }
}
