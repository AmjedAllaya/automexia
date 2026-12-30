//! Which program holds a terminal, so that closing it can warn before it ends
//! one. The system is only asked when something is about to close.

/// What closing a terminal would interrupt, as far as the system can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Foreground {
    /// The shell itself holds the terminal.
    Shell,
    /// Some other program. The name is empty when the system will not give it.
    Program(String),
    /// The system cannot tell, for example across a sandbox or into WSL.
    Unknown,
}

/// Shells by executable name, without a Windows extension.
const SHELLS: &[&str] = &[
    "ash",
    "bash",
    "cmd",
    "csh",
    "dash",
    "elvish",
    "es",
    "fish",
    "ion",
    "ksh",
    "ksh93",
    "mksh",
    "murex",
    "nu",
    "oksh",
    "oil",
    "osh",
    "powershell",
    "pwsh",
    "rbash",
    "rc",
    "sh",
    "tcsh",
    "xonsh",
    "yash",
    "ysh",
    "zsh",
];

/// The name a person knows a program by: no leading dash of a login shell, no
/// Windows extension and no Nix wrapper affixes.
pub(crate) fn program_name(executable: &str) -> &str {
    let mut name = executable.trim_start_matches('-');
    if name.len() > 4
        && name.is_char_boundary(name.len() - 4)
        && name[name.len() - 4..].eq_ignore_ascii_case(".exe")
    {
        name = &name[..name.len() - 4];
    }
    if let Some(wrapped) = name
        .strip_prefix('.')
        .and_then(|name| name.strip_suffix("-wrapped"))
    {
        name = wrapped;
    }
    name
}

/// Whether this executable name is a command shell.
pub fn is_shell(executable: &str) -> bool {
    let name = program_name(executable);
    SHELLS.iter().any(|shell| name.eq_ignore_ascii_case(shell))
}

pub(crate) fn is_named(executable: &str, name: &str) -> bool {
    program_name(executable).eq_ignore_ascii_case(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_are_known_by_the_names_systems_give_them() {
        for name in [
            "zsh",
            "-zsh",
            "bash",
            "PowerShell.EXE",
            "pwsh",
            "cmd.exe",
            ".zsh-wrapped",
            "nu",
        ] {
            assert!(is_shell(name), "{name}");
        }
        for name in [
            "vim", "ssh", "tmux", "login", "", ".exe", "bashful", "é.exe",
        ] {
            assert!(!is_shell(name), "{name}");
        }
    }
}
