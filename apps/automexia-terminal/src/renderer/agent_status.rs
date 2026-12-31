//! How a pane's marker looks on tabs and panes. Every marker has its own shape
//! as well as its own colour, so it reads without colour too.

use crate::context::attention::Marker;
use crate::context::ContextManager;
use crate::renderer::ui_theme::{color_u8, readable_on, UiTheme};
use rio_backend::config::presentation::FooterAppearance;
use rio_backend::event::EventProxy;
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::Sugarloaf;
use std::borrow::Cow;

/// Diameter of a marker in logical pixels.
pub(crate) const MARKER_SIZE: f32 = 11.0;
const BADGE_HEIGHT: f32 = 20.0;
const BADGE_PADDING: f32 = 8.0;
const BADGE_GAP: f32 = 6.0;
const BADGE_FONT_SIZE: f32 = 11.0;
/// Keeps the badge clear of the scrollbar.
const BADGE_RIGHT_MARGIN: f32 = 18.0;
const BADGE_TOP_MARGIN: f32 = 6.0;
/// A pane narrower than this has no room for words.
const BADGE_MIN_PANE_WIDTH: f32 = 260.0;

/// How a marker is drawn, apart from its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Work in progress.
    Ring,
    /// A small filled dot.
    Dot,
    /// A filled circle with a sign in it.
    Sign(&'static str),
}

impl Marker {
    pub(crate) fn color(self, theme: &UiTheme) -> [f32; 4] {
        match self {
            Self::Blocked | Self::Bell => theme.warning,
            Self::Failed => theme.danger,
            Self::Working => theme.accent,
            Self::Done => theme.success,
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::Blocked => Shape::Sign("!"),
            Self::Failed => Shape::Sign("×"),
            Self::Done => Shape::Sign("✓"),
            Self::Working => Shape::Ring,
            Self::Bell => Shape::Dot,
        }
    }
}

/// Draw a marker centred on `(x, y)`. `behind` is the surface it sits on.
pub(crate) fn draw(
    sugarloaf: &mut Sugarloaf,
    [x, y]: [f32; 2],
    marker: Marker,
    theme: &UiTheme,
    behind: [f32; 4],
    order: u8,
) {
    let color = marker.color(theme);
    let mut dot = |size: f32, color: [f32; 4], order: u8| {
        sugarloaf.rounded_rect(
            None,
            x - size * 0.5,
            y - size * 0.5,
            size,
            size,
            color,
            0.0,
            size * 0.5,
            order,
        );
    };
    // A thin halo separates the marker from the icon below it.
    let glyph = match marker.shape() {
        Shape::Dot => {
            dot(MARKER_SIZE - 1.0, behind, order);
            dot(MARKER_SIZE - 4.0, color, order.saturating_add(1));
            return;
        }
        Shape::Ring => None,
        Shape::Sign(sign) => Some(sign),
    };
    dot(MARKER_SIZE + 3.0, behind, order);
    dot(MARKER_SIZE, color, order.saturating_add(1));
    let Some(glyph) = glyph else {
        dot(MARKER_SIZE - 5.0, behind, order.saturating_add(2));
        return;
    };
    let opts = DrawOpts {
        font_size: MARKER_SIZE - 1.0,
        color: color_u8(readable_on(behind, color)),
        bold: true,
        ..DrawOpts::default()
    };
    let width = sugarloaf.text_mut().measure(glyph, &opts);
    sugarloaf.text_mut().draw(
        x - width * 0.5,
        y - opts.font_size * 0.5 - 1.0,
        glyph,
        &opts,
    );
}

/// The words a pane badge shows. Work in progress needs none.
fn badge_text(
    marker: Marker,
    label: Option<Cow<'static, str>>,
) -> Option<Cow<'static, str>> {
    label.filter(|_| marker != Marker::Working)
}

/// Where the badge of one pane goes: its top right corner. `pane` is the
/// terminal area of the pane in logical pixels.
pub(crate) fn badge_rect(pane: [f32; 4], text_width: f32) -> Option<[f32; 4]> {
    let [left, top, width, height] = pane;
    if !pane.iter().all(|value| value.is_finite())
        || height < BADGE_HEIGHT + BADGE_TOP_MARGIN
        || width < MARKER_SIZE + BADGE_PADDING * 2.0 + BADGE_RIGHT_MARGIN
    {
        return None;
    }
    let mut badge = MARKER_SIZE + BADGE_PADDING * 2.0;
    if text_width > 0.0 && width >= BADGE_MIN_PANE_WIDTH {
        let room = width - BADGE_RIGHT_MARGIN - badge - BADGE_GAP;
        badge += BADGE_GAP + text_width.min(room.min(width * 0.6).max(0.0));
    }
    Some([
        left + width - BADGE_RIGHT_MARGIN - badge,
        top + BADGE_TOP_MARGIN,
        badge,
        BADGE_HEIGHT,
    ])
}

/// A badge on every visible pane that has something to tell, so that splits
/// are told apart even without a tab strip.
pub(crate) fn draw_pane_badges(
    sugarloaf: &mut Sugarloaf,
    context_manager: &ContextManager<EventProxy>,
    footer: FooterAppearance,
    theme: &UiTheme,
) {
    let scale = sugarloaf.scale_factor();
    if !scale.is_finite() || scale <= f32::EPSILON {
        return;
    }
    let grid = context_manager.current_grid();
    let margin = grid.get_scaled_margin();
    for item in grid.contexts().values() {
        let context = item.context();
        let Some(marker) = context.marker() else {
            continue;
        };
        let [left, top, width, height] = crate::layout::pane_terminal_rect_with_footer(
            item.layout_rect,
            scale,
            item.tab_count(),
            footer,
        );
        let pane = [
            (margin.left + left) / scale,
            (margin.top + top) / scale,
            width / scale,
            height / scale,
        ];
        let text = badge_text(marker, context.marker_label());
        draw_badge(sugarloaf, pane, marker, text, theme);
    }
}

fn draw_badge(
    sugarloaf: &mut Sugarloaf,
    pane: [f32; 4],
    marker: Marker,
    text: Option<Cow<'static, str>>,
    theme: &UiTheme,
) {
    let opts = DrawOpts {
        font_size: BADGE_FONT_SIZE,
        color: color_u8(theme.text),
        ..DrawOpts::default()
    };
    let text_width = text
        .as_deref()
        .map_or(0.0, |text| sugarloaf.text_mut().measure(text, &opts));
    let Some([x, y, width, height]) = badge_rect(pane, text_width) else {
        return;
    };
    let outline = if marker == Marker::Blocked {
        marker.color(theme)
    } else {
        theme.border
    };
    for (inset, color, order) in [(0.0, outline, 12), (1.0, theme.raised, 13)] {
        sugarloaf.rounded_rect(
            None,
            x + inset,
            y + inset,
            width - inset * 2.0,
            height - inset * 2.0,
            color,
            0.0,
            (height - inset * 2.0) * 0.5,
            order,
        );
    }
    let center_y = y + height * 0.5;
    draw(
        sugarloaf,
        [x + BADGE_PADDING + MARKER_SIZE * 0.5, center_y],
        marker,
        theme,
        theme.raised,
        14,
    );
    let text_x = x + BADGE_PADDING + MARKER_SIZE + BADGE_GAP;
    let room = x + width - BADGE_PADDING - text_x;
    if let Some(text) = text.filter(|_| room > 16.0) {
        let fitted = crate::renderer::island::fit_title_to_width(
            sugarloaf,
            &text,
            room,
            BADGE_FONT_SIZE,
        );
        sugarloaf.text_mut().draw(
            text_x,
            center_y - BADGE_FONT_SIZE * 0.5 - 1.0,
            &fitted,
            &opts,
        );
    }
}

#[cfg(test)]
#[path = "agent_status_tests.rs"]
mod tests;
