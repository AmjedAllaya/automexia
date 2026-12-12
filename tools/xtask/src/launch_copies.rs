//! Where `cargo automexia` keeps the per-launch copies of the debug executable.
//!
//! Windows refuses to delete or replace an executable while any process still
//! runs it, so a launch runs a private copy and leaves Cargo's own output
//! unlocked. Keeping those copies inside the Cargo target made `cargo clean`
//! fail with "Access is denied" for as long as one ran, and that is longer than
//! the last window: Automexia's WSL keep-warm helper is a detached
//! `automexia.exe` that outlives every window by design (ADR 0101), so it keeps
//! its copy locked after the window closes.
//!
//! On Windows the copies therefore live in the contributor's local application
//! data, a directory Cargo never cleans, in a child keyed by the Cargo target
//! they belong to. Platforms that let a running executable be deleted keep the
//! copies in the target as before, as does any machine that has no safe local
//! application directory. `AUTOMEXIA_LAUNCH_DIR` chooses a directory on any
//! platform.

use super::{path_is_reparse_point, require, TaskResult};
use sha2::{Digest, Sha256};
use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Absolute directory that holds the per-target launch copy directories instead
/// of the default location.
pub(crate) const LAUNCH_DIR_ENV: &str = "AUTOMEXIA_LAUNCH_DIR";
const USER_LOCAL_PARENT: &str = "Automexia";
const USER_LOCAL_DIRECTORY: &str = "dev-launch";
/// Sixteen hexadecimal digits keep the path short and make a collision between
/// two checkouts on one machine negligible.
const KEY_HEX_DIGITS: usize = 16;
/// Windows reports an image that is mapped, or opened for a moment by a
/// scanner, with these codes as well as with access denied.
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    /// A directory the contributor chose with `AUTOMEXIA_LAUNCH_DIR`.
    Chosen,
    /// The local application data of the current user, outside every target.
    UserLocal,
    /// Inside the Cargo target: the platform allows deleting a running
    /// executable, or no safe user-local directory exists.
    CargoTarget,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LaunchDirectory {
    pub(crate) path: PathBuf,
    pub(crate) placement: Placement,
}

/// The copies removed from, and the copies kept in, one directory.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Reclaimed {
    pub(crate) removed: usize,
    pub(crate) retained: usize,
}

/// A stable, short name for one Cargo target, so checkouts never share a copy
/// directory and never reclaim each other's copies.
fn target_key(target: &Path) -> String {
    let mut key = String::with_capacity(KEY_HEX_DIGITS);
    for byte in Sha256::digest(target.to_string_lossy().as_bytes()) {
        if key.len() == KEY_HEX_DIGITS {
            break;
        }
        write!(&mut key, "{byte:02x}").expect("writing to String cannot fail");
    }
    key
}

/// Decide the location from explicit inputs. `chosen` is the value of
/// [`LAUNCH_DIR_ENV`] and `user_local` the local application data directory on a
/// platform that locks running executables; every other platform passes `None`.
fn plan(
    target: &Path,
    legacy_name: &str,
    chosen: Option<&OsStr>,
    user_local: Option<&OsStr>,
) -> TaskResult<LaunchDirectory> {
    let key = target_key(target);
    if let Some(chosen) = chosen.filter(|value| !value.is_empty()) {
        let base = PathBuf::from(chosen);
        require(
            base.is_absolute(),
            &format!("{LAUNCH_DIR_ENV} must be an absolute directory"),
        )?;
        return Ok(LaunchDirectory {
            path: base.join(key),
            placement: Placement::Chosen,
        });
    }
    if let Some(local) = user_local
        .map(PathBuf::from)
        .filter(|local| local.is_absolute())
    {
        return Ok(LaunchDirectory {
            path: local
                .join(USER_LOCAL_PARENT)
                .join(USER_LOCAL_DIRECTORY)
                .join(key),
            placement: Placement::UserLocal,
        });
    }
    Ok(LaunchDirectory {
        path: target.join(legacy_name),
        placement: Placement::CargoTarget,
    })
}

/// The directory that holds this target's launch copies.
pub(crate) fn locate(target: &Path, legacy_name: &str) -> TaskResult<LaunchDirectory> {
    let user_local = if cfg!(windows) {
        env::var_os("LOCALAPPDATA")
    } else {
        None
    };
    let planned = plan(
        target,
        legacy_name,
        env::var_os(LAUNCH_DIR_ENV).as_deref(),
        user_local.as_deref(),
    )?;
    match planned.placement {
        Placement::CargoTarget => Ok(planned),
        Placement::Chosen => {
            require(
                !has_linked_ancestor(&planned.path)?,
                &format!("{LAUNCH_DIR_ENV} cannot be below a symlink or reparse point"),
            )?;
            Ok(planned)
        }
        // A redirected profile is legitimate but cannot hold executables that
        // the pinned runtime preparation will accept, so the copies stay where
        // they always were rather than failing the launch.
        Placement::UserLocal if has_linked_ancestor(&planned.path)? => {
            plan(target, legacy_name, None, None)
        }
        Placement::UserLocal => Ok(planned),
    }
}

fn has_linked_ancestor(path: &Path) -> TaskResult<bool> {
    for candidate in path.ancestors() {
        match fs::symlink_metadata(candidate) {
            Ok(_) => {
                if path_is_reparse_point(candidate)? {
                    return Ok(true);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "could not inspect {}: {error}",
                    candidate.display()
                ));
            }
        }
    }
    Ok(false)
}

/// Create the directory when it is missing and refuse to use a link in its
/// place. Other users cannot enter a directory created here on Unix.
pub(crate) fn prepare_directory(directory: &LaunchDirectory) -> TaskResult {
    let path = &directory.path;
    match fs::symlink_metadata(path) {
        Ok(metadata) => require(
            metadata.is_dir() && !path_is_reparse_point(path)?,
            "refusing to use a symlink/reparse point as the runtime directory",
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    format!("could not create {}: {error}", parent.display())
                })?;
            }
            match create_private_directory(path) {
                // A concurrent launch created it first.
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => require(
                    !path_is_reparse_point(path)?,
                    "refusing to use a symlink/reparse point as the runtime directory",
                ),
                Err(error) => Err(format!(
                    "could not create runtime directory {}: {error}",
                    path.display()
                )),
            }
        }
        Err(error) => Err(format!("could not inspect {}: {error}", path.display())),
    }
}

fn create_private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::DirBuilder::new().create(path)
    }
}

/// `automexia-<process>-<generation>` with the Windows `.exe` suffix when
/// present: exactly the names `generation_binary_name` produces. Anything else
/// in the directory, including the pinned console runtime, is not a copy.
fn is_generated_copy(name: &str, executable: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(executable)
        .and_then(|rest| rest.strip_prefix('-'))
    else {
        return false;
    };
    let rest = rest.strip_suffix(".exe").unwrap_or(rest);
    let mut numbers = rest.split('-');
    let number = |part: Option<&str>| {
        part.is_some_and(|part| {
            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    number(numbers.next()) && number(numbers.next()) && numbers.next().is_none()
}

fn still_in_use(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
        || (cfg!(windows)
            && matches!(
                error.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
            ))
}

/// Remove the generated copies that no process runs. A copy that a process
/// still runs is kept and retried by the next launch.
pub(crate) fn reclaim_stale_copies(
    directory: &Path,
    executable: &str,
) -> TaskResult<Reclaimed> {
    let mut reclaimed = Reclaimed::default();
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("could not read {}: {error}", directory.display()))?
    {
        let entry = entry.map_err(|error| format!("runtime entry failed: {error}"))?;
        let file_type = entry.file_type().map_err(|error| {
            format!("could not inspect {}: {error}", entry.path().display())
        })?;
        let name = entry.file_name();
        if !file_type.is_file() || !is_generated_copy(&name.to_string_lossy(), executable)
        {
            continue;
        }
        match fs::remove_file(entry.path()) {
            Ok(()) => reclaimed.removed += 1,
            // Another launch removed it first.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) if still_in_use(&error) => reclaimed.retained += 1,
            Err(error) => {
                return Err(format!(
                    "could not remove stale runtime copy {}: {error}",
                    entry.path().display()
                ));
            }
        }
    }
    Ok(reclaimed)
}

/// Earlier versions kept the copies, and the console runtime beside them, in a
/// child of the Cargo target. Reclaim what no process runs there, and remove
/// the folder once nothing in it runs so `cargo clean` meets no leftover. A
/// link in its place is never entered. `None` when there is nothing to sweep.
pub(crate) fn sweep_legacy_directory(
    legacy: &Path,
    current: &Path,
    executable: &str,
) -> TaskResult<Option<Reclaimed>> {
    if legacy == current {
        return Ok(None);
    }
    let metadata = match fs::symlink_metadata(legacy) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!("could not inspect {}: {error}", legacy.display()));
        }
    };
    if !metadata.is_dir() || path_is_reparse_point(legacy)? {
        return Ok(None);
    }
    let reclaimed = reclaim_stale_copies(legacy, executable)?;
    if reclaimed.retained == 0 {
        // Generated by earlier launches and no longer used; a leftover
        // companion that cannot be removed is harmless and retried later.
        let _ = fs::remove_dir_all(legacy);
    }
    Ok(Some(reclaimed))
}

/// What a launch tells the contributor about the copies it left behind.
pub(crate) fn report_lines(
    directory: &LaunchDirectory,
    reclaimed: &Reclaimed,
    legacy: Option<&Reclaimed>,
    windows: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    if reclaimed.removed > 0 || reclaimed.retained > 0 {
        lines.push(format!(
            "runtime copies      removed {} stale, retained {} still in use",
            reclaimed.removed, reclaimed.retained
        ));
    }
    if reclaimed.retained > 0 && windows {
        // A copy outside the target no longer stops `cargo clean`, so the
        // advice to release it applies only where it still can.
        lines.push(if directory.placement == Placement::CargoTarget {
            "                    a retained copy is an open Automexia window or the WSL \
             keep-warm helper, which keeps running after the last window closes, and \
             `cargo clean` fails while it runs; turn keep-warm off under [wsl] or run \
             `wsl --shutdown` (see docs/TROUBLESHOOTING.md)"
                .to_owned()
        } else {
            "                    a retained copy is an open Automexia window or the WSL \
             keep-warm helper, which keeps running after the last window closes; the \
             next launch after it exits removes it, and `cargo clean` is not affected"
                .to_owned()
        });
    }
    if let Some(legacy) = legacy.filter(|legacy| legacy.retained > 0) {
        lines.push(format!(
            "                    {} copies in the Cargo target's earlier runtime folder \
             still run; `cargo clean` fails until they exit",
            legacy.retained
        ));
    }
    if windows && directory.placement == Placement::CargoTarget {
        lines.push(format!(
            "                    launch copies stay in the Cargo target because no safe \
             local application directory is available; set {LAUNCH_DIR_ENV} to an \
             absolute directory so `cargo clean` can run beside an open window"
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = "automexia-runtime";

    fn absolute(name: &str) -> PathBuf {
        if cfg!(windows) {
            Path::new(r"C:\fixture").join(name)
        } else {
            Path::new("/fixture").join(name)
        }
    }

    fn touch(directory: &Path, name: &str) {
        fs::write(directory.join(name), b"generated").unwrap();
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn the_target_key_is_stable_short_and_per_target() {
        let first = target_key(&absolute("one/target"));
        assert_eq!(first, target_key(&absolute("one/target")));
        assert_eq!(first.len(), KEY_HEX_DIGITS);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, target_key(&absolute("two/target")));
    }

    #[test]
    fn a_chosen_directory_wins_and_is_keyed_by_target() {
        let target = absolute("target");
        let base = absolute("chosen");
        let local = absolute("local");
        let planned = plan(
            &target,
            LEGACY,
            Some(base.as_os_str()),
            Some(local.as_os_str()),
        )
        .unwrap();

        assert_eq!(planned.placement, Placement::Chosen);
        assert_eq!(planned.path, base.join(target_key(&target)));
    }

    #[test]
    fn a_relative_or_blank_choice_is_not_silently_accepted() {
        let target = absolute("target");
        let error =
            plan(&target, LEGACY, Some(OsStr::new("relative/dir")), None).unwrap_err();
        assert!(error.contains(LAUNCH_DIR_ENV) && error.contains("absolute"));

        // A blank value is the same as an unset one.
        let blank = plan(&target, LEGACY, Some(OsStr::new("")), None).unwrap();
        assert_eq!(blank.placement, Placement::CargoTarget);
    }

    #[test]
    fn local_application_data_keeps_copies_out_of_the_target() {
        let target = absolute("project/target");
        let local = absolute("profile/local");
        let planned = plan(&target, LEGACY, None, Some(local.as_os_str())).unwrap();

        assert_eq!(planned.placement, Placement::UserLocal);
        assert_eq!(
            planned.path,
            local
                .join("Automexia")
                .join("dev-launch")
                .join(target_key(&target))
        );
        assert!(!planned.path.starts_with(&target));
    }

    #[test]
    fn without_a_safe_user_directory_copies_stay_in_the_target() {
        let target = absolute("project/target");
        let expected = target.join(LEGACY);

        // Platforms that can delete a running executable, an unset variable,
        // and a relative one all keep the previous location.
        for local in [None, Some(OsStr::new("")), Some(OsStr::new("relative"))] {
            let planned = plan(&target, LEGACY, None, local).unwrap();
            assert_eq!(planned.placement, Placement::CargoTarget);
            assert_eq!(planned.path, expected);
        }
    }

    #[test]
    fn only_generated_copy_names_are_reclaimable() {
        for name in [
            "automexia-1-2",
            "automexia-29260-1796984305410.exe",
            "automexia-0-0.exe",
        ] {
            assert!(is_generated_copy(name, "automexia"), "{name}");
        }
        for name in [
            "automexia",
            "automexia-",
            "automexia--1",
            "automexia-1",
            "automexia-1-",
            "automexia-1-2-3",
            "automexia-a-2",
            "automexia-1-2.exe.bak",
            "automexia-1-2.dll",
            "automexia-notes.txt",
            "xautomexia-1-2",
            "conpty.dll",
            "OpenConsole.exe",
        ] {
            assert!(!is_generated_copy(name, "automexia"), "{name}");
        }
    }

    #[test]
    fn reclaiming_removes_only_generated_copies() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path();
        touch(directory, "automexia-42-1234");
        touch(directory, "automexia-43-99.exe");
        touch(directory, "conpty.dll");
        touch(directory, "automexia-notes.txt");
        touch(directory, "other-42-1234");
        fs::create_dir(directory.join("automexia-5-6")).unwrap();

        let reclaimed = reclaim_stale_copies(directory, "automexia").unwrap();

        assert_eq!(
            reclaimed,
            Reclaimed {
                removed: 2,
                retained: 0
            }
        );
        assert_eq!(
            names(directory),
            [
                "automexia-5-6",
                "automexia-notes.txt",
                "conpty.dll",
                "other-42-1234"
            ]
        );
    }

    #[test]
    fn a_missing_directory_is_an_error_not_an_empty_success() {
        let temporary = tempfile::tempdir().unwrap();
        let error = reclaim_stale_copies(&temporary.path().join("absent"), "automexia")
            .unwrap_err();
        assert!(error.contains("could not read"));
    }

    #[test]
    fn permission_denied_and_windows_lock_codes_count_as_in_use() {
        assert!(still_in_use(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
        assert!(!still_in_use(&io::Error::from(io::ErrorKind::NotFound)));
        assert!(!still_in_use(&io::Error::from(io::ErrorKind::Other)));
        assert_eq!(
            still_in_use(&io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION)),
            cfg!(windows)
        );
        assert_eq!(
            still_in_use(&io::Error::from_raw_os_error(ERROR_LOCK_VIOLATION)),
            cfg!(windows)
        );
    }

    #[test]
    fn preparing_creates_nested_directories_once_and_accepts_an_existing_one() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = LaunchDirectory {
            path: temporary
                .path()
                .join("nested")
                .join("dev-launch")
                .join("key"),
            placement: Placement::UserLocal,
        };

        prepare_directory(&directory).unwrap();
        assert!(directory.path.is_dir());
        prepare_directory(&directory).unwrap();

        // A regular file in its place is refused rather than replaced.
        let file = temporary.path().join("file");
        fs::write(&file, b"not a directory").unwrap();
        let blocked = LaunchDirectory {
            path: file,
            placement: Placement::Chosen,
        };
        assert!(prepare_directory(&blocked).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_created_directory_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;

        let temporary = tempfile::tempdir().unwrap();
        let directory = LaunchDirectory {
            path: temporary.path().join("key"),
            placement: Placement::Chosen,
        };
        prepare_directory(&directory).unwrap();
        let mode = fs::metadata(&directory.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o} lets other users enter");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_used_or_entered() {
        use std::os::unix::fs::symlink;

        let temporary = tempfile::tempdir().unwrap();
        let outside = temporary.path().join("outside");
        fs::create_dir(&outside).unwrap();
        touch(&outside, "automexia-1-2");
        let link = temporary.path().join("link");
        symlink(&outside, &link).unwrap();

        let directory = LaunchDirectory {
            path: link.clone(),
            placement: Placement::Chosen,
        };
        assert!(prepare_directory(&directory).is_err());
        assert!(has_linked_ancestor(&link.join("key")).unwrap());
        assert!(!has_linked_ancestor(&outside.join("key")).unwrap());

        // The legacy sweep neither reclaims nor removes through a link.
        let current = temporary.path().join("current");
        assert_eq!(
            sweep_legacy_directory(&link, &current, "automexia"),
            Ok(None)
        );
        assert_eq!(names(&outside), ["automexia-1-2"]);
    }

    #[test]
    fn the_legacy_folder_is_removed_once_nothing_in_it_runs() {
        let temporary = tempfile::tempdir().unwrap();
        let legacy = temporary.path().join(LEGACY);
        let current = temporary.path().join("current");
        fs::create_dir_all(legacy.join("x64")).unwrap();
        touch(&legacy, "automexia-42-1234");
        touch(&legacy, "conpty.dll");
        touch(&legacy.join("x64"), "OpenConsole.exe");

        let swept = sweep_legacy_directory(&legacy, &current, "automexia").unwrap();

        assert_eq!(
            swept,
            Some(Reclaimed {
                removed: 1,
                retained: 0
            })
        );
        assert!(!legacy.exists());
    }

    #[test]
    fn the_legacy_sweep_skips_a_missing_folder_and_the_current_one() {
        let temporary = tempfile::tempdir().unwrap();
        let legacy = temporary.path().join(LEGACY);
        let current = temporary.path().join("current");

        assert_eq!(
            sweep_legacy_directory(&legacy, &current, "automexia"),
            Ok(None)
        );

        // When the copies still live in the target there is no earlier folder.
        fs::create_dir(&legacy).unwrap();
        touch(&legacy, "automexia-42-1234");
        assert_eq!(
            sweep_legacy_directory(&legacy, &legacy, "automexia"),
            Ok(None)
        );
        assert_eq!(names(&legacy), ["automexia-42-1234"]);
    }

    #[test]
    fn reports_explain_a_retained_copy_and_a_target_bound_windows_launch() {
        let moved = LaunchDirectory {
            path: absolute("local/key"),
            placement: Placement::UserLocal,
        };
        let in_target = LaunchDirectory {
            path: absolute("target").join(LEGACY),
            placement: Placement::CargoTarget,
        };
        let quiet = Reclaimed::default();
        let busy = Reclaimed {
            removed: 1,
            retained: 2,
        };

        assert!(report_lines(&moved, &quiet, None, true).is_empty());
        assert!(report_lines(&in_target, &quiet, None, false).is_empty());

        let lines = report_lines(&moved, &busy, Some(&busy), true);
        assert_eq!(
            lines[0],
            "runtime copies      removed 1 stale, retained 2 still in use"
        );
        assert!(lines[1].contains("keep-warm") && lines[1].contains("is not affected"));
        assert!(!lines[1].contains("wsl --shutdown"));
        assert!(lines[2].contains("2 copies") && lines[2].contains("cargo clean"));
        assert_eq!(lines.len(), 3);

        // Off Windows a retained copy needs no Windows-specific advice.
        assert_eq!(report_lines(&moved, &busy, None, false).len(), 1);

        // Where the copy is still in the target it does stop `cargo clean`, so
        // the release steps are offered, followed by the placement note.
        let lines = report_lines(&in_target, &busy, None, true);
        assert!(lines[1].contains("wsl --shutdown") && lines[1].contains("fails"));
        assert!(lines[2].contains(LAUNCH_DIR_ENV));
        assert_eq!(lines.len(), 3);

        let lines = report_lines(&in_target, &quiet, None, true);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains(LAUNCH_DIR_ENV));
    }
}
