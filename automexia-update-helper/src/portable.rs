//! Replace a portable installation's own files and keep the previous ones.
//!
//! Only files that the package ships are moved, so anything else a person keeps in
//! the same folder stays where it is. A journal is written before the first file
//! moves: a swap that is interrupted is undone the next time, and a finished one
//! can be undone on request. Moving a running program aside is allowed on every
//! supported system, so nothing has to be closed first.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use automexia_update::protocol::Failure;
use automexia_update::{Package, Version};
use serde::{Deserialize, Serialize};

use crate::stage::Stored;

/// Everything the updater keeps lives in this folder inside the installation.
const STATE: &str = ".update";
const JOURNAL: &str = "journal.json";
const NEW: &str = "new";
const LOCK: &str = "lock";
const MAX_ENTRIES: usize = 2_000;
const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 240;
const MAX_JOURNAL_BYTES: u64 = 1024 * 1024;

/// How a portable package is packed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Format {
    Zip,
    TarGz,
}

impl Format {
    /// `None` for a package that is not replaced by moving files.
    pub fn of(package: Package) -> Option<Self> {
        match package {
            Package::WindowsPortable(_) => Some(Self::Zip),
            Package::LinuxPortable(_) => Some(Self::TarGz),
            _ => None,
        }
    }

    /// The program a package of this kind starts.
    pub fn program(self) -> &'static str {
        match self {
            Self::Zip => "automexia.exe",
            Self::TarGz => "automexia",
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct Journal {
    schema: u32,
    from: String,
    to: String,
    /// False while files are moving.
    complete: bool,
    /// The folder inside [`STATE`] that holds the replaced files.
    backup: String,
    files: Vec<Moved>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Moved {
    path: String,
    /// Whether there was a file to keep before the new one arrived.
    existed: bool,
}

/// One installation, held for one change.
pub(crate) struct Folder {
    program: PathBuf,
    state: PathBuf,
    _lock: File,
}

impl Folder {
    /// Takes the installation and first undoes a swap that did not finish.
    pub fn open(program: &Path) -> Result<Self, Failure> {
        let state = program.join(STATE);
        match fs::create_dir(&state) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(cannot_write(&error)),
        }
        if !is_real_directory(&state) {
            return Err(Failure::NotWritable);
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(state.join(LOCK))
            .map_err(|error| cannot_write(&error))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => Failure::Busy,
            TryLockError::Error(error) => cannot_write(&error),
        })?;
        let folder = Self {
            program: program.to_path_buf(),
            state,
            _lock: lock,
        };
        if let Some(journal) = folder.journal()?.filter(|journal| !journal.complete) {
            folder.undo(&journal)?;
        }
        Ok(folder)
    }

    /// Unpacks a verified package beside the installation and lists its files.
    pub fn unpack(
        &self,
        format: Format,
        package: &mut dyn Stored,
    ) -> Result<Vec<String>, Failure> {
        let into = self.state.join(NEW);
        remove(&into).map_err(|error| cannot_write(&error))?;
        fs::create_dir(&into).map_err(|error| cannot_write(&error))?;
        let mut unpacked = Unpacked::new(&into);
        match format {
            Format::Zip => unpack_zip(package, &mut unpacked)?,
            Format::TarGz => unpack_tar(package, &mut unpacked)?,
        }
        if unpacked.files.iter().any(|path| path == format.program()) {
            Ok(unpacked.files)
        } else {
            Err(Failure::BadPackage)
        }
    }

    /// Removes what [`Self::unpack`] left when it was not moved into place.
    pub fn discard_unpacked(&self) {
        let _ = remove(&self.state.join(NEW));
    }

    /// The unpacked program, to be tried before anything is replaced.
    pub fn unpacked_program(&self, format: Format) -> PathBuf {
        self.state.join(NEW).join(format.program())
    }

    /// Moves the unpacked files into place. Either all of them arrive or the
    /// installation is put back as it was.
    pub fn swap(
        &self,
        from: Version,
        to: Version,
        files: Vec<String>,
    ) -> Result<(), Failure> {
        // A new backup folder each time: a file of an earlier one may still be in
        // use and so impossible to overwrite.
        let backup = format!("previous-{from}-{}", std::process::id());
        let mut moved = Vec::with_capacity(files.len());
        for path in files {
            let existed = match fs::symlink_metadata(self.program.join(&path)) {
                Ok(metadata) if metadata.is_dir() => return Err(Failure::BadPackage),
                Ok(_) => true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(cannot_write(&error)),
            };
            moved.push(Moved { path, existed });
        }
        let mut journal = Journal {
            schema: 1,
            from: from.to_string(),
            to: to.to_string(),
            complete: false,
            backup,
            files: moved,
        };
        self.record(&journal)?;
        if let Err(failure) = self.move_in(&journal) {
            self.undo(&journal)?;
            return Err(failure);
        }
        journal.complete = true;
        self.record(&journal)?;
        self.tidy(&journal.backup);
        Ok(())
    }

    fn move_in(&self, journal: &Journal) -> Result<(), Failure> {
        let backup = self.state.join(&journal.backup);
        let new = self.state.join(NEW);
        for file in &journal.files {
            let place = self.program.join(&file.path);
            if file.existed {
                prepare_parents(&backup, &file.path)?;
                fs::rename(&place, backup.join(&file.path))
                    .map_err(|error| cannot_write(&error))?;
            }
            prepare_parents(&self.program, &file.path)?;
            fs::rename(new.join(&file.path), place)
                .map_err(|error| cannot_write(&error))?;
        }
        Ok(())
    }

    /// Puts back the version the last update replaced, if `installed` is still
    /// the one that update put there.
    pub fn restore(&self, installed: Version) -> Result<Option<Version>, Failure> {
        let Some(journal) = self.journal()? else {
            return Ok(None);
        };
        let (Ok(from), Ok(to)) =
            (Version::parse(&journal.from), Version::parse(&journal.to))
        else {
            return Ok(None);
        };
        if to != installed {
            return Ok(None);
        }
        self.undo(&journal)?;
        Ok(Some(from))
    }

    /// Takes every new file away again and returns what it replaced. Each step
    /// looks at what is on disk, so it can be repeated after an interruption.
    fn undo(&self, journal: &Journal) -> Result<(), Failure> {
        let backup = self.state.join(&journal.backup);
        let discarded = format!("discarded-{}", std::process::id());
        let discard = self.state.join(&discarded);
        for file in journal.files.iter().rev() {
            if !safe_path(&file.path) {
                return Err(Failure::BadPackage);
            }
            let place = self.program.join(&file.path);
            let kept = backup.join(&file.path);
            let replaced = file.existed && fs::symlink_metadata(&kept).is_ok();
            // A file that existed and has no copy was never moved.
            if (replaced || !file.existed) && fs::symlink_metadata(&place).is_ok() {
                prepare_parents(&discard, &file.path)?;
                fs::rename(&place, discard.join(&file.path))
                    .map_err(|error| cannot_write(&error))?;
            }
            if replaced {
                fs::rename(&kept, &place).map_err(|error| cannot_write(&error))?;
            }
        }
        remove(&self.state.join(JOURNAL)).map_err(|error| cannot_write(&error))?;
        self.tidy("");
        Ok(())
    }

    fn journal(&self) -> Result<Option<Journal>, Failure> {
        let path = self.state.join(JOURNAL);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(cannot_write(&error)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_JOURNAL_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|error| cannot_write(&error))?;
        let journal: Journal =
            serde_json::from_slice(&bytes).map_err(|_| Failure::Storage)?;
        let plain_backup = safe_path(&journal.backup) && !journal.backup.contains('/');
        (journal.schema == 1 && plain_backup)
            .then_some(Some(journal))
            .ok_or(Failure::Storage)
    }

    /// Replaces the journal in one step, so a reader never sees half of one.
    fn record(&self, journal: &Journal) -> Result<(), Failure> {
        let bytes = serde_json::to_vec(journal).map_err(|_| Failure::Storage)?;
        let next = self.state.join("journal.next");
        let written = File::create(&next).and_then(|mut file| {
            file.write_all(&bytes)?;
            file.sync_all()
        });
        written
            .and_then(|()| fs::rename(&next, self.state.join(JOURNAL)))
            .map_err(|error| cannot_write(&error))
    }

    /// Removes what is no longer needed. A file that is still in use stays until
    /// a later update.
    fn tidy(&self, backup: &str) {
        let Ok(entries) = fs::read_dir(&self.state) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let keep = [LOCK, JOURNAL, backup]
                .iter()
                .any(|kept| !kept.is_empty() && name == *kept);
            if !keep {
                let _ = remove(&entry.path());
            }
        }
    }
}

/// The files of one package as they are written, with their shared bounds.
struct Unpacked<'a> {
    into: &'a Path,
    files: Vec<String>,
    folded: BTreeSet<String>,
    bytes: u64,
}

impl<'a> Unpacked<'a> {
    fn new(into: &'a Path) -> Self {
        Self {
            into,
            files: Vec::new(),
            folded: BTreeSet::new(),
            bytes: 0,
        }
    }

    fn add(
        &mut self,
        path: &str,
        size: u64,
        mode: u32,
        source: &mut dyn Read,
    ) -> Result<(), Failure> {
        self.bytes = self.bytes.saturating_add(size);
        // Names that differ only in case are one file on some systems.
        if !safe_path(path)
            || self.files.len() >= MAX_ENTRIES
            || self.bytes > MAX_UNPACKED_BYTES
            || !self.folded.insert(path.to_ascii_lowercase())
        {
            return Err(Failure::BadPackage);
        }
        prepare_parents(self.into, path)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.into.join(path))
            .map_err(|error| cannot_write(&error))?;
        let mut source = source.take(size.saturating_add(1));
        let mut buffer = [0; 64 * 1024];
        let mut written = 0u64;
        loop {
            let read = match source.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Failure::BadPackage),
            };
            file.write_all(buffer.get(..read).unwrap_or_default())
                .map_err(|error| cannot_write(&error))?;
            written = written.saturating_add(read as u64);
        }
        if written != size {
            return Err(Failure::BadPackage);
        }
        set_mode(&file, mode).map_err(|error| cannot_write(&error))?;
        file.sync_all().map_err(|error| cannot_write(&error))?;
        self.files.push(path.to_owned());
        Ok(())
    }
}

fn unpack_zip(package: &mut dyn Stored, into: &mut Unpacked) -> Result<(), Failure> {
    let mut archive = zip::ZipArchive::new(package).map_err(|_| Failure::BadPackage)?;
    if archive.len() > MAX_ENTRIES {
        return Err(Failure::BadPackage);
    }
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|_| Failure::BadPackage)?;
        let path = std::str::from_utf8(entry.name_raw())
            .map_err(|_| Failure::BadPackage)?
            .to_owned();
        let mode = entry.unix_mode().unwrap_or(0o644);
        // Only plain files: no folders, links, devices or encrypted entries.
        if entry.encrypted() || !entry.is_file() || !matches!(mode >> 12, 0 | 0o10) {
            return Err(Failure::BadPackage);
        }
        let size = entry.size();
        into.add(&path, size, mode, &mut entry)?;
    }
    Ok(())
}

fn unpack_tar(package: &mut dyn Stored, into: &mut Unpacked) -> Result<(), Failure> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(package));
    let entries = archive.entries().map_err(|_| Failure::BadPackage)?;
    for entry in entries {
        let mut entry = entry.map_err(|_| Failure::BadPackage)?;
        if entry.header().entry_type() != tar::EntryType::Regular {
            return Err(Failure::BadPackage);
        }
        let path = std::str::from_utf8(&entry.path_bytes())
            .map_err(|_| Failure::BadPackage)?
            .to_owned();
        let mode = entry.header().mode().map_err(|_| Failure::BadPackage)?;
        let size = entry.size();
        into.add(&path, size, mode, &mut entry)?;
    }
    Ok(())
}

/// A relative path that stays inside the folder on every system.
fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.eq_ignore_ascii_case(STATE)
                && !part
                    .chars()
                    .any(|c| c.is_control() || r#"\:*?"<>|"#.contains(c))
        })
}

/// Creates the folders above `path` inside `root`, refusing to pass through a
/// link or a file.
fn prepare_parents(root: &Path, path: &str) -> Result<(), Failure> {
    if !root.exists() {
        fs::create_dir(root).map_err(|error| cannot_write(&error))?;
    }
    let mut folder = root.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            break;
        }
        folder.push(part);
        match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if !is_real_directory(&folder) {
                    return Err(Failure::BadPackage);
                }
            }
            Err(error) => return Err(cannot_write(&error)),
        }
    }
    Ok(())
}

fn is_real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// Removes a file, link or folder if it is there, without following links.
fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = if mode & 0o111 == 0 { 0o644 } else { 0o755 };
    file.set_permissions(fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_: &File, _: u32) -> io::Result<()> {
    Ok(())
}

fn cannot_write(error: &io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            Failure::NotWritable
        }
        _ => Failure::Storage,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use zip::write::SimpleFileOptions;

    use super::*;

    /// Unpacks `archive` into a fresh installation folder.
    fn unpack(format: Format, archive: Vec<u8>) -> Result<Vec<String>, Failure> {
        let program = tempfile::tempdir().unwrap();
        let folder = Folder::open(program.path()).unwrap();
        let result = folder.unpack(format, &mut Cursor::new(archive));
        // Nothing may appear outside the folder the updater keeps.
        let names: Vec<_> = fs::read_dir(program.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [STATE]);
        result
    }

    fn zip_of(build: impl FnOnce(&mut zip::ZipWriter<Cursor<Vec<u8>>>)) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        build(&mut writer);
        writer.finish().unwrap().into_inner()
    }

    fn zip_named(names: &[&str]) -> Vec<u8> {
        zip_of(|writer| {
            for name in names {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(b"content").unwrap();
            }
        })
    }

    /// A tar entry with a name written as is, including names a writer refuses.
    fn tar_entry(name: &str, kind: tar::EntryType) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for (name, kind) in [("automexia", tar::EntryType::Regular), (name, kind)] {
            let mut header = tar::Header::new_gnu();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(kind);
            header.set_mode(0o644);
            header.set_size(0);
            header.set_cksum();
            builder.append(&header, io::empty()).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn a_plain_archive_is_unpacked() {
        let files = unpack(Format::Zip, zip_named(&["automexia.exe", "a/b/c.txt"]));
        assert_eq!(files.unwrap(), ["automexia.exe", "a/b/c.txt"]);
        let regular = tar_entry("notes", tar::EntryType::Regular);
        assert_eq!(
            unpack(Format::TarGz, regular).unwrap(),
            ["automexia", "notes"]
        );
    }

    #[test]
    fn hostile_names_are_refused() {
        for name in [
            "../outside",
            "a/../../outside",
            "/absolute",
            "a\\b",
            "C:/drive",
            "a//b",
            "trailing.",
            ".update/journal.json",
            "AUTOMEXIA.exe",
        ] {
            let archive = zip_named(&["automexia.exe", name]);
            assert_eq!(
                unpack(Format::Zip, archive),
                Err(Failure::BadPackage),
                "{name}"
            );
        }
        for name in ["../outside", "/absolute", "a/../b"] {
            let archive = tar_entry(name, tar::EntryType::Regular);
            assert_eq!(
                unpack(Format::TarGz, archive),
                Err(Failure::BadPackage),
                "{name}"
            );
        }
    }

    #[test]
    fn links_folders_and_a_missing_program_are_refused() {
        let link = zip_of(|writer| {
            writer
                .start_file("automexia.exe", SimpleFileOptions::default())
                .unwrap();
            writer
                .add_symlink("link", "/etc", SimpleFileOptions::default())
                .unwrap();
        });
        assert_eq!(unpack(Format::Zip, link), Err(Failure::BadPackage));
        let folder = zip_of(|writer| {
            writer
                .add_directory("folder", SimpleFileOptions::default())
                .unwrap();
        });
        assert_eq!(unpack(Format::Zip, folder), Err(Failure::BadPackage));
        for kind in [
            tar::EntryType::Symlink,
            tar::EntryType::Link,
            tar::EntryType::Directory,
            tar::EntryType::Fifo,
        ] {
            assert_eq!(
                unpack(Format::TarGz, tar_entry("special", kind)),
                Err(Failure::BadPackage),
                "{kind:?}"
            );
        }
        assert_eq!(
            unpack(Format::Zip, zip_named(&["readme"])),
            Err(Failure::BadPackage)
        );
        assert_eq!(
            unpack(Format::Zip, b"not an archive".to_vec()),
            Err(Failure::BadPackage)
        );
    }
}
