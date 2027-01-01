//! Explicit UI effects read the live grid only when a choice is activated.
use super::*;
use crate::automexia::builtins::agent_workspace;
use crate::context::command_actions::CommandTarget;
use crate::event::PasteRequest;
use crate::renderer::command_palette::LastCommandAction;

impl Screen<'_> {
    pub(crate) fn open_last_command_actions(&mut self) {
        self.close_settings_view();
        // Closing the palette after insertion must return input to the shell,
        // never to a search field or a terminal navigation mode.
        self.search_state.dfas = None;
        self.exit_search();
        self.stop_hint_mode_if_active();
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        self.dismiss_image_preview();
        self.table_view.close();
        let target = self.context_manager.current().command_target();
        self.renderer
            .command_palette
            .enter_last_command_actions(target);
        self.mark_dirty();
    }
    pub(crate) fn apply_last_command_action(
        &mut self,
        target: CommandTarget,
        action: LastCommandAction,
        clipboard: &mut Clipboard,
    ) {
        if action == LastCommandAction::Save {
            // It goes on to ask for a name, so the menu stays for that.
            self.save_last_command();
            return;
        }
        let outcome = self.perform_last_command_action(target, action, clipboard);
        match outcome {
            Ok(()) => self.renderer.command_palette.set_enabled(false),
            Err(message) => self.renderer.command_palette.last_command_notice(message),
        }
        self.mark_dirty();
    }
    fn perform_last_command_action(
        &mut self,
        target: CommandTarget,
        action: LastCommandAction,
        clipboard: &mut Clipboard,
    ) -> Result<(), &'static str> {
        use rio_backend::crosswords::command_actions::CommandActionError;
        if action == LastCommandAction::Reinsert {
            return self
                .context_manager
                .reinsert_command(target)
                .map_err(CommandActionError::message);
        }
        if action == LastCommandAction::SendToAgent {
            return self.send_to_agent(target, clipboard);
        }
        let context = self.context_manager.current_mut();
        if !context.matches_command_target(target) {
            return Err(CommandActionError::Stale.message());
        }
        let mut terminal = context.terminal.lock();
        match action {
            LastCommandAction::CopyCommand | LastCommandAction::CopyOutput => {
                let text = if action == LastCommandAction::CopyCommand {
                    terminal.command_text(target.handle)
                } else {
                    terminal.command_output(target.handle)
                }
                .map_err(CommandActionError::message)?;
                drop(terminal);
                if text.is_empty() {
                    return Err("No text in this command range. Clipboard unchanged.");
                }
                clipboard
                    .try_set(ClipboardType::Clipboard, text)
                    .map_err(|_| "Clipboard unavailable. No text was copied.")?;
            }
            LastCommandAction::SelectOutput => {
                // Apply the same completeness, privacy and size checks as Copy.
                terminal
                    .command_output(target.handle)
                    .map_err(CommandActionError::message)?;
                let ranges = terminal
                    .command_ranges(target.handle)
                    .map_err(CommandActionError::message)?;
                let Some((start, end)) = ranges.output else {
                    return Err("This command has no output to select.");
                };
                let mut selection =
                    Selection::new(SelectionType::Simple, start, Side::Left);
                selection.update(end, Side::Right);
                let range = selection.to_range(&terminal);
                terminal.selection = Some(selection);
                let offset = terminal.grid.display_offset() as i32;
                terminal.scroll_display(Scroll::Delta((-start.row.0).max(0) - offset));
                drop(terminal);
                context.set_selection(range);
                context.renderable_content.command_rows.follow();
            }
            LastCommandAction::Jump => {
                let ranges = terminal
                    .command_ranges(target.handle)
                    .map_err(CommandActionError::message)?;
                let offset = terminal.grid.display_offset() as i32;
                terminal.scroll_display(Scroll::Delta(
                    (-ranges.prompt.row.0).max(0) - offset,
                ));
                drop(terminal);
                context.renderable_content.command_rows.follow();
            }
            LastCommandAction::Reinsert
            | LastCommandAction::SendToAgent
            | LastCommandAction::Save => {
                unreachable!("handled before grid read")
            }
        }
        self.context_manager.request_render();
        Ok(())
    }

    /// Paste what the last command did into the one agent pane of this window,
    /// without sending it. With none, or several, it goes to the clipboard.
    fn send_to_agent(
        &mut self,
        target: CommandTarget,
        clipboard: &mut Clipboard,
    ) -> Result<(), &'static str> {
        let report = self.last_command_report(target)?;
        let agents = self
            .context_manager
            .agent_panes(target.route_id, agent_workspace::runs_agent);
        if let [route_id] = agents[..] {
            if self.paste_into_pane(route_id, &report) {
                return Ok(());
            }
        }
        clipboard
            .try_set(ClipboardType::Clipboard, report)
            .map_err(|_| "Clipboard unavailable. Nothing was sent.")?;
        // Short enough to show whole in the menu, with what happened first.
        Err(if agents.len() > 1 {
            "Several agents found. Report copied: paste it into one."
        } else {
            "No agent found. Report copied: paste it to your agent."
        })
    }

    fn last_command_report(
        &mut self,
        target: CommandTarget,
    ) -> Result<String, &'static str> {
        use rio_backend::crosswords::command_actions::CommandActionError;
        let context = self.context_manager.current_mut();
        if !context.matches_command_target(target) {
            return Err(CommandActionError::Stale.message());
        }
        let terminal = context.terminal.lock();
        let output = terminal
            .command_output(target.handle)
            .map_err(CommandActionError::message)?;
        let exit_code = terminal
            .command_exit_code(target.handle)
            .map_err(CommandActionError::message)?;
        // Some shells do not mark where the typed line starts.
        let command = terminal.command_text(target.handle).ok();
        let directory = terminal
            .current_directory
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned());
        drop(terminal);
        Ok(agent_workspace::command_report(
            &agent_workspace::FinishedCommand {
                command: command.as_deref(),
                exit_code,
                output: &output,
                directory: directory.as_deref(),
            },
        ))
    }

    /// Paste `text` into the pane `route_id` and switch to it. Only a program
    /// that takes pasted text as text gets it, so no line of it can run.
    fn paste_into_pane(&mut self, route_id: usize, text: &str) -> bool {
        let Some(context) = self.context_manager.get_by_route_id(route_id) else {
            return false;
        };
        let bracketed = context
            .terminal
            .lock()
            .mode()
            .contains(rio_backend::crosswords::Mode::BRACKETED_PASTE);
        let target = context.paste_target();
        // Control characters are removed, so the text cannot end the paste.
        let Some(paste) = PasteRequest::from_clipboard(text.to_owned()) else {
            return false;
        };
        let pasted = bracketed
            && matches!(
                self.context_manager.deliver_paste_request(target, paste),
                Ok(true)
            );
        if pasted {
            self.show_pane(route_id);
        }
        pasted
    }

    /// Go to the pane that waits for the user, or finished or failed unnoticed.
    /// Nothing happens when no pane does.
    pub(super) fn jump_to_waiting_pane(&mut self) {
        let Some(route_id) = self.context_manager.next_pane_wanting_a_look() else {
            return;
        };
        self.clear_selection();
        self.show_pane(route_id);
        self.mark_dirty();
    }

    pub(super) fn show_pane(&mut self, route_id: usize) {
        let old = self.context_manager.current_index();
        if !self
            .context_manager
            .reveal_route(route_id, &mut self.sugarloaf)
        {
            return;
        }
        let new = self.context_manager.current_index();
        if old != new {
            self.context_manager
                .switch_context_visibility(&mut self.sugarloaf, old, new);
            self.resize_top_or_bottom_line();
        }
    }
}
