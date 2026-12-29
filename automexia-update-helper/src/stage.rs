//! Download the package this installation needs and verify it, without
//! installing anything.

use std::io::{self, Read, Seek, Write};
use std::path::PathBuf;

use automexia_update::checksums::MAX_CHECKSUMS_BYTES;
use automexia_update::protocol::{Failure, StageReport, StageResult};
use automexia_update::release::{MAX_MANIFEST_BYTES, MAX_SIGNATURE_BYTES};
use automexia_update::{
    parse_receipt, Artifact, ArtifactCheck, Candidate, Package, ReleaseKey,
    SignedRelease, Version,
};

use crate::check::{newest_verified, Fetch, Problem};
use crate::portable::Format;
use crate::{bundle, installer, notes, system_package};

/// The signed files that prove a waiting package, as they are kept beside it,
/// and their size limits.
pub const PROOF_FILES: [(&str, usize); 3] = [
    ("SHA256SUMS", MAX_CHECKSUMS_BYTES),
    ("SHA256SUMS.minisig", MAX_SIGNATURE_BYTES),
    ("release-manifest.json", MAX_MANIFEST_BYTES),
];

/// What only the installed program knows: how it was delivered and where a
/// download waits. The program implements it with its private file adapter.
pub trait Installation {
    /// The folder the running program is in.
    fn program(&self) -> Option<PathBuf>;

    /// The bytes of the install receipt, or `None` when there is none.
    fn receipt(&self) -> io::Result<Option<Vec<u8>>>;

    /// An earlier download kept under `name`, opened for reading.
    fn staged(&self, name: &str) -> io::Result<Option<Box<dyn Stored>>>;

    /// Discards earlier downloads and starts one that will be named `name`.
    /// Fails with [`io::ErrorKind::WouldBlock`] while another one is running.
    fn create(&self, name: &str) -> io::Result<Box<dyn Download>>;

    /// Keeps the signed files that prove the waiting package.
    fn keep_proof(&self, proof: &Proof) -> io::Result<()>;

    /// Keeps what changed, for the new version to show.
    fn keep_notes(&self, notes: &[u8]) -> io::Result<()>;

    /// The files last given to [`Installation::keep_proof`].
    fn proof(&self) -> io::Result<Option<Proof>>;

    /// The waiting download, held so that nobody can change it while it is read
    /// by another program, with the path to give that program.
    fn held(&self, name: &str) -> io::Result<Option<Held>>;

    /// A private folder for the copy of the helper that runs an installer.
    fn finisher_folder(&self) -> io::Result<PathBuf>;

    /// The folder where downloads and their proof wait, for a program that
    /// verifies them again.
    fn staging_folder(&self) -> io::Result<PathBuf>;
}

/// A download that another program is about to read.
pub struct Held {
    pub path: PathBuf,
    pub file: Box<dyn Stored>,
}

/// A kept download, read more than once from the same open file.
pub trait Stored: Read + Seek {}

impl<T: Read + Seek> Stored for T {}

/// The three signed files of a release, kept so an installation can be verified
/// again without the network.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Proof {
    /// `SHA256SUMS`
    pub checksums: Vec<u8>,
    /// `SHA256SUMS.minisig`
    pub signature: Vec<u8>,
    /// `release-manifest.json`
    pub manifest: Vec<u8>,
}

impl Proof {
    pub fn release(&self) -> SignedRelease<'_> {
        SignedRelease {
            checksums: &self.checksums,
            signature: &self.signature,
            manifest: &self.manifest,
        }
    }
}

/// A download in progress. Dropping it without [`Download::keep`] discards it.
pub trait Download: Write {
    fn keep(self: Box<Self>) -> io::Result<()>;
}

/// Leaves a verified package waiting, if a newer release has one for this
/// installation.
pub fn stage(
    fetch: &dyn Fetch,
    installation: &dyn Installation,
    installed: Version,
    keys: &[ReleaseKey],
) -> StageReport {
    let result = run(fetch, installation, installed, keys).unwrap_or_else(|problem| {
        StageResult::Failed {
            failure: problem.failure,
            retry_after_seconds: problem.retry_after_seconds,
        }
    });
    StageReport::new(installed, result)
}

fn run(
    fetch: &dyn Fetch,
    installation: &dyn Installation,
    installed: Version,
    keys: &[ReleaseKey],
) -> Result<StageResult, Problem> {
    let Some(found) = newest_verified(fetch, installed, keys)? else {
        return Ok(StageResult::Current);
    };
    let version = found.release.version().to_string();
    // Without a receipt this build does not know what would replace it, and it
    // downloads only what it can also install.
    let Some(artifact) = package(installation)
        .filter(|package| supported(*package))
        .and_then(|package| found.release.package(package))
    else {
        return Ok(StageResult::Manual { version });
    };
    if !already_staged(installation, artifact) {
        download(fetch, installation, found.candidate, artifact)?;
    }
    installation.keep_proof(&found.proof).map_err(storage)?;
    notes::keep(fetch, installation, &found, keys);
    Ok(StageResult::Staged { version })
}

/// Whether this copy was delivered as a package the helper can install over.
pub fn installs_itself(installation: &dyn Installation) -> bool {
    package(installation).is_some_and(supported)
}

/// Whether the helper can install a package of this kind.
pub(crate) fn supported(package: Package) -> bool {
    Format::of(package).is_some()
        || bundle::takes(package)
        || installer::takes(package)
        || system_package::takes(package)
}

pub(crate) fn package(installation: &dyn Installation) -> Option<Package> {
    let receipt = installation.receipt().ok().flatten()?;
    parse_receipt(&receipt).ok()
}

/// Whether an earlier download is still exactly the signed file. Anything else,
/// including one that cannot be read, is downloaded again.
fn already_staged(installation: &dyn Installation, artifact: &Artifact) -> bool {
    let Ok(Some(mut file)) = installation.staged(artifact.name()) else {
        return false;
    };
    matches_signature(&mut file, artifact)
}

/// Whether everything left to read in `file` is exactly the signed package.
pub(crate) fn matches_signature(file: &mut dyn Stored, artifact: &Artifact) -> bool {
    // One byte past the signed size is enough to refuse a longer file.
    let mut file = file.take(artifact.size().saturating_add(1));
    let mut check = artifact.check();
    let mut buffer = [0; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return check.matches(),
            Ok(read) => check.update(buffer.get(..read).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

fn download(
    fetch: &dyn Fetch,
    installation: &dyn Installation,
    candidate: Candidate,
    artifact: &Artifact,
) -> Result<(), Problem> {
    let url = candidate
        .asset_url(artifact.name())
        .ok_or(Failure::VerificationFailed)?;
    let file = installation.create(artifact.name()).map_err(storage)?;
    let mut checked = Checked {
        file,
        check: artifact.check(),
    };
    fetch.download(&url, artifact.size(), &mut checked)?;
    // Refused bytes are dropped here, and the download with them.
    if !checked.check.matches() {
        return Err(Failure::DownloadMismatch.into());
    }
    checked.file.keep().map_err(storage)
}

fn storage(error: io::Error) -> Problem {
    if error.kind() == io::ErrorKind::WouldBlock {
        Failure::Busy.into()
    } else {
        Failure::Storage.into()
    }
}

/// Hashes exactly what reaches the file.
struct Checked {
    file: Box<dyn Download>,
    check: ArtifactCheck,
}

impl Write for Checked {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.check.update(bytes.get(..written).unwrap_or_default());
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
