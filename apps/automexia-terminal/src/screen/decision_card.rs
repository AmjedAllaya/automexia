//! Input for the approval card: the mouse on the card, and the keyboard once
//! the person asks for it with the approvals shortcut. Nothing else reaches
//! the card, and while another overlay is open it takes no input at all.

use std::time::Instant;

use rio_backend::event::{EventListener, RioEvent};
use rio_window::event::{
    ElementState, KeyEvent, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
};
use rio_window::keyboard::{Key, NamedKey};
use rio_window::window::CursorIcon;

use super::Screen;
use crate::renderer::decision_card::{Chosen, Layout, WaitingCard};

impl Screen<'_> {
    /// Show these cards. Returns whether anything changed and whether a card
    /// that was not here before arrived.
    pub(crate) fn set_decision_cards(
        &mut self,
        waiting: Vec<WaitingCard>,
    ) -> (bool, bool) {
        let before: Vec<_> = self.renderer.decision_cards.keys();
        let changed = self
            .renderer
            .decision_cards
            .set_waiting(waiting, Instant::now());
        let arrived = self
            .renderer
            .decision_cards
            .keys()
            .iter()
            .any(|key| !before.contains(key));
        if changed {
            self.mark_dirty();
        }
        (changed, arrived)
    }

    /// Whether the card may be shown and take input: nothing else covers the
    /// window.
    pub(crate) fn decision_cards_usable(&self) -> bool {
        #[cfg(windows)]
        if self.wsl_setup.is_some() {
            return false;
        }
        !(self.paste_preview.is_some()
            || self.renderer.context_menu.is_open()
            || self.renderer.confirm_quit.is_active()
            || self.renderer.assistant.is_active()
            || self.renderer.compatibility_inspector.is_active()
            || self.renderer.connection_hub.is_active()
            || self.renderer.command_palette.is_enabled()
            // The tab picker holds the rename field, which takes typing.
            || self.renderer.island.as_ref().is_some_and(|island| island.is_color_picker_open())
            || self.settings_view.is_open()
            || self.table_view.is_open()
            || self.image_preview.is_visible())
    }

    fn decision_layout(&mut self) -> Option<Layout> {
        if !self.decision_cards_usable() {
            return None;
        }
        let top = self.context_manager.get_current_grid_scaled_margin().top;
        self.renderer.decision_layout(&mut self.sugarloaf, top)
    }

    /// Whether the pointer is over a shown card, which then owns it.
    pub(super) fn decision_card_covers_pointer(&mut self) -> bool {
        if self.renderer.decision_cards.is_empty() {
            return false;
        }
        let point = (self.mouse.x as f32, self.mouse.y as f32);
        self.decision_layout()
            .is_some_and(|layout| layout.hit(point).is_some())
    }

    /// The approvals shortcut: show the card and give it the keyboard.
    pub(crate) fn focus_decision_card(&mut self) {
        if !self.decision_cards_usable() {
            return;
        }
        if self.renderer.decision_cards.take_focus(Instant::now()) {
            self.cancel_terminal_composition();
            self.dismiss_suggestions(
                crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
            );
            self.mark_dirty();
        }
    }

    /// Whether the card has the keyboard. It loses it when an overlay covers
    /// the window.
    fn decision_card_has_keyboard(&mut self) -> bool {
        if self.renderer.decision_cards.focused().is_none() {
            return false;
        }
        if !self.decision_cards_usable() {
            self.renderer.decision_cards.blur();
            return false;
        }
        true
    }

    pub(super) fn handle_decision_card_key(&mut self, event: &KeyEvent) -> bool {
        if event.state == ElementState::Released {
            let chosen = self
                .renderer
                .decision_cards
                .release_key(event.physical_key, Instant::now());
            let ours = self.consume_overlay_key_release(event);
            if chosen != Chosen::Nothing {
                self.apply_decision(chosen);
            }
            return ours;
        }
        if !self.decision_card_has_keyboard() {
            return false;
        }
        if !self.overlay_key_releases.contains(&event.physical_key)
            && self.overlay_key_releases.len() < 512
        {
            self.overlay_key_releases.push(event.physical_key);
        }
        let shift = self.modifiers.state().shift_key();
        let layout = self.decision_layout();
        let (page, total) = layout
            .as_ref()
            .map_or((1, 1), |layout| (layout.page(), layout.total));
        let cards = &mut self.renderer.decision_cards;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) if !event.repeat => {
                cards.blur();
            }
            Key::Named(NamedKey::Enter) if !event.repeat => {
                cards.hold_enter(event.physical_key);
            }
            Key::Named(NamedKey::Tab) if !event.repeat => cards.move_focus(shift),
            Key::Named(NamedKey::ArrowLeft) if !event.repeat => cards.move_focus(true),
            Key::Named(NamedKey::ArrowRight) if !event.repeat => cards.move_focus(false),
            Key::Named(NamedKey::ArrowUp) => cards.scroll(-1, page, total),
            Key::Named(NamedKey::ArrowDown) => cards.scroll(1, page, total),
            Key::Named(NamedKey::PageUp) => cards.scroll(-(page as isize), page, total),
            Key::Named(NamedKey::PageDown) => cards.scroll(page as isize, page, total),
            // Everything else is swallowed: typing must not reach the terminal
            // while the person is answering.
            _ => return true,
        }
        self.mark_dirty();
        true
    }

    /// The mouse on the card, and the keyboard while it has it. Returns
    /// whether the event was for the card.
    pub(crate) fn handle_decision_card_window_event(
        &mut self,
        event: &WindowEvent,
    ) -> bool {
        match event {
            WindowEvent::Focused(focused) => {
                let changed = if *focused {
                    self.renderer.decision_cards.rearm(Instant::now());
                    false
                } else {
                    self.renderer.decision_cards.blur()
                };
                if changed {
                    self.mark_dirty();
                }
                false
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.handle_decision_card_key(event)
            }
            WindowEvent::Ime(_) => self.decision_card_has_keyboard(),
            _ if self.renderer.decision_cards.is_empty() => false,
            WindowEvent::Touch(touch) => self.decision_card_touch(*touch),
            WindowEvent::CursorMoved { position, .. } => {
                // A drag that began in the terminal stays the terminal's.
                if self.mouse.left_button_state == ElementState::Pressed {
                    return false;
                }
                let point = (position.x as f32, position.y as f32);
                let hit = self.decision_layout().and_then(|layout| layout.hit(point));
                let hovered = hit.flatten();
                if self.renderer.decision_cards.hovered != hovered {
                    self.renderer.decision_cards.hovered = hovered;
                    self.mark_dirty();
                }
                if hit.is_some() {
                    self.mouse.x = position.x;
                    self.mouse.y = position.y;
                    self.mouse.raw_y = position.y;
                    self.mouse.last_cell = None;
                }
                hit.is_some()
            }
            WindowEvent::CursorLeft { .. } => {
                if self.renderer.decision_cards.hovered.take().is_some() {
                    self.mark_dirty();
                }
                false
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.decision_card_button(*button, *state)
            }
            WindowEvent::MouseWheel { delta, .. } => self.decision_card_wheel(delta),
            _ => false,
        }
    }

    fn decision_card_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        let point = (self.mouse.x as f32, self.mouse.y as f32);
        let hit = self.decision_layout().and_then(|layout| layout.hit(point));
        if button != MouseButton::Left {
            return hit.is_some() && state == ElementState::Pressed;
        }
        if state == ElementState::Pressed {
            if self.mouse.left_button_state == ElementState::Pressed {
                return false;
            }
            // A click elsewhere is for what was clicked, typing included.
            if hit.is_none() && self.renderer.decision_cards.blur() {
                self.mark_dirty();
            }
            self.renderer.decision_cards.press(hit.flatten());
            if hit.is_some() {
                self.mouse.capture_left_for_overlay();
            }
            return hit.is_some();
        }
        let chosen = self
            .renderer
            .decision_cards
            .release(hit.flatten(), Instant::now());
        let ours = self.mouse.palette_consumes_button(button, state, false);
        if chosen != Chosen::Nothing {
            self.apply_decision(chosen);
        }
        ours || hit.is_some()
    }

    /// A finger on the card works as the left button does.
    fn decision_card_touch(&mut self, touch: Touch) -> bool {
        let point = (touch.location.x as f32, touch.location.y as f32);
        let hit = self.decision_layout().and_then(|layout| layout.hit(point));
        if touch.phase == TouchPhase::Started {
            if hit.is_none() {
                if self.renderer.decision_cards.blur() {
                    self.mark_dirty();
                }
                return false;
            }
            self.renderer.decision_cards.touch = Some(touch.id);
            self.renderer.decision_cards.press(hit.flatten());
            return true;
        }
        if self.renderer.decision_cards.touch != Some(touch.id) {
            return false;
        }
        match touch.phase {
            TouchPhase::Ended => {
                self.renderer.decision_cards.touch = None;
                let chosen = self
                    .renderer
                    .decision_cards
                    .release(hit.flatten(), Instant::now());
                if chosen != Chosen::Nothing {
                    self.apply_decision(chosen);
                }
            }
            TouchPhase::Cancelled => {
                self.renderer.decision_cards.touch = None;
                self.renderer.decision_cards.press(None);
            }
            TouchPhase::Started | TouchPhase::Moved => {}
        }
        true
    }

    /// The wheel over the card scrolls a long body.
    fn decision_card_wheel(&mut self, delta: &MouseScrollDelta) -> bool {
        let point = (self.mouse.x as f32, self.mouse.y as f32);
        let Some(layout) = self.decision_layout() else {
            return false;
        };
        if layout.hit(point).is_none() {
            return false;
        }
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => *y,
            MouseScrollDelta::PixelDelta(position) => {
                position.y as f32 / (self.sugarloaf.scale_factor() * 18.0)
            }
        };
        // Away from the person scrolls toward the start.
        let step = if lines > 0.0 {
            -(lines.ceil() as isize)
        } else {
            (-lines).ceil() as isize
        };
        self.renderer.decision_cards.scroll(
            step.clamp(-8, 8),
            layout.page(),
            layout.total,
        );
        self.mark_dirty();
        true
    }

    /// The pointer shape over the card.
    pub(crate) fn decision_cursor(&self) -> CursorIcon {
        if self.renderer.decision_cards.hovered.is_some() {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        }
    }

    fn apply_decision(&mut self, chosen: Chosen) {
        match chosen {
            Chosen::Nothing => return,
            Chosen::Redraw => {}
            Chosen::Answer {
                provider,
                card,
                answer,
            } => {
                let (events, window_id) = self.report_target.clone();
                EventListener::send_event(
                    &events,
                    RioEvent::DecisionAnswered {
                        provider,
                        card,
                        allow: answer
                            == automexia_extension_api::decision::DecisionAnswer::Allow,
                    },
                    window_id.into(),
                );
            }
            Chosen::ShowPane(route_id) => {
                self.context_manager
                    .reveal_route(route_id, &mut self.sugarloaf);
            }
        }
        self.mark_dirty();
    }

    pub(super) fn decision_card_accessibility(
        &mut self,
    ) -> Option<automexia_ui_model::accessibility::Surface> {
        let layout = self.decision_layout()?;
        let size = self.sugarloaf.window_size();
        let viewport =
            accesskit::Rect::new(0.0, 0.0, size.width as f64, size.height as f64);
        Some(layout.accessibility(&self.renderer.decision_cards, viewport))
    }
}
