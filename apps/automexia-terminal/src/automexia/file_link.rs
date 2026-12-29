//! Links in terminal output that name something on this computer.
//!
//! The text comes from terminal output and is treated as hostile: it selects an
//! existing file or folder here, and at most two numbers. It never makes the
//! platform handler run a program or a script. Only folders and documents that
//! are shown without running anything go there; every other file, and every
//! `file:line` position, opens in an editor.

use super::{desktop_open, desktop_path, editor};
use rio_backend::config::hints::FileEditor;
use std::{
    io,
    path::{Path, PathBuf},
};

const MAX_POSITION: u32 = i32::MAX as u32;
const MAX_ARGUMENTS: usize = 16;
const MAX_ARGUMENT_BYTES: usize = 1024;

/// Documents that the platform handler shows without running anything. This
/// lists what is safe: a list of what is not would always miss one.
const DOCUMENTS: &[&str] = &[
    "bmp", "diff", "docx", "flac", "gif", "htm", "html", "ico", "ini", "jpeg", "jpg",
    "json", "log", "m4a", "markdown", "md", "mkv", "mov", "mp3", "mp4", "odp", "ods",
    "odt", "ogg", "patch", "pdf", "png", "pptx", "svg", "text", "tif", "tiff", "toml",
    "txt", "wav", "webm", "webp", "xlsx", "xml", "yaml", "yml",
];

/// Names that start a URI, never a file.
const SCHEMES: &[&str] = &[
    "data",
    "file",
    "ftp",
    "gemini",
    "git",
    "gopher",
    "http",
    "https",
    "ipfs",
    "ipns",
    "javascript",
    "magnet",
    "mailto",
    "news",
    "ssh",
    "tel",
];

// Shown to the user. Fixed text, so no path or output reaches a diagnostic.
pub const NOT_FOUND: &str = "Could not open that link: there is no such file from this terminal's current folder.";
pub const FOLDER_FAILED: &str =
    "Could not show the folder. Check your desktop's file manager.";
pub const INVALID_PREFERENCES: &str =
    "Could not open the file. Check amx.toml in the Automexia configuration folder.";
pub const UNSUPPORTED_NAME: &str =
    "Could not open the file: this editor cannot be given its name safely.";
pub const INVALID_COMMAND: &str = "Could not open the file. Check open-file under [hints] in config.toml: it needs a program name or full path and at most 16 short arguments.";
pub const LAUNCH_FAILED: &str = "Could not start the editor. Check that it is installed, or set open-file under [hints] in config.toml.";
pub const SCRIPT_IN_PANE: &str = "Could not open the file: on Windows a terminal editor in open-file must be a program, not a .cmd or .bat script.";
pub const REMOTE: &str =
    "This pane is in a remote shell, so no file on this computer was opened.";

/// The parts of a position link.
#[derive(Debug, PartialEq, Eq)]
pub struct Location<'a> {
    pub path: &'a str,
    pub line: u32,
    pub column: u32,
}

/// Split `path:line[:column]` or `path(line[,column])`. No I/O.
pub fn parse(text: &str) -> Option<Location<'_>> {
    if !desktop_path::valid_text(text) || text.starts_with('-') || text.contains("://") {
        return None;
    }
    if text.split_once(':').is_some_and(|(scheme, _)| {
        SCHEMES.iter().any(|name| scheme.eq_ignore_ascii_case(name))
    }) {
        return None;
    }
    let location = parenthesized(text).or_else(|| after_colon(text))?;
    // Apart from a drive letter, a colon here means a URI such as
    // `xmpp:user@host:5222`, not a file.
    let drive = if windows_drive(location.path) { 2 } else { 0 };
    (!location.path.is_empty() && !location.path[drive..].contains(':'))
        .then_some(location)
}

/// Where a position ends when a path pattern ran on into the message, as in
/// `./a.rs:3 failed` or `src/a.c:3:int`. The extension test keeps names such as
/// `Meeting 10:30 notes.txt` whole.
pub fn position_end(text: &str) -> Option<usize> {
    if text.contains("://") {
        return None;
    }
    let digits =
        |from: usize| text[from..].bytes().take_while(u8::is_ascii_digit).count();
    let boundary =
        |at: usize| at == text.len() || matches!(text.as_bytes()[at], b':' | b' ');
    let mut from = if windows_drive(text) { 2 } else { 0 };
    while let Some(found) = text[from..].find(':') {
        let colon = from + found;
        let mut end = colon + 1 + digits(colon + 1);
        let extension = text[..colon]
            .rsplit_once('.')
            .is_some_and(|(_, extension)| {
                extension.starts_with(|c: char| c.is_ascii_alphabetic())
                    && extension.chars().all(|c| c.is_ascii_alphanumeric())
            });
        if extension && end > colon + 1 && boundary(end) {
            if end < text.len() && text.as_bytes()[end] == b':' {
                let column = digits(end + 1);
                if column > 0 && boundary(end + 1 + column) {
                    end += 1 + column;
                }
            }
            return (end < text.len()).then_some(end);
        }
        from = colon + 1;
    }
    None
}

fn number(text: &str) -> Option<u32> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|value| *value <= MAX_POSITION)
}

/// The MSVC and TypeScript form.
fn parenthesized(text: &str) -> Option<Location<'_>> {
    let (path, position) = text.strip_suffix(')')?.rsplit_once('(')?;
    // `printf(3)` names a manual page, not a file.
    if !path.contains(['.', '/', '\\']) {
        return None;
    }
    let (line, column) = match position.split_once(',') {
        Some((line, column)) => (number(line)?, number(column)?),
        None => (number(position)?, 1),
    };
    (line > 0).then_some(Location {
        path,
        line,
        column: column.max(1),
    })
}

/// The first `:digits` that ends the text or is followed by `:` is the line.
/// `grep -n` output carries the matched source after it.
fn after_colon(text: &str) -> Option<Location<'_>> {
    // The colon of `C:\` is part of the path.
    let mut from = if windows_drive(text) { 2 } else { 0 };
    while let Some(found) = text[from..].find(':') {
        let colon = from + found;
        let mut parts = text[colon + 1..].split(':');
        if let Some(line) = parts.next().and_then(number).filter(|line| *line > 0) {
            let column = parts.next().and_then(number).unwrap_or(1).max(1);
            return Some(Location {
                path: &text[..colon],
                line,
                column,
            });
        }
        from = colon + 1;
    }
    None
}

fn windows_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn network(path: &str) -> bool {
    matches!(path.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..])
}

/// Reading a file on another computer can send it this user's Windows
/// credentials. The `\\wsl.localhost` share stays on this machine.
fn other_machine(path: &str) -> bool {
    // `\??\` hands the rest to the NT object manager, `UNC` included.
    if matches!(path.as_bytes(), [b'/' | b'\\', b'?', b'?', ..]) {
        return true;
    }
    network(path)
        && !path[2..].split(['/', '\\']).next().is_some_and(|server| {
            server.eq_ignore_ascii_case("wsl.localhost")
                || server.eq_ignore_ascii_case("wsl$")
        })
}

/// Whether merely looking at `path` would contact another computer and send it
/// this user's Windows credentials.
pub fn would_send_credentials(path: &str) -> bool {
    cfg!(windows) && other_machine(path)
}

/// Expand `~` and a leading `$VAR`, and join a relative path to `cwd`. No I/O.
pub fn expand_path(text: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let expanded = if text == "~" {
        dirs::home_dir()?
    } else if let Some(rest) = text.strip_prefix("~/") {
        dirs::home_dir()?.join(rest)
    } else if let Some(rest) = text.strip_prefix('$') {
        let (name, tail) = rest.split_once('/').unwrap_or((rest, ""));
        if name.is_empty() {
            return None;
        }
        let base = PathBuf::from(std::env::var(name).ok()?);
        if tail.is_empty() {
            base
        } else {
            base.join(tail)
        }
    } else {
        PathBuf::from(text)
    };
    if expanded.is_absolute() {
        Some(expanded)
    } else {
        Some(cwd?.join(expanded))
    }
}

/// A folder of this machine that a new pane may start in.
pub fn local_directory(cwd: Option<&Path>) -> Option<String> {
    let text = cwd?.to_str()?;
    if would_send_credentials(text) {
        return None;
    }
    let path = Path::new(text);
    (path.is_absolute() && path.is_dir()).then(|| text.to_owned())
}

/// A position in an existing regular file.
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// The file as this machine opens it.
    pub path: String,
    /// The same file as the pane's Linux distribution names it.
    guest: Option<Guest>,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, PartialEq, Eq)]
struct Guest {
    distribution: String,
    path: String,
    directory: Option<String>,
}

/// Find the file a link names. `cwd` and `distribution` describe the pane that
/// printed it.
pub fn resolve(
    location: &Location<'_>,
    cwd: Option<&Path>,
    distribution: Option<&str>,
) -> Option<Target> {
    let (path, guest) = on_this_computer(location.path, cwd, distribution)?;
    Path::new(&path).is_file().then_some(Target {
        path,
        guest,
        line: location.line,
        column: location.column,
    })
}

/// The absolute path that a pane means by `text`. Reads nothing.
fn on_this_computer(
    text: &str,
    cwd: Option<&Path>,
    distribution: Option<&str>,
) -> Option<(String, Option<Guest>)> {
    let windows_path = windows_drive(text) || text.starts_with('\\');
    match distribution {
        Some(distribution) if cfg!(windows) && !windows_path => {
            let directory = cwd
                .and_then(Path::to_str)
                .filter(|cwd| cwd.starts_with('/'));
            let path = guest_path(text, directory)?;
            let host = host_path(&path, distribution)?;
            let guest = Guest {
                distribution: distribution.to_owned(),
                path,
                directory: directory.map(str::to_owned),
            };
            Some((host, Some(guest)))
        }
        _ => {
            let path = expand_path(text, cwd)?;
            // Without an absolute folder it would be read from Automexia's own.
            if !path.is_absolute() {
                return None;
            }
            let path = path.to_str()?.to_owned();
            if would_send_credentials(&path) {
                return None;
            }
            Some((path, None))
        }
    }
}

/// What a link without a position opens.
#[derive(Debug, PartialEq, Eq)]
pub enum Local {
    /// A folder, shown in the file manager.
    Folder(String),
    /// A document for the platform handler.
    Document(String),
    /// Any other file, for the editor: the platform handler would run a script
    /// or a program.
    File(Target),
}

/// Whether `link` is a URL for the platform handler rather than the name of
/// something on this computer.
pub fn is_web_link(link: &str) -> bool {
    !windows_drive(link) && url::Url::parse(link).is_ok_and(|url| url.scheme() != "file")
}

/// Find what a path or `file://` link names. A name that does not exist here
/// gives nothing, so it is never passed on to be looked up on `PATH`.
pub fn locate(
    link: &str,
    cwd: Option<&Path>,
    distribution: Option<&str>,
) -> Option<Local> {
    let url = url::Url::parse(link)
        .ok()
        .filter(|url| url.scheme() == "file");
    let named = match url {
        Some(url) => url_path(&url, distribution)?,
        None => link.to_owned(),
    };
    let (path, guest) = on_this_computer(&named, cwd, distribution)?;
    let metadata = std::fs::metadata(&path).ok()?;
    if metadata.is_dir() {
        return Some(Local::Folder(path));
    }
    if !metadata.is_file() {
        return None;
    }
    // A symbolic link named like a document may lead to a program.
    let document = is_document(Path::new(&path))
        && std::fs::canonicalize(&path).is_ok_and(|real| is_document(&real));
    Some(if document {
        Local::Document(path)
    } else {
        Local::File(Target {
            path,
            guest,
            line: 1,
            column: 1,
        })
    })
}

fn is_document(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DOCUMENTS
                .iter()
                .any(|document| extension.eq_ignore_ascii_case(document))
        })
}

/// The path a `file://` URL names. In a WSL pane it is the Linux path.
fn url_path(url: &url::Url, distribution: Option<&str>) -> Option<String> {
    if url.host_str().is_some_and(|host| host != "localhost") {
        return None;
    }
    #[cfg(windows)]
    if distribution.is_some() && !windows_drive(url.path().trim_start_matches('/')) {
        // Borrow a drive letter so that the URL library decodes a Linux path.
        let rooted = url::Url::parse(&format!("file:///C:{}", url.path())).ok()?;
        let path = rooted.to_file_path().ok()?;
        return Some(path.to_str()?.get(2..)?.replace('\\', "/"));
    }
    #[cfg(not(windows))]
    let _ = distribution;
    url.to_file_path().ok()?.to_str().map(str::to_owned)
}

/// Show a folder in the file manager, without launching anything in it.
pub fn show_folder(path: &str) -> io::Result<()> {
    desktop_open::open_directory(path)
}

/// The absolute Linux path that a WSL pane means, without `.` and `..`.
fn guest_path(text: &str, cwd: Option<&str>) -> Option<String> {
    // The distribution's home and variables are not known on this side.
    if text.starts_with(['~', '$']) {
        return None;
    }
    let joined = if text.starts_with('/') {
        text.to_owned()
    } else {
        format!("{}/{text}", cwd?)
    };
    let mut parts = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// The Windows spelling of a WSL path: its drive, or the distribution's share.
fn host_path(path: &str, distribution: &str) -> Option<String> {
    let drive = path
        .strip_prefix("/mnt/")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(drive, _)| {
            drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic()
        });
    match drive {
        Some((drive, tail)) => tail
            .split('/')
            .all(desktop_path::windows_directory_component)
            .then(|| {
                format!(
                    "{}:\\{}",
                    drive.to_ascii_uppercase(),
                    tail.replace('/', "\\")
                )
            }),
        None => desktop_path::guest_destination(distribution, path).ok(),
    }
}

/// How to open a target.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// An editor URL for the platform handler.
    Url(String),
    /// The user's own editor, as an exact argument list. `split` runs it in a
    /// new pane.
    Run {
        program: String,
        args: Vec<String>,
        split: bool,
    },
}

/// Hand an editor URL to the platform. Where the desktop reports that nothing
/// could open it, `failed` runs later on a background thread.
pub fn open_url(url: &str, failed: impl FnOnce() + Send + 'static) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::{
            os::unix::process::CommandExt,
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut child = Command::new(program)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Closing or interrupting Automexia must not take the editor along.
            .process_group(0)
            .spawn()?;
        std::thread::Builder::new()
            .name("automexia-open".into())
            .spawn(move || {
                let started = Instant::now();
                // Some desktops keep this process alive as long as the editor,
                // so only an early failure means that nothing opened.
                if child.wait().is_ok_and(|status| !status.success())
                    && started.elapsed() < Duration::from_secs(10)
                {
                    failed();
                }
            })
            .map(|_| ())
    }
    #[cfg(not(unix))]
    {
        // Windows reports a missing handler itself.
        let _ = failed;
        desktop_open::open(url)
    }
}

/// Choose how to open `target`. `None` means file opening is turned off.
/// `preferences` is the folder that holds `amx.toml`.
pub fn action(
    target: &Target,
    configured: Option<&FileEditor>,
    preferences: &Path,
) -> Result<Option<Action>, &'static str> {
    let Some(configured) = configured else {
        let editor = match editor::selected_editor(preferences, None) {
            Ok(editor) => editor,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Ok(None)
            }
            Err(_) => return Err(INVALID_PREFERENCES),
        };
        return editor::destination(
            editor,
            &target.path,
            target.line,
            target.column,
            cfg!(windows),
        )
        .map(|url| Some(Action::Url(url)))
        .map_err(|_| UNSUPPORTED_NAME);
    };
    if !valid_command(configured) {
        return Err(INVALID_COMMAND);
    }
    // A terminal editor runs where the pane's files are.
    let guest = target.guest.as_ref().filter(|_| configured.terminal);
    // A pane starts its program directly, and Windows would give a script's
    // arguments to CMD, which reads `&` in a file name as a command.
    if cfg!(windows)
        && configured.terminal
        && guest.is_none()
        && batch_script(&configured.program)
    {
        return Err(SCRIPT_IN_PANE);
    }
    let file = guest.map_or(target.path.as_str(), |guest| guest.path.as_str());
    let mut args: Vec<String> = configured
        .args
        .iter()
        .map(|argument| fill(argument, file, target.line, target.column))
        .collect();
    if !configured
        .args
        .iter()
        .any(|argument| argument.contains("{file}"))
    {
        args.push(file.to_owned());
    }
    let mut program = configured.program.clone();
    if let Some(guest) = guest {
        let mut wrapped = vec!["--distribution".to_owned(), guest.distribution.clone()];
        if let Some(directory) = &guest.directory {
            wrapped.extend(["--cd".to_owned(), directory.clone()]);
        }
        wrapped.extend([
            "--exec".to_owned(),
            std::mem::replace(&mut program, "wsl.exe".to_owned()),
        ]);
        wrapped.append(&mut args);
        args = wrapped;
    }
    Ok(Some(Action::Run {
        program,
        args,
        split: configured.terminal,
    }))
}

/// A bare name is looked up on `PATH`. A relative path would be read from a
/// folder that terminal output can choose.
fn valid_command(command: &FileEditor) -> bool {
    let program = command.program.as_str();
    desktop_path::valid_text(program)
        && (!program.contains(['/', '\\']) || Path::new(program).is_absolute())
        && command.args.len() <= MAX_ARGUMENTS
        && command.args.iter().all(|argument| {
            argument.len() <= MAX_ARGUMENT_BYTES
                && !argument.chars().any(char::is_control)
        })
}

fn batch_script(program: &str) -> bool {
    Path::new(program.trim_end_matches([' ', '.']))
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        })
}

/// Replace the placeholders of one argument in a single pass, so that a file
/// name containing one is not rewritten.
fn fill(template: &str, file: &str, line: u32, column: u32) -> String {
    let mut filled = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some(tail) = rest.strip_prefix("{file}") {
            filled.push_str(file);
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("{line}") {
            filled.push_str(&line.to_string());
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("{column}") {
            filled.push_str(&column.to_string());
            rest = tail;
        } else {
            filled.push('{');
            rest = &rest[1..];
        }
    }
    filled.push_str(rest);
    filled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(path: &str, line: u32, column: u32) -> Option<Location<'_>> {
        Some(Location { path, line, column })
    }

    fn editor(program: &str, args: &[&str], terminal: bool) -> FileEditor {
        FileEditor {
            program: program.into(),
            args: args.iter().map(|&argument| argument.to_owned()).collect(),
            terminal,
        }
    }

    #[test]
    fn positions_are_read_from_common_tool_formats() {
        for (text, path, line, column) in [
            ("src/main.rs:42", "src/main.rs", 42, 1),
            ("src/main.rs:42:7", "src/main.rs", 42, 7),
            ("main.c:12:0", "main.c", 12, 1),
            ("main_test.go:12:got", "main_test.go", 12, 1),
            ("app/user.rb:8:in", "app/user.rb", 8, 1),
            ("src/app.ts(12,5)", "src/app.ts", 12, 5),
            ("Program.cs(14)", "Program.cs", 14, 1),
            (r"C:\work\main.cpp:3", r"C:\work\main.cpp", 3, 1),
            (r"C:\work\main.cpp(3,4)", r"C:\work\main.cpp", 3, 4),
            (
                "/tmp/a b/café.py:2147483647",
                "/tmp/a b/café.py",
                MAX_POSITION,
                1,
            ),
        ] {
            assert_eq!(parse(text), location(path, line, column), "{text}");
        }
    }

    #[test]
    fn text_that_is_not_a_position_is_left_alone() {
        for text in [
            "src/main.rs",
            r"C:\work\main.cpp",
            "main.rs:0",
            "main.rs:2147483648",
            "main.rs:x",
            "printf(3)",
            "a.rs(x)",
            ":12",
            "--goto:1",
            "tel:911",
            "news:1",
            "javascript:window.open(1)",
            "https://example.invalid:443",
            "file:notes.txt:3",
            "xmpp:user@example.invalid:5222",
            "a.rs:1\n",
            "a\u{202e}.rs:1",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_position_ends_where_the_message_begins() {
        for (text, position) in [
            ("./a.rs:3 failed", "./a.rs:3"),
            ("/srv/x.py:3:7 in main", "/srv/x.py:3:7"),
            ("src/a.c:3:int", "src/a.c:3"),
            (r"C:\work\a.rs:3 failed", r"C:\work\a.rs:3"),
        ] {
            assert_eq!(
                position_end(text).map(|end| &text[..end]),
                Some(position),
                "{text}"
            );
        }
        for text in [
            "src/a.rs:3",
            "src/a.rs:3:7",
            "./Meeting 10:30 notes.txt",
            "./2026.01.01 10:30 notes.txt",
            "./a.rs:3rd try",
            "https://example.invalid:8080 up",
        ] {
            assert_eq!(position_end(text), None, "{text}");
        }
    }

    #[test]
    fn only_existing_regular_files_resolve_and_relative_ones_need_a_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("src/main.rs"), "fixture").unwrap();
        let found =
            |text: &str, cwd: Option<&Path>| resolve(&parse(text).unwrap(), cwd, None);

        let target = found("src/main.rs:3:9", Some(root.path())).unwrap();
        assert_eq!((target.line, target.column), (3, 9));
        assert_eq!(Path::new(&target.path), root.path().join("src/main.rs"));
        assert!(found("src/main.rs:3", None).is_none());
        assert!(found("main.rs:3", Some(Path::new("src"))).is_none());
        assert!(found("src:3", Some(root.path())).is_none());
        assert!(found("missing.rs:3", Some(root.path())).is_none());
        assert_eq!(
            local_directory(Some(root.path())).as_deref(),
            root.path().to_str()
        );
        assert_eq!(
            local_directory(Some(&root.path().join("src/main.rs"))),
            None
        );
    }

    #[test]
    fn only_the_wsl_share_is_a_network_path_that_may_be_read() {
        for path in [
            r"\\server\share\a",
            "//server/share/a",
            r"\/server\a",
            r"\\?\C:\a",
            r"\\.\pipe\a",
            r"\??\UNC\server\share\a",
            "/??/UNC/server/share/a",
        ] {
            assert!(other_machine(path), "{path}");
        }
        for path in [
            r"\\wsl.localhost\Example\a",
            r"\\WSL$\Example\a",
            r"C:\a",
            "/home/a",
        ] {
            assert!(!other_machine(path), "{path}");
        }
    }

    #[test]
    fn wsl_paths_map_to_their_drive_or_distribution_share() {
        assert_eq!(
            guest_path("../lib/a.rs", Some("/home/user/src")).as_deref(),
            Some("/home/user/lib/a.rs")
        );
        assert_eq!(
            guest_path("./a.rs", Some("/srv")).as_deref(),
            Some("/srv/a.rs")
        );
        for (text, cwd) in [
            ("a.rs", None),
            ("~/a.rs", Some("/srv")),
            ("$HOME/a.rs", Some("/srv")),
            ("/../a.rs", None),
        ] {
            assert_eq!(guest_path(text, cwd), None, "{text}");
        }
        assert_eq!(
            host_path("/mnt/d/work/a.rs", "Example").as_deref(),
            Some(r"D:\work\a.rs")
        );
        assert_eq!(
            host_path("/home/user/a.rs", "Example").as_deref(),
            Some(r"\\wsl.localhost\Example\home\user\a.rs")
        );
        assert_eq!(host_path("/mnt/d/a:b", "Example"), None);
        assert_eq!(host_path("/home/a.rs", r"bad\name"), None);
    }

    fn target(path: &str, guest: Option<Guest>) -> Target {
        Target {
            path: path.into(),
            guest,
            line: 12,
            column: 5,
        }
    }

    #[test]
    fn the_amx_editor_preference_opens_positions_by_default() {
        let root = tempfile::tempdir().unwrap();
        let path = if cfg!(windows) {
            r"C:\fixture\a.rs"
        } else {
            "/fixture/a.rs"
        };
        let target = target(path, None);
        let Ok(Some(Action::Url(url))) = action(&target, None, root.path()) else {
            panic!("expected an editor URL")
        };
        assert!(url.starts_with("vscode://file/"), "{url}");
        assert!(url.ends_with("fixture/a.rs:12:5"), "{url}");

        let preferences = root.path().join("amx.toml");
        std::fs::write(&preferences, "version = 1\neditor = 'disabled'\n").unwrap();
        assert_eq!(action(&target, None, root.path()), Ok(None));
        std::fs::write(&preferences, "editor = 'vscode'").unwrap();
        assert_eq!(action(&target, None, root.path()), Err(INVALID_PREFERENCES));
        // The user's own command does not depend on that file.
        let custom = editor("zed", &[], false);
        assert!(action(&target, Some(&custom), root.path()).is_ok());
    }

    #[test]
    fn a_custom_editor_gets_exact_arguments_and_names_are_not_rewritten() {
        let root = tempfile::tempdir().unwrap();
        let run = |args: &[&str], terminal| {
            let custom = editor("zed", args, terminal);
            action(
                &target("/fixture/{line} & a.rs", None),
                Some(&custom),
                root.path(),
            )
        };
        let expected = |args: &[&str], split| {
            Ok(Some(Action::Run {
                program: "zed".into(),
                args: args.iter().map(|&argument| argument.to_owned()).collect(),
                split,
            }))
        };
        assert_eq!(
            run(&["{file}:{line}:{column}", "{other}"], false),
            expected(&["/fixture/{line} & a.rs:12:5", "{other}"], false)
        );
        assert_eq!(
            run(&["+{line}"], true),
            expected(&["+12", "/fixture/{line} & a.rs"], true)
        );
    }

    #[test]
    fn a_terminal_editor_for_a_wsl_pane_runs_inside_the_distribution() {
        let root = tempfile::tempdir().unwrap();
        let guest = Guest {
            distribution: "Example".into(),
            path: "/home/user/a.rs".into(),
            directory: Some("/home/user".into()),
        };
        let target = target(r"\\wsl.localhost\Example\home\user\a.rs", Some(guest));
        let custom = editor("nvim", &["+{line}", "{file}"], true);
        assert_eq!(
            action(&target, Some(&custom), root.path()),
            Ok(Some(Action::Run {
                program: "wsl.exe".into(),
                args: [
                    "--distribution",
                    "Example",
                    "--cd",
                    "/home/user",
                    "--exec",
                    "nvim",
                    "+12",
                    "/home/user/a.rs",
                ]
                .map(str::to_owned)
                .to_vec(),
                split: true,
            }))
        );
        // A desktop editor on Windows gets the Windows spelling instead.
        let custom = editor("code", &[], false);
        assert_eq!(
            action(&target, Some(&custom), root.path()),
            Ok(Some(Action::Run {
                program: "code".into(),
                args: vec![r"\\wsl.localhost\Example\home\user\a.rs".into()],
                split: false,
            }))
        );
    }

    #[test]
    fn a_custom_editor_command_is_bounded_and_never_a_relative_path() {
        let root = tempfile::tempdir().unwrap();
        let target = target("/fixture/a.rs", None);
        for custom in [
            editor("", &[], false),
            editor("./editor", &[], false),
            editor(r"tools\editor", &[], false),
            editor("vim", &["a"; MAX_ARGUMENTS + 1], false),
            editor("vim", &["bad\nargument"], false),
        ] {
            assert_eq!(
                action(&target, Some(&custom), root.path()),
                Err(INVALID_COMMAND),
                "{}",
                custom.program
            );
        }
    }

    #[test]
    fn only_folders_and_documents_go_to_the_platform_handler() {
        let root = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            std::fs::write(root.path().join(name), "fixture").unwrap();
            root.path().join(name).to_str().unwrap().to_owned()
        };
        let locate = |link: &str| locate(link, Some(root.path()), None);

        for name in ["notes.txt", "shot.PNG", "report.pdf", "index.html"] {
            let path = file(name);
            assert_eq!(locate(&path), Some(Local::Document(path.clone())), "{name}");
        }
        for name in [
            "setup.bat",
            "setup.cmd",
            "tool.exe",
            "script.ps1",
            "script.py",
            "script.js",
            "run.sh",
            "run.command",
            "app.desktop",
            "program",
            "notes.txt.exe",
            "data.csv",
        ] {
            let path = file(name);
            let expected = Target {
                path: path.clone(),
                guest: None,
                line: 1,
                column: 1,
            };
            assert_eq!(locate(&path), Some(Local::File(expected)), "{name}");
        }

        // A relative name, and a `file://` URL, follow the same rule.
        assert!(matches!(locate("setup.bat"), Some(Local::File(_))));
        let url = url::Url::from_file_path(root.path().join("setup.bat")).unwrap();
        assert!(matches!(locate(url.as_str()), Some(Local::File(_))));

        // Folders are shown, even one named like a program.
        std::fs::create_dir(root.path().join("Tool.app")).unwrap();
        assert!(matches!(locate("Tool.app"), Some(Local::Folder(_))));

        // A missing name is never handed on to be searched for on `PATH`.
        for link in ["calc.exe", "powershell", "file:///no/such/file.bat"] {
            assert_eq!(locate(link), None, "{link}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_named_like_a_document_does_not_reach_the_handler() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("run.sh"), "fixture").unwrap();
        std::os::unix::fs::symlink(
            root.path().join("run.sh"),
            root.path().join("notes.txt"),
        )
        .unwrap();
        assert!(matches!(
            locate("notes.txt", Some(root.path()), None),
            Some(Local::File(_))
        ));
    }

    #[test]
    fn web_links_are_told_apart_from_names_on_this_computer() {
        for link in [
            "https://example.invalid/a",
            "mailto:a@example.invalid",
            "magnet:?x=1",
        ] {
            assert!(is_web_link(link), "{link}");
        }
        for link in [
            "file:///tmp/a.sh",
            r"C:\work\a.bat",
            "C:/work/a.bat",
            "src/a.rs",
            "setup.bat",
        ] {
            assert!(!is_web_link(link), "{link}");
        }
    }

    #[test]
    fn batch_scripts_are_recognised_however_they_are_spelled() {
        for program in ["edit.cmd", "EDIT.BAT", "edit.cmd ", "edit.bat."] {
            assert!(batch_script(program), "{program}");
        }
        for program in ["nvim", "nvim.exe", "cmd", "a.cmd.exe"] {
            assert!(!batch_script(program), "{program}");
        }
    }

    #[test]
    #[ignore = "explicit correctness-checked position-link microbenchmark"]
    fn file_link_benchmark_checked_parsing() {
        let mut samples = Vec::with_capacity(100);
        for _ in 0..100 {
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                assert_eq!(
                    parse(std::hint::black_box("src/fixture/main.rs:42:7")),
                    location("src/fixture/main.rs", 42, 7)
                );
            }
            samples.push(start.elapsed().as_micros());
        }
        samples.sort_unstable();
        println!(
            "file-link 1000 checked parses: median={}us p95={}us; excludes filesystem and editor latency",
            samples[50], samples[95]
        );
    }
}
