//! Taking the draft color from the terminal. The editor steps aside, a click
//! names a place and the host answers with the color shown there.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::settings_view) struct TerminalPick {
    /// A click the host has not read yet, in logical pixels.
    click: Option<(f32, f32)>,
    /// The last click found no color.
    pub(in crate::settings_view) missed: bool,
}

impl SettingsView {
    /// Whether the color editor is waiting for a click on the terminal.
    pub(crate) fn picking_from_terminal(&self) -> bool {
        self.color_editor
            .as_ref()
            .is_some_and(|editor| editor.pick.is_some())
    }

    pub(super) fn start_terminal_pick(&mut self) {
        let Some(editor) = self
            .color_editor
            .as_mut()
            .filter(|editor| editor.text_limits.is_none() && !editor.composing)
        else {
            return;
        };
        editor.pick = Some(TerminalPick::default());
        self.preedit.clear();
        self.pressed = None;
        self.touch = None;
        self.color_drag = None;
        self.layout_dirty = true;
    }

    /// Back to the editor with the draft as it was.
    pub(in crate::settings_view) fn cancel_terminal_pick(&mut self) {
        if let Some(editor) = &mut self.color_editor {
            editor.pick = None;
            editor.focus = ColorFocus::Pick;
        }
        self.layout_dirty = true;
    }

    /// The click the host should find a color for.
    pub(crate) fn take_color_pick(&mut self) -> Option<(f32, f32)> {
        self.color_editor.as_mut()?.pick.as_mut()?.click.take()
    }

    /// Takes the color found at the click as the draft, or keeps picking when
    /// there was none. A translucent draft keeps its opacity.
    pub(crate) fn finish_color_pick(&mut self, found: Option<[u8; 3]>) {
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        let Some(pick) = &mut editor.pick else {
            return;
        };
        self.layout_dirty = true;
        let Some([red, green, blue]) = found else {
            pick.missed = true;
            return;
        };
        editor.pick = None;
        editor.focus = ColorFocus::Apply;
        let color = super::input::swatch_value([red, green, blue, u8::MAX], editor);
        self.set_draft_color(color);
    }

    /// While picking, the pointer and the wheel act on the terminal.
    pub(in crate::settings_view) fn terminal_pick_event(
        &mut self,
        event: &WindowEvent,
        modifiers: ModifiersState,
        scale: f64,
        result: &mut EventResult,
    ) {
        match event {
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                if event.state == ElementState::Pressed && !is_synthetic {
                    self.key(
                        &event.logical_key,
                        event.text.as_deref(),
                        modifiers,
                        event.repeat,
                    );
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let point = ((position.x / scale) as f32, (position.y / scale) as f32);
                self.pointer =
                    (point.0.is_finite() && point.1.is_finite()).then_some(point);
            }
            WindowEvent::CursorLeft { .. } => self.pointer = None,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => self.pick_at(self.pointer),
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Released,
                ..
            } => self.cancel_terminal_pick(),
            WindowEvent::MouseInput { .. } | WindowEvent::Ime(_) => {}
            WindowEvent::Touch(touch) => {
                if touch.phase == TouchPhase::Ended {
                    let x = (touch.location.x / scale) as f32;
                    let y = (touch.location.y / scale) as f32;
                    self.pick_at((x.is_finite() && y.is_finite()).then_some((x, y)));
                }
            }
            // The wheel scrolls the terminal so another color can be found.
            _ => {
                result.consumed = false;
                result.redraw = false;
            }
        }
        result.closed = !self.is_open();
    }

    fn pick_at(&mut self, point: Option<(f32, f32)>) {
        // The hint is not terminal content.
        let hint = self.color_geometry.card;
        if let Some(pick) = self
            .color_editor
            .as_mut()
            .and_then(|editor| editor.pick.as_mut())
        {
            pick.click = point.filter(|&(x, y)| !hint.contains(x, y));
        }
    }
}
