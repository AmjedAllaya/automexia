//! The text that hands a command and its output to an agent.
//!
//! It is pasted into the agent's prompt for the person to read and send, so it
//! keeps the end of the output, where errors are, and stays small.

use std::fmt::Write as _;

const MAX_OUTPUT_LINES: usize = 200;
const MAX_OUTPUT_BYTES: usize = 16 * 1024;
const MAX_COMMAND_BYTES: usize = 4 * 1024;

/// A finished command as the terminal knows it.
#[derive(Clone, Copy, Debug)]
pub struct FinishedCommand<'a> {
    /// The command line, when its boundaries are known.
    pub command: Option<&'a str>,
    pub exit_code: Option<i32>,
    pub output: &'a str,
    pub directory: Option<&'a str>,
}

/// The part of `text` that fits `bytes`, keeping its start.
fn start_of(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The last lines of `output` that fit the limits, and whether some were left
/// out.
fn end_of(output: &str) -> (Vec<&str>, bool) {
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let mut kept = Vec::new();
    let mut size = 0;
    for line in lines.iter().rev().take(MAX_OUTPUT_LINES) {
        let room = MAX_OUTPUT_BYTES.saturating_sub(size);
        if line.len() >= room {
            // One very long line still shows its start.
            if kept.is_empty() {
                kept.push(start_of(line, room));
            }
            break;
        }
        size += line.len() + 1;
        kept.push(line);
    }
    kept.reverse();
    let cut = kept.len() < lines.len();
    (kept, cut)
}

/// A code fence longer than any run of backticks in `texts`.
fn fence(texts: &[&str]) -> String {
    let longest = texts
        .iter()
        .flat_map(|text| text.split(|c| c != '`'))
        .map(str::len)
        .max()
        .unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

/// Say what ran and how it ended, followed by the end of its output.
pub fn command_report(run: &FinishedCommand<'_>) -> String {
    let command = run
        .command
        .map(|command| start_of(command.trim(), MAX_COMMAND_BYTES))
        .filter(|command| !command.is_empty());
    let (lines, cut) = end_of(run.output);
    let output = lines.join("\n");
    let fence = fence(&[command.unwrap_or_default(), &output]);
    let mut text = match run.exit_code {
        Some(code) if code != 0 => format!("This command failed with exit status {code}"),
        _ => "I ran this command".to_owned(),
    };
    if let Some(directory) = run.directory.filter(|d| !d.is_empty()) {
        let _ = write!(text, " in {directory}");
    }
    text.push_str(":\n\n");
    let shown = command.unwrap_or("(the command line was not recorded)");
    let _ = write!(text, "{fence}\n{shown}\n{fence}\n\n");
    if output.is_empty() {
        text.push_str("It printed nothing.\n");
    } else {
        let heading = if cut {
            "The end of its output:"
        } else {
            "Its output:"
        };
        let _ = write!(text, "{heading}\n\n{fence}\n{output}\n{fence}\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run<'a>(command: &'a str, code: i32, output: &'a str) -> FinishedCommand<'a> {
        FinishedCommand {
            command: Some(command),
            exit_code: Some(code),
            output,
            directory: None,
        }
    }

    #[test]
    fn a_failure_is_told_with_its_command_status_and_output() {
        let text = command_report(&FinishedCommand {
            directory: Some("/work/app"),
            ..run("cargo test", 101, "test a ... FAILED\n\n\n")
        });
        assert_eq!(
            text,
            "This command failed with exit status 101 in /work/app:\n\n\
             ```\ncargo test\n```\n\n\
             Its output:\n\n```\ntest a ... FAILED\n```\n"
        );
        let success = command_report(&run("ls", 0, ""));
        assert!(success.starts_with("I ran this command:\n"), "{success}");
        assert!(success.ends_with("It printed nothing.\n"), "{success}");
    }

    #[test]
    fn the_end_of_long_output_is_kept() {
        let output: String = (0..1000).map(|i| format!("line {i}\n")).collect();
        let text = command_report(&run("make", 2, &output));
        assert!(text.contains("The end of its output:"));
        assert!(text.contains("line 999\n"));
        assert!(!text.contains("line 799\n"), "only the last 200 lines");
        assert!(text.contains("line 800\n"));

        let wide = "é".repeat(MAX_OUTPUT_BYTES);
        let text = command_report(&run("cat", 1, &wide));
        assert!(text.len() < MAX_OUTPUT_BYTES + 200);
    }

    #[test]
    fn output_cannot_close_the_code_block() {
        let text = command_report(&run("cat notes.md", 1, "```\nsh\n````"));
        assert!(text.contains("`````\n```\nsh\n````\n`````\n"), "{text}");
    }
}
