//! The menu a right click opens over a terminal pane: its entries, where it is
//! drawn and what the pointer and the keys pick. All of that is pure, so
//! painting and hit testing cannot disagree.

use rio_backend::sugarloaf::{text::DrawOpts, Sugarloaf};
use rio_window::event::MouseButton;
use rio_window::keyboard::{Key, NamedKey};

use crate::renderer::command_palette::PaletteAction;
use crate::renderer::ui_theme::{
    color_u8, draw_glass, UiTheme, BODY_FONT_SIZE, KEYCAP_RADIUS, LABEL_FONT_SIZE,
    POPOVER_RADIUS, POPOVER_SHADOW_ALPHA,
};

/// What an entry does when it is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuCommand {
    Run(PaletteAction),
    AllCommands,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MenuEntry {
    pub label: &'static str,
    /// The keys that do the same, or empty.
    pub shortcut: String,
    pub command: MenuCommand,
    pub enabled: bool,
    /// A rule above this entry starts a new group.
    pub starts_group: bool,
}

/// What the menu asks its owner to do after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuOutcome {
    Stay,
    Close,
    Run(MenuCommand),
}

const WIDTH: f32 = 264.0;
const PADDING: f32 = 6.0;
const GROUP_GAP: f32 = 9.0;
/// Full-size rows, and smaller ones for a short window.
const ROW_HEIGHTS: [f32; 2] = [30.0, 24.0];
/// Space kept between the menu and the window's edge.
const MARGIN: f32 = 4.0;
const INSET: f32 = 12.0;

/// The menu in logical pixels. Rectangles are `[x, y, width, height]`.
#[derive(Clone, Debug, PartialEq)]
struct Layout {
    bounds: [f32; 4],
    rows: Vec<[f32; 4]>,
}

impl Layout {
    /// The menu opens right of and below the pointer, and turns to the other
    /// side where the window ends. `None` when the window cannot show all of
    /// it, since a half-hidden menu would be a trap.
    fn new(entries: &[MenuEntry], anchor: [f32; 2], window: [f32; 2]) -> Option<Self> {
        let groups = entries.iter().filter(|entry| entry.starts_group).count();
        let height_for = |row: f32| {
            2.0 * PADDING + entries.len() as f32 * row + groups as f32 * GROUP_GAP
        };
        let [window_width, window_height] = window;
        let row = ROW_HEIGHTS
            .into_iter()
            .find(|&row| height_for(row) + 2.0 * MARGIN <= window_height)?;
        if entries.is_empty() || WIDTH + 2.0 * MARGIN > window_width {
            return None;
        }
        let height = height_for(row);
        let place = |pointer: f32, size: f32, limit: f32| {
            let after = if pointer + size + MARGIN <= limit {
                pointer
            } else {
                pointer - size
            };
            after.clamp(MARGIN, limit - size - MARGIN)
        };
        let x = place(anchor[0], WIDTH, window_width);
        let mut y = place(anchor[1], height, window_height);
        let bounds = [x, y, WIDTH, height];
        y += PADDING;
        let rows = entries
            .iter()
            .map(|entry| {
                if entry.starts_group {
                    y += GROUP_GAP;
                }
                let rect = [x + PADDING, y, WIDTH - 2.0 * PADDING, row];
                y += row;
                rect
            })
            .collect();
        Some(Self { bounds, rows })
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        inside(self.bounds, x, y)
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows.iter().position(|&row| inside(row, x, y))
    }
}

fn inside([left, top, width, height]: [f32; 4], x: f32, y: f32) -> bool {
    x >= left && x < left + width && y >= top && y < top + height
}

#[derive(Debug)]
struct Open {
    /// The session the entries act on.
    owner: usize,
    entries: Vec<MenuEntry>,
    layout: Layout,
    selected: Option<usize>,
    /// The entry under the button that is held down.
    pressed: Option<usize>,
}

/// The one context menu of a window.
#[derive(Debug, Default)]
pub(crate) struct ContextMenu {
    open: Option<Open>,
    /// A press that only closed the menu; its release is the menu's too.
    swallowed: Option<MouseButton>,
}

impl ContextMenu {
    /// Show `entries`, which act on session `owner`, at `anchor` in a window
    /// of this logical size. Returns false, and stays closed, when the window
    /// is too small for them.
    pub fn open(
        &mut self,
        owner: usize,
        entries: Vec<MenuEntry>,
        anchor: [f32; 2],
        window: [f32; 2],
    ) -> bool {
        self.open = Layout::new(&entries, anchor, window).map(|layout| Open {
            owner,
            entries,
            layout,
            selected: None,
            pressed: None,
        });
        self.open.is_some()
    }

    pub fn owner(&self) -> Option<usize> {
        self.open.as_ref().map(|open| open.owner)
    }

    pub fn swallow_release(&mut self, button: MouseButton) {
        self.swallowed = Some(button);
    }

    pub fn take_swallowed(&mut self, button: MouseButton) -> bool {
        self.swallowed.take_if(|held| *held == button).is_some()
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.layout.contains(x, y))
    }

    /// Highlight what the pointer is over. Returns whether that changed.
    pub fn hover(&mut self, x: f32, y: f32) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let over = open
            .layout
            .row_at(x, y)
            .filter(|&row| open.entries[row].enabled);
        std::mem::replace(&mut open.selected, over) != over
    }

    /// A button went down on the menu.
    pub fn press(&mut self, x: f32, y: f32) {
        self.hover(x, y);
        if let Some(open) = &mut self.open {
            open.pressed = open.selected;
        }
    }

    /// A button came up. An entry is picked by pressing and releasing on it,
    /// so the release of the click that opened the menu picks nothing.
    pub fn release(&mut self, x: f32, y: f32) -> MenuOutcome {
        self.hover(x, y);
        let Some(open) = &mut self.open else {
            return MenuOutcome::Stay;
        };
        match open.pressed.take() {
            Some(row) if open.selected == Some(row) => {
                MenuOutcome::Run(open.entries[row].command)
            }
            _ => MenuOutcome::Stay,
        }
    }

    pub fn key(&mut self, key: &Key, shift: bool) -> MenuOutcome {
        let Some(open) = &mut self.open else {
            return MenuOutcome::Stay;
        };
        let usable: Vec<usize> = (0..open.entries.len())
            .filter(|&row| open.entries[row].enabled)
            .collect();
        let step = |forward: bool| {
            let at = open
                .selected
                .and_then(|row| usable.iter().position(|&candidate| candidate == row));
            let count = usable.len();
            let next = match at {
                Some(at) if forward => (at + 1) % count,
                Some(at) => (at + count - 1) % count,
                None if forward => 0,
                None => count.checked_sub(1)?,
            };
            usable.get(next).copied()
        };
        let selected = match key {
            Key::Named(NamedKey::Escape) => return MenuOutcome::Close,
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                return match open.selected {
                    Some(row) => MenuOutcome::Run(open.entries[row].command),
                    None => MenuOutcome::Stay,
                };
            }
            Key::Named(NamedKey::ArrowDown) => step(true),
            Key::Named(NamedKey::ArrowUp) => step(false),
            Key::Named(NamedKey::Tab) => step(!shift),
            Key::Named(NamedKey::Home) => usable.first().copied(),
            Key::Named(NamedKey::End) => usable.last().copied(),
            _ => open.selected,
        };
        open.selected = selected;
        MenuOutcome::Stay
    }

    pub fn accessibility_summary(&self) -> String {
        let Some(open) = &self.open else {
            return String::new();
        };
        let names: Vec<&str> = open
            .entries
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| entry.label)
            .collect();
        let selected = open.selected.map_or(String::new(), |row| {
            format!(" Selected: {}.", open.entries[row].label)
        });
        format!(
            "Terminal menu: {}.{selected} Arrows move, Enter picks, Escape closes.",
            names.join(", ")
        )
    }

    pub fn render(&self, sugarloaf: &mut Sugarloaf, theme: UiTheme) {
        let Some(open) = &self.open else {
            return;
        };
        let [x, y, width, height] = open.layout.bounds;
        sugarloaf.begin_modal_layer();
        sugarloaf.rounded_rect(
            None,
            x,
            y + 4.0,
            width,
            height,
            theme.shadow(POPOVER_SHADOW_ALPHA),
            0.0,
            POPOVER_RADIUS,
            10,
        );
        draw_glass(
            sugarloaf,
            open.layout.bounds,
            POPOVER_RADIUS,
            theme.surface,
            theme.border,
            10,
        );
        for (row, (entry, &[left, top, row_width, row_height])) in
            open.entries.iter().zip(&open.layout.rows).enumerate()
        {
            if entry.starts_group {
                sugarloaf.rect(
                    None,
                    left,
                    top - GROUP_GAP * 0.5,
                    row_width,
                    1.0,
                    theme.border,
                    0.0,
                    10,
                );
            }
            if open.selected == Some(row) {
                sugarloaf.rounded_rect(
                    None,
                    left,
                    top,
                    row_width,
                    row_height,
                    theme.raised,
                    0.0,
                    KEYCAP_RADIUS,
                    10,
                );
            }
            let color = if entry.enabled {
                theme.text
            } else {
                theme.muted_text
            };
            let label = DrawOpts {
                font_size: BODY_FONT_SIZE,
                color: color_u8(color),
                ..DrawOpts::default()
            };
            sugarloaf.text_mut().draw(
                left + INSET,
                top + (row_height - BODY_FONT_SIZE) * 0.5,
                entry.label,
                &label,
            );
            if entry.shortcut.is_empty() {
                continue;
            }
            let shortcut = DrawOpts {
                font_size: LABEL_FONT_SIZE,
                color: color_u8(theme.muted_text),
                ..DrawOpts::default()
            };
            let shortcut_width = sugarloaf.text_mut().measure(&entry.shortcut, &shortcut);
            sugarloaf.text_mut().draw(
                left + row_width - INSET - shortcut_width,
                top + (row_height - LABEL_FONT_SIZE) * 0.5,
                &entry.shortcut,
                &shortcut,
            );
        }
        sugarloaf.end_modal_layer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: [f32; 2] = [800.0, 600.0];

    fn entry(label: &'static str, enabled: bool, starts_group: bool) -> MenuEntry {
        MenuEntry {
            label,
            shortcut: String::new(),
            command: MenuCommand::Run(PaletteAction::Paste),
            enabled,
            starts_group,
        }
    }

    /// Copy is unavailable; Paste and Split sit in different groups.
    fn entries() -> Vec<MenuEntry> {
        let mut split = entry("Split", true, true);
        split.command = MenuCommand::Run(PaletteAction::SplitRight);
        vec![
            entry("Copy", false, false),
            entry("Paste", true, false),
            split,
        ]
    }

    fn menu_at(anchor: [f32; 2]) -> ContextMenu {
        let mut menu = ContextMenu::default();
        assert!(menu.open(7, entries(), anchor, WINDOW));
        menu
    }

    fn row_center(menu: &ContextMenu, row: usize) -> (f32, f32) {
        let [x, y, width, height] = menu.open.as_ref().unwrap().layout.rows[row];
        (x + width / 2.0, y + height / 2.0)
    }

    #[test]
    fn the_menu_stays_inside_the_window_wherever_it_opens() {
        for x in [0.0, 1.0, 400.0, 799.0] {
            for y in [0.0, 1.0, 300.0, 599.0] {
                let menu = menu_at([x, y]);
                let layout = &menu.open.as_ref().unwrap().layout;
                let [left, top, width, height] = layout.bounds;
                assert!(left >= 0.0 && top >= 0.0, "{x} {y}");
                assert!(left + width <= WINDOW[0] && top + height <= WINDOW[1]);
                assert!(layout.rows.iter().all(
                    |&[row_left, row_top, row_width, row_height]| {
                        inside(layout.bounds, row_left, row_top)
                            && inside(
                                layout.bounds,
                                row_left + row_width - 1.0,
                                row_top + row_height - 1.0,
                            )
                    }
                ));
            }
        }
        // Where there is room it opens right of and below the pointer.
        let menu = menu_at([100.0, 100.0]);
        let [left, top, ..] = menu.open.as_ref().unwrap().layout.bounds;
        assert_eq!((left, top), (100.0, 100.0));
    }

    #[test]
    fn a_short_window_gets_smaller_rows_and_a_tiny_one_no_menu() {
        let height = |window| {
            let mut menu = ContextMenu::default();
            menu.open(7, entries(), [10.0, 10.0], window)
                .then(|| menu.open.as_ref().unwrap().layout.rows[0][3])
        };
        assert_eq!(height([800.0, 600.0]), Some(30.0));
        assert_eq!(height([800.0, 105.0]), Some(24.0));
        assert_eq!(height([800.0, 90.0]), None);
        assert_eq!(height([200.0, 600.0]), None);
    }

    #[test]
    fn an_entry_is_picked_by_pressing_and_releasing_on_it() {
        let mut menu = menu_at([100.0, 100.0]);
        let (x, y) = row_center(&menu, 2);
        // The release of the click that opened the menu picks nothing.
        assert_eq!(menu.release(x, y), MenuOutcome::Stay);
        menu.press(x, y);
        assert_eq!(
            menu.release(x, y),
            MenuOutcome::Run(MenuCommand::Run(PaletteAction::SplitRight))
        );
        // Dragging off the entry before letting go cancels it.
        menu.press(x, y);
        let (other_x, other_y) = row_center(&menu, 1);
        assert_eq!(menu.release(other_x, other_y), MenuOutcome::Stay);
        // An unavailable entry cannot be picked.
        let (copy_x, copy_y) = row_center(&menu, 0);
        menu.press(copy_x, copy_y);
        assert_eq!(menu.release(copy_x, copy_y), MenuOutcome::Stay);
    }

    #[test]
    fn keys_move_over_the_available_entries_and_wrap() {
        let mut menu = menu_at([100.0, 100.0]);
        let selected = |menu: &ContextMenu| menu.open.as_ref().unwrap().selected;
        let press =
            |menu: &mut ContextMenu, key, shift| menu.key(&Key::Named(key), shift);
        assert_eq!(press(&mut menu, NamedKey::Enter, false), MenuOutcome::Stay);
        for (key, shift, row) in [
            (NamedKey::ArrowDown, false, 1),
            (NamedKey::ArrowDown, false, 2),
            (NamedKey::ArrowDown, false, 1),
            (NamedKey::ArrowUp, false, 2),
            (NamedKey::Tab, false, 1),
            (NamedKey::Tab, true, 2),
            (NamedKey::Home, false, 1),
            (NamedKey::End, false, 2),
            (NamedKey::F1, false, 2),
        ] {
            assert_eq!(press(&mut menu, key, shift), MenuOutcome::Stay);
            assert_eq!(selected(&menu), Some(row), "{key:?}");
        }
        assert_eq!(
            press(&mut menu, NamedKey::Enter, false),
            MenuOutcome::Run(MenuCommand::Run(PaletteAction::SplitRight))
        );
        assert_eq!(
            press(&mut menu, NamedKey::Escape, false),
            MenuOutcome::Close
        );
        // Up from nothing starts at the bottom.
        let mut menu = menu_at([100.0, 100.0]);
        assert_eq!(
            press(&mut menu, NamedKey::ArrowUp, false),
            MenuOutcome::Stay
        );
        assert_eq!(selected(&menu), Some(2));
    }

    #[test]
    fn a_click_that_only_closed_the_menu_keeps_its_release() {
        let mut menu = menu_at([100.0, 100.0]);
        assert_eq!(menu.owner(), Some(7));
        menu.close();
        menu.swallow_release(MouseButton::Left);
        assert!(!menu.is_open());
        assert!(!menu.take_swallowed(MouseButton::Middle));
        assert!(menu.take_swallowed(MouseButton::Left));
        assert!(!menu.take_swallowed(MouseButton::Left));
    }
}
