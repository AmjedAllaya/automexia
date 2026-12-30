// Copyright (c) 2023-present, Raphael Amorim.
//
// This source code is licensed under the MIT license found in the
// LICENSE file in the root directory of this source tree.

//! Branded, renderer-owned diagnostic dialog.
//!
//! The dialog is modal: application input routing must consume pointer,
//! keyboard, IME, wheel, and dropped-file events while it is active.

use crate::renderer::responsive::{elide_end, Viewport};
use crate::renderer::ui_theme::{
    color_u8, readable_on, UiTheme, CAPTION_FONT_SIZE, CARD_RADIUS,
};
use rio_backend::config::colors::Colors;
use rio_backend::error::{RioError, RioErrorLevel};
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::Sugarloaf;

const IDEAL_WIDTH: f32 = 520.0;
const IDEAL_HEIGHT: f32 = 300.0;
const MARGIN: f32 = 18.0;
const PADDING: f32 = 22.0;
const CLOSE_SIZE: f32 = 30.0;
const ACTION_HEIGHT: f32 = 36.0;
const HEADER_HEIGHT: f32 = 72.0;
const LINE_HEIGHT: f32 = 19.0;
const BADGE_HEIGHT: f32 = 24.0;
const MAX_VISIBLE_LINES: usize = 14;
/// Width allowed for each character of the fixed-width body text, with room to
/// spare for wide glyphs.
const BODY_COLUMN: f32 = 8.0;
const ORDER: u8 = 29;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x
            && x <= self.x + self.width
            && y >= self.y
            && y <= self.y + self.height
    }
}

#[derive(Clone, Copy, Debug)]
struct Layout {
    card: Rect,
    close: Rect,
    docs: Rect,
    compact: bool,
    tiny: bool,
    visible_lines: usize,
}

/// Actions triggered by the diagnostic dialog controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantOverlayAction {
    Close,
    OpenDocs,
}

#[derive(Default)]
pub struct AssistantOverlay {
    error: Option<RioError>,
    hovered_button: Option<AssistantOverlayAction>,
}

impl AssistantOverlay {
    #[inline]
    pub fn is_active(&self) -> bool {
        self.error.is_some()
    }

    #[inline]
    pub fn set_error(&mut self, error: RioError) {
        self.error = Some(error);
        self.hovered_button = None;
    }

    #[inline]
    pub fn clear(&mut self) {
        self.error = None;
        self.hovered_button = None;
    }

    /// The report wrapped to `width`, with one line more than can be shown so
    /// that a cut report can say it was cut.
    fn body_lines(&self, width: f32) -> Vec<String> {
        self.error
            .as_ref()
            .map(|error| {
                wrap_report(
                    &error.report.to_string(),
                    (width / BODY_COLUMN) as usize,
                    MAX_VISIBLE_LINES + 1,
                )
            })
            .unwrap_or_default()
    }

    fn layout(&self, dimensions: (f32, f32, f32)) -> Layout {
        let viewport = Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
        let margin = if viewport.width < 260.0 || viewport.height < 180.0 {
            6.0
        } else {
            MARGIN
        };
        let width = IDEAL_WIDTH.min((viewport.width - margin * 2.0).max(1.0));
        let compact_width = width < 360.0;
        let text_width = width - 2.0 * if compact_width { 12.0 } else { PADDING };
        let lines = self.body_lines(text_width).len().min(MAX_VISIBLE_LINES);
        // Grow past the usual size for a longer report, within the window.
        let wanted =
            HEADER_HEIGHT + lines as f32 * LINE_HEIGHT + 8.0 + ACTION_HEIGHT + PADDING;
        let height = IDEAL_HEIGHT
            .max(wanted)
            .min((viewport.height - margin * 2.0).max(1.0));
        let card = Rect {
            x: ((viewport.width - width) * 0.5).max(0.0),
            y: ((viewport.height - height) * 0.5).max(0.0),
            width,
            height,
        };
        let compact = width < 360.0 || height < 230.0;
        let tiny = width < 220.0 || height < 125.0;
        let inset = if tiny {
            6.0
        } else if compact {
            12.0
        } else {
            PADDING
        };
        let control_height = ACTION_HEIGHT.min((height - inset * 2.0).max(24.0));
        let docs = Rect {
            x: card.x + inset,
            y: (card.y + height - inset - control_height).max(card.y),
            width: (width - inset * 2.0).max(1.0),
            height: control_height,
        };
        let close_size = CLOSE_SIZE.min((height - inset).max(24.0));
        let close = Rect {
            x: (card.x + width - inset - close_size).max(card.x),
            y: card.y + inset,
            width: close_size,
            height: close_size,
        };
        let body_top = card.y + if compact { 48.0 } else { HEADER_HEIGHT };
        let body_height = (docs.y - body_top - 8.0).max(0.0);
        let visible_lines = lines.min((body_height / LINE_HEIGHT).floor() as usize);
        Layout {
            card,
            close,
            docs,
            compact,
            tiny,
            visible_lines,
        }
    }

    #[inline]
    pub fn hovered_button(&self) -> Option<AssistantOverlayAction> {
        self.hovered_button
    }

    /// Returns Err outside the card so callers may dismiss the dialog.
    pub fn hit_test(
        &self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
    ) -> Result<Option<AssistantOverlayAction>, ()> {
        if !self.is_active() {
            return Err(());
        }
        let layout = self.layout(dimensions);
        if !layout.card.contains(mouse_x, mouse_y) {
            return Err(());
        }
        if layout.close.contains(mouse_x, mouse_y) {
            Ok(Some(AssistantOverlayAction::Close))
        } else if layout.docs.contains(mouse_x, mouse_y) {
            Ok(Some(AssistantOverlayAction::OpenDocs))
        } else {
            Ok(None)
        }
    }

    /// Update hover state. Returns true when a redraw is required.
    pub fn hover(
        &mut self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
    ) -> bool {
        let next = if self.is_active() {
            let layout = self.layout(dimensions);
            if layout.close.contains(mouse_x, mouse_y) {
                Some(AssistantOverlayAction::Close)
            } else if layout.docs.contains(mouse_x, mouse_y) {
                Some(AssistantOverlayAction::OpenDocs)
            } else {
                None
            }
        } else {
            None
        };
        if next == self.hovered_button {
            false
        } else {
            self.hovered_button = next;
            true
        }
    }

    pub fn render(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        dimensions: (f32, f32, f32),
        colors: &Colors,
    ) {
        let Some(error) = self.error.clone() else {
            return;
        };
        let layout = self.layout(dimensions);
        let card = layout.card;
        let theme = UiTheme::from_colors(colors);
        let severity = if error.level == RioErrorLevel::Error {
            theme.danger
        } else {
            theme.warning
        };
        let severity_label = if error.level == RioErrorLevel::Error {
            "ERROR"
        } else {
            "WARNING"
        };

        sugarloaf.begin_modal_layer();
        rounded(
            sugarloaf,
            card.x + 7.0,
            card.y + 9.0,
            card.width,
            card.height,
            theme.modal_shadow(),
            CARD_RADIUS,
        );
        rounded(
            sugarloaf,
            card.x,
            card.y,
            card.width,
            card.height,
            severity,
            CARD_RADIUS,
        );
        rounded(
            sugarloaf,
            card.x + 1.0,
            card.y + 1.0,
            (card.width - 2.0).max(1.0),
            (card.height - 2.0).max(1.0),
            theme.background,
            CARD_RADIUS - 1.0,
        );

        let inset = if layout.tiny {
            6.0
        } else if layout.compact {
            12.0
        } else {
            PADDING
        };
        if !layout.tiny {
            let badge_width = if layout.compact { 68.0 } else { 78.0 };
            rounded(
                sugarloaf,
                card.x + inset,
                card.y + inset,
                badge_width,
                BADGE_HEIGHT,
                severity,
                7.0,
            );
            // Light palettes darken the severity fill, so derive ink from it.
            let badge = DrawOpts {
                font_size: CAPTION_FONT_SIZE,
                color: color_u8(readable_on(theme.background, severity)),
                bold: true,
                ..DrawOpts::default()
            };
            let label_width = sugarloaf.text_mut().measure(severity_label, &badge);
            sugarloaf.text_mut().draw(
                card.x + inset + ((badge_width - label_width) / 2.0).max(0.0),
                card.y + inset + (BADGE_HEIGHT - CAPTION_FONT_SIZE) / 2.0,
                severity_label,
                &badge,
            );
            if !layout.compact {
                let title = DrawOpts {
                    font_size: 16.0,
                    color: color_u8(theme.text),
                    bold: true,
                    ..DrawOpts::default()
                };
                sugarloaf.text_mut().draw(
                    card.x + inset + badge_width + 12.0,
                    card.y + inset + 3.0,
                    "Automexia needs attention",
                    &title,
                );
            }

            let body = DrawOpts {
                font_size: 12.5,
                color: color_u8(theme.text),
                ..DrawOpts::default()
            };
            let body_x = card.x + inset;
            let body_y = card.y + if layout.compact { 51.0 } else { HEADER_HEIGHT };
            let available_width = (card.width - inset * 2.0).max(1.0);
            let lines = self.body_lines(available_width);
            let cut = lines.len() > layout.visible_lines;
            for (index, line) in lines.iter().take(layout.visible_lines).enumerate() {
                let line = if cut && index + 1 == layout.visible_lines {
                    std::borrow::Cow::Owned(format!("{line} …"))
                } else {
                    std::borrow::Cow::Borrowed(line.as_str())
                };
                let line = elide_end(sugarloaf, &line, available_width, &body);
                sugarloaf.text_mut().draw(
                    body_x,
                    body_y + index as f32 * LINE_HEIGHT,
                    &line,
                    &body,
                );
            }
        }

        let close_fill = if self.hovered_button == Some(AssistantOverlayAction::Close) {
            theme.raised
        } else {
            theme.surface
        };
        rounded(
            sugarloaf,
            layout.close.x,
            layout.close.y,
            layout.close.width,
            layout.close.height,
            close_fill,
            8.0,
        );
        let close = DrawOpts {
            font_size: 16.0,
            color: color_u8(theme.text),
            bold: true,
            ..DrawOpts::default()
        };
        sugarloaf.text_mut().draw(
            layout.close.x + 9.0,
            layout.close.y + 5.0,
            "×",
            &close,
        );

        let docs_fill = if self.hovered_button == Some(AssistantOverlayAction::OpenDocs) {
            theme.raised
        } else {
            theme.surface
        };
        rounded(
            sugarloaf,
            layout.docs.x,
            layout.docs.y,
            layout.docs.width,
            layout.docs.height,
            docs_fill,
            8.0,
        );
        let docs = DrawOpts {
            font_size: if layout.tiny { 11.0 } else { 12.5 },
            color: color_u8(theme.accent),
            bold: true,
            ..DrawOpts::default()
        };
        let docs_label = if layout.tiny {
            "Help"
        } else {
            "↗  Open troubleshooting guide   D"
        };
        sugarloaf.text_mut().draw(
            layout.docs.x + 12.0,
            layout.docs.y + (layout.docs.height - docs.font_size) * 0.5,
            docs_label,
            &docs,
        );
        sugarloaf.end_modal_layer();
    }
}

/// Break `report` into at most `limit` lines of `columns` characters, between
/// words where possible. Lines that fit are kept as written.
fn wrap_report(report: &str, columns: usize, limit: usize) -> Vec<String> {
    let columns = columns.max(1);
    let mut lines = Vec::new();
    for source in report.lines() {
        let mut rest = source;
        loop {
            if lines.len() >= limit {
                return lines;
            }
            let Some((end, _)) = rest.char_indices().nth(columns) else {
                lines.push(rest.to_owned());
                break;
            };
            let at = if rest[end..].starts_with(' ') {
                end
            } else {
                rest[..end].rfind(' ').filter(|at| *at > 0).unwrap_or(end)
            };
            lines.push(rest[..at].trim_end().to_owned());
            rest = rest[at..].trim_start();
        }
    }
    lines
}

fn rounded(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
    radius: f32,
) {
    sugarloaf.rounded_rect(None, x, y, width, height, color, 0.1, radius, ORDER);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active_overlay() -> AssistantOverlay {
        let mut overlay = AssistantOverlay::default();
        overlay.set_error(RioError {
            level: RioErrorLevel::Warning,
            report: rio_backend::error::RioErrorType::ConfigurationNotFound,
        });
        overlay
    }

    #[test]
    fn long_reports_wrap_between_words_and_keep_short_lines_as_written() {
        assert_eq!(
            wrap_report("  |\n\nalpha beta gamma", 10, 9),
            ["  |", "", "alpha beta", "gamma"]
        );
        assert_eq!(wrap_report("abcdefgh", 3, 9), ["abc", "def", "gh"]);
        assert_eq!(wrap_report("ééé ééé", 3, 9), ["ééé", "ééé"]);
        // Work is bounded however long the report is.
        assert_eq!(wrap_report(&"word ".repeat(100_000), 10, 4).len(), 4);
    }

    #[test]
    fn a_longer_report_grows_the_card_within_the_window() {
        let mut overlay = active_overlay();
        let usual = overlay.layout((800.0, 600.0, 1.0));
        overlay.set_error(RioError {
            level: RioErrorLevel::Warning,
            report: rio_backend::error::RioErrorType::InvalidConfigurationTheme(
                "Theme \"x\" was not found. ".repeat(20),
            ),
        });
        let grown = overlay.layout((800.0, 600.0, 1.0));
        assert!(grown.card.height > usual.card.height);
        assert!(grown.visible_lines > usual.visible_lines);
        let short = overlay.layout((800.0, 260.0, 1.0));
        assert!(short.card.height <= 260.0);
        assert!(short.visible_lines < grown.visible_lines);
    }

    #[test]
    fn diagnostic_surface_fits_minimum_window() {
        let overlay = active_overlay();
        for dimensions in [(300.0, 200.0, 1.0), (180.0, 90.0, 1.0), (600.0, 400.0, 2.0)] {
            let layout = overlay.layout(dimensions);
            let viewport =
                Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
            assert!(layout.card.x >= 0.0 && layout.card.y >= 0.0);
            assert!(layout.card.x + layout.card.width <= viewport.width);
            assert!(layout.card.y + layout.card.height <= viewport.height);
        }
    }

    #[test]
    fn diagnostic_surface_is_dpi_invariant() {
        let overlay = active_overlay();
        let a = overlay.layout((600.0, 400.0, 1.0));
        let b = overlay.layout((1_200.0, 800.0, 2.0));
        assert_eq!(a.card, b.card);
        assert_eq!(a.close, b.close);
        assert_eq!(a.docs, b.docs);
    }

    #[test]
    fn normal_controls_meet_minimum_pointer_target() {
        let overlay = active_overlay();
        let layout = overlay.layout((800.0, 600.0, 1.0));
        assert!(layout.close.width >= 24.0 && layout.close.height >= 24.0);
        assert!(layout.docs.width >= 24.0 && layout.docs.height >= 24.0);
    }

    #[test]
    fn hit_test_distinguishes_controls_card_and_terminal_exterior() {
        let overlay = active_overlay();
        let dimensions = (800.0, 600.0, 1.0);
        let layout = overlay.layout(dimensions);
        assert_eq!(
            overlay.hit_test(layout.close.x + 1.0, layout.close.y + 1.0, dimensions),
            Ok(Some(AssistantOverlayAction::Close))
        );
        assert_eq!(
            overlay.hit_test(layout.docs.x + 1.0, layout.docs.y + 1.0, dimensions),
            Ok(Some(AssistantOverlayAction::OpenDocs))
        );
        assert_eq!(
            overlay.hit_test(layout.card.x + 2.0, layout.card.y + 2.0, dimensions),
            Ok(None)
        );
        assert_eq!(overlay.hit_test(0.0, 0.0, dimensions), Err(()));
    }
}
