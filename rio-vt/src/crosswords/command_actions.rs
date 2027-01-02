//! Explicit command actions read the sole grid/history owner on demand. Handles
//! contain identity only; neither output nor command text is cached or persisted.
use super::grid::{
    row::{PromptInputShell, SemanticPrompt},
    Dimensions,
};
use super::style::StyleFlags;
use super::{ActivePromptPhase, Column, Crosswords, EventListener, Line, Mode, Pos};
#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

const MAX_ROWS: usize = 16_384;

/// Text-free, one-use identity for a local native-console word edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmdWordDeleteReceipt {
    generation: u64,
    scope: u64,
    input_revision: u64,
    prompt: Option<u64>,
    cursor: Pos,
    count: u16,
}

/// A one-use, pane-local input receipt for an explicitly approved workflow.
/// It contains no command text or credential and never authenticates a peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkflowPrompt {
    pub generation: u64,
    pub scope: u64,
    pub input_revision: u64,
    pub prompt: u64,
}

/// Text-free lifetime stamp for a local Windows prompt's WSL setup hint.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WslSetupReceipt {
    host_prompt_generation: u64,
    integration_scope_revision: u64,
}

#[cfg(any(windows, test))]
const WSL_HOST_ENTER_LIFETIME: Duration = Duration::from_secs(2);

#[cfg(any(windows, test))]
#[derive(Debug)]
struct WslHostEnter {
    owner: WslSetupReceipt,
    received_at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct WorkflowInputState {
    pub input_revision: u64,
    pub completed: Option<(u64, i32)>,
    submitted: Option<WorkflowPrompt>,
    #[cfg(any(windows, test))]
    host_prompt_generation: u64,
    #[cfg(any(windows, test))]
    wsl_prompt_capability: Option<WslSetupReceipt>,
    #[cfg(any(windows, test))]
    wsl_host_enter: Option<WslHostEnter>,
}

impl<U: EventListener> Crosswords<U> {
    fn windows_host_prompt_shell(&self) -> Option<PromptInputShell> {
        let variable = |name: &str| self.user_vars.get(name).map(String::as_str);
        if self.integration_scope_active()
            || variable("automexia_shell") != Some("1")
            || variable("automexia_env_pending") == Some("1")
            || variable("automexia_distro").is_some_and(|distro| !distro.is_empty())
        {
            return None;
        }
        match variable("automexia_shell_name") {
            Some("CMD" | "cmd") => Some(PromptInputShell::Cmd),
            Some("PowerShell") => Some(PromptInputShell::Native),
            _ => None,
        }
    }

    /// Advisory match for a real host Enter. The grid cannot authorize a
    /// process or specify a WSL distribution.
    pub fn is_bare_wsl_prompt_input(&self) -> bool {
        use super::square::Wide;

        const MAX_INPUT_COLUMNS: usize = 4096;
        if self.mode.intersects(
            Mode::ALT_SCREEN
                | Mode::VI
                | Mode::MOUSE_MODE
                | Mode::KITTY_KEYBOARD_PROTOCOL,
        ) || !self.host_clear_input_prompt_active()
            || self.grid.cursor.should_wrap
            || self.grid.columns() > MAX_INPUT_COLUMNS
        {
            return false;
        }

        let cursor = self.grid.cursor.pos;
        let row = &self.grid[cursor.row];
        let Some(input) = row.semantic_input else {
            return false;
        };
        let Some(expected_shell) = self.windows_host_prompt_shell() else {
            return false;
        };
        if input.continuation
            || input.command_complete
            || input.shell != expected_shell
            || row[self.grid.last_column()].wrapline()
        {
            return false;
        }
        let expected = match cursor.col.0.checked_sub(input.column) {
            Some(3) => "wsl",
            Some(7) => "wsl.exe",
            _ => return false,
        };
        let character = |column| {
            let pos = Pos::new(cursor.row, Column(column));
            let cell = self.grid[pos];
            if cell.wide() != Wide::Narrow
                || self.grid.style_of(&cell).flags.contains(StyleFlags::HIDDEN)
            {
                return None;
            }
            let mut text = self.grid.cell_text(pos);
            let base = text.next()?;
            text.next().is_none().then_some(base)
        };
        // The visual cursor must be at the end of a single editable line.
        // Reject a suffix left after moving the cursor into a longer command,
        // and any possible continuation on the adjacent row.
        (input.column..cursor.col.0)
            .zip(expected.chars())
            .all(|(column, expected)| {
                character(column)
                    .is_some_and(|actual| actual.eq_ignore_ascii_case(&expected))
            })
            && (cursor.col.0..row.occ.min(self.grid.columns()))
                .all(|column| matches!(character(column), Some(' ' | '\0')))
            && (cursor.row == self.grid.bottommost_line()
                || self.grid[cursor.row + 1i32].is_clear())
    }

    #[cfg(any(windows, test))]
    pub(super) fn note_wsl_host_prompt(&mut self, redraws_live_prompt: bool) {
        if !redraws_live_prompt && self.windows_host_prompt_shell().is_some() {
            self.clear_wsl_host_enter();
            self.workflow_input.host_prompt_generation =
                self.workflow_input.host_prompt_generation.saturating_add(1);
        }
    }

    #[cfg(any(windows, test))]
    pub(super) fn note_wsl_prompt_capability(&mut self, advertised: bool) {
        if advertised
            && self.windows_host_prompt_shell() == Some(PromptInputShell::Native)
            && self.workflow_input.host_prompt_generation != 0
            && self.active_semantic_prompt.as_ref().is_some_and(|prompt| {
                prompt.id.is_some() && prompt.phase == ActivePromptPhase::Input
            })
        {
            self.workflow_input.wsl_prompt_capability = self.wsl_setup_receipt();
        }
    }

    #[cfg(any(windows, test))]
    pub(crate) fn note_wsl_host_enter(
        &mut self,
        now: Instant,
    ) -> Option<WslSetupReceipt> {
        let owner = self.wsl_setup_receipt()?;
        if self.workflow_input.wsl_prompt_capability != Some(owner) {
            let typed = self.is_bare_wsl_prompt_input();
            if typed {
                // The CMD prompt reports no command start, so this Enter is it.
                self.expect_wsl_start();
            }
            return typed.then_some(owner);
        }

        // A capable editor identifies the accepted line after processing Enter.
        // Its final echo may not be readable yet and can span multiple rows.
        if self.windows_host_prompt_shell() == Some(PromptInputShell::Native)
            && !self.mode.intersects(
                Mode::ALT_SCREEN
                    | Mode::VI
                    | Mode::MOUSE_MODE
                    | Mode::KITTY_KEYBOARD_PROTOCOL,
            )
            && self
                .user_vars
                .get("automexia_prompt_active")
                .map(String::as_str)
                == Some("1")
            && self.active_semantic_prompt.as_ref().is_some_and(|prompt| {
                prompt.id.is_some() && prompt.phase == ActivePromptPhase::Input
            })
        {
            self.workflow_input.wsl_host_enter = Some(WslHostEnter {
                owner,
                received_at: now,
            });
        }
        None
    }

    #[cfg(any(windows, test))]
    pub(super) fn accept_wsl_command_start(
        &mut self,
        accepted_bare_wsl: bool,
        now: impl FnOnce() -> Instant,
    ) -> Option<WslSetupReceipt> {
        let enter = self.workflow_input.wsl_host_enter.take();
        let capability = self.workflow_input.wsl_prompt_capability.take();
        let enter = enter?;
        let typed = (accepted_bare_wsl
            && capability == Some(enter.owner)
            && self.windows_host_prompt_shell() == Some(PromptInputShell::Native)
            && self.wsl_setup_hint_still_current(enter.owner)
            && now().saturating_duration_since(enter.received_at)
                < WSL_HOST_ENTER_LIFETIME)
            .then_some(enter.owner);
        if typed.is_some() {
            self.expect_wsl_start();
        }
        typed
    }

    #[cfg(any(windows, test))]
    pub(super) fn clear_wsl_host_enter(&mut self) {
        self.workflow_input.wsl_prompt_capability = None;
        self.workflow_input.wsl_host_enter = None;
    }

    #[cfg(any(windows, test))]
    pub(super) fn wsl_setup_receipt(&self) -> Option<WslSetupReceipt> {
        let host_prompt_generation = self.workflow_input.host_prompt_generation;
        (host_prompt_generation != u64::MAX).then(|| WslSetupReceipt {
            host_prompt_generation,
            integration_scope_revision: self.integration_scope_revision(),
        })
    }

    #[cfg(any(windows, test))]
    pub fn wsl_setup_hint_still_current(&self, receipt: WslSetupReceipt) -> bool {
        !self.integration_scope_active() && self.wsl_setup_receipt() == Some(receipt)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn notify_wsl_shutdown(&self) {
        self.event_proxy
            .send_event(crate::event::RioEvent::WslShutdown, self.window_id);
    }

    #[cfg(windows)]
    pub(crate) fn notify_wsl_setup_hint(&self, receipt: WslSetupReceipt) {
        self.event_proxy.send_event(
            crate::event::RioEvent::WslSetupHint {
                route: self.route_id,
                receipt,
            },
            self.window_id,
        );
    }

    /// Only integrated legacy shell editors receive compatibility word keys.
    /// Foreground applications and enhanced keyboard protocols keep their keys.
    pub fn shell_word_delete_sequence(&self, forward: bool) -> Option<&'static str> {
        if self
            .mode
            .intersects(Mode::ALT_SCREEN | Mode::VI | Mode::KITTY_KEYBOARD_PROTOCOL)
            || !self
                .active_semantic_prompt
                .as_ref()
                .is_some_and(|p| p.phase == ActivePromptPhase::Input)
            || self
                .user_vars
                .get("automexia_env_pending")
                .map(String::as_str)
                == Some("1")
        {
            return None;
        }
        let shell = if self.integration_scope_active() {
            self.integration_scope().map(|scope| scope.shell.as_str())
        } else {
            self.user_vars
                .get("automexia_shell_name")
                .map(String::as_str)
        };
        matches!(shell, Some("bash" | "zsh" | "fish")).then_some(if forward {
            "\x1bd"
        } else {
            "\x17"
        })
    }

    pub fn cmd_word_delete_receipt(&self) -> Option<CmdWordDeleteReceipt> {
        use super::grid::row::PromptInputShell;
        use super::square::Wide;
        use unicode_segmentation::UnicodeSegmentation;

        const MAX_EDIT_CELLS: usize = 8192;
        if !self.mode.contains(Mode::WIN32_INPUT)
            || self
                .mode
                .intersects(Mode::ALT_SCREEN | Mode::VI | Mode::KITTY_KEYBOARD_PROTOCOL)
            || !self.host_clear_input_prompt_active()
            || self.workflow_input.input_revision == u64::MAX
            || !matches!(
                self.user_vars
                    .get("automexia_shell_name")
                    .map(String::as_str),
                Some("CMD" | "cmd")
            )
        {
            return None;
        }
        let cursor = self.grid.cursor.pos;
        let active = self.active_semantic_prompt.as_ref()?;
        // Find the exact input boundary through soft wraps only. Never infer
        // input from a prompt-looking string or a secondary/hard-line prompt.
        let mut first = cursor.row;
        let mut budget = MAX_EDIT_CELLS;
        let input = loop {
            let row = &self.grid[first];
            if row.semantic_prompt_id != active.id {
                return None;
            }
            if let Some(input) = row.semantic_input.filter(|i| !i.continuation) {
                break input;
            }
            budget = budget.checked_sub(self.grid.columns())?;
            if first <= self.grid.topmost_line() {
                return None;
            }
            first -= 1;
            if !self.grid[first][self.grid.last_column()].wrapline() {
                return None;
            }
        };
        if input.shell != PromptInputShell::Cmd
            || input.command_complete
            || (first == cursor.row && cursor.col.0 < input.column)
            || self.grid.cursor.should_wrap
            || matches!(self.grid[cursor].wide(), Wide::Spacer | Wide::LeadingSpacer)
        {
            return None;
        }
        // This bounded temporary projection is discarded immediately. The shell
        // remains the only editor; no command buffer or history is maintained.
        let mut suffix = String::new();
        let mut line = cursor.row;
        let mut column = cursor.col.0;
        loop {
            let row = &self.grid[line];
            if row.semantic_prompt_id != active.id {
                return None;
            }
            for col in column..self.grid.columns() {
                budget = budget.checked_sub(1)?;
                let pos = Pos::new(line, Column(col));
                let cell = self.grid[pos];
                if self.grid.style_of(&cell).flags.contains(StyleFlags::HIDDEN) {
                    return None;
                }
                if matches!(cell.wide(), Wide::Spacer | Wide::LeadingSpacer) {
                    continue;
                }
                for c in self.grid.cell_text(pos) {
                    if c.is_control() && c != '\0' {
                        return None;
                    }
                    if suffix.len() >= MAX_EDIT_CELLS * 4 {
                        return None;
                    }
                    suffix.push(if c == '\0' { ' ' } else { c });
                }
            }
            if !row[self.grid.last_column()].wrapline() {
                break;
            }
            line += 1;
            column = 0;
            if line > self.grid.bottommost_line() {
                return None;
            }
        }
        let mut word = false;
        let count = suffix
            .trim_end()
            .graphemes(true)
            .take_while(|g| {
                let space = g.chars().all(char::is_whitespace);
                if word && space {
                    return false;
                }
                word |= !space;
                true
            })
            .count();
        Some(CmdWordDeleteReceipt {
            generation: self.command_action_generation,
            scope: self.integration_scope_revision(),
            input_revision: self.workflow_input.input_revision,
            prompt: active.id,
            cursor,
            count: u16::try_from(count).ok()?,
        })
    }

    /// The sole PTY writer calls this after bounded output draining. Stale
    /// input, cursor motion, shell changes, resize and replay consume no keys.
    pub fn accept_cmd_word_delete(
        &mut self,
        receipt: CmdWordDeleteReceipt,
    ) -> Option<Vec<u8>> {
        let accepted = self.cmd_word_delete_receipt() == Some(receipt);
        self.note_interactive_input();
        if !accepted || receipt.count == 0 {
            return None;
        }
        // VK_DELETE, scan 0x53, enhanced key, without Ctrl. Never Enter or text.
        Some(
            format!("\x1b[46;83;0;1;256;{}_\x1b[46;83;0;0;256;1_", receipt.count)
                .into_bytes(),
        )
    }

    pub fn workflow_input_revision(&self) -> u64 {
        self.workflow_input.input_revision
    }
    pub fn workflow_completed(&self) -> Option<(u64, i32)> {
        self.workflow_input.completed
    }
    pub fn workflow_generation(&self) -> u64 {
        self.command_action_generation
    }
    pub fn note_interactive_input(&mut self) {
        self.workflow_input.input_revision =
            self.workflow_input.input_revision.saturating_add(1);
    }
    pub fn workflow_prompt(&self) -> Option<WorkflowPrompt> {
        if self.workflow_input.input_revision == u64::MAX
            || self.mode.intersects(Mode::ALT_SCREEN | Mode::VI)
        {
            return None;
        }
        Some(WorkflowPrompt {
            generation: self.command_action_generation,
            scope: self.integration_scope_revision(),
            input_revision: self.workflow_input.input_revision,
            prompt: self.empty_integrated_prompt().ok()??,
        })
    }
    /// Called by the sole PTY writer after draining pending output. A changed
    /// prompt, intervening input or replay consumes no bytes and fails closed.
    pub fn accept_workflow_submission(&mut self, receipt: WorkflowPrompt) -> bool {
        if self.workflow_prompt() != Some(receipt)
            || self.workflow_input.submitted == Some(receipt)
        {
            self.note_interactive_input();
            return false;
        }
        self.workflow_input.submitted = Some(receipt);
        true
    }
}
const MAX_CELLS: usize = 1_048_576;
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_COMMAND_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandHandle {
    generation: u64,
    scope_revision: u64,
    result_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandActionError {
    Stale,
    Unavailable,
    Incomplete,
    Limit,
    Hidden,
    Busy,
    UnsafeInput,
}
impl CommandActionError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Stale => "The terminal changed. Reopen Last-command actions.",
            Self::Unavailable => "This command has no precise shell input boundary. Use ordinary selection.",
            Self::Incomplete => "The complete command boundaries are no longer available.",
            Self::Limit => "This command exceeds the action size limit. Select a smaller range manually.",
            Self::Hidden => "This range contains concealed text and cannot be used by command actions.",
            Self::Busy => "Reinsert needs an empty integrated shell prompt.",
            Self::UnsafeInput => "This command has ambiguous or unsafe input. Select and review it manually.",
        }
    }
}

/// Positions are valid only while the caller retains the live terminal lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandRanges {
    pub prompt: Pos,
    pub output: Option<(Pos, Pos)>,
    input_last: Line,
}

impl<U: EventListener> Crosswords<U> {
    pub(super) fn invalidate_command_actions(&mut self) {
        self.command_action_generation = self.command_action_generation.saturating_add(1);
        self.command_action_last = None;
    }

    pub(super) fn complete_command_input_boundary(&mut self) {
        let cursor = self.grid.cursor.pos;
        let mut line = cursor.row;
        // An empty row under the cursor is where the output starts. An erase
        // sent after Enter, as PowerShell's is, may have claimed it for the
        // command line; left claimed, the command above is never finished.
        if cursor.col == Column(0)
            && line > self.grid.topmost_line()
            && self.grid[line].is_clear()
            && self.grid[line]
                .semantic_input
                .is_none_or(|input| input.continuation)
        {
            self.grid[line].clear_semantic_metadata();
            line -= 1i32;
        } else if self.grid[line].semantic_input.is_none() {
            return;
        }
        let prompt_id = self.grid[line].semantic_prompt_id;
        // Inspect only the bounded input suffix ending at C, never search for
        // an older B through unrelated output or a hard continuation prompt.
        let budget = MAX_ROWS.min(MAX_COMMAND_BYTES / self.grid.columns().max(1) + 2);
        for _ in 0..budget {
            let row = &mut self.grid[line];
            let Some(input) = row.semantic_input.as_mut() else {
                return;
            };
            if row.semantic_prompt_id != prompt_id {
                return;
            }
            if !input.continuation {
                input.command_complete = true;
                return;
            }
            if line <= self.grid.topmost_line() {
                return;
            }
            line -= 1i32;
            if !self.grid[line][self.grid.last_column()].wrapline() {
                return;
            }
        }
    }

    pub(super) fn record_command_action_result(&mut self, result_id: u64) {
        // Result IDs wrap in the existing protocol owner. Retire all old action
        // handles before that identity can be reused.
        if self
            .command_action_last
            .is_some_and(|last| result_id <= last.result_id)
        {
            self.invalidate_command_actions();
        }
        self.command_action_last = Some(CommandHandle {
            generation: self.command_action_generation,
            scope_revision: self.integration_scope_revision(),
            result_id,
        });
    }

    pub fn last_command_handle(&self) -> Option<CommandHandle> {
        self.command_action_last.filter(|handle| {
            self.command_action_generation != u64::MAX
                && handle.generation == self.command_action_generation
                && handle.scope_revision == self.integration_scope_revision()
                && !self.mode.contains(Mode::ALT_SCREEN)
                && !(self.integration_scope_active()
                    && self.integration_scope().is_none())
        })
    }

    pub fn command_ranges(
        &self,
        handle: CommandHandle,
    ) -> Result<CommandRanges, CommandActionError> {
        if handle.generation != self.command_action_generation
            || handle.scope_revision != self.integration_scope_revision()
            || self.mode.contains(Mode::ALT_SCREEN)
            || self.command_action_generation == u64::MAX
        {
            return Err(CommandActionError::Stale);
        }
        let bottom = self.grid.bottommost_line().0;
        let budget = MAX_ROWS.min(MAX_CELLS / self.grid.columns().max(1));
        let first = self
            .grid
            .topmost_line()
            .0
            .max(bottom.saturating_sub(budget as i32 - 1));
        let source = (first..=bottom)
            .rev()
            .map(Line)
            .find(|line| {
                let row = &self.grid[*line];
                row.semantic_prompt == SemanticPrompt::Prompt
                    && row
                        .semantic_command_result
                        .is_some_and(|result| result.id == handle.result_id)
            })
            .ok_or(CommandActionError::Incomplete)?;
        let prompt_id = self.grid[source].semantic_prompt_id;
        let mut output_start = source.0 + 1;
        while output_start <= bottom {
            let row = &self.grid[Line(output_start)];
            if row.semantic_prompt != SemanticPrompt::PromptContinuation
                || row.semantic_prompt_id != prompt_id
            {
                break;
            }
            output_start += 1;
        }
        let next = (source.0 + 1..=bottom)
            .map(Line)
            .find(|line| self.grid[*line].semantic_prompt == SemanticPrompt::Prompt)
            .ok_or(CommandActionError::Incomplete)?;
        if output_start > next.0 {
            return Err(CommandActionError::Incomplete);
        }
        if (source.0..output_start).map(Line).any(|line| {
            self.grid[line]
                .semantic_input
                .is_some_and(|input| !input.continuation && !input.command_complete)
        }) {
            return Err(CommandActionError::UnsafeInput);
        }
        let output = if output_start == next.0 {
            None
        } else {
            if !self.grid[next]
                .semantic_command_boundary
                .is_some_and(|boundary| {
                    boundary.result.id == handle.result_id
                        && boundary.source_prompt_id == prompt_id
                })
            {
                return Err(CommandActionError::Incomplete);
            }
            Some((
                Pos::new(Line(output_start), Column(0)),
                Pos::new(next - 1i32, self.grid.last_column()),
            ))
        };
        Ok(CommandRanges {
            prompt: Pos::new(source, Column(0)),
            output,
            input_last: Line(output_start - 1),
        })
    }

    fn action_text(
        &self,
        start: Pos,
        end: Pos,
        limit: usize,
    ) -> Result<String, CommandActionError> {
        let rows = (end.row.0 - start.row.0 + 1) as usize;
        if rows > MAX_ROWS
            || rows
                .checked_mul(self.grid.columns())
                .is_none_or(|n| n > MAX_CELLS)
        {
            return Err(CommandActionError::Limit);
        }
        for y in start.row.0..=end.row.0 {
            let from = if y == start.row.0 { start.col.0 } else { 0 };
            let to = if y == end.row.0 {
                end.col.0 + 1
            } else {
                self.grid.columns()
            };
            if self.grid[Line(y)].inner[from..to]
                .iter()
                .any(|cell| self.grid.style_of(cell).flags.contains(StyleFlags::HIDDEN))
            {
                return Err(CommandActionError::Hidden);
            }
        }
        self.bounds_to_string_bounded(start, end, limit)
            .map_err(|_| CommandActionError::Limit)
    }

    pub fn command_text(
        &self,
        handle: CommandHandle,
    ) -> Result<String, CommandActionError> {
        let ranges = self.command_ranges(handle)?;
        let first = (ranges.prompt.row.0..=ranges.input_last.0)
            .map(Line)
            .find_map(|line| {
                self.grid[line]
                    .semantic_input
                    .filter(|input| !input.continuation)
                    .map(|input| Pos::new(line, Column(input.column)))
            })
            .ok_or(CommandActionError::Unavailable)?;
        if first.col >= self.grid.columns() {
            return Err(CommandActionError::Incomplete);
        }
        // Without explicit continuation-input boundaries, hard line breaks could
        // contain a secondary prompt or other text. Never guess a shell command.
        if (first.row.0..ranges.input_last.0)
            .any(|y| !self.grid[Line(y)][self.grid.last_column()].wrapline())
        {
            return Err(CommandActionError::UnsafeInput);
        }
        self.action_text(
            first,
            Pos::new(ranges.input_last, self.grid.last_column()),
            MAX_COMMAND_BYTES,
        )
    }

    pub fn command_output(
        &self,
        handle: CommandHandle,
    ) -> Result<String, CommandActionError> {
        match self.command_ranges(handle)?.output {
            Some((start, end)) => self.action_text(start, end, MAX_OUTPUT_BYTES),
            None => Ok(String::new()),
        }
    }

    /// The exit status the shell reported for a command, when it did.
    pub fn command_exit_code(
        &self,
        handle: CommandHandle,
    ) -> Result<Option<i32>, CommandActionError> {
        let ranges = self.command_ranges(handle)?;
        Ok(self.grid[ranges.prompt.row]
            .semantic_command_result
            .and_then(|result| result.exit_code))
    }

    /// Whether an integrated shell is waiting at its own prompt, so no other
    /// program is reading what is typed.
    pub fn at_shell_prompt(&self) -> bool {
        self.active_semantic_prompt
            .as_ref()
            .is_some_and(|active| active.phase == ActivePromptPhase::Input)
    }

    pub fn command_text_for_reinsert(
        &self,
        handle: CommandHandle,
    ) -> Result<String, CommandActionError> {
        let text = self.command_text(handle)?;
        if text.is_empty() || text.chars().any(|c| c.is_control()
            || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
            return Err(CommandActionError::UnsafeInput);
        }
        self.empty_integrated_prompt()?;
        Ok(text)
    }

    fn empty_integrated_prompt(&self) -> Result<Option<u64>, CommandActionError> {
        let active = self
            .active_semantic_prompt
            .as_ref()
            .filter(|active| active.phase == ActivePromptPhase::Input)
            .ok_or(CommandActionError::Busy)?;
        let cursor = self.grid.cursor.pos;
        let row = &self.grid[cursor.row];
        let input = row
            .semantic_input
            .filter(|input| {
                !input.continuation
                    && input.column == cursor.col.0
                    && row.semantic_prompt_id == active.id
            })
            .ok_or(CommandActionError::Busy)?;
        if self.grid.cursor.should_wrap
            || row.inner[input.column..]
                .iter()
                .any(|cell| !matches!(cell.c(), ' ' | '\0'))
        {
            return Err(CommandActionError::Busy);
        }
        // A cursor at the start of the first input row does not prove that a
        // multiline editor is empty. Reject remaining owned continuation rows.
        if (cursor.row.0 + 1..=self.grid.bottommost_line().0)
            .map(Line)
            .any(|line| {
                let row = &self.grid[line];
                row.semantic_prompt == SemanticPrompt::PromptContinuation
                    && row.semantic_prompt_id == active.id
                    && (row.semantic_input.is_some() || !row.is_clear())
            })
        {
            return Err(CommandActionError::Busy);
        }
        Ok(active.id)
    }
}
