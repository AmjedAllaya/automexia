//! `automexia config check`: say whether a configuration file loads and which of
//! its settings nothing reads. It reads and reports, and never writes, migrates
//! or opens a window.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rio_backend::config::{check, product};

use crate::automexia::builtins::agent_workspace;
use crate::cli::{ConfigAction, ConfigCommand};

/// Longest message printed. A parser error quotes the offending line.
const MAX_MESSAGE_CHARS: usize = 4096;

/// Run the command and return its exit code: 0 when the file loads, and 1 when
/// it does not or, with `--strict`, when something in it is not read.
pub fn execute(command: &ConfigCommand) -> io::Result<u8> {
    let ConfigAction::Check { file, strict } = &command.action;
    let mut output = io::stdout().lock();
    let code = report(
        file.as_deref(),
        *strict,
        product::try_config_dir_path(),
        &mut output,
    )?;
    output.flush()?;
    Ok(code)
}

fn report(
    file: Option<&Path>,
    strict: bool,
    config_dir: Option<PathBuf>,
    output: &mut impl Write,
) -> io::Result<u8> {
    let path = match (file, &config_dir) {
        (Some(file), _) => file.to_path_buf(),
        (None, Some(directory)) => directory.join("config.toml"),
        (None, None) => {
            writeln!(
                output,
                "error: there is no configuration directory; name the file to check"
            )?;
            return Ok(1);
        }
    };
    writeln!(
        output,
        "Checking {}",
        printable(&path.display().to_string())
    )?;
    if file.is_none() && !path.exists() {
        writeln!(
            output,
            "There is no configuration file, so Automexia starts with its defaults."
        )?;
        return Ok(0);
    }
    // Named themes come from the configuration directory, as when Automexia
    // loads the file. Without one, look beside the file.
    let theme_root = match &config_dir {
        Some(directory) => directory.join("themes"),
        None => path.parent().unwrap_or(Path::new(".")).join("themes"),
    };
    let found = check::check(&path, &theme_root, &[agent_workspace::TABLE]);

    let mut warnings = found.unread.len();
    for name in &found.unread {
        writeln!(
            output,
            "warning: `{}` is not a setting this version reads",
            printable(name)
        )?;
    }
    if found.unread.len() == check::MAX_UNREAD {
        writeln!(output, "warning: only the first of these are listed")?;
    }
    let agents = found
        .extensions
        .get(agent_workspace::TABLE)
        .and_then(toml::Value::as_table)
        .and_then(agent_workspace::table_problem);
    if let Some(problem) = agents {
        warnings += 1;
        writeln!(
            output,
            "warning: the agent workspace ignores its table: {}",
            printable(&problem)
        )?;
    }
    if let Some(error) = &found.error {
        writeln!(output, "error: {}", printable(error))?;
        writeln!(output, "Result: Automexia would not load this file.")?;
        return Ok(1);
    }
    match warnings {
        0 => writeln!(output, "Result: Automexia loads this file.")?,
        1 => writeln!(output, "Result: Automexia loads this file, with 1 warning.")?,
        count => writeln!(
            output,
            "Result: Automexia loads this file, with {count} warnings."
        )?,
    }
    Ok(u8::from(strict && warnings > 0))
}

/// `text` bounded, and without the control characters that could drive a
/// terminal. It comes from a file that may have been copied from anywhere.
fn printable(text: &str) -> String {
    text.trim_end()
        .chars()
        .take(MAX_MESSAGE_CHARS)
        .map(|character| match character {
            '\n' | '\t' => character,
            character if character.is_control() => '\u{fffd}',
            character => character,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn checked(content: Option<&str>, strict: bool) -> (u8, String) {
        let directory = tempfile::tempdir().unwrap();
        if let Some(content) = content {
            fs::write(directory.path().join("config.toml"), content).unwrap();
        }
        let mut output = Vec::new();
        let code = report(
            None,
            strict,
            Some(directory.path().to_path_buf()),
            &mut output,
        )
        .unwrap();
        (code, String::from_utf8(output).unwrap())
    }

    #[test]
    fn a_file_that_loads_is_reported_as_loading() {
        let (code, text) = checked(Some("confirm-before-quit = false\n"), true);
        assert_eq!(code, 0, "{text}");
        assert!(
            text.contains("Result: Automexia loads this file.\n"),
            "{text}"
        );
        assert!(!text.contains("warning:"), "{text}");
    }

    #[test]
    fn no_configuration_file_is_not_a_failure() {
        let (code, text) = checked(None, true);
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("starts with its defaults"), "{text}");
    }

    #[test]
    fn an_unread_setting_fails_only_a_strict_check() {
        for (strict, expected) in [(false, 0), (true, 1)] {
            let (code, text) = checked(Some("confirm-before-quitt = false\n"), strict);
            assert_eq!(code, expected, "{text}");
            assert!(
                text.contains("`confirm-before-quitt` is not a setting"),
                "{text}"
            );
            assert!(text.contains("with 1 warning."), "{text}");
        }
    }

    #[test]
    fn a_file_that_would_not_load_fails() {
        let (code, text) = checked(Some("line-height = \"tall\"\n"), false);
        assert_eq!(code, 1, "{text}");
        assert!(text.contains("error: "), "{text}");
        assert!(text.contains("would not load this file"), "{text}");
    }

    #[test]
    fn a_table_the_agent_workspace_cannot_use_is_a_warning() {
        let (code, text) = checked(Some("[agents]\nenabeld = true\n"), true);
        assert_eq!(code, 1, "{text}");
        assert!(
            text.contains("the agent workspace ignores its table"),
            "{text}"
        );
        let (code, text) = checked(Some("[agents]\nenabled = true\n"), true);
        assert_eq!(code, 0, "{text}");
    }

    #[test]
    fn a_named_file_must_exist() {
        let directory = tempfile::tempdir().unwrap();
        let mut output = Vec::new();
        let code = report(
            Some(&directory.path().join("none.toml")),
            false,
            Some(directory.path().to_path_buf()),
            &mut output,
        )
        .unwrap();
        assert_eq!(code, 1);
    }

    #[test]
    fn without_a_configuration_directory_a_named_file_is_still_checked() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("candidate.toml");
        fs::write(&file, "copy-on-select = true\n").unwrap();
        let mut output = Vec::new();
        assert_eq!(report(Some(&file), true, None, &mut output).unwrap(), 0);
        let mut output = Vec::new();
        assert_eq!(report(None, false, None, &mut output).unwrap(), 1);
    }

    #[test]
    fn text_from_the_file_cannot_drive_the_terminal() {
        assert_eq!(printable("a\u{1b}[2Jb\r\n"), "a\u{fffd}[2Jb");
        assert_eq!(printable(&"x".repeat(10_000)).len(), MAX_MESSAGE_CHARS);
    }
}
