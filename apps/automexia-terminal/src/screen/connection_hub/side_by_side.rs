//! Opens the servers marked in the SSH picker side by side: a new tab with a
//! pane for each, and every server's command at its own pane's prompt.
//!
//! Nothing is run. Each command is put at a prompt the way the picker always
//! does it, and waits there for the person's Enter. When all of them wait, the
//! tab types into every pane, so one Enter starts them together. It does not
//! with a production server among them, or once the person has typed.
use std::time::{Duration, Instant};

use rio_backend::crosswords::pos::Pos;

use super::*;
use crate::automexia::connections::MarkedServer;
use crate::context::paste::PasteTarget;
use crate::event::PasteRequest;

/// A pane smaller than this, its footer included, is of no use for a shell.
const MIN_COLUMNS: usize = 30;
const MIN_LINES: usize = 6;
/// The size a pane is not better for being larger than.
const FULL_COLUMNS: usize = 80;
const FULL_LINES: usize = 24;

/// Not every shell says that it waits at its prompt. One that began a line and
/// then wrote nothing for this long is taken to.
const QUIET_PROMPT: Duration = Duration::from_secs(1);
/// After this the pane is left as it is.
const GIVE_UP: Duration = Duration::from_secs(30);
/// How often to look again, for shells that say nothing at their prompt.
const LOOK_AGAIN_MS: u64 = 250;

/// How many rows each column has, for `panes` panes in a tab of this many
/// cells, or nothing when they would be too small. The arrangement is the one
/// whose panes come closest to a full terminal, and the wider one of two.
fn columns_of_panes(panes: usize, columns: usize, lines: usize) -> Option<Vec<usize>> {
    let fit = |across: usize| {
        let down = panes.div_ceil(across);
        let (width, height) = (columns / across, lines / down);
        (width >= MIN_COLUMNS && height >= MIN_LINES)
            .then(|| width.min(FULL_COLUMNS) * height.min(FULL_LINES))
    };
    let across = (1..=panes)
        .filter_map(|across| fit(across).map(|score| (score, across)))
        .max()?
        .1;
    Some(
        (0..across)
            .map(|column| panes / across + usize::from(column < panes % across))
            .collect(),
    )
}

/// What a pane shows while its command waits to be put there.
#[derive(Clone, Copy, Debug, Default)]
struct PaneState {
    /// The shell says that it waits at its own prompt.
    at_prompt: bool,
    /// How long the line the cursor is on has stood as it is, when something is
    /// on it, as a prompt would be.
    quiet_line: Option<Duration>,
    /// A full-screen program or Vi mode takes the keys.
    owns_keyboard: bool,
    /// The person typed here first.
    typed_into: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Insert,
    Leave,
}

fn step(pane: PaneState, waited: Duration) -> Step {
    if pane.typed_into {
        return Step::Leave;
    }
    let quiet = pane.quiet_line.is_some_and(|quiet| quiet >= QUIET_PROMPT);
    if !pane.owns_keyboard && (pane.at_prompt || quiet) {
        // Also late, when the window was hidden and nobody could look.
        Step::Insert
    } else if waited >= GIVE_UP {
        Step::Leave
    } else {
        Step::Wait
    }
}

struct Waiting {
    route_id: usize,
    target: PasteTarget,
    command: String,
    /// Where the cursor was when the pane was last looked at, with the lines
    /// above it, and since when.
    cursor: Option<(Pos, usize, Instant)>,
}

/// One such tab until all its commands are at their prompts.
pub(in crate::screen) struct SideBySide {
    since: Instant,
    /// The panes whose command is not there yet.
    waiting: Vec<Waiting>,
    /// All its panes, when typing is to go to each of them in the end.
    together: Option<Vec<usize>>,
}

impl Screen<'_> {
    /// Open the marked servers in a new tab and close the picker.
    pub(super) fn open_marked_servers(&mut self) {
        let problem = match self.connection_hub.marked_servers() {
            Some(servers) => match self.arrange_marked(servers.len()) {
                Some(columns) => self.open_side_by_side(&servers, &columns),
                None => Some("connection-marks-no-room"),
            },
            // It said why itself.
            None => None,
        };
        if let Some(problem) = problem {
            self.connection_hub.report_marks(problem);
        }
        self.sync_connection_hub();
        self.mark_dirty();
    }

    fn arrange_marked(&self, servers: usize) -> Option<Vec<usize>> {
        let grid = self.context_manager.current_grid();
        let cell = self.context_manager.current().dimension.cell;
        let margin = grid.get_scaled_margin();
        let cells =
            |length: f32, cell: u32| (length.max(0.0) / cell.max(1) as f32) as usize;
        columns_of_panes(
            servers,
            cells(grid.width - margin.left - margin.right, cell.cell_width),
            cells(grid.height - margin.top - margin.bottom, cell.cell_height),
        )
    }

    /// Returns what went wrong when nothing was opened.
    fn open_side_by_side(
        &mut self,
        servers: &[MarkedServer],
        columns: &[usize],
    ) -> Option<&'static str> {
        if !self.create_tab_context() {
            return Some("connection-marks-not-opened");
        }
        let panes = self.open_panes(columns);
        let title = match servers {
            [only] => only.name.clone(),
            [first, rest @ ..] => format!("{} +{}", first.name, rest.len()),
            [] => String::new(),
        };
        self.context_manager.current_grid_mut().custom_title = Some(title);
        if panes.len() < servers.len() {
            let left_out: Vec<_> = servers[panes.len()..]
                .iter()
                .map(|server| server.name.as_str())
                .collect();
            let text = format!("No pane could be opened for {}", left_out.join(", "));
            let route_id = self.context_manager.current_route();
            self.renderer.session_footer.show_notice(route_id, text);
        }
        let production = servers.iter().any(|server| server.production);
        let complete = panes.len() == servers.len() && panes.len() > 1;
        let together = (complete && !production)
            .then(|| panes.iter().map(|(route_id, _)| *route_id).collect());
        if complete && production {
            let route_id = self.context_manager.current_route();
            self.renderer.session_footer.show_notice(
                route_id,
                "Production among these servers: press Enter in each pane".into(),
            );
        }
        self.side_by_side.push(SideBySide {
            since: Instant::now(),
            together,
            waiting: servers
                .iter()
                .zip(panes)
                .map(|(server, (route_id, target))| Waiting {
                    route_id,
                    target,
                    command: server.command.clone(),
                    cursor: None,
                })
                .collect(),
        });
        let route_id = self.context_manager.current_route();
        self.connection_hub.record_marked_use(now_ms(), || {
            self.context_manager.devops_refresh_completion(route_id)
        });
        let _ = self.connection_hub.close();
        self.renderer.command_palette.remember_menu_origin(None);
        self.renderer.connection_hub.set_presentation(None);
        None
    }

    /// Split the new tab's pane into columns and those into rows, all equal.
    /// The panes come row by row, as they are numbered and read, and the first
    /// has the focus.
    fn open_panes(&mut self, columns: &[usize]) -> Vec<(usize, PasteTarget)> {
        let pane = |screen: &Self| {
            let context = screen.context_manager.current();
            (context.route_id, context.paste_target())
        };
        let mut heads = vec![pane(self)];
        for _ in 1..columns.len() {
            let before = self.context_manager.current_grid_len();
            self.split_right();
            if self.context_manager.current_grid_len() == before {
                break;
            }
            heads.push(pane(self));
        }
        let mut panes = Vec::new();
        for (head, rows) in heads.into_iter().zip(columns) {
            self.context_manager
                .reveal_route(head.0, &mut self.sugarloaf);
            panes.push((0, head));
            for row in 1..*rows {
                let before = self.context_manager.current_grid_len();
                self.split_down();
                if self.context_manager.current_grid_len() == before {
                    break;
                }
                panes.push((row, pane(self)));
            }
        }
        // Keeps the columns in their order within a row.
        panes.sort_by_key(|(row, _)| *row);
        let panes: Vec<_> = panes.into_iter().map(|(_, pane)| pane).collect();
        if let Some((first, _)) = panes.first() {
            self.context_manager
                .reveal_route(*first, &mut self.sugarloaf);
        }
        self.equalize_splits();
        panes
    }

    /// Put each waiting command at its pane's prompt once that is there.
    pub(super) fn continue_side_by_side(&mut self) {
        for opening in std::mem::take(&mut self.side_by_side) {
            if let Some(opening) = self.continue_opening(opening) {
                self.side_by_side.push(opening);
            }
        }
    }

    /// Returns the tab when it is not finished yet.
    fn continue_opening(&mut self, mut opening: SideBySide) -> Option<SideBySide> {
        let waited = opening.since.elapsed();
        let mut waiting = Vec::with_capacity(opening.waiting.len());
        for mut pane in opening.waiting {
            let next = self
                .pane_state(&mut pane)
                .map_or(Step::Leave, |state| step(state, waited));
            let there = match next {
                Step::Wait => {
                    waiting.push(pane);
                    true
                }
                Step::Leave => false,
                Step::Insert => self.insert_into_pane(pane),
            };
            if !there {
                opening.together = None;
            }
        }
        opening.waiting = waiting;
        if !opening.waiting.is_empty() {
            self.context_manager.schedule_render_on_route(LOOK_AGAIN_MS);
            return Some(opening);
        }
        // Nothing comes back while another tab is in front.
        if self
            .type_into_all_of(opening.together.as_deref()?)
            .is_none()
        {
            return Some(opening);
        }
        self.mark_dirty();
        None
    }

    /// Returns whether the command is at the pane's prompt now.
    fn insert_into_pane(&mut self, pane: Waiting) -> bool {
        let Some(paste) = PasteRequest::reviewed_action_insert(&pane.command) else {
            return false;
        };
        let inserted = self
            .context_manager
            .deliver_paste_to_pane(pane.target, paste)
            .is_ok();
        if let Some(context) = self.context_manager.get_by_route_id(pane.route_id) {
            // The person has typed nothing here yet.
            context.received_input = false;
        }
        inserted
    }

    /// Type into every pane of the tab when nobody has typed in one of them.
    /// Returns nothing while the tab is not the one in front.
    fn type_into_all_of(&mut self, panes: &[usize]) -> Option<bool> {
        for route_id in panes {
            let untouched = self
                .context_manager
                .get_by_route_id(*route_id)
                .is_some_and(|context| !context.received_input);
            if !untouched {
                return Some(false);
            }
        }
        let front = self.context_manager.current_grid().route_ids();
        front
            .iter()
            .any(|route_id| panes.contains(route_id))
            .then(|| {
                // A pane the person added since is not one of the servers.
                front.iter().all(|route_id| panes.contains(route_id))
                    && self.context_manager.set_type_into_every_pane(true)
            })
    }

    /// Nothing when the pane is closed.
    fn pane_state(&mut self, pane: &mut Waiting) -> Option<PaneState> {
        let context = self
            .context_manager
            .get_by_route_id(pane.route_id)
            .filter(|context| pane.target.matches(context))?;
        let terminal = context.terminal.lock();
        let (at, above) = (terminal.grid.cursor.pos, terminal.history_size());
        let now = Instant::now();
        let since = match pane.cursor {
            Some((pos, lines, since)) if (pos, lines) == (at, above) => since,
            _ => now,
        };
        pane.cursor = Some((at, above, since));
        Some(PaneState {
            at_prompt: terminal.at_shell_prompt(),
            quiet_line: (at.col.0 > 0).then(|| now.duration_since(since)),
            owns_keyboard: terminal_owns_keyboard(terminal.mode()),
            typed_into: context.received_input,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_are_arranged_to_come_closest_to_a_full_terminal() {
        // A wide window holds two next to each other, a tall one stacks them.
        assert_eq!(columns_of_panes(1, 200, 50), Some(vec![1]));
        assert_eq!(columns_of_panes(2, 200, 50), Some(vec![1, 1]));
        assert_eq!(columns_of_panes(2, 90, 60), Some(vec![2]));
        assert_eq!(columns_of_panes(4, 170, 50), Some(vec![2, 2]));
        assert_eq!(columns_of_panes(5, 250, 50), Some(vec![2, 2, 1]));
        for panes in 1..=12 {
            let columns = columns_of_panes(panes, 400, 100).unwrap();
            assert_eq!(columns.iter().sum::<usize>(), panes);
            assert!(columns.iter().all(|rows| *rows > 0), "{columns:?}");
            assert!(columns[0] - columns[columns.len() - 1] <= 1, "{columns:?}");
        }
    }

    #[test]
    fn panes_too_small_to_use_are_refused() {
        assert_eq!(columns_of_panes(1, 29, 50), None);
        assert_eq!(columns_of_panes(1, 30, 6), Some(vec![1]));
        assert_eq!(columns_of_panes(12, 80, 24), None);
        assert_eq!(columns_of_panes(8, 80, 24), Some(vec![4, 4]));
    }

    #[test]
    fn a_command_goes_to_a_prompt_and_never_into_something_else() {
        let now = Duration::ZERO;
        let prompt = PaneState {
            at_prompt: true,
            quiet_line: Some(now),
            ..PaneState::default()
        };
        assert_eq!(step(prompt, now), Step::Insert);
        assert_eq!(step(prompt, GIVE_UP), Step::Insert);
        // Text a shell still writes as it starts is not a prompt, and neither
        // is an empty line, however long it stays.
        let starting = PaneState {
            at_prompt: false,
            ..prompt
        };
        assert_eq!(step(starting, GIVE_UP / 2), Step::Wait);
        let blank = PaneState {
            quiet_line: None,
            ..starting
        };
        assert_eq!(step(blank, GIVE_UP / 2), Step::Wait);
        assert_eq!(step(blank, GIVE_UP), Step::Leave);
        // A shell that says nothing about its prompt is known by its silence.
        let quiet = PaneState {
            quiet_line: Some(QUIET_PROMPT),
            ..starting
        };
        assert_eq!(step(quiet, now), Step::Insert);
        // The person's own text and a full-screen program are left alone.
        let typed = PaneState {
            typed_into: true,
            ..prompt
        };
        assert_eq!(step(typed, now), Step::Leave);
        let busy = PaneState {
            owns_keyboard: true,
            ..prompt
        };
        assert_eq!(step(busy, GIVE_UP / 2), Step::Wait);
        assert_eq!(step(busy, GIVE_UP), Step::Leave);
    }
}
