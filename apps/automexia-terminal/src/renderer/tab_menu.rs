//! Geometry and one-click choices of the tab menu. Pure, so painting and hit
//! testing cannot disagree.
use rio_window::keyboard::{KeyCode, ModifiersState, PhysicalKey};

/// Colors for the number keys 1 to 8. Key 0 goes back to the theme.
const COLORS: [[u8; 3]; 8] = [
    [0xC4, 0x7C, 0x80],
    [0xFF, 0x99, 0x66],
    [0xC5, 0xB2, 0x85],
    [0x95, 0xB2, 0x84],
    [0x7F, 0xAF, 0xAC],
    [0x82, 0xA0, 0xC2],
    [0xAF, 0x93, 0xBE],
    [0xF8, 0x7F, 0xB2],
];
/// "No color" and the eight colors.
pub(crate) const CHOICES: usize = COLORS.len() + 1;

pub(crate) const PADDING: f32 = 10.0;
/// Each chip is a 24 by 24 target.
pub(crate) const CHIP_SIZE: f32 = 24.0;
pub(crate) const CHIP_DOT: f32 = 18.0;
const CHIP_GAP: f32 = 4.0;
const LABEL_HEIGHT: f32 = 18.0;
const DIGIT_HEIGHT: f32 = 14.0;
const MORE_GAP: f32 = 4.0;
pub(crate) const MORE_HEIGHT: f32 = 24.0;
const INPUT_GAP: f32 = 8.0;
pub(crate) const INPUT_HEIGHT: f32 = 32.0;
const FOOTER_HEIGHT: f32 = 20.0;
const MIN_WIDTH: f32 = 224.0;
/// Wide enough for every chip on one line.
const MAX_WIDTH: f32 =
    2.0 * PADDING + CHOICES as f32 * CHIP_SIZE + (CHOICES as f32 - 1.0) * CHIP_GAP;

/// What a choice does to the tab color; `Some(None)` removes it.
pub(crate) fn choice_color(choice: usize) -> Option<Option<[f32; 4]>> {
    if choice == 0 {
        return Some(None);
    }
    let [red, green, blue] = *COLORS.get(choice - 1)?;
    Some(Some(
        [red, green, blue, u8::MAX].map(|value| f32::from(value) / 255.0),
    ))
}

/// Whether the tab already shows this choice.
pub(crate) fn is_current(choice: usize, current: Option<[f32; 4]>) -> bool {
    let bytes = |color: [f32; 4]| color.map(|value| (value * 255.0).round() as i32);
    match (choice_color(choice), current) {
        (Some(None), None) => true,
        (Some(Some(color)), Some(current)) => bytes(color) == bytes(current),
        _ => false,
    }
}

/// The choice a number key asks for: Command on macOS, else Alt. Ctrl with Alt
/// is AltGr typing and stays text. The physical top row works on every layout.
pub(crate) fn choice_for_key(
    key: &PhysicalKey,
    modifiers: ModifiersState,
) -> Option<usize> {
    let held = if matches!(
        crate::bindings::registry::platform_family(),
        automexia_keybindings::PlatformFamily::Macos
    ) {
        modifiers.super_key()
    } else {
        modifiers.alt_key() && !modifiers.control_key()
    };
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    let choice = match code {
        KeyCode::Digit0 => 0,
        KeyCode::Digit1 => 1,
        KeyCode::Digit2 => 2,
        KeyCode::Digit3 => 3,
        KeyCode::Digit4 => 4,
        KeyCode::Digit5 => 5,
        KeyCode::Digit6 => 6,
        KeyCode::Digit7 => 7,
        KeyCode::Digit8 => 8,
        _ => return None,
    };
    held.then_some(choice)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabMenuTarget {
    Color(usize),
    More,
}

/// The menu under one tab, in logical pixels. Rectangles are `[x, y, w, h]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabMenuLayout {
    pub bounds: [f32; 4],
    per_row: usize,
}

impl TabMenuLayout {
    pub(crate) fn new(
        tab_x: f32,
        tab_width: f32,
        header_height: f32,
        logical_width: f32,
    ) -> Self {
        let width = logical_width.clamp(MIN_WIDTH, MAX_WIDTH);
        let x = (tab_x + (tab_width - width) / 2.0)
            .clamp(0.0, (logical_width - width).max(0.0));
        // Narrow windows wrap the chips instead of shrinking their targets.
        let per_row = (((width - 2.0 * PADDING + CHIP_GAP) / (CHIP_SIZE + CHIP_GAP))
            as usize)
            .clamp(1, CHOICES);
        let rows = CHOICES.div_ceil(per_row);
        let height = PADDING * 2.0
            + LABEL_HEIGHT
            + rows as f32 * (CHIP_SIZE + DIGIT_HEIGHT)
            + MORE_GAP
            + MORE_HEIGHT
            + INPUT_GAP
            + INPUT_HEIGHT
            + FOOTER_HEIGHT;
        Self {
            bounds: [x, header_height, width, height],
            per_row,
        }
    }

    /// A menu that cannot be seen whole would be an invisible input trap.
    pub(crate) fn fits(
        logical_width: f32,
        logical_height: f32,
        header_height: f32,
    ) -> bool {
        let [_, y, width, height] =
            Self::new(0.0, 0.0, header_height, logical_width).bounds;
        logical_width >= width && logical_height >= y + height + 8.0
    }

    /// Whether the footer has room for every hint.
    pub(crate) fn roomy(&self) -> bool {
        self.bounds[2] >= MAX_WIDTH
    }

    fn content_width(&self) -> f32 {
        self.bounds[2] - 2.0 * PADDING
    }

    pub(crate) fn heading(&self) -> (f32, f32) {
        (self.bounds[0] + PADDING, self.bounds[1] + PADDING)
    }

    pub(crate) fn chip(&self, choice: usize) -> [f32; 4] {
        let (x, y) = self.heading();
        let (row, column) = (choice / self.per_row, choice % self.per_row);
        [
            x + column as f32 * (CHIP_SIZE + CHIP_GAP),
            y + LABEL_HEIGHT + row as f32 * (CHIP_SIZE + DIGIT_HEIGHT),
            CHIP_SIZE,
            CHIP_SIZE,
        ]
    }

    pub(crate) fn more(&self) -> [f32; 4] {
        let [_, last, _, _] = self.chip(CHOICES - 1);
        [
            self.bounds[0] + PADDING,
            last + CHIP_SIZE + DIGIT_HEIGHT + MORE_GAP,
            self.content_width(),
            MORE_HEIGHT,
        ]
    }

    pub(crate) fn input(&self) -> [f32; 4] {
        let [x, y, width, height] = self.more();
        [x, y + height + INPUT_GAP, width, INPUT_HEIGHT]
    }

    pub(crate) fn target_at(&self, x: f32, y: f32) -> Option<TabMenuTarget> {
        let inside = |[left, top, width, height]: [f32; 4]| {
            x >= left && x <= left + width && y >= top && y <= top + height
        };
        (0..CHOICES)
            .find(|&choice| inside(self.chip(choice)))
            .map(TabMenuTarget::Color)
            .or_else(|| inside(self.more()).then_some(TabMenuTarget::More))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_targets_keep_their_size_inside_the_surface_at_every_width() {
        for logical_width in [224.0, 240.0, 267.0, 268.0, 1200.0] {
            for tab_x in [0.0, 500.0, 5000.0] {
                let layout = TabMenuLayout::new(tab_x, 160.0, 48.0, logical_width);
                let [left, top, width, height] = layout.bounds;
                assert!((MIN_WIDTH..=MAX_WIDTH).contains(&width));
                assert!(left >= 0.0 && left + width <= logical_width);
                let mut targets: Vec<_> =
                    (0..CHOICES).map(|choice| layout.chip(choice)).collect();
                targets.push(layout.more());
                targets.push(layout.input());
                for (index, a) in targets.iter().enumerate() {
                    assert!(a[2] >= 24.0 && a[3] >= 24.0);
                    assert!(a[0] >= left && a[0] + a[2] <= left + width);
                    assert!(a[1] >= top && a[1] + a[3] <= top + height);
                    for b in &targets[index + 1..] {
                        assert!(
                            a[0] + a[2] <= b[0]
                                || b[0] + b[2] <= a[0]
                                || a[1] + a[3] <= b[1]
                                || b[1] + b[3] <= a[1],
                            "{a:?} overlaps {b:?} at {logical_width}"
                        );
                    }
                }
                for choice in 0..CHOICES {
                    let [x, y, w, h] = layout.chip(choice);
                    assert_eq!(
                        layout.target_at(x + w * 0.5, y + h * 0.5),
                        Some(TabMenuTarget::Color(choice))
                    );
                }
                let [x, y, w, h] = layout.more();
                assert_eq!(
                    layout.target_at(x + w * 0.5, y + h * 0.5),
                    Some(TabMenuTarget::More)
                );
                let [x, y, _, _] = layout.input();
                assert_eq!(layout.target_at(x + 1.0, y + 1.0), None);
            }
        }
    }

    #[test]
    fn a_menu_that_cannot_be_seen_whole_does_not_fit() {
        for logical_width in [MIN_WIDTH, MAX_WIDTH, 900.0] {
            let height = TabMenuLayout::new(0.0, 0.0, 48.0, logical_width).bounds[3];
            assert!(TabMenuLayout::fits(
                logical_width,
                48.0 + height + 8.0,
                48.0
            ));
            assert!(!TabMenuLayout::fits(logical_width, 48.0 + height, 48.0));
        }
        assert!(!TabMenuLayout::fits(MIN_WIDTH - 1.0, 600.0, 48.0));
    }

    #[test]
    fn choices_map_to_colors_and_mark_only_the_current_one() {
        assert_eq!(choice_color(0), Some(None));
        assert_eq!(choice_color(CHOICES), None);
        for choice in 0..CHOICES {
            let current = choice_color(choice).unwrap();
            let marked: Vec<_> = (0..CHOICES)
                .filter(|&other| is_current(other, current))
                .collect();
            assert_eq!(marked, [choice]);
        }
        let custom = Some([0.1, 0.2, 0.3, 1.0]);
        assert!((0..CHOICES).all(|choice| !is_current(choice, custom)));
    }

    #[test]
    fn number_keys_need_their_modifier_and_leave_altgr_typing_alone() {
        let modifier = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::ALT
        };
        let digit = |code| PhysicalKey::Code(code);
        assert_eq!(choice_for_key(&digit(KeyCode::Digit0), modifier), Some(0));
        assert_eq!(choice_for_key(&digit(KeyCode::Digit8), modifier), Some(8));
        assert_eq!(choice_for_key(&digit(KeyCode::Digit9), modifier), None);
        assert_eq!(choice_for_key(&digit(KeyCode::Numpad1), modifier), None);
        assert_eq!(
            choice_for_key(&digit(KeyCode::Digit1), ModifiersState::empty()),
            None
        );
        assert_eq!(
            choice_for_key(&digit(KeyCode::Digit1), ModifiersState::SHIFT),
            None
        );
        if !cfg!(target_os = "macos") {
            assert_eq!(
                choice_for_key(
                    &digit(KeyCode::Digit2),
                    ModifiersState::ALT | ModifiersState::CONTROL
                ),
                None
            );
        }
    }
}
