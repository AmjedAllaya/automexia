//! Typing into every pane of a tab at once: which panes take part.
//!
//! One switch belongs to one tab. It says nothing about single panes, so a pane
//! added later takes part too. What is typed still starts in the focused pane;
//! the others get the same.

use super::{panel_focus_outline, BorderConfig, ContextGrid};
use crate::context::Context;
use rio_backend::crosswords::Mode;
use rio_backend::event::EventListener;
use rio_backend::sugarloaf::Rect;
use taffy::NodeId;

/// What one pane of the tab has to say while typing goes to every pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneTyping {
    /// It gets what is typed, together with this many panes in all.
    Gets { panes: usize },
    /// It is left out for now: another kind of screen, Vi mode, or an ended
    /// program.
    LeftOut,
}

impl PaneTyping {
    pub(crate) fn label(self) -> String {
        match self {
            Self::Gets { panes: 0 | 1 } => "TYPING HERE ONLY".into(),
            Self::Gets { panes } => format!("TYPING INTO {panes} PANES"),
            Self::LeftOut => "NOT TYPING HERE".into(),
        }
    }

    /// The same for a screen reader, which reads capitals letter by letter.
    pub(crate) fn spoken(self) -> String {
        match self {
            Self::Gets { panes: 0 | 1 } => "Typing into this pane only".into(),
            Self::Gets { panes } => format!("Typing into {panes} panes"),
            Self::LeftOut => "Not typing into this pane".into(),
        }
    }
}

/// The kind of screen a pane shows. Keys meant for an editor are commands at a
/// prompt, so typing stays with panes that show the same kind as the focused one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScreenKind {
    Prompt,
    FullScreen,
}

fn takes_typing<T: EventListener>(context: &Context<T>, vi: bool) -> bool {
    !vi && context.accepts_input()
}

/// From the last painted frame, without waiting for the terminal.
fn painted_kind<T: EventListener>(context: &Context<T>) -> Option<ScreenKind> {
    let content = &context.renderable_content;
    takes_typing(context, content.is_vi_mode).then_some(if content.is_full_screen {
        ScreenKind::FullScreen
    } else {
        ScreenKind::Prompt
    })
}

/// From the terminal itself, for a key that is about to be sent.
fn live_kind<T: EventListener>(context: &Context<T>) -> Option<(ScreenKind, Mode)> {
    let mode = context.terminal.lock().mode();
    takes_typing(context, mode.contains(Mode::VI)).then_some((
        if mode.contains(Mode::ALT_SCREEN) {
            ScreenKind::FullScreen
        } else {
            ScreenKind::Prompt
        },
        mode,
    ))
}

impl<T: EventListener> ContextGrid<T> {
    /// Whether this tab is set to type into every pane.
    #[inline]
    pub(crate) fn types_into_every_pane(&self) -> bool {
        self.every_pane
    }

    /// Returns whether it is on now. A tab with one pane has nowhere else to
    /// type, so there it stays off.
    pub(crate) fn set_type_into_every_pane(&mut self, on: bool) -> bool {
        self.every_pane = on && self.panel_count() > 1;
        self.every_pane
    }

    /// A tab that is down to one pane starts over: splitting it again later must
    /// not bring typing together back unasked.
    pub(super) fn settle_every_pane(&mut self) {
        self.every_pane &= self.panel_count() > 1;
    }

    /// The other panes that get what is typed in the focused one, each with its
    /// own terminal mode, since the same key can be different bytes in each.
    pub(crate) fn typing_receivers(&self) -> Vec<(usize, Mode)> {
        // Only the focused pane is on screen while it is zoomed.
        if !self.every_pane || self.zoomed.is_some() {
            return Vec::new();
        }
        let Some((kind, _)) = self
            .inner
            .get(&self.current)
            .and_then(|item| live_kind(&item.val))
        else {
            return Vec::new();
        };
        self.inner
            .iter()
            .filter(|(key, _)| **key != self.current)
            .filter_map(|(_, item)| {
                let (other, mode) = live_kind(&item.val)?;
                (other == kind).then_some((item.val.route_id, mode))
            })
            .collect()
    }

    /// What to show in a pane, or nothing while typing stays in one pane.
    pub(crate) fn pane_typing(&self, key: &NodeId) -> Option<PaneTyping> {
        if !self.every_pane {
            return None;
        }
        let gets = |key: &NodeId| {
            let kind = |key| self.inner.get(key).and_then(|item| painted_kind(&item.val));
            let typed = kind(&self.current);
            typed.is_some()
                && kind(key) == typed
                && (self.zoomed.is_none() || *key == self.current)
        };
        Some(if gets(key) {
            PaneTyping::Gets {
                panes: self.inner.keys().filter(|key| gets(key)).count(),
            }
        } else {
            PaneTyping::LeftOut
        })
    }

    /// An outline for each of the other panes that get what is typed. The
    /// focused pane keeps its own.
    pub(crate) fn typing_outlines(&self, color: [f32; 4]) -> Vec<Rect> {
        if !self.every_pane || self.zoomed.is_some() {
            return Vec::new();
        }
        let config = BorderConfig {
            color,
            ..self.active_border_config
        };
        self.inner
            .iter()
            .filter(|(key, _)| {
                **key != self.current
                    && matches!(self.pane_typing(key), Some(PaneTyping::Gets { .. }))
            })
            .flat_map(|(_, item)| panel_focus_outline(item.layout_rect, config))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::create_dead_context;
    use crate::event::VoidListener;
    use crate::layout::ContextDimension;
    use rio_backend::event::WindowId;

    fn pane(route_id: usize) -> Context<VoidListener> {
        create_dead_context(
            VoidListener {},
            WindowId::from(7),
            route_id,
            route_id,
            ContextDimension::default(),
        )
    }

    /// One tab with panes 1 to `count`, the last one focused.
    fn tab(count: usize) -> ContextGrid<VoidListener> {
        let mut grid = ContextGrid::new(
            pane(1),
            rio_backend::config::layout::Margin::all(0.0),
            [0.8; 4],
            [0.0, 1.0, 1.0, 1.0],
            rio_backend::config::layout::Panel::default(),
        );
        for route_id in 2..=count {
            assert!(grid.split_right_core(pane(route_id)));
        }
        grid
    }

    fn receivers(grid: &ContextGrid<VoidListener>) -> Vec<usize> {
        let mut routes: Vec<_> = grid
            .typing_receivers()
            .into_iter()
            .map(|(route_id, _)| route_id)
            .collect();
        routes.sort_unstable();
        routes
    }

    /// What the painted frame knows, as the renderer would record it.
    fn paint(grid: &mut ContextGrid<VoidListener>) {
        for item in grid.inner.values_mut() {
            let mode = item.val.terminal.lock().mode();
            item.val.renderable_content.snapshot_mode(mode);
        }
    }

    fn typing_in(grid: &mut ContextGrid<VoidListener>, route_id: usize) -> PaneTyping {
        paint(grid);
        let (key, _) = grid
            .inner
            .iter()
            .find(|(_, item)| item.val.route_id == route_id)
            .expect("a pane of the tab");
        grid.pane_typing(key).expect("typing into every pane is on")
    }

    #[test]
    fn typing_reaches_the_other_panes_only_while_it_is_on() {
        let mut grid = tab(3);
        assert!(receivers(&grid).is_empty());
        assert_eq!(grid.pane_typing(&grid.current), None);
        assert!(grid.typing_outlines([1.0; 4]).is_empty());

        assert!(grid.set_type_into_every_pane(true));
        assert_eq!(receivers(&grid), [1, 2], "not the focused pane again");
        assert_eq!(typing_in(&mut grid, 1), PaneTyping::Gets { panes: 3 });
        assert_eq!(typing_in(&mut grid, 3).label(), "TYPING INTO 3 PANES");
        // Four sides for each of the two others; the focused one has its own.
        assert_eq!(grid.typing_outlines([1.0; 4]).len(), 8);

        assert!(grid.split_right_core(pane(4)));
        assert_eq!(receivers(&grid), [1, 2, 3], "a pane added later takes part");

        assert!(!grid.set_type_into_every_pane(false));
        assert!(receivers(&grid).is_empty());
    }

    #[test]
    fn a_tab_with_one_pane_never_starts_and_never_comes_back_unasked() {
        let mut grid = tab(1);
        assert!(!grid.set_type_into_every_pane(true));

        assert!(grid.split_right_core(pane(2)));
        assert!(grid.set_type_into_every_pane(true));
        assert!(grid.remove_current_core().is_some());
        assert!(!grid.types_into_every_pane());
        assert!(grid.split_right_core(pane(3)));
        assert!(receivers(&grid).is_empty());
    }

    #[test]
    fn keys_for_a_full_screen_program_never_reach_a_prompt() {
        let mut grid = tab(3);
        assert!(grid.set_type_into_every_pane(true));
        let item = |grid: &ContextGrid<VoidListener>, route_id: usize| {
            let item = grid.inner.values().find(|i| i.val.route_id == route_id);
            item.expect("a pane").val.terminal.clone()
        };
        item(&grid, 3).lock().swap_alt();
        assert!(receivers(&grid).is_empty());
        assert_eq!(typing_in(&mut grid, 3).label(), "TYPING HERE ONLY");
        assert_eq!(typing_in(&mut grid, 1), PaneTyping::LeftOut);

        item(&grid, 1).lock().swap_alt();
        assert_eq!(receivers(&grid), [1], "the same kind of screen takes part");
        assert_eq!(typing_in(&mut grid, 2), PaneTyping::LeftOut);

        item(&grid, 3).lock().swap_alt();
        assert_eq!(receivers(&grid), [2], "and prompts stay with prompts");
    }

    #[test]
    fn panes_that_cannot_take_typing_are_left_out() {
        let mut grid = tab(3);
        assert!(grid.set_type_into_every_pane(true));
        for item in grid.inner.values_mut() {
            match item.val.route_id {
                1 => item.val.held = true,
                2 => item.val.terminal.lock().toggle_vi_mode(),
                _ => {}
            }
        }
        assert!(receivers(&grid).is_empty());
        assert_eq!(typing_in(&mut grid, 1), PaneTyping::LeftOut);
        assert_eq!(typing_in(&mut grid, 2), PaneTyping::LeftOut);

        // Vi mode in the focused pane moves its own cursor; nothing is typed.
        grid.current_mut().terminal.lock().toggle_vi_mode();
        assert_eq!(typing_in(&mut grid, 3), PaneTyping::LeftOut);
    }

    #[test]
    fn a_zoomed_pane_is_typed_into_alone() {
        let mut grid = tab(2);
        assert!(grid.set_type_into_every_pane(true));
        assert!(grid.begin_split_zoom());
        assert!(receivers(&grid).is_empty());
        assert!(grid.typing_outlines([1.0; 4]).is_empty());
        assert_eq!(typing_in(&mut grid, 2).label(), "TYPING HERE ONLY");
        grid.restore_zoom_styles();
        assert_eq!(receivers(&grid), [1]);
    }

    #[test]
    fn a_reopened_tab_types_into_its_focused_pane() {
        let mut grid = tab(2);
        assert!(grid.set_type_into_every_pane(true));
        assert!(grid.prepare_restore(
            800.0,
            600.0,
            1.0,
            rio_backend::config::layout::Margin::all(0.0)
        ));
        assert!(!grid.types_into_every_pane());
    }
}
