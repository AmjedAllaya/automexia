//! Opening a file in the editor the person chose.
//!
//! An editor named for Git (`GIT_EDITOR`, `core.editor`, `VISUAL` or `EDITOR`)
//! runs in this terminal. Without one, or when it would need a shell to be
//! understood, the application's own editor preference opens the file.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use crate::git::{find_program, Git};

/// Split an editor setting into a program and its arguments, or `None` when it
/// relies on a shell.
pub fn split(setting: &str) -> Option<(String, Vec<String>)> {
    let setting = setting.trim();
    let (program, rest) = match setting.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => setting
            .split_once(char::is_whitespace)
            .unwrap_or((setting, "")),
    };
    let shell = |text: &str| {
        text.contains([
            '"', '\'', '$', '`', '|', '&', ';', '<', '>', '(', ')', '*', '?', '\n',
        ])
    };
    if program.is_empty() || shell(program) || shell(rest) {
        return None;
    }
    Some((
        program.to_owned(),
        rest.split_whitespace().map(str::to_owned).collect(),
    ))
}

/// The arguments that open `file` at `line` in `program`.
pub fn at_line(program: &str, file: &Path, line: u32) -> Vec<OsString> {
    let name = Path::new(program)
        .file_stem()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let with_line = || {
        let mut target = file.as_os_str().to_owned();
        target.push(format!(":{line}"));
        target
    };
    match name.as_str() {
        "vi" | "vim" | "nvim" | "nano" | "emacs" | "emacsclient" | "micro" | "kak"
        | "joe" => vec![format!("+{line}").into(), file.into()],
        "code" | "code-insiders" | "codium" | "cursor" => {
            vec!["--goto".into(), with_line()]
        }
        "hx" | "helix" | "subl" | "zed" => vec![with_line()],
        _ => vec![file.into()],
    }
}

/// The command for the editor named for Git, if one is named and found.
pub fn configured(git: &Git, file: &Path, line: u32) -> Option<Command> {
    let variable = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };
    let setting = variable("GIT_EDITOR")
        .or_else(|| {
            git.answer(["config", "--get", "core.editor"])
                .ok()
                .flatten()
        })
        .or_else(|| variable("VISUAL"))
        .or_else(|| variable("EDITOR"))?;
    let (program, arguments) = split(&setting)?;
    let found = if Path::new(&program).is_absolute() {
        Path::new(&program)
            .is_file()
            .then(|| program.clone().into())
    } else {
        std::env::var_os("PATH").and_then(|path| find_program(&program, &path))
    }?;
    let mut command = Command::new(found);
    command
        .args(arguments)
        .args(at_line(&program, file, line))
        .current_dir(git.root());
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_quoted_settings_are_split_and_shell_ones_refused() {
        assert_eq!(split("vim"), Some(("vim".to_owned(), vec![])));
        assert_eq!(
            split("code --wait"),
            Some(("code".to_owned(), vec!["--wait".to_owned()]))
        );
        assert_eq!(
            split("\"C:/Program Files/x/code.exe\" --wait"),
            Some((
                "C:/Program Files/x/code.exe".to_owned(),
                vec!["--wait".to_owned()]
            ))
        );
        for shell in ["", "vim $X", "a | b", "'my editor'", "\"unclosed", "x;y"] {
            assert_eq!(split(shell), None, "{shell:?}");
        }
    }

    #[test]
    fn the_line_is_passed_the_way_each_editor_reads_it() {
        let file = Path::new("src/a.rs");
        assert_eq!(at_line("/usr/bin/nvim", file, 7), ["+7", "src/a.rs"]);
        assert_eq!(at_line("code.exe", file, 7), ["--goto", "src/a.rs:7"]);
        assert_eq!(at_line("hx", file, 7), ["src/a.rs:7"]);
        assert_eq!(at_line("notepad", file, 7), ["src/a.rs"]);
    }
}
