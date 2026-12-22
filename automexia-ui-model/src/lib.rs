//! Renderer-independent status projection, responsive layout, and accessibility.
//!
//! The GPU frontend paints these results but does not know about cloud, Docker,
//! Kubernetes, or other provider-specific snapshot types.

use std::collections::BTreeSet;

pub use automexia_extension_api::{compact_label, compact_middle};
use automexia_extension_api::{
    ContextContribution, DetailsAction, Freshness, IconKind, SegmentRole, SessionFacts,
};
use unicode_segmentation::UnicodeSegmentation;

pub mod accessibility;
pub mod color;
pub mod connection_hub;
pub mod information_bar;
pub mod os_brand;
pub mod output_structure;
pub mod quick_action_manager;
pub mod quick_actions;
pub mod semantic_table;
pub mod settings;

pub mod suggestions;
pub mod tables;

pub const MIN_TEXT_CONTRAST: f32 = 4.55;
/// Context tags use a restrained semantic tint so they read as passive
/// metadata instead of interactive controls.
pub const CONTEXT_TAG_BACKGROUND_ALPHA: f32 = 0.12;
/// Minimum vertical rhythm between the preceding terminal row origin and a
/// renderer-owned prompt-context tag. The terminal row itself already provides
/// one stride; the remaining 0.22 becomes the dynamic top inset.
pub const PROMPT_CONTEXT_ROW_RHYTHM: f32 = 1.22;
const MAX_OS_CHARS: usize = 14;

/// Resolve a prompt-context tag's top inset inside its reserved semantic row.
///
/// No geometry is returned when the context bar has no content. For visible
/// context, the inset is derived from the actual row height, retains at least
/// the prior centered placement, and is clamped so future font/tag changes can
/// never push the bar into the path row below it.
#[inline]
pub fn prompt_context_top_inset(
    row_height: f32,
    content_height: f32,
    context_present: bool,
) -> Option<f32> {
    if !context_present
        || !row_height.is_finite()
        || !content_height.is_finite()
        || row_height <= 0.0
        || content_height < 0.0
    {
        return None;
    }

    let maximum = (row_height - content_height).max(0.0);
    let centered = maximum * 0.5;
    let rhythmic = row_height * (PROMPT_CONTEXT_ROW_RHYTHM - 1.0);
    Some(centered.max(rhythmic).min(maximum))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Core-owned display logo, an operating-system or cloud-provider brand;
    /// never serialized to extensions.
    pub os_brand: Option<os_brand::OsBrand>,
    pub value: String,
    pub accessibility_label: String,
    pub role: SegmentRole,
    pub icon: IconKind,
    pub priority: u16,
    pub freshness: Freshness,
    pub observed_at_ms: u64,
    pub details_action: Option<DetailsAction>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaidOutSegment {
    pub segment: Segment,
    pub start_column: usize,
    pub end_column: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SegmentLayout {
    pub visible: Vec<LaidOutSegment>,
    pub hidden: Vec<Segment>,
    pub used_columns: usize,
}

impl SegmentLayout {
    pub fn hit_test(&self, column: usize) -> Option<&Segment> {
        self.visible
            .iter()
            .find(|entry| (entry.start_column..entry.end_column).contains(&column))
            .map(|entry| &entry.segment)
    }

    pub fn details_action_at(&self, column: usize) -> Option<&DetailsAction> {
        self.hit_test(column)?.details_action.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconOptics {
    pub scale: f32,
    pub y_shift: f32,
}

/// Project session identity plus extension contributions into one generic model.
///
/// Lower priority numbers are displayed first. A semantic role is emitted at
/// most once, preventing a delayed provider result from duplicating the
/// renderer-owned immediate Windows/WSL identity.
pub fn project_status(
    session: &SessionFacts,
    contribution: &ContextContribution,
) -> Vec<Segment> {
    project_with_identity(immediate_session_segments(session), contribution)
}

/// Project display-only context without inferring a local OS or user identity.
/// Remote callers must supply their own validated, scoped identity segments.
pub fn project_context_contribution(contribution: &ContextContribution) -> Vec<Segment> {
    project_with_identity(Vec::new(), contribution)
}

fn project_with_identity(
    mut segments: Vec<Segment>,
    contribution: &ContextContribution,
) -> Vec<Segment> {
    let core_os = segments
        .iter()
        .any(|s| matches!(s.role, SegmentRole::Windows | SegmentRole::UbuntuWsl));
    segments.extend(
        contribution
            .segments
            .iter()
            .filter(|s| {
                !core_os
                    || !matches!(s.role, SegmentRole::Windows | SegmentRole::UbuntuWsl)
            })
            .map(|segment| Segment {
                // The logo follows the typed provider role, not the label text.
                os_brand: os_brand::cloud_brand(segment.role),
                value: segment.label.as_str().to_owned(),
                accessibility_label: segment.accessibility_label.as_str().to_owned(),
                role: segment.role,
                icon: segment.icon,
                priority: segment.priority,
                freshness: segment.freshness,
                observed_at_ms: segment.observed_at_ms,
                details_action: segment.details_action.clone(),
            }),
    );
    segments.sort_by_key(|segment| segment.priority);

    let mut seen = BTreeSet::new();
    segments.retain(|segment| seen.insert(segment.role));
    segments
}

pub fn immediate_session_segments(session: &SessionFacts) -> Vec<Segment> {
    let mut segments = immediate_os_segments(session);
    if let Some(user) = session.shell_user.as_deref().filter(|user| {
        session.shell_integration
            && user.len() <= 384
            && !user.trim().is_empty()
            && !user.chars().any(|ch| {
                ch.is_control()
                    || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
    }) {
        segments.push(Segment {
            os_brand: None,
            value: compact_label(user, 16),
            accessibility_label: format!("User {}", user.trim()),
            role: SegmentRole::User,
            icon: IconKind::User,
            priority: 90,
            freshness: Freshness::Current,
            observed_at_ms: 0,
            details_action: None,
        });
    }
    segments
}

fn immediate_os_segments(session: &SessionFacts) -> Vec<Segment> {
    if let Some(distro) = immediate_wsl_value(session) {
        return vec![Segment {
            os_brand: Some(os_brand::OsBrand::from_name(
                session
                    .os_name
                    .as_deref()
                    .filter(|name| {
                        session.shell_integration
                            && automexia_extension_api::valid_os_name(name)
                    })
                    .unwrap_or(&distro),
            )),
            value: compact_label(&distro, MAX_OS_CHARS),
            accessibility_label: format!("WSL distribution {distro}"),
            role: SegmentRole::UbuntuWsl,
            icon: IconKind::Wsl,
            priority: 10,
            freshness: Freshness::Current,
            observed_at_ms: 0,
            details_action: None,
        }];
    }

    // No discovery or filesystem work belongs in the renderer. Shell adapters
    // publish their cached display identity; older/disabled adapters retain an
    // honest platform fallback rather than losing the tag entirely.
    let name = session
        .os_name
        .as_deref()
        .filter(|value| {
            session.shell_integration && automexia_extension_api::valid_os_name(value)
        })
        .unwrap_or(match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            "freebsd" => "FreeBSD",
            "openbsd" => "OpenBSD",
            "netbsd" => "NetBSD",
            other => other,
        })
        .trim();
    let windows = name.eq_ignore_ascii_case("Windows");
    vec![Segment {
        os_brand: Some(os_brand::OsBrand::from_name(name)),
        value: compact_label(name, MAX_OS_CHARS),
        accessibility_label: format!("Operating system {name}"),
        // Retain persisted tag IDs/colors/visibility across this additive fix.
        role: if windows {
            SegmentRole::Windows
        } else {
            SegmentRole::UbuntuWsl
        },
        icon: if windows {
            IconKind::Windows
        } else {
            IconKind::Environment
        },
        priority: 10,
        freshness: Freshness::Current,
        observed_at_ms: 0,
        details_action: None,
    }]
}

/// Apply the shared responsive policy using terminal-cell estimates.
///
/// Icons, separators, and labels stay atomic. Lower-priority segments move to
/// the hidden collection; their complete semantic data remains available for
/// restoration, accessibility, and a details surface when the viewport grows.
pub fn layout_segments(
    segments: &[Segment],
    available_columns: usize,
    icon_columns: usize,
    separator_columns: usize,
) -> SegmentLayout {
    let mut layout = SegmentLayout::default();
    for segment in segments {
        let label_columns = segment.value.graphemes(true).count();
        let separator = if layout.visible.is_empty() {
            0
        } else {
            separator_columns
        };
        let required = icon_columns
            .saturating_add(label_columns)
            .saturating_add(separator);
        if layout.used_columns.saturating_add(required) <= available_columns {
            let start_column = layout.used_columns;
            layout.used_columns = layout.used_columns.saturating_add(required);
            layout.visible.push(LaidOutSegment {
                segment: segment.clone(),
                start_column,
                end_column: layout.used_columns,
            });
        } else {
            layout.hidden.push(segment.clone());
        }
    }
    layout
}

pub fn accessibility_summary(segments: &[Segment]) -> String {
    segments
        .iter()
        .map(|segment| {
            let freshness = match segment.freshness {
                Freshness::Current => "",
                Freshness::Refreshing => ", refreshing",
                Freshness::Stale => ", stale",
                Freshness::Expired => ", expired",
                Freshness::Unavailable => ", unavailable",
                Freshness::Error => ", error",
            };
            format!("{}{freshness}", segment.accessibility_label)
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn segment_anchor_rgb(role: SegmentRole) -> [u8; 3] {
    match role {
        SegmentRole::Production => [0xff, 0x5c, 0x7a],
        SegmentRole::UbuntuWsl => [0xff, 0x6a, 0x00],
        SegmentRole::Windows => [0x62, 0xb0, 0xff],
        SegmentRole::Git => [0xdc, 0x78, 0xff],
        SegmentRole::Kubernetes => [0x50, 0xd5, 0xff],
        SegmentRole::Docker => [0x24, 0x96, 0xed],
        SegmentRole::Azure => os_brand::AZURE.color,
        SegmentRole::Aws => os_brand::AWS.color,
        SegmentRole::Gcp => os_brand::GOOGLE_CLOUD.color,
        SegmentRole::UnknownCloud => [0xff, 0xd1, 0x66],
        SegmentRole::Terraform => [0xa7, 0x8b, 0xfa],
        SegmentRole::Environment => [0x2d, 0xd4, 0xbf],
        SegmentRole::User => [0xb8, 0xf3, 0x6b],
    }
}

pub fn segment_anchor(role: SegmentRole) -> [f32; 4] {
    context_anchor(segment_anchor_rgb(role))
}

fn context_anchor([red, green, blue]: [u8; 3]) -> [f32; 4] {
    [
        f32::from(red) / 255.0,
        f32::from(green) / 255.0,
        f32::from(blue) / 255.0,
        1.0,
    ]
}

fn context_tag_tint(anchor: [u8; 3], opacity_percent: u8) -> [f32; 4] {
    let mut color = context_anchor(anchor);
    color[3] = f32::from(opacity_percent.min(100)) / 100.0;
    color
}

pub fn segment_color(background: [f32; 4], role: SegmentRole) -> [f32; 4] {
    let anchor = segment_anchor(role);
    let rendered_anchor = quantize(anchor);
    if contrast_ratio(rendered_anchor, background) >= 4.5 {
        return anchor;
    }
    ensure_contrast(anchor, background, MIN_TEXT_CONTRAST)
}

/// Resolved text and tint paint for one prompt-context tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextTagColors {
    pub foreground: [f32; 4],
    pub background: [f32; 4],
}

/// Resolve a custom RGB tag anchor against its composited, byte-quantized
/// surface. Opacity above 100 percent is clamped; 12 preserves the legacy tint.
pub fn context_tag_colors(
    canvas: [f32; 4],
    anchor: [u8; 3],
    opacity_percent: u8,
) -> ContextTagColors {
    let background = context_tag_tint(anchor, opacity_percent);
    let surface = quantize(composite_over(background, canvas));
    let anchor = context_anchor(anchor);
    let mut foreground = if contrast_ratio(quantize(anchor), surface) >= 4.5 {
        anchor
    } else {
        ensure_contrast(anchor, surface, MIN_TEXT_CONTRAST)
    };
    // HSL correction can cross a byte boundary when the renderer truncates its
    // channels. Keep passing legacy colors intact; correct only failing output.
    if contrast_ratio(quantize(foreground), surface) < 4.5 {
        foreground = ensure_contrast(anchor, surface, MIN_TEXT_CONTRAST + 0.05);
        if contrast_ratio(quantize(foreground), surface) < 4.5 {
            // The existing routine reaches the better black/white endpoint if
            // this maximum target is unreachable. One endpoint always exceeds
            // 4.5 for a bounded sRGB surface; both endpoints quantize exactly.
            foreground = ensure_contrast(anchor, surface, 21.0);
        }
    }
    ContextTagColors {
        foreground,
        background,
    }
}

/// Translucent role tint painted behind a prompt-context tag.
pub fn segment_tag_background(role: SegmentRole) -> [f32; 4] {
    context_tag_tint(segment_anchor_rgb(role), 12)
}

/// Effective tag surface after its translucent role tint is composited over
/// the configured terminal background. This is public so renderer adapters and
/// accessibility tests resolve text against the same surface that users see.
pub fn segment_tag_surface(background: [f32; 4], role: SegmentRole) -> [f32; 4] {
    composite_over(segment_tag_background(role), background)
}

/// Resolve semantic foreground color against the tag surface rather than the
/// bare terminal canvas.
pub fn segment_tag_color(background: [f32; 4], role: SegmentRole) -> [f32; 4] {
    context_tag_colors(background, segment_anchor_rgb(role), 12).foreground
}

fn composite_over(foreground: [f32; 4], background: [f32; 4]) -> [f32; 4] {
    let foreground_alpha = foreground[3].clamp(0.0, 1.0);
    let background_alpha = background[3].clamp(0.0, 1.0);
    let alpha = foreground_alpha + background_alpha * (1.0 - foreground_alpha);
    if alpha <= f32::EPSILON {
        return [0.0, 0.0, 0.0, 0.0];
    }

    let mut result = [0.0; 4];
    for channel in 0..3 {
        result[channel] = (foreground[channel] * foreground_alpha
            + background[channel] * background_alpha * (1.0 - foreground_alpha))
            / alpha;
    }
    result[3] = alpha;
    result
}

pub fn ensure_contrast(anchor: [f32; 4], background: [f32; 4], minimum: f32) -> [f32; 4] {
    if contrast_ratio(anchor, background) >= minimum {
        return anchor;
    }

    let (hue, saturation, lightness) = rgb_to_hsl(anchor);
    let black = hsl_to_rgb(hue, saturation, 0.0);
    let white = hsl_to_rgb(hue, saturation, 1.0);
    let lighten = contrast_ratio(white, background) >= contrast_ratio(black, background);
    let resolved_lightness = if lighten {
        let mut failing = lightness;
        let mut passing = 1.0;
        for _ in 0..24 {
            let candidate = (failing + passing) * 0.5;
            if contrast_ratio(hsl_to_rgb(hue, saturation, candidate), background)
                >= minimum
            {
                passing = candidate;
            } else {
                failing = candidate;
            }
        }
        passing
    } else {
        let mut passing = 0.0;
        let mut failing = lightness;
        for _ in 0..24 {
            let candidate = (passing + failing) * 0.5;
            if contrast_ratio(hsl_to_rgb(hue, saturation, candidate), background)
                >= minimum
            {
                passing = candidate;
            } else {
                failing = candidate;
            }
        }
        passing
    };
    hsl_to_rgb(hue, saturation, resolved_lightness)
}

pub fn contrast_ratio(left: [f32; 4], right: [f32; 4]) -> f32 {
    let left = relative_luminance(left);
    let right = relative_luminance(right);
    (left.max(right) + 0.05) / (left.min(right) + 0.05)
}

pub fn icon_glyph(icon: IconKind) -> &'static str {
    match icon {
        IconKind::Wsl => "\u{f31b}",
        IconKind::Windows => "\u{e70f}",
        IconKind::Docker => "\u{f308}",
        IconKind::Kubernetes => "\u{f10fe}",
        IconKind::Cloud => "\u{f0c2}",
        IconKind::Terraform => "\u{f1062}",
        IconKind::Git => "\u{e725}",
        IconKind::Environment => "\u{f1b2}",
        IconKind::User => "\u{f007}",
        IconKind::Production => "\u{f071}",
    }
}

pub fn icon_optics(icon: IconKind) -> IconOptics {
    match icon {
        IconKind::Wsl => IconOptics {
            scale: 1.0,
            y_shift: 0.0,
        },
        IconKind::Windows => IconOptics {
            scale: 1.10,
            y_shift: 0.0,
        },
        IconKind::Docker => IconOptics {
            scale: 1.85,
            y_shift: -0.5,
        },
        IconKind::Kubernetes => IconOptics {
            scale: 1.30,
            y_shift: 0.0,
        },
        IconKind::Cloud => IconOptics {
            scale: 1.16,
            y_shift: 0.5,
        },
        IconKind::Terraform => IconOptics {
            scale: 1.10,
            y_shift: 0.0,
        },
        IconKind::Git => IconOptics {
            scale: 1.02,
            y_shift: 0.0,
        },
        IconKind::Environment => IconOptics {
            scale: 1.12,
            y_shift: 0.0,
        },
        IconKind::User => IconOptics {
            scale: 1.04,
            y_shift: 0.0,
        },
        IconKind::Production => IconOptics {
            scale: 1.08,
            y_shift: 0.0,
        },
    }
}

fn immediate_wsl_value(session: &SessionFacts) -> Option<String> {
    // An admitted native Windows identity wins over inherited guest variables
    // and a title left behind by a nested Unix shell.
    if session.shell_integration
        && session
            .os_name
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case("Windows"))
    {
        return None;
    }
    let distro = session
        .distro
        .as_ref()
        .filter(|value| automexia_extension_api::valid_os_name(value))?;
    let shell_is_unix = session.shell_name.as_deref().is_some_and(|shell| {
        ["bash", "zsh", "fish", "sh", "dash", "ksh"]
            .iter()
            .any(|name| shell.eq_ignore_ascii_case(name))
    });
    let title_has_unix_path =
        parse_shell_title(&session.title).is_some_and(|(_, path)| path.starts_with('/'));
    let native_unix_metadata = session.shell_integration
        && session.os_name.as_deref().is_some_and(|name| {
            automexia_extension_api::valid_os_name(name)
                && !name.eq_ignore_ascii_case("Windows")
        });
    (shell_is_unix || title_has_unix_path || native_unix_metadata)
        .then(|| wsl_value(distro))
}

fn parse_shell_title(title: &str) -> Option<(String, String)> {
    let (user, host_and_path) = title.trim().rsplit_once('@')?;
    let (host, path) = host_and_path.split_once(':')?;
    let user = user.split_whitespace().last()?.trim();
    let path = path.trim();
    if user.is_empty() || host.trim().is_empty() || path.is_empty() {
        return None;
    }
    Some((user.to_string(), path.to_string()))
}

fn wsl_value(distro: &str) -> String {
    let distro = distro.trim();
    if distro.eq_ignore_ascii_case("Ubuntu") || distro.starts_with("Ubuntu-") {
        "Ubuntu".to_string()
    } else {
        distro.to_string()
    }
}

fn quantize(color: [f32; 4]) -> [f32; 4] {
    color.map(|value| f32::from((value.clamp(0.0, 1.0) * 255.0) as u8) / 255.0)
}

fn relative_luminance(color: [f32; 4]) -> f32 {
    let channel = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color[0]) + 0.7152 * channel(color[1]) + 0.0722 * channel(color[2])
}

fn rgb_to_hsl(color: [f32; 4]) -> (f32, f32, f32) {
    let red = color[0].clamp(0.0, 1.0);
    let green = color[1].clamp(0.0, 1.0);
    let blue = color[2].clamp(0.0, 1.0);
    let maximum = red.max(green).max(blue);
    let minimum = red.min(green).min(blue);
    let delta = maximum - minimum;
    let lightness = (maximum + minimum) * 0.5;
    if delta <= f32::EPSILON {
        return (0.0, 0.0, lightness);
    }
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue_sector = if maximum == red {
        ((green - blue) / delta).rem_euclid(6.0)
    } else if maximum == green {
        (blue - red) / delta + 2.0
    } else {
        (red - green) / delta + 4.0
    };
    (hue_sector / 6.0, saturation, lightness)
}

fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 4] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let hue_sector = hue.rem_euclid(1.0) * 6.0;
    let secondary = chroma * (1.0 - (hue_sector.rem_euclid(2.0) - 1.0).abs());
    let (red, green, blue) = match hue_sector as u8 {
        0 => (chroma, secondary, 0.0),
        1 => (secondary, chroma, 0.0),
        2 => (0.0, chroma, secondary),
        3 => (0.0, secondary, chroma),
        4 => (secondary, 0.0, chroma),
        _ => (chroma, 0.0, secondary),
    };
    let offset = lightness - chroma * 0.5;
    [red + offset, green + offset, blue + offset, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_extension_api::{
        BoundedText, ContractVersion, ExtensionId, StatusSegment,
    };

    const ALL_ROLES: [SegmentRole; 13] = [
        SegmentRole::Production,
        SegmentRole::UbuntuWsl,
        SegmentRole::Windows,
        SegmentRole::Git,
        SegmentRole::Kubernetes,
        SegmentRole::Docker,
        SegmentRole::Azure,
        SegmentRole::Aws,
        SegmentRole::Gcp,
        SegmentRole::UnknownCloud,
        SegmentRole::Terraform,
        SegmentRole::Environment,
        SegmentRole::User,
    ];

    // Captured from all13 legacy role adapters on four representative canvases.
    const LEGACY_CONTEXT_TAG_FOREGROUNDS: [[[u8; 4]; 13]; 4] = [
        [
            [255, 92, 122, 255],
            [255, 106, 0, 255],
            [98, 176, 255, 255],
            [220, 120, 255, 255],
            [80, 213, 255, 255],
            [36, 150, 237, 255],
            [20, 125, 219, 255],
            [255, 176, 32, 255],
            [244, 111, 97, 255],
            [255, 209, 102, 255],
            [167, 139, 250, 255],
            [45, 212, 191, 255],
            [184, 243, 107, 255],
        ],
        [
            [218, 0, 40, 255],
            [183, 76, 0, 255],
            [0, 108, 218, 255],
            [177, 0, 239, 255],
            [0, 121, 160, 255],
            [15, 111, 185, 255],
            [17, 108, 190, 255],
            [156, 100, 0, 255],
            [213, 33, 14, 255],
            [151, 106, 0, 255],
            [118, 75, 247, 255],
            [25, 125, 112, 255],
            [77, 128, 10, 255],
        ],
        [
            [255, 245, 247, 255],
            [255, 245, 238, 255],
            [0, 12, 24, 255],
            [254, 253, 255, 255],
            [0, 20, 27, 255],
            [0, 4, 7, 255],
            [249, 252, 254, 255],
            [9, 6, 0, 255],
            [254, 247, 247, 255],
            [21, 14, 0, 255],
            [7, 1, 26, 255],
            [3, 17, 15, 255],
            [13, 22, 1, 255],
        ],
        [
            [255, 92, 122, 255],
            [255, 106, 0, 255],
            [98, 176, 255, 255],
            [220, 120, 255, 255],
            [80, 213, 255, 255],
            [36, 150, 237, 255],
            [21, 131, 230, 255],
            [255, 176, 32, 255],
            [244, 111, 97, 255],
            [255, 209, 102, 255],
            [167, 139, 250, 255],
            [45, 212, 191, 255],
            [184, 243, 107, 255],
        ],
    ];

    #[test]
    fn legacy_context_tag_defaults_characterization() {
        let canvases = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13, 0.47, 0.73, 1.0],
            [0.02, 0.04, 0.08, 0.82],
        ];
        let mut observed = Vec::new();
        for canvas in canvases {
            let mut foregrounds = Vec::new();
            for role in ALL_ROLES {
                let background = segment_tag_background(role);
                assert_eq!(background[3], 0.12);
                assert_eq!(background[..3], segment_anchor(role)[..3]);
                let foreground = quantize(segment_tag_color(canvas, role));
                let surface = quantize(segment_tag_surface(canvas, role));
                assert!(contrast_ratio(foreground, surface) >= 4.5);
                foregrounds
                    .push(foreground.map(|channel| (channel * 255.0).round() as u8));
            }
            observed.push(foregrounds);
        }
        // Captured from the unchanged legacy adapter before customization.
        let expected = LEGACY_CONTEXT_TAG_FOREGROUNDS;
        assert_eq!(observed, expected);
    }
    #[test]
    fn context_tag_custom_opacity_is_bounded_and_preserves_exact_tint() {
        let anchor = [10, 120, 250];
        let mut mismatches = Vec::new();
        for (percent, expected) in [(0, 0.0), (12, 0.12), (100, 1.0), (255, 1.0)] {
            let colors = context_tag_colors([0.0, 0.0, 0.0, 1.0], anchor, percent);
            let expected = [10.0 / 255.0, 120.0 / 255.0, 250.0 / 255.0, expected];
            if colors.background != expected {
                mismatches.push((percent, colors.background, expected));
            }
        }
        assert!(
            mismatches.is_empty(),
            "opacity actual/expected mismatches: {mismatches:?}"
        );
    }

    #[test]
    fn context_tag_custom_black_on_black_preserves_quantized_minimum() {
        let canvas = [0.0, 0.0, 0.0, 1.0];
        let anchor = [0, 0, 0];
        let colors = context_tag_colors(canvas, anchor, 12);
        let foreground = quantize(colors.foreground);
        let surface = quantize(composite_over(colors.background, canvas));
        let ratio = contrast_ratio(foreground, surface);
        let bytes = foreground.map(|channel| (channel * 255.0).round() as u8);
        assert!(ratio >= 4.5, "anchor {anchor:?}, canvas {canvas:?}, opacity12, resolved {:?}, rendered {bytes:?}, surface {surface:?}, ratio {ratio}", colors.foreground);
    }

    #[test]
    fn context_tag_custom_anchors_keep_quantized_text_readable() {
        let canvases = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13, 0.47, 0.73, 1.0],
            [0.02, 0.04, 0.08, 0.82],
        ];
        for anchor in [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 255, 0],
            [255, 0, 255],
            [0, 255, 255],
            [128, 128, 128],
            [1, 2, 3],
            [254, 253, 252],
            [20, 24, 32],
        ] {
            for canvas in canvases {
                for percent in [0, 12, 100, 255] {
                    let colors = context_tag_colors(canvas, anchor, percent);
                    let foreground = quantize(colors.foreground);
                    let surface = quantize(composite_over(colors.background, canvas));
                    assert!(foreground
                        .into_iter()
                        .chain(colors.background)
                        .all(|value| value.is_finite() && (0.0..=1.0).contains(&value)));
                    assert!(
                        contrast_ratio(foreground, surface) >= 4.5,
                        "custom {anchor:?}, canvas {canvas:?}, opacity {percent}"
                    );
                }
            }
        }
    }

    #[test]
    fn context_tag_custom_default_anchors_match_frozen_legacy_rendered_bytes() {
        let canvases = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13, 0.47, 0.73, 1.0],
            [0.02, 0.04, 0.08, 0.82],
        ];
        let expected = LEGACY_CONTEXT_TAG_FOREGROUNDS;
        for (index, canvas) in canvases.into_iter().enumerate() {
            for (role_index, role) in ALL_ROLES.into_iter().enumerate() {
                let colors = context_tag_colors(canvas, segment_anchor_rgb(role), 12);
                let foreground = quantize(colors.foreground)
                    .map(|channel| (channel * 255.0).round() as u8);
                assert_eq!(foreground, expected[index][role_index]);
                assert_eq!(colors.background, segment_tag_background(role));
            }
        }
    }

    #[test]
    fn context_tag_boundary_palette_keeps_independent_byte_contrast_and_opacity() {
        // Measure displayed bytes independently of the production contrast metric.
        let rendered_contrast = |foreground: [f32; 4], surface: [f32; 4]| {
            let luminance = |color: [f32; 4]| {
                let channel = |value: f32| {
                    let value = f64::from((value.clamp(0.0, 1.0) * 255.0) as u8) / 255.0;
                    if value <= 0.04045 {
                        value / 12.92
                    } else {
                        ((value + 0.055) / 1.055).powf(2.4)
                    }
                };
                0.2126 * channel(color[0])
                    + 0.7152 * channel(color[1])
                    + 0.0722 * channel(color[2])
            };
            let left = luminance(foreground);
            let right = luminance(surface);
            (left.max(right) + 0.05) / (left.min(right) + 0.05)
        };
        let canvases = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13, 0.47, 0.73, 1.0],
            [0.5, 0.5, 0.5, 1.0],
            [0.02, 0.04, 0.08, 0.82],
        ];
        let channels = [0, 1, 16, 63, 127, 128, 129, 191, 254, 255];
        for red in channels {
            for green in channels {
                for blue in channels {
                    let anchor = [red, green, blue];
                    for canvas in canvases {
                        for percent in [0, 12, 100, 255] {
                            let colors = context_tag_colors(canvas, anchor, percent);
                            let surface = composite_over(colors.background, canvas);
                            let ratio = rendered_contrast(colors.foreground, surface);
                            assert!(ratio >= 4.5, "boundary {anchor:?}, {canvas:?}, opacity{percent}, foreground {:?}, surface {surface:?}, ratio {ratio}", colors.foreground);
                        }
                    }
                }
            }
        }
        for percent in 0..=255 {
            let colors =
                context_tag_colors([0.02, 0.04, 0.08, 0.82], [1, 127, 254], percent);
            assert_eq!(
                colors.background,
                [
                    1.0 / 255.0,
                    127.0 / 255.0,
                    254.0 / 255.0,
                    f32::from(percent.min(100)) / 100.0
                ]
            );
        }
    }
    fn session() -> SessionFacts {
        SessionFacts {
            session_id: 7,
            cwd: None,
            title: "PowerShell".to_string(),
            distro: None,
            os_name: Some("Windows".into()),
            os_version: None,
            shell_name: Some("PowerShell".to_string()),
            shell_user: Some("alice".to_string()),
            shell_path: Some("pwsh.exe".to_string()),
            shell_integration: true,
            shell_pid: 42,
            environment: Default::default(),
        }
    }

    #[test]
    fn distro_branding_survives_recipes_without_overriding_fixed_icons_or_colors() {
        use information_bar::*;
        for brand in os_brand::ALL {
            let mut facts = session();
            facts.os_name = Some(brand.name.into());
            facts.shell_name = Some("bash".into());
            let segments = immediate_session_segments(&facts);
            assert_eq!(segments[0].os_brand, Some(*brand));
            let mut recipe = preset_recipe(InformationBarPreset::default());
            let items = resolve_recipe(&recipe, &segments).unwrap();
            let item = items.iter().find(|i| i.color_brand.is_some()).unwrap();
            assert_eq!(item.icon_glyph(), Some(brand.glyph));
            assert_eq!(item.color_brand, Some(*brand));
            assert!(item.accessibility_label.contains(brand.name));
            let slot = recipe
                .slots
                .iter_mut()
                .find(|s| s.id == item.slot_id)
                .unwrap();
            slot.icon = BarIconSource::Fixed(IconKind::User);
            slot.color = Some([12, 34, 56]);
            let items = resolve_recipe(&recipe, &segments).unwrap();
            let item = items.iter().find(|i| i.color_brand.is_some()).unwrap();
            assert_eq!(item.icon_glyph(), Some(icon_glyph(IconKind::User)));
            assert_eq!(item.icon_brand, None);
            assert_eq!(item.color, Some([12, 34, 56]));
        }
        let mut facts = session();
        facts.shell_name = Some("bash".into());
        facts.os_name = Some("Linux Mint".into());
        facts.distro = Some("Custom-WSL-Instance".into());
        let mint = immediate_session_segments(&facts);
        assert_eq!(mint[0].os_brand, Some(os_brand::MINT));
        facts.os_name = Some("New Linux Distribution".into());
        facts.distro = None;
        let unknown = immediate_session_segments(&facts);
        assert_eq!(unknown[0].os_brand, Some(os_brand::LINUX));
        assert!(unknown[0]
            .accessibility_label
            .ends_with("New Linux Distribution"));
        assert_eq!(
            mint[0].os_brand,
            Some(os_brand::MINT),
            "historical prompt is immutable"
        );
    }

    #[test]
    fn native_os_identity_is_visible_without_a_wsl_distribution() {
        for shell in ["bash", "zsh", "fish", "sh", "dash", "ksh"] {
            let mut facts = session();
            facts.title.clear();
            facts.os_name = None;
            facts.shell_name = Some(shell.to_owned());
            facts.shell_path = Some(format!("/bin/{shell}"));
            let os = immediate_session_segments(&facts)
                .into_iter()
                .filter(|segment| {
                    matches!(segment.role, SegmentRole::UbuntuWsl | SegmentRole::Windows)
                })
                .collect::<Vec<_>>();
            assert_eq!(
                os.len(),
                1,
                "native {shell} must have an OS tag without WSL"
            );
            assert!(!os[0].value.is_empty());
            assert!(!os[0].accessibility_label.contains("WSL"));
        }
    }

    #[test]
    fn os_tags_cover_arbitrary_distributions_and_cross_platform_shells() {
        for name in [
            "Linux Mint",
            "LMDE",
            "Debian GNU/Linux",
            "Fedora Linux",
            "Arch Linux",
            "NixOS",
            "Alpine Linux",
            "openSUSE Tumbleweed",
            "Custom Distribution",
            "macOS",
            "FreeBSD",
            "Windows",
            "发行版",
        ] {
            for shell in ["bash", "zsh", "fish", "PowerShell"] {
                let mut facts = session();
                facts.os_name = Some(name.into());
                facts.shell_name = Some(shell.into());
                let tags = immediate_os_segments(&facts);
                assert_eq!(tags.len(), 1);
                assert_eq!(
                    tags[0].accessibility_label,
                    format!("Operating system {name}")
                );
                assert_eq!(tags[0].role == SegmentRole::Windows, name == "Windows");
                assert!(
                    facts.distro.is_none(),
                    "display identity must not create WSL authority"
                );
            }
        }
    }

    #[test]
    fn os_tags_reject_unsafe_names_and_preserve_long_accessible_labels() {
        let mut facts = session();
        facts.os_name = None;
        let fallback = immediate_os_segments(&facts);
        for invalid in [
            "".into(),
            " ".into(),
            "x\ny".into(),
            "x\u{202e}y".into(),
            "x".repeat(257),
        ] {
            facts.os_name = Some(invalid);
            assert_eq!(immediate_os_segments(&facts), fallback);
        }
        facts.os_name = Some("A very long distribution name".into());
        let tags = immediate_os_segments(&facts);
        assert!(tags[0].value.ends_with('…'));
        assert_eq!(
            tags[0].accessibility_label,
            "Operating system A very long distribution name"
        );
        facts.shell_integration = false;
        assert_eq!(immediate_os_segments(&facts), fallback);
    }

    #[test]
    fn native_windows_identity_overrides_leftover_wsl_title_and_distro() {
        let mut facts = session();
        facts.title = "example@host:/work".into();
        facts.distro = Some("Old-Guest".into());
        for shell in ["PowerShell", "CMD", "bash"] {
            facts.shell_name = Some(shell.into());
            let os = immediate_os_segments(&facts);
            assert_eq!(os.len(), 1);
            assert_eq!(os[0].value, "Windows");
            assert_eq!(os[0].role, SegmentRole::Windows);
        }
    }

    #[test]
    fn wsl_powershell_and_provider_removal_keep_one_owned_os_tag() {
        let mut facts = session();
        facts.os_name = Some("Linux Mint".into());
        facts.distro = Some("Mint-Custom".into());
        assert_eq!(
            immediate_os_segments(&facts)[0].accessibility_label,
            "WSL distribution Mint-Custom"
        );
        facts.distro = None;
        let stale = StatusSegment::new(
            "old-os",
            "Windows",
            "Windows",
            SegmentRole::Windows,
            IconKind::Windows,
            1,
            Freshness::Stale,
        )
        .unwrap();
        for contributions in [vec![stale], vec![]] {
            let tags = project_status(&facts, &contribution(contributions));
            assert_eq!(
                tags.iter()
                    .filter(|s| matches!(
                        s.role,
                        SegmentRole::Windows | SegmentRole::UbuntuWsl
                    ))
                    .count(),
                1
            );
            assert_eq!(tags[0].value, "Linux Mint");
        }
    }

    fn contribution(segments: Vec<StatusSegment>) -> ContextContribution {
        ContextContribution {
            version: ContractVersion::CURRENT,
            extension_id: ExtensionId::new("automexia.devops").unwrap(),
            session_id: automexia_extension_api::SessionId::new(7),
            capsule_revision: 1,
            source_revision: 1,
            generated_at_ms: 1_700_000_000_000,
            freshness: Freshness::Current,
            segments,
        }
    }

    #[test]
    fn anchors_match_the_brand_palette_and_are_pairwise_distinct() {
        let expected = [
            [0xff, 0x5c, 0x7a],
            [0xff, 0x6a, 0x00],
            [0x62, 0xb0, 0xff],
            [0xdc, 0x78, 0xff],
            [0x50, 0xd5, 0xff],
            [0x24, 0x96, 0xed],
            [0x14, 0x7d, 0xdb],
            [0xff, 0xb0, 0x20],
            [0xf4, 0x6f, 0x61],
            [0xff, 0xd1, 0x66],
            [0xa7, 0x8b, 0xfa],
            [0x2d, 0xd4, 0xbf],
            [0xb8, 0xf3, 0x6b],
        ];
        let actual = ALL_ROLES.map(segment_anchor_rgb);
        assert_eq!(actual, expected);
        assert_eq!(
            actual.into_iter().collect::<BTreeSet<_>>().len(),
            ALL_ROLES.len()
        );
    }

    #[test]
    fn contrast_is_corrected_for_dark_light_and_low_contrast_themes() {
        for background in [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13, 0.47, 0.73, 1.0],
        ] {
            for role in ALL_ROLES {
                let resolved = quantize(segment_color(background, role));
                assert!(
                    contrast_ratio(resolved, background) >= 4.5,
                    "{role:?} failed against {background:?}"
                );
            }
        }
    }

    #[test]
    fn compact_tag_palette_keeps_subtle_tints_and_accessible_text() {
        for background in [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13, 0.47, 0.73, 1.0],
            [0.02, 0.04, 0.08, 0.82],
        ] {
            for role in ALL_ROLES {
                let tint = segment_tag_background(role);
                assert_eq!(tint[3], CONTEXT_TAG_BACKGROUND_ALPHA);
                let surface = quantize(segment_tag_surface(background, role));
                let foreground = quantize(segment_tag_color(background, role));
                assert!(
                    contrast_ratio(foreground, surface) >= 4.5,
                    "{role:?} tag failed against {background:?}"
                );
            }
        }
    }

    #[test]
    fn prompt_context_spacing_is_dynamic_content_aware_and_bounded() {
        assert_eq!(prompt_context_top_inset(24.0, 18.0, false), None);
        assert_eq!(prompt_context_top_inset(0.0, 0.0, true), None);
        assert_eq!(prompt_context_top_inset(f32::NAN, 10.0, true), None);

        let row_height = 24.0;
        let content_height = 18.0;
        let inset = prompt_context_top_inset(row_height, content_height, true).unwrap();
        assert!((inset - 5.28).abs() < 0.001);
        assert!(
            (row_height + inset - row_height * PROMPT_CONTEXT_ROW_RHYTHM).abs() < 0.001
        );
        assert!(inset + content_height <= row_height);

        // Tiny rows clamp to their physical capacity instead of overlapping
        // the complete-path row below the tags.
        assert_eq!(prompt_context_top_inset(8.0, 7.0, true), Some(1.0));

        // Very tall/custom line heights keep the existing centered breathing
        // room when it already exceeds the minimum 1.22 rhythm.
        assert_eq!(prompt_context_top_inset(48.0, 18.0, true), Some(15.0));
    }

    #[test]
    fn integrated_user_is_available_before_background_discovery() {
        for shell in ["bash", "zsh", "fish", "PowerShell"] {
            let mut facts = session();
            facts.shell_name = Some(shell.into());
            let segments = immediate_session_segments(&facts);
            let user = segments
                .iter()
                .find(|segment| segment.role == SegmentRole::User);
            assert_eq!(user.map(|segment| segment.value.as_str()), Some("alice"));
            facts.shell_integration = false;
            assert!(!immediate_session_segments(&facts)
                .iter()
                .any(|segment| segment.role == SegmentRole::User));
        }
    }

    #[test]
    fn immediate_user_rejects_hostile_metadata_and_preserves_full_accessible_text() {
        let mut facts = session();
        for value in [
            "",
            "  ",
            "alice\nadmin",
            "alice\u{202e}admin",
            "alice\u{2066}admin",
        ] {
            facts.shell_user = Some(value.into());
            assert!(!immediate_session_segments(&facts)
                .iter()
                .any(|s| s.role == SegmentRole::User));
        }
        facts.shell_user = Some("x".repeat(385));
        assert!(!immediate_session_segments(&facts)
            .iter()
            .any(|s| s.role == SegmentRole::User));
        facts.shell_user = Some("a-long-fictional-user".into());
        let segments = project_status(
            &facts,
            &contribution(vec![StatusSegment::new(
                "user",
                "old",
                "User old",
                SegmentRole::User,
                IconKind::User,
                90,
                Freshness::Current,
            )
            .unwrap()]),
        );
        let users: Vec<_> = segments
            .iter()
            .filter(|s| s.role == SegmentRole::User)
            .collect();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].value, "a-long-fictiona…");
        assert_eq!(users[0].accessibility_label, "User a-long-fictional-user");
    }

    #[test]
    fn projection_orders_and_deduplicates_semantic_roles() {
        let duplicate_windows = StatusSegment::new(
            "windows",
            "Windows delayed",
            "Windows delayed",
            SegmentRole::Windows,
            IconKind::Windows,
            20,
            Freshness::Current,
        )
        .unwrap();
        let docker = StatusSegment::new(
            "docker",
            "docker",
            "Docker context docker",
            SegmentRole::Docker,
            IconKind::Docker,
            60,
            Freshness::Current,
        )
        .unwrap();
        let projected =
            project_status(&session(), &contribution(vec![docker, duplicate_windows]));
        assert_eq!(projected[0].value, "Windows");
        assert_eq!(
            projected
                .iter()
                .filter(|segment| segment.role == SegmentRole::Windows)
                .count(),
            1
        );
        assert_eq!(projected[1].role, SegmentRole::Docker);
    }

    #[test]
    fn cloud_tags_show_their_provider_logo_and_a_fixed_icon_opts_out() {
        use information_bar::*;
        for (id, label, role, brand) in [
            (
                "cloud-0",
                "fixture-subscription",
                SegmentRole::Azure,
                Some(os_brand::AZURE),
            ),
            (
                "cloud-1",
                "fixture-profile",
                SegmentRole::Aws,
                Some(os_brand::AWS),
            ),
            (
                "cloud-2",
                "fixture-project",
                SegmentRole::Gcp,
                Some(os_brand::GOOGLE_CLOUD),
            ),
            ("cloud-3", "fixture-cloud", SegmentRole::UnknownCloud, None),
        ] {
            let segment = StatusSegment::new(
                id,
                label,
                label,
                role,
                IconKind::Cloud,
                40,
                Freshness::Current,
            )
            .unwrap();
            let projected = project_context_contribution(&contribution(vec![segment]));
            assert_eq!(projected.len(), 1);
            assert_eq!(projected[0].os_brand, brand, "{role:?}");
            assert_eq!(projected[0].icon, IconKind::Cloud);
            if let Some(brand) = brand {
                // The logo keeps the provider hue the tag already had.
                assert_eq!(segment_anchor_rgb(role), brand.color);
            }

            let mut recipe = preset_recipe(InformationBarPreset::default());
            let expected_glyph =
                brand.map_or_else(|| icon_glyph(IconKind::Cloud), |brand| brand.glyph);
            let items = resolve_recipe(&recipe, &projected).unwrap();
            let item = items
                .iter()
                .find(|item| item.source_role == Some(role))
                .unwrap();
            assert_eq!(item.value, label);
            assert_eq!(item.icon, Some(IconKind::Cloud));
            assert_eq!(item.icon_brand, brand);
            assert_eq!(item.icon_glyph(), Some(expected_glyph));

            // A slot can pin the generic cloud icon instead of the logo.
            let slot = recipe
                .slots
                .iter_mut()
                .find(|slot| slot.id == role_id(role))
                .unwrap();
            slot.icon = BarIconSource::Fixed(IconKind::Cloud);
            let items = resolve_recipe(&recipe, &projected).unwrap();
            let item = items
                .iter()
                .find(|item| item.source_role == Some(role))
                .unwrap();
            assert_eq!(item.icon_brand, None);
            assert_eq!(item.icon_glyph(), Some(icon_glyph(IconKind::Cloud)));
        }
    }

    #[test]
    fn remote_projection_has_no_inferred_identity_and_retains_role_priority_deduplication(
    ) {
        assert!(project_context_contribution(&contribution(Vec::new())).is_empty());
        let segments = [
            ("late-git", "stale", SegmentRole::Git, IconKind::Git, 40),
            (
                "docker",
                "remote-docker",
                SegmentRole::Docker,
                IconKind::Docker,
                60,
            ),
            ("git", "remote-main", SegmentRole::Git, IconKind::Git, 30),
        ]
        .into_iter()
        .map(|(id, label, role, icon, priority)| {
            StatusSegment::new(id, label, label, role, icon, priority, Freshness::Current)
                .unwrap()
        })
        .collect();
        let projected = project_context_contribution(&contribution(segments));
        assert_eq!(
            projected
                .iter()
                .map(|segment| segment.value.as_str())
                .collect::<Vec<_>>(),
            ["remote-main", "remote-docker"]
        );
        assert!(!projected.iter().any(|segment| matches!(
            segment.role,
            SegmentRole::Windows | SegmentRole::UbuntuWsl | SegmentRole::User
        )));
    }

    #[test]
    fn responsive_layout_hides_whole_low_priority_segments_and_restores_them() {
        let segments = vec![
            Segment {
                os_brand: None,
                value: "Windows".into(),
                accessibility_label: "Windows".into(),
                role: SegmentRole::Windows,
                icon: IconKind::Windows,
                priority: 10,
                freshness: Freshness::Current,
                observed_at_ms: 0,
                details_action: None,
            },
            Segment {
                os_brand: None,
                value: "desktop-linux".into(),
                accessibility_label: "Docker".into(),
                role: SegmentRole::Docker,
                icon: IconKind::Docker,
                priority: 60,
                freshness: Freshness::Current,
                observed_at_ms: 1_700_000_000_000,
                details_action: Some(DetailsAction::show("devops.docker").unwrap()),
            },
        ];
        let narrow = layout_segments(&segments, 10, 2, 1);
        assert_eq!(narrow.visible.len(), 1);
        assert_eq!(narrow.hidden.len(), 1);
        let wide = layout_segments(&segments, 40, 2, 1);
        assert_eq!(wide.visible.len(), 2);
        assert!(wide.hidden.is_empty());
        assert_eq!(
            wide.details_action_at(10).map(|action| action.id.as_str()),
            Some("devops.docker")
        );
        assert!(wide.hit_test(usize::MAX).is_none());
    }

    #[test]
    fn truncation_preserves_unicode_graphemes() {
        assert_eq!(compact_label("a\u{301}bcdef", 4), "a\u{301}bc…");
        assert_eq!(compact_middle("ab👨‍💻cdef", 5), "ab…ef");
    }

    #[test]
    fn accessibility_keeps_identity_and_freshness_without_color() {
        let segment = Segment {
            os_brand: None,
            value: "prod".into(),
            accessibility_label: "Production environment".into(),
            role: SegmentRole::Production,
            icon: IconKind::Production,
            priority: 1,
            freshness: Freshness::Stale,
            observed_at_ms: 0,
            details_action: None,
        };
        assert_eq!(
            accessibility_summary(&[segment]),
            "Production environment, stale"
        );
    }

    #[test]
    fn accessibility_names_every_non_current_freshness_state() {
        for (freshness, expected) in [
            (Freshness::Refreshing, "Context, refreshing"),
            (Freshness::Stale, "Context, stale"),
            (Freshness::Expired, "Context, expired"),
            (Freshness::Unavailable, "Context, unavailable"),
            (Freshness::Error, "Context, error"),
        ] {
            let segment = Segment {
                os_brand: None,
                value: "context".into(),
                accessibility_label: "Context".into(),
                role: SegmentRole::Environment,
                icon: IconKind::Environment,
                priority: 1,
                freshness,
                observed_at_ms: 0,
                details_action: None,
            };
            assert_eq!(accessibility_summary(&[segment]), expected);
        }
    }

    #[test]
    fn icon_optics_keep_docker_compensated_and_all_glyphs_present() {
        assert_eq!(icon_optics(IconKind::Kubernetes).scale, 1.30);
        assert!(
            icon_optics(IconKind::Docker).scale > icon_optics(IconKind::Windows).scale
        );
        for icon in [
            IconKind::Wsl,
            IconKind::Windows,
            IconKind::Docker,
            IconKind::Kubernetes,
            IconKind::Cloud,
            IconKind::Terraform,
            IconKind::Git,
            IconKind::Environment,
            IconKind::User,
            IconKind::Production,
        ] {
            assert!(!icon_glyph(icon).is_empty());
        }
    }

    #[test]
    fn bounded_text_import_is_not_accidentally_unused_in_contract_builds() {
        assert_eq!(BoundedText::new("ok").unwrap().as_str(), "ok");
    }
}
