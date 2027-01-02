//! The Windows default terminal choice in the current user's registry
//! (ADR 0133). The rules are kept apart from the registry itself, so that they
//! are tested on every system.

use std::io;

use super::Action;

/// Where the choice lives, below the current user's registry.
const CHOICE_KEY: &str = r"Console\%%Startup";
const CONSOLE_VALUE: &str = "DelegationConsole";
const TERMINAL_VALUE: &str = "DelegationTerminal";
/// What the choice was before Automexia took it.
const SAVED_KEY: &str = r"Software\Automexia\Terminal\DefaultTerminal";
/// The class Windows starts to hand a session to Automexia.
const TERMINAL_CLASS: &str = "{5B4EB763-E18D-4EAC-A009-54EB2F24AC02}";
const CLASS_KEY: &str = r"Software\Classes\CLSID\{5B4EB763-E18D-4EAC-A009-54EB2F24AC02}";
const SERVER_KEY: &str =
    r"Software\Classes\CLSID\{5B4EB763-E18D-4EAC-A009-54EB2F24AC02}\LocalServer32";

/// A Windows Terminal edition whose console host can pass a session on. The
/// earlier one is preferred.
pub(super) struct Edition {
    pub(super) family: &'static str,
    pub(super) console_class: &'static str,
}

pub(super) const EDITIONS: [Edition; 2] = [
    Edition {
        family: "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
        console_class: "{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}",
    },
    Edition {
        family: "Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe",
        console_class: "{06EC847C-C0A5-46B8-92CB-7C92F6E35CD5}",
    },
];

/// The first Windows Terminal whose console host uses the interface that
/// Automexia implements.
const OLDEST_TERMINAL: (u32, u32) = (1, 22);

/// Why Automexia cannot be made the default terminal on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    Windows,
    NoTerminal,
    OldTerminal,
    ConsoleFiles,
}

impl Blocker {
    pub fn message(self) -> &'static str {
        match self {
            Self::Windows => {
                "This needs Windows 11, or Windows 10 22H2 with its May 2023 \
                 update or later."
            }
            Self::NoTerminal => {
                "This needs Windows Terminal installed, because Windows passes \
                 programs on through its console host. Install it from the \
                 Microsoft Store and try again."
            }
            Self::OldTerminal => {
                "This needs Windows Terminal 1.22 or later. Update it and try again."
            }
            Self::ConsoleFiles => {
                "The console files next to Automexia are missing. Install \
                 Automexia again and try again."
            }
        }
    }
}

/// The current user's registry, as far as this feature needs it. A value named
/// `""` is a key's default value.
pub(super) trait Registry {
    fn read(&self, key: &str, value: &str) -> io::Result<Option<String>>;
    fn write(&mut self, key: &str, value: &str, data: &str) -> io::Result<()>;
    /// Removing what is not there is not an error.
    fn remove_value(&mut self, key: &str, value: &str) -> io::Result<()>;
    /// Removes the key with everything below it.
    fn remove_key(&mut self, key: &str) -> io::Result<()>;
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
    Inactive,
    Active,
    /// Automexia is chosen, but a copy in another place answers.
    OtherCopy(String),
}

fn server_command(program: &str) -> String {
    format!("\"{program}\"")
}

fn chosen(registry: &impl Registry) -> io::Result<bool> {
    Ok(registry
        .read(CHOICE_KEY, TERMINAL_VALUE)?
        .is_some_and(|class| class.eq_ignore_ascii_case(TERMINAL_CLASS)))
}

pub(super) fn state(registry: &impl Registry, program: &str) -> io::Result<State> {
    if !chosen(registry)? {
        return Ok(State::Inactive);
    }
    let command = registry.read(SERVER_KEY, "")?.unwrap_or_default();
    Ok(if command.eq_ignore_ascii_case(&server_command(program)) {
        State::Active
    } else {
        State::OtherCopy(command)
    })
}

/// Point Automexia's registration at this program when the one it names is gone,
/// such as a portable or updated copy in another folder. Windows would otherwise
/// fall back to its own console without a word.
pub(super) fn repair(
    registry: &mut impl Registry,
    program: &str,
    missing: impl Fn(&str) -> bool,
) -> io::Result<()> {
    if let State::OtherCopy(command) = state(registry, program)? {
        if missing(command.trim_matches('"')) {
            registry.write(SERVER_KEY, "", &server_command(program))?;
        }
    }
    Ok(())
}

fn copy_value(
    registry: &mut impl Registry,
    from: &str,
    to: &str,
    value: &str,
) -> io::Result<()> {
    match registry.read(from, value)? {
        Some(data) => registry.write(to, value, &data),
        None => registry.remove_value(to, value),
    }
}

fn enable(
    registry: &mut impl Registry,
    program: &str,
    console_class: &str,
) -> io::Result<()> {
    // Only a choice that is not ours is worth putting back later.
    if !chosen(registry)? {
        for value in [CONSOLE_VALUE, TERMINAL_VALUE] {
            copy_value(registry, CHOICE_KEY, SAVED_KEY, value)?;
        }
    }
    // The class comes first, so that the choice never names a missing one.
    registry.write(CLASS_KEY, "", "Automexia Terminal")?;
    registry.write(SERVER_KEY, "", &server_command(program))?;
    registry.write(CHOICE_KEY, CONSOLE_VALUE, console_class)?;
    registry.write(CHOICE_KEY, TERMINAL_VALUE, TERMINAL_CLASS)
}

/// Returns whether the choice was Automexia's and has been put back.
fn disable(registry: &mut impl Registry) -> io::Result<bool> {
    let ours = chosen(registry)?;
    // A terminal chosen since in Windows Settings stays chosen.
    if ours {
        for value in [CONSOLE_VALUE, TERMINAL_VALUE] {
            copy_value(registry, SAVED_KEY, CHOICE_KEY, value)?;
        }
    }
    registry.remove_key(CLASS_KEY)?;
    registry.remove_key(SAVED_KEY)?;
    Ok(ours)
}

pub(super) fn apply(
    registry: &mut impl Registry,
    action: Action,
    program: &str,
    console_class: impl FnOnce() -> Result<&'static str, Blocker>,
) -> io::Result<String> {
    Ok(match action {
        Action::Enable => {
            let console = console_class().map_err(|blocker| {
                io::Error::new(io::ErrorKind::Unsupported, blocker.message())
            })?;
            enable(registry, program, console)?;
            "Automexia is now your default terminal. Programs run as administrator \
             still open in the Windows console."
                .into()
        }
        Action::Disable => {
            if disable(registry)? {
                "Your earlier default terminal is back.".into()
            } else {
                "Automexia was not your default terminal, so nothing changed.".into()
            }
        }
        Action::Status => match state(registry, program)? {
            State::Active => "Automexia is your default terminal.".into(),
            State::OtherCopy(command) => format!(
                "Another copy of Automexia is your default terminal: {command}. Set \
                 this one as the default terminal to replace it."
            ),
            State::Inactive => "Automexia is not your default terminal.".into(),
        },
    })
}

/// What this computer offers, as far as the choice needs to know.
#[derive(Default)]
pub(super) struct Computer {
    /// Build and revision of Windows.
    pub(super) windows: Option<(u32, u32)>,
    /// Whether the console files beside Automexia can take over a session.
    pub(super) console_files: bool,
    /// Full names of the installed Windows Terminal packages.
    pub(super) packages: Vec<String>,
}

/// The edition whose console host will pass sessions on.
pub(super) fn edition_for(computer: &Computer) -> Result<&'static Edition, Blocker> {
    match computer.windows {
        Some((build, revision)) if windows_can_hand_over(build, revision) => {}
        _ => return Err(Blocker::Windows),
    }
    if !computer.console_files {
        return Err(Blocker::ConsoleFiles);
    }
    let usable = |edition: &&Edition| {
        computer.packages.iter().any(|name| {
            name.split('_').next() == edition.family.split('_').next()
                && package_version(name) >= Some(OLDEST_TERMINAL)
        })
    };
    EDITIONS
        .iter()
        .find(usable)
        .ok_or(if computer.packages.is_empty() {
            Blocker::NoTerminal
        } else {
            Blocker::OldTerminal
        })
}

/// The version in a package's full name, such as `Name_1.22.1.0_x64__hash`.
pub(super) fn package_version(full_name: &str) -> Option<(u32, u32)> {
    let mut version = full_name.split('_').nth(1)?.split('.');
    Some((version.next()?.parse().ok()?, version.next()?.parse().ok()?))
}

/// Whether this build of Windows can pass sessions to another terminal.
pub(super) fn windows_can_hand_over(build: u32, revision: u32) -> bool {
    build >= 22_000 || (build == 19_045 && revision >= 3_031)
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
