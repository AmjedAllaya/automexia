//! What the update helper may know and touch: this copy's install receipt, and
//! one private folder where a downloaded package waits.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use automexia_update::checksums::is_plain_file_name;
use automexia_update::notes::MAX_KEPT_BYTES;
use automexia_update::{MAX_RECEIPT_BYTES, RECEIPT_FILE};
use automexia_update_helper::{
    open_unchangeable, Download, Held, Installation, Proof, Stored, PROOF_FILES,
};

use super::private_fs::{self, PrivateFsError, WriteLock};

const FOLDER: &str = "updates";
const LOCK: &str = "staging.lock";
/// What changed in the releases an update crosses.
const NOTES: &str = "whats-new.json";
/// Holds the copy of the helper that runs a Windows installer.
const FINISHER: &str = "finisher";
/// Every release asset starts with this, so only downloads are ever cleared.
const ASSET_PREFIX: &str = "automexia-";

/// The path of the running program. macOS reports the link a program was
/// started through, so it is followed into the bundle.
pub(super) fn running_program() -> io::Result<PathBuf> {
    let program = std::env::current_exe()?;
    if cfg!(target_os = "macos") {
        fs::canonicalize(program)
    } else {
        Ok(program)
    }
}

/// The copy of Automexia that the running executable belongs to.
pub struct ThisCopy {
    program: Option<PathBuf>,
    data: Option<PathBuf>,
}

impl ThisCopy {
    pub fn current() -> Self {
        Self {
            program: running_program()
                .ok()
                .and_then(|executable| executable.parent().map(Path::to_path_buf)),
            data: rio_backend::config::product::try_config_dir_path(),
        }
    }

    /// The staging folder, made private. The person's configuration folder may
    /// itself be a link to somewhere they chose; what is inside it may not.
    fn folder(&self) -> io::Result<PathBuf> {
        let data = self.data.as_deref().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(data)?;
        let folder = fs::canonicalize(data)?.join(FOLDER);
        private_fs::ensure_private_child_directory(&folder).map_err(refused)?;
        Ok(folder)
    }

    /// The bytes last given to [`Installation::keep_notes`].
    pub fn kept_notes(&self) -> io::Result<Option<Vec<u8>>> {
        private_fs::read_bounded_regular(&self.folder()?.join(NOTES), MAX_KEPT_BYTES)
            .map_err(refused)
    }
}

/// Where this copy's receipt may be. Packages put it beside the programs,
/// except Linux system packages, whose programs share a `bin` folder and keep
/// their data in `share`, and macOS bundles, which keep it in `Resources`.
fn receipt_folders(program: &Path) -> Vec<PathBuf> {
    let mut folders = vec![program.to_path_buf()];
    let named = |name| program.file_name().is_some_and(|folder| folder == name);
    if let Some(parent) = program.parent() {
        if cfg!(target_os = "linux") && named("bin") {
            folders.push(parent.join("share").join("automexia"));
        }
        if named("MacOS") && parent.file_name().is_some_and(|name| name == "Contents") {
            folders.push(parent.join("Resources"));
        }
    }
    folders
}

impl Installation for ThisCopy {
    fn program(&self) -> Option<PathBuf> {
        self.program.clone()
    }

    fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
        let Some(program) = &self.program else {
            return Ok(None);
        };
        for folder in receipt_folders(program) {
            let receipt = private_fs::read_bounded_untrusted_regular(
                &folder.join(RECEIPT_FILE),
                MAX_RECEIPT_BYTES,
            )
            .map_err(refused)?;
            if receipt.is_some() {
                return Ok(receipt);
            }
        }
        Ok(None)
    }

    fn staged(&self, name: &str) -> io::Result<Option<Box<dyn Stored>>> {
        let path = self.folder()?.join(plain(name)?);
        let file = private_fs::open_private_file(&path).map_err(refused)?;
        Ok(file.map(|file| Box::new(file) as Box<dyn Stored>))
    }

    fn create(&self, name: &str) -> io::Result<Box<dyn Download>> {
        let name = plain(name)?;
        let folder = self.folder()?;
        let lock = private_fs::open_private_lock(&folder.join(LOCK)).map_err(refused)?;
        let lock = WriteLock::try_acquire(lock).map_err(|error| match error {
            TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
            TryLockError::Error(error) => error,
        })?;
        // One package waits at a time, so the folder stays bounded.
        clear(&folder)?;
        let partial = folder.join(format!("{name}.partial"));
        let file = private_fs::create_private_file(&partial).map_err(refused)?;
        Ok(Box::new(Pending {
            file,
            partial,
            kept: folder.join(name),
            folder,
            _lock: lock,
        }))
    }

    fn keep_proof(&self, proof: &Proof) -> io::Result<()> {
        let folder = self.folder()?;
        let parts = [&proof.checksums, &proof.signature, &proof.manifest];
        for ((name, limit), bytes) in PROOF_FILES.into_iter().zip(parts) {
            private_fs::atomic_write_private(
                &folder,
                &folder.join(name),
                bytes,
                limit,
                ".proof-",
            )
            .map_err(refused)?;
        }
        Ok(())
    }

    fn proof(&self) -> io::Result<Option<Proof>> {
        let folder = self.folder()?;
        let mut parts = Vec::with_capacity(PROOF_FILES.len());
        for (name, limit) in PROOF_FILES {
            let part = private_fs::read_bounded_regular(&folder.join(name), limit)
                .map_err(refused)?;
            let Some(part) = part else {
                return Ok(None);
            };
            parts.push(part);
        }
        let mut parts = parts.into_iter();
        Ok(parts.next().zip(parts.next()).zip(parts.next()).map(
            |((checksums, signature), manifest)| Proof {
                checksums,
                signature,
                manifest,
            },
        ))
    }

    fn keep_notes(&self, notes: &[u8]) -> io::Result<()> {
        let folder = self.folder()?;
        private_fs::atomic_write_private(
            &folder,
            &folder.join(NOTES),
            notes,
            MAX_KEPT_BYTES,
            ".notes-",
        )
        .map_err(refused)
    }

    fn held(&self, name: &str) -> io::Result<Option<Held>> {
        let path = self.folder()?.join(plain(name)?);
        // First refuse a link, and a file that others could change.
        if private_fs::open_private_file(&path)
            .map_err(refused)?
            .is_none()
        {
            return Ok(None);
        }
        let file = open_unchangeable(&path)?;
        Ok(Some(Held {
            path,
            file: Box::new(file),
        }))
    }

    fn staging_folder(&self) -> io::Result<PathBuf> {
        self.folder()
    }

    fn finisher_folder(&self) -> io::Result<PathBuf> {
        let folder = self.folder()?.join(FINISHER);
        private_fs::ensure_private_child_directory(&folder).map_err(refused)?;
        Ok(folder)
    }
}

/// A download that is not yet verified. It disappears unless it is kept.
struct Pending {
    file: File,
    partial: PathBuf,
    kept: PathBuf,
    folder: PathBuf,
    _lock: WriteLock,
}

impl Write for Pending {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Download for Pending {
    fn keep(self: Box<Self>) -> io::Result<()> {
        self.file.sync_all()?;
        fs::rename(&self.partial, &self.kept)?;
        private_fs::sync_directory(&self.folder).map_err(refused)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // After `keep` there is nothing left under this name.
        let _ = fs::remove_file(&self.partial);
    }
}

/// Removes earlier downloads, finished or not. A link is removed, not followed.
fn clear(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(ASSET_PREFIX)
            && !entry.file_type()?.is_dir()
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn plain(name: &str) -> io::Result<&str> {
    is_plain_file_name(name)
        .then_some(name)
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

fn refused(_: PrivateFsError) -> io::Error {
    io::Error::other("the update file or folder was refused")
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    const NAME: &str = "automexia-9.9.9-linux-x64-portable.tar.gz";

    fn copy(root: &Path) -> ThisCopy {
        ThisCopy {
            program: Some(root.join("program")),
            data: Some(root.join("data")),
        }
    }

    fn staged(copy: &ThisCopy, name: &str) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        copy.staged(name).unwrap()?.read_to_end(&mut bytes).unwrap();
        Some(bytes)
    }

    fn download(copy: &ThisCopy, name: &str, bytes: &[u8]) -> Box<dyn Download> {
        let mut pending = copy.create(name).unwrap();
        pending.write_all(bytes).unwrap();
        pending
    }

    #[test]
    fn only_a_kept_download_is_left_behind() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        assert_eq!(staged(&copy, NAME), None);

        drop(download(&copy, NAME, b"unverified"));
        assert_eq!(staged(&copy, NAME), None);
        assert_eq!(folder_names(root.path()), [LOCK]);

        download(&copy, NAME, b"verified").keep().unwrap();
        assert_eq!(staged(&copy, NAME).unwrap(), b"verified");
        assert_eq!(folder_names(root.path()), [NAME, LOCK]);
    }

    #[test]
    fn a_new_download_replaces_the_earlier_one_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        download(&copy, NAME, b"old").keep().unwrap();
        let folder = root.path().join("data").join(FOLDER);
        fs::write(folder.join("notes.txt"), b"mine").unwrap();
        fs::write(folder.join("automexia-1.0.0.msi.partial"), b"stopped").unwrap();

        let next = "automexia-10.0.0-linux-x64-portable.tar.gz";
        download(&copy, next, b"new").keep().unwrap();
        assert_eq!(folder_names(root.path()), [next, "notes.txt", LOCK]);
    }

    #[test]
    fn a_second_download_waits_for_the_first() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        let first = download(&copy, NAME, b"first");
        let second = copy.create(NAME).err().expect("two downloads at once");
        assert_eq!(second.kind(), io::ErrorKind::WouldBlock);
        first.keep().unwrap();
        assert!(copy.create(NAME).is_ok());
    }

    #[test]
    fn the_signed_files_are_kept_and_read_back_together() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        assert_eq!(copy.proof().unwrap(), None);
        assert_eq!(copy.program().unwrap(), root.path().join("program"));
        let proof = Proof {
            checksums: b"sums".to_vec(),
            signature: b"signature".to_vec(),
            manifest: b"manifest".to_vec(),
        };
        copy.keep_proof(&proof).unwrap();
        assert_eq!(copy.proof().unwrap(), Some(proof.clone()));
        // A new download does not take the proof away; a missing part does.
        download(&copy, NAME, b"package").keep().unwrap();
        assert_eq!(copy.proof().unwrap(), Some(proof));
        fs::remove_file(root.path().join("data").join(FOLDER).join("SHA256SUMS"))
            .unwrap();
        assert_eq!(copy.proof().unwrap(), None);
    }

    #[test]
    fn the_notes_are_kept_for_the_next_start() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        assert_eq!(copy.kept_notes().unwrap(), None);
        copy.keep_notes(b"earlier").unwrap();
        copy.keep_notes(b"later").unwrap();
        // A new download does not take them away.
        download(&copy, NAME, b"package").keep().unwrap();
        assert_eq!(copy.kept_notes().unwrap().unwrap(), b"later");
        assert!(copy.keep_notes(&vec![b' '; MAX_KEPT_BYTES + 1]).is_err());
    }

    #[test]
    fn an_installer_package_is_held_and_its_copy_has_a_folder_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        assert!(copy.held(NAME).unwrap().is_none());
        download(&copy, NAME, b"package").keep().unwrap();

        let mut held = copy.held(NAME).unwrap().unwrap();
        assert_eq!(held.path.file_name().unwrap(), NAME);
        let mut bytes = Vec::new();
        held.file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"package");

        let finisher = copy.finisher_folder().unwrap();
        fs::write(finisher.join("automexia-update-helper.exe"), b"copy").unwrap();
        // Windows refuses to remove a package while it is held.
        drop(held);
        // A new download clears packages, not the folder of a running copy.
        download(&copy, NAME, b"again").keep().unwrap();
        assert!(finisher.join("automexia-update-helper.exe").is_file());
    }

    #[test]
    fn names_that_could_leave_the_folder_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        for name in ["", "..", "../up", "a/b", "a\\b", ".hidden"] {
            assert!(copy.create(name).is_err(), "{name}");
            assert!(copy.staged(name).is_err(), "{name}");
            assert!(copy.held(name).is_err(), "{name}");
        }
    }

    #[test]
    fn the_receipt_is_read_from_beside_the_program_and_bounded() {
        let root = tempfile::tempdir().unwrap();
        let copy = copy(root.path());
        assert_eq!(copy.receipt().unwrap(), None);
        let program = root.path().join("program");
        fs::create_dir(&program).unwrap();
        fs::write(program.join(RECEIPT_FILE), b"{}").unwrap();
        assert_eq!(copy.receipt().unwrap().unwrap(), b"{}");
        fs::write(program.join(RECEIPT_FILE), vec![0; MAX_RECEIPT_BYTES + 1]).unwrap();
        assert!(copy.receipt().is_err());
    }

    #[test]
    fn a_system_package_keeps_its_receipt_beside_its_other_data() {
        let root = tempfile::tempdir().unwrap();
        let mut copy = copy(root.path());
        copy.program = Some(root.path().join("bin"));
        let shared = root.path().join("share").join("automexia");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join(RECEIPT_FILE), b"shared").unwrap();
        let found = copy.receipt().unwrap();
        if cfg!(target_os = "linux") {
            assert_eq!(found.unwrap(), b"shared");
        } else {
            assert_eq!(found, None);
        }
        // A receipt beside the program is the one that counts.
        fs::create_dir(root.path().join("bin")).unwrap();
        fs::write(root.path().join("bin").join(RECEIPT_FILE), b"beside").unwrap();
        assert_eq!(copy.receipt().unwrap().unwrap(), b"beside");
    }

    #[test]
    fn a_bundle_keeps_its_receipt_in_resources() {
        let root = tempfile::tempdir().unwrap();
        let mut copy = copy(root.path());
        let contents = root.path().join("Some.app").join("Contents");
        copy.program = Some(contents.join("MacOS"));
        fs::create_dir_all(contents.join("Resources")).unwrap();
        fs::write(contents.join("Resources").join(RECEIPT_FILE), b"mac").unwrap();
        assert_eq!(copy.receipt().unwrap().unwrap(), b"mac");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_configuration_folder_works_but_a_linked_download_does_not() {
        use std::os::unix::fs::{symlink, PermissionsExt as _};
        let root = tempfile::tempdir().unwrap();
        let chosen = root.path().join("dotfiles");
        fs::create_dir(&chosen).unwrap();
        symlink(&chosen, root.path().join("data")).unwrap();
        let copy = copy(root.path());
        download(&copy, NAME, b"verified").keep().unwrap();

        let folder = chosen.join(FOLDER);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&folder) & 0o777, 0o700);
        assert_eq!(mode(&folder.join(NAME)) & 0o777, 0o600);

        let outside = root.path().join("outside");
        fs::write(&outside, b"elsewhere").unwrap();
        fs::remove_file(folder.join(NAME)).unwrap();
        symlink(&outside, folder.join(NAME)).unwrap();
        assert!(copy.staged(NAME).is_err());
        // Replacing it removes the link, not the file it points to.
        download(&copy, NAME, b"again").keep().unwrap();
        assert_eq!(fs::read(&outside).unwrap(), b"elsewhere");
        assert_eq!(staged(&copy, NAME).unwrap(), b"again");
    }

    fn folder_names(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root.join("data").join(FOLDER))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}
