//! Saving a command in two steps: the command, then its name.
//!
//! The command comes from the terminal (the last one that finished) or is typed
//! here. Everything else an action can have is a setting with a default, one
//! choice away. Nothing in this module reads a terminal, saves or runs anything.

use automexia_command_productivity::actions::looks_like_secret;

use crate::quick_action_manager::short_name;
use crate::quick_actions::{
    command_display_rows, is_blank_name, parse_command_with_blanks, wrap_guidance,
    BlanksProblem, CommandWithBlanks, QuickActionControl, BACK_TO_LIST_CONTROL_ID,
    CREATE_SSH_CONTROL_ID, CREATE_STEPS_CONTROL_ID, STARTERS_CONTROL_ID,
};

/// Control that takes the text typed so far, as pressing Enter does.
pub const ACCEPT_TEXT_CONTROL_ID: &str = "accept-text";

/// Control that saves the last command that finished in the terminal.
pub const SAVE_LAST_CONTROL_ID: &str = "save-last";

/// Control in the list that saves the text being searched for.
pub const SAVE_SEARCH_CONTROL_ID: &str = "save-search";

/// Control that keeps a typed command as it is, `{braces}` included.
pub const AS_WRITTEN_CONTROL_ID: &str = "quick-as-written";

/// Control that goes back to change the command.
pub const CHANGE_COMMAND_CONTROL_ID: &str = "quick-command";

/// Control that opens the full editor with what was filled in so far.
pub const MORE_OPTIONS_CONTROL_ID: &str = "quick-more";

/// What a list of things to do with one command calls saving it.
pub const SAVE_COMMAND_LABEL: &str = "Save as Quick Action";

/// What the command field asks for.
pub const COMMAND_ENTRY_TITLE: &str = "Type the command to save";

/// What the name field asks for.
pub const NAME_ENTRY_TITLE: &str = "Name this Quick Action";

/// Longest name suggested for a command, in characters.
const SUGGESTED_NAME_CHARS: usize = 48;

/// Most rows of the command shown while it is being named.
const COMMAND_ROWS: usize = 3;

/// A command as it was typed: one line that is inserted as it is, or a program
/// with `{blank}` words that are asked for each time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypedCommand {
    Plain(String),
    Blanks(CommandWithBlanks),
}

/// Reads a typed line. It has blanks only when a whole word is a valid
/// `{name}`, so a command that uses braces for something else is kept as it is.
pub fn read_typed_command(line: &str) -> Result<TypedCommand, BlanksProblem> {
    let line = line.trim();
    if line.is_empty() {
        return Err(BlanksProblem::Empty);
    }
    if line.split_whitespace().any(is_blank) {
        parse_command_with_blanks(line).map(TypedCommand::Blanks)
    } else {
        Ok(TypedCommand::Plain(line.to_owned()))
    }
}

/// Whether `command` seems to hold a password or token. An option whose value is
/// a blank, such as `--token {token}`, holds none: it is asked for each time.
fn may_hold_secret(command: &str) -> bool {
    let mut words = command.split_whitespace().peekable();
    let mut rest = Vec::new();
    while let Some(word) = words.next() {
        if !(word.starts_with('-') && words.peek().is_some_and(|next| is_blank(next))) {
            rest.push(word);
        }
    }
    looks_like_secret(&rest.join(" "))
}

/// Whether `word` is a blank, written `{name}`.
fn is_blank(word: &str) -> bool {
    word.strip_prefix('{')
        .and_then(|word| word.strip_suffix('}'))
        .is_some_and(is_blank_name)
}

/// A name for `command` that says what it does: the command itself, without a
/// leading `sudo`, cut at a word when it is long. Of a command that seems to
/// hold a secret only the program is named.
pub fn suggest_name(command: &str) -> String {
    let mut words: Vec<&str> = command.split_whitespace().collect();
    if words.len() > 1 && matches!(words[0], "sudo" | "doas") {
        words.remove(0);
    }
    if may_hold_secret(command) {
        words.truncate(1);
    }
    let mut name = String::new();
    for word in &words {
        let separator = usize::from(!name.is_empty());
        if name.chars().count() + separator + word.chars().count() > SUGGESTED_NAME_CHARS
        {
            if name.is_empty() {
                // One word longer than a whole name: keep its start.
                name.extend(word.chars().take(SUGGESTED_NAME_CHARS - 1));
            }
            name.push('…');
            break;
        }
        if separator == 1 {
            name.push(' ');
        }
        name.push_str(word);
    }
    name.chars()
        .filter(|character| !automexia_text::is_forbidden(*character))
        .collect()
}

/// What the page that asks for a command knows.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandEntry<'a> {
    /// Why the page is shown, or what was wrong with what was typed.
    pub notice: &'a str,
    /// Whether the typed line can be kept as it is although its blanks cannot.
    pub offer_as_written: bool,
    /// The keys that save the last command, when there is one to save. They may
    /// be empty, because a shortcut can be removed.
    pub last_command: Option<&'a str>,
}

fn text(line: impl Into<String>) -> QuickActionControl {
    QuickActionControl::new("", line, "")
}

fn text_rows(lines: &str) -> impl Iterator<Item = QuickActionControl> {
    wrap_guidance(lines).into_iter().map(text)
}

/// Rows under the field that asks for a command. The first choice goes on, so
/// typing and Enter is all a plain command needs; the others make another kind.
pub fn command_entry_controls(entry: &CommandEntry<'_>) -> Vec<QuickActionControl> {
    let mut rows: Vec<QuickActionControl> = text_rows(entry.notice).collect();
    if entry.notice.is_empty() {
        rows.push(text("Write {name} where a value changes each time."));
    }
    if entry.offer_as_written {
        rows.push(QuickActionControl::new(
            AS_WRITTEN_CONTROL_ID,
            "Save it exactly as written",
            "No blanks",
        ));
    }
    let next = QuickActionControl::new(ACCEPT_TEXT_CONTROL_ID, "Next: name it", "Enter")
        .primary();
    // Typing again goes back to the first choice, so that one is always Next.
    let at = rows
        .iter()
        .position(QuickActionControl::is_interactive)
        .unwrap_or(rows.len());
    rows.insert(at, next);
    rows.push(QuickActionControl::heading("Or start from"));
    if let Some(keys) = entry.last_command {
        rows.push(QuickActionControl::new(
            SAVE_LAST_CONTROL_ID,
            "The last command you ran",
            keys,
        ));
    }
    rows.extend([
        QuickActionControl::new(
            CREATE_STEPS_CONTROL_ID,
            "Several steps",
            "Runs them in order",
        ),
        QuickActionControl::new(CREATE_SSH_CONTROL_ID, "A saved host", "Connects by SSH"),
        QuickActionControl::new(
            STARTERS_CONTROL_ID,
            "A ready-made action",
            "Git, Docker…",
        ),
        QuickActionControl::new(BACK_TO_LIST_CONTROL_ID, "Back", "Esc"),
    ]);
    rows
}

/// What the page that asks for a name knows about the command being saved.
#[derive(Clone, Copy, Debug, Default)]
pub struct NameEntry<'a> {
    /// The command, with `{name}` for each blank.
    pub command: &'a str,
    /// The blanks it asks for.
    pub blanks: &'a [String],
    /// The name of an action that already has this command.
    pub saved_as: Option<&'a str>,
    /// The one shell it is for, or none when it works in all of them.
    pub only_shell: Option<&'a str>,
}

/// Rows under the field that asks for a name: the command being saved, then
/// Save. A command that seems to hold a secret offers to change it first.
pub fn name_entry_controls(entry: &NameEntry<'_>) -> Vec<QuickActionControl> {
    let mut rows = vec![text("Type a name, or press Enter to keep this one.")];
    if let Some(name) = entry.saved_as {
        rows.extend(text_rows(&format!(
            "Already saved as “{}”.",
            short_name(name)
        )));
    }
    rows.push(QuickActionControl::heading("Command"));
    let mut lines = command_display_rows(entry.command);
    if lines.len() > COMMAND_ROWS {
        lines.truncate(COMMAND_ROWS);
        if let Some(last) = lines.last_mut() {
            last.pop();
            last.push('…');
        }
    }
    rows.extend(lines.into_iter().map(QuickActionControl::code));
    if !entry.blanks.is_empty() {
        rows.extend(text_rows(&format!(
            "Asks for {} each time.",
            entry.blanks.join(", ")
        )));
    }
    let more = QuickActionControl::new(
        MORE_OPTIONS_CONTROL_ID,
        "More options",
        entry
            .only_shell
            .map_or("Works in every shell".to_owned(), |shell| {
                format!("Works in {shell}")
            }),
    );
    if may_hold_secret(entry.command) {
        // The first Enter must not save it, so the page does not say it does.
        rows.remove(0);
        rows.push(text("This may hold a password or token."));
        rows.push(text("Saved actions are plain text on this computer."));
        rows.push(
            QuickActionControl::new(
                CHANGE_COMMAND_CONTROL_ID,
                "Change the command",
                "Enter",
            )
            .primary(),
        );
        rows.push(
            QuickActionControl::new(ACCEPT_TEXT_CONTROL_ID, "Save it anyway", "")
                .danger(),
        );
        rows.push(more);
        return rows;
    }
    rows.push(QuickActionControl::new(ACCEPT_TEXT_CONTROL_ID, "Save", "Enter").primary());
    rows.push(QuickActionControl::new(
        CHANGE_COMMAND_CONTROL_ID,
        "Change the command",
        "",
    ));
    if !entry.blanks.is_empty() {
        rows.push(QuickActionControl::new(
            AS_WRITTEN_CONTROL_ID,
            "Save it exactly as written",
            "No blanks",
        ));
    }
    rows.push(more);
    rows
}

/// What the terminal says once an action was saved from it.
pub fn saved_notice(name: &str) -> String {
    format!("Saved “{}”", short_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_actions::{RowStyle, MAX_GUIDANCE_LINE_CHARS};

    fn ids(rows: &[QuickActionControl]) -> Vec<&str> {
        rows.iter()
            .filter(|row| row.is_interactive())
            .map(|row| row.id.as_str())
            .collect()
    }

    #[test]
    fn a_typed_line_has_blanks_only_when_a_whole_word_is_one() {
        assert_eq!(
            read_typed_command("  docker compose up -d | tee log  "),
            Ok(TypedCommand::Plain("docker compose up -d | tee log".into()))
        );
        let Ok(TypedCommand::Blanks(parsed)) =
            read_typed_command("kubectl logs {pod} --tail {lines}")
        else {
            panic!("the blanks are read");
        };
        assert_eq!(parsed.blanks, ["pod", "lines"]);
        // Braces that belong to the command are left alone.
        for line in [
            "git stash show stash@{0}",
            "awk '{print $1}' access.log",
            "echo {1..5} ${home}",
            "mv file.{txt,md}",
            "find . -exec grep -l TODO {} +",
        ] {
            assert_eq!(
                read_typed_command(line),
                Ok(TypedCommand::Plain(line.into())),
                "{line}"
            );
        }
        assert_eq!(read_typed_command(" \t"), Err(BlanksProblem::Empty));
        assert_eq!(
            read_typed_command("docker logs {name} | tail"),
            Err(BlanksProblem::ShellSyntax)
        );
    }

    #[test]
    fn a_suggested_name_is_short_readable_and_safe_to_show() {
        assert_eq!(suggest_name("git push origin main"), "git push origin main");
        assert_eq!(
            suggest_name("sudo systemctl  restart nginx"),
            "systemctl restart nginx"
        );
        assert_eq!(suggest_name("sudo"), "sudo");
        assert_eq!(suggest_name("  "), "");
        let long = suggest_name(
            "docker run --rm -it -v /srv/data:/data --name worker image:latest sh",
        );
        assert_eq!(long, "docker run --rm -it -v /srv/data:/data --name…");
        let word = suggest_name(&"x".repeat(300));
        assert_eq!(word.chars().count(), SUGGESTED_NAME_CHARS);
        assert!(word.ends_with('…'));
        assert_eq!(suggest_name("echo \u{202e}abc"), "echo abc");
        // A secret is not repeated in the name, which is shown in more places.
        assert_eq!(suggest_name("sudo mysql --password=hunter2 shop"), "mysql");
    }

    #[test]
    fn typing_and_enter_is_all_a_plain_command_needs() {
        let rows = command_entry_controls(&CommandEntry::default());
        assert_eq!(
            ids(&rows),
            [
                ACCEPT_TEXT_CONTROL_ID,
                CREATE_STEPS_CONTROL_ID,
                CREATE_SSH_CONTROL_ID,
                STARTERS_CONTROL_ID,
                BACK_TO_LIST_CONTROL_ID
            ]
        );
        let rows = command_entry_controls(&CommandEntry {
            notice: BlanksProblem::ShellSyntax.message(),
            offer_as_written: true,
            last_command: Some("Ctrl+Shift+E"),
        });
        assert_eq!(
            ids(&rows)[..3],
            [
                ACCEPT_TEXT_CONTROL_ID,
                AS_WRITTEN_CONTROL_ID,
                SAVE_LAST_CONTROL_ID
            ]
        );
        assert_eq!(rows[0].label, BlanksProblem::ShellSyntax.message());
    }

    #[test]
    fn naming_shows_the_command_and_saves_with_enter() {
        let blanks = ["pod".to_owned(), "lines".to_owned()];
        let rows = name_entry_controls(&NameEntry {
            command: "kubectl logs {pod} --tail {lines}",
            blanks: &blanks,
            saved_as: Some("Show logs"),
            only_shell: None,
        });
        assert_eq!(
            ids(&rows),
            [
                ACCEPT_TEXT_CONTROL_ID,
                CHANGE_COMMAND_CONTROL_ID,
                AS_WRITTEN_CONTROL_ID,
                MORE_OPTIONS_CONTROL_ID
            ]
        );
        let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert!(labels.contains(&"Already saved as “Show logs”."));
        assert!(labels.contains(&"kubectl logs {pod} --tail {lines}"));
        assert!(labels.contains(&"Asks for pod, lines each time."));

        let long = "x".repeat(4096);
        let rows = name_entry_controls(&NameEntry {
            command: &long,
            only_shell: Some("Bash"),
            ..NameEntry::default()
        });
        let code: Vec<_> = rows
            .iter()
            .filter(|row| row.style == RowStyle::Code)
            .collect();
        assert_eq!(code.len(), COMMAND_ROWS);
        assert!(code.last().is_some_and(|row| row.label.ends_with('…')));
        assert_eq!(
            rows.last().map(|row| row.detail.as_str()),
            Some("Works in Bash")
        );
    }

    #[test]
    fn a_secret_that_is_asked_for_each_time_is_not_held_by_the_command() {
        assert!(may_hold_secret("vault login --token s.abc123"));
        assert!(may_hold_secret("psql postgres://app:hunter2@db/shop"));
        assert!(!may_hold_secret("vault login --token {token}"));
        assert!(!may_hold_secret("git push origin {branch}"));
        // Only the option that has a blank is let through.
        assert!(may_hold_secret("login --user {user} --password hunter2"));
        assert_eq!(
            suggest_name("vault login --token {token}"),
            "vault login --token {token}"
        );
    }

    #[test]
    fn a_command_that_may_hold_a_secret_is_not_saved_by_the_first_enter() {
        for command in [
            "mysql --password=hunter2",
            "curl -H 'Authorization: Bearer abc' https://example.test",
            "git clone https://me:hunter2@example.test/repo.git",
        ] {
            let rows = name_entry_controls(&NameEntry {
                command,
                ..NameEntry::default()
            });
            assert_eq!(
                ids(&rows),
                [
                    CHANGE_COMMAND_CONTROL_ID,
                    ACCEPT_TEXT_CONTROL_ID,
                    MORE_OPTIONS_CONTROL_ID
                ],
                "{command}"
            );
        }
        let rows = name_entry_controls(&NameEntry {
            command: "git clone https://example.test/@scope/a:b",
            ..NameEntry::default()
        });
        assert_eq!(ids(&rows)[0], ACCEPT_TEXT_CONTROL_ID);
    }

    #[test]
    fn every_line_to_read_fits_its_row() {
        let mut rows = command_entry_controls(&CommandEntry {
            last_command: Some("Ctrl+Shift+E"),
            ..CommandEntry::default()
        });
        rows.extend(name_entry_controls(&NameEntry {
            command: "docker login --password x",
            blanks: &["container".repeat(3), "b".repeat(32), "c".repeat(32)],
            saved_as: Some(&"n".repeat(200)),
            only_shell: Some("PowerShell"),
        }));
        for row in rows {
            assert!(
                row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                "{:?}",
                row.label
            );
        }
    }
}
