//! Automexia as the default terminal.
//!
//! Each system keeps this choice its own way. Windows can pass each new console
//! program to a chosen terminal (ADR 0133); Linux and BSD desktops and macOS
//! each have their own settings (ADR 0134). Automexia writes only the person's
//! own settings, keeps what was chosen before so that it can be put back, and
//! changes nothing until the person says so.

use std::ffi::OsString;
use std::io;

#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(any(target_os = "macos", all(test, unix)))]
mod macos;
mod offer;
#[cfg(any(windows, test))]
mod registry;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as platform;

pub use offer::{claim as claim_question, later as ask_later, never as stop_asking};
pub use platform::{take_session, Session};

#[cfg(unix)]
mod platform {
    use std::io;

    #[cfg(not(target_os = "macos"))]
    use super::linux as system;
    #[cfg(target_os = "macos")]
    use super::macos as system;
    use super::{Action, Standing};

    /// Only Windows hands a running program over, so there is no such value.
    pub enum Session {}

    impl Session {
        pub fn title(&self) -> Option<&str> {
            match *self {}
        }
    }

    pub fn take_session() -> Option<Session> {
        None
    }

    pub(super) fn standing() -> io::Result<Standing> {
        system::standing()
    }

    pub(super) fn perform(action: Action) -> io::Result<String> {
        super::report(action, system::standing, system::enable, system::disable)
    }

    pub(super) fn hosts_handoff() -> bool {
        false
    }

    pub(super) fn receive_session() -> bool {
        false
    }
}

/// Whether this system has a default terminal setting that Automexia can change.
pub const SUPPORTED: bool = cfg!(any(windows, unix));

/// What to do with the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Enable,
    Disable,
    Status,
}

/// Where this computer stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Automexia is the default terminal.
    Chosen,
    /// Something else is, and Automexia can change that.
    Other,
    /// Automexia cannot change it here; why, in words for the person.
    Unavailable(&'static str),
}

/// Read where this computer stands. This reads settings and may run the
/// desktop's tools, so it belongs on a worker thread, as does [`perform`].
pub fn standing() -> io::Result<Standing> {
    platform::standing()
}

/// Keep a choice of Automexia working after its folder moved. This writes
/// settings, so it belongs on a worker thread.
#[cfg(windows)]
pub fn repair() {
    if let Err(error) = platform::repair() {
        tracing::warn!("could not repair the default terminal: {error}");
    }
}

/// Carry out one action and say what happened, in words for the person. A
/// person who made Automexia the default is not asked about it again.
pub fn perform(action: Action) -> io::Result<String> {
    let message = platform::perform(action)?;
    if action == Action::Enable {
        stop_asking();
    }
    Ok(message)
}

/// [`perform`] on a system whose choice is a plain setting.
///
/// `enable` and `disable` answer with what the person still has to do, if the
/// system waits for them. `disable` answers `None` when nothing was Automexia's.
#[cfg(any(unix, test))]
fn report(
    action: Action,
    standing: impl FnOnce() -> io::Result<Standing>,
    enable: impl FnOnce() -> io::Result<Option<&'static str>>,
    disable: impl FnOnce() -> io::Result<Option<Option<&'static str>>>,
) -> io::Result<String> {
    let message = match action {
        Action::Enable => match standing()? {
            Standing::Chosen => "Automexia is already your default terminal.",
            Standing::Other => {
                enable()?.unwrap_or("Automexia is now your default terminal.")
            }
            Standing::Unavailable(reason) => {
                return Err(io::Error::new(io::ErrorKind::Unsupported, reason))
            }
        },
        Action::Disable => match disable()? {
            Some(waiting) => waiting.unwrap_or("Your earlier default terminal is back."),
            None => "Automexia was not your default terminal, so nothing changed.",
        },
        Action::Status => match standing()? {
            Standing::Chosen => "Automexia is your default terminal.",
            Standing::Other => "Automexia is not your default terminal.",
            Standing::Unavailable(reason) => reason,
        },
    };
    Ok(message.into())
}

/// The configuration error that a start should still report. A missing file
/// opens the welcome screen, which would cover a program that Windows handed
/// over, so that waits for the next ordinary start.
pub fn startup_error(
    handed_over: bool,
    error: Option<rio_backend::config::ConfigError>,
) -> Option<rio_backend::config::ConfigError> {
    error.filter(|error| {
        !(handed_over && matches!(error, rio_backend::config::ConfigError::PathNotFound))
    })
}

fn is_handoff_launch(arguments: impl IntoIterator<Item = OsString>) -> bool {
    let mut arguments = arguments.into_iter().skip(1);
    let first = arguments.next();
    arguments.next().is_none()
        && first.is_some_and(|argument| {
            argument.eq_ignore_ascii_case("-Embedding")
                || argument.eq_ignore_ascii_case("/Embedding")
        })
}

/// How this process was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    Ordinary,
    /// Windows handed over a session, which the first tab will show.
    Handoff,
    /// Windows asked for a terminal but no session came, so there is nothing
    /// to show and the process should end.
    Abandoned,
}

/// Take the session if Windows started this process to show one. Call this
/// once, before any window is created.
pub fn receive_launch(arguments: impl IntoIterator<Item = OsString>) -> Launch {
    if !cfg!(windows) || !is_handoff_launch(arguments) {
        Launch::Ordinary
    } else if platform::receive_session() {
        Launch::Handoff
    } else {
        Launch::Abandoned
    }
}

/// Whether this process exists to show a session that Windows handed over.
pub fn hosts_handoff() -> bool {
    platform::hosts_handoff()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn only_the_launch_that_windows_makes_is_a_handoff() {
        let launch =
            |arguments: &[&str]| is_handoff_launch(arguments.iter().map(OsString::from));
        assert!(launch(&["automexia.exe", "-Embedding"]));
        assert!(launch(&["automexia.exe", "/embedding"]));
        assert!(!launch(&["automexia.exe"]));
        assert!(!launch(&["automexia.exe", "-e", "-Embedding"]));
        assert!(!launch(&["automexia.exe", "-Embedding", "more"]));
        assert!(!launch(&["-Embedding"]));
    }

    #[test]
    fn an_ordinary_launch_waits_for_nothing() {
        let arguments = [OsString::from("automexia"), OsString::from("--help")];
        assert_eq!(receive_launch(arguments), Launch::Ordinary);
    }

    #[test]
    fn an_ordinary_process_hosts_no_handoff() {
        assert!(!hosts_handoff());
    }

    #[test]
    fn a_handed_over_program_is_not_covered_by_the_welcome_screen() {
        use rio_backend::config::ConfigError;

        assert!(startup_error(true, Some(ConfigError::PathNotFound)).is_none());
        assert!(matches!(
            startup_error(false, Some(ConfigError::PathNotFound)),
            Some(ConfigError::PathNotFound)
        ));
        // A configuration that cannot be read is still reported.
        let invalid = ConfigError::ErrLoadingConfig(String::from("line 1"));
        assert!(matches!(
            startup_error(true, Some(invalid)),
            Some(ConfigError::ErrLoadingConfig(_))
        ));
    }

    #[test]
    fn says_what_happened_and_changes_only_when_there_is_something_to_change() {
        let enabled = Cell::new(0);
        let say = |action, standing| {
            report(
                action,
                || Ok(standing),
                || {
                    enabled.set(enabled.get() + 1);
                    Ok(None)
                },
                || Ok((standing == Standing::Chosen).then_some(None)),
            )
            .map_err(|error| (error.kind(), error.to_string()))
        };
        assert_eq!(
            say(Action::Enable, Standing::Other).unwrap(),
            "Automexia is now your default terminal."
        );
        assert_eq!(
            say(Action::Enable, Standing::Chosen).unwrap(),
            "Automexia is already your default terminal."
        );
        assert_eq!(
            say(Action::Enable, Standing::Unavailable("No.")).unwrap_err(),
            (io::ErrorKind::Unsupported, "No.".into())
        );
        assert_eq!(enabled.get(), 1);
        assert_eq!(
            say(Action::Disable, Standing::Chosen).unwrap(),
            "Your earlier default terminal is back."
        );
        assert_eq!(
            say(Action::Disable, Standing::Other).unwrap(),
            "Automexia was not your default terminal, so nothing changed."
        );
        assert_eq!(
            say(Action::Status, Standing::Unavailable("No.")).unwrap(),
            "No."
        );
    }

    #[test]
    fn a_change_that_the_system_asks_about_is_not_called_done() {
        let say = |action| {
            report(
                action,
                || Ok(Standing::Other),
                || Ok(Some("Answer the system.")),
                || Ok(Some(Some("Confirm it."))),
            )
            .unwrap()
        };
        assert_eq!(say(Action::Enable), "Answer the system.");
        assert_eq!(say(Action::Disable), "Confirm it.");
    }
}
