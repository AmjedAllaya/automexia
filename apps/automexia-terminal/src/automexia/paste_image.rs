//! Paste a clipboard picture as the path of a saved file.
//!
//! Command-line programs, agents among them, read a picture from a file and
//! cannot take it from the terminal. When a paste finds a picture and no text,
//! the picture is saved on this computer and its path is pasted, written for
//! the shell in that pane and, in WSL, as the path inside the distribution.
//! Nothing adds Enter. All of it runs on a worker thread.

pub mod path_text;
pub mod read;
pub mod store;

use automexia_image::clipboard::{png_from_clipboard, ClipboardImageError};
use path_text::Destination;
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const REMOTE: &str = "A picture can be pasted only into a terminal on this computer: the file it would point to is not on the other machine.";
pub const TOO_LARGE: &str =
    "The picture on the clipboard is too large to save, so nothing was pasted.";
pub const UNREADABLE: &str =
    "The picture on the clipboard could not be read, so nothing was pasted.";
pub const NOT_SAVED: &str =
    "The picture on the clipboard could not be saved, so nothing was pasted.";
pub const NO_GUEST_PATH: &str =
    "WSL cannot reach the folder that holds pasted pictures, so nothing was pasted.";

/// What the pane can do with a path on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pane {
    /// A session on another machine.
    Remote,
    Local(Destination),
}

/// Save the clipboard's picture and return the text to paste. `Ok(None)` means
/// the clipboard holds no picture. `guest_path` names a Windows file as a WSL
/// distribution sees it.
pub fn run(
    source: read::Source,
    pane: &Pane,
    directory: Option<PathBuf>,
    now: SystemTime,
    guest_path: impl FnOnce(&Path, Option<&str>) -> Option<String>,
) -> Result<Option<String>, &'static str> {
    let error = |error| match error {
        ClipboardImageError::TooLarge => TOO_LARGE,
        ClipboardImageError::Unreadable => UNREADABLE,
    };
    let Some(picture) = source().map_err(error)? else {
        return Ok(None);
    };
    let Pane::Local(destination) = pane else {
        return Err(REMOTE);
    };
    let png = png_from_clipboard(picture).map_err(error)?;
    let file =
        store::save(&png, &directory.ok_or(NOT_SAVED)?, now).map_err(|_| NOT_SAVED)?;
    let path = match destination {
        Destination::Wsl { distribution } => {
            guest_path(&file, distribution.as_deref()).ok_or(NO_GUEST_PATH)?
        }
        _ => file.to_str().ok_or(NOT_SAVED)?.to_owned(),
    };
    if path.chars().any(char::is_control) {
        return Err(NOT_SAVED);
    }
    // The trailing space separates this path from what is typed or pasted next,
    // as with a dropped file.
    Ok(Some(path_text::quoted(&path, destination) + " "))
}

/// The text a dropped file inserts into `pane`. A file name is untrusted: one
/// that is not text, or holds a control character such as a line break, gives
/// nothing. It reads no file and starts no process.
pub fn dropped_text(file: &Path, pane: &Pane) -> Option<String> {
    let path = file
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))?;
    let destination = match pane {
        Pane::Local(destination) => destination,
        // The other machine's shell is taken to be a POSIX one.
        Pane::Remote => &Destination::Posix,
    };
    let guest = matches!(destination, Destination::Wsl { .. })
        .then(|| super::places::guest_path_from_windows(path))
        .flatten();
    let path = guest.as_deref().unwrap_or(path);
    Some(path_text::quoted(path, destination) + " ")
}

/// The path inside `distribution` of a file on a Windows drive, asked of the
/// WSL launcher `wsl`.
#[cfg(windows)]
pub fn wsl_guest_path(
    wsl: &Path,
    file: &Path,
    distribution: Option<&str>,
) -> Option<String> {
    guest_path(file, distribution, |arguments| {
        let (success, output) = super::wsl::query(wsl, arguments).ok()?;
        success.then_some(output)
    })
}

/// Only Windows has WSL.
#[cfg(not(windows))]
pub fn wsl_guest_path(
    _wsl: &Path,
    _file: &Path,
    _distribution: Option<&str>,
) -> Option<String> {
    None
}

/// `wslpath`, run by `ask`, knows where the distribution mounts Windows drives.
/// Where it cannot be asked, the default `/mnt` location is used.
#[cfg(any(windows, test))]
fn guest_path(
    file: &Path,
    distribution: Option<&str>,
    ask: impl FnOnce(&[&str]) -> Option<Vec<u8>>,
) -> Option<String> {
    let text = file.to_str()?;
    let windows = text.replace('\\', "/");
    let mut arguments = Vec::new();
    if let Some(distribution) =
        distribution.filter(|name| super::wsl::valid_distribution_name(name))
    {
        arguments.extend(["--distribution", distribution]);
    }
    arguments.extend(["--exec", "wslpath", "-a", "-u", &windows]);
    ask(&arguments)
        .and_then(|output| guest_answer(&output))
        .or_else(|| super::places::guest_path_from_windows(text))
}

/// One absolute Linux path on one line.
#[cfg(any(windows, test))]
fn guest_answer(output: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(output).ok()?;
    let path = text.strip_suffix('\n').unwrap_or(text);
    (path.starts_with('/') && !path.chars().any(char::is_control))
        .then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_image::clipboard::{ClipboardImage, ClipboardImageFormat};

    /// The smallest useful clipboard picture: a 1×1 Windows bitmap.
    fn picture() -> read::Source {
        let mut bytes = Vec::new();
        bytes.extend(40u32.to_le_bytes());
        bytes.extend(1i32.to_le_bytes());
        bytes.extend(1i32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(32u16.to_le_bytes());
        for _ in 0..6 {
            bytes.extend(0u32.to_le_bytes());
        }
        bytes.extend([1, 2, 3, 0]);
        Box::new(move || {
            Ok(Some(ClipboardImage {
                format: ClipboardImageFormat::Dib,
                bytes,
            }))
        })
    }

    fn never(_: &Path, _: Option<&str>) -> Option<String> {
        panic!("only a WSL pane asks for a guest path")
    }

    #[test]
    fn a_dropped_name_is_one_quoted_word() {
        let file = Path::new("/tmp/my file;id&.txt");
        for pane in [Pane::Local(Destination::Posix), Pane::Remote] {
            assert_eq!(
                dropped_text(file, &pane).as_deref(),
                Some("'/tmp/my file;id&.txt' ")
            );
        }
        let windows = Path::new(r"C:\Users\Example\a & calc.txt");
        assert_eq!(
            dropped_text(windows, &Pane::Local(Destination::Windows)).as_deref(),
            Some("\"C:\\Users\\Example\\a & calc.txt\" ")
        );
        assert_eq!(
            dropped_text(windows, &Pane::Local(Destination::PowerShell)).as_deref(),
            Some(r"'C:\Users\Example\a & calc.txt' ")
        );
    }

    #[test]
    fn a_dropped_file_gets_its_path_inside_wsl() {
        let pane = Pane::Local(Destination::Wsl { distribution: None });
        assert_eq!(
            dropped_text(Path::new(r"C:\Users\Example\a b.txt"), &pane).as_deref(),
            Some("'/mnt/c/Users/Example/a b.txt' ")
        );
    }

    #[test]
    fn a_name_with_a_control_character_is_not_inserted() {
        for name in ["/tmp/a\nid", "/tmp/a\rid", "/tmp/a\u{1b}[201~id"] {
            assert_eq!(
                dropped_text(Path::new(name), &Pane::Local(Destination::Posix)),
                None,
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_picture_becomes_a_saved_file_and_its_quoted_path() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("my pictures").join("pasted");
        let text = run(
            picture(),
            &Pane::Local(Destination::Posix),
            Some(folder.clone()),
            SystemTime::now(),
            never,
        )
        .unwrap()
        .unwrap();
        let file = std::fs::read_dir(&folder)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        // A Windows temporary folder has backslashes, which POSIX quoting writes
        // outside the quotes.
        let word = path_text::quoted(file.to_str().unwrap(), &Destination::Posix);
        assert_eq!(text, format!("{word} "));
        assert!(std::fs::read(file).unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_wsl_pane_gets_the_path_inside_its_distribution() {
        let root = tempfile::tempdir().unwrap();
        let mut asked = None;
        let text = run(
            picture(),
            &Pane::Local(Destination::Wsl {
                distribution: Some("Example".into()),
            }),
            Some(root.path().join("pasted")),
            SystemTime::now(),
            |file, distribution| {
                asked = Some((file.to_owned(), distribution.map(str::to_owned)));
                Some("/mnt/c/Users/Jo Doe/p.png".into())
            },
        );
        assert_eq!(text, Ok(Some("'/mnt/c/Users/Jo Doe/p.png' ".into())));
        let (file, distribution) = asked.unwrap();
        assert!(file.starts_with(root.path()));
        assert_eq!(distribution.as_deref(), Some("Example"));
    }

    #[test]
    fn nothing_is_saved_for_a_remote_pane_or_without_a_picture() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("pasted");
        let empty: read::Source = Box::new(|| Ok(None));
        for (source, pane, expected) in [
            (empty, Pane::Local(Destination::Posix), Ok(None)),
            (picture(), Pane::Remote, Err(REMOTE)),
        ] {
            assert_eq!(
                run(
                    source,
                    &pane,
                    Some(folder.clone()),
                    SystemTime::now(),
                    never
                ),
                expected
            );
            assert!(!folder.exists());
        }
        let broken: read::Source = Box::new(|| Err(ClipboardImageError::TooLarge));
        assert_eq!(
            run(
                broken,
                &Pane::Local(Destination::Posix),
                Some(folder),
                SystemTime::now(),
                never
            ),
            Err(TOO_LARGE)
        );
    }

    #[test]
    fn wslpath_is_asked_in_the_pane_s_distribution_with_a_fallback() {
        let file = Path::new(r"C:\Users\Jo Doe\p.png");
        let mut asked = Vec::new();
        let answered = guest_path(file, Some("Example-24.04"), |arguments| {
            asked = arguments.iter().map(|word| (*word).to_owned()).collect();
            Some(b"/windows/c/Users/Jo Doe/p.png\n".to_vec())
        });
        assert_eq!(answered.as_deref(), Some("/windows/c/Users/Jo Doe/p.png"));
        assert_eq!(
            asked,
            [
                "--distribution",
                "Example-24.04",
                "--exec",
                "wslpath",
                "-a",
                "-u",
                "C:/Users/Jo Doe/p.png"
            ]
        );
        // An unusable name is never passed on; no answer means the default.
        for distribution in [None, Some("-u root")] {
            let fallback = guest_path(file, distribution, |arguments| {
                assert_eq!(arguments[0], "--exec");
                None
            });
            assert_eq!(fallback.as_deref(), Some("/mnt/c/Users/Jo Doe/p.png"));
        }
    }

    #[test]
    fn only_one_absolute_linux_path_is_accepted_from_wslpath() {
        assert_eq!(
            guest_answer(b"/mnt/c/a b.png\n").as_deref(),
            Some("/mnt/c/a b.png")
        );
        for bad in [
            &b"C:\\a.png\n"[..],
            b"/a\n/b\n",
            b"",
            b"\xff\xfe/",
            b"/a\x1b",
        ] {
            assert_eq!(guest_answer(bad), None, "{bad:?}");
        }
    }
}
