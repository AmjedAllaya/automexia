//! Alerts for panes nobody is looking at: the marker on their tab and, while
//! the window is unfocused, a desktop notification and the window's attention
//! request (a flashing taskbar button or a bouncing dock icon).

use super::*;
use crate::context::attention::{command_announcement, Unseen};
use rio_backend::config::notifications::admits_output_notification;
use rio_backend::event::WindowId as RouteId;
use rio_window::window::UserAttentionType;

fn ask_for_attention(window: &crate::router::Route) {
    window
        .window
        .winit_window
        .request_user_attention(Some(UserAttentionType::Informational));
}

impl Application<'_> {
    pub(super) fn bell_in_pane(&mut self, window_id: RouteId, route_id: usize) {
        let Some(route) = self.router.routes.get_mut(&window_id) else {
            return;
        };
        let context_manager = &mut route.window.screen.context_manager;
        if !context_manager.note_unseen(route_id, Unseen::Bell) {
            return;
        }
        route.request_overlay_redraw();
        // A bell is output, so it follows the same choice as other output.
        let focused = Some(route.window.is_focused);
        if admits_output_notification(&self.config.notifications, focused) {
            ask_for_attention(route);
        }
    }

    pub(super) fn command_finished_in_pane(
        &mut self,
        window_id: RouteId,
        route_id: usize,
        elapsed_ms: u64,
        exit_code: Option<i32>,
    ) {
        if !self.config.notifications.alerts_for_command(elapsed_ms) {
            return;
        }
        let Some(route) = self.router.routes.get_mut(&window_id) else {
            return;
        };
        let (unseen, title, body) = command_announcement(elapsed_ms, exit_code);
        let context_manager = &mut route.window.screen.context_manager;
        if !context_manager.note_unseen(route_id, unseen) {
            return;
        }
        route.request_overlay_redraw();
        if !route.window.is_focused {
            ask_for_attention(route);
            self.handle_desktop_notification(&title, &body);
        }
    }

    pub(super) fn program_status_in_pane(&mut self, window_id: RouteId, route_id: usize) {
        let Some(route) = self.router.routes.get_mut(&window_id) else {
            return;
        };
        let context_manager = &mut route.window.screen.context_manager;
        let changed = context_manager.refresh_program_status(route_id);
        let announcement = context_manager.take_program_announcement(route_id);
        if changed {
            route.request_overlay_redraw();
        }
        let Some((title, body)) = announcement else {
            return;
        };
        let focused = Some(route.window.is_focused);
        if admits_output_notification(&self.config.notifications, focused) {
            ask_for_attention(route);
            self.handle_desktop_notification(&title, &body);
        }
    }
}
