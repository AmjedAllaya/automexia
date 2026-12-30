//! Shows where the link under the pointer goes. A hyperlink can print any text,
//! so its address shows as soon as the pointer rests on it. Other links show
//! theirs while the keys that highlight them are held.

use super::Screen;
use crate::hints::address::{self, LinkAddress};
use crate::renderer::ui_theme::UiTheme;
use rio_backend::config::hints::{HintAction, HintInternalAction};
use rio_backend::crosswords::grid::Dimensions;
use rio_backend::crosswords::pos::Pos;
use rio_window::event::ElementState;
use rio_window::keyboard::ModifiersState;

/// Where the pointer was when the link under it was last looked up.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Probe {
    route_id: usize,
    cell: Pos,
    modifiers: ModifiersState,
}

#[derive(Default)]
pub(super) struct LinkHover {
    probe: Option<Probe>,
    shown: Option<LinkAddress>,
}

/// Whether activating a rule's match goes to it.
fn goes_somewhere(action: &HintAction) -> bool {
    matches!(
        action,
        HintAction::Action {
            action: HintInternalAction::Open
        } | HintAction::Command { .. }
    )
}

impl Screen<'_> {
    /// Look again when the pointer reached another cell or the keys changed.
    /// Says whether what is shown changed.
    pub fn update_link_hover(&mut self) -> bool {
        let probe = self.link_probe();
        if probe == self.link_hover.probe {
            return false;
        }
        self.link_hover.probe = probe;
        let shown = probe.and_then(|_| self.link_at_pointer());
        if shown == self.link_hover.shown {
            return false;
        }
        self.link_hover.shown = shown;
        self.mark_dirty();
        true
    }

    /// Forget the link, for a pointer that left the window.
    pub fn clear_link_hover(&mut self) -> bool {
        self.link_hover.probe = None;
        let was_shown = self.link_hover.shown.take().is_some();
        if was_shown {
            self.mark_dirty();
        }
        was_shown
    }

    /// `None` while there is no terminal text under the pointer to ask about.
    fn link_probe(&mut self) -> Option<Probe> {
        let pointer = &self.mouse;
        let dragging = [
            pointer.left_button_state,
            pointer.middle_button_state,
            pointer.right_button_state,
        ]
        .contains(&ElementState::Pressed);
        // What keeps an approval card off the window keeps this off it too.
        if dragging
            || self.hint_state.is_active()
            || self.search_active()
            || !self.contains_point(pointer.x, pointer.y)
            || !self.decision_cards_usable()
            || self.decision_card_covers_pointer()
        {
            return None;
        }
        Some(Probe {
            route_id: self.context_manager.current().route_id,
            cell: self.mouse_position(0),
            modifiers: self.modifiers.state(),
        })
    }

    fn link_at_pointer(&self) -> Option<LinkAddress> {
        let terminal = self.context_manager.current().terminal.lock();
        let point = self.mouse_position(terminal.display_offset());
        if point.row < terminal.grid.topmost_line()
            || point.row > terminal.grid.bottommost_line()
            || point.col.0 >= terminal.grid.columns()
        {
            return None;
        }
        // A rule whose keys are held highlights its match: name that target.
        if let Some(found) =
            self.find_hint_at_point(&terminal, point, self.modifiers.state())
        {
            if !goes_somewhere(&found.hint.action) {
                return None;
            }
            let refused = matches!(found.hint.action, HintAction::Action { .. })
                && !crate::hints::safe_open_target(&found.text);
            return Some(LinkAddress::new(
                &found.text,
                refused.then(|| address::UNSAFE_NOTE.to_owned()),
            ));
        }
        // A hyperlink's address is not on screen, so it needs no key.
        let rule = self.hints_config.iter().find(|rule| {
            rule.hyperlinks && rule.mouse.enabled && goes_somewhere(&rule.action)
        })?;
        let link = terminal.cell_hyperlink(point.row, point.col)?;
        let note = if crate::hints::safe_open_target(link.uri()) {
            address::click_label(
                &rule.mouse.mods,
                crate::bindings::registry::platform_family(),
            )
        } else {
            address::UNSAFE_NOTE.to_owned()
        };
        Some(LinkAddress::new(link.uri(), Some(note)))
    }

    pub(super) fn draw_link_address(&mut self, theme: UiTheme) {
        if self.link_hover.shown.is_none() {
            return;
        }
        // Output can move under a resting pointer, so ask again for each frame.
        self.link_hover.probe = self.link_probe();
        self.link_hover.shown =
            self.link_hover.probe.and_then(|_| self.link_at_pointer());
        let Some(shown) = &self.link_hover.shown else {
            return;
        };
        let grid = self.context_manager.current_grid();
        let (context, margin) = grid.current_context_with_computed_dimension();
        let cell = context.dimension.cell;
        let scale = self.sugarloaf.scale_factor().max(0.1);
        let pane = [
            margin.left / scale,
            margin.top / scale,
            context.dimension.columns as f32 * cell.cell_width as f32 / scale,
            context.dimension.lines as f32 * cell.cell_height as f32 / scale,
        ];
        let pointer_y = self.mouse.y as f32 / scale;
        address::draw(&mut self.sugarloaf, shown, pane, pointer_y, theme);
    }
}
