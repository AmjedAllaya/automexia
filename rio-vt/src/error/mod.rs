use crate::config::ConfigError;
#[cfg(feature = "renderer")]
use crate::sugarloaf::font::SugarloafFont;

#[derive(Clone, Copy, PartialEq)]
pub enum RioErrorLevel {
    Warning,
    Error,
}

#[derive(Clone)]
pub struct RioError {
    pub report: RioErrorType,
    pub level: RioErrorLevel,
}

impl RioError {
    pub fn configuration_not_found() -> Self {
        RioError {
            level: RioErrorLevel::Warning,
            report: RioErrorType::ConfigurationNotFound,
        }
    }
}

impl From<ConfigError> for RioError {
    fn from(error: ConfigError) -> Self {
        match error {
            ConfigError::ErrLoadingConfig(message) => RioError {
                report: RioErrorType::InvalidConfigurationFormat(message),
                level: RioErrorLevel::Warning,
            },
            ConfigError::ErrLoadingTheme(message) => RioError {
                report: RioErrorType::InvalidConfigurationTheme(message),
                level: RioErrorLevel::Warning,
            },
            ConfigError::PathNotFound => RioError {
                report: RioErrorType::ConfigurationNotFound,
                level: RioErrorLevel::Warning,
            },
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum RioErrorType {
    // font was not found
    #[cfg(feature = "renderer")]
    FontsNotFound(Vec<SugarloafFont>),

    // navigation configuration has changed
    // NavigationHasChanged,
    InitializationError(String),

    // configurlation file was not found
    ConfigurationNotFound,
    // configuration file have an invalid format
    InvalidConfigurationFormat(String),
    // configuration invalid theme
    InvalidConfigurationTheme(String),

    // background image referenced in config could not be loaded
    BackgroundImageLoadFailure(String),

    /// A session was asked to start in this folder and could not.
    WorkingDirectoryUnavailable(String),

    /// Fixed public text: clipboard content and provider diagnostics are never included.
    PasteRejected,
    /// A clipboard picture was not pasted. Fixed public text: no path,
    /// provider detail or clipboard content is included.
    PicturePasteFailed(&'static str),
    PasteDestinationChanged,

    /// A clicked file position did not open. Fixed public text: the link and
    /// its path come from terminal output and are never included.
    FileLinkNotOpened(&'static str),

    /// The Git screen or Reviews did not open. Fixed public text: no folder,
    /// shell report or program path is included.
    GitScreenNotOpened(&'static str),

    // reports that are ignored by RioErrorType
    IgnoredReport,
}

/// A folder name split into at most three short lines, keeping its end.
fn folder_lines(directory: &str) -> Vec<String> {
    const WIDTH: usize = 52;
    const LINES: usize = 3;
    let mut characters: Vec<char> = directory
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect();
    if characters.len() > WIDTH * LINES {
        characters.drain(..characters.len() - (WIDTH * LINES - 1));
        characters.insert(0, '…');
    }
    characters
        .chunks(WIDTH)
        .map(|line| line.iter().collect())
        .collect()
}

impl std::fmt::Display for RioErrorType {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            #[cfg(feature = "renderer")]
            RioErrorType::FontsNotFound(fonts) => {
                let mut font_str = String::from("");
                for font in fonts.iter() {
                    font_str += format!("\n• \"{}\"", font.family).as_str();
                }

                write!(f, "Font(s) not found:\n{font_str}")
            }
            RioErrorType::ConfigurationNotFound => {
                write!(f, "Configuration file was not found")
            }
            RioErrorType::InitializationError(message) => {
                write!(f, "Error initializing Automexia Terminal:\n{message}")
            }
            RioErrorType::IgnoredReport => write!(f, ""),
            // The dialog shows one line per line and cuts long ones short.
            RioErrorType::WorkingDirectoryUnavailable(directory) => {
                write!(f, "Could not open this folder:\n\n")?;
                for line in folder_lines(directory) {
                    writeln!(f, "{line}")?;
                }
                write!(f, "\nThe session started in the default folder.\nCreate the folder, or change working-dir.")
            }
            RioErrorType::PasteRejected => write!(f, "Paste cancelled. Check the destination pane and keep clipboard text at or below 1 MiB."),
            RioErrorType::PicturePasteFailed(reason) => write!(f, "{reason}"),
            RioErrorType::PasteDestinationChanged => write!(f, "Paste cancelled. The terminal input could not be verified. Check the active shell and paste again."),
            RioErrorType::FileLinkNotOpened(reason) => write!(f, "{reason}"),
            RioErrorType::GitScreenNotOpened(reason) => write!(f, "{reason}"),
            RioErrorType::InvalidConfigurationFormat(message) => {
                write!(f, "Found an issue loading the configuration file:\n\n{message}\n\nAutomexia kept the last known-good configuration; safe defaults are used only when no prior configuration exists")
            }
            RioErrorType::InvalidConfigurationTheme(message) => {
                write!(f, "Found an issue in the configured theme:\n\n{message}")
            }
            RioErrorType::BackgroundImageLoadFailure(message) => {
                write!(
                    f,
                    "Could not load the configured background image:\n\n{message}\n\nCheck `window.background-image.path` in your config."
                )
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_errors_use_automexia_identity_and_reload_semantics() {
        let initialization =
            RioErrorType::InitializationError("test".to_string()).to_string();
        let invalid =
            RioErrorType::InvalidConfigurationFormat("invalid".to_string()).to_string();

        assert!(initialization.contains("Automexia Terminal"));
        let inherited_product_name = ["Rio", " terminal"].concat();
        assert!(!initialization.contains(&inherited_product_name));
        assert!(invalid.contains("last known-good configuration"));
        let inherited_fallback_copy = ["Rio", " will proceed"].concat();
        assert!(!invalid.contains(&inherited_fallback_copy));
    }

    #[test]
    fn folder_warning_keeps_a_long_name_readable_and_within_the_dialog() {
        let show = |folder: &str| {
            RioErrorType::WorkingDirectoryUnavailable(folder.to_owned()).to_string()
        };
        let short = show("/home/fixture/missing");
        assert!(short.contains("\n/home/fixture/missing\n"));
        assert!(short.contains("working-dir"));

        let long = show(&format!("/start{}/end", "a".repeat(400)));
        assert!(long.lines().count() <= 8, "{long}");
        assert!(
            long.lines().all(|line| line.chars().count() <= 52),
            "{long}"
        );
        assert!(long.contains("/end") && long.contains('…'), "{long}");

        assert!(!show("a\u{1b}b").contains('\u{1b}'));
    }

    #[test]
    fn folder_warning_opens_with_the_problem_like_the_other_load_warnings() {
        let warning = RioErrorType::WorkingDirectoryUnavailable("/fixture".to_owned());
        assert!(warning
            .to_string()
            .starts_with("Could not open this folder:\n\n/fixture\n"));
    }

    #[test]
    fn paste_warning_is_fixed_actionable_text_without_payload_or_provider_error() {
        assert_eq!(RioErrorType::PasteRejected.to_string(), "Paste cancelled. Check the destination pane and keep clipboard text at or below 1 MiB.");
        assert_eq!(RioErrorType::PasteDestinationChanged.to_string(), "Paste cancelled. The terminal input could not be verified. Check the active shell and paste again.");
    }

    #[test]
    fn file_link_warning_shows_only_the_fixed_reason() {
        let warning = RioErrorType::FileLinkNotOpened("No such file.");
        assert_eq!(warning.to_string(), "No such file.");
        let warning = RioErrorType::GitScreenNotOpened("No folder.");
        assert_eq!(warning.to_string(), "No folder.");
    }
}
