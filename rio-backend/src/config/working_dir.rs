//! The folder a new session starts in: the `working-dir` setting,
//! `--working-dir` and a profile's folder.

use std::path::Path;

/// Replace a leading `~` with the home folder: `~` on its own, `~/…`, and on
/// Windows also `~\…`. Anything else, such as `~name`, is returned unchanged,
/// as is every value when the home folder is unknown.
pub fn expand_home(value: &str, home: Option<&Path>) -> String {
    expand(value, home, cfg!(windows))
}

fn expand(value: &str, home: Option<&Path>, backslash_separates: bool) -> String {
    let separates = |c: char| c == '/' || (backslash_separates && c == '\\');
    let expanded = value
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(separates))
        .zip(home)
        .and_then(|(rest, home)| {
            let mut path = home.to_path_buf();
            path.extend(rest.split(separates).filter(|part| !part.is_empty()));
            path.into_os_string().into_string().ok()
        });
    expanded.unwrap_or_else(|| value.to_owned())
}

/// Whether a process can be started in `directory`: it names a folder that
/// exists and that this user may enter.
pub fn is_usable(directory: &str) -> bool {
    // Looking up `.` inside a folder also needs permission to enter it. An
    // empty name would otherwise name the current folder.
    !directory.is_empty()
        && std::fs::metadata(Path::new(directory).join("."))
            .is_ok_and(|metadata| metadata.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(parts: &[&str]) -> String {
        let mut path = Path::new("home").to_path_buf();
        path.extend(parts);
        path.into_os_string().into_string().unwrap()
    }

    #[test]
    fn a_leading_tilde_names_the_home_folder() {
        let home = Some(Path::new("home"));
        for backslash in [false, true] {
            assert_eq!(expand("~", home, backslash), "home");
            assert_eq!(expand("~/", home, backslash), "home");
            assert_eq!(expand("~/a/b", home, backslash), joined(&["a", "b"]));
            assert_eq!(expand("~//a/", home, backslash), joined(&["a"]));
        }
    }

    #[test]
    fn a_backslash_separates_only_where_the_system_says_so() {
        let home = Some(Path::new("home"));
        assert_eq!(expand(r"~\a\b", home, true), joined(&["a", "b"]));
        // Elsewhere a backslash is part of a file name.
        assert_eq!(expand(r"~\a", home, false), r"~\a");
    }

    #[test]
    fn only_a_whole_leading_tilde_is_replaced() {
        let home = Some(Path::new("home"));
        for value in ["~name", "~name/a", "a/~", "/~", " ~", ""] {
            assert_eq!(expand(value, home, true), value);
        }
        assert_eq!(expand("~/a", None, true), "~/a");
    }

    #[test]
    fn only_an_existing_folder_is_usable() {
        let parent = tempfile::tempdir().unwrap();
        let file = parent.path().join("file");
        std::fs::write(&file, "").unwrap();

        assert!(is_usable(parent.path().to_str().unwrap()));
        assert!(is_usable("."));
        assert!(!is_usable(""));
        assert!(!is_usable(file.to_str().unwrap()));
        assert!(!is_usable(parent.path().join("missing").to_str().unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_entered_is_not_usable() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let locked = folder.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600))
            .unwrap();

        // The administrator account may enter any folder.
        let entered = std::fs::metadata(locked.join(".")).is_ok();
        assert_eq!(is_usable(locked.to_str().unwrap()), entered);

        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))
            .unwrap();
        assert!(is_usable(locked.to_str().unwrap()));
    }
}
