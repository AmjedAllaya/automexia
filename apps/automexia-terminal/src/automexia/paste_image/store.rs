//! The private folder that holds pasted pictures.
//!
//! A program reads the file after the path is pasted, so the file outlives the
//! paste. The folder stays bounded: old and surplus pictures are removed each
//! time a new one is saved.

use crate::automexia::private_fs;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Pictures kept, including the newest one.
pub const MAX_KEPT: usize = 32;
/// Pictures older than this are removed at the next paste.
pub const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Entries looked at in one clean-up.
const MAX_SCANNED: usize = 4_096;
const PREFIX: &str = "paste-";
const SUFFIX: &str = ".png";

/// The per-user folder for pasted pictures. It is in the user's own cache, so
/// the system may clear it and no other account can read it.
pub fn directory() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("automexia").join("pasted-pictures"))
}

fn is_ours(name: &str) -> bool {
    name.starts_with(PREFIX) && name.ends_with(SUFFIX)
}

/// Remove pictures that are too old, then the oldest above `keep`. Only
/// regular files with this module's names are touched.
fn prune(directory: &Path, now: SystemTime, keep: usize) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut pictures: Vec<(SystemTime, PathBuf)> = entries
        .take(MAX_SCANNED)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(is_ours))
        .filter_map(|entry| {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).ok()?;
            metadata
                .is_file()
                .then(|| Some((metadata.modified().ok()?, path)))?
        })
        .collect();
    pictures.sort_by_key(|picture| std::cmp::Reverse(picture.0));
    for (index, (modified, path)) in pictures.into_iter().enumerate() {
        let expired = now.duration_since(modified).is_ok_and(|age| age > MAX_AGE);
        if expired || index >= keep {
            let _ = fs::remove_file(path);
        }
    }
}

/// Save one PNG under a new name that only this user can read.
pub fn save(png: &[u8], directory: &Path, now: SystemTime) -> io::Result<PathBuf> {
    let parent = directory
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    fs::create_dir_all(parent)?;
    private_fs::ensure_private_child_directory(directory)
        .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?;
    prune(directory, now, MAX_KEPT - 1);

    let stamp = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    for attempt in 0..16_u8 {
        let path = directory.join(format!("{PREFIX}{stamp}-{attempt}{SUFFIX}"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(png) {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pictures(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_picture_is_saved_privately_and_never_overwrites_another() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("automexia").join("pasted-pictures");
        let now = SystemTime::now();
        let first = save(b"one", &folder, now).unwrap();
        let second = save(b"two", &folder, now).unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode(&folder) & 0o777, 0o700);
            assert_eq!(mode(&first) & 0o777, 0o600);
        }
    }

    #[test]
    fn old_and_surplus_pictures_are_removed_and_other_files_are_not() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("pictures");
        let now = SystemTime::now();
        for index in 0..MAX_KEPT + 5 {
            save(b"x", &folder, now + Duration::from_millis(index as u64)).unwrap();
        }
        assert_eq!(pictures(&folder).len(), MAX_KEPT);

        fs::write(folder.join("notes.txt"), "mine").unwrap();
        let later = now + MAX_AGE + Duration::from_secs(60);
        let newest = save(b"new", &folder, later).unwrap();
        assert_eq!(
            pictures(&folder),
            [
                "notes.txt".to_owned(),
                newest.file_name().unwrap().to_str().unwrap().to_owned()
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let folder = root.path().join("pictures");
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        assert!(save(b"x", &folder, SystemTime::now()).is_err());
        assert!(pictures(&elsewhere).is_empty());
    }
}
