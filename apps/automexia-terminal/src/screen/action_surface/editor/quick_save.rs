//! Saving a command in two steps: the command, then its name. The command is the
//! last one that finished in the terminal, or is typed here. The result goes
//! through the same validated save as the editor, and nothing is ever run.
use super::*;
use automexia_ui_model::quick_save::{
    command_entry_controls, name_entry_controls, read_typed_command, saved_notice,
    suggest_name, CommandEntry, NameEntry, TypedCommand, AS_WRITTEN_CONTROL_ID,
    CHANGE_COMMAND_CONTROL_ID, COMMAND_ENTRY_TITLE, MORE_OPTIONS_CONTROL_ID,
    NAME_ENTRY_TITLE, SAVE_LAST_CONTROL_ID, SAVE_SEARCH_CONTROL_ID,
};
use rio_backend::crosswords::command_actions::CommandActionError;

/// A command being saved in two steps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct QuickSave {
    /// Whether it was started over the terminal, not from the action list. It
    /// then ends back at the terminal.
    from_terminal: bool,
    /// The command as it was typed or read.
    line: String,
    /// The name typed so far, kept while the command is changed.
    name: Option<String>,
    /// Whether the page shown asks for the name, not for the command.
    naming: bool,
    /// Whether the page that asks for the command was shown, so Back from the
    /// name leads to it.
    asked: bool,
}

/// Why the last command could not be taken, and what to do instead. The page it
/// leads to asks for the command, so there is always a next step.
fn last_command_problem(error: CommandActionError) -> &'static str {
    match error {
        CommandActionError::Unavailable => {
            "This shell does not mark what you type. Type or paste the command here."
        }
        CommandActionError::UnsafeInput => {
            "The last command has several lines. Type or paste one line here."
        }
        CommandActionError::Hidden => {
            "The last command has hidden text, so it was not read. Type it here."
        }
        CommandActionError::Limit => {
            "The last command is too long to save. Type a shorter one here."
        }
        CommandActionError::Stale
        | CommandActionError::Incomplete
        | CommandActionError::Busy => {
            "The last command is no longer on the screen. Type or paste it here."
        }
    }
}

const NO_LAST_COMMAND: &str =
    "No finished command to save in this terminal yet. Type or paste one here.";

/// The action a typed command makes: one line for the shell it was typed for, or
/// a program with blanks, which is quoted for whichever shell it is used in.
fn quick_draft(command: TypedCommand, shell: ShellKind) -> QuickAction {
    match command {
        TypedCommand::Plain(text) => fresh_action(
            ActionTemplate::RawInsertOnly { shell, text },
            vec![shell],
            ExecutionMode::Insert,
        ),
        TypedCommand::Blanks(parsed) => {
            let (template, placeholders) = parsed.into_template(&[]);
            QuickAction {
                placeholders,
                ..fresh_action(template, EVERY_SHELL.to_vec(), ExecutionMode::Insert)
            }
        }
    }
}

/// The name of a saved action that already types the same command in `shell`.
fn already_saved<'a>(
    actions: &'a [QuickAction],
    draft: &QuickAction,
    shell: ShellKind,
) -> Option<&'a str> {
    actions
        .iter()
        .find(|action| {
            action.template == draft.template && action.shells.contains(&shell)
        })
        .map(|action| action.display_name.as_str())
}

impl Screen<'_> {
    /// Names the last command that finished in this terminal and saves it. An
    /// action that is being written is never replaced: it is shown again.
    pub(crate) fn save_last_command(&mut self) {
        let editor = &mut self.action_surface.editor;
        if editor.quick.is_some() && editor.pending.is_none() {
            // An earlier one that was left without a name: start over.
            *editor = Editor::default();
        }
        self.open_action_center();
        if self.renderer.command_palette.is_action_search() {
            self.quick_save_last(true);
        } else if self.action_surface.editor.draft.is_some()
            && self.action_surface.editor.pending.is_none()
        {
            self.action_surface.editor.notice =
                "Save or discard this one first. Then save the last command.".into();
            self.show_current_draft_page();
        }
        self.mark_dirty();
    }

    /// Controls of the two-step pages and the list rows that lead to them.
    /// `false` when `control` is not one of them.
    pub(super) fn quick_save_control(&mut self, control: &str) -> bool {
        match control {
            "new-action" => {
                // What was searched for is often the command to save.
                let typed = if self.renderer.command_palette.is_action_search() {
                    self.renderer.command_palette.query.trim().to_owned()
                } else {
                    String::new()
                };
                self.manager_hands_over();
                self.ask_for_command(typed, String::new());
            }
            SAVE_LAST_CONTROL_ID => {
                let from_terminal = self
                    .action_surface
                    .editor
                    .quick
                    .as_ref()
                    .is_some_and(|quick| quick.from_terminal);
                self.quick_save_last(from_terminal);
            }
            // Enter pressed before the search was answered was meant for a match.
            SAVE_SEARCH_CONTROL_ID if !self.action_surface.state.answered => {}
            SAVE_SEARCH_CONTROL_ID => {
                let typed = self.renderer.command_palette.query.trim().to_owned();
                self.action_surface.editor = Editor {
                    quick: Some(QuickSave::default()),
                    ..Editor::default()
                };
                self.submit_quick_command(typed);
            }
            AS_WRITTEN_CONTROL_ID => {
                let line = self.quick_line();
                self.keep_typed_name();
                self.ask_for_name(line.clone(), TypedCommand::Plain(line));
            }
            CHANGE_COMMAND_CONTROL_ID => {
                let line = self.quick_line();
                self.keep_typed_name();
                self.ask_for_command(line, String::new());
            }
            MORE_OPTIONS_CONTROL_ID => {
                self.keep_typed_name();
                let editor = &mut self.action_surface.editor;
                let name = editor.quick.take().and_then(|quick| quick.name);
                if let Some(draft) = editor.draft.as_mut() {
                    draft.display_name =
                        name.unwrap_or_else(|| suggested_name(&draft.template));
                    editor.notice = "Change what you need, then Save.".into();
                    editor.focus = Some("save".into());
                }
                editor.field = None;
                self.show_quick_action_editor();
            }
            _ => return false,
        }
        true
    }

    /// The command line as the field shows it, or as it was given.
    fn quick_line(&self) -> String {
        match &self.action_surface.editor.quick {
            Some(quick) if quick.naming => quick.line.clone(),
            _ => self.renderer.command_palette.query.trim().to_owned(),
        }
    }

    /// Remembers a name the person typed while they look at something else.
    fn keep_typed_name(&mut self) {
        let typed = self.renderer.command_palette.query.trim().to_owned();
        let editor = &mut self.action_surface.editor;
        if let Some(quick) = editor.quick.as_mut().filter(|quick| quick.naming) {
            quick.name = (!typed.is_empty() && typed != suggest_name(&quick.line))
                .then_some(typed);
        }
    }

    fn quick_save_last(&mut self, from_terminal: bool) {
        let read = {
            let current = self.context_manager.current();
            match current.command_target() {
                None => Err(NO_LAST_COMMAND),
                Some(target) => current
                    .terminal
                    .lock()
                    .command_text(target.handle)
                    .map_err(last_command_problem)
                    .map(|text| text.trim().to_owned()),
            }
        };
        self.action_surface.editor = Editor {
            quick: Some(QuickSave {
                from_terminal,
                ..QuickSave::default()
            }),
            ..Editor::default()
        };
        match read {
            Ok(line) if line.is_empty() => {
                self.ask_for_command(String::new(), NO_LAST_COMMAND.into());
            }
            // It ran as it is, so its braces are not blanks.
            Ok(line) => self.ask_for_name(line.clone(), TypedCommand::Plain(line)),
            Err(reason) => self.ask_for_command(String::new(), reason.into()),
        }
    }

    /// The first step: a field for the command.
    fn ask_for_command(&mut self, line: String, notice: String) {
        let last_command = self
            .context_manager
            .current()
            .command_target()
            .is_some()
            .then(|| {
                self.renderer
                    .command_palette
                    .shortcut_label(PaletteAction::SaveLastCommand)
            });
        let offer_as_written = !notice.is_empty() && line.contains('{');
        let controls = command_entry_controls(&CommandEntry {
            notice: &notice,
            offer_as_written,
            last_command: last_command.as_deref(),
        });
        let editor = &mut self.action_surface.editor;
        let quick = editor.quick.take().unwrap_or_default();
        *editor = Editor {
            quick: Some(QuickSave {
                line: line.clone(),
                naming: false,
                asked: true,
                ..quick
            }),
            field: Some(Field::QuickCommand),
            notice,
            ..Editor::default()
        };
        self.renderer.command_palette.enter_action_form(
            COMMAND_ENTRY_TITLE.into(),
            line,
            controls,
        );
    }

    /// The second step: a field for the name, with one suggested.
    fn ask_for_name(&mut self, line: String, command: TypedCommand) {
        let shell = self.current_action_context().shell;
        let snapshot = self.action_surface.runtime.service().map(|s| s.snapshot());
        let draft = quick_draft(command, shell);
        let blanks: Vec<String> = draft
            .placeholders
            .iter()
            .map(|placeholder| placeholder.name.clone())
            .collect();
        let controls = name_entry_controls(&NameEntry {
            command: &line,
            blanks: &blanks,
            saved_as: snapshot.as_ref().and_then(|snapshot| {
                already_saved(&snapshot.actions().document().actions, &draft, shell)
            }),
            only_shell: (draft.shells.len() == 1).then(|| shell_label(shell)),
        });
        let editor = &mut self.action_surface.editor;
        let quick = editor.quick.take().unwrap_or_default();
        let name = quick.name.clone().unwrap_or_else(|| suggest_name(&line));
        *editor = Editor {
            quick: Some(QuickSave {
                line,
                naming: true,
                ..quick
            }),
            draft: Some(draft),
            field: Some(Field::QuickName),
            ..Editor::default()
        };
        self.renderer.command_palette.enter_action_form(
            NAME_ENTRY_TITLE.into(),
            name,
            controls,
        );
    }

    /// Takes the typed command, or asks again with what is wrong with it.
    pub(super) fn submit_quick_command(&mut self, line: String) {
        let line = line.trim().to_owned();
        match read_typed_command(&line) {
            Ok(command) => self.ask_for_name(line, command),
            Err(problem) => self.ask_for_command(line, problem.message().into()),
        }
    }

    /// Takes the name and saves. An empty one means the suggested one.
    pub(super) fn submit_quick_name(&mut self, name: String) {
        let name = name.trim();
        // It is a new record, so saving it can never overwrite what another
        // window saved since; it only has to follow it.
        let revision = self
            .action_surface
            .runtime
            .service()
            .map_or(0, |service| service.snapshot().revision());
        let editor = &mut self.action_surface.editor;
        let Some(draft) = editor.draft.as_mut() else {
            return;
        };
        draft.display_name = if name.is_empty() {
            suggested_name(&draft.template)
        } else {
            name.to_owned()
        };
        editor.revision = revision;
        editor.field = None;
        self.save_quick_action(false);
    }

    /// Shows the step the person was on again.
    pub(super) fn show_quick_save(&mut self) {
        let Some(quick) = self.action_surface.editor.quick.clone() else {
            return;
        };
        match (&self.action_surface.editor.draft, quick.naming) {
            (Some(draft), true) => {
                let command =
                    if matches!(draft.template, ActionTemplate::TypedArgv { .. }) {
                        read_typed_command(&quick.line)
                            .unwrap_or_else(|_| TypedCommand::Plain(quick.line.clone()))
                    } else {
                        TypedCommand::Plain(quick.line.clone())
                    };
                self.ask_for_name(quick.line, command);
            }
            _ => self.ask_for_command(quick.line, String::new()),
        }
    }

    /// Escape on either step. Naming a typed command goes back to the command;
    /// anything else ends where it started, and keeps nothing.
    pub(super) fn leave_quick_save(&mut self, quick: QuickSave) {
        if quick.naming && quick.asked {
            let line = quick.line.clone();
            self.action_surface.editor.quick = Some(quick);
            self.ask_for_command(line, String::new());
            return;
        }
        self.action_surface.editor = Editor::default();
        if quick.from_terminal {
            if !self.renderer.command_palette.resume_menu_parent() {
                self.renderer.command_palette.set_enabled(false);
            }
        } else {
            self.finish_flow();
        }
    }

    /// After saving: back at the terminal with a word about it, or in the list
    /// with the new action highlighted.
    pub(super) fn finish_quick_save(&mut self, quick: &QuickSave, saved: &QuickAction) {
        let route = self.context_manager.current().route_id;
        let says_so = self
            .context_manager
            .current_grid()
            .footer_appearance
            .is_visible();
        if quick.from_terminal && says_so {
            self.renderer.command_palette.set_enabled(false);
            self.renderer
                .session_footer
                .show_notice(route, saved_notice(&saved.display_name));
            self.mark_dirty();
            return;
        }
        self.return_to_action_center();
        self.action_surface.state.focus_action = Some(saved.id.clone());
    }
}

/// A name for what `template` types.
fn suggested_name(template: &ActionTemplate) -> String {
    let line = command_with_blanks_line(template)
        .unwrap_or_else(|| template_command_preview(template));
    suggest_name(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(line: &str, shell: ShellKind) -> QuickAction {
        let mut draft = quick_draft(read_typed_command(line).expect("a command"), shell);
        draft.display_name = suggested_name(&draft.template);
        draft
    }

    #[test]
    fn a_plain_command_is_saved_for_its_shell_and_one_with_blanks_for_every_shell() {
        let plain = draft("docker compose up -d | tee log", ShellKind::Zsh);
        assert_eq!(plain.shells, [ShellKind::Zsh]);
        assert_eq!(plain.display_name, "docker compose up -d | tee log");
        assert!(matches!(
            &plain.template,
            ActionTemplate::RawInsertOnly { shell: ShellKind::Zsh, text }
                if text == "docker compose up -d | tee log"
        ));
        let blanks = draft("kubectl logs {pod} --tail {lines}", ShellKind::Zsh);
        assert_eq!(blanks.shells, EVERY_SHELL);
        assert_eq!(blanks.placeholders.len(), 2);
        assert_eq!(blanks.display_name, "kubectl logs {pod} --tail {lines}");
        for action in [&plain, &blanks] {
            // Enter on the suggested name is a save that is accepted.
            assert_eq!(draft_problem(action, 0), None);
            assert_eq!(action.execution, ExecutionMode::Insert);
        }
        assert_ne!(plain.id, blanks.id);
    }

    #[test]
    fn a_command_that_is_already_saved_for_this_shell_is_named() {
        let mut saved = draft("git status", ShellKind::Bash);
        saved.display_name = "Status".into();
        let actions = [saved];
        let again = draft("git status", ShellKind::Bash);
        assert_eq!(
            already_saved(&actions, &again, ShellKind::Bash),
            Some("Status")
        );
        // The same words for another shell are another action.
        let other = draft("git status", ShellKind::Fish);
        assert_eq!(already_saved(&actions, &other, ShellKind::Fish), None);
        let different = draft("git status -s", ShellKind::Bash);
        assert_eq!(already_saved(&actions, &different, ShellKind::Bash), None);
    }

    #[test]
    fn every_reason_a_last_command_cannot_be_read_says_what_to_do() {
        for error in [
            CommandActionError::Stale,
            CommandActionError::Unavailable,
            CommandActionError::Incomplete,
            CommandActionError::Limit,
            CommandActionError::Hidden,
            CommandActionError::Busy,
            CommandActionError::UnsafeInput,
        ] {
            let text = last_command_problem(error);
            assert!(text.contains("here."), "{text}");
            assert!(wrap_guidance(text).len() <= 2, "{text}");
        }
        assert!(wrap_guidance(NO_LAST_COMMAND).len() <= 2);
    }
}
