use rio_backend::config::window::{Decorations, WindowMode};
use rio_backend::config::Config;
use rio_window::window::{CursorIcon, Fullscreen, ImePurpose, Window, WindowAttributes};

// Terminal W/H constraints
pub const DEFAULT_MINIMUM_WINDOW_HEIGHT: i32 = 200;
pub const DEFAULT_MINIMUM_WINDOW_WIDTH: i32 = 300;

#[cfg(all(
    any(feature = "wayland", feature = "x11"),
    not(any(target_os = "macos", windows))
))]
pub const APPLICATION_ID: &str = rio_backend::config::product::WM_CLASS;

fn native_transparency(config: &Config) -> bool {
    crate::renderer::window_bg_alpha(config) < 1.0
}

fn native_blur(config: &Config) -> rio_window::window::BlurStyle {
    if native_transparency(config) {
        config.window.blur.into()
    } else {
        rio_window::window::BlurStyle::Off
    }
}

pub fn create_window_builder(
    title: &str,
    config: &Config,
    #[allow(unused_variables)] tab_id: Option<&str>,
    #[allow(unused_variables)] app_id: Option<&str>,
    quake: bool,
) -> WindowAttributes {
    let mut window_builder = WindowAttributes::default()
        .with_title(crate::automexia::elevation::window_title(
            title,
            crate::automexia::elevation::is_administrator_window(),
        ))
        .with_min_inner_size(rio_window::dpi::LogicalSize {
            width: DEFAULT_MINIMUM_WINDOW_WIDTH,
            height: DEFAULT_MINIMUM_WINDOW_HEIGHT,
        })
        .with_resizable(true)
        .with_decorations(true)
        .with_transparent(native_transparency(config))
        .with_blur(native_blur(config));

    // X11 cannot change its visual/depth after creation (`set_transparent` is
    // a no-op). Reserve an alpha-capable surface for live GPU opacity edits.
    // The renderer still clears to alpha 1 for the opaque default; Wayland's
    // opaque region is updated separately by configure_window.
    #[cfg(target_os = "linux")]
    {
        window_builder = window_builder
            .with_transparent(config.renderer.supports_window_transparency());
    }

    if quake {
        window_builder = window_builder
            .with_decorations(false)
            .with_window_level(rio_window::window::WindowLevel::AlwaysOnTop);
    }

    match config.window.decorations {
        Decorations::Disabled => {
            window_builder = window_builder.with_decorations(false);
        }
        Decorations::Transparent => {
            #[cfg(target_os = "macos")]
            {
                use rio_window::platform::macos::WindowAttributesExtMacOS;
                window_builder = window_builder.with_titlebar_transparent(true)
            }
        }
        Decorations::Buttonless => {
            #[cfg(target_os = "macos")]
            {
                use rio_window::platform::macos::WindowAttributesExtMacOS;
                window_builder = window_builder.with_titlebar_buttons_hidden(true)
            }
            #[cfg(not(target_os = "macos"))]
            {
                window_builder = window_builder.with_decorations(false);
            }
        }
        _ => {}
    };

    #[cfg(all(feature = "x11", not(any(target_os = "macos", windows))))]
    {
        use rio_window::platform::x11::WindowAttributesExtX11;
        let app_name = app_id.unwrap_or(APPLICATION_ID);
        window_builder = window_builder.with_name(app_name.to_lowercase(), app_name);
    }

    #[cfg(all(feature = "wayland", not(any(target_os = "macos", windows))))]
    {
        use rio_window::platform::wayland::WindowAttributesExtWayland;
        let app_name = app_id.unwrap_or(APPLICATION_ID);
        window_builder = window_builder.with_name(app_name.to_lowercase(), app_name);
    }

    #[cfg(target_os = "windows")]
    {
        use rio_window::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
        use rio_window::window::Icon;

        if let Ok(icon) = Icon::from_resource(1, None) {
            window_builder = window_builder
                .with_window_icon(Some(icon.clone()))
                .with_taskbar_icon(Some(icon));
        } else {
            tracing::warn!("embedded Automexia application icon is unavailable");
        }

        if let Some(use_undecorated_shadow) = config.window.windows_use_undecorated_shadow
        {
            window_builder =
                window_builder.with_undecorated_shadow(use_undecorated_shadow);
        }

        // DirectComposition needs no opaque redirection bitmap behind its
        // surface. Choose this at creation even when initially opaque so live
        // opacity edits work. Softbuffer requires that bitmap and stays opaque.
        window_builder = window_builder.with_no_redirection_bitmap(
            config.renderer.supports_window_transparency()
                && config
                    .window
                    .windows_use_no_redirection_bitmap
                    .unwrap_or(true),
        );
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    {
        use rio_window::window::Icon;

        let image = automexia_image::decode_bounded_bytes(include_bytes!(
            "../../../../assets/brand/png/automexia-terminal-256.png"
        ));
        match image {
            Ok(image) => {
                match Icon::from_rgba(
                    image.rgba.as_ref().to_vec(),
                    image.width,
                    image.height,
                ) {
                    Ok(icon) => {
                        window_builder = window_builder.with_window_icon(Some(icon));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "Automexia application icon is invalid");
                    }
                }
            }
            Err(error) => {
                tracing::warn!(?error, "Automexia application icon could not be decoded");
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        use rio_window::platform::macos::WindowAttributesExtMacOS;
        // MacOS is always transparent
        window_builder = window_builder
            .with_transparent(config.renderer.supports_window_transparency());

        // Configure colorspace
        window_builder = window_builder
            .with_colorspace(config.window.colorspace.to_rio_window_colorspace());

        if let (Some(x), Some(y)) = (
            config.window.macos_traffic_light_position_x,
            config.window.macos_traffic_light_position_y,
        ) {
            window_builder = window_builder.with_traffic_light_position(x, y);
        }

        if config.navigation.is_native() {
            if let Some(identifier) = tab_id {
                window_builder = window_builder
                    .with_tabbing_identifier(identifier)
                    .with_unified_titlebar(config.window.macos_use_unified_titlebar);
            }
        } else {
            use crate::constants::TRAFFIC_LIGHT_PADDING;
            window_builder = window_builder
                .with_title_hidden(true)
                .with_titlebar_transparent(true)
                .with_fullsize_content_view(true);

            if config.navigation.is_enabled() {
                window_builder = window_builder
                    .with_traffic_light_position(
                        TRAFFIC_LIGHT_PADDING,
                        TRAFFIC_LIGHT_PADDING,
                    )
                    .with_mouse_down_can_move_window(false);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        use rio_window::platform::windows::WindowAttributesExtWindows;
        // On windows cloak (hide) the window initially, we later reveal it after the first draw.
        // This is a workaround to hide the "white flash" that occurs during application startup.
        window_builder = window_builder.with_cloaked(true);
    }

    // The quake window ignores `window.mode`: a fullscreen or
    // maximized mode would defeat the dropdown, and its geometry is
    // recomputed from the target monitor on every show anyway.
    if !quake {
        match config.window.mode {
            WindowMode::Fullscreen => {
                window_builder =
                    window_builder.with_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            WindowMode::Maximized => {
                window_builder = window_builder.with_maximized(true);
            }
            _ => {
                window_builder =
                    window_builder.with_inner_size(rio_window::dpi::LogicalSize {
                        width: config.window.width,
                        height: config.window.height,
                    })
            }
        };
    }

    window_builder
}

pub fn configure_window(winit_window: &Window, config: &Config) {
    if config.effects.custom_mouse_cursor {
        winit_window.set_cursor_visible(false);
    } else {
        winit_window.set_cursor_visible(true);
        let current_mouse_cursor = CursorIcon::Text;
        winit_window.set_cursor(current_mouse_cursor);
    }

    // https://docs.rs/winit/latest/winit;/window/enum.ImePurpose.html#variant.Terminal
    winit_window.set_ime_purpose(ImePurpose::Terminal);
    winit_window.set_ime_allowed(true);

    // TODO: Update ime position based on cursor
    // winit_window.set_ime_cursor_area(rio_window::dpi::PhysicalPosition::new(500.0, 500.0), rio_window::dpi::LogicalSize::new(400, 400));

    // This will ignore diacritical marks and accent characters from
    // being processed as received characters. Instead, the input
    // device's raw character will be placed in event queues with the
    // Alt modifier set.
    #[cfg(target_os = "macos")]
    {
        // OnlyLeft - The left `Option` key is treated as `Alt`.
        // OnlyRight - The right `Option` key is treated as `Alt`.
        // Both - Both `Option` keys are treated as `Alt`.
        // None - No special handling is applied for `Option` key.
        use rio_window::keyboard::ModifiersState;
        use rio_window::platform::macos::{OptionAsAlt, WindowExtMacOS};

        match config.option_as_alt.to_lowercase().as_str() {
            "both" => winit_window.set_option_as_alt(OptionAsAlt::Both),
            "left" => winit_window.set_option_as_alt(OptionAsAlt::OnlyLeft),
            "right" => winit_window.set_option_as_alt(OptionAsAlt::OnlyRight),
            _ => {}
        }

        let mut mask = ModifiersState::empty();
        for name in &config.keyboard.forward_to_ime_modifier_mask {
            match name.to_lowercase().as_str() {
                "shift" => mask |= ModifiersState::SHIFT,
                "ctrl" | "control" => mask |= ModifiersState::CONTROL,
                "alt" | "option" => mask |= ModifiersState::ALT,
                "super" | "cmd" | "command" => mask |= ModifiersState::SUPER,
                other => tracing::warn!(
                    "ignoring unknown forward-to-ime-modifier-mask value: {other:?}"
                ),
            }
        }
        winit_window.set_forward_to_ime_modifier_mask(mask);
    }

    let is_transparent = native_transparency(config);
    winit_window.set_transparent(is_transparent);

    #[cfg(target_os = "macos")]
    {
        use rio_window::platform::macos::WindowExtMacOS;
        let bg_color = config.colors.background.1;
        winit_window.set_background_color(
            bg_color.r,
            bg_color.g,
            bg_color.b,
            config.window.effective_opacity() as f64,
        );

        if !config.window.macos_use_shadow {
            winit_window.set_has_shadow(false);
        }
    }

    #[cfg(target_os = "windows")]
    {
        use rio_backend::config::window::WindowsCornerPreference;
        use rio_window::platform::windows::WindowExtWindows;

        if let Some(with_corner_preference) = &config.window.windows_corner_preference {
            let preference = match with_corner_preference {
                WindowsCornerPreference::Default => {
                    rio_window::platform::windows::CornerPreference::Default
                }
                WindowsCornerPreference::DoNotRound => {
                    rio_window::platform::windows::CornerPreference::DoNotRound
                }
                WindowsCornerPreference::Round => {
                    rio_window::platform::windows::CornerPreference::Round
                }
                WindowsCornerPreference::RoundSmall => {
                    rio_window::platform::windows::CornerPreference::RoundSmall
                }
            };

            winit_window.set_corner_preference(preference);
        }
    }
    if let Some(title) = &config.title.placeholder {
        winit_window.set_title(&crate::automexia::elevation::window_title(
            title,
            crate::automexia::elevation::is_administrator_window(),
        ));
    }

    // macOS-only: stash the opacity value before set_blur so the
    // initial glass install reads the correct tint. No-op on macOS <
    // 26 / non-macOS — only matters when liquid-glass actually
    // engages.
    #[cfg(target_os = "macos")]
    {
        use rio_window::platform::macos::WindowExtMacOS;
        winit_window.set_glass_opacity(config.window.effective_opacity() as f64);
    }

    winit_window.set_blur(native_blur(config));
}

#[cfg(test)]
mod transparency_tests {
    use super::*;
    #[test]
    fn decoration_defaults_and_explicit_modes_match_caption_ownership() {
        let mut config = Config::default();
        assert!(config.window.decorations.uses_custom_controls());
        for mode in [
            Decorations::Disabled,
            Decorations::Buttonless,
            Decorations::Enabled,
            Decorations::Transparent,
        ] {
            config.window.decorations = mode;
            let attributes = create_window_builder("Fixture", &config, None, None, false);
            let native_frame = !mode.uses_custom_controls()
                || (cfg!(target_os = "macos") && mode == Decorations::Buttonless);
            assert_eq!(attributes.decorations, native_frame);
            assert!(attributes.resizable);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn appearance_x11_reserves_alpha_visual_for_later_customization() {
        let mut config = Config::default();
        assert_eq!(crate::renderer::window_bg_alpha(&config), 1.0);
        assert!(create_window_builder("Fixture", &config, None, None, false).transparent);
        config.renderer.use_cpu = true;
        assert!(
            !create_window_builder("Fixture", &config, None, None, false).transparent
        );
    }

    #[test]
    fn native_startup_and_live_composition_use_one_backend_policy() {
        let mut config = Config::default();
        assert!(!native_transparency(&config));
        for cpu in [false, true] {
            config.renderer.use_cpu = cpu;
            for alpha in [0.2, 0.5, 1.0] {
                config.window.opacity = alpha;
                config.window.blur = rio_backend::config::window::WindowBlur::System;
                let expected =
                    config.renderer.supports_window_transparency() && alpha < 1.0;
                #[cfg(not(target_os = "macos"))]
                let builder =
                    create_window_builder("Fixture", &config, None, None, false);
                #[cfg(not(target_os = "macos"))]
                assert_eq!(
                    builder.transparent,
                    if cfg!(target_os = "linux") {
                        config.renderer.supports_window_transparency()
                    } else {
                        expected
                    }
                );
                assert_eq!(native_transparency(&config), expected);
                assert_eq!(native_blur(&config).is_enabled(), expected);
            }
        }
    }
}
