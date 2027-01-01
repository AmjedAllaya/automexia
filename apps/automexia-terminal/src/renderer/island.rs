// Copyright (c) 2023-present, Raphael Amorim.
//
// This source code is licensed under the MIT license found in the
// LICENSE file in the root directory of this source tree.
//
// island.rs was originally retired from boo editor
// which is licensed under MIT license.

use crate::context::attention::Marker;
use crate::context::ContextManager;
use crate::renderer::agent_status;
use crate::renderer::helpers::spring::Spring;
use crate::renderer::responsive::{ChromeMetrics, Viewport};
use crate::renderer::tab_menu::{self, TabMenuLayout, TabMenuTarget};
use crate::renderer::tab_sidebar::{self, TabEntry, TabSidebar};
use crate::renderer::ui_theme::{
    color_u8 as theme_color_u8, draw_glass, glass_layers, over as opaque_over, UiTheme,
    CAPTION_FONT_SIZE, CONTROL_RADIUS, LABEL_FONT_SIZE, POPOVER_RADIUS,
    POPOVER_SHADOW_ALPHA,
};
use rio_backend::config::presentation::{
    WindowControlProfile, WindowControlSize, WindowControlSpacing, WindowControlStyle,
    WindowControlWeight, WindowControlsAppearance,
};
use rio_backend::event::{EventProxy, ProgressReport, ProgressState};
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::{Attributes, Sugarloaf};
use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::time::Instant;

/// Native liquid-hacker title/tab row height in logical pixels.
#[cfg(test)]
pub const ISLAND_HEIGHT: f32 = 44.0;
const PROGRESS_BAR_HEIGHT: f32 = 3.0;

const PROGRESS_BAR_TIMEOUT_SECS: u64 = 15;

const TAB_PADDING_X: f32 = 16.0;
const PROFILE_TITLE_OFFSET_X: f32 = 18.0;
#[cfg(test)]
const TAB_GAP: f32 = 7.0;
#[cfg(test)]
const TAB_INSET_Y: f32 = 5.0;
const TAB_RADIUS: f32 = CONTROL_RADIUS;
const TITLE_ELLIPSIS: char = '…';
const DRAG_THRESHOLD: f32 = 4.0;
const DRAG_ANIMATION_LENGTH: f32 = 0.15;
const DRAG_MAX_DT: f32 = 0.05;
const ISLAND_MARGIN_RIGHT: f32 = 8.0;

const PICKER_INPUT_FONT_SIZE: f32 = LABEL_FONT_SIZE;
const PICKER_MAX_RENAME_BYTES: usize = 256;
#[derive(Clone, Copy)]
struct PickerRenderContext {
    tab_x: f32,
    tab_width: f32,
    header_height: f32,
    logical_width: f32,
    theme: UiTheme,
    current: Option<[f32; 4]>,
}

/// One hint line under the rename field.
const fn picker_footer(roomy: bool) -> &'static str {
    let command = matches!(
        crate::bindings::registry::platform_family(),
        automexia_keybindings::PlatformFamily::Macos
    );
    match (command, roomy) {
        (true, true) => "Cmd+0–8 color · Enter rename · Esc close",
        (true, false) => "Cmd+0–8 color · Esc close",
        (false, true) => "Alt+0–8 color · Enter rename · Esc close",
        (false, false) => "Alt+0–8 color · Esc close",
    }
}

fn bounded_rename(value: &str) -> String {
    let mut result = String::new();
    for ch in value.chars().filter(|ch| !ch.is_control()) {
        if result.len() + ch.len_utf8() > PICKER_MAX_RENAME_BYTES {
            break;
        }
        result.push(ch);
    }
    result
}

fn push_bounded_rename(target: &mut String, value: &str) {
    for ch in value.chars().filter(|ch| !ch.is_control()) {
        if target.len() + ch.len_utf8() > PICKER_MAX_RENAME_BYTES {
            break;
        }
        target.push(ch);
    }
}

/// The "no color" chip and the eight colors, each with its number key.
fn draw_tab_color_chips(
    sugarloaf: &mut Sugarloaf,
    layout: &TabMenuLayout,
    theme: UiTheme,
    current: Option<[f32; 4]>,
) {
    let digit = DrawOpts {
        font_size: 10.0,
        color: theme_color_u8(theme.muted_text),
        ..DrawOpts::default()
    };
    const DIGITS: [&str; tab_menu::CHOICES] =
        ["0", "1", "2", "3", "4", "5", "6", "7", "8"];
    for (choice, number) in DIGITS.iter().enumerate() {
        let [x, y, side, _] = layout.chip(choice);
        let (center_x, center_y) = (x + side * 0.5, y + side * 0.5);
        let dot = |sugarloaf: &mut Sugarloaf, size: f32, color: [f32; 4]| {
            sugarloaf.rounded_rect(
                None,
                center_x - size * 0.5,
                center_y - size * 0.5,
                size,
                size,
                color,
                0.0,
                size * 0.5,
                10,
            );
        };
        // A ring marks what the tab shows now.
        if tab_menu::is_current(choice, current) {
            dot(sugarloaf, side, theme.text);
            dot(sugarloaf, side - 3.0, theme.background);
        }
        if let Some(Some(color)) = tab_menu::choice_color(choice) {
            dot(sugarloaf, tab_menu::CHIP_DOT, color);
        } else {
            dot(sugarloaf, tab_menu::CHIP_DOT, theme.muted_text);
            dot(sugarloaf, tab_menu::CHIP_DOT - 3.0, theme.background);
            let reach = tab_menu::CHIP_DOT * 0.32;
            sugarloaf.line(
                center_x - reach,
                center_y + reach,
                center_x + reach,
                center_y - reach,
                1.5,
                0.0,
                theme.muted_text,
                10,
            );
        }
        let width = sugarloaf.text_mut().measure(number, &digit);
        sugarloaf
            .text_mut()
            .draw(center_x - width * 0.5, y + side + 1.0, number, &digit);
    }
}

/// Left margin on macOS to account for traffic light buttons
#[cfg(target_os = "macos")]
const ISLAND_MARGIN_LEFT_MACOS: f32 = 76.0;

const CLOSE_MARGIN_RIGHT: f32 = 14.0;
const CLOSE_MIN_ISLAND_WIDTH: f32 = 96.0;
const CLOSE_HOVER_HALF: f32 = 10.0;
const CLOSE_HOVER_CORNER_RADIUS: f32 = 5.0;
const CLOSE_HIT_HALF_WIDTH: f32 = 10.0;
const CLOSE_ALPHA_IDLE: f32 = 0.55;
const CLOSE_ALPHA_HOVER: f32 = 0.95;
const INACTIVE_CUSTOM_MUTE: f32 = 0.55;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeAction {
    NewTab,
    OpenPalette,
    Minimize,
    Maximize,
    CloseWindow,
}

const WINDOW_CONTROL_BUTTON_INSET_X: f32 = 5.0;
const WINDOW_CONTROL_BUTTON_INSET_Y: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct WindowControlRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WindowControlVisualLayout {
    buttons: [WindowControlRect; 3],
}

#[derive(Clone, Copy)]
pub(crate) struct WindowControlRenderContext {
    pub appearance: WindowControlsAppearance,
    pub theme: UiTheme,
    pub hover: Option<ChromeAction>,
    pub pressed: Option<ChromeAction>,
    pub maximized: bool,
    pub focused: bool,
    pub header_height: f32,
    pub controls_x: f32,
    pub button_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowControlGlyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn window_control_visual_layout(
    header_height: f32,
    controls_x: f32,
    button_width: f32,
    style: WindowControlStyle,
    profile: WindowControlProfile,
) -> WindowControlVisualLayout {
    let scale = match profile.size.unwrap_or_default() {
        WindowControlSize::Compact => 0.8,
        WindowControlSize::Standard => 1.0,
        WindowControlSize::Large => 1.12,
    };
    let mut width = ((button_width - WINDOW_CONTROL_BUTTON_INSET_X * 2.0) * scale)
        .clamp(4.0, button_width - 2.0);
    let mut height = ((header_height - WINDOW_CONTROL_BUTTON_INSET_Y * 2.0) * scale)
        .clamp(4.0, header_height - 4.0);
    if style == WindowControlStyle::Circles {
        width = width.min(height);
        height = width;
    }
    let spacing_offset: f32 = match profile.spacing.unwrap_or_default() {
        WindowControlSpacing::Tight => -6.0,
        WindowControlSpacing::Balanced => 0.0,
        WindowControlSpacing::Airy => 6.0,
    };
    // Keep the painted buttons inside their existing click and accessibility slots.
    let inset = (button_width - width) * 0.5;
    let max_offset = (inset - 1.0).max(0.0);
    let offset = spacing_offset.clamp(-max_offset, max_offset);
    let buttons = std::array::from_fn(|index| WindowControlRect {
        x: controls_x
            + index as f32 * button_width
            + inset
            + (index as f32 - 1.0) * offset,
        y: (header_height - height) * 0.5,
        width,
        height,
    });
    WindowControlVisualLayout { buttons }
}

fn window_control_accent(action: ChromeAction, theme: UiTheme) -> [f32; 4] {
    match action {
        ChromeAction::Minimize => theme.accent,
        ChromeAction::Maximize => theme.purple,
        ChromeAction::CloseWindow => theme.danger,
        ChromeAction::NewTab | ChromeAction::OpenPalette => theme.blue,
    }
}

fn window_control_glyph(action: ChromeAction, maximized: bool) -> WindowControlGlyph {
    match action {
        ChromeAction::Minimize => WindowControlGlyph::Minimize,
        ChromeAction::Maximize if maximized => WindowControlGlyph::Restore,
        ChromeAction::Maximize => WindowControlGlyph::Maximize,
        ChromeAction::CloseWindow => WindowControlGlyph::Close,
        ChromeAction::NewTab | ChromeAction::OpenPalette => {
            unreachable!("tab actions are not window caption controls")
        }
    }
}

pub(crate) fn window_control_release_matches(
    pressed: ChromeAction,
    released_over: Option<ChromeAction>,
) -> bool {
    released_over == Some(pressed)
}

pub(crate) fn window_control_color_defaults(
    theme: UiTheme,
    style: WindowControlStyle,
) -> [[f32; 4]; 5] {
    let background = match style {
        WindowControlStyle::Soft => muted_alpha(theme.text, 0.045),
        WindowControlStyle::Glass => muted_alpha(theme.accent, 0.065),
        WindowControlStyle::Outline => muted_alpha(theme.text, 0.0),
        WindowControlStyle::Circles => muted_alpha(theme.text, 0.08),
    };
    [
        theme.accent,
        theme.purple,
        theme.danger,
        background,
        muted_alpha(
            theme.border,
            if style == WindowControlStyle::Outline {
                0.85
            } else {
                0.40
            },
        ),
    ]
}

fn window_control_colors(
    theme: UiTheme,
    style: WindowControlStyle,
    profile: WindowControlProfile,
    action: ChromeAction,
    hovered: bool,
    pressed: bool,
    focused: bool,
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let defaults = window_control_color_defaults(theme, style);
    let accent = match action {
        ChromeAction::Minimize => profile.minimize.map(|v| v.to_color_array()),
        ChromeAction::Maximize => profile.maximize.map(|v| v.to_color_array()),
        ChromeAction::CloseWindow => profile.close.map(|v| v.to_color_array()),
        _ => None,
    }
    .unwrap_or_else(|| window_control_accent(action, theme));
    let inactive = if focused {
        1.0
    } else {
        profile.inactive_opacity.map_or(0.65, |v| v.as_alpha())
    };
    let background = profile
        .background
        .map_or(defaults[3], |v| v.to_color_array());
    let mut fill = over(theme.surface, muted_alpha(background, inactive));
    let strength = profile.hover_strength.map_or(0.16, |v| v.as_alpha());
    if hovered {
        // A pressed control always has feedback, even with hover tint disabled.
        fill = over(
            fill,
            muted_alpha(
                accent,
                if pressed {
                    (strength + 0.12).min(1.0)
                } else {
                    strength
                },
            ),
        );
    }
    let border = profile.border.map_or(defaults[4], |v| v.to_color_array());
    let edge = over(fill, muted_alpha(border, inactive));
    let glyph = over(fill, muted_alpha(accent, inactive));
    (fill, edge, super::ui_theme::readable_on(glyph, fill))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalTabAction {
    Select(usize),
    Close(usize),
    New,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LocalTabGeometry {
    index: usize,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LocalTabStripLayout {
    count: usize,
    first_x: f32,
    y: f32,
    tab_width: f32,
    height: f32,
    gap: f32,
    add_x: f32,
    add_width: f32,
}

pub(crate) fn header_theme(
    theme: &UiTheme,
    appearance: rio_backend::config::presentation::HeaderAppearance,
    background: [f32; 4],
) -> UiTheme {
    let rgba = |v: rio_backend::config::presentation::Rgba| {
        v.bytes().map(|v| f32::from(v) / 255.0)
    };
    let rgb = |v: rio_backend::config::presentation::Rgb| {
        v.rgba_bytes().map(|v| f32::from(v) / 255.0)
    };
    let fill = appearance.background.map_or(theme.surface, rgba);
    let mut result = if appearance.background.is_some() {
        UiTheme::resolve(
            opaque_over(background, fill),
            appearance.text.map_or(theme.text, rgb),
            appearance.inactive_text.map_or(theme.muted_text, rgb),
        )
    } else {
        *theme
    };
    // Resolve semantic inks against the actual header/button surfaces, before
    // retaining the user's raw alpha for painting the header itself.
    result.text = result.label(appearance.text.map_or(theme.text, rgb));
    result.muted_text =
        result.label(appearance.inactive_text.map_or(theme.muted_text, rgb));
    result.accent = result.label(theme.accent);
    result.blue = result.label(theme.blue);
    result.purple = result.label(theme.purple);
    result.success = result.label(theme.success);
    result.warning = result.label(theme.warning);
    result.danger = result.label(theme.danger);
    result.border = appearance.border.map_or(result.border, rgba);
    result.surface = fill;
    result
}

#[cfg(test)]
#[test]
fn header_override_labels_contrast_with_the_actual_surface() {
    let base = UiTheme::resolve([0.01, 0.02, 0.03, 1.0], [0.9; 4], [0.6; 4]);
    let appearance = rio_backend::config::presentation::HeaderAppearance {
        background: Some(rio_backend::config::presentation::Rgba::from_bytes(
            [255; 4],
        )),
        ..Default::default()
    };
    let header = header_theme(&base, appearance, base.background);
    assert!(automexia_ui_model::contrast_ratio(header.muted_text, header.surface) >= 4.5);
}

#[cfg(test)]
#[test]
fn header_custom_colors_keep_labels_readable_at_intermediate_alpha() {
    use rio_backend::config::presentation::{HeaderAppearance, Rgb, Rgba};
    for background in [[0.02, 0.04, 0.08, 1.0], [0.97, 0.96, 0.94, 1.0]] {
        let base = UiTheme::resolve(background, [0.5; 4], [0.5; 4]);
        for color in [
            [0, 0, 0],
            [255, 255, 255],
            [128, 128, 128],
            [235, 90, 45],
            [45, 150, 230],
        ] {
            for alpha in [0, 51, 102, 153, 204, 255] {
                let appearance = HeaderAppearance {
                    background: Some(Rgba::from_bytes([
                        color[0], color[1], color[2], alpha,
                    ])),
                    text: Some(Rgb::from_bytes(color)),
                    inactive_text: Some(Rgb::from_bytes(color)),
                    ..Default::default()
                };
                let resolved = header_theme(&base, appearance, background);
                let surface = opaque_over(background, resolved.surface);
                for label in [
                    resolved.text,
                    resolved.muted_text,
                    resolved.accent,
                    resolved.warning,
                    resolved.danger,
                ] {
                    let label = theme_color_u8(label).map(|v| f32::from(v) / 255.0);
                    for fill in [surface, resolved.raised] {
                        assert!(
                            automexia_ui_model::contrast_ratio(label, fill) >= 4.5,
                            "color {color:?} alpha {alpha}: {label:?} over {fill:?}"
                        );
                    }
                    assert_eq!(label[3], 1.0);
                }
                assert_eq!(resolved.surface[3], f32::from(alpha) / 255.0);
            }
        }
    }
}

impl LocalTabStripLayout {
    fn tab(self, index: usize) -> Option<LocalTabGeometry> {
        (index < self.count).then_some(LocalTabGeometry {
            index,
            x: self.first_x + index as f32 * (self.tab_width + self.gap),
            y: self.y,
            width: self.tab_width,
            height: self.height,
        })
    }

    fn add(self) -> LocalTabGeometry {
        LocalTabGeometry {
            index: self.count,
            x: self.add_x,
            y: self.y,
            width: self.add_width,
            height: self.height,
        }
    }
}

fn local_tab_strip_layout(rail: [f32; 4], count: usize) -> Option<LocalTabStripLayout> {
    if count <= 1
        || rail.iter().any(|value| !value.is_finite())
        || rail[2] <= 0.0
        || rail[3] <= 0.0
    {
        return None;
    }
    let margin = 4.0_f32.min(rail[2] * 0.08);
    let preferred_gap = 4.0_f32;
    let preferred_add_width = 28.0_f32;
    let usable = (rail[2] - margin * 2.0).max(1.0);
    let add_width = preferred_add_width.min(usable * 0.20);
    let gap = preferred_gap.min(((usable - add_width) / (count as f32 * 3.0)).max(0.0));
    let available = (usable - add_width - gap * count as f32).max(0.0);
    let tab_width = (available / count as f32).clamp(0.0, 190.0);
    let inset_y = 3.0_f32.min(rail[3] * 0.12);
    let y = rail[1] + inset_y;
    let height = (rail[3] - inset_y * 2.0).max(1.0);
    let first_x = rail[0] + margin;
    let add_x = first_x + count as f32 * (tab_width + gap);
    Some(LocalTabStripLayout {
        count,
        first_x,
        y,
        tab_width,
        height,
        gap,
        add_x,
        add_width,
    })
}

fn pane_local_tab_rail_logical_rect(
    panel_rect: [f32; 4],
    root_origin: [f32; 2],
    scale_factor: f32,
    count: usize,
) -> Option<[f32; 4]> {
    if !scale_factor.is_finite() || scale_factor <= f32::EPSILON {
        return None;
    }
    let rail = crate::layout::pane_tab_rail_rect(panel_rect, scale_factor, count)?;
    Some([
        (root_origin[0] + rail[0]) / scale_factor,
        (root_origin[1] + rail[1]) / scale_factor,
        rail[2] / scale_factor,
        rail[3] / scale_factor,
    ])
}

struct TabDrag {
    // Index of the dragged tab, follows the tab as it reorders.
    tab_index: usize,
    // Mouse x at press (unscaled), for the drag threshold.
    press_x: f32,
    // press_x − tab_left_x, keeps the grab point under the cursor.
    grab_offset: f32,
    // Latest unscaled mouse x.
    current_x: f32,
    // True once movement exceeded `DRAG_THRESHOLD`.
    started: bool,
}

pub(crate) fn fit_title_to_width<'a>(
    sugarloaf: &mut Sugarloaf,
    title: &'a str,
    max_width: f32,
    font_size: f32,
) -> Cow<'a, str> {
    let attrs = Attributes::default();
    fit_title_with_widths(title, max_width, |c| {
        sugarloaf.char_advance(c, attrs, font_size)
    })
}

fn fit_title_with_widths<'a>(
    title: &'a str,
    max_width: f32,
    mut char_width: impl FnMut(char) -> f32,
) -> Cow<'a, str> {
    let suffix_width = char_width(TITLE_ELLIPSIS);

    // `truncate_ix` tracks the last byte offset at which the prefix so
    // far still has room for the suffix. Updated before adding the next
    // char's width so the moment we detect overflow we already know
    // where to cut.
    let mut accumulated: f32 = 0.0;
    let mut truncate_ix: usize = 0;
    for (ix, c) in title.char_indices() {
        if accumulated + suffix_width <= max_width {
            truncate_ix = ix;
        }
        accumulated += char_width(c);
        if accumulated > max_width {
            let mut out = String::with_capacity(truncate_ix + TITLE_ELLIPSIS.len_utf8());
            out.push_str(&title[..truncate_ix]);
            out.push(TITLE_ELLIPSIS);
            return Cow::Owned(out);
        }
    }
    Cow::Borrowed(title)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStripLayout {
    pub left_margin: f32,
    pub tab_width: f32,
    pub tabs_width: f32,
    pub actions_x: f32,
    pub controls_x: f32,
    pub window_button_width: f32,
    pub show_app_button: bool,
    pub show_new_tab: bool,
    pub show_palette: bool,
    tab_gap: f32,
    tab_inset_y: f32,
    tab_padding_x: f32,
    title_font_size: f32,
    profile_icon_size: f32,
}

#[inline]
pub fn chrome_metrics(
    window_width: f32,
    window_height: f32,
    scale_factor: f32,
    appearance: rio_backend::config::presentation::HeaderAppearance,
) -> ChromeMetrics {
    let viewport = Viewport::from_physical(window_width, window_height, scale_factor);
    ChromeMetrics::for_viewport(viewport).with_header(viewport, appearance)
}

/// Compute the tab strip layout from the physical window width.
/// `max_tab_width` comes from `navigation.max-tab-width` (logical px).
#[cfg(test)]
pub fn tab_strip_layout(
    window_width: f32,
    scale_factor: f32,
    num_tabs: usize,
    max_tab_width: f32,
) -> TabStripLayout {
    tab_strip_layout_for_viewport(
        window_width,
        f32::MAX,
        scale_factor,
        num_tabs,
        max_tab_width,
    )
}

/// Runtime tab geometry uses both viewport axes so a very wide, very short
/// window cannot draw minimal controls while retaining comfortable hit boxes.
pub fn tab_strip_layout_for_viewport(
    window_width: f32,
    window_height: f32,
    scale_factor: f32,
    num_tabs: usize,
    max_tab_width: f32,
) -> TabStripLayout {
    let viewport = Viewport::from_physical(window_width, window_height, scale_factor);
    let metrics = ChromeMetrics::for_viewport(viewport);
    tab_strip_layout_with_metrics(
        viewport,
        metrics,
        num_tabs,
        max_tab_width,
        rio_backend::config::window::Decorations::default().uses_custom_controls(),
    )
}

fn tab_strip_layout_with_metrics(
    viewport: Viewport,
    metrics: ChromeMetrics,
    num_tabs: usize,
    max_tab_width: f32,
    custom_chrome: bool,
) -> TabStripLayout {
    #[cfg(target_os = "macos")]
    let left_margin = if custom_chrome {
        metrics.leading_width
    } else {
        ISLAND_MARGIN_LEFT_MACOS
    };
    #[cfg(not(target_os = "macos"))]
    let left_margin = metrics.leading_width;

    let controls_width = if custom_chrome {
        metrics.window_controls_width().min(viewport.width)
    } else {
        0.0
    };
    let controls_x = (viewport.width - controls_width).max(0.0);
    let available_width = viewport.width
        - ISLAND_MARGIN_RIGHT
        - left_margin
        - controls_width
        - metrics.trailing_gap
        - metrics.tab_actions_width();
    let tab_width =
        (available_width / num_tabs.max(1) as f32).clamp(0.0, max_tab_width.max(0.0));
    let tabs_width = tab_width * num_tabs as f32;
    TabStripLayout {
        left_margin,
        tab_width,
        tabs_width,
        actions_x: left_margin + tabs_width + metrics.tab_gap,
        controls_x,
        window_button_width: metrics.window_button_width,
        show_app_button: metrics.show_app_button
            && (custom_chrome || !cfg!(target_os = "macos")),
        show_new_tab: metrics.show_new_tab,
        show_palette: metrics.show_palette,
        tab_gap: metrics.tab_gap,
        tab_inset_y: metrics.tab_inset_y,
        tab_padding_x: metrics.tab_padding_x,
        title_font_size: metrics.title_font_size,
        profile_icon_size: metrics.profile_icon_size,
    }
}

struct IslandFills {
    inactive: [f32; 4],
    active: [f32; 4],
    outline: Option<[f32; 4]>,
    close_hover: [f32; 4],
}

fn island_fills(bg: [f32; 4]) -> IslandFills {
    let luminance = 0.2126 * bg[0] + 0.7152 * bg[1] + 0.0722 * bg[2];
    if luminance > 0.5 {
        IslandFills {
            inactive: over(bg, [0.0, 0.0, 0.0, 0.05]),
            active: over(bg, [1.0, 1.0, 1.0, 0.92]),
            outline: Some(over(bg, [0.0, 0.0, 0.0, 0.14])),
            close_hover: [0.0, 0.0, 0.0, 0.09],
        }
    } else {
        IslandFills {
            inactive: over(bg, [1.0, 1.0, 1.0, 0.045]),
            active: over(bg, [1.0, 1.0, 1.0, 0.10]),
            outline: Some(over(bg, [1.0, 1.0, 1.0, 0.22])),
            close_hover: [1.0, 1.0, 1.0, 0.14],
        }
    }
}

pub(crate) fn tab_background_defaults(bg: [f32; 4]) -> ([f32; 4], [f32; 4]) {
    let fills = island_fills(bg);
    (fills.active, fills.inactive)
}

#[inline]
fn over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
    // Chrome surfaces are resolved over the theme RGB, independently of the
    // native window's alpha. Raw user RGBA overrides remain separate paint.
    super::ui_theme::over(dst, src)
}

#[allow(clippy::too_many_arguments)]
fn draw_island(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    fill: [f32; 4],
    outline: Option<[f32; 4]>,
    punch: Option<[f32; 4]>,
    order: u8,
) {
    let base = punch.unwrap_or(fill);
    let fill = crate::renderer::ui_theme::over(base, fill);
    let edge = crate::renderer::ui_theme::over(base, outline.unwrap_or(fill));
    draw_glass(sugarloaf, [x, y, w, h], radius, fill, edge, order);
}

#[inline]
fn island_rect(
    slot_x: f32,
    tab_width: f32,
    header_height: f32,
    tab_gap: f32,
    tab_inset_y: f32,
) -> (f32, f32, f32, f32, f32) {
    let x = slot_x + tab_gap / 2.0;
    let w = (tab_width - tab_gap).max(0.0);
    let y = tab_inset_y;
    let h = (header_height - tab_inset_y * 2.0).max(0.0);
    let radius = TAB_RADIUS.min(w / 2.0).min(h / 2.0);
    (x, y, w, h, radius)
}

/// How much width a lone tab's title may occupy, in logical pixels.
///
/// `window_width` is physical, as `render` receives it, while everything
/// drawn is logical, the same conversion `tab_strip_layout` makes.
#[inline]
/// Where a tab's status marker sits: on the corner of its profile icon, or at
/// the top of a tab too narrow to show one.
fn tab_marker_center(
    tab_x: f32,
    tab_width: f32,
    layout: &TabStripLayout,
    header_height: f32,
) -> [f32; 2] {
    let x = if tab_width >= 42.0 {
        tab_x + layout.tab_padding_x - 8.0 + layout.profile_icon_size
    } else {
        tab_x + tab_width / 2.0 + layout.profile_icon_size / 2.0
    };
    [x, (header_height - layout.profile_icon_size) / 2.0]
}

fn single_title_budget(window_width: f32, scale_factor: f32, left_margin: f32) -> f32 {
    ((window_width / scale_factor)
        - left_margin
        - ISLAND_MARGIN_RIGHT
        - TAB_PADDING_X * 2.0)
        .max(0.0)
}

/// Where a lone tab's title starts: centred on the strip, but never far
/// enough left to sit under the traffic lights on macOS. Physical in,
/// logical out, as above.
#[inline]
fn single_title_x(
    window_width: f32,
    scale_factor: f32,
    text_width: f32,
    left_margin: f32,
) -> f32 {
    (((window_width / scale_factor) - text_width) / 2.0).max(left_margin + TAB_PADDING_X)
}

#[inline]
fn close_button_center(island_x: f32, island_w: f32) -> Option<f32> {
    (island_w >= CLOSE_MIN_ISLAND_WIDTH)
        .then_some(island_x + island_w - CLOSE_MARGIN_RIGHT)
}

#[inline]
fn close_button_center_x(layout: &TabStripLayout, tab_index: usize) -> Option<f32> {
    let slot_x = layout.left_margin + tab_index as f32 * layout.tab_width;
    let ix = slot_x + layout.tab_gap / 2.0;
    let iw = (layout.tab_width - layout.tab_gap).max(0.0);
    close_button_center(ix, iw)
}

#[inline]
fn tab_close_hit_left(layout: &TabStripLayout) -> Option<f32> {
    let island_x = layout.tab_gap / 2.0;
    let island_width = (layout.tab_width - layout.tab_gap).max(0.0);
    close_button_center(island_x, island_width)
        .map(|center| center - CLOSE_HIT_HALF_WIDTH)
}

#[inline]
fn tab_title_budget(layout: &TabStripLayout) -> f32 {
    let title_start = layout.tab_padding_x + PROFILE_TITLE_OFFSET_X;
    let title_end = tab_close_hit_left(layout)
        .map(|close_left| close_left - 1.0)
        .unwrap_or(layout.tab_width - layout.tab_padding_x);
    (title_end - title_start).max(0.0)
}

#[inline]
pub fn close_button_hit(
    layout: &TabStripLayout,
    tab_index: usize,
    x_unscaled: f32,
) -> bool {
    close_button_center_x(layout, tab_index)
        .is_some_and(|cx| (x_unscaled - cx).abs() <= CLOSE_HIT_HALF_WIDTH)
}

fn draw_close_button(
    sugarloaf: &mut Sugarloaf,
    cx: f32,
    color: [f32; 4],
    hover: bool,
    center_y: f32,
    order: u8,
) {
    let cy = center_y;
    let alpha = if hover {
        CLOSE_ALPHA_HOVER
    } else {
        CLOSE_ALPHA_IDLE
    };
    let color = [color[0], color[1], color[2], color[3] * alpha];
    // Diagonal quad-lines are not consistently rasterized by every GPU
    // backend and can collapse into a filled square. A font-shaped multiply
    // mark is not present in every configured terminal font, so use the
    // universally available Latin X and let the glyph rasterizer antialias it.
    let glyph = "X";
    let font_size = 12.5;
    let opts = DrawOpts {
        font_size,
        color: color_u8(color),
        ..DrawOpts::default()
    };
    let ui = sugarloaf.text_mut();
    let glyph_width = ui.measure(glyph, &opts);
    ui.draw(
        cx - glyph_width * 0.5,
        cy - font_size * 0.5 - 1.0,
        glyph,
        &opts,
    );
    let _ = order;
}

pub struct Island {
    pub appearance: rio_backend::config::presentation::HeaderAppearance,
    pub hide_if_single: bool,
    /// Cap on tab width in logical px (`navigation.max-tab-width`).
    pub max_tab_width: f32,
    pub inactive_text_color: [f32; 4],
    pub active_text_color: [f32; 4],
    /// Current progress bar state
    progress_state: Option<ProgressState>,
    /// Current progress value (0-100)
    progress_value: Option<u8>,
    /// When the *current* state began. Reset only when transitioning into a
    /// new state, so the indeterminate animation phase is not yanked back to
    /// zero by repeated identical OSC 9;4 reports (issue #1509).
    progress_started_at: Option<Instant>,
    /// Last time we saw an OSC 9;4 report — bumped on every report, used by
    /// the stale-bar dismissal timer. Decoupled from `progress_started_at`
    /// for the same reason.
    progress_last_seen: Option<Instant>,
    /// Progress bar color
    pub progress_bar_color: [f32; 4],
    /// Progress bar error color
    pub progress_bar_error_color: [f32; 4],
    /// Which tab has the color picker open (None = closed)
    color_picker_tab: Option<usize>,
    pending_color_request: Option<usize>,
    /// Current rename input text while picker is open
    rename_input: String,
    /// The field was typed into; an untouched prefill never becomes a title.
    rename_edited: bool,
    /// Caret blink timer
    rename_caret_time: Instant,
    /// In-progress tab drag (reorder by dragging)
    drag: Option<TabDrag>,
    /// Per-tab x-offset springs: displaced tabs sliding into their slot
    /// and the released tab settling after a drag. Keyed by tab index.
    slide_springs: FxHashMap<usize, Spring>,
    /// Timestamp of the last spring advance, for per-frame dt.
    last_anim_frame: Instant,
    /// Cursor is over the active island's close button — draws the
    /// hover backdrop. Updated on every cursor move by `Screen`.
    close_hover: bool,
    chrome_hover: Option<ChromeAction>,
    chrome_pressed: Option<ChromeAction>,
    window_maximized: bool,
    custom_chrome: bool,
    /// Whether the tabs are asked for down the left side.
    pub vertical_tabs: bool,
    /// The list of tabs down the left side, while it is shown.
    pub(crate) sidebar: TabSidebar,
}

impl Island {
    pub fn new(
        inactive_text_color: [f32; 4],
        active_text_color: [f32; 4],
        hide_if_single: bool,
        max_tab_width: f32,
        custom_chrome: bool,
    ) -> Self {
        Self {
            appearance: Default::default(),
            hide_if_single,
            max_tab_width,
            inactive_text_color,
            active_text_color,
            progress_state: None,
            progress_value: None,
            progress_started_at: None,
            progress_last_seen: None,
            // Default progress bar color (blue-ish)
            progress_bar_color: [0.3, 0.6, 1.0, 1.0],
            // Default error color (red-ish)
            progress_bar_error_color: [1.0, 0.3, 0.3, 1.0],
            color_picker_tab: None,
            pending_color_request: None,
            rename_input: String::new(),
            rename_edited: false,
            rename_caret_time: Instant::now(),
            drag: None,
            slide_springs: FxHashMap::default(),
            last_anim_frame: Instant::now(),
            close_hover: false,
            chrome_hover: None,
            chrome_pressed: None,
            window_maximized: false,
            custom_chrome,
            vertical_tabs: false,
            sidebar: TabSidebar::default(),
        }
    }

    pub fn is_visible(&self, num_tabs: usize) -> bool {
        !self.hide_if_single || num_tabs != 1 || self.custom_chrome || self.vertical_tabs
    }

    /// Width of the list of tabs down the left side, in logical pixels; zero
    /// when the tabs are across the top.
    pub(crate) fn sidebar_width(&self, width: f32, scale: f32) -> f32 {
        tab_sidebar::width(self.vertical_tabs, width / scale.max(f32::EPSILON))
    }

    fn sidebar_tabs(
        &self,
        context_manager: &ContextManager<EventProxy>,
    ) -> Vec<TabEntry> {
        let current = context_manager.current_index();
        (0..context_manager.len())
            .map(|index| TabEntry {
                title: self.shown_title(context_manager, index),
                color: context_manager.custom_color(index),
                marker: context_manager.tab_marker(index),
                current: index == current,
                panes: context_manager.tab_panes(index),
            })
            .collect()
    }

    /// Where the menu of a tab opens: the tab's left edge and width, and the
    /// menu's top. `None` when the tab is not on screen or the menu would not
    /// fit.
    fn menu_anchor(
        &self,
        tab: usize,
        (width, height, scale): (f32, f32, f32),
        count: usize,
    ) -> Option<(f32, f32, f32)> {
        let header = chrome_metrics(width, height, scale, self.appearance).header_height;
        let logical_width = width / scale.max(f32::EPSILON);
        let logical_height = height / scale.max(f32::EPSILON);
        if tab >= count || !TabMenuLayout::fits(logical_width, logical_height, header) {
            return None;
        }
        if self.sidebar_width(width, scale) > 0.0 {
            // Under the row, moved up as far as needed to be seen whole.
            let [x, y, row_width, row_height] = self.sidebar.tab_row(tab)?;
            let menu = TabMenuLayout::new(x, row_width, header, logical_width).bounds[3];
            let top = (y + row_height)
                .min(logical_height - menu - 8.0)
                .max(header);
            return Some((x, row_width, top));
        }
        let layout =
            self.tab_strip_layout(width, height, scale, count, self.max_tab_width);
        let x = layout.left_margin + tab as f32 * layout.tab_width;
        Some((x, layout.tab_width, header))
    }

    pub fn tab_strip_layout(
        &self,
        width: f32,
        height: f32,
        scale: f32,
        count: usize,
        max_width: f32,
    ) -> TabStripLayout {
        let metrics = chrome_metrics(width, height, scale, self.appearance);
        // With the tabs down the side, the actions start where they would.
        let count = if self.sidebar_width(width, scale) > 0.0 {
            0
        } else {
            count
        };
        let mut layout = tab_strip_layout_with_metrics(
            Viewport::from_physical(width, height, scale),
            metrics,
            count,
            max_width,
            self.custom_chrome,
        );
        if let Some(gap) = self.appearance.tab_gap {
            layout.tab_gap = gap.get().min(layout.tab_width * 0.25);
        }
        layout
    }

    pub fn update_appearance(
        &mut self,
        appearance: rio_backend::config::presentation::HeaderAppearance,
    ) {
        if self.appearance.height != appearance.height
            || self.appearance.tab_gap != appearance.tab_gap
            || self.appearance.font_size != appearance.font_size
        {
            self.cancel_drag();
            self.slide_springs.clear();
            self.chrome_hover = None;
            self.chrome_pressed = None;
            self.close_hover = false;
        }
        self.appearance = appearance;
    }

    pub fn chrome_action_at(
        &self,
        window_width: f32,
        window_height: f32,
        scale_factor: f32,
        num_tabs: usize,
        x: f32,
        y: f32,
    ) -> Option<ChromeAction> {
        if !self.is_visible(num_tabs) {
            return None;
        }
        let metrics =
            chrome_metrics(window_width, window_height, scale_factor, self.appearance);
        let viewport = Viewport::from_physical(window_width, window_height, scale_factor);
        if !x.is_finite()
            || !(0.0..viewport.width).contains(&x)
            || !(0.0..=metrics.header_height).contains(&y)
        {
            return None;
        }
        let layout = self.tab_strip_layout(
            window_width,
            window_height,
            scale_factor,
            num_tabs,
            self.max_tab_width,
        );
        let plus_x = layout.actions_x;
        if layout.show_new_tab && x >= plus_x && x <= plus_x + metrics.action_button_size
        {
            return Some(ChromeAction::NewTab);
        }
        if layout.show_palette
            && x > plus_x + metrics.action_button_size
            && x <= plus_x + metrics.action_button_size * 2.0
        {
            return Some(ChromeAction::OpenPalette);
        }
        if !self.custom_chrome {
            return None;
        }
        if x < layout.controls_x {
            return None;
        }
        let index =
            ((x - layout.controls_x) / layout.window_button_width).floor() as usize;
        match index {
            0 => Some(ChromeAction::Minimize),
            1 => Some(ChromeAction::Maximize),
            2 => Some(ChromeAction::CloseWindow),
            _ => None,
        }
    }

    /// Native semantics use the same caption slots and visibility as input.
    /// No tree is built unless an assistive client has activated the adapter.
    pub(crate) fn accessibility_controls(
        &self,
        width: f32,
        height: f32,
        scale: f32,
        count: usize,
    ) -> Vec<automexia_ui_model::accessibility::Element> {
        use accesskit::{Action, Node, Rect, Role};
        use automexia_ui_model::accessibility::{physical_bounds, Element, ROOT};
        if !self.custom_chrome || !self.is_visible(count) {
            return Vec::new();
        }
        let layout =
            self.tab_strip_layout(width, height, scale, count, self.max_tab_width);
        let viewport = Rect::new(0.0, 0.0, width.into(), height.into());
        [
            (ChromeAction::Minimize, "Minimize window"),
            (
                ChromeAction::Maximize,
                if self.window_maximized {
                    "Restore window"
                } else {
                    "Maximize window"
                },
            ),
            (ChromeAction::CloseWindow, "Close window"),
        ]
        .into_iter()
        .enumerate()
        .filter_map(|(index, (action, label))| {
            let bounds = physical_bounds(
                [
                    layout.controls_x + index as f32 * layout.window_button_width,
                    0.0,
                    layout.window_button_width,
                    chrome_metrics(width, height, scale, self.appearance).header_height,
                ],
                scale,
                viewport,
            )?;
            let key = crate::accessibility::caption_key(action, self.window_maximized)?;
            let mut node = Node::new(Role::Button);
            node.set_label(label);
            node.set_bounds(bounds);
            node.add_action(Action::Click);
            Some(Element {
                key,
                parent: Some(ROOT),
                node,
            })
        })
        .collect()
    }

    pub fn local_tab_action_at(
        &self,
        panel_rect: [f32; 4],
        root_origin: [f32; 2],
        scale_factor: f32,
        count: usize,
        x: f32,
        y: f32,
    ) -> Option<LocalTabAction> {
        let rail = pane_local_tab_rail_logical_rect(
            panel_rect,
            root_origin,
            scale_factor,
            count,
        )?;
        let layout = local_tab_strip_layout(rail, count)?;
        let x = x / scale_factor;
        let y = y / scale_factor;
        for index in 0..layout.count {
            let tab = layout.tab(index)?;
            if x >= tab.x
                && x <= tab.x + tab.width
                && y >= tab.y
                && y <= tab.y + tab.height
            {
                let close_width = 28.0_f32.min(tab.width * 0.35);
                return Some(if x >= tab.x + tab.width - close_width {
                    LocalTabAction::Close(tab.index)
                } else {
                    LocalTabAction::Select(tab.index)
                });
            }
        }
        let add = layout.add();
        Some(add)
            .filter(|button| {
                x >= button.x
                    && x <= button.x + button.width
                    && y >= button.y
                    && y <= button.y + button.height
            })
            .map(|_| LocalTabAction::New)
    }

    pub fn local_tab_rail_contains(
        &self,
        panel_rect: [f32; 4],
        root_origin: [f32; 2],
        scale_factor: f32,
        count: usize,
        x: f32,
        y: f32,
    ) -> bool {
        let Some(rail) = pane_local_tab_rail_logical_rect(
            panel_rect,
            root_origin,
            scale_factor,
            count,
        ) else {
            return false;
        };
        let x = x / scale_factor;
        let y = y / scale_factor;
        x >= rail[0] && x <= rail[0] + rail[2] && y >= rail[1] && y <= rail[1] + rail[3]
    }

    /// Set whether the cursor hovers the active island's close button.
    /// Returns true when the state changed (the caller redraws).
    pub fn set_close_hover(&mut self, hover: bool) -> bool {
        let changed = self.close_hover != hover;
        self.close_hover = hover;
        changed
    }

    pub fn set_chrome_hover(&mut self, hover: Option<ChromeAction>) -> bool {
        let changed = self.chrome_hover != hover;
        self.chrome_hover = hover;
        changed
    }

    pub fn set_chrome_pressed(&mut self, pressed: Option<ChromeAction>) -> bool {
        let changed = self.chrome_pressed != pressed;
        self.chrome_pressed = pressed;
        changed
    }

    #[inline]
    pub fn take_chrome_pressed(&mut self) -> Option<ChromeAction> {
        self.chrome_pressed.take()
    }

    pub fn cancel_chrome_press(&mut self) -> bool {
        self.set_chrome_pressed(None)
    }

    pub fn set_window_maximized(&mut self, maximized: bool) -> bool {
        let changed = self.window_maximized != maximized;
        self.window_maximized = maximized;
        changed
    }

    #[cfg(test)]
    #[inline]
    fn is_window_maximized(&self) -> bool {
        self.window_maximized
    }

    pub fn update_colors(
        &mut self,
        inactive_text_color: [f32; 4],
        active_text_color: [f32; 4],
    ) {
        self.inactive_text_color = inactive_text_color;
        self.active_text_color = active_text_color;
    }

    /// Apply live-reloadable navigation/window settings without replacing the
    /// island and losing its runtime tab state (progress, rename input, hover,
    /// animation state, ...).
    pub fn update_config(
        &mut self,
        inactive_text_color: [f32; 4],
        active_text_color: [f32; 4],
        hide_if_single: bool,
        max_tab_width: f32,
        custom_chrome: bool,
    ) {
        self.update_colors(inactive_text_color, active_text_color);
        self.hide_if_single = hide_if_single;
        self.max_tab_width = max_tab_width;

        if self.custom_chrome != custom_chrome {
            // A drag is expressed in the old chrome geometry. Keeping it
            // armed across a decorations change can reorder the wrong tab on
            // the next pointer event, so cancel only this geometry-bound
            // interaction while preserving the rest of the island state.
            self.cancel_drag();
            self.slide_springs.clear();
            self.chrome_hover = None;
            self.chrome_pressed = None;
            self.close_hover = false;
        }
        self.custom_chrome = custom_chrome;
    }

    /// Update the progress bar state from an OSC 9;4 report.
    ///
    /// `progress_last_seen` is bumped on every (non-Remove) report so the
    /// stale-bar dismissal timer keeps the bar alive while the TUI is
    /// actively reporting. `progress_started_at` is reset only when the
    /// state actually transitions, so a TUI sending the same `OSC 9;4;3`
    /// every 100 ms (issue #1509) doesn't yank the indeterminate animation
    /// phase back to zero on every report. Mirrors ghostty's split between
    /// `glib.timeoutAdd` (heartbeat) and `GtkProgressBar`'s internal pulse
    /// state (animation).
    pub fn set_progress_report(&mut self, report: ProgressReport) {
        match report.state {
            ProgressState::Remove => {
                self.progress_state = None;
                self.progress_value = None;
                self.progress_started_at = None;
                self.progress_last_seen = None;
            }
            new_state => {
                let now = Instant::now();
                self.progress_last_seen = Some(now);

                let transitioning = self.progress_state != Some(new_state);
                self.progress_state = Some(new_state);
                self.progress_value = report.progress;
                if transitioning {
                    self.progress_started_at = Some(now);
                }
            }
        }
    }

    /// Check if the island needs continuous rendering (for animations)
    pub fn needs_redraw(&self) -> bool {
        // A held drag doesn't need continuous frames: the floating tab
        // only moves on CursorMoved (which requests its own redraws);
        // only the slide springs animate between input events.
        matches!(self.progress_state, Some(ProgressState::Indeterminate))
            || !self.slide_springs.is_empty()
    }

    /// Arm a tab drag at mouse press. The drag only `started`s once the
    /// pointer moves past `DRAG_THRESHOLD`.
    pub fn start_drag(&mut self, tab_index: usize, grab_offset: f32, x: f32) {
        self.drag = Some(TabDrag {
            tab_index,
            press_x: x,
            grab_offset,
            current_x: x,
            started: false,
        });
    }

    /// Feed a mouse move into the armed drag. Returns `true` once the
    /// drag is active (threshold exceeded).
    pub fn update_drag(&mut self, x: f32) -> bool {
        match self.drag.as_mut() {
            Some(drag) => {
                drag.current_x = x;
                if !drag.started && (x - drag.press_x).abs() > DRAG_THRESHOLD {
                    drag.started = true;
                }
                drag.started
            }
            None => false,
        }
    }

    /// Whether a drag is armed or active.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Index of the dragged tab, if a drag is active.
    pub fn drag_index(&self) -> Option<usize> {
        self.drag
            .as_ref()
            .filter(|d| d.started)
            .map(|d| d.tab_index)
    }

    /// Left edge of the floating (dragged) tab, clamped to the tabs
    /// region (`left_margin..left_margin + tabs_width`) — the empty
    /// chrome beyond the last slot is not a valid drop area.
    fn drag_floating_left(&self, layout: &TabStripLayout) -> Option<f32> {
        let drag = self.drag.as_ref().filter(|d| d.started)?;
        let left = drag.current_x - drag.grab_offset;
        // `.max(0.0)` keeps the clamp range valid (min ≤ max) even if a
        // pathologically narrow window makes tabs_width < tab_width.
        let max_left =
            layout.left_margin + (layout.tabs_width - layout.tab_width).max(0.0);
        Some(left.clamp(layout.left_margin, max_left))
    }

    /// Center x of the floating tab — the reference point that decides
    /// which slot the drag targets.
    pub fn drag_center(&self, layout: &TabStripLayout) -> Option<f32> {
        self.drag_floating_left(layout)
            .map(|left| left + layout.tab_width / 2.0)
    }

    /// Finish a drag: seed a settle spring from the floating position
    /// into the slot so the tab slides into place.
    pub fn end_drag(&mut self, layout: &TabStripLayout) {
        if let (Some(floating_left), Some(drag)) = (
            self.drag_floating_left(layout),
            self.drag.as_ref().filter(|d| d.started),
        ) {
            let slot_x = layout.left_margin + drag.tab_index as f32 * layout.tab_width;
            let offset = floating_left - slot_x;
            if offset.abs() > 0.01 {
                let spring = self
                    .slide_springs
                    .entry(drag.tab_index)
                    .or_insert_with(Spring::new);
                spring.position = offset;
            }
        }
        self.drag = None;
    }

    /// Drop an armed/active drag without any settle animation.
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// New index of tab `i` after the tab at `from` rotated to `to`.
    fn remap_index(i: usize, from: usize, to: usize) -> usize {
        if i == from {
            to
        } else if from < to && i > from && i <= to {
            i - 1
        } else if to < from && i >= to && i < from {
            i + 1
        } else {
            i
        }
    }

    /// Re-key all per-tab-index state after the tab at `from` moved to
    /// `to` (rotate semantics, matching
    /// `ContextManager::move_current_tab_to`), then seed slide springs
    /// on the displaced tabs so they animate into their new slot.
    pub fn remap_tab_move(&mut self, from: usize, to: usize, tab_width: f32) {
        if from == to {
            return;
        }

        self.slide_springs = self
            .slide_springs
            .drain()
            .map(|(i, v)| (Self::remap_index(i, from, to), v))
            .collect();
        if let Some(picker) = self.color_picker_tab {
            self.color_picker_tab = Some(Self::remap_index(picker, from, to));
        }
        if let Some(ref mut drag) = self.drag {
            drag.tab_index = Self::remap_index(drag.tab_index, from, to);
        }

        // Displaced tabs shifted one slot away from `from` toward `to`'s
        // side; seed (or accumulate into) a spring so each one starts at
        // its old x and slides to the new slot. The moved tab itself ends
        // at `to`, which both ranges exclude — while dragging it floats,
        // and on a keyboard move it jumps (no old position to animate
        // from that wouldn't fight the selection change).
        let (range, delta) = if from < to {
            // Tabs at from+1..=to moved left by one: now at from..to.
            (from..to, tab_width)
        } else {
            // Tabs at to..from moved right by one: now at to+1..=from.
            (to + 1..from + 1, -tab_width)
        };
        for i in range {
            let spring = self.slide_springs.entry(i).or_insert_with(Spring::new);
            spring.position += delta;
        }
    }

    /// Re-key per-tab state after tabs `a` and `b` swapped places —
    /// `ContextManager::move_current_to_prev/next` semantics, which swap
    /// (including the wrap-around end-to-end case) instead of rotating.
    /// Adjacent swaps get slide springs; wrap-around jumps don't (a
    /// full-bar slide reads as glitch, not motion).
    pub fn remap_tab_swap(&mut self, a: usize, b: usize, tab_width: f32) {
        if a == b {
            return;
        }

        let swap_key = |i: usize| {
            if i == a {
                b
            } else if i == b {
                a
            } else {
                i
            }
        };
        self.slide_springs = self
            .slide_springs
            .drain()
            .map(|(i, v)| (swap_key(i), v))
            .collect();
        if let Some(picker) = self.color_picker_tab {
            self.color_picker_tab = Some(swap_key(picker));
        }

        if a.abs_diff(b) == 1 {
            let delta = (b as f32 - a as f32) * tab_width;
            let spring = self.slide_springs.entry(a).or_insert_with(Spring::new);
            spring.position += delta;
            let spring = self.slide_springs.entry(b).or_insert_with(Spring::new);
            spring.position -= delta;
        }
    }

    /// Whether a progress bar is showing. It expires by the clock when its
    /// source stops reporting, so a window that shows one needs periodic
    /// repaints.
    pub fn has_progress(&self) -> bool {
        self.progress_state.is_some()
    }

    /// Check if the progress bar should be auto-dismissed due to timeout.
    /// Uses `progress_last_seen` (heartbeat), not `progress_started_at`, so
    /// a long-running TUI that keeps reporting stays visible.
    fn check_progress_timeout(&mut self) {
        if let Some(last_seen) = self.progress_last_seen {
            if last_seen.elapsed().as_secs() >= PROGRESS_BAR_TIMEOUT_SECS {
                self.progress_state = None;
                self.progress_value = None;
                self.progress_started_at = None;
                self.progress_last_seen = None;
            }
        }
    }

    /// Render the progress bar below the tab strip, or at the top when hidden.
    fn render_progress_bar(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        window_width: f32,
        scale_factor: f32,
        y_position: f32,
    ) {
        // Check for timeout first
        self.check_progress_timeout();

        let state = match self.progress_state {
            Some(s) => s,
            None => return, // No progress bar to render
        };

        let width = window_width / scale_factor;

        // Determine color based on state
        let color = match state {
            ProgressState::Error => self.progress_bar_error_color,
            _ => self.progress_bar_color,
        };

        match state {
            ProgressState::Remove => {
                // Should not reach here, but just in case
            }
            ProgressState::Set | ProgressState::Error | ProgressState::Pause => {
                // Render progress bar with specific percentage
                let progress = self.progress_value.unwrap_or(0) as f32 / 100.0;
                let bar_width = width * progress;

                if bar_width > 0.0 {
                    sugarloaf.rect(
                        None,
                        0.0,
                        y_position,
                        bar_width,
                        PROGRESS_BAR_HEIGHT,
                        color,
                        0.0, // Same depth as other rects
                        0,
                    );
                }
            }
            ProgressState::Indeterminate => {
                // For indeterminate, show a pulsing/moving indicator.
                // Phase is anchored to `progress_started_at` (set only on
                // state transition) — using `progress_last_seen` here would
                // freeze the bar at position 0 for any TUI that heartbeats
                // its OSC 9;4;3 faster than `cycle_ms`. (Issue #1509.)
                let elapsed = self
                    .progress_started_at
                    .map(|t| t.elapsed().as_millis() as f32)
                    .unwrap_or(0.0);

                // Move the bar from left to right over 2 seconds, then repeat
                let cycle_ms = 2000.0;
                let position = (elapsed % cycle_ms) / cycle_ms;
                let bar_fraction = 0.2; // 20% of width
                let bar_width = width * bar_fraction;
                let x_pos = position * (width - bar_width);

                sugarloaf.rect(
                    None,
                    x_pos,
                    y_position,
                    bar_width,
                    PROGRESS_BAR_HEIGHT,
                    color,
                    0.0,
                    0,
                );
            }
        }
    }

    /// Get the height of the island
    #[cfg(test)]
    #[inline]
    pub fn height(&self) -> f32 {
        ISLAND_HEIGHT
    }

    /// Render tabs using equal-width layout
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        dimensions: (f32, f32, f32),
        context_manager: &ContextManager<EventProxy>,
        bg_color: [f32; 4],
        window_focused: bool,
        theme: &UiTheme,
        window_controls: WindowControlsAppearance,
    ) {
        let appearance = self.appearance;
        let rgba = |v: rio_backend::config::presentation::Rgba| {
            v.bytes().map(|v| f32::from(v) / 255.0)
        };
        let rgb = |v: rio_backend::config::presentation::Rgb| {
            v.rgba_bytes().map(|v| f32::from(v) / 255.0)
        };
        let theme_value = header_theme(theme, appearance, bg_color);
        let theme = &theme_value;
        let active_text = appearance.text.map_or(self.active_text_color, rgb);
        let inactive_text = appearance
            .inactive_text
            .map_or(self.inactive_text_color, rgb);
        let bg_color = over(bg_color, theme.surface);
        let (window_width, window_height, scale_factor) = dimensions;
        let num_tabs = context_manager.len();
        let current_tab_index = context_manager.current_index();
        let logical_width = window_width / scale_factor.max(f32::EPSILON);
        let metrics =
            chrome_metrics(window_width, window_height, scale_factor, self.appearance);

        let layout = self.tab_strip_layout(
            window_width,
            window_height,
            scale_factor,
            num_tabs,
            self.max_tab_width,
        );

        // Liquid-hacker top chrome: a quiet, opaque-enough navigation shelf
        // with a one-pixel lower keyline. It is intentionally static so idle
        // terminals do not spend GPU time animating decoration.
        sugarloaf.rect(
            None,
            0.0,
            0.0,
            logical_width,
            metrics.header_height,
            theme.surface,
            0.0,
            0,
        );
        let border_width = appearance.border_width.map_or(1.0, |v| v.get());
        if border_width > 0.0 {
            sugarloaf.line(
                0.0,
                metrics.header_height - 1.0,
                logical_width,
                metrics.header_height - 1.0,
                border_width,
                0.0,
                theme.border,
                1,
            );
        }
        draw_pane_local_tab_rails(
            sugarloaf,
            metrics,
            context_manager,
            scale_factor,
            theme,
            appearance,
        );
        if layout.show_app_button {
            let app_size = metrics.app_button_size;
            let app_x = metrics.app_button_x;
            let app_y = (metrics.header_height - app_size) / 2.0;
            draw_glass(
                sugarloaf,
                [app_x, app_y, app_size, app_size],
                8.0,
                theme.raised,
                theme.border,
                2,
            );
            draw_terminal_mark(
                sugarloaf,
                app_x + (app_size - 20.0) / 2.0,
                app_y + (app_size - 16.0) / 2.0,
                theme,
            );
        }

        // Immediate-mode: no cached ids to hide. If we early-return
        // without drawing, the tabs just don't appear this frame.
        if !self.is_visible(num_tabs) {
            // No tab strip — drop any leftover drag/slide state so
            // `needs_redraw` doesn't keep frames alive for invisible
            // tabs.
            self.drag = None;
            self.slide_springs.clear();
            self.render_progress_bar(
                sugarloaf,
                window_width,
                scale_factor,
                metrics.header_height,
            );
            return;
        }

        // A lone tab draws as a centred title with no island, and cannot be
        // reordered. A drag can only start with two or more tabs, but one can
        // outlive the second tab (its shell exits mid-drag), and that would
        // float an island where the title belongs.
        if num_tabs == 1 {
            self.drag = None;
            self.slide_springs.clear();
        }

        // A reorder that didn't come from this drag (tab closed via
        // shell exit, keyboard move) breaks the drag.tab_index ==
        // current_index invariant — drop the drag instead of floating
        // a phantom tab over the wrong slot.
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.tab_index != current_tab_index)
        {
            self.drag = None;
        }

        // Advance the slide springs (drag-reorder animation) by this
        // frame's dt; settled springs drop out of the map.
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_anim_frame)
            .as_secs_f32()
            .min(DRAG_MAX_DT);
        self.last_anim_frame = now;
        self.slide_springs
            .retain(|_, s| s.update(dt, DRAG_ANIMATION_LENGTH));

        let TabStripLayout {
            left_margin,
            tab_width,
            ..
        } = layout;

        // Starting from left edge (with margin on macOS for traffic lights)
        let mut x_position = left_margin;

        // Active drag: the dragged tab is skipped in the slot loop and
        // drawn floating (after the loop, on a higher layer) instead.
        let drag_index = self.drag_index();
        let floating_left = self.drag_floating_left(&layout);

        // Adaptive island fills, derived from the effective window bg
        // each frame so OSC 11 and theme changes stay coherent. The
        // strip itself keeps the plain window background — the islands
        // float directly on it, with no strip tint or border lines.
        let mut fills = island_fills(bg_color);
        fills.active = appearance.active_tab.map_or(fills.active, rgba);
        fills.inactive = appearance.inactive_tab.map_or(fills.inactive, rgba);

        // Render each tab, unless they are listed down the side.
        let list_width = self.sidebar_width(window_width, scale_factor);
        let strip_tabs = if list_width > 0.0 { 0 } else { num_tabs };
        for tab_index in 0..strip_tabs {
            // The dragged tab floats — drawn after the loop instead.
            if Some(tab_index) == drag_index {
                x_position += tab_width;
                continue;
            }

            let is_active = tab_index == current_tab_index;

            // Slot position plus any slide-spring offset (tab still
            // animating into its slot after a reorder).
            let tab_x = x_position
                + self
                    .slide_springs
                    .get(&tab_index)
                    .map_or(0.0, |s| s.position);

            // Get title for this tab, then truncate with a trailing
            // ellipsis so overflowing titles can't bleed into the next
            // tab or past the left edge (issue #1508).
            let raw_title = self.shown_title(context_manager, tab_index);
            let brand = context_manager.tab_os_brand(tab_index);
            if raw_title.is_empty() {
                x_position += tab_width;
                continue;
            }
            // A lone tab has nothing to be distinguished from, so it gets no
            // island at all: just its title, centred across the strip. That
            // leaves the width of the window to spend on the title, and no
            // fill to carry a custom colour, which moves to the text.
            let single = false;

            let max_text_width = if single {
                single_title_budget(window_width, scale_factor, left_margin)
            } else {
                tab_title_budget(&layout)
            };
            let title = fit_title_to_width(
                sugarloaf,
                &raw_title,
                max_text_width,
                layout.title_font_size,
            );

            let fill = match context_manager.custom_color(tab_index) {
                Some(mut custom) => {
                    if !is_active {
                        custom[3] *= INACTIVE_CUSTOM_MUTE;
                    }
                    custom
                }
                None => {
                    if is_active {
                        fills.active
                    } else {
                        fills.inactive
                    }
                }
            };
            let text_color = if single {
                match context_manager.custom_color(tab_index) {
                    Some(mut custom) => {
                        custom[3] = 1.0;
                        custom
                    }
                    None => active_text,
                }
            } else if is_active {
                active_text
            } else {
                inactive_text
            };

            let text_color = if context_manager.custom_color(tab_index).is_none()
                && if is_active {
                    appearance.text.is_none()
                } else {
                    appearance.inactive_text.is_none()
                } {
                brand.map_or(text_color, |brand| brand.accent(is_active))
            } else {
                text_color
            };
            let text_color = tab_title_color(text_color, bg_color, fill);
            let title_opts = DrawOpts {
                font_size: layout.title_font_size,
                color: color_u8(text_color),
                ..DrawOpts::default()
            };

            // UI text always paints in a final pass above every rect,
            // so the floating tab's opaque background can't occlude
            // titles passing underneath it — skip a title once the
            // floating tab intrudes past the slot's text padding (the
            // widest a centered title can reach).
            let hidden_by_drag = floating_left.is_some_and(|fl| {
                let overlap = (tab_x + tab_width).min(fl + tab_width) - tab_x.max(fl);
                overlap > layout.tab_padding_x
            });

            if !hidden_by_drag {
                // Measure → centre → draw. Immediate mode, no cached
                // text_id bookkeeping.
                let ui = sugarloaf.text_mut();
                let text_width = ui.measure(&title, &title_opts);
                let text_x = if single {
                    single_title_x(window_width, scale_factor, text_width, left_margin)
                } else {
                    tab_x + layout.tab_padding_x + PROFILE_TITLE_OFFSET_X
                };
                let text_y = (metrics.header_height - layout.title_font_size) / 2.0;
                if max_text_width > 0.0 {
                    ui.draw(text_x, text_y, &title, &title_opts);
                }
            }

            if !hidden_by_drag && tab_width >= 42.0 {
                let icon = context_manager.profile_icon(tab_index).unwrap_or_else(|| {
                    brand.map_or_else(|| profile_icon(&raw_title), |brand| brand.glyph)
                });
                let icon_opts = DrawOpts {
                    font_size: layout.profile_icon_size,
                    color: color_u8(tab_title_color(
                        brand.map_or_else(
                            || profile_accent(&raw_title, is_active),
                            |brand| brand.accent(is_active),
                        ),
                        bg_color,
                        fill,
                    )),
                    ..DrawOpts::default()
                };
                let icon_width = sugarloaf.text_mut().measure(icon, &icon_opts);
                let icon_x = if max_text_width > 0.0 {
                    tab_x + layout.tab_padding_x - 8.0
                } else {
                    tab_x + (tab_width - icon_width) / 2.0
                };
                sugarloaf.text_mut().draw(
                    icon_x,
                    (metrics.header_height - layout.profile_icon_size) / 2.0 - 1.0,
                    icon,
                    &icon_opts,
                );
            }

            let marker = context_manager.tab_marker(tab_index);
            if let Some(marker) = marker.filter(|_| !hidden_by_drag) {
                agent_status::draw(
                    sugarloaf,
                    tab_marker_center(tab_x, tab_width, &layout, metrics.header_height),
                    marker,
                    theme,
                    opaque_over(bg_color, fill),
                    5,
                );
            }

            // Nothing is drawn behind a lone title.
            if single {
                x_position += tab_width;
                continue;
            }

            // Rounded island for this tab. A custom color (picker /
            // color-automation) becomes the island fill: the active
            // tab keeps it vivid while inactive siblings are muted
            // toward the strip — a white "active" overlay would
            // bleach custom colors to pastel on light themes, so the
            // hierarchy is carried by the mute instead.
            let (ix, iy, iw, ih, radius) = island_rect(
                tab_x,
                tab_width,
                metrics.header_height,
                layout.tab_gap,
                layout.tab_inset_y,
            );
            let radius = appearance
                .tab_radius
                .map_or(radius, |v| v.get().min(iw / 2.0).min(ih / 2.0));
            let outline = if marker == Some(Marker::Blocked) {
                Some(Marker::Blocked.color(theme))
            } else {
                fills.outline
            };
            draw_island(
                sugarloaf,
                ix,
                iy,
                iw,
                ih,
                radius,
                fill,
                outline,
                Some(bg_color),
                2,
            );

            if is_active && num_tabs > 1 {
                if let Some(cx) = close_button_center(ix, iw) {
                    if self.close_hover {
                        sugarloaf.rounded_rect(
                            None,
                            cx - CLOSE_HOVER_HALF,
                            metrics.header_height / 2.0 - CLOSE_HOVER_HALF,
                            CLOSE_HOVER_HALF * 2.0,
                            CLOSE_HOVER_HALF * 2.0,
                            fills.close_hover,
                            0.05,
                            CLOSE_HOVER_CORNER_RADIUS,
                            3,
                        );
                    }
                    draw_close_button(
                        sugarloaf,
                        cx,
                        text_color,
                        self.close_hover,
                        metrics.header_height / 2.0,
                        4,
                    );
                }
            }

            // Move to next tab position
            x_position += tab_width;
        }

        // New-tab and profile-menu affordances live after the last tab. They
        // stay visible because `tab_strip_layout` reserves this width.
        let actions_x = layout.actions_x;
        if layout.show_new_tab {
            let hovered = matches!(self.chrome_hover, Some(ChromeAction::NewTab));
            let size = 32.0_f32.min(metrics.header_height - layout.tab_inset_y * 2.0);
            draw_glass(
                sugarloaf,
                [
                    actions_x + (metrics.action_button_size - size) * 0.5,
                    (metrics.header_height - size) * 0.5,
                    size,
                    size,
                ],
                8.0,
                if hovered { theme.raised } else { theme.surface },
                if hovered { theme.accent } else { theme.border },
                3,
            );
        }
        let action_opts = DrawOpts {
            font_size: metrics.action_glyph_size,
            color: color_u8(theme.text),
            ..DrawOpts::default()
        };
        if layout.show_new_tab {
            let plus_width = sugarloaf.text_mut().measure("+", &action_opts);
            sugarloaf.text_mut().draw(
                actions_x + (metrics.action_button_size - plus_width) * 0.5,
                (metrics.header_height - metrics.action_glyph_size) * 0.5 - 1.0,
                "+",
                &action_opts,
            );
        }
        if layout.show_palette {
            draw_command_center_button(
                sugarloaf,
                actions_x + metrics.action_button_size,
                layout.tab_inset_y,
                metrics.action_button_size,
                metrics.header_height - layout.tab_inset_y * 2.0,
                matches!(self.chrome_hover, Some(ChromeAction::OpenPalette)),
                theme,
            );
        }

        if self.custom_chrome {
            let theme = *theme;
            draw_window_controls(
                sugarloaf,
                WindowControlRenderContext {
                    appearance: window_controls,
                    theme,
                    hover: self.chrome_hover,
                    pressed: self.chrome_pressed,
                    maximized: self.window_maximized,
                    focused: window_focused,
                    header_height: metrics.header_height,
                    controls_x: layout.controls_x,
                    button_width: layout.window_button_width,
                },
            );
        }

        // Draw the floating (dragged) tab above the slot tabs.
        if let (Some(drag_idx), Some(floating_x)) = (drag_index, floating_left) {
            let (ix, iy, iw, ih, radius) = island_rect(
                floating_x,
                tab_width,
                metrics.header_height,
                layout.tab_gap,
                layout.tab_inset_y,
            );
            let radius = appearance
                .tab_radius
                .map_or(radius, |v| v.get().min(iw / 2.0).min(ih / 2.0));

            // Soft elevation: a slightly inflated dark halo behind the
            // lifted island so it reads as floating over the strip.
            sugarloaf.rounded_rect(
                None,
                ix - 2.0,
                iy - 1.0,
                iw + 4.0,
                ih + 3.0,
                [0.0, 0.0, 0.0, 0.18],
                0.05,
                radius + 2.0,
                11,
            );

            let fill = match context_manager.custom_color(drag_idx) {
                Some(mut custom) => {
                    custom[3] = 1.0;
                    custom
                }
                None => {
                    let mut base = bg_color;
                    base[3] = 1.0;
                    over(base, fills.active)
                }
            };
            draw_island(
                sugarloaf,
                ix,
                iy,
                iw,
                ih,
                radius,
                fill,
                fills.outline,
                None,
                11,
            );

            if let Some(cx) = close_button_center(ix, iw) {
                draw_close_button(
                    sugarloaf,
                    cx,
                    tab_title_color(active_text, bg_color, fill),
                    false,
                    metrics.header_height / 2.0,
                    12,
                );
            }
            if let Some(marker) = context_manager.tab_marker(drag_idx) {
                agent_status::draw(
                    sugarloaf,
                    tab_marker_center(
                        floating_x,
                        tab_width,
                        &layout,
                        metrics.header_height,
                    ),
                    marker,
                    theme,
                    opaque_over(bg_color, fill),
                    13,
                );
            }

            let raw_title = self.shown_title(context_manager, drag_idx);
            if !raw_title.is_empty() {
                let max_text_width = tab_title_budget(&layout);
                let title = fit_title_to_width(
                    sugarloaf,
                    &raw_title,
                    max_text_width,
                    layout.title_font_size,
                );
                let brand = context_manager.tab_os_brand(drag_idx);
                let accent = brand.map_or_else(
                    || profile_accent(&raw_title, true),
                    |brand| brand.accent(true),
                );
                let title_color = if appearance.text.is_none()
                    && context_manager.custom_color(drag_idx).is_none()
                {
                    accent
                } else {
                    active_text
                };
                let icon = context_manager.profile_icon(drag_idx).unwrap_or_else(|| {
                    brand.map_or_else(|| profile_icon(&raw_title), |brand| brand.glyph)
                });
                let icon_opts = DrawOpts {
                    font_size: layout.profile_icon_size,
                    color: color_u8(tab_title_color(accent, bg_color, fill)),
                    ..DrawOpts::default()
                };
                if tab_width >= 42.0 {
                    sugarloaf.text_mut().draw(
                        floating_x + layout.tab_padding_x - 8.0,
                        (metrics.header_height - layout.profile_icon_size) / 2.0 - 1.0,
                        icon,
                        &icon_opts,
                    );
                }
                let title_opts = DrawOpts {
                    font_size: layout.title_font_size,
                    color: color_u8(tab_title_color(title_color, bg_color, fill)),
                    ..DrawOpts::default()
                };
                let ui = sugarloaf.text_mut();
                let text_x = floating_x + layout.tab_padding_x + PROFILE_TITLE_OFFSET_X;
                let text_y = (metrics.header_height - layout.title_font_size) / 2.0;
                ui.draw(text_x, text_y, &title, &title_opts);
            }
        }

        if list_width > 0.0 {
            let tabs = self.sidebar_tabs(context_manager);
            let logical_height = window_height / scale_factor.max(f32::EPSILON);
            let area = [
                0.0,
                metrics.header_height,
                list_width,
                (logical_height - metrics.header_height).max(0.0),
            ];
            self.sidebar.render(sugarloaf, &tabs, area, theme);
        } else {
            self.sidebar.hide();
        }

        // Render color picker if open
        if let Some(picker_tab) = self.color_picker_tab {
            if let Some((tab_x, tab_width, top)) =
                self.menu_anchor(picker_tab, dimensions, num_tabs)
            {
                self.render_color_picker(
                    sugarloaf,
                    PickerRenderContext {
                        tab_x,
                        tab_width,
                        header_height: top,
                        logical_width,
                        theme: *theme,
                        current: context_manager.custom_color(picker_tab),
                    },
                );
            } else {
                // A picker that cannot fit would become an invisible input
                // trap. Cancel without committing the pending title.
                self.color_picker_tab = None;
                self.rename_input.clear();
            }
        }

        // Render the progress bar below the island
        self.render_progress_bar(
            sugarloaf,
            window_width,
            scale_factor,
            metrics.header_height,
        );
    }

    /// Toggle the color picker for a given tab index
    pub fn toggle_color_picker(
        &mut self,
        tab_index: usize,
        context_manager: &mut ContextManager<EventProxy>,
    ) {
        if self.color_picker_tab == Some(tab_index) {
            self.apply_rename(context_manager);
            self.color_picker_tab = None;
        } else {
            self.open_color_picker(tab_index, context_manager);
        }
    }

    /// Whether the menu can be seen whole in this window.
    pub(crate) fn tab_menu_fits(&self, dimensions: (f32, f32, f32)) -> bool {
        let (width, height, scale) = dimensions;
        let metrics = chrome_metrics(width, height, scale, self.appearance);
        let scale = scale.max(f32::EPSILON);
        TabMenuLayout::fits(width / scale, height / scale, metrics.header_height)
    }

    /// Show the menu for a tab, replacing one that is open for another tab.
    pub fn open_color_picker(
        &mut self,
        tab_index: usize,
        context_manager: &mut ContextManager<EventProxy>,
    ) {
        if self.color_picker_tab == Some(tab_index) {
            return;
        }
        self.close_color_picker(context_manager);
        self.color_picker_tab = Some(tab_index);
        // The rename field starts with the title the tab shows.
        self.rename_input =
            bounded_rename(&self.get_title_for_tab(context_manager, tab_index));
        self.rename_edited = false;
        self.rename_caret_time = Instant::now();
    }

    /// A one-click color applies at once, keeps a typed title and closes.
    fn choose_tab_color(
        &mut self,
        choice: usize,
        context_manager: &mut ContextManager<EventProxy>,
    ) {
        let (Some(tab), Some(color)) =
            (self.color_picker_tab, tab_menu::choice_color(choice))
        else {
            return;
        };
        context_manager.set_custom_color(tab, color);
        self.apply_rename(context_manager);
        self.color_picker_tab = None;
    }

    /// Close the color picker, applying any pending rename
    pub fn close_color_picker(
        &mut self,
        context_manager: &mut ContextManager<EventProxy>,
    ) {
        if self.color_picker_tab.is_some() {
            self.apply_rename(context_manager);
        }
        self.color_picker_tab = None;
    }

    /// Dismiss the picker WITHOUT committing a pending rename. Used when the
    /// tab set changes underneath it (e.g. a tab close), where the anchored
    /// index may no longer point at the same tab.
    pub fn dismiss_color_picker(&mut self) {
        self.pending_color_request = None;
        self.color_picker_tab = None;
    }

    pub(crate) fn take_color_request(&mut self) -> Option<usize> {
        self.pending_color_request.take()
    }

    fn request_color_editor(&mut self, context_manager: &mut ContextManager<EventProxy>) {
        self.apply_rename(context_manager);
        self.pending_color_request = self.color_picker_tab.take();
    }

    /// Apply the rename input as a custom title for the current picker tab
    fn apply_rename(&mut self, context_manager: &mut ContextManager<EventProxy>) {
        if let (Some(tab), Some(title)) = (self.color_picker_tab, self.typed_title()) {
            context_manager.set_custom_title(tab, title);
        }
    }

    /// The title the field asks for: nothing when it was not edited, else the
    /// typed text, where an empty field goes back to the automatic title.
    fn typed_title(&self) -> Option<Option<String>> {
        let trimmed = self.rename_input.trim();
        self.rename_edited
            .then(|| (!trimmed.is_empty()).then(|| trimmed.to_string()))
    }

    /// Handle keyboard input while the color picker (with rename field) is open.
    /// Returns true if input was consumed.
    pub fn handle_rename_input(
        &mut self,
        key_event: &rio_window::event::KeyEvent,
        modifiers: rio_window::keyboard::ModifiersState,
        context_manager: &mut ContextManager<EventProxy>,
    ) -> bool {
        use rio_window::event::ElementState;
        use rio_window::keyboard::{Key, NamedKey};

        if self.color_picker_tab.is_none() {
            return false;
        }

        if key_event.state != ElementState::Pressed {
            return true; // consume release events too
        }

        if let Some(choice) = tab_menu::choice_for_key(&key_event.physical_key, modifiers)
        {
            if !key_event.repeat {
                self.choose_tab_color(choice, context_manager);
            }
            return true;
        }

        match &key_event.logical_key {
            Key::Named(NamedKey::F2) if !key_event.repeat => {
                self.request_color_editor(context_manager);
            }
            Key::Named(NamedKey::Escape) => {
                // Cancel — discard input, close picker
                self.color_picker_tab = None;
            }
            Key::Named(NamedKey::Enter) => {
                // Confirm — apply rename and close
                self.apply_rename(context_manager);
                self.color_picker_tab = None;
            }
            Key::Named(NamedKey::Backspace) => {
                self.rename_input.pop();
                self.rename_edited = true;
                self.rename_caret_time = Instant::now();
            }
            _ => {
                if let Some(text) = key_event.text.as_ref() {
                    let s = text.as_str();
                    if !s.is_empty() {
                        push_bounded_rename(&mut self.rename_input, s);
                        self.rename_edited = true;
                        self.rename_caret_time = Instant::now();
                    }
                }
            }
        }
        true
    }

    /// Check if a click hits a color swatch in the picker.
    /// Returns true if the click was consumed.
    pub fn handle_color_picker_click(
        &mut self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
        num_tabs: usize,
        context_manager: &mut ContextManager<EventProxy>,
    ) -> bool {
        let picker_tab = match self.color_picker_tab {
            Some(t) => t,
            None => return false,
        };

        let (window_width, _, scale_factor) = dimensions;
        let mouse_x_unscaled = mouse_x / scale_factor;
        let mouse_y_unscaled = mouse_y / scale_factor;
        let logical_width = window_width / scale_factor.max(f32::EPSILON);

        // The same place as render() draws the picker.
        let Some((tab_x, tab_width, top)) =
            self.menu_anchor(picker_tab, dimensions, num_tabs)
        else {
            self.color_picker_tab = None;
            self.rename_input.clear();
            return true;
        };
        let layout = TabMenuLayout::new(tab_x, tab_width, top, logical_width);
        let [_, picker_y, _, picker_height] = layout.bounds;

        // Check if click is within picker vertical range
        if mouse_y_unscaled < picker_y || mouse_y_unscaled > picker_y + picker_height {
            // Click outside picker — apply rename and close
            self.apply_rename(context_manager);
            self.color_picker_tab = None;
            return true;
        }

        match layout.target_at(mouse_x_unscaled, mouse_y_unscaled) {
            Some(TabMenuTarget::Color(choice)) => {
                self.choose_tab_color(choice, context_manager);
            }
            Some(TabMenuTarget::More) => self.request_color_editor(context_manager),
            None => {}
        }
        true
    }

    /// Render the color picker dropdown below a tab
    fn render_color_picker(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        context: PickerRenderContext,
    ) {
        let PickerRenderContext {
            tab_x,
            tab_width,
            header_height,
            logical_width,
            theme,
            current,
        } = context;
        let layout = TabMenuLayout::new(tab_x, tab_width, header_height, logical_width);
        let [bg_x, bg_y, bg_width, bg_height] = layout.bounds;

        sugarloaf.begin_modal_layer();
        sugarloaf.rounded_rect(
            None,
            bg_x,
            bg_y + 4.0,
            bg_width,
            bg_height,
            theme.shadow(POPOVER_SHADOW_ALPHA),
            0.0,
            POPOVER_RADIUS,
            10,
        );
        sugarloaf.rounded_rect(
            None,
            bg_x,
            bg_y,
            bg_width,
            bg_height,
            theme.border,
            0.0,
            POPOVER_RADIUS,
            10,
        );
        sugarloaf.rounded_rect(
            None,
            bg_x + 1.0,
            bg_y + 1.0,
            (bg_width - 2.0).max(1.0),
            (bg_height - 2.0).max(1.0),
            theme.surface,
            0.0,
            POPOVER_RADIUS - 1.0,
            10,
        );

        let heading = DrawOpts {
            font_size: LABEL_FONT_SIZE,
            color: theme_color_u8(theme.text),
            bold: true,
            ..DrawOpts::default()
        };
        let (heading_x, heading_y) = layout.heading();
        sugarloaf
            .text_mut()
            .draw(heading_x, heading_y, "Tab color", &heading);

        draw_tab_color_chips(sugarloaf, &layout, theme, current);

        let [content_x, more_y, inner_width, more_height] = layout.more();
        sugarloaf.rounded_rect(
            None,
            content_x,
            more_y,
            inner_width,
            more_height,
            theme.raised,
            0.0,
            5.0,
            10,
        );
        let row_text_y = more_y + (more_height - PICKER_INPUT_FONT_SIZE) / 2.0;
        let choose = DrawOpts {
            font_size: PICKER_INPUT_FONT_SIZE,
            color: theme_color_u8(theme.text),
            bold: true,
            ..DrawOpts::default()
        };
        sugarloaf
            .text_mut()
            .draw(content_x + 8.0, row_text_y, "More colors…", &choose);
        // The shortcut is a trailing hint, aligned to the row edge.
        let key = DrawOpts {
            font_size: PICKER_INPUT_FONT_SIZE,
            color: theme_color_u8(theme.muted_text),
            ..DrawOpts::default()
        };
        let key_width = sugarloaf.text_mut().measure("F2", &key);
        sugarloaf.text_mut().draw(
            content_x + inner_width - 8.0 - key_width,
            row_text_y,
            "F2",
            &key,
        );

        let [_, input_y, _, input_height] = layout.input();
        sugarloaf.rounded_rect(
            None,
            content_x,
            input_y,
            inner_width,
            input_height,
            theme.accent,
            0.0,
            7.0,
            10,
        );
        sugarloaf.rounded_rect(
            None,
            content_x + 1.0,
            input_y + 1.0,
            (inner_width - 2.0).max(1.0),
            (input_height - 2.0).max(1.0),
            theme.surface,
            0.0,
            6.0,
            10,
        );

        let text_inset = 9.0;
        let text_x = content_x + text_inset;
        let max_text_width = inner_width - text_inset * 2.0;
        let text_y = input_y + (input_height - PICKER_INPUT_FONT_SIZE) * 0.5;
        let text_color = if self.rename_input.is_empty() {
            theme.muted_text
        } else {
            theme.text
        };
        let rename_opts = DrawOpts {
            font_size: PICKER_INPUT_FONT_SIZE,
            color: theme_color_u8(text_color),
            ..DrawOpts::default()
        };

        let display_text: String = if self.rename_input.is_empty() {
            "Tab title".to_string()
        } else {
            let input = self.rename_input.as_str();
            let chars: Vec<char> = input.chars().collect();
            let ui = sugarloaf.text_mut();
            let mut start = 0;
            if ui.measure(input, &rename_opts) > max_text_width {
                let mut lo = 0;
                let mut hi = chars.len();
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let suffix: String = chars[mid..].iter().collect();
                    if ui.measure(&suffix, &rename_opts) > max_text_width {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                start = lo;
            }
            chars[start..].iter().collect()
        };

        let rendered_width =
            sugarloaf
                .text_mut()
                .draw(text_x, text_y, &display_text, &rename_opts);
        let rendered_width = if self.rename_input.is_empty() {
            0.0
        } else {
            rendered_width
        };
        if (self.rename_caret_time.elapsed().as_millis() / 500).is_multiple_of(2) {
            let caret_x = text_x + rendered_width;
            if caret_x <= content_x + inner_width - text_inset {
                sugarloaf.rect(
                    None,
                    caret_x,
                    input_y + 6.0,
                    1.5,
                    input_height - 12.0,
                    theme.accent,
                    0.0,
                    10,
                );
            }
        }

        let footer = DrawOpts {
            font_size: CAPTION_FONT_SIZE,
            color: theme_color_u8(theme.muted_text),
            ..DrawOpts::default()
        };
        sugarloaf.text_mut().draw(
            content_x,
            input_y + input_height + 7.0,
            picker_footer(layout.roomy()),
            &footer,
        );
        sugarloaf.end_modal_layer();
    }

    /// Whether the color picker is currently open
    pub fn is_color_picker_open(&self) -> bool {
        self.color_picker_tab.is_some()
    }

    /// The label a tab shows, marked in an administrator window.
    fn shown_title(
        &self,
        context_manager: &ContextManager<EventProxy>,
        tab_index: usize,
    ) -> String {
        crate::automexia::elevation::tab_title(
            normalized_profile_title(&self.get_title_for_tab(context_manager, tab_index)),
            crate::automexia::elevation::is_administrator_window(),
        )
        .into_owned()
    }

    /// Get the title text for a specific tab index
    fn get_title_for_tab(
        &self,
        context_manager: &ContextManager<EventProxy>,
        tab_index: usize,
    ) -> String {
        // Custom user-set title takes priority
        if let Some(custom) = context_manager.custom_title(tab_index) {
            return custom.to_string();
        }

        // Launch intent is available before the PTY can emit output. Prefer
        // that stable profile identity (or newer semantic shell metadata) to
        // transient PowerShell/profile OSC titles during session startup.
        if let Some(profile) = context_manager.tab_profile_identity(tab_index) {
            return profile;
        }

        if let Some(raw_title) = context_manager.raw_terminal_title(tab_index) {
            return raw_title;
        }

        if let Some(context_title) = context_manager.title(tab_index) {
            if !context_title.content.is_empty() {
                return context_title.content.clone();
            }

            // Fallback to program name if title is empty
            if let Some(ref extra) = context_title.extra {
                if !extra.program.is_empty() {
                    return extra.program.clone();
                }
            }
        }

        // Default fallback - show tab number
        String::from("~")
    }

    #[cfg(feature = "native-gui-test-hooks")]
    pub(crate) fn native_test_chrome(
        &self,
        width: f32,
        height: f32,
        scale: f32,
        count: usize,
    ) -> serde_json::Value {
        let layout =
            self.tab_strip_layout(width, height, scale, count, self.max_tab_width);
        let metrics = chrome_metrics(width, height, scale, self.appearance);
        serde_json::json!({
            "custom_controls": self.custom_chrome,
            "left_margin": layout.left_margin,
            "controls_x": layout.controls_x,
            "button_width": layout.window_button_width,
            "header_height": metrics.header_height,
            "palette_x": layout.show_palette.then_some(layout.actions_x + 1.5 * metrics.action_button_size),
            "maximized": self.window_maximized,
        })
    }

    #[cfg(feature = "native-gui-test-hooks")]
    pub(crate) fn native_test_tab_titles(
        &self,
        context_manager: &ContextManager<EventProxy>,
    ) -> Vec<String> {
        (0..context_manager.len())
            .map(|index| self.shown_title(context_manager, index))
            .collect()
    }
}

fn normalized_profile_title(raw: &str) -> Cow<'_, str> {
    let value = raw.trim();
    let lower = value.to_ascii_lowercase();
    if value.is_empty() || value == "~" {
        return Cow::Borrowed("DevOps Creator");
    }
    if lower.contains("powershell")
        || lower.contains("pwsh")
        || value
            .split_once(':')
            .is_some_and(|(_, path)| path.trim().get(1..2) == Some(":"))
    {
        return Cow::Borrowed("PowerShell");
    }
    if lower == "wsl" || lower == "wsl.exe" || lower.ends_with("\\wsl.exe") {
        return Cow::Borrowed("WSL");
    }
    if lower == "cmd"
        || lower == "cmd.exe"
        || lower.ends_with("\\cmd.exe")
        || lower.contains("command prompt")
        || lower.starts_with("cmd - ")
    {
        return Cow::Borrowed("Command Prompt");
    }
    if lower.contains("ssh") {
        return Cow::Borrowed("SSH Lab");
    }
    Cow::Borrowed(value)
}

fn profile_icon(title: &str) -> &'static str {
    let lower = title.to_ascii_lowercase();
    if lower.contains("powershell") {
        "\u{e70f}"
    } else {
        "\u{f489}"
    }
}

fn profile_accent(title: &str, active: bool) -> [f32; 4] {
    let lower = title.to_ascii_lowercase();
    let mut color = if lower.contains("powershell") {
        [0.29, 0.65, 1.0, 1.0]
    } else if lower.contains("command prompt") || lower == "cmd" {
        [0.45, 0.95, 0.42, 1.0]
    } else if lower.contains("ssh") {
        [0.49, 1.0, 0.70, 1.0]
    } else {
        [0.12, 0.62, 1.0, 1.0]
    };
    if !active {
        color[3] = 0.72;
    }
    color
}

pub(crate) fn tab_title_color(
    foreground: [f32; 4],
    background: [f32; 4],
    fill: [f32; 4],
) -> [f32; 4] {
    super::ui_theme::readable_on(foreground, opaque_over(background, fill))
}

fn draw_terminal_mark(sugarloaf: &mut Sugarloaf, x: f32, y: f32, theme: &UiTheme) {
    let line = theme.text;
    let inner = theme.surface;
    sugarloaf.rounded_rect(None, x, y, 20.0, 16.0, line, 0.04, 2.5, 4);
    sugarloaf.rounded_rect(None, x + 1.4, y + 1.4, 17.2, 13.2, inner, 0.04, 1.5, 5);
    sugarloaf.line(x + 4.5, y + 5.0, x + 7.5, y + 8.0, 1.25, 0.0, line, 6);
    sugarloaf.line(x + 7.5, y + 8.0, x + 4.5, y + 11.0, 1.25, 0.0, line, 6);
    sugarloaf.line(x + 10.0, y + 11.0, x + 15.5, y + 11.0, 1.25, 0.0, line, 6);
}

/// Header action for the command palette. A restrained vector command-list
/// mark stays optically centered at every DPI and cannot degrade into a font
/// fallback glyph.
fn draw_command_center_button(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    hovered: bool,
    theme: &UiTheme,
) {
    // Preserve a 40 px interaction slot while matching the quieter optical
    // weight of the adjacent tab with a smaller visible plate.
    let visual_width = width.min(32.0);
    let visual_height = height.min(32.0);
    let x = x + (width - visual_width) * 0.5;
    let y = y + (height - visual_height) * 0.5;
    let width = visual_width;
    let height = visual_height;
    let outline = if hovered { theme.accent } else { theme.border };
    let fill = if hovered { theme.raised } else { theme.surface };
    draw_glass(sugarloaf, [x, y, width, height], 8.0, fill, outline, 3);
    let dot_color = theme.accent;
    let line_color = theme.text;
    let start_x = x + (width - 18.0) / 2.0;
    let start_y = y + (height - 14.0) / 2.0;
    for (index, line_width) in [11.0, 8.0, 13.0].into_iter().enumerate() {
        let row_y = start_y + index as f32 * 6.0;
        sugarloaf.rounded_rect(None, start_x, row_y, 2.5, 2.5, dot_color, 0.06, 1.25, 4);
        sugarloaf.line(
            start_x + 6.0,
            row_y + 1.25,
            start_x + 6.0 + line_width,
            row_y + 1.25,
            1.35,
            0.06,
            line_color,
            4,
        );
    }
}

fn draw_pane_local_tab_rails(
    sugarloaf: &mut Sugarloaf,
    metrics: ChromeMetrics,
    context_manager: &ContextManager<EventProxy>,
    scale_factor: f32,
    theme: &UiTheme,
    appearance: rio_backend::config::presentation::HeaderAppearance,
) {
    let grid = context_manager.current_grid();
    let root_origin = [grid.scaled_margin.left, grid.scaled_margin.top];
    for key in grid.get_ordered_keys() {
        let Some(item) = grid.contexts().get(&key) else {
            continue;
        };
        let count = item.tab_count();
        let active = item.active_tab_index();
        let Some(rail) = pane_local_tab_rail_logical_rect(
            item.layout_rect,
            root_origin,
            scale_factor,
            count,
        ) else {
            continue;
        };
        let Some(layout) = local_tab_strip_layout(rail, count) else {
            continue;
        };
        let pane_is_active = key == grid.current;
        let rail_outline = if pane_is_active {
            theme.accent
        } else {
            theme.border
        };
        let rail_fill = theme.surface;
        sugarloaf.rounded_rect(
            None,
            rail[0] + 2.0,
            rail[1] + 1.0,
            (rail[2] - 4.0).max(1.0),
            (rail[3] - 2.0).max(1.0),
            rail_outline,
            0.05,
            6.0,
            19,
        );
        sugarloaf.rounded_rect(
            None,
            rail[0] + 3.0,
            rail[1] + 2.0,
            (rail[2] - 6.0).max(0.0),
            (rail[3] - 4.0).max(0.0),
            rail_fill,
            0.05,
            5.0,
            20,
        );

        for index in 0..layout.count {
            let Some(tab) = layout.tab(index) else {
                continue;
            };
            let is_active = tab.index == active;
            let title = item
                .tab_title(tab.index)
                .map(|title| normalized_profile_title(&title).into_owned())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| format!("Session {}", tab.index + 1));
            let context = item.context_at(tab.index);
            let brand = context.and_then(|context| context.tab_os_brand());
            let accent = brand.map_or_else(
                || profile_accent(&title, is_active),
                |brand| brand.accent(is_active),
            );
            let fill = if is_active {
                appearance
                    .active_tab
                    .map_or(theme.raised, |v| v.bytes().map(|v| f32::from(v) / 255.0))
            } else {
                appearance
                    .inactive_tab
                    .map_or(theme.surface, |v| v.bytes().map(|v| f32::from(v) / 255.0))
            };
            let accent = tab_title_color(accent, rail_fill, fill);
            draw_glass(
                sugarloaf,
                [tab.x, tab.y, tab.width, tab.height],
                appearance
                    .tab_radius
                    .map_or(TAB_RADIUS, |v| v.get().min(tab.height / 2.0)),
                crate::renderer::ui_theme::over(rail_fill, fill),
                crate::renderer::ui_theme::over(rail_fill, theme.border),
                22,
            );
            if is_active && tab.width > 0.0 {
                // The active tab is marked by a short accent rule, not a bright ring.
                // Narrow tabs keep the rule, inset to their own width.
                let inset = 12.0_f32.min(tab.width / 4.0);
                sugarloaf.rounded_rect(
                    None,
                    tab.x + inset,
                    tab.y + tab.height - 3.0,
                    (tab.width - inset * 2.0).max(0.0),
                    2.0,
                    theme.accent,
                    0.05,
                    1.0,
                    23,
                );
            }

            if tab.width >= 46.0 {
                let icon = context
                    .and_then(|context| context.profile_icon.as_deref())
                    .unwrap_or_else(|| {
                        brand.map_or_else(|| profile_icon(&title), |brand| brand.glyph)
                    });
                let icon_size = metrics.local_tab_icon_size;
                let icon_opts = DrawOpts {
                    font_size: icon_size,
                    color: color_u8(accent),
                    ..DrawOpts::default()
                };
                sugarloaf.text_mut().draw(
                    tab.x + 10.0,
                    tab.y + (tab.height - icon_size) * 0.5 - 1.0,
                    icon,
                    &icon_opts,
                );
            }
            if let Some(marker) = context.and_then(|context| context.marker()) {
                agent_status::draw(
                    sugarloaf,
                    [tab.x + 10.0 + metrics.local_tab_icon_size, tab.y + 7.0],
                    marker,
                    theme,
                    crate::renderer::ui_theme::over(rail_fill, fill),
                    25,
                );
            }

            let font_size = appearance
                .font_size
                .map_or(metrics.local_tab_font_size, |v| {
                    v.get().min(tab.height - 12.0)
                });
            let text_x = tab.x
                + if tab.width >= 46.0 {
                    10.0 + metrics.local_tab_icon_size + 8.0
                } else {
                    6.0
                };
            let close_budget = 30.0;
            let title_width = (tab.x + tab.width - close_budget - text_x).max(0.0);
            if title_width > 4.0 {
                let fitted =
                    fit_title_to_width(sugarloaf, &title, title_width, font_size);
                let opts = DrawOpts {
                    font_size,
                    color: color_u8(super::ui_theme::readable_on(
                        if is_active && appearance.text.is_some() {
                            theme.text
                        } else if !is_active && appearance.inactive_text.is_some() {
                            theme.muted_text
                        } else {
                            brand.map_or(
                                if is_active {
                                    theme.text
                                } else {
                                    theme.muted_text
                                },
                                |brand| brand.accent(is_active),
                            )
                        },
                        super::ui_theme::over(rail_fill, fill),
                    )),
                    bold: is_active,
                    ..DrawOpts::default()
                };
                sugarloaf.text_mut().draw(
                    text_x,
                    tab.y + (tab.height - font_size) * 0.5 - 1.0,
                    &fitted,
                    &opts,
                );
            }
            if tab.width >= 34.0 {
                draw_close_button(
                    sugarloaf,
                    tab.x + tab.width - 14.0,
                    if is_active { accent } else { theme.muted_text },
                    false,
                    tab.y + tab.height / 2.0,
                    24,
                );
            }
        }

        {
            let add = layout.add();
            sugarloaf.rounded_rect(
                None,
                add.x,
                add.y,
                add.width,
                add.height,
                theme.raised,
                0.05,
                7.0,
                21,
            );
            let cx = add.x + add.width / 2.0;
            let cy = add.y + add.height / 2.0;
            let accent = theme.accent;
            sugarloaf.line(cx - 5.0, cy, cx + 5.0, cy, 1.8, 0.0, accent, 24);
            sugarloaf.line(cx, cy - 5.0, cx, cy + 5.0, 1.8, 0.0, accent, 24);
        }
    }
}

pub(crate) trait WindowControlCanvas {
    #[allow(clippy::too_many_arguments)]
    fn rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [f32; 4],
        depth: f32,
        border_radius: f32,
        order: u8,
    );

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        depth: f32,
        color: [f32; 4],
        order: u8,
    );

    fn close_glyph(
        &mut self,
        center_x: f32,
        color: [f32; 4],
        size: f32,
        weight: f32,
        center_y: f32,
        order: u8,
    );
}

impl WindowControlCanvas for Sugarloaf<'_> {
    fn rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [f32; 4],
        depth: f32,
        border_radius: f32,
        order: u8,
    ) {
        Sugarloaf::rounded_rect(
            self,
            None,
            x,
            y,
            width,
            height,
            color,
            depth,
            border_radius,
            order,
        );
    }

    fn line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        depth: f32,
        color: [f32; 4],
        order: u8,
    ) {
        Sugarloaf::line(self, x1, y1, x2, y2, width, depth, color, order);
    }

    fn close_glyph(
        &mut self,
        center_x: f32,
        color: [f32; 4],
        size: f32,
        weight: f32,
        center_y: f32,
        order: u8,
    ) {
        let half = size * 0.5;
        Sugarloaf::line(
            self,
            center_x - half,
            center_y - half,
            center_x + half,
            center_y + half,
            weight,
            0.0,
            color,
            order,
        );
        Sugarloaf::line(
            self,
            center_x - half,
            center_y + half,
            center_x + half,
            center_y - half,
            weight,
            0.0,
            color,
            order,
        );
    }
}

pub(crate) fn draw_window_controls(
    canvas: &mut impl WindowControlCanvas,
    context: WindowControlRenderContext,
) {
    const ORDER: u8 = 5;
    let WindowControlRenderContext {
        appearance,
        theme,
        hover,
        pressed,
        maximized,
        focused,
        header_height,
        controls_x,
        button_width,
    } = context;
    if ![header_height, controls_x, button_width]
        .iter()
        .all(|v| v.is_finite())
        || header_height < 12.0
        || button_width < 12.0
    {
        return;
    }
    let style = appearance.style.unwrap_or_default();
    let profile = *appearance.profile(style);
    let layout = window_control_visual_layout(
        header_height,
        controls_x,
        button_width,
        style,
        profile,
    );
    for (index, action) in [
        ChromeAction::Minimize,
        ChromeAction::Maximize,
        ChromeAction::CloseWindow,
    ]
    .into_iter()
    .enumerate()
    {
        let button = layout.buttons[index];
        let center_x = button.x + button.width * 0.5;
        let center_y = button.y + button.height * 0.5;
        let radius = button.width.min(button.height)
            * 0.5
            * if style == WindowControlStyle::Circles {
                1.0
            } else {
                profile.roundness.map_or(0.45, |v| v.as_alpha())
            };
        let hovered = hover == Some(action);
        let pressed_here = hovered && pressed == Some(action);
        let (fill, edge, glyph_color) = window_control_colors(
            theme,
            style,
            profile,
            action,
            hovered,
            pressed_here,
            focused,
        );
        if style == WindowControlStyle::Glass {
            if let Some(layers) = glass_layers(
                [button.x, button.y, button.width, button.height],
                radius,
                fill,
                edge,
            ) {
                for layer in layers {
                    let [x, y, w, h] = layer.rect;
                    canvas.rounded_rect(
                        x,
                        y,
                        w,
                        h,
                        layer.color,
                        0.03,
                        layer.radius,
                        ORDER,
                    );
                }
            }
        } else {
            canvas.rounded_rect(
                button.x,
                button.y,
                button.width,
                button.height,
                edge,
                0.03,
                radius,
                ORDER,
            );
            canvas.rounded_rect(
                button.x + 1.0,
                button.y + 1.0,
                (button.width - 2.0).max(1.0),
                (button.height - 2.0).max(1.0),
                fill,
                0.02,
                (radius - 1.0).max(0.0),
                ORDER + 1,
            );
        }
        let requested_size: f32 = match profile.icon_size.unwrap_or_default() {
            WindowControlSize::Compact => 9.0,
            WindowControlSize::Standard => 11.0,
            WindowControlSize::Large => 14.0,
        };
        let size = requested_size.min((button.width.min(button.height) - 6.0).max(2.0));
        let weight: f32 = match profile.icon_weight.unwrap_or_default() {
            WindowControlWeight::Fine => 1.0,
            WindowControlWeight::Regular => 1.5,
            WindowControlWeight::Bold => 2.0,
        };
        let weight = weight.min(size * 0.25);
        let half = size * 0.5;
        match window_control_glyph(action, maximized) {
            WindowControlGlyph::Minimize => canvas.line(
                center_x - half,
                center_y,
                center_x + half,
                center_y,
                weight,
                0.0,
                glyph_color,
                ORDER + 3,
            ),
            WindowControlGlyph::Maximize => draw_window_control_box(
                canvas,
                [center_x - half, center_y - half, size, weight],
                glyph_color,
                fill,
                ORDER + 3,
            ),
            WindowControlGlyph::Restore => {
                let offset = size * 0.24;
                draw_window_control_box(
                    canvas,
                    [
                        center_x - half + offset,
                        center_y - half,
                        size - offset,
                        weight,
                    ],
                    glyph_color,
                    fill,
                    ORDER + 2,
                );
                draw_window_control_box(
                    canvas,
                    [
                        center_x - half,
                        center_y - half + offset,
                        size - offset,
                        weight,
                    ],
                    glyph_color,
                    fill,
                    ORDER + 4,
                );
            }
            WindowControlGlyph::Close => canvas.close_glyph(
                center_x,
                glyph_color,
                size,
                weight,
                center_y,
                ORDER + 3,
            ),
        }
    }
}

fn draw_window_control_box(
    canvas: &mut impl WindowControlCanvas,
    [x, y, size, weight]: [f32; 4],
    color: [f32; 4],
    fill: [f32; 4],
    order: u8,
) {
    canvas.rounded_rect(x, y, size, size, color, 0.0, 1.5, order);
    canvas.rounded_rect(
        x + weight,
        y + weight,
        (size - weight * 2.0).max(0.5),
        (size - weight * 2.0).max(0.5),
        fill,
        0.0,
        (1.5 - weight).max(0.0),
        order + 1,
    );
}

fn muted_alpha(mut color: [f32; 4], alpha: f32) -> [f32; 4] {
    color[3] *= alpha;
    color
}

#[inline]
fn color_u8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
        (c[3].clamp(0.0, 1.0) * 255.0) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_titles_remain_readable_with_legacy_imports_and_custom_fills() {
        for entry in crate::automexia::theme_gallery::builtins() {
            let colors = entry.theme.unwrap().colors;
            let fills = island_fills(colors.background.0);
            for fill in [
                fills.active,
                fills.inactive,
                [1.0; 4],
                [0.0; 4],
                [0.9, 0.15, 0.6, 0.5],
                [0.4, 0.4, 0.4, 1.0],
            ] {
                for requested in [colors.tabs, colors.tabs_active, [0.01; 4], [0.99; 4]] {
                    let ink =
                        color_u8(tab_title_color(requested, colors.background.0, fill))
                            .map(|channel| f32::from(channel) / 255.0);
                    let surface = color_u8(opaque_over(colors.background.0, fill))
                        .map(|channel| f32::from(channel) / 255.0);
                    assert!(
                        automexia_ui_model::contrast_ratio(ink, surface) >= 4.5,
                        "{}",
                        entry.name
                    );
                    assert_eq!(ink[3], 1.0);
                }
            }
        }
    }

    #[derive(Debug, PartialEq)]
    enum RecordedWindowControlOp {
        RoundedRect {
            x: f32,
            y: f32,
            width: f32,
            height: f32,
            border_radius: f32,
            order: u8,
        },
        Line {
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
            width: f32,
            order: u8,
        },
        CloseGlyph {
            center_x: f32,
            hovered: bool,
            center_y: f32,
            order: u8,
        },
    }

    #[derive(Default)]
    struct RecordingWindowControlCanvas {
        ops: Vec<RecordedWindowControlOp>,
    }

    impl WindowControlCanvas for RecordingWindowControlCanvas {
        fn rounded_rect(
            &mut self,
            x: f32,
            y: f32,
            width: f32,
            height: f32,
            _color: [f32; 4],
            _depth: f32,
            border_radius: f32,
            order: u8,
        ) {
            self.ops.push(RecordedWindowControlOp::RoundedRect {
                x,
                y,
                width,
                height,
                border_radius,
                order,
            });
        }

        fn line(
            &mut self,
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
            width: f32,
            _depth: f32,
            _color: [f32; 4],
            order: u8,
        ) {
            self.ops.push(RecordedWindowControlOp::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                order,
            });
        }

        fn close_glyph(
            &mut self,
            center_x: f32,
            _color: [f32; 4],
            _size: f32,
            _weight: f32,
            center_y: f32,
            order: u8,
        ) {
            self.ops.push(RecordedWindowControlOp::CloseGlyph {
                center_x,
                hovered: false,
                center_y,
                order,
            });
        }
    }

    #[test]
    fn island_geometry_invariants() {
        const {
            assert!(TAB_INSET_Y * 2.0 < ISLAND_HEIGHT);
            assert!(CLOSE_MARGIN_RIGHT + CLOSE_HIT_HALF_WIDTH < CLOSE_MIN_ISLAND_WIDTH);
            assert!(CLOSE_HOVER_HALF * 2.0 <= ISLAND_HEIGHT - TAB_INSET_Y * 2.0);
        }
    }

    #[test]
    fn local_tab_rail_has_disjoint_select_close_and_add_targets() {
        let panel = [0.0, 0.0, 640.0, 500.0];
        let root = [12.0, 52.0];
        let rail = pane_local_tab_rail_logical_rect(panel, root, 1.0, 3).unwrap();
        let layout = local_tab_strip_layout(rail, 3).unwrap();
        let tabs = (0..layout.count)
            .map(|index| layout.tab(index).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(tabs.len(), 3);
        assert!(tabs
            .windows(2)
            .all(|pair| pair[0].x + pair[0].width < pair[1].x));
        let add = layout.add();
        assert!(tabs[2].x + tabs[2].width < add.x);

        let island = Island::new([0.5; 4], [1.0; 4], false, 240.0, true);
        let first = tabs[0];
        assert_eq!(
            island.local_tab_action_at(
                panel,
                root,
                1.0,
                3,
                first.x + 8.0,
                first.y + first.height / 2.0,
            ),
            Some(LocalTabAction::Select(0))
        );
        assert_eq!(
            island.local_tab_action_at(
                panel,
                root,
                1.0,
                3,
                first.x + first.width - 5.0,
                first.y + first.height / 2.0,
            ),
            Some(LocalTabAction::Close(0))
        );
        assert_eq!(
            island.local_tab_action_at(
                panel,
                root,
                1.0,
                3,
                add.x + add.width / 2.0,
                add.y + add.height / 2.0,
            ),
            Some(LocalTabAction::New)
        );
    }

    #[test]
    fn local_tab_rail_stays_inside_extreme_narrow_viewports() {
        for width in [300.0, 120.0, 24.0] {
            let rail = [0.0, 0.0, width, 36.0];
            let layout = local_tab_strip_layout(rail, 28).unwrap();
            let tabs = (0..layout.count)
                .map(|index| layout.tab(index).unwrap())
                .collect::<Vec<_>>();
            assert_eq!(tabs.len(), 28);
            assert!(tabs.iter().all(|tab| {
                tab.x.is_finite()
                    && tab.width.is_finite()
                    && tab.x >= 0.0
                    && tab.x + tab.width <= width
            }));
            let add = layout.add();
            assert!(add.x >= 0.0);
            assert!(add.x + add.width <= width);
        }
    }

    #[test]
    fn local_tab_hit_testing_is_pane_scoped_at_hidpi() {
        let scale = 2.0;
        let root = [24.0, 104.0];
        let left_panel = [0.0, 0.0, 640.0, 700.0];
        let right_panel = [640.0, 0.0, 640.0, 700.0];
        let left_rail =
            pane_local_tab_rail_logical_rect(left_panel, root, scale, 2).unwrap();
        let layout = local_tab_strip_layout(left_rail, 2).unwrap();
        let first = layout.tab(0).unwrap();
        let hit_x = (first.x + 8.0) * scale;
        let hit_y = (first.y + first.height * 0.5) * scale;
        let island = Island::new([0.5; 4], [1.0; 4], false, 240.0, true);

        assert!(island.local_tab_rail_contains(left_panel, root, scale, 2, hit_x, hit_y,));
        assert_eq!(
            island.local_tab_action_at(left_panel, root, scale, 2, hit_x, hit_y,),
            Some(LocalTabAction::Select(0))
        );
        assert!(!island.local_tab_rail_contains(
            right_panel,
            root,
            scale,
            2,
            hit_x,
            hit_y,
        ));
        assert_eq!(
            island.local_tab_action_at(right_panel, root, scale, 2, hit_x, hit_y,),
            None
        );
    }

    /// The regression that shipped: `window_width` is physical while draws
    /// are logical, so centring on it put the title off the right edge of a
    /// 2x display and nothing appeared at all.
    #[test]
    fn single_title_is_centred_in_logical_pixels() {
        // 1600 physical at 2x is an 800pt strip, so a 100pt title starts at
        // 350, not at 750 (which would be centred on the physical width and
        // sit past the right edge).
        let x = single_title_x(1600.0, 2.0, 100.0, 0.0);
        assert_eq!(x, 350.0);
        assert!(x + 100.0 <= 800.0, "title must stay on screen: {x}");

        // At 1x the two agree, which is why this only showed up on retina.
        assert_eq!(single_title_x(800.0, 1.0, 100.0, 0.0), 350.0);
    }

    #[test]
    fn single_title_never_reaches_under_the_traffic_lights() {
        let margin = 76.0;
        // A title wider than the strip would centre at a negative x.
        let x = single_title_x(1600.0, 2.0, 900.0, margin);
        assert_eq!(x, margin + TAB_PADDING_X);
    }

    #[test]
    fn single_title_budget_leaves_both_margins() {
        // 800pt strip, no left margin: full width less the right margin and
        // the padding on each side.
        assert_eq!(
            single_title_budget(1600.0, 2.0, 0.0),
            800.0 - ISLAND_MARGIN_RIGHT - TAB_PADDING_X * 2.0
        );
        // The macOS left margin comes off the top of that.
        assert_eq!(
            single_title_budget(1600.0, 2.0, 76.0),
            800.0 - 76.0 - ISLAND_MARGIN_RIGHT - TAB_PADDING_X * 2.0
        );
        // A window too narrow to hold any text yields no budget, not a
        // negative one that would underflow the truncation.
        assert_eq!(single_title_budget(100.0, 2.0, 76.0), 0.0);
    }

    /// A lone title gets far more room than a tab slot would give it, which
    /// is the point of dropping the island.
    #[test]
    fn single_title_budget_beats_a_tab_slot() {
        let slot = tab_strip_layout(1600.0, 2.0, 1, 240.0).tab_width;
        let slot_budget = (slot - TAB_PADDING_X * 2.0).max(0.0);
        assert!(
            single_title_budget(1600.0, 2.0, 0.0) > slot_budget,
            "expected more than a slot's {slot_budget}"
        );
    }

    #[test]
    fn island_rect_insets_slot_and_clamps_radius() {
        // Slot at x=100, width 180 → island inset by half the gap on
        // each side and TAB_INSET_Y vertically.
        let (x, y, w, h, radius) =
            island_rect(100.0, 180.0, ISLAND_HEIGHT, TAB_GAP, TAB_INSET_Y);
        assert_eq!(x, 100.0 + TAB_GAP / 2.0);
        assert_eq!(y, TAB_INSET_Y);
        assert_eq!(w, 180.0 - TAB_GAP);
        assert_eq!(h, ISLAND_HEIGHT - TAB_INSET_Y * 2.0);
        assert_eq!(radius, TAB_RADIUS);

        let (_, _, w, h, radius) =
            island_rect(0.0, 4.0, ISLAND_HEIGHT, TAB_GAP, TAB_INSET_Y);
        assert_eq!(w, 0.0);
        assert_eq!(radius, 0.0);
        assert!(radius <= h / 2.0);
    }

    #[test]
    fn appearance_chrome_does_not_inherit_window_alpha() {
        for entry in crate::automexia::theme_gallery::builtins() {
            let colors = entry.theme.unwrap().colors;
            for alpha in [0.0, 0.01, 0.25, 0.5, 0.99, 1.0] {
                let mut window = colors.background.0;
                window[3] = alpha;
                let base = UiTheme::from_colors(&colors);
                let header = header_theme(&base, Default::default(), window);
                let background = over(window, header.surface);
                assert_eq!(
                    background[3], 1.0,
                    "opaque header over window alpha {alpha}"
                );
                let fills = island_fills(background);
                for fill in [fills.active, fills.inactive] {
                    assert_eq!(
                        fill[3], 1.0,
                        "default tabs stay opaque for {}",
                        entry.name
                    );
                    let ink = tab_title_color(colors.tabs_active, background, fill);
                    assert!(automexia_ui_model::contrast_ratio(ink, fill) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn island_fills_adapt_to_background_luminance() {
        let dark = island_fills([0.06, 0.05, 0.06, 1.0]);
        let light = island_fills([0.98, 0.98, 0.97, 1.0]);
        // Dark fills preserve the theme hue and use opaque surfaces; active
        // tabs remain visibly brighter. Light themes retain adaptive contrast.
        assert!(dark.active[2] > dark.inactive[2]);
        assert_eq!(dark.active[3], 1.0);
        assert_eq!(dark.inactive[3], 1.0);
        assert!(light.inactive[0] < 0.98);
        // On light themes the active island must read as the brighter,
        // elevated card: a strong white overlay against the recessed
        // black-tinted inactive fill.
        assert!(light.active[0] > light.inactive[0]);
        assert_eq!(light.active[3], 1.0);
        assert_eq!(light.inactive[3], 1.0);
        // Both palettes use a subtle keyline to remain legible over glass.
        assert!(light.outline.is_some());
        assert!(dark.outline.is_some());
    }

    #[test]
    fn over_composites_source_over_destination() {
        let dst = [0.2, 0.4, 0.6, 1.0];
        let out = over(dst, [1.0, 1.0, 1.0, 0.25]);
        assert!((out[0] - 0.4).abs() < 1e-6);
        assert!((out[1] - 0.55).abs() < 1e-6);
        assert!((out[2] - 0.7).abs() < 1e-6);
        assert_eq!(out[3], 1.0);
        // Zero-alpha source is a no-op; full-alpha replaces.
        assert_eq!(over(dst, [0.9, 0.1, 0.3, 0.0]), dst);
        assert_eq!(over(dst, [0.9, 0.1, 0.3, 1.0]), [0.9, 0.1, 0.3, 1.0]);
    }

    #[test]
    fn test_island_initialization() {
        let inactive_color = [0.5, 0.5, 0.5, 1.0];
        let active_color = [0.9, 0.9, 0.9, 1.0];

        let island = Island::new(inactive_color, active_color, true, 240.0, false);

        assert_eq!(island.inactive_text_color, inactive_color);
        assert_eq!(island.active_text_color, active_color);
        assert!(island.hide_if_single);
    }

    #[test]
    fn caption_accessibility_matches_visible_hit_targets_and_window_state() {
        use accesskit::{Action, Role};
        for custom in [false, true] {
            for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
                let mut island = Island::new([1.0; 4], [1.0; 4], true, 240.0, custom);
                for maximized in [false, true] {
                    island.window_maximized = maximized;
                    let nodes = island.accessibility_controls(
                        900.0 * scale,
                        600.0 * scale,
                        scale,
                        1,
                    );
                    assert_eq!(nodes.len(), if custom { 3 } else { 0 });
                    for (element, action) in nodes.iter().zip([
                        ChromeAction::Minimize,
                        ChromeAction::Maximize,
                        ChromeAction::CloseWindow,
                    ]) {
                        assert_eq!(element.node.role(), Role::Button);
                        assert!(element.node.supports_action(Action::Click));
                        assert_eq!(
                            Some(element.key),
                            crate::accessibility::caption_key(action, maximized)
                        );
                        let bounds = element.node.bounds().unwrap();
                        assert_eq!(
                            island.chrome_action_at(
                                900.0 * scale,
                                600.0 * scale,
                                scale,
                                1,
                                (bounds.x0 + bounds.x1) as f32 / (2.0 * scale),
                                (bounds.y0 + bounds.y1) as f32 / (2.0 * scale)
                            ),
                            Some(action)
                        );
                    }
                    if custom {
                        assert_eq!(
                            nodes[1].node.label(),
                            Some(if maximized {
                                "Restore window"
                            } else {
                                "Maximize window"
                            })
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn custom_chrome_actions_have_disjoint_hit_targets() {
        let island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        let layout = tab_strip_layout(1_280.0, 1.0, 2, 240.0);
        let actions_x = layout.actions_x;
        assert_eq!(
            island.chrome_action_at(1_280.0, 760.0, 1.0, 2, actions_x + 10.0, 33.0),
            Some(ChromeAction::NewTab)
        );
        assert_eq!(
            island.chrome_action_at(1_280.0, 760.0, 1.0, 2, actions_x + 44.0, 33.0),
            Some(ChromeAction::OpenPalette)
        );
        assert_eq!(
            island.chrome_action_at(1_280.0, 760.0, 1.0, 2, 1_165.0, 33.0),
            Some(ChromeAction::Minimize)
        );
        assert_eq!(
            island.chrome_action_at(1_280.0, 760.0, 1.0, 2, 1_215.0, 33.0),
            Some(ChromeAction::Maximize)
        );
        assert_eq!(
            island.chrome_action_at(1_280.0, 760.0, 1.0, 2, 1_265.0, 33.0),
            Some(ChromeAction::CloseWindow)
        );
        for scale in [1.25_f32, 1.5, 2.0] {
            let physical_width = 1_280.0 * scale;
            let physical_height = 760.0 * scale;
            assert_eq!(
                island.chrome_action_at(
                    physical_width,
                    physical_height,
                    scale,
                    2,
                    (physical_width - 24.0) / scale,
                    32.0 / scale,
                ),
                Some(ChromeAction::CloseWindow),
                "close target should survive {scale}x physical scaling",
            );
        }
    }

    #[test]
    fn branded_window_control_visuals_are_bounded_and_distinct() {
        let layout = window_control_visual_layout(
            42.0,
            1_160.0,
            40.0,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
        );
        let mut previous_right = None;
        for button in layout.buttons {
            assert_eq!(button.width, 30.0);
            assert!(button.height >= 24.0);
            assert!(button.x >= 1_160.0);
            assert!(button.y >= 0.0);
            assert!(button.x + button.width <= 1_280.0);
            assert!(button.y + button.height <= 42.0);
            if let Some(previous_right) = previous_right {
                assert!(button.x > previous_right);
            }
            previous_right = Some(button.x + button.width);
        }
        assert_ne!(
            window_control_accent(
                ChromeAction::Minimize,
                UiTheme::from_colors(&rio_backend::config::colors::Colors::default())
            ),
            window_control_accent(
                ChromeAction::Maximize,
                UiTheme::from_colors(&rio_backend::config::colors::Colors::default())
            )
        );
        assert_ne!(
            window_control_accent(
                ChromeAction::Maximize,
                UiTheme::from_colors(&rio_backend::config::colors::Colors::default())
            ),
            window_control_accent(
                ChromeAction::CloseWindow,
                UiTheme::from_colors(&rio_backend::config::colors::Colors::default())
            )
        );

        let theme = UiTheme::resolve([0.01, 0.04, 0.08, 1.0], [0.9; 4], [0.6; 4]);
        let rest = window_control_colors(
            theme,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
            ChromeAction::Minimize,
            false,
            false,
            true,
        );
        let hover = window_control_colors(
            theme,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
            ChromeAction::Minimize,
            true,
            false,
            true,
        );
        let held = window_control_colors(
            theme,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
            ChromeAction::Minimize,
            true,
            true,
            true,
        );
        let inactive = window_control_colors(
            theme,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
            ChromeAction::Minimize,
            false,
            false,
            false,
        );
        assert_ne!(rest, hover);
        assert_ne!(hover, held);
        assert_ne!(rest, inactive);
    }

    #[test]
    fn window_controls_keep_contrast_for_every_style_theme_and_state() {
        for palette in crate::automexia::theme_gallery::builtins()
            .into_iter()
            .map(|e| e.theme.unwrap().colors)
        {
            let theme = UiTheme::from_colors(&palette);
            for &style in WindowControlStyle::ALL {
                for focused in [true, false] {
                    for (hover, pressed) in [(false, false), (true, false), (true, true)]
                    {
                        for action in [
                            ChromeAction::Minimize,
                            ChromeAction::Maximize,
                            ChromeAction::CloseWindow,
                        ] {
                            for profile in [WindowControlProfile::default(),WindowControlProfile {
                                background:Some(rio_backend::config::presentation::Rgba::from_bytes([245,245,245,255])),
                                close:Some(rio_backend::config::presentation::Rgb::from_bytes([250,250,250])),
                                ..Default::default()
                            }] {
                                let (fill,_,glyph)=window_control_colors(theme,style,profile,action,hover,pressed,focused);
                                assert!(automexia_ui_model::contrast_ratio(glyph,fill)>=4.5);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn window_controls_spacing_changes_the_gap_without_resizing_buttons() {
        let controls_x = 37.0;
        let slot_width = 46.0;
        for &style in WindowControlStyle::ALL {
            for &size in WindowControlSize::ALL {
                let layouts = [
                    WindowControlSpacing::Tight,
                    WindowControlSpacing::Balanced,
                    WindowControlSpacing::Airy,
                ]
                .map(|spacing| {
                    window_control_visual_layout(
                        38.0,
                        controls_x,
                        slot_width,
                        style,
                        WindowControlProfile {
                            size: Some(size),
                            spacing: Some(spacing),
                            ..Default::default()
                        },
                    )
                    .buttons
                });
                let [tight, balanced, airy] = layouts;
                for buttons in layouts {
                    for (index, button) in buttons.iter().enumerate() {
                        let slot_x = controls_x + index as f32 * slot_width;
                        assert!(button.x >= slot_x);
                        assert!(button.x + button.width <= slot_x + slot_width);
                        assert_eq!(button.width, balanced[index].width);
                        assert_eq!(button.height, balanced[index].height);
                    }
                }
                assert_eq!(tight[1], balanced[1]);
                assert_eq!(airy[1], balanced[1]);
                for index in 0..2 {
                    let gap = |buttons: [WindowControlRect; 3]| {
                        buttons[index + 1].x - buttons[index].x - buttons[index].width
                    };
                    assert!(gap(tight) < gap(balanced) && gap(balanced) < gap(airy));
                }
            }
        }
    }

    #[test]
    fn window_controls_size_presets_change_dimensions() {
        for &style in WindowControlStyle::ALL {
            let [compact, standard, large] = [
                WindowControlSize::Compact,
                WindowControlSize::Standard,
                WindowControlSize::Large,
            ]
            .map(|size| {
                window_control_visual_layout(
                    38.0,
                    0.0,
                    46.0,
                    style,
                    WindowControlProfile {
                        size: Some(size),
                        ..Default::default()
                    },
                )
                .buttons[0]
            });
            assert!(compact.width < standard.width && standard.width < large.width);
            assert!(compact.height < standard.height && standard.height < large.height);
        }
    }

    #[test]
    fn window_controls_styles_are_distinct_and_bounded_for_all_size_choices() {
        let theme = UiTheme::from_colors(&rio_backend::config::colors::Colors::default());
        let mut designs = Vec::new();
        for &style in WindowControlStyle::ALL {
            for &size in WindowControlSize::ALL {
                for &spacing in WindowControlSpacing::ALL {
                    for (header, width) in
                        [(12.0, 12.0), (32.0, 24.0), (46.0, 42.0), (64.0, 56.0)]
                    {
                        let mut appearance = WindowControlsAppearance {
                            style: Some(style),
                            ..Default::default()
                        };
                        *appearance.profile_mut(style) = WindowControlProfile {
                            size: Some(size),
                            spacing: Some(spacing),
                            icon_size: Some(WindowControlSize::Large),
                            icon_weight: Some(WindowControlWeight::Bold),
                            ..Default::default()
                        };
                        let mut canvas = RecordingWindowControlCanvas::default();
                        draw_window_controls(
                            &mut canvas,
                            WindowControlRenderContext {
                                appearance,
                                theme,
                                hover: Some(ChromeAction::Maximize),
                                pressed: Some(ChromeAction::Maximize),
                                maximized: true,
                                focused: true,
                                header_height: header,
                                controls_x: 0.0,
                                button_width: width,
                            },
                        );
                        assert!(!canvas.ops.is_empty());
                        for op in &canvas.ops {
                            if let RecordedWindowControlOp::RoundedRect {
                                x,
                                y,
                                width: w,
                                height: h,
                                ..
                            } = op
                            {
                                assert!(
                                    *x >= 0.0
                                        && *y >= 0.0
                                        && x + w <= width * 3.0 + 0.001
                                        && y + h <= header + 0.001,
                                    "{style:?}: {op:?}"
                                );
                            }
                        }
                    }
                }
            }
            let mut canvas = RecordingWindowControlCanvas::default();
            draw_window_controls(
                &mut canvas,
                WindowControlRenderContext {
                    appearance: WindowControlsAppearance {
                        style: Some(style),
                        ..Default::default()
                    },
                    theme,
                    hover: None,
                    pressed: None,
                    maximized: false,
                    focused: true,
                    header_height: 46.0,
                    controls_x: 0.0,
                    button_width: 42.0,
                },
            );
            designs.push(canvas.ops);
        }
        // Soft and Outline share geometry; their paint colors are deliberately different.
        assert_ne!(designs[0], designs[1]);
        assert_ne!(designs[0], designs[3]);
        let soft = window_control_colors(
            theme,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
            ChromeAction::Minimize,
            false,
            false,
            true,
        );
        let outline = window_control_colors(
            theme,
            WindowControlStyle::Outline,
            WindowControlProfile::default(),
            ChromeAction::Minimize,
            false,
            false,
            true,
        );
        assert_ne!(soft, outline);
    }

    #[test]
    fn window_controls_submit_only_cards_and_glyphs_in_every_visual_state() {
        let theme = UiTheme::resolve([0.01, 0.04, 0.08, 1.0], [0.9; 4], [0.6; 4]);
        let pointer_states = [
            (None, None),
            (Some(ChromeAction::Minimize), None),
            (Some(ChromeAction::Minimize), Some(ChromeAction::Minimize)),
            (Some(ChromeAction::Maximize), None),
            (Some(ChromeAction::Maximize), Some(ChromeAction::Maximize)),
            (Some(ChromeAction::CloseWindow), None),
            (
                Some(ChromeAction::CloseWindow),
                Some(ChromeAction::CloseWindow),
            ),
        ];
        for focused in [true, false] {
            for maximized in [false, true] {
                for (hover, pressed) in pointer_states {
                    let mut canvas = RecordingWindowControlCanvas::default();
                    draw_window_controls(
                        &mut canvas,
                        WindowControlRenderContext {
                            appearance: WindowControlsAppearance {
                                style: Some(WindowControlStyle::Glass),
                                ..Default::default()
                            },
                            theme,
                            hover,
                            pressed,
                            maximized,
                            focused,
                            header_height: 42.0,
                            controls_x: 1_160.0,
                            button_width: 40.0,
                        },
                    );

                    let decorative_rails: Vec<_> = canvas
                        .ops
                        .iter()
                        .filter(|op| {
                            matches!(
                                op,
                                RecordedWindowControlOp::RoundedRect {
                                    width,
                                    height,
                                    y,
                                    ..
                                } if *height <= 2.0 && *width >= 8.0 && *y > 8.0
                            )
                        })
                        .collect();
                    assert!(
                        decorative_rails.is_empty(),
                        "caption controls must not paint decorative underline rails: {decorative_rails:#?}"
                    );

                    // Three flat plates (two layers each) plus the four glyph strokes.
                    let expected_ops = 10 + if maximized { 2 } else { 0 };
                    assert_eq!(
                        canvas.ops.len(),
                        expected_ops,
                        "unexpected layers for hover={hover:?}, pressed={pressed:?}, maximized={maximized}, focused={focused}"
                    );
                }
            }
        }
    }

    #[test]
    fn caption_controls_are_flat_plates_in_every_state() {
        let theme = UiTheme::resolve([0.01, 0.04, 0.08, 1.0], [0.9; 4], [0.6; 4]);
        for hover in [None, Some(ChromeAction::CloseWindow)] {
            let mut canvas = RecordingWindowControlCanvas::default();
            draw_window_controls(
                &mut canvas,
                WindowControlRenderContext {
                    appearance: WindowControlsAppearance {
                        style: Some(WindowControlStyle::Glass),
                        ..Default::default()
                    },
                    theme,
                    hover,
                    pressed: hover,
                    maximized: false,
                    focused: true,
                    header_height: 46.0,
                    controls_x: 100.0,
                    button_width: 42.0,
                },
            );
            let highlights: Vec<_> = canvas
                .ops
                .iter()
                .filter_map(|op| {
                    if let RecordedWindowControlOp::RoundedRect {
                        x,
                        y,
                        width,
                        height,
                        ..
                    } = op
                    {
                        if *height <= 1.0 && *width >= 8.0 {
                            return Some((*x, *y, *width));
                        }
                    }
                    None
                })
                .collect();
            assert!(highlights.is_empty(), "caption plates carry no reflection");
        }
    }

    #[test]
    fn window_controls_render_as_independent_cards_without_a_group_container() {
        let layout = window_control_visual_layout(
            42.0,
            1_160.0,
            40.0,
            WindowControlStyle::Soft,
            WindowControlProfile::default(),
        );

        insta::assert_debug_snapshot!(layout, @r###"
        WindowControlVisualLayout {
            buttons: [
                WindowControlRect {
                    x: 1165.0,
                    y: 6.0,
                    width: 30.0,
                    height: 30.0,
                },
                WindowControlRect {
                    x: 1205.0,
                    y: 6.0,
                    width: 30.0,
                    height: 30.0,
                },
                WindowControlRect {
                    x: 1245.0,
                    y: 6.0,
                    width: 30.0,
                    height: 30.0,
                },
            ],
        }
        "###);
    }

    #[test]
    fn maximize_control_switches_to_restore_for_maximized_windows() {
        assert_eq!(
            window_control_glyph(ChromeAction::Maximize, false),
            WindowControlGlyph::Maximize
        );
        assert_eq!(
            window_control_glyph(ChromeAction::Maximize, true),
            WindowControlGlyph::Restore
        );
        let mut island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        assert!(island.set_window_maximized(true));
        assert!(island.is_window_maximized());
        assert!(!island.set_window_maximized(true));
    }

    #[test]
    fn chrome_release_requires_the_same_control_and_cancels_drag_away() {
        assert!(window_control_release_matches(
            ChromeAction::Maximize,
            Some(ChromeAction::Maximize)
        ));
        assert!(!window_control_release_matches(
            ChromeAction::Maximize,
            Some(ChromeAction::CloseWindow)
        ));
        assert!(!window_control_release_matches(
            ChromeAction::Maximize,
            None
        ));
    }

    #[test]
    fn chrome_press_latch_is_explicit_and_cancellable() {
        let mut island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        assert!(island.set_chrome_pressed(Some(ChromeAction::Maximize)));
        assert_eq!(island.chrome_pressed, Some(ChromeAction::Maximize));
        assert!(island.cancel_chrome_press());
        assert_eq!(island.chrome_pressed, None);
        assert!(!island.cancel_chrome_press());
    }

    #[test]
    fn space_below_window_header_has_no_workspace_action_hit_targets() {
        let island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        let metrics = chrome_metrics(1_280.0, 760.0, 1.0, Default::default());
        assert_eq!(
            island.chrome_action_at(
                1_280.0,
                760.0,
                1.0,
                2,
                640.0,
                metrics.content_top() + 10.0,
            ),
            None
        );
    }

    #[test]
    fn distro_tab_icons_remain_readable_over_transparent_custom_fills() {
        for brand in automexia_ui_model::os_brand::ALL {
            for base in [[0.03, 0.04, 0.05, 1.0], [0.97, 0.98, 0.99, 1.0]] {
                for alpha in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    for fill in [[1.0, 1.0, 1.0, alpha], [0.0, 0.0, 0.0, alpha]] {
                        for active in [false, true] {
                            let foreground =
                                tab_title_color(brand.accent(active), base, fill);
                            let background = opaque_over(base, fill);
                            assert!(
                                automexia_ui_model::contrast_ratio(
                                    foreground, background
                                ) >= 4.5,
                                "{} loses contrast at alpha {alpha}",
                                brand.name
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn profile_title_distinguishes_windows_drives_from_posix_paths() {
        assert_eq!(
            normalized_profile_title(
                "developer@DEVBOX: D:/workspaces/projects/automexia"
            ),
            "PowerShell"
        );
        assert_eq!(
            normalized_profile_title("developer@DEVBOX:/mnt/d/workspaces"),
            "developer@DEVBOX:/mnt/d/workspaces"
        );
        assert_eq!(
            normalized_profile_title("PowerShell - D:/workspaces"),
            "PowerShell"
        );
        assert_eq!(
            normalized_profile_title("CMD - D:\\workspaces"),
            "Command Prompt"
        );
        assert_eq!(normalized_profile_title("wsl.exe"), "WSL");
        // The console's own title for a program that was started elsewhere.
        assert_eq!(
            normalized_profile_title(r"C:\Windows\system32\cmd.exe"),
            "Command Prompt"
        );
        assert_eq!(
            normalized_profile_title(r"C:\Windows\System32\wsl.exe"),
            "WSL"
        );
        // A title alone cannot claim Ubuntu branding; only OS metadata can.
        assert_eq!(profile_icon("Ubuntu"), "\u{f489}");
        assert_ne!(profile_icon("Command Prompt"), profile_icon("PowerShell"));
        assert_ne!(
            profile_accent("Command Prompt", true),
            profile_accent("PowerShell", true)
        );
    }

    #[test]
    fn test_island_height() {
        let island = Island::new(
            [0.8, 0.8, 0.8, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            false,
            240.0,
            false,
        );
        assert_eq!(island.height(), ISLAND_HEIGHT);
    }

    fn test_island() -> Island {
        Island::new(
            [0.5, 0.5, 0.5, 1.0],
            [0.9, 0.9, 0.9, 1.0],
            false,
            240.0,
            false,
        )
    }

    #[test]
    fn hide_single_tab_retains_application_caption_input_and_paint() {
        for custom in [false, true] {
            let island = Island::new([1.0; 4], [1.0; 4], true, 240.0, custom);
            assert_eq!(island.is_visible(1), custom);
            assert!(island.is_visible(2));
            let layout = island.tab_strip_layout(900.0, 600.0, 1.0, 1, 240.0);
            assert_eq!(
                island.chrome_action_at(
                    900.0,
                    600.0,
                    1.0,
                    1,
                    layout.actions_x + 5.0,
                    20.0
                ),
                custom.then_some(ChromeAction::NewTab)
            );
        }
    }

    #[test]
    fn native_chrome_does_not_reserve_custom_control_slots() {
        let island = test_island();
        for scale in [1.0, 1.25, 2.0] {
            let layout =
                island.tab_strip_layout(900.0 * scale, 600.0 * scale, scale, 8, 240.0);
            assert_eq!(layout.controls_x, 900.0);
            // Reclaimed space can contain the palette action, never a hidden
            // minimize/maximize/close control.
            assert!(!matches!(
                island.chrome_action_at(
                    900.0 * scale,
                    600.0 * scale,
                    scale,
                    8,
                    890.0,
                    20.0
                ),
                Some(
                    ChromeAction::Minimize
                        | ChromeAction::Maximize
                        | ChromeAction::CloseWindow
                )
            ));
        }
    }

    #[test]
    fn caption_controls_reject_nonfinite_pointer_coordinates() {
        let island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        for x in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            900.0,
            901.0,
        ] {
            assert_eq!(island.chrome_action_at(900.0, 600.0, 1.0, 1, x, 20.0), None);
        }
    }

    #[test]
    fn application_controls_keep_the_same_geometry_across_native_scales() {
        let island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            for width in [320.0, 500.0, 900.0, 1600.0] {
                let layout = island.tab_strip_layout(
                    width * scale,
                    600.0 * scale,
                    scale,
                    4,
                    240.0,
                );
                let expected_leading = chrome_metrics(
                    width * scale,
                    600.0 * scale,
                    scale,
                    island.appearance,
                )
                .leading_width;
                assert_eq!(layout.left_margin, expected_leading);
                for (index, action) in [
                    ChromeAction::Minimize,
                    ChromeAction::Maximize,
                    ChromeAction::CloseWindow,
                ]
                .into_iter()
                .enumerate()
                {
                    let x = layout.controls_x
                        + (index as f32 + 0.5) * layout.window_button_width;
                    assert_eq!(
                        island.chrome_action_at(
                            width * scale,
                            600.0 * scale,
                            scale,
                            4,
                            x,
                            20.0
                        ),
                        Some(action)
                    );
                }
            }
        }
    }

    #[test]
    fn an_untouched_rename_field_never_becomes_the_title() {
        let mut island = test_island();
        island.rename_input = "shell".to_string();
        assert_eq!(island.typed_title(), None);
        island.rename_edited = true;
        assert_eq!(island.typed_title(), Some(Some("shell".to_string())));
        island.rename_input = "  ".to_string();
        assert_eq!(island.typed_title(), Some(None));
    }

    #[test]
    fn tab_rename_is_utf8_safe_control_free_and_byte_bounded() {
        let value = format!("{}\nignored", "é".repeat(PICKER_MAX_RENAME_BYTES));
        let bounded = bounded_rename(&value);
        assert!(bounded.len() <= PICKER_MAX_RENAME_BYTES);
        assert!(bounded.is_char_boundary(bounded.len()));
        assert!(bounded.chars().all(|ch| !ch.is_control()));

        let mut target = "x".repeat(PICKER_MAX_RENAME_BYTES - 1);
        push_bounded_rename(&mut target, "éoverflow");
        assert_eq!(target.len(), PICKER_MAX_RENAME_BYTES - 1);
    }

    #[test]
    fn live_config_update_preserves_runtime_state() {
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(41),
        });
        island.color_picker_tab = Some(2);
        island.rename_input = "deploy-prod".to_string();
        island.set_close_hover(true);
        island.set_chrome_hover(Some(ChromeAction::OpenPalette));
        let progress_started_at = island.progress_started_at;
        let progress_last_seen = island.progress_last_seen;

        island.update_config(
            [0.1, 0.2, 0.3, 1.0],
            [0.9, 0.8, 0.7, 1.0],
            true,
            180.0,
            false,
        );

        assert_eq!(island.progress_state, Some(ProgressState::Set));
        assert_eq!(island.progress_value, Some(41));
        assert_eq!(island.progress_started_at, progress_started_at);
        assert_eq!(island.progress_last_seen, progress_last_seen);
        assert_eq!(island.color_picker_tab, Some(2));
        assert_eq!(island.rename_input, "deploy-prod");
        assert!(island.close_hover);
        assert_eq!(island.chrome_hover, Some(ChromeAction::OpenPalette));

        assert_eq!(island.inactive_text_color, [0.1, 0.2, 0.3, 1.0]);
        assert_eq!(island.active_text_color, [0.9, 0.8, 0.7, 1.0]);
        assert!(island.hide_if_single);
        assert_eq!(island.max_tab_width, 180.0);
    }

    #[test]
    fn live_chrome_change_cancels_only_geometry_bound_interactions() {
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(65),
        });
        island.color_picker_tab = Some(1);
        island.rename_input = "keep-me".to_string();
        island.start_drag(0, 4.0, 32.0);
        island.set_close_hover(true);
        island.set_chrome_hover(Some(ChromeAction::Maximize));

        island.update_config(
            island.inactive_text_color,
            island.active_text_color,
            island.hide_if_single,
            island.max_tab_width,
            true,
        );

        assert!(island.drag.is_none());
        assert!(island.slide_springs.is_empty());
        assert!(!island.close_hover);
        assert_eq!(island.chrome_hover, None);

        assert_eq!(island.progress_state, Some(ProgressState::Set));
        assert_eq!(island.progress_value, Some(65));
        assert_eq!(island.color_picker_tab, Some(1));
        assert_eq!(island.rename_input, "keep-me");
    }

    #[test]
    fn progress_first_report_seeds_started_and_seen() {
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Indeterminate,
            progress: None,
        });
        assert!(island.progress_started_at.is_some());
        assert!(island.progress_last_seen.is_some());
        assert_eq!(island.progress_state, Some(ProgressState::Indeterminate));
    }

    #[test]
    fn progress_repeated_same_state_keeps_started_at_stable() {
        // Issue #1509: a TUI that heartbeats `OSC 9;4;3` (or any same-state
        // report) must NOT restart the indeterminate animation phase, or the
        // pulsing block snaps back to the left edge on every report.
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Indeterminate,
            progress: None,
        });
        let first_started = island.progress_started_at.unwrap();
        let first_seen = island.progress_last_seen.unwrap();

        // Sleep so a subsequent Instant::now() is observably later — the
        // started_at field must stay equal while last_seen advances.
        std::thread::sleep(std::time::Duration::from_millis(15));
        island.set_progress_report(ProgressReport {
            state: ProgressState::Indeterminate,
            progress: None,
        });

        assert_eq!(
            island.progress_started_at,
            Some(first_started),
            "started_at must not move on a same-state heartbeat"
        );
        assert!(
            island.progress_last_seen.unwrap() > first_seen,
            "last_seen must advance on every report"
        );
    }

    #[test]
    fn progress_state_transition_resets_started_at() {
        // Set → Indeterminate is a real state change, so the animation
        // anchor should be reseated. (Set has no animation, but the
        // started_at field still becomes meaningful as soon as we hit
        // Indeterminate.)
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(50),
        });
        let first = island.progress_started_at.unwrap();

        std::thread::sleep(std::time::Duration::from_millis(15));
        island.set_progress_report(ProgressReport {
            state: ProgressState::Indeterminate,
            progress: None,
        });

        assert!(
            island.progress_started_at.unwrap() > first,
            "transitioning into a new state must move started_at forward"
        );
        assert_eq!(island.progress_state, Some(ProgressState::Indeterminate));
    }

    #[test]
    fn has_progress_follows_the_progress_bar_lifecycle() {
        // The idle title tick keeps repainting a window only while a
        // progress bar is showing, because the bar expires by the clock.
        let mut island = test_island();
        assert!(!island.has_progress(), "a fresh island shows no bar");

        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(50),
        });
        assert!(island.has_progress(), "a reported bar is showing");

        island.set_progress_report(ProgressReport {
            state: ProgressState::Remove,
            progress: None,
        });
        assert!(
            !island.has_progress(),
            "removing the bar ends the need for timed repaints"
        );
    }

    #[test]
    fn progress_set_value_change_does_not_reseat_started_at() {
        // Same `Set` state with a different percentage is still the same
        // state — only the value updates. started_at stays put; the bar
        // just redraws at the new fraction.
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(20),
        });
        let first = island.progress_started_at.unwrap();

        std::thread::sleep(std::time::Duration::from_millis(15));
        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(60),
        });

        assert_eq!(island.progress_started_at, Some(first));
        assert_eq!(island.progress_value, Some(60));
    }

    /// Each char = 1.0 wide, including the ellipsis. Easy arithmetic.
    fn fixed_unit_width(_c: char) -> f32 {
        1.0
    }

    fn rendered_width(s: &str, char_width: impl FnMut(char) -> f32) -> f32 {
        s.chars().map(char_width).sum()
    }

    #[test]
    fn title_fits_is_returned_unchanged() {
        assert_eq!(
            fit_title_with_widths("hello", 10.0, fixed_unit_width),
            "hello"
        );
        assert_eq!(fit_title_with_widths("hi", 2.0, fixed_unit_width), "hi");
    }

    #[test]
    fn title_that_fits_borrows_without_allocating() {
        // Confirms the zero-allocation "no truncation" hot path: when the
        // full title fits, the returned Cow must stay Borrowed so the
        // render loop doesn't allocate a new String every frame.
        let out = fit_title_with_widths("ok", 10.0, fixed_unit_width);
        assert!(
            matches!(out, Cow::Borrowed(_)),
            "expected borrowed, got {out:?}"
        );
    }

    #[test]
    fn title_zero_budget_returns_ellipsis() {
        // Historically this was short-circuited to return the full title;
        // now it falls through the loop and returns "…" consistently with
        // tiny-but-positive budgets.
        assert_eq!(fit_title_with_widths("abc", 0.0, fixed_unit_width), "…");
    }

    #[test]
    fn title_overflow_gets_ellipsized_and_fits_budget() {
        // "hello world" budgeted at 5 → best we can do without exceeding
        // is "hell" (4) + "…" (1) = 5. Anything more overflows.
        let out = fit_title_with_widths("hello world", 5.0, fixed_unit_width);
        assert_eq!(out, "hell…");
        assert!(
            rendered_width(&out, fixed_unit_width) <= 5.0,
            "truncated width {} must be ≤ budget 5",
            rendered_width(&out, fixed_unit_width)
        );
    }

    #[test]
    fn title_respects_budget_with_wide_chars() {
        // Mixed widths: 'W' = 2.0, others (including ellipsis) = 1.0.
        // Title "WxWxW", budget 4.0. Walk:
        // ix=0 W: before add, 0+1(suffix) ≤ 4 → truncate_ix=0; accum→2
        // ix=1 x: 2+1 ≤ 4 → truncate_ix=1; accum→3
        // ix=2 W: 3+1 ≤ 4 → truncate_ix=2; accum→5; 5>4 → cut.
        // Output: title[..2] + "…" = "Wx…", width 2+1+1 = 4 ≤ 4 ✓
        let widths = |c: char| if c == 'W' { 2.0 } else { 1.0 };
        let out = fit_title_with_widths("WxWxW", 4.0, widths);
        assert_eq!(out, "Wx…");
        assert!(rendered_width(&out, widths) <= 4.0);
    }

    #[test]
    fn title_truncation_preserves_utf8_boundaries() {
        // Each emoji/char = 2.0 wide; ellipsis = 2.0.
        // Title "🎟🎟🎟" = 6.0. Budget 4.0 → one emoji + "…" = 4.0 ≤ 4 ✓.
        // Crucial: the byte index we cut at must be on a UTF-8 boundary.
        let w = |_c: char| 2.0;
        let out = fit_title_with_widths("🎟🎟🎟", 4.0, w);
        assert_eq!(out, "🎟…");
        assert!(out.chars().count() == 2, "{out:?} should be 2 graphemes");
    }

    #[test]
    fn title_budget_smaller_than_ellipsis_still_returns_ellipsis() {
        // Budget 0.5 < ellipsis_width 1.0: first char overflows, prefix is
        // empty, we return just "…" so the user at least sees *something*
        // indicating truncation rather than a blank tab label.
        let out = fit_title_with_widths("abc", 0.5, fixed_unit_width);
        assert_eq!(out, "…");
    }

    #[test]
    fn title_empty_input_returned_as_is() {
        assert_eq!(fit_title_with_widths("", 10.0, fixed_unit_width), "");
    }

    #[test]
    fn title_exact_fit_not_truncated() {
        // Title "abcd" = 4.0, budget 4.0 → fits exactly, no truncation.
        assert_eq!(fit_title_with_widths("abcd", 4.0, fixed_unit_width), "abcd");
    }

    #[test]
    fn interface_header_height_keeps_paint_hits_and_content_reservation_together() {
        use rio_backend::config::presentation::UiPixels;
        for height in [32, 44, 72, 96] {
            let mut island = test_island();
            island.appearance.height = UiPixels::new(height);
            for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
                let metrics = chrome_metrics(
                    1200.0 * scale,
                    800.0 * scale,
                    scale,
                    island.appearance,
                );
                assert_eq!(metrics.header_height, f32::from(height));
                let layout = island.tab_strip_layout(
                    1200.0 * scale,
                    800.0 * scale,
                    scale,
                    2,
                    island.max_tab_width,
                );
                assert!(
                    layout.title_font_size
                        <= f32::from(height) - layout.tab_inset_y * 2.0
                );
                assert!(metrics.app_button_size <= f32::from(height) - 8.0);
                let x = layout.actions_x + metrics.action_button_size * 0.5;
                assert_eq!(
                    island.chrome_action_at(
                        1200.0 * scale,
                        800.0 * scale,
                        scale,
                        2,
                        x,
                        f32::from(height) - 1.0
                    ),
                    Some(ChromeAction::NewTab)
                );
                assert_eq!(
                    island.chrome_action_at(
                        1200.0 * scale,
                        800.0 * scale,
                        scale,
                        2,
                        x,
                        f32::from(height) + 1.0
                    ),
                    None
                );
                let navigation = rio_backend::config::navigation::Navigation::default();
                assert_eq!(
                    super::super::utils::padding_top_from_config(
                        &navigation,
                        island.appearance,
                        7.0,
                        false,
                        1200.0 * scale,
                        800.0 * scale,
                        scale
                    ),
                    metrics.content_top() + 7.0
                );
            }
        }
        let appearance = rio_backend::config::presentation::HeaderAppearance {
            height: UiPixels::new(96),
            ..Default::default()
        };
        let small = chrome_metrics(400.0, 140.0, 1.0, appearance);
        assert_eq!(small.header_height, 60.0);
    }

    #[test]
    fn interface_tab_layout_keeps_close_targets_inside_customized_tabs() {
        use rio_backend::config::presentation::UiPixels;
        let mut island = test_island();
        island.appearance.tab_gap = UiPixels::new(20);
        island.appearance.font_size = UiPixels::new(20);
        for scale in [1.0, 1.5, 2.0, 3.0] {
            for count in [1, 4, 20] {
                let layout = island.tab_strip_layout(
                    900.0 * scale,
                    600.0 * scale,
                    scale,
                    count,
                    184.0,
                );
                assert!(layout.tab_gap <= layout.tab_width * 0.25);
                assert!(layout.title_font_size <= 20.0);
                assert!(tab_title_budget(&layout).is_finite());
                assert!(layout.tab_width > 0.0);
            }
        }
    }

    #[test]
    fn tab_strip_layout_geometry() {
        // 1000 physical px @ 2x scale → 500 logical px compact window.
        let layout = tab_strip_layout(1000.0, 2.0, 4, 240.0);
        assert_eq!(layout.left_margin, 8.0);
        assert!(layout.tab_width > 0.0);
        assert_eq!(layout.tabs_width, layout.tab_width * 4.0);
        assert!(layout.left_margin + layout.tabs_width <= layout.controls_x);
        // Zero tabs clamps the divisor.
        assert!(tab_strip_layout(1000.0, 2.0, 0, 240.0)
            .tab_width
            .is_finite());
    }

    #[test]
    fn tab_strip_layout_caps_slot_width() {
        let layout = tab_strip_layout(3000.0, 2.0, 2, 240.0);
        assert_eq!(layout.tab_width, 240.0);
        assert_eq!(layout.tabs_width, 480.0);

        // The cap is configurable via navigation.max-tab-width.
        let layout = tab_strip_layout(3000.0, 2.0, 2, 280.0);
        assert_eq!(layout.tab_width, 280.0);
        assert_eq!(layout.tabs_width, 560.0);
        // The tabs region ends well before the 1500 logical px strip.
        assert!(layout.left_margin + layout.tabs_width < 1500.0);

        // Pathologically narrow window: width clamps at 0 instead of
        // going negative.
        let layout = tab_strip_layout(10.0, 2.0, 4, 240.0);
        assert_eq!(layout.tab_width, 0.0);
        assert_eq!(layout.tabs_width, 0.0);
    }

    #[test]
    fn minimum_width_keeps_tab_and_controls_disjoint() {
        let layout = tab_strip_layout(300.0, 1.0, 1, 240.0);
        assert!(layout.tab_width >= 160.0);
        assert!(!layout.show_app_button);
        assert!(!layout.show_new_tab);
        assert!(!layout.show_palette);
        assert!(layout.left_margin + layout.tabs_width <= layout.controls_x);
        assert_eq!(layout.controls_x + layout.window_button_width * 3.0, 300.0);
    }

    #[test]
    fn chrome_affordances_restore_by_priority() {
        let tiny = tab_strip_layout(300.0, 1.0, 1, 240.0);
        let narrow = tab_strip_layout(420.0, 1.0, 1, 240.0);
        let regular = tab_strip_layout(900.0, 1.0, 1, 240.0);
        assert!(!tiny.show_new_tab);
        assert!(narrow.show_new_tab && !narrow.show_palette);
        assert!(regular.show_app_button);
        assert!(regular.show_new_tab && regular.show_palette);
    }

    #[test]
    fn short_wide_viewport_uses_identical_minimal_draw_and_hit_geometry() {
        let layout = tab_strip_layout_for_viewport(1_600.0, 200.0, 1.0, 2, 240.0);
        let metrics = chrome_metrics(1_600.0, 200.0, 1.0, Default::default());
        assert_eq!(
            metrics.density,
            crate::renderer::responsive::Density::Minimal
        );
        assert_eq!(layout.window_button_width, metrics.window_button_width);
        assert_eq!(layout.tab_inset_y, metrics.tab_inset_y);
        assert_eq!(layout.title_font_size, metrics.title_font_size);
        assert_eq!(layout.profile_icon_size, metrics.profile_icon_size);
    }

    #[test]
    fn hidden_compact_actions_have_no_hit_targets() {
        let island = Island::new([1.0; 4], [1.0; 4], false, 240.0, true);
        assert_eq!(
            island.chrome_action_at(300.0, 200.0, 1.0, 1, 170.0, 23.0),
            None
        );
        assert_eq!(
            island.chrome_action_at(300.0, 200.0, 1.0, 1, 210.0, 23.0),
            Some(ChromeAction::Minimize)
        );
    }

    #[test]
    fn remap_tab_move_forward_rotates_indices() {
        // Move tab 1 → 3: tabs 2 and 3 shift left by one.
        assert_eq!(Island::remap_index(1, 1, 3), 3);
        assert_eq!(Island::remap_index(2, 1, 3), 1);
        assert_eq!(Island::remap_index(3, 1, 3), 2);
        assert_eq!(Island::remap_index(0, 1, 3), 0);
        assert_eq!(Island::remap_index(4, 1, 3), 4);
    }

    #[test]
    fn remap_tab_move_backward_rotates_indices() {
        // Move tab 3 → 0: tabs 0, 1, 2 shift right by one.
        assert_eq!(Island::remap_index(3, 3, 0), 0);
        assert_eq!(Island::remap_index(0, 3, 0), 1);
        assert_eq!(Island::remap_index(1, 3, 0), 2);
        assert_eq!(Island::remap_index(2, 3, 0), 3);
        assert_eq!(Island::remap_index(4, 3, 0), 4);
    }

    #[test]
    fn remap_tab_move_carries_picker_and_springs() {
        let mut island = test_island();
        island.color_picker_tab = Some(3);

        // Tab 1 → 3 (rotate): the open picker shifts 3 → 2. Per-tab colors
        // and titles now live on the tab in ContextManager (see
        // context::test::test_custom_color_* / test_custom_title_*), so they
        // no longer need remapping here.
        island.remap_tab_move(1, 3, 100.0);
        assert_eq!(island.color_picker_tab, Some(2));

        // Displaced tabs (now at 1 and 2) got slide springs of +width.
        assert_eq!(island.slide_springs.len(), 2);
        assert_eq!(island.slide_springs.get(&1).unwrap().position, 100.0);
        assert_eq!(island.slide_springs.get(&2).unwrap().position, 100.0);
    }

    #[test]
    fn drag_threshold_gates_start() {
        let mut island = test_island();
        island.start_drag(0, 10.0, 50.0);
        assert!(island.is_dragging());
        assert_eq!(island.drag_index(), None, "not started below threshold");
        assert!(!island.update_drag(52.0));
        assert!(island.update_drag(58.0), "8px exceeds threshold");
        assert_eq!(island.drag_index(), Some(0));
        island.cancel_drag();
        assert!(!island.is_dragging());
    }

    fn layout_for_test(
        left_margin: f32,
        tab_width: f32,
        tabs_width: f32,
    ) -> TabStripLayout {
        let mut layout = tab_strip_layout(1_280.0, 1.0, 4, 240.0);
        layout.left_margin = left_margin;
        layout.tab_width = tab_width;
        layout.tabs_width = tabs_width;
        layout.actions_x = left_margin + tabs_width + layout.tab_gap;
        layout
    }

    fn test_layout() -> TabStripLayout {
        layout_for_test(0.0, 100.0, 400.0)
    }

    #[test]
    fn close_button_anchors_to_island_right_edge() {
        // Full-width slot: slot 1 spans 180..360, island 183..354, so
        // the button centers at 354 - CLOSE_MARGIN_RIGHT.
        let layout = layout_for_test(0.0, 180.0, 360.0);
        let cx = close_button_center_x(&layout, 1).unwrap();
        assert_eq!(
            cx,
            180.0 + TAB_GAP / 2.0 + (180.0 - TAB_GAP) - CLOSE_MARGIN_RIGHT
        );
        // The whole forgiving hit box stays inside the island.
        assert!(cx + CLOSE_HIT_HALF_WIDTH <= 360.0 - TAB_GAP / 2.0);

        // Narrow islands (many tabs) drop the button — no hit box, so
        // rendering and click handling agree via the shared helper.
        let narrow = layout_for_test(0.0, 60.0, 600.0);
        assert_eq!(close_button_center_x(&narrow, 3), None);
    }

    #[test]
    fn close_hit_box_clears_the_title_budget() {
        // The title budget is derived from the rendered close hit box, so
        // compact padding cannot make visible glyphs clickable as Close.
        let layout = layout_for_test(0.0, 180.0, 360.0);
        let cx = close_button_center_x(&layout, 0).unwrap();
        let title_start = layout.tab_padding_x + PROFILE_TITLE_OFFSET_X;
        let title_max_right = title_start + tab_title_budget(&layout);
        assert!(cx - CLOSE_HIT_HALF_WIDTH > title_max_right);
        // Dragged tabs now reserve the same logo/title/close geometry.
        assert!(tab_title_budget(&layout) <= layout.tab_width - title_start);
    }

    #[test]
    fn drag_center_clamps_to_strip() {
        let mut island = test_island();
        // Tab 0 grabbed 10px from its left edge, tabs region spans
        // 0..400 with 100-wide slots.
        island.start_drag(0, 10.0, 50.0);
        island.update_drag(200.0); // started
        let center = island.drag_center(&test_layout()).unwrap();
        assert_eq!(center, 190.0 + 50.0);

        // Dragged far right: floating left clamps to 300, center 350.
        island.update_drag(1000.0);
        assert_eq!(island.drag_center(&test_layout()), Some(350.0));

        // Far left: clamps to 0, center 50.
        island.update_drag(-500.0);
        assert_eq!(island.drag_center(&test_layout()), Some(50.0));
    }

    #[test]
    fn end_drag_seeds_settle_spring() {
        let mut island = test_island();
        island.start_drag(2, 0.0, 200.0);
        island.update_drag(250.0); // floating left = 250, slot x = 200
        island.end_drag(&test_layout());
        assert!(!island.is_dragging());
        let spring = island.slide_springs.get(&2).unwrap();
        assert_eq!(spring.position, 50.0);
    }

    #[test]
    fn progress_remove_clears_all_progress_state() {
        let mut island = test_island();
        island.set_progress_report(ProgressReport {
            state: ProgressState::Set,
            progress: Some(50),
        });
        island.set_progress_report(ProgressReport {
            state: ProgressState::Remove,
            progress: None,
        });
        assert!(island.progress_state.is_none());
        assert!(island.progress_value.is_none());
        assert!(island.progress_started_at.is_none());
        assert!(island.progress_last_seen.is_none());
    }
}
