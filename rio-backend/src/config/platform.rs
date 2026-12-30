use crate::config::navigation;
use crate::config::renderer;
use crate::config::window;
use crate::config::Shell;
use serde::de::{Deserializer, IntoDeserializer};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct Platform {
    pub linux: Option<PlatformConfig>,
    pub windows: Option<PlatformConfig>,
    pub macos: Option<PlatformConfig>,
}

/// Other platform specific configuration options can be added here.
///
/// When deserializing, each field is Option<T> to distinguish between
/// "not specified" vs "specified with value". During merge, we recursively
/// merge individual fields rather than replacing entire structures.
#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct PlatformConfig {
    #[serde(default = "Option::default")]
    pub shell: Option<Shell>,
    #[serde(default = "Option::default")]
    pub navigation: Option<PlatformNavigation>,
    #[serde(default = "Option::default")]
    pub window: Option<PlatformWindow>,
    #[serde(default = "Option::default")]
    pub renderer: Option<PlatformRenderer>,
    #[serde(default = "Option::default", rename = "env-vars")]
    pub env_vars: Option<Vec<String>>,
    #[serde(default = "Option::default")]
    pub theme: Option<String>,
}

/// Platform-specific window config with optional fields for selective override
#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct PlatformWindow {
    #[serde(default = "Option::default")]
    pub width: Option<i32>,
    #[serde(default = "Option::default")]
    pub height: Option<i32>,
    #[serde(default = "Option::default")]
    pub mode: Option<window::WindowMode>,
    #[serde(default = "Option::default")]
    pub opacity: Option<f32>,
    #[serde(default = "Option::default")]
    pub blur: Option<window::WindowBlur>,
    #[cfg(feature = "renderer")]
    #[serde(
        default = "Option::default",
        rename = "background-image",
        skip_serializing
    )]
    pub background_image: Option<sugarloaf::ImageProperties>,
    #[serde(default = "Option::default")]
    pub decorations: Option<window::Decorations>,
    #[serde(default = "Option::default", rename = "macos-use-unified-titlebar")]
    pub macos_use_unified_titlebar: Option<bool>,
    #[serde(default = "Option::default", rename = "macos-use-shadow")]
    pub macos_use_shadow: Option<bool>,
    #[serde(default = "Option::default", rename = "macos-traffic-light-position-x")]
    pub macos_traffic_light_position_x: Option<f64>,
    #[serde(default = "Option::default", rename = "macos-traffic-light-position-y")]
    pub macos_traffic_light_position_y: Option<f64>,
    #[serde(default = "Option::default", rename = "initial-title")]
    pub initial_title: Option<String>,
    #[serde(default = "Option::default", rename = "windows-use-undecorated-shadow")]
    pub windows_use_undecorated_shadow: Option<bool>,
    #[serde(
        default = "Option::default",
        rename = "windows-use-no-redirection-bitmap"
    )]
    pub windows_use_no_redirection_bitmap: Option<bool>,
    #[serde(default = "Option::default", rename = "windows-corner-preference")]
    pub windows_corner_preference: Option<window::WindowsCornerPreference>,
    #[serde(default = "Option::default")]
    pub colorspace: Option<window::Colorspace>,
    #[serde(default = "Option::default")]
    pub columns: Option<u16>,
    #[serde(default = "Option::default")]
    pub rows: Option<u16>,
}

/// Platform-specific navigation config with optional fields for selective override
#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct PlatformNavigation {
    #[serde(default = "Option::default", deserialize_with = "navigation_mode")]
    pub mode: Option<navigation::NavigationMode>,
    #[serde(default = "Option::default", rename = "color-automation")]
    pub color_automation: Option<Vec<navigation::ColorAutomation>>,
    #[serde(default = "Option::default")]
    pub clickable: Option<bool>,
    #[serde(default = "Option::default", rename = "current-working-directory")]
    pub current_working_directory: Option<bool>,
    #[serde(default = "Option::default", rename = "use-terminal-title")]
    pub use_terminal_title: Option<bool>,
    #[serde(default = "Option::default", rename = "hide-if-single")]
    pub hide_if_single: Option<bool>,
    #[serde(default = "Option::default", rename = "vertical-tabs")]
    pub vertical_tabs: Option<bool>,
    #[serde(default = "Option::default", rename = "use-split")]
    pub use_split: Option<bool>,
    #[serde(default = "Option::default", rename = "open-config-with-split")]
    pub open_config_with_split: Option<bool>,
    #[serde(default = "Option::default", rename = "unfocused-split-opacity")]
    pub unfocused_split_opacity: Option<f32>,
    #[serde(default = "Option::default", rename = "max-tab-width")]
    pub max_tab_width: Option<f32>,
    #[serde(
        default = "Option::default",
        deserialize_with = "crate::config::colors::deserialize_to_arr_opt",
        rename = "unfocused-split-fill"
    )]
    pub unfocused_split_fill: Option<crate::config::colors::ColorArray>,
}

fn navigation_mode<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<navigation::NavigationMode>, D::Error> {
    unless_only_on_macos(deserializer, &["NativeTab", "nativetab"])
}

fn renderer_backend<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<renderer::Backend>, D::Error> {
    unless_only_on_macos(deserializer, &["Metal", "metal"])
}

/// Read a value of a `[platform.<system>]` table, where some values exist only
/// on macOS. A configuration shared between computers may name one, so other
/// systems ignore it instead of failing to load the whole file.
fn unless_only_on_macos<'de, D, T>(
    deserializer: D,
    only_on_macos: &[&str],
) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let name = String::deserialize(deserializer)?;
    if !cfg!(target_os = "macos") && only_on_macos.contains(&name.as_str()) {
        return Ok(None);
    }
    T::deserialize(name.into_deserializer()).map(Some)
}

/// Platform-specific renderer config with optional fields for selective override
#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct PlatformRenderer {
    #[serde(default = "Option::default", deserialize_with = "renderer_backend")]
    pub backend: Option<renderer::Backend>,
    #[serde(default = "Option::default", rename = "disable-unfocused-render")]
    pub disable_unfocused_render: Option<bool>,
    #[serde(default = "Option::default", rename = "disable-occluded-render")]
    pub disable_occluded_render: Option<bool>,
    #[cfg(feature = "wgpu")]
    #[serde(default = "Option::default", skip_serializing)]
    pub filters: Option<Vec<sugarloaf::Filter>>,
    #[serde(default = "Option::default")]
    pub strategy: Option<renderer::RendererStategy>,
}

#[cfg(test)]
mod macos_only_tests {
    use super::*;

    fn platform(content: &str) -> Result<Platform, toml::de::Error> {
        toml::from_str(content)
    }

    #[test]
    fn a_shared_file_may_name_what_only_macos_has() {
        let shared = platform(
            "[macos.renderer]\nbackend = \"Metal\"\n[macos.navigation]\nmode = \"NativeTab\"\n",
        )
        .unwrap();
        let macos = shared.macos.unwrap();
        let backend = macos.renderer.unwrap().backend;
        let mode = macos.navigation.unwrap().mode;
        #[cfg(target_os = "macos")]
        {
            assert_eq!(backend, Some(renderer::Backend::Metal));
            assert_eq!(mode, Some(navigation::NavigationMode::NativeTab));
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(backend, None);
            assert_eq!(mode, None);
        }
    }

    #[test]
    fn other_values_are_read_and_wrong_ones_still_fail() {
        let read = platform(
            "[linux.renderer]\nbackend = \"vulkan\"\n[linux.navigation]\nmode = \"Plain\"\n",
        )
        .unwrap();
        let linux = read.linux.unwrap();
        assert_eq!(
            linux.renderer.unwrap().backend,
            Some(renderer::Backend::Vulkan)
        );
        assert_eq!(
            linux.navigation.unwrap().mode,
            Some(navigation::NavigationMode::Plain)
        );
        for wrong in [
            "[linux.renderer]\nbackend = \"metall\"\n",
            "[linux.renderer]\nbackend = 1\n",
            "[macos.navigation]\nmode = \"Nothing\"\n",
        ] {
            assert!(platform(wrong).is_err(), "{wrong}");
        }
    }
}
