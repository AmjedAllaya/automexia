use super::*;

#[test]
fn palette_roles_follow_every_builtin_and_remain_readable_in_light_and_dark_menus() {
    let mut surfaces = Vec::new();
    for entry in crate::automexia::theme_gallery::builtins() {
        let palette = entry.theme.unwrap().colors;
        let theme = UiTheme::from_colors(&palette);
        assert_eq!(color_u8(theme.background), color_u8(palette.background.0));
        surfaces.push(color_u8(theme.surface));
        for surface in [theme.background, theme.surface, theme.raised] {
            for ink in [
                theme.text,
                theme.muted_text,
                theme.accent,
                theme.blue,
                theme.purple,
                theme.success,
                theme.warning,
                theme.danger,
            ] {
                assert!(
                    contrast(color_u8(ink), color_u8(surface)) >= 4.5,
                    "{}",
                    entry.name
                );
            }
            assert_eq!(color_u8(surface)[3], 255);
        }
    }
    surfaces.sort();
    surfaces.dedup();
    assert_eq!(
        surfaces.len(),
        crate::automexia::theme_gallery::builtins().len(),
        "each theme must reach application surfaces"
    );
}

#[test]
fn filled_badge_ink_follows_the_fill_in_light_and_dark_builtins() {
    // Diagnostic badges once used one fixed near-black ink. Light palettes
    // darken accent fills, which made that ink unreadable on them.
    let fixed_ink = [3, 12, 21, 255];
    let mut fixed_ink_failed = false;
    for entry in crate::automexia::theme_gallery::builtins() {
        let theme = UiTheme::from_colors(&entry.theme.unwrap().colors);
        for fill in [theme.blue, theme.warning, theme.danger] {
            let ink = readable_on(theme.background, fill);
            assert!(
                contrast(color_u8(ink), color_u8(fill)) >= 4.5,
                "{}",
                entry.name
            );
            fixed_ink_failed |= contrast(fixed_ink, color_u8(fill)) < 4.5;
        }
    }
    assert!(fixed_ink_failed, "a built-in light theme exercises the fix");
}

#[test]
fn obsidian_mist_chrome_keeps_its_accents_and_comfortable_secondary_text() {
    // True black leaves the chrome only a few percent of lift, so every label
    // must clear its floor on the lowest surface too, with margin to spare. The
    // previous palette read 5.2:1 (muted text) and 5.8:1 (danger) there.
    let palette = crate::automexia::theme_gallery::builtins()
        .into_iter()
        .find(|entry| entry.id == "builtin:obsidian-mist")
        .and_then(|entry| entry.theme)
        .unwrap()
        .colors;
    let theme = UiTheme::from_colors(&palette);
    assert_eq!(color_u8(theme.background), [0, 0, 0, 255]);
    for surface in [theme.background, theme.surface, theme.raised] {
        assert!(contrast(color_u8(theme.muted_text), color_u8(surface)) >= 5.5);
        for ink in [
            theme.accent,
            theme.blue,
            theme.purple,
            theme.success,
            theme.warning,
            theme.danger,
        ] {
            assert!(contrast(color_u8(ink), color_u8(surface)) >= 6.2);
        }
    }
    // The palette's own inks reach the chrome unchanged: none was pulled
    // toward the text color to make it fit, so the accents keep their hues.
    for (ink, source) in [
        (theme.accent, palette.cyan),
        (theme.blue, palette.blue),
        (theme.purple, palette.magenta),
        (theme.success, palette.green),
        (theme.warning, palette.yellow),
        (theme.danger, palette.red),
    ] {
        assert_eq!(color_u8(ink), color_u8(source));
        assert_ne!(color_u8(ink), color_u8(theme.text));
    }
    // Borders stay quiet decoration: visible on black, far below the text.
    assert!(contrast(color_u8(theme.border), color_u8(theme.background)) >= 1.25);
    assert!(contrast(color_u8(theme.border), color_u8(theme.background)) < 2.0);
}

#[test]
fn only_near_black_canvases_get_the_firmer_surface_lift() {
    // The surfaces a palette gets, as (card, raised) opacity of the tint.
    let lift = |background: [f32; 4]| {
        let theme = UiTheme::resolve(background, [0.9; 4], [0.6; 4]);
        let light =
            0.2126 * background[0] + 0.7152 * background[1] + 0.0722 * background[2]
                > 0.5;
        let tint = if light { 0.0 } else { 1.0 };
        let matches = |alpha: f32, surface: [f32; 4]| {
            surface == over(background, [tint, tint, tint, alpha])
        };
        if matches(0.05, theme.surface) && matches(0.10, theme.raised) {
            "firm"
        } else if matches(0.025, theme.surface) && matches(0.06, theme.raised) {
            "usual"
        } else {
            "neither"
        }
    };
    // Pure black and the darkest grays are OLED canvases.
    for level in [0.0, 1.0 / 255.0, 5.0 / 255.0] {
        assert_eq!(lift([level, level, level, 1.0]), "firm", "gray {level}");
    }
    // Every built-in palette except Obsidian Mist, light ones included, keeps
    // the original surfaces, as do a dark gray and white.
    for entry in crate::automexia::theme_gallery::builtins() {
        let background = entry.theme.unwrap().colors.background.0;
        let expected = if entry.id == "builtin:obsidian-mist" {
            "firm"
        } else {
            "usual"
        };
        assert_eq!(lift(background), expected, "{}", entry.name);
    }
    for background in [[0.063, 0.063, 0.063, 1.0], [1.0, 1.0, 1.0, 1.0]] {
        assert_eq!(lift(background), "usual", "{background:?}");
    }
    // The firmer lift still separates canvas, card and raised row in order.
    let theme = UiTheme::resolve([0.0, 0.0, 0.0, 1.0], [0.9; 4], [0.6; 4]);
    assert!(luminance(color_u8(theme.background)) < luminance(color_u8(theme.surface)));
    assert!(luminance(color_u8(theme.surface)) < luminance(color_u8(theme.raised)));
}

#[test]
fn overlay_shadows_soften_only_on_light_palettes() {
    for entry in crate::automexia::theme_gallery::builtins() {
        let theme = UiTheme::from_colors(&entry.theme.unwrap().colors);
        let light = matches!(
            entry.id.as_str(),
            "builtin:arctic-day" | "builtin:catppuccin-latte"
        );
        let alpha = theme.modal_shadow()[3];
        if light {
            assert!(alpha < 0.2, "{}: {alpha}", entry.name);
        } else {
            assert_eq!(alpha, 0.34, "{}", entry.name);
        }
        assert!(
            theme.shadow(POPOVER_SHADOW_ALPHA)[3] <= POPOVER_SHADOW_ALPHA,
            "{}",
            entry.name
        );
    }
}

#[test]
fn imported_palette_accents_cannot_make_menu_labels_unreadable() {
    for byte in 0u8..=255 {
        let gray = f32::from(byte) / 255.0;
        let mut colors = rio_backend::config::colors::Colors::default();
        colors.background.0 = [gray, gray, gray, 0.3];
        colors.foreground = [gray, gray, gray, 0.0];
        colors.cyan = [gray, 0.25, 0.8, 0.2];
        let theme = UiTheme::from_colors(&colors);
        for surface in [theme.background, theme.surface, theme.raised] {
            for ink in [theme.text, theme.muted_text, theme.accent] {
                assert!(
                    contrast(color_u8(ink), color_u8(surface)) >= 4.5,
                    "gray {byte}"
                );
            }
        }
    }
}

#[test]
fn glass_layers_stay_bounded_and_opaque_at_all_control_sizes() {
    for width in [0.5, 1.0, 3.0, 24.0, 34.0, 240.0, 4096.0] {
        for height in [0.5, 1.0, 3.0, 24.0, 34.0, 48.0] {
            let rect = [12.25, 5.5, width, height];
            let layers = glass_layers(rect, 9.0, SURFACE, BORDER).unwrap();
            assert_eq!(layers.len(), 2, "decoration cost stays constant");
            for layer in layers {
                let [x, y, w, h] = layer.rect;
                assert!(x >= rect[0] && y >= rect[1]);
                assert!(w >= 0.0 && h >= 0.0);
                assert!(x + w <= rect[0] + width + 0.001);
                assert!(y + h <= rect[1] + height + 0.001);
                assert!(layer.radius >= 0.0 && layer.radius <= w.min(h) * 0.5 + 0.001);
                assert_eq!(layer.color[3], 1.0);
                assert!(contrast(color_u8(TEXT), color_u8(layer.color)) >= 4.5);
            }
        }
    }
    for rect in [
        [0.0, 0.0, 0.0, 32.0],
        [0.0, 0.0, -1.0, 32.0],
        [f32::NAN, 0.0, 32.0, 32.0],
        [0.0, 0.0, f32::INFINITY, 32.0],
    ] {
        assert!(glass_layers(rect, 8.0, SURFACE, BORDER).is_none());
    }
}

// Independent f64 sRGB oracle, including the byte conversion used by Text.
fn luminance(bytes: [u8; 4]) -> f64 {
    let linear = bytes.map(|value| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
}

fn contrast(a: [u8; 4], b: [u8; 4]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn chrome_text_contrast_survives_quantization_and_custom_foregrounds() {
    for background in [[0.0; 4], [1.0; 4], [0.9, 0.2, 0.8, 0.3]] {
        for red in [0.0, 0.2, 0.47, 0.7, 1.0] {
            for green in [0.0, 0.2, 0.47, 0.7, 1.0] {
                for blue in [0.0, 0.2, 0.47, 0.7, 1.0] {
                    let theme = UiTheme::resolve(
                        background,
                        [red, green, blue, 0.2],
                        [blue, red, green, 0.0],
                    );
                    for surface in [theme.background, theme.surface, theme.raised] {
                        for label in [theme.text, theme.muted_text] {
                            assert_eq!(color_u8(label)[3], 255);
                            assert!(contrast(color_u8(label), color_u8(surface)) >= 4.5);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn chrome_decoration_focus_and_text_have_distinct_roles() {
    for surface in [CARD, SURFACE, SURFACE_RAISED] {
        for text in [TEXT, MUTED_TEXT] {
            assert!(contrast(color_u8(text), color_u8(surface)) >= 4.5);
        }
        for focus in [OUTLINE, BRAND_CYAN] {
            assert!(contrast(color_u8(focus), color_u8(surface)) >= 3.0);
        }
    }
    assert!(luminance(color_u8(CARD)) < luminance(color_u8(SURFACE)));
    assert!(luminance(color_u8(SURFACE)) < luminance(color_u8(SURFACE_RAISED)));
    assert!(luminance(color_u8(BORDER)) < luminance(color_u8(OUTLINE)));
    assert_eq!(
        (CARD_RADIUS, CONTROL_RADIUS, KEYCAP_RADIUS),
        (12.0, 8.0, 5.0)
    );
    const {
        assert!(POPOVER_RADIUS > CONTROL_RADIUS && POPOVER_RADIUS < CARD_RADIUS);
    }
}

#[test]
fn chrome_preserves_readable_configured_foreground() {
    let foreground = [0.93, 0.85, 0.75, 1.0];
    let theme = UiTheme::resolve([0.0; 4], foreground, MUTED_TEXT);
    assert_eq!(theme.text, foreground);
    assert_eq!(theme.muted_text, MUTED_TEXT);
}

#[test]
fn chrome_token_strip_matches_literal_rgba_and_rejects_one_channel_drift() {
    let actual = [
        CARD,
        SURFACE,
        SURFACE_RAISED,
        BORDER,
        OUTLINE,
        TEXT,
        MUTED_TEXT,
    ]
    .map(color_u8);
    let expected = [
        [11, 16, 22, 255],
        [18, 25, 33, 255],
        [27, 37, 48, 255],
        [39, 52, 65, 255],
        [91, 184, 245, 255],
        [230, 234, 240, 255],
        [148, 160, 176, 255],
    ];
    assert_eq!(actual, expected);
    let mut changed = actual;
    changed[3][1] += 1;
    assert_ne!(changed, expected);
}

#[test]
fn chrome_controlled_style_specimen() {
    use rio_backend::sugarloaf::{
        font::{constants, FontData, FontLibrary, FontLibraryData},
        text::{DrawOpts, Text},
    };
    use std::sync::Arc;
    let mut data = FontLibraryData::default();
    data.insert(FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap());
    let fonts = FontLibrary {
        inner: Arc::new(parking_lot::RwLock::new(data)),
    };
    let mut text = Text::new(&fonts);
    text.init_cpu();
    let width = 600usize;
    let height = 310usize;
    let pack = |color| {
        let [r, g, b, _] = color_u8(color);
        (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    };
    let mut pixels = vec![pack(CARD); width * height];
    // A style specimen, not a native app screenshot: literal layout, production
    // colour tokens and real bundled-font rasterization; no private shell data.
    for y in 0..height {
        for x in 0..width {
            let color = if (16..584).contains(&x) && (48..94).contains(&y) {
                if x == 16 || x == 583 || y == 48 || y == 93 {
                    OUTLINE
                } else {
                    SURFACE
                }
            } else if (16..584).contains(&x) && (152..194).contains(&y) {
                if (20..22).contains(&x) && (163..183).contains(&y) {
                    BRAND_CYAN
                } else {
                    SURFACE_RAISED
                }
            } else if x == 0 || x == width - 1 || y == 0 || y == height - 1 {
                BORDER
            } else {
                CARD
            };
            pixels[y * width + x] = pack(color);
        }
    }
    for (x, y, label, color, size) in [
        (20.0, 16.0, "AUTOMEXIA", TEXT, 15.0),
        (32.0, 63.0, "Search all commands…", MUTED_TEXT, 15.0),
        (46.0, 120.0, "Tabs & windows", TEXT, 14.5),
        (46.0, 164.0, "Panes & layout", TEXT, 14.5),
        (470.0, 166.0, "Enter", MUTED_TEXT, 11.0),
        (46.0, 208.0, "Search & navigation", TEXT, 14.5),
        (46.0, 252.0, "Appearance", TEXT, 14.5),
        (
            20.0,
            288.0,
            "Controlled style specimen · not a native frame",
            MUTED_TEXT,
            10.0,
        ),
    ] {
        let options = DrawOpts {
            font_size: size,
            color: color_u8(color),
            ..Default::default()
        };
        assert!(x + text.measure(label, &options) < width as f32);
        text.draw(x, y, label, &options);
    }
    let before = pixels.clone();
    text.render_cpu_base(&mut pixels, width as u32, height as u32);
    text.render_cpu_modal(&mut pixels, width as u32, height as u32);
    assert_ne!(pixels, before, "real font pixels must be present");
    if let Some(path) = std::env::var_os("AUTOMEXIA_CHROME_PREVIEW") {
        image_rs::RgbImage::from_fn(width as u32, height as u32, |x, y| {
            let pixel = pixels[y as usize * width + x as usize];
            image_rs::Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
        })
        .save(path)
        .expect("controlled style specimen writes successfully");
    }
}
