//! How a saved picture's path is written for the program in a pane.

/// What reads the pasted path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A shell or program on Linux, macOS or BSD.
    Posix,
    /// Git Bash, MSYS2 or Cygwin: a POSIX shell with Windows programs.
    WindowsPosix,
    PowerShell,
    /// Command Prompt, or any other Windows program.
    Windows,
    /// A shell inside a WSL distribution. `None` means the default one.
    Wsl {
        distribution: Option<String>,
    },
}

impl Destination {
    /// Classify a shell by its name or program path, such as `pwsh`,
    /// `C:\Git\usr\bin\bash.exe` or `cmd.exe`.
    pub fn from_shell(windows: bool, shell: Option<&str>) -> Self {
        if !windows {
            return Self::Posix;
        }
        let name = shell
            .and_then(|shell| shell.rsplit(['/', '\\']).next())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match name.strip_suffix(".exe").unwrap_or(&name) {
            "bash" | "zsh" | "fish" | "sh" | "git-bash" => Self::WindowsPosix,
            "pwsh" | "powershell" => Self::PowerShell,
            _ => Self::Windows,
        }
    }
}

/// Letters and digits of any language, plus the marks no shell treats specially.
fn plain(path: &str, extra: &str) -> bool {
    !path.is_empty()
        && path
            .chars()
            .all(|ch| ch.is_alphanumeric() || extra.contains(ch))
}

/// `path` as one word for `destination`. It is left bare when that is safe,
/// which is what most programs recognise best. `path` must hold no control
/// characters. For a WSL destination it is already the path inside WSL.
pub fn quoted(path: &str, destination: &Destination) -> String {
    match destination {
        Destination::Posix | Destination::Wsl { .. } => posix(path),
        Destination::WindowsPosix => posix(&path.replace('\\', "/")),
        Destination::PowerShell => {
            if plain(path, "\\/._-:") {
                return path.to_owned();
            }
            // PowerShell ends a single-quoted string at typographic quotes too.
            let mut word = String::from("'");
            for ch in path.chars() {
                if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}')
                {
                    word.push(ch);
                }
                word.push(ch);
            }
            word.push('\'');
            word
        }
        // A Windows file name cannot hold a double quote.
        Destination::Windows if plain(path, "\\/._-:") => path.to_owned(),
        Destination::Windows => format!("\"{path}\""),
    }
}

/// Single quotes keep everything literal except a quote and, in fish, a
/// backslash. Both are written outside them, so the word reads the same in sh,
/// bash, zsh and fish, and its quotes stay balanced for any other shell.
fn posix(path: &str) -> String {
    if plain(path, "/._-:+@,=") {
        return path.to_owned();
    }
    let mut word = String::from("'");
    for ch in path.chars() {
        match ch {
            '\'' => word.push_str(r#"'"'"'"#),
            '\\' => word.push_str(r"'\\'"),
            _ => word.push(ch),
        }
    }
    word.push('\'');
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_stays_bare_everywhere() {
        for destination in [Destination::Posix, Destination::Wsl { distribution: None }] {
            assert_eq!(
                quoted("/home/é-user/a/p.png", &destination),
                "/home/é-user/a/p.png"
            );
        }
        for destination in [Destination::PowerShell, Destination::Windows] {
            assert_eq!(
                quoted(r"C:\Users\Example\p.png", &destination),
                r"C:\Users\Example\p.png"
            );
        }
        assert_eq!(
            quoted(r"C:\Users\Example\p.png", &Destination::WindowsPosix),
            "C:/Users/Example/p.png"
        );
    }

    #[test]
    fn spaces_and_shell_characters_are_quoted_for_each_shell() {
        assert_eq!(
            quoted("/tmp/a b/it's $x.png", &Destination::Posix),
            r#"'/tmp/a b/it'"'"'s $x.png'"#
        );
        assert_eq!(
            quoted(r"C:\Users\Jo O'Brien\p.png", &Destination::PowerShell),
            r"'C:\Users\Jo O''Brien\p.png'"
        );
        assert_eq!(
            quoted("C:\\Users\\a\u{2019}b\\p.png", &Destination::PowerShell),
            "'C:\\Users\\a\u{2019}\u{2019}b\\p.png'"
        );
        assert_eq!(
            quoted(r"C:\Users\Jo (work) & co\p.png", &Destination::Windows),
            "\"C:\\Users\\Jo (work) & co\\p.png\""
        );
        assert_eq!(
            quoted(r"C:\Users\Jo Doe\p.png", &Destination::WindowsPosix),
            "'C:/Users/Jo Doe/p.png'"
        );
    }

    #[test]
    fn a_backslash_never_sits_inside_quotes() {
        // Fish reads `\'` inside quotes as a quote, so `'a\'` would not end.
        assert_eq!(quoted(r"/tmp/a\b", &Destination::Posix), r"'/tmp/a'\\'b'");
        assert_eq!(quoted(r"/tmp/a\", &Destination::Posix), r"'/tmp/a'\\''");
    }

    /// The shells themselves are the judge of what a word means.
    #[cfg(unix)]
    #[test]
    fn installed_shells_read_the_word_back_as_the_path() {
        let path = concat!(
            "/tmp/a b/it's; true #$(x) `y` & | < > ( ) * ? [1] {2} ! \"q\" ",
            r"x\';true;' y\\z \",
        );
        let word = quoted(path, &Destination::Posix);
        let mut asked = 0;
        for shell in ["sh", "bash", "dash", "zsh", "fish"] {
            let Ok(output) = std::process::Command::new(shell)
                .args(["-c", &format!("printf %s {word}")])
                .output()
            else {
                continue;
            };
            assert!(output.status.success(), "{shell}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), path, "{shell}");
            asked += 1;
        }
        assert!(asked > 0);
    }

    #[test]
    fn shells_are_told_apart_by_name_on_windows_only() {
        for (shell, expected) in [
            (Some("pwsh"), Destination::PowerShell),
            (
                Some(r"C:\Program Files\PowerShell\7\pwsh.exe"),
                Destination::PowerShell,
            ),
            (Some("PowerShell.EXE"), Destination::PowerShell),
            (Some(r"C:\Git\bin\bash.exe"), Destination::WindowsPosix),
            (Some("zsh"), Destination::WindowsPosix),
            (Some("cmd.exe"), Destination::Windows),
            (Some("nu.exe"), Destination::Windows),
            (None, Destination::Windows),
        ] {
            assert_eq!(Destination::from_shell(true, shell), expected, "{shell:?}");
        }
        assert_eq!(
            Destination::from_shell(false, Some("pwsh")),
            Destination::Posix
        );
    }
}
