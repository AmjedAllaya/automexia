//! "Report a Problem": what the project's bug form is opened with.
//!
//! Only the Automexia version, the kind of system and the processor type are
//! filled in. Nothing here reads a file, an environment variable, a host name,
//! a path or the screen. Automexia sends nothing: the browser opens the form
//! once the person agrees, and they choose whether to submit it.

use raw_window_handle::RawDisplayHandle;

/// The bug form in `.github/ISSUE_TEMPLATE`.
const FORM: &str = "https://github.com/AmjedAllaya/automexia/issues/new";
const TEMPLATE: &str = "bug.yml";
/// The field of that form that takes the details.
const DETAILS_FIELD: &str = "version";
/// Said once the person agrees, so that a machine without a browser still
/// has somewhere to go.
pub const OPENING: &str =
    "Opening the report form. No browser? Go to github.com/AmjedAllaya/automexia/issues";

/// The kind of system, named as the bug form's choices name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Windows,
    WindowsWsl,
    LinuxX11,
    LinuxWayland,
    Linux,
    MacOs,
    Other,
}

impl System {
    /// `os` is [`std::env::consts::OS`]. `wsl` says that the focused pane runs
    /// in WSL.
    pub fn of(os: &str, display: &RawDisplayHandle, wsl: bool) -> Self {
        match os {
            "windows" if wsl => Self::WindowsWsl,
            "windows" => Self::Windows,
            "macos" => Self::MacOs,
            "linux" => match display {
                RawDisplayHandle::Wayland(_) => Self::LinuxWayland,
                RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_) => Self::LinuxX11,
                _ => Self::Linux,
            },
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::WindowsWsl => "Windows with WSL",
            Self::LinuxX11 => "Linux (X11)",
            Self::LinuxWayland => "Linux (Wayland)",
            Self::Linux => "Linux (not sure which)",
            Self::MacOs => "macOS",
            Self::Other => "BSD or other",
        }
    }
}

/// Everything that is filled in, as the person sees it before agreeing.
pub fn details(system: System) -> String {
    format!(
        "{}, {}, {}",
        env!("CARGO_PKG_VERSION"),
        system.label(),
        std::env::consts::ARCH
    )
}

/// The address of the bug form with `details` filled in.
fn form_address(details: &str) -> String {
    let filled = [("template", TEMPLATE), (DETAILS_FIELD, details)];
    // Without the details the form still opens, if this could ever fail.
    url::Url::parse_with_params(FORM, filled)
        .map_or_else(|_| FORM.to_owned(), String::from)
}

/// Open the form away from the window thread, which a slow browser must not
/// hold up.
pub fn open(details: &str) {
    let address = form_address(details);
    let started = std::thread::Builder::new()
        .name("problem-report".into())
        .spawn(move || {
            if let Err(error) = super::desktop_open::open(&address) {
                tracing::warn!("could not open the problem report form: {error}");
            }
        });
    if let Err(error) = started {
        tracing::warn!("could not open the problem report form: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raw_window_handle::{
        AppKitDisplayHandle, WaylandDisplayHandle, XlibDisplayHandle,
    };

    const EVERY_SYSTEM: [System; 7] = [
        System::Windows,
        System::WindowsWsl,
        System::LinuxX11,
        System::LinuxWayland,
        System::Linux,
        System::MacOs,
        System::Other,
    ];
    const BUG_FORM: &str = include_str!("../../../../.github/ISSUE_TEMPLATE/bug.yml");

    #[test]
    fn the_system_follows_the_platform_the_window_system_and_the_pane() {
        let x11 = RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0));
        let wayland = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
            std::ptr::NonNull::dangling(),
        ));
        let other = RawDisplayHandle::AppKit(AppKitDisplayHandle::new());
        for (os, display, wsl, expected) in [
            ("windows", &other, false, System::Windows),
            ("windows", &other, true, System::WindowsWsl),
            ("macos", &other, false, System::MacOs),
            ("linux", &x11, false, System::LinuxX11),
            ("linux", &wayland, false, System::LinuxWayland),
            ("linux", &other, false, System::Linux),
            ("freebsd", &x11, false, System::Other),
        ] {
            assert_eq!(System::of(os, display, wsl), expected, "{os}");
        }
    }

    #[test]
    fn every_system_is_a_choice_of_the_bug_form() {
        for system in EVERY_SYSTEM {
            let choice = format!("- {}", system.label());
            assert!(
                BUG_FORM.lines().any(|line| line.trim() == choice),
                "{choice} is not in bug.yml"
            );
        }
        let field = format!("id: {DETAILS_FIELD}");
        assert!(BUG_FORM.lines().any(|line| line.trim() == field));
    }

    #[test]
    fn only_the_version_system_and_processor_are_filled_in() {
        let details = details(System::LinuxWayland);
        assert_eq!(
            details,
            format!(
                "{}, Linux (Wayland), {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::ARCH
            )
        );
        let address = url::Url::parse(&form_address(&details)).unwrap();
        assert_eq!(
            &address[..url::Position::AfterPath],
            "https://github.com/AmjedAllaya/automexia/issues/new"
        );
        let filled: Vec<(String, String)> = address
            .query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(
            filled,
            [
                ("template".to_owned(), "bug.yml".to_owned()),
                ("version".to_owned(), details),
            ]
        );
    }
}
