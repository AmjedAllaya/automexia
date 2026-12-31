//! The pointer in the list of tabs down the left side.

use super::Screen;
use crate::context::activity::CloseRequest;
use crate::renderer::tab_sidebar::Target;
use rio_backend::clipboard::Clipboard;

impl Screen<'_> {
    /// Width of the list in logical pixels; zero when the tabs are on top.
    pub(super) fn tab_list_width(&self) -> f32 {
        let width = self.sugarloaf.window_size().width;
        let scale = self.sugarloaf.scale_factor();
        self.renderer
            .island
            .as_ref()
            .map_or(0.0, |island| island.sidebar_width(width, scale))
    }

    /// The pointer in logical pixels.
    fn logical_pointer(&self) -> (f32, f32) {
        let scale = self.sugarloaf.scale_factor().max(f32::EPSILON);
        (self.mouse.x as f32 / scale, self.mouse.y as f32 / scale)
    }

    /// Whether the pointer is over the list of tabs.
    pub(crate) fn over_tab_sidebar(&self) -> bool {
        let (x, y) = self.logical_pointer();
        self.renderer
            .island
            .as_ref()
            .is_some_and(|island| island.sidebar.contains(x, y))
    }

    /// Highlight what is under the pointer. True when that changed.
    pub(crate) fn update_tab_sidebar_hover(&mut self) -> bool {
        let point = self.over_tab_sidebar().then(|| self.logical_pointer());
        self.set_tab_sidebar_hover(point)
    }

    /// The pointer left the window.
    pub(crate) fn clear_tab_sidebar_hover(&mut self) -> bool {
        self.set_tab_sidebar_hover(None)
    }

    fn set_tab_sidebar_hover(&mut self, point: Option<(f32, f32)>) -> bool {
        let changed = self
            .renderer
            .island
            .as_mut()
            .is_some_and(|island| island.sidebar.set_hover(point));
        if changed {
            self.mark_dirty();
        }
        changed
    }

    /// Scroll the list by a wheel distance in logical pixels.
    pub(crate) fn scroll_tab_sidebar(&mut self, distance: f32) -> bool {
        let moved = self
            .renderer
            .island
            .as_mut()
            .is_some_and(|island| island.sidebar.scroll_by(distance));
        if moved {
            self.update_tab_sidebar_hover();
            self.mark_dirty();
        }
        moved
    }

    /// A click in the list. Right-click and Control-click open the tab's menu,
    /// as on the tabs across the top.
    pub(super) fn click_tab_sidebar(
        &mut self,
        clipboard: &mut Clipboard,
        is_right_click: bool,
    ) {
        let (x, y) = self.logical_pointer();
        let target = self
            .renderer
            .island
            .as_ref()
            .and_then(|island| island.sidebar.target_at(x, y));
        let menu = is_right_click || self.modifiers.state().control_key();
        match target {
            Some(Target::Tab(tab) | Target::CloseTab(tab)) if menu => {
                if let Some(island) = self.renderer.island.as_mut() {
                    island.toggle_color_picker(tab, &mut self.context_manager);
                }
            }
            Some(Target::Tab(tab)) => self.select_tab_from_list(clipboard, tab),
            Some(Target::CloseTab(tab)) => {
                // The rows below move up, so the second press of a
                // double-click must not close the next tab too.
                if self.is_close_press_tail(x) {
                    return;
                }
                self.last_close_press = Some((std::time::Instant::now(), x));
                self.select_tab_from_list(clipboard, tab);
                self.stop_hint_mode_if_active();
                // Asks first when something in the tab is still running.
                self.request_close(CloseRequest::WindowTab, clipboard);
            }
            Some(Target::Pane(route_id)) if !menu => {
                self.stop_hint_mode_if_active();
                self.cancel_search(clipboard);
                self.clear_selection();
                self.show_pane(route_id);
            }
            Some(Target::Pane(_)) | None => {
                if let Some(island) = self.renderer.island.as_mut() {
                    island.close_color_picker(&mut self.context_manager);
                }
            }
        }
        self.mark_dirty();
    }

    fn select_tab_from_list(&mut self, clipboard: &mut Clipboard, tab: usize) {
        if let Some(island) = self.renderer.island.as_mut() {
            island.close_color_picker(&mut self.context_manager);
        }
        let old = self.context_manager.current_index();
        if tab == old || tab >= self.context_manager.len() {
            return;
        }
        self.stop_hint_mode_if_active();
        self.cancel_search(clipboard);
        self.clear_selection();
        self.context_manager.set_current(tab);
        let new = self.context_manager.current_index();
        self.context_manager
            .switch_context_visibility(&mut self.sugarloaf, old, new);
        self.resize_top_or_bottom_line();
    }
}
