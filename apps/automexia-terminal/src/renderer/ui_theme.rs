//! Shared liquid-hacker tokens for renderer-owned application chrome.
//!
//! Terminal cells and application-provided ANSI colors remain authoritative.
//! These tokens are only for Automexia-owned cards, controls, and diagnostics.

use automexia_ui_model::{ensure_contrast, MIN_TEXT_CONTRAST};

// Fallback accents, used only when no terminal palette is resolved. A palette
// projection replaces them with the configured ANSI colors.
pub(crate) const BRAND_CYAN: [f32; 4] = [0.2216, 0.7431, 0.9745, 1.0];
pub(crate) const BRAND_BLUE: [f32; 4] = [0.3784, 0.649, 0.9824, 1.0];
pub(crate) const BRAND_PURPLE: [f32; 4] = [0.6569, 0.5471, 0.9824, 1.0];
pub(crate) const BRAND_GREEN: [f32; 4] = [0.2059, 0.8294, 0.602, 1.0];
pub(crate) const BRAND_AMBER: [f32; 4] = [0.9863, 0.751, 0.1431, 1.0];
pub(crate) const BRAND_RED: [f32; 4] = [0.9745, 0.4451, 0.4451, 1.0];

// Overlays paint only their opaque cards and local shadows. Keep the live
// terminal visible outside those bounds; there is no viewport scrim.
// [`UiTheme::modal_shadow`] softens this for light palettes.
const MODAL_SHADOW_ALPHA: f32 = 0.34;
/// Anchored popovers (search, suggestions, tab picker) sit one step below modals.
pub(crate) const POPOVER_SHADOW_ALPHA: f32 = 0.26;
/// A black shadow that reads as depth on a dark canvas reads as a grey frame
/// on a light one, so light palettes keep only this share of the opacity.
const LIGHT_SHADOW_SHARE: f32 = 0.3;
#[cfg(test)]
pub(crate) const CARD: [f32; 4] = [0.0451, 0.0647, 0.0882, 1.0];
#[cfg(test)]
pub(crate) const SURFACE: [f32; 4] = [0.0725, 0.1, 0.1314, 1.0];
#[cfg(test)]
pub(crate) const SURFACE_RAISED: [f32; 4] = [0.1078, 0.1471, 0.1902, 1.0];
/// Decorative edges must not substitute for the brighter focus/selection cue.
#[cfg(test)]
pub(crate) const BORDER: [f32; 4] = [0.1549, 0.2059, 0.2569, 1.0];
#[cfg(test)]
pub(crate) const OUTLINE: [f32; 4] = [0.3588, 0.7235, 0.9627, 1.0];
#[cfg(test)]
pub(crate) const TEXT: [f32; 4] = [0.9039, 0.9196, 0.9431, 1.0];
#[cfg(test)]
pub(crate) const MUTED_TEXT: [f32; 4] = [0.5824, 0.6294, 0.6922, 1.0];

// One radius per role: cards, popovers, controls and keycaps.
pub(crate) const CARD_RADIUS: f32 = 12.0;
pub(crate) const POPOVER_RADIUS: f32 = 10.0;
pub(crate) const CONTROL_RADIUS: f32 = 8.0;
pub(crate) const KEYCAP_RADIUS: f32 = 5.0;

// One type scale for application chrome, in logical pixels. Terminal cells keep
// the configured font size; these steps only size Automexia-owned labels.
/// Keycaps, status badges, counters and footers.
pub(crate) const CAPTION_FONT_SIZE: f32 = 11.0;
/// Field labels, shortcut hints and secondary rows.
pub(crate) const LABEL_FONT_SIZE: f32 = 12.0;
/// Primary rows and body copy.
pub(crate) const BODY_FONT_SIZE: f32 = 13.5;
/// Input text and section titles.
pub(crate) const TITLE_FONT_SIZE: f32 = 15.0;
/// Dialog headings.
pub(crate) const HEADING_FONT_SIZE: f32 = 17.0;

/// Static chrome plates are flat: one hairline edge and one opaque fill. They
/// are resolved into ordinary bounded primitives shared by the CPU and GPU
/// renderers, and never sample, blur, or animate terminal contents.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GlassLayer {
    pub rect: [f32; 4],
    pub radius: f32,
    pub color: [f32; 4],
}

pub(crate) fn glass_layers(
    rect: [f32; 4],
    radius: f32,
    fill: [f32; 4],
    edge: [f32; 4],
) -> Option<[GlassLayer; 2]> {
    let [x, y, width, height] = rect;
    if !rect.iter().all(|value| value.is_finite())
        || !radius.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !(x + width).is_finite()
        || !(y + height).is_finite()
    {
        return None;
    }
    let radius = radius.clamp(0.0, width.min(height) * 0.5);
    let inset = 1.0_f32.min(width * 0.5).min(height * 0.5);
    let inner = [
        x + inset,
        y + inset,
        width - inset * 2.0,
        height - inset * 2.0,
    ];
    Some([
        GlassLayer {
            rect,
            radius,
            color: edge,
        },
        GlassLayer {
            rect: inner,
            radius: (radius - inset).max(0.0),
            color: fill,
        },
    ])
}

pub(crate) fn draw_glass(
    sugarloaf: &mut rio_backend::sugarloaf::Sugarloaf,
    rect: [f32; 4],
    radius: f32,
    fill: [f32; 4],
    edge: [f32; 4],
    order: u8,
) {
    if let Some(layers) = glass_layers(rect, radius, fill, edge) {
        for layer in layers {
            let [x, y, width, height] = layer.rect;
            sugarloaf.rounded_rect(
                None,
                x,
                y,
                width,
                height,
                layer.color,
                0.05,
                layer.radius,
                order,
            );
        }
    }
}

/// Coloured, wrapping hints for UI-owned shortcut strings, never user feedback.
pub(crate) fn draw_shortcut_hint(
    text: &mut rio_backend::sugarloaf::text::Text,
    bounds: [f32; 4],
    value: &str,
    font: f32,
    theme: UiTheme,
) {
    use rio_backend::sugarloaf::text::DrawOpts;
    let [left, top, width, height] = bounds;
    let mut x = left;
    let mut y = top;
    for (index, part) in value.split(" | ").enumerate() {
        let options = DrawOpts {
            font_size: font,
            bold: true,
            ..DrawOpts::default()
        };
        let measured = text.measure(part, &options);
        let separator = text.measure(" | ", &options);
        let wrap = index > 0 && x + measured + separator > left + width;
        if wrap {
            x = left;
            y += font * 1.5;
        }
        if y + font > top + height {
            break;
        }
        let mut draw = |value: &str, color: [f32; 4], bold: bool| {
            let options = DrawOpts {
                font_size: font,
                color: color_u8(color),
                bold,
                ..DrawOpts::default()
            };
            text.draw_clipped(x, y, value, &options, bounds);
            x += text.measure(value, &options);
        };
        if index > 0 && !wrap {
            draw(" | ", theme.muted_text, false);
        }
        if let Some((key, action)) = part.split_once(':') {
            let accent =
                ensure_contrast(theme.accent, theme.raised, MIN_TEXT_CONTRAST + 0.1);
            draw(key, accent, true);
            draw(":", accent, true);
            draw(action, theme.text, false);
        } else {
            draw(
                part,
                if part == "Saved" {
                    ensure_contrast(theme.success, theme.raised, MIN_TEXT_CONTRAST + 0.1)
                } else {
                    theme.text
                },
                false,
            );
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UiTheme {
    pub(crate) background: [f32; 4],
    pub(crate) surface: [f32; 4],
    pub(crate) raised: [f32; 4],
    pub(crate) border: [f32; 4],
    pub(crate) outline: [f32; 4],
    pub(crate) text: [f32; 4],
    pub(crate) muted_text: [f32; 4],
    pub(crate) accent: [f32; 4],
    pub(crate) blue: [f32; 4],
    pub(crate) purple: [f32; 4],
    pub(crate) success: [f32; 4],
    pub(crate) warning: [f32; 4],
    pub(crate) danger: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UiAccent {
    Cyan,
    Blue,
    Purple,
    Success,
    Warning,
    Danger,
}

impl UiAccent {
    pub(crate) fn color(self, theme: &UiTheme) -> [f32; 4] {
        match self {
            Self::Cyan => theme.accent,
            Self::Blue => theme.blue,
            Self::Purple => theme.purple,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Danger => theme.danger,
        }
    }
}

impl UiTheme {
    /// One palette projection for every application-owned surface. Terminal
    /// semantic colors and explicit tag/table/output overrides are separate.
    pub(crate) fn from_colors(colors: &rio_backend::config::colors::Colors) -> Self {
        let mut theme = Self::resolve(
            colors.background.0,
            colors.foreground,
            colors.dim_foreground.unwrap_or(colors.foreground),
        );
        theme.accent = theme.label(colors.cyan);
        theme.blue = theme.label(colors.blue);
        theme.purple = theme.label(colors.magenta);
        theme.success = theme.label(colors.green);
        theme.warning = theme.label(colors.yellow);
        theme.danger = theme.label(colors.red);
        theme
    }

    /// The shadow under an application-owned overlay. `dark_alpha` is its
    /// opacity on a dark palette; a light palette gets a fraction of it.
    pub(crate) fn shadow(self, dark_alpha: f32) -> [f32; 4] {
        let share = if is_light(self.background) {
            LIGHT_SHADOW_SHARE
        } else {
            1.0
        };
        [0.0, 0.0, 0.0, dark_alpha * share]
    }

    /// The shadow under a modal card.
    pub(crate) fn modal_shadow(self) -> [f32; 4] {
        self.shadow(MODAL_SHADOW_ALPHA)
    }

    /// Keep labels legible across the card, input and selected-row surfaces.
    pub(crate) fn label(self, color: [f32; 4]) -> [f32; 4] {
        let candidate = readable_on(color, self.raised);
        if [self.background, self.surface, self.raised]
            .into_iter()
            .all(|surface| {
                automexia_ui_model::contrast_ratio(candidate, surface)
                    >= MIN_TEXT_CONTRAST + 0.05
            })
        {
            candidate
        } else {
            self.text
        }
    }

    /// Resolve stable application chrome while retaining configured foreground
    /// intent when it satisfies the project contrast floor.
    pub(crate) fn resolve(
        configured_background: [f32; 4],
        configured_foreground: [f32; 4],
        configured_muted: [f32; 4],
    ) -> Self {
        // Keep the selected palette's hue and light/dark character. These are
        // opaque application surfaces, so terminal opacity never makes dialogs transparent.
        let background = over(configured_background, [0.0, 0.0, 0.0, 0.0]);
        let light = is_light(background);
        let mut tint = if light { 0.0 } else { 1.0 };
        let (surface_lift, raised_lift, border_alpha) = chrome_lift(background);
        let mut raised = over(background, [tint, tint, tint, raised_lift]);
        let dark_ink = [0.0, 0.0, 0.0, 1.0];
        let light_ink = [1.0; 4];
        let anchor = if automexia_ui_model::contrast_ratio(dark_ink, background)
            > automexia_ui_model::contrast_ratio(light_ink, background)
        {
            dark_ink
        } else {
            light_ink
        };
        // Midtone imports can straddle the black/white contrast crossover.
        // Shade away from the readable ink so every surface shares safe labels.
        if automexia_ui_model::contrast_ratio(anchor, raised) < MIN_TEXT_CONTRAST + 0.05 {
            tint = 1.0 - anchor[0];
            raised = over(background, [tint, tint, tint, raised_lift]);
        }
        let surface = over(background, [tint, tint, tint, surface_lift]);
        let label = |color| {
            let candidate = chrome_label(color, raised);
            let minimum = |color| {
                [background, surface, raised]
                    .into_iter()
                    .map(|surface| automexia_ui_model::contrast_ratio(color, surface))
                    .fold(f32::INFINITY, f32::min)
            };
            if minimum(candidate) >= MIN_TEXT_CONTRAST + 0.1 {
                candidate
            } else {
                let dark = [0.0, 0.0, 0.0, 1.0];
                let light = [1.0; 4];
                if minimum(dark) > minimum(light) {
                    dark
                } else {
                    light
                }
            }
        };
        let muted_text = label(configured_muted);
        Self {
            background,
            surface,
            raised,
            border: over(
                background,
                [muted_text[0], muted_text[1], muted_text[2], border_alpha],
            ),
            outline: ensure_contrast(configured_muted, raised, 3.0),
            // Raised is the lowest-contrast surface. Resolve against it
            // with headroom for the Text API's 8-bit colour conversion.
            text: label(configured_foreground),
            muted_text,
            accent: label(BRAND_CYAN),
            blue: label(BRAND_BLUE),
            purple: label(BRAND_PURPLE),
            success: label(BRAND_GREEN),
            warning: label(BRAND_AMBER),
            danger: label(BRAND_RED),
        }
    }
}

/// Whether a canvas reads as light, so chrome darkens rather than lightens it.
fn is_light(background: [f32; 4]) -> bool {
    0.2126 * background[0] + 0.7152 * background[1] + 0.0722 * background[2] > 0.5
}

/// A canvas this close to pure black (below 1.06:1 against it, about `#0a0a0a`)
/// is an OLED canvas. The usual 2.5% and 6% lift leaves its cards, control
/// borders and selected rows at 1.04:1 and 1.10:1 against the canvas, so the
/// hierarchy of canvas, card and raised row nearly disappears. Such canvases get
/// a firmer 5% and 10% lift (1.08:1 and 1.19:1), which still leaves the muted
/// label 5.5:1 on the raised row, and a firmer border; every other palette
/// keeps the quieter ones.
const TRUE_BLACK_CONTRAST: f32 = 1.06;

/// Opacity of the tint over the canvas for the card (`surface`) and for raised
/// rows (`raised`), then the opacity of the muted ink that draws borders.
fn chrome_lift(background: [f32; 4]) -> (f32, f32, f32) {
    if automexia_ui_model::contrast_ratio(background, [0.0, 0.0, 0.0, 1.0])
        < TRUE_BLACK_CONTRAST
    {
        (0.05, 0.10, 0.22)
    } else {
        (0.025, 0.06, 0.16)
    }
}

pub(crate) fn readable_on(color: [f32; 4], surface: [f32; 4]) -> [f32; 4] {
    chrome_label(color, surface)
}

fn chrome_label(mut color: [f32; 4], surface: [f32; 4]) -> [f32; 4] {
    color[3] = 1.0;
    ensure_contrast(color, surface, MIN_TEXT_CONTRAST + 0.1)
}

#[inline]
pub(crate) fn over(background: [f32; 4], foreground: [f32; 4]) -> [f32; 4] {
    let alpha = foreground[3].clamp(0.0, 1.0);
    [
        foreground[0] * alpha + background[0] * (1.0 - alpha),
        foreground[1] * alpha + background[1] * (1.0 - alpha),
        foreground[2] * alpha + background[2] * (1.0 - alpha),
        1.0,
    ]
}

#[inline]
pub(crate) fn color_u8(color: [f32; 4]) -> [u8; 4] {
    [
        (color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (color[2].clamp(0.0, 1.0) * 255.0) as u8,
        (color[3].clamp(0.0, 1.0) * 255.0) as u8,
    ]
}

#[cfg(test)]
#[path = "ui_theme_tests.rs"]
mod polish_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_labels_remain_readable_on_raised_surfaces() {
        // A label safe on the card can fail when reused on a selected control.
        let theme = UiTheme::resolve([0.0; 4], [0.50; 4], [0.47; 4]);
        for surface in [theme.background, theme.surface, theme.raised] {
            for label in [theme.text, theme.muted_text] {
                assert!(
                    automexia_ui_model::contrast_ratio(label, surface)
                        >= MIN_TEXT_CONTRAST,
                    "shared label loses contrast on a surface"
                );
            }
        }
    }

    #[test]
    fn imported_midtones_keep_quantized_labels_readable_on_every_surface() {
        for byte in 0u8..=255 {
            let gray = f32::from(byte) / 255.0;
            let theme = UiTheme::resolve([gray, gray, gray, 1.0], [0.6; 4], [0.3; 4]);
            for surface in [theme.background, theme.surface, theme.raised] {
                let surface = color_u8(surface).map(|c| f32::from(c) / 255.0);
                for label in [theme.text, theme.muted_text] {
                    let label = color_u8(label).map(|c| f32::from(c) / 255.0);
                    assert!(
                        automexia_ui_model::contrast_ratio(label, surface)
                            >= MIN_TEXT_CONTRAST,
                        "unreadable chrome at gray {byte}"
                    );
                }
            }
        }
    }

    #[test]
    fn modal_tokens_are_opaque_and_text_meets_the_project_contrast_floor() {
        for (background, foreground, muted) in [
            (
                [0.01, 0.02, 0.03, 1.0],
                [0.9, 0.94, 0.98, 1.0],
                [0.45, 0.52, 0.58, 1.0],
            ),
            (
                [0.98, 0.98, 0.97, 1.0],
                [0.08, 0.08, 0.09, 1.0],
                [0.35, 0.35, 0.38, 1.0],
            ),
        ] {
            let theme = UiTheme::resolve(background, foreground, muted);
            assert_eq!(theme.background[3], 1.0);
            assert_eq!(theme.surface[3], 1.0);
            assert_eq!(theme.raised[3], 1.0);
            assert!(
                automexia_ui_model::contrast_ratio(theme.text, theme.background)
                    >= MIN_TEXT_CONTRAST
            );
            assert!(
                automexia_ui_model::contrast_ratio(theme.muted_text, theme.background)
                    >= MIN_TEXT_CONTRAST
            );
        }
    }

    #[test]
    fn source_over_is_bounded_and_preserves_opaque_output() {
        assert_eq!(
            over([0.2, 0.4, 0.6, 1.0], [1.0, 0.0, 0.0, 0.0]),
            [0.2, 0.4, 0.6, 1.0]
        );
        assert_eq!(over([0.2; 4], [0.8, 0.7, 0.6, 1.0]), [0.8, 0.7, 0.6, 1.0]);
    }
}
