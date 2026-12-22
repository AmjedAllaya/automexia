//! Download the package this installation needs and verify it, without
//! installing anything.

use std::io::{self, Read, Write};

use automexia_update::protocol::{Failure, StageReport, StageResult};
use automexia_update::{
    parse_receipt, Artifact, ArtifactCheck, Candidate, Package, ReleaseKey, Version,
};

use crate::check::{newest_verified, Fetch, Problem};

/// What only the installed program knows: how it was delivered and where a
/// download waits. The program implements it with its private file adapter.
pub trait Installation {
    /// The bytes of the install receipt, or `None` when there is none.
    fn receipt(&self) -> io::Result<Option<Vec<u8>>>;

    /// An earlier download kept under `name`, opened for reading.
    fn staged(&self, name: &str) -> io::Result<Option<Box<dyn Read>>>;

    /// Discards earlier downloads and starts one that will be named `name`.
    /// Fails with [`io::ErrorKind::WouldBlock`] while another one is running.
    fn create(&self, name: &str) -> io::Result<Box<dyn Download>>;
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
    let Some((candidate, release)) = newest_verified(fetch, installed, keys)? else {
        return Ok(StageResult::Current);
    };
    let version = release.version().to_string();
    // Without a receipt this build does not know what would replace it.
    let Some(artifact) =
        package(installation).and_then(|package| release.package(package))
    else {
        return Ok(StageResult::Manual { version });
    };
    if !already_staged(installation, artifact) {
        download(fetch, installation, candidate, artifact)?;
    }
    Ok(StageResult::Staged { version })
}

fn package(installation: &dyn Installation) -> Option<Package> {
    let receipt = installation.receipt().ok().flatten()?;
    parse_receipt(&receipt).ok()
}

/// Whether an earlier download is still exactly the signed file. Anything else,
/// including one that cannot be read, is downloaded again.
fn already_staged(installation: &dyn Installation, artifact: &Artifact) -> bool {
    let Ok(Some(file)) = installation.staged(artifact.name()) else {
        return false;
    };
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
