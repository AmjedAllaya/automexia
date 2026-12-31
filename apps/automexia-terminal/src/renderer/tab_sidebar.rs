//! Vertical tabs: the tabs down the left side of the window, each with the panes
//! in it whose programs have something to tell.

use crate::context::attention::Marker;
use crate::renderer::agent_status;
use crate::renderer::ui_theme::{
    color_u8, UiTheme, BODY_FONT_SIZE, CAPTION_FONT_SIZE, CONTROL_RADIUS, LABEL_FONT_SIZE,
};
use rio_backend::config::navigation::Navigation;
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::Sugarloaf;

/// Width of the list in logical pixels.
pub(crate) const WIDTH: f32 = 232.0;
/// A window narrower than this keeps its tabs across the top, so that the
/// terminal keeps most of the width.
const MIN_WINDOW_WIDTH: f32 = 640.0;

const PADDING: f32 = 8.0;
const TAB_HEIGHT: f32 = 30.0;
const PANE_HEIGHT: f32 = 22.0;
const PANE_INDENT: f32 = 12.0;
const ROW_GAP: f32 = 2.0;
const TAB_GAP: f32 = 4.0;
/// Where a row's marker is centred and where its words start.
const MARKER_X: f32 = 13.0;
const TEXT_X: f32 = 24.0;
const CLOSE_WIDTH: f32 = 26.0;

/// How wide the list is in a window of this logical width; zero when the tabs
/// stay on top.
pub(crate) fn width(vertical: bool, window_width: f32) -> f32 {
    if vertical && window_width >= MIN_WINDOW_WIDTH {
        WIDTH
    } else {
        0.0
    }
}

/// [`width`] for a window of this physical width.
pub(crate) fn width_for(
    navigation: &Navigation,
    window_width: f32,
    scale_factor: f32,
) -> f32 {
    width(
        navigation.is_enabled() && navigation.vertical_tabs,
        window_width / scale_factor.max(f32::EPSILON),
    )
}

/// A pane listed under its tab.
#[derive(Debug)]
pub(crate) struct PaneEntry {
    pub route_id: usize,
    pub label: String,
    pub marker: Option<Marker>,
    pub focused: bool,
}

#[derive(Debug)]
pub(crate) struct TabEntry {
    pub title: String,
    pub color: Option<[f32; 4]>,
    pub marker: Option<Marker>,
    pub current: bool,
    pub panes: Vec<PaneEntry>,
}

/// What a click in the list asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Tab(usize),
    CloseTab(usize),
    /// A pane or local tab, by route.
    Pane(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    target: Target,
    /// `[x, y, width, height]` in logical pixels.
    rect: [f32; 4],
}

/// Where the rows are and how far the list is scrolled.
#[derive(Debug, Default)]
pub(crate) struct TabSidebar {
    /// The painted area; empty while the list is not shown.
    area: [f32; 4],
    rows: Vec<Row>,
    scroll: f32,
    max_scroll: f32,
    hover: Option<Target>,
    /// The current tab when it was last scrolled into view.
    followed: Option<usize>,
    closable: bool,
}

fn inside([x, y, width, height]: [f32; 4], px: f32, py: f32) -> bool {
    px >= x && px < x + width && py >= y && py < y + height
}

impl TabSidebar {
    /// Place one row per tab and per listed pane inside `area`. A newly current
    /// tab is scrolled into view; otherwise the scroll position is the user's.
    pub(crate) fn arrange(&mut self, tabs: &[TabEntry], area: [f32; 4]) {
        let [left, top, width, height] = area;
        self.area = area;
        self.closable = tabs.len() > 1;
        self.rows.clear();
        let row_width = (width - PADDING * 2.0).max(0.0);
        let mut offset = PADDING;
        let mut current = None;
        for (index, tab) in tabs.iter().enumerate() {
            let start = offset;
            self.rows.push(Row {
                target: Target::Tab(index),
                rect: [left + PADDING, offset, row_width, TAB_HEIGHT],
            });
            offset += TAB_HEIGHT + ROW_GAP;
            for pane in &tab.panes {
                self.rows.push(Row {
                    target: Target::Pane(pane.route_id),
                    rect: [
                        left + PADDING + PANE_INDENT,
                        offset,
                        (row_width - PANE_INDENT).max(0.0),
                        PANE_HEIGHT,
                    ],
                });
                offset += PANE_HEIGHT + ROW_GAP;
            }
            if tab.current {
                current = Some((index, start, offset));
            }
            offset += TAB_GAP;
        }
        self.max_scroll = (offset + PADDING - height).max(0.0);
        if let Some((index, start, end)) = current {
            if self.followed != Some(index) {
                self.followed = Some(index);
                if end + PADDING > self.scroll + height {
                    self.scroll = end + PADDING - height;
                }
                self.scroll = self.scroll.min(start - PADDING);
            }
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        for row in &mut self.rows {
            row.rect[1] += top - self.scroll;
        }
    }

    pub(crate) fn hide(&mut self) {
        self.area = [0.0; 4];
        self.rows.clear();
        self.hover = None;
        self.followed = None;
    }

    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        inside(self.area, x, y)
    }

    /// Only rows that are wholly in view are drawn, and only those react.
    fn shown(&self, row: &Row) -> bool {
        let [_, top, _, height] = self.area;
        row.rect[1] >= top && row.rect[1] + row.rect[3] <= top + height
    }

    fn row_at(&self, x: f32, y: f32) -> Option<&Row> {
        if !self.contains(x, y) {
            return None;
        }
        self.rows
            .iter()
            .find(|row| self.shown(row) && inside(row.rect, x, y))
    }

    pub(crate) fn target_at(&self, x: f32, y: f32) -> Option<Target> {
        let row = self.row_at(x, y)?;
        Some(match row.target {
            Target::Tab(index)
                if self.closable && x >= row.rect[0] + row.rect[2] - CLOSE_WIDTH =>
            {
                Target::CloseTab(index)
            }
            target => target,
        })
    }

    /// Where the row of a tab is, if it is in view.
    pub(crate) fn tab_row(&self, tab: usize) -> Option<[f32; 4]> {
        self.rows
            .iter()
            .find(|row| row.target == Target::Tab(tab) && self.shown(row))
            .map(|row| row.rect)
    }

    /// Scroll by a wheel distance; positive moves towards the first tab. True
    /// when the list moved.
    pub(crate) fn scroll_by(&mut self, distance: f32) -> bool {
        if !distance.is_finite() {
            return false;
        }
        let scroll = (self.scroll - distance).clamp(0.0, self.max_scroll);
        let moved = self.scroll - scroll;
        self.scroll = scroll;
        for row in &mut self.rows {
            row.rect[1] += moved;
        }
        moved != 0.0
    }

    /// Follow the pointer; `None` when it left. True when the look changed.
    pub(crate) fn set_hover(&mut self, point: Option<(f32, f32)>) -> bool {
        let hover = point.and_then(|(x, y)| self.target_at(x, y));
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    pub(crate) fn render(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        tabs: &[TabEntry],
        area: [f32; 4],
        theme: &UiTheme,
    ) {
        self.arrange(tabs, area);
        let [left, top, width, height] = area;
        sugarloaf.rect(None, left, top, width, height, theme.surface, 0.0, 0);
        let edge = left + width - 0.5;
        sugarloaf.line(edge, top, edge, top + height, 1.0, 0.0, theme.border, 1);

        // Rows were pushed in the order of the tabs and their panes.
        let mut rows = self.rows.iter();
        for (index, tab) in tabs.iter().enumerate() {
            let Some(row) = rows.next() else {
                return;
            };
            if self.shown(row) {
                self.draw_tab(sugarloaf, index, tab, row.rect, theme);
            }
            for (pane, row) in tab.panes.iter().zip(rows.by_ref()) {
                if self.shown(row) {
                    self.draw_pane(sugarloaf, pane, row.rect, theme);
                }
            }
        }
    }

    fn draw_tab(
        &self,
        sugarloaf: &mut Sugarloaf,
        index: usize,
        tab: &TabEntry,
        rect: [f32; 4],
        theme: &UiTheme,
    ) {
        let [x, y, width, height] = rect;
        let hovered = matches!(
            self.hover,
            Some(Target::Tab(row) | Target::CloseTab(row)) if row == index
        );
        let fill = if tab.current || hovered {
            theme.raised
        } else {
            theme.surface
        };
        draw_tab_frame(sugarloaf, tab, rect, fill, theme);
        let center = y + height * 0.5;
        let text_color = if tab.current {
            theme.text
        } else {
            theme.muted_text
        };
        let opts = DrawOpts {
            font_size: LABEL_FONT_SIZE,
            color: color_u8(text_color),
            bold: tab.current,
            ..DrawOpts::default()
        };
        match tab.marker {
            Some(marker) => agent_status::draw(
                sugarloaf,
                [x + MARKER_X, center],
                marker,
                theme,
                fill,
                5,
            ),
            None => {
                let number = (index + 1).to_string();
                let number_opts = DrawOpts {
                    font_size: CAPTION_FONT_SIZE,
                    color: color_u8(theme.muted_text),
                    ..DrawOpts::default()
                };
                let number_width = sugarloaf.text_mut().measure(&number, &number_opts);
                sugarloaf.text_mut().draw(
                    x + MARKER_X - number_width * 0.5,
                    center - CAPTION_FONT_SIZE * 0.5 - 1.0,
                    &number,
                    &number_opts,
                );
            }
        }
        let close = self.closable && (tab.current || hovered);
        let room = width - TEXT_X - if close { CLOSE_WIDTH } else { 6.0 };
        label(sugarloaf, &tab.title, [x + TEXT_X, center], room, &opts);
        if close {
            let over = self.hover == Some(Target::CloseTab(index));
            let cross = DrawOpts {
                font_size: BODY_FONT_SIZE,
                color: color_u8(if over { theme.danger } else { theme.muted_text }),
                ..DrawOpts::default()
            };
            let cross_width = sugarloaf.text_mut().measure("×", &cross);
            sugarloaf.text_mut().draw(
                x + width - CLOSE_WIDTH * 0.5 - cross_width * 0.5,
                center - 8.0,
                "×",
                &cross,
            );
        }
    }

    fn draw_pane(
        &self,
        sugarloaf: &mut Sugarloaf,
        pane: &PaneEntry,
        rect: [f32; 4],
        theme: &UiTheme,
    ) {
        let [x, y, width, height] = rect;
        let hovered = self.hover == Some(Target::Pane(pane.route_id));
        let fill = if hovered { theme.raised } else { theme.surface };
        sugarloaf.rounded_rect(None, x, y, width, height, fill, 0.0, CONTROL_RADIUS, 2);
        let center = y + height * 0.5;
        if let Some(marker) = pane.marker {
            agent_status::draw(sugarloaf, [x + MARKER_X, center], marker, theme, fill, 5);
        }
        let opts = DrawOpts {
            font_size: CAPTION_FONT_SIZE,
            color: color_u8(if pane.focused {
                theme.text
            } else {
                theme.muted_text
            }),
            ..DrawOpts::default()
        };
        label(
            sugarloaf,
            &pane.label,
            [x + TEXT_X, center],
            width - TEXT_X - 6.0,
            &opts,
        );
    }
}

/// A tab row's ground: an outline for the current or waiting tab, and the
/// tab's own color down its left edge.
fn draw_tab_frame(
    sugarloaf: &mut Sugarloaf,
    tab: &TabEntry,
    rect: [f32; 4],
    fill: [f32; 4],
    theme: &UiTheme,
) {
    let [x, y, width, height] = rect;
    if tab.marker == Some(Marker::Blocked) {
        outline(sugarloaf, rect, Marker::Blocked.color(theme), fill);
    } else if tab.current {
        outline(sugarloaf, rect, theme.border, fill);
    } else {
        sugarloaf.rounded_rect(None, x, y, width, height, fill, 0.0, CONTROL_RADIUS, 2);
    }
    if let Some(mut color) = tab.color {
        color[3] = 1.0;
        sugarloaf.rounded_rect(
            None,
            x + 1.0,
            y + 6.0,
            3.0,
            height - 12.0,
            color,
            0.0,
            1.5,
            4,
        );
    }
}

/// A rounded row with a one-pixel edge.
fn outline(
    sugarloaf: &mut Sugarloaf,
    [x, y, width, height]: [f32; 4],
    edge: [f32; 4],
    fill: [f32; 4],
) {
    sugarloaf.rounded_rect(None, x, y, width, height, edge, 0.0, CONTROL_RADIUS, 2);
    sugarloaf.rounded_rect(
        None,
        x + 1.0,
        y + 1.0,
        width - 2.0,
        height - 2.0,
        fill,
        0.0,
        CONTROL_RADIUS - 1.0,
        3,
    );
}

/// One line of text, cut with an ellipsis to the room it has.
fn label(
    sugarloaf: &mut Sugarloaf,
    text: &str,
    [x, center]: [f32; 2],
    room: f32,
    opts: &DrawOpts,
) {
    if room <= 0.0 {
        return;
    }
    let fitted = crate::renderer::island::fit_title_to_width(
        sugarloaf,
        text,
        room,
        opts.font_size,
    );
    sugarloaf
        .text_mut()
        .draw(x, center - opts.font_size * 0.5 - 1.0, &fitted, opts);
}

#[cfg(test)]
#[path = "tab_sidebar_tests.rs"]
mod tests;
