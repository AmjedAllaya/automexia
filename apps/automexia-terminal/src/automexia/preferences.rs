//! Versioned, application-owned persistence for runtime-editable preferences.
//!
//! The hand-edited `config.toml` remains the canonical configuration. This
//! small overlay stores only settings changed from the running UI, so a zoom
//! shortcut never rewrites comments or unrelated configuration keys.

use crate::automexia::package_customizations::{self, PackageOverride};
use crate::automexia::private_fs::{self, PrivateFsErrorCode, WriteLock};
use automexia_ui_model::information_bar::{
    preset_recipe, validate_recipe, validate_source_drafts, BarRecipe,
    BarSlotSourceDraft, InformationBarPreset,
};
use rio_backend::config::{
    presentation::{
        CloudTagLabel, CommandOutputAppearance, CommandSpacing, GitChangesMarker,
        HighlightAppearance, HighlightColors, HighlightStyle, KubernetesTagLabel,
        OpacityPercent, Rgba, TableAppearance, TagAppearance, TagColors, TagStyle,
        TimestampAppearance, WindowControlsAppearance,
    },
    theme::AppearanceTheme,
    Config,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, TryLockError},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::{Duration, Instant},
};

const SCHEMA_VERSION: u16 = 19;
pub const MAX_COLOR_FAVORITES: usize = 16;
pub const MAX_RECENT_COLORS: usize = 16;
const STATE_DIRECTORY: &str = "state";
const PRIMARY_FILE: &str = "user-preferences-v19.toml";
const VERSION18_PRIMARY_FILE: &str = "user-preferences-v18.toml";
const VERSION17_PRIMARY_FILE: &str = "user-preferences-v17.toml";
const VERSION16_PRIMARY_FILE: &str = "user-preferences-v16.toml";
const VERSION15_PRIMARY_FILE: &str = "user-preferences-v15.toml";
const VERSION14_PRIMARY_FILE: &str = "user-preferences-v14.toml";
const VERSION13_PRIMARY_FILE: &str = "user-preferences-v13.toml";
const VERSION12_PRIMARY_FILE: &str = "user-preferences-v12.toml";
const VERSION11_PRIMARY_FILE: &str = "user-preferences-v11.toml";
const VERSION10_PRIMARY_FILE: &str = "user-preferences-v10.toml";
const VERSION9_PRIMARY_FILE: &str = "user-preferences-v9.toml";
const VERSION8_PRIMARY_FILE: &str = "user-preferences-v8.toml";
const VERSION7_PRIMARY_FILE: &str = "user-preferences-v7.toml";
const VERSION6_PRIMARY_FILE: &str = "user-preferences-v6.toml";
const VERSION5_PRIMARY_FILE: &str = "user-preferences-v5.toml";
const VERSION4_PRIMARY_FILE: &str = "user-preferences-v4.toml";
const VERSION3_PRIMARY_FILE: &str = "user-preferences-v3.toml";
const PREDECESSOR_PRIMARY_FILE: &str = "user-preferences-v2.toml";
const LEGACY_PRIMARY_FILE: &str = "user-preferences-v1.toml";
const PREVIOUS_FILE: &str = "user-preferences-v19.previous.toml";
const VERSION18_PREVIOUS_FILE: &str = "user-preferences-v18.previous.toml";
const VERSION17_PREVIOUS_FILE: &str = "user-preferences-v17.previous.toml";
const VERSION16_PREVIOUS_FILE: &str = "user-preferences-v16.previous.toml";
const VERSION15_PREVIOUS_FILE: &str = "user-preferences-v15.previous.toml";
const VERSION14_PREVIOUS_FILE: &str = "user-preferences-v14.previous.toml";
const VERSION13_PREVIOUS_FILE: &str = "user-preferences-v13.previous.toml";
const VERSION12_PREVIOUS_FILE: &str = "user-preferences-v12.previous.toml";
const VERSION11_PREVIOUS_FILE: &str = "user-preferences-v11.previous.toml";
const VERSION10_PREVIOUS_FILE: &str = "user-preferences-v10.previous.toml";
const VERSION9_PREVIOUS_FILE: &str = "user-preferences-v9.previous.toml";
const VERSION8_PREVIOUS_FILE: &str = "user-preferences-v8.previous.toml";
const VERSION7_PREVIOUS_FILE: &str = "user-preferences-v7.previous.toml";
const VERSION6_PREVIOUS_FILE: &str = "user-preferences-v6.previous.toml";
const VERSION5_PREVIOUS_FILE: &str = "user-preferences-v5.previous.toml";
const VERSION4_PREVIOUS_FILE: &str = "user-preferences-v4.previous.toml";
const VERSION3_PREVIOUS_FILE: &str = "user-preferences-v3.previous.toml";
const PREDECESSOR_PREVIOUS_FILE: &str = "user-preferences-v2.previous.toml";
const LEGACY_PREVIOUS_FILE: &str = "user-preferences-v1.previous.toml";
const LOCK_FILE: &str = "user-preferences-v17.lock";
const STAGING_PREFIX: &str = ".user-preferences-";
pub const MAX_PREFERENCE_BYTES: usize = 16 * 1024;
pub const MAX_PACKAGE_PREFERENCE_BYTES: usize = 8 * 1024 * 1024;
const PACKAGE_PRIMARY_FILE: &str = "package-preferences-v1.toml";
const PACKAGE_PREVIOUS_FILE: &str = "package-preferences-v1.previous.toml";
pub const MAX_EXTENSION_FEATURE_OVERRIDES: usize = 64;
pub const MIN_FONT_POINTS: f32 = 6.0;
pub const MAX_FONT_POINTS: f32 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceErrorCode {
    Io,
    InvalidData,
    LinkRejected,
    NotRegularFile,
    PrivatePermissions,
    SourceTooLarge,
    SourceChanged,
    InvalidRoot,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreferenceError {
    code: PreferenceErrorCode,
}

impl PreferenceError {
    const fn new(code: PreferenceErrorCode) -> Self {
        Self { code }
    }

    fn io(_error: std::io::Error) -> Self {
        Self::new(PreferenceErrorCode::Io)
    }

    pub const fn code(self) -> PreferenceErrorCode {
        self.code
    }
}

impl From<crate::automexia::private_fs::PrivateFsError> for PreferenceError {
    fn from(error: crate::automexia::private_fs::PrivateFsError) -> Self {
        let code = match error.code() {
            PrivateFsErrorCode::Io => PreferenceErrorCode::Io,
            PrivateFsErrorCode::LinkRejected => PreferenceErrorCode::LinkRejected,
            PrivateFsErrorCode::NotDirectory | PrivateFsErrorCode::InvalidRoot => {
                PreferenceErrorCode::InvalidRoot
            }
            PrivateFsErrorCode::NotRegularFile => PreferenceErrorCode::NotRegularFile,
            PrivateFsErrorCode::PrivatePermissions => {
                PreferenceErrorCode::PrivatePermissions
            }
            PrivateFsErrorCode::SourceTooLarge => PreferenceErrorCode::SourceTooLarge,
            PrivateFsErrorCode::SourceChanged => PreferenceErrorCode::SourceChanged,
        };
        Self::new(code)
    }
}

/// Optional runtime choices; omitted fields inherit the hand-edited config.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct PresentationPreferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_tables: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_highlighting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_output_highlighting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kubernetes_highlighting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_timestamps: Option<bool>,
}

impl PresentationPreferences {
    fn is_empty(&self) -> bool {
        self.inline_tables.is_none()
            && self.output_highlighting.is_none()
            && self.command_output_highlighting.is_none()
            && self.kubernetes_highlighting.is_none()
            && self.command_timestamps.is_none()
    }

    fn apply_to(&self, base: &mut rio_backend::config::presentation::Presentation) {
        if let Some(value) = self.inline_tables {
            base.inline_tables = value;
        }
        if let Some(value) = self.output_highlighting {
            base.output_highlighting = value;
        }
        if let Some(value) = self.command_output_highlighting {
            base.command_output_highlighting = value;
        }
        if let Some(value) = self.kubernetes_highlighting {
            base.kubernetes_highlighting = value;
        }
        if let Some(value) = self.command_timestamps {
            base.command_timestamps = value;
        }
    }
}

/// Freeze the v2-v4 contract; older version labels cannot admit v5 switches.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct LegacyPresentationPreferences {
    inline_tables: Option<bool>,
    output_highlighting: Option<bool>,
    command_timestamps: Option<bool>,
}

impl From<LegacyPresentationPreferences> for PresentationPreferences {
    fn from(legacy: LegacyPresentationPreferences) -> Self {
        Self {
            inline_tables: legacy.inline_tables,
            output_highlighting: legacy.output_highlighting,
            kubernetes_highlighting: legacy.output_highlighting,
            command_timestamps: legacy.command_timestamps,
            command_output_highlighting: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct CommandOutputAppearancePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub neutral: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pulse: Option<bool>,
}

impl CommandOutputAppearancePreferences {
    fn is_empty(&self) -> bool {
        self.success.is_none()
            && self.failure.is_none()
            && self.neutral.is_none()
            && self.pulse.is_none()
    }

    fn apply_to(&self, base: &mut CommandOutputAppearance) {
        if let Some(value) = self.success {
            base.success = Some(value);
        }
        if let Some(value) = self.failure {
            base.failure = Some(value);
        }
        if let Some(value) = self.neutral {
            base.neutral = Some(value);
        }
        if let Some(value) = self.pulse {
            base.pulse = value;
        }
    }
}

/// Optional fixed appearance choices; omitted fields inherit configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct TagAppearancePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<TagStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<OpacityPercent>,
    #[serde(skip_serializing_if = "TagColors::is_empty")]
    pub colors: TagColors,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kubernetes_label: Option<KubernetesTagLabel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud_label: Option<CloudTagLabel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_changes: Option<GitChangesMarker>,
}

impl TagAppearancePreferences {
    fn is_empty(&self) -> bool {
        self.enabled.is_none()
            && self.style.is_none()
            && self.opacity.is_none()
            && self.colors.is_empty()
            && self.kubernetes_label.is_none()
            && self.cloud_label.is_none()
            && self.git_changes.is_none()
    }

    fn apply_to(&self, base: &mut TagAppearance) {
        if let Some(enabled) = self.enabled {
            base.enabled = enabled;
        }
        if let Some(style) = self.style {
            base.style = style;
        }
        if let Some(opacity) = self.opacity {
            base.opacity = opacity;
        }
        if let Some(label) = self.kubernetes_label {
            base.kubernetes_label = label;
        }
        if let Some(label) = self.cloud_label {
            base.cloud_label = label;
        }
        if let Some(marker) = self.git_changes {
            base.git_changes = marker;
        }
        self.colors.overlay(&mut base.colors);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct HighlightAppearancePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<HighlightStyle>,
    #[serde(skip_serializing_if = "HighlightColors::is_empty")]
    pub colors: HighlightColors,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_background: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning_background: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success_background: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info_background: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debug_background: Option<Rgba>,
}

impl HighlightAppearancePreferences {
    fn is_empty(&self) -> bool {
        self.style.is_none()
            && self.colors.is_empty()
            && self.error_background.is_none()
            && self.warning_background.is_none()
            && self.success_background.is_none()
            && self.info_background.is_none()
            && self.debug_background.is_none()
    }

    fn apply_to(&self, base: &mut HighlightAppearance) {
        if let Some(style) = self.style {
            base.style = style;
        }
        self.colors.overlay(&mut base.colors);
        if let Some(color) = self.error_background {
            base.error_background = Some(color);
        }
        if let Some(color) = self.warning_background {
            base.warning_background = Some(color);
        }
        if let Some(color) = self.success_background {
            base.success_background = Some(color);
        }
        if let Some(color) = self.info_background {
            base.info_background = Some(color);
        }
        if let Some(color) = self.debug_background {
            base.debug_background = Some(color);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct InformationBarPreferences {
    #[serde(
        skip_serializing_if = "automexia_ui_model::information_bar::TagStyles::is_empty"
    )]
    pub styles: automexia_ui_model::information_bar::TagStyles,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<InformationBarPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_recipe: Option<BarRecipe>,
    #[serde(skip_serializing_if = "is_false")]
    pub use_custom: bool,
    /// Inactive source selections, keyed by stable slot ID. Older v4
    /// snapshots omit this field and load with an empty draft map.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub source_drafts: BTreeMap<String, BarSlotSourceDraft>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl InformationBarPreferences {
    fn is_empty(&self) -> bool {
        self.styles.is_empty()
            && self.preset.is_none()
            && self.custom_recipe.is_none()
            && !self.use_custom
            && self.source_drafts.is_empty()
    }

    fn is_valid(&self) -> bool {
        self.styles.valid()
            && (!self.use_custom || self.custom_recipe.is_some())
            && self
                .custom_recipe
                .as_ref()
                .is_none_or(|recipe| validate_recipe(recipe).is_ok())
            && validate_source_drafts(&self.source_drafts).is_ok()
    }

    pub fn recipe(&self) -> BarRecipe {
        let mut recipe = self
            .custom_recipe
            .as_ref()
            .filter(|_| self.use_custom)
            .cloned()
            .unwrap_or_else(|| preset_recipe(self.preset.unwrap_or_default()));
        recipe.styles = self.styles.clone();
        recipe
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct VisualPreferences {
    #[serde(
        skip_serializing_if = "super::interface_preferences::InterfacePreferences::is_empty"
    )]
    pub interface: super::interface_preferences::InterfacePreferences,
    #[serde(skip_serializing_if = "WindowControlsAppearance::is_empty")]
    pub window_controls: WindowControlsAppearance,
    #[serde(skip_serializing_if = "TimestampAppearance::is_empty")]
    pub timestamps: TimestampAppearance,
    #[serde(skip_serializing_if = "TableAppearance::is_empty")]
    pub tables: TableAppearance,
    #[serde(skip_serializing_if = "TagAppearancePreferences::is_empty")]
    pub tags: TagAppearancePreferences,
    #[serde(skip_serializing_if = "HighlightAppearancePreferences::is_empty")]
    pub highlight: HighlightAppearancePreferences,
    #[serde(skip_serializing_if = "CommandOutputAppearancePreferences::is_empty")]
    pub command_output: CommandOutputAppearancePreferences,
    #[serde(skip_serializing_if = "HighlightAppearancePreferences::is_empty")]
    pub kubernetes: HighlightAppearancePreferences,
    #[serde(skip_serializing_if = "InformationBarPreferences::is_empty")]
    pub information_bar: InformationBarPreferences,
    #[serde(skip_serializing_if = "CommandSpacing::is_empty")]
    pub spacing: CommandSpacing,
}

impl VisualPreferences {
    fn is_empty(&self) -> bool {
        self.interface.is_empty()
            && self.window_controls.is_empty()
            && self.timestamps.is_empty()
            && self.tables.is_empty()
            && self.tags.is_empty()
            && self.highlight.is_empty()
            && self.command_output.is_empty()
            && self.kubernetes.is_empty()
            && self.information_bar.is_empty()
            && self.spacing.is_empty()
    }

    fn apply_to(&self, base: &mut rio_backend::config::presentation::Presentation) {
        self.interface.appearance.overlay(&mut base.interface);
        self.window_controls.overlay(&mut base.window_controls);
        self.tables.overlay(&mut base.tables);
        self.spacing.overlay(&mut base.spacing);
        self.timestamps.overlay(&mut base.timestamps);
        self.tags.apply_to(&mut base.tags);
        self.highlight.apply_to(&mut base.highlight);
        self.command_output.apply_to(&mut base.command_output);
        self.kubernetes.apply_to(&mut base.kubernetes);
    }
}

/// Desired feature state only; installation and authority remain runtime-owned.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionFeaturePreference {
    pub id: String,
    pub enabled: bool,
}

fn validate_extension_id(id: &str) -> Result<(), PreferenceError> {
    use automexia_ui_model::settings::{SettingId, MAX_ID_BYTES};
    if id.len() > MAX_ID_BYTES
        || SettingId::new(id).is_err()
        || !crate::automexia::settings_extensions::is_known_boolean_feature(id)
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

fn validate_extension_features(
    records: &[ExtensionFeaturePreference],
) -> Result<(), PreferenceError> {
    if records.len() > MAX_EXTENSION_FEATURE_OVERRIDES {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    let mut seen = std::collections::HashSet::with_capacity(records.len());
    for record in records {
        validate_extension_id(&record.id)?;
        if !seen.insert(record.id.as_str()) {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserPreferences {
    pub general: super::general_preferences::GeneralPreferences,
    /// Bounded reusable swatches; never part of terminal configuration.
    pub color_favorites: Vec<[u8; 4]>,
    /// Colors applied lately, newest first; kept apart from saved ones.
    pub recent_colors: Vec<[u8; 4]>,
    pub theme_selection: Option<super::theme_gallery::ThemeSelection>,
    pub fonts: super::font_preferences::FontPreferences,
    pub font_size: Option<f32>,
    pub appearance_theme: Option<AppearanceTheme>,
    pub shortcuts: Vec<rio_backend::config::bindings::UiShortcut>,
    pub presentation: PresentationPreferences,
    pub visual: VisualPreferences,
    pub extension_features: Vec<ExtensionFeaturePreference>,
    pub package_overrides: Vec<PackageOverride>,
}

impl UserPreferences {
    pub fn remember_color(&mut self, color: [u8; 4]) {
        self.color_favorites.retain(|item| *item != color);
        self.color_favorites.insert(0, color);
        self.color_favorites.truncate(MAX_COLOR_FAVORITES);
    }

    /// Returns whether the recent list changed.
    pub fn remember_recent_color(&mut self, color: [u8; 4]) -> bool {
        if self.recent_colors.first() == Some(&color) {
            return false;
        }
        self.recent_colors.retain(|item| *item != color);
        self.recent_colors.insert(0, color);
        self.recent_colors.truncate(MAX_RECENT_COLORS);
        true
    }

    pub fn forget_color(&mut self, color: [u8; 4]) {
        self.color_favorites.retain(|item| *item != color);
    }

    pub fn apply_to(&self, base: &Config) -> Config {
        let mut effective = base.clone();
        self.general.apply_to(&mut effective);
        if let Some(selection) = &self.theme_selection {
            effective.colors = selection.theme.colors;
            effective.adaptive_colors = None;
            effective.force_theme = Some(selection.theme.appearance());
        }
        self.fonts.apply_to(&mut effective);
        effective.fonts.ui_families = self.visual.information_bar.styles.families();
        if let Some(font_size) = self.font_size {
            effective.fonts.size = font_size;
        }
        if let Some(theme) = self
            .appearance_theme
            .filter(|_| self.theme_selection.is_none())
        {
            effective.force_theme = Some(theme);
        }
        self.presentation.apply_to(&mut effective.presentation);
        self.visual.apply_to(&mut effective.presentation);
        self.visual.interface.apply_to(&mut effective);
        effective.bindings.ui_shortcuts = self.shortcuts.clone();
        effective
    }

    /// This lookup never implies that an extension is installed or authorized.
    pub fn extension_feature_enabled(&self, id: &str) -> Option<bool> {
        if !crate::automexia::settings_extensions::is_known_boolean_feature(id) {
            return None;
        }
        self.extension_features
            .iter()
            .find(|record| record.id == id)
            .map(|record| record.enabled)
    }

    pub fn set_extension_feature_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<(), PreferenceError> {
        self.validate()?;
        validate_extension_id(id)?;
        if let Some(record) = self
            .extension_features
            .iter_mut()
            .find(|record| record.id == id)
        {
            record.enabled = enabled;
        } else {
            if self.extension_features.len() == MAX_EXTENSION_FEATURE_OVERRIDES {
                return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
            }
            self.extension_features.push(ExtensionFeaturePreference {
                id: id.to_owned(),
                enabled,
            });
        }
        Ok(())
    }

    pub fn reset_extension_feature(&mut self, id: &str) -> Result<(), PreferenceError> {
        self.validate()?;
        validate_extension_id(id)?;
        self.extension_features.retain(|record| record.id != id);
        Ok(())
    }

    fn validate(&self) -> Result<(), PreferenceError> {
        if !self.general.is_valid() {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        for (colors, limit) in [
            (&self.color_favorites, MAX_COLOR_FAVORITES),
            (&self.recent_colors, MAX_RECENT_COLORS),
        ] {
            if colors.len() > limit
                || colors
                    .iter()
                    .enumerate()
                    .any(|(index, color)| colors[..index].contains(color))
            {
                return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
            }
        }
        validate_extension_features(&self.extension_features)?;
        if self
            .theme_selection
            .as_ref()
            .is_some_and(|selection| !selection.is_valid())
            || !self.fonts.is_valid()
        {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        if !self.visual.information_bar.is_valid() {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        if !package_customizations::validate_overrides(&self.package_overrides) {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        crate::automexia::shortcut_preferences::validate_records(&self.shortcuts)
            .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
        if self.font_size.is_some_and(|value| {
            !value.is_finite() || !(MIN_FONT_POINTS..=MAX_FONT_POINTS).contains(&value)
        }) {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredPreferences {
    #[serde(
        default,
        skip_serializing_if = "super::general_preferences::GeneralPreferences::is_empty"
    )]
    general: super::general_preferences::GeneralPreferences,
    #[serde(
        default,
        rename = "color-favorites",
        skip_serializing_if = "Vec::is_empty"
    )]
    color_favorites: Vec<[u8; 4]>,
    #[serde(
        default,
        rename = "recent-colors",
        skip_serializing_if = "Vec::is_empty"
    )]
    recent_colors: Vec<[u8; 4]>,
    #[serde(
        default,
        rename = "theme-selection",
        skip_serializing_if = "Option::is_none"
    )]
    theme_selection: Option<super::theme_gallery::ThemeSelection>,
    #[serde(
        default,
        skip_serializing_if = "super::font_preferences::FontPreferences::is_empty"
    )]
    fonts: super::font_preferences::FontPreferences,
    #[serde(rename = "schema-version")]
    schema_version: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shortcuts: Vec<rio_backend::config::bindings::UiShortcut>,
    #[serde(default, rename = "font-size", skip_serializing_if = "Option::is_none")]
    font_size: Option<f32>,
    #[serde(
        default,
        rename = "appearance-theme",
        skip_serializing_if = "Option::is_none"
    )]
    appearance_theme: Option<AppearanceTheme>,
    #[serde(default, skip_serializing_if = "PresentationPreferences::is_empty")]
    presentation: PresentationPreferences,
    #[serde(default, skip_serializing_if = "VisualPreferences::is_empty")]
    visual: VisualPreferences,
    #[serde(
        default,
        rename = "extension-features",
        skip_serializing_if = "Vec::is_empty"
    )]
    extension_features: Vec<ExtensionFeaturePreference>,
}

/// Preserve v4's exact fields as a read-only rollback format.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Version4VisualPreferences {
    tags: TagAppearancePreferences,
    highlight: HighlightAppearancePreferences,
    information_bar: InformationBarPreferences,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Version4Preferences {
    #[serde(rename = "schema-version")]
    schema_version: u16,
    #[serde(default)]
    shortcuts: Vec<rio_backend::config::bindings::UiShortcut>,
    #[serde(default, rename = "font-size")]
    font_size: Option<f32>,
    #[serde(default, rename = "appearance-theme")]
    appearance_theme: Option<AppearanceTheme>,
    #[serde(default)]
    presentation: LegacyPresentationPreferences,
    #[serde(default)]
    visual: Version4VisualPreferences,
    #[serde(default, rename = "extension-features")]
    extension_features: Vec<ExtensionFeaturePreference>,
}

/// Version 3 deliberately excludes information-bar recipes from its visual
/// overlay, so a v3 file cannot silently acquire a v4 presentation contract.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Version3VisualPreferences {
    tags: TagAppearancePreferences,
    highlight: HighlightAppearancePreferences,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Version3Preferences {
    #[serde(rename = "schema-version")]
    schema_version: u16,
    #[serde(default)]
    shortcuts: Vec<rio_backend::config::bindings::UiShortcut>,
    #[serde(default, rename = "font-size")]
    font_size: Option<f32>,
    #[serde(default, rename = "appearance-theme")]
    appearance_theme: Option<AppearanceTheme>,
    #[serde(default)]
    presentation: LegacyPresentationPreferences,
    #[serde(default)]
    visual: Version3VisualPreferences,
    #[serde(default, rename = "extension-features")]
    extension_features: Vec<ExtensionFeaturePreference>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredPackagePreferences {
    #[serde(rename = "schema-version")]
    schema_version: u16,
    #[serde(default)]
    overrides: Vec<PackageOverride>,
}

/// Strict version 2 cannot accept version-3 visual fields.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Version2Preferences {
    #[serde(rename = "schema-version")]
    schema_version: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shortcuts: Vec<rio_backend::config::bindings::UiShortcut>,
    #[serde(default, rename = "font-size", skip_serializing_if = "Option::is_none")]
    font_size: Option<f32>,
    #[serde(
        default,
        rename = "appearance-theme",
        skip_serializing_if = "Option::is_none"
    )]
    appearance_theme: Option<AppearanceTheme>,
    #[serde(default)]
    presentation: LegacyPresentationPreferences,
    #[serde(
        default,
        rename = "extension-features",
        skip_serializing_if = "Vec::is_empty"
    )]
    extension_features: Vec<ExtensionFeaturePreference>,
}

/// The version-1 codec deliberately cannot accept later fields.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyPreferences {
    #[serde(rename = "schema-version")]
    schema_version: u16,
    #[serde(default)]
    shortcuts: Vec<rio_backend::config::bindings::UiShortcut>,
    #[serde(default, rename = "font-size")]
    font_size: Option<f32>,
    #[serde(default, rename = "appearance-theme")]
    appearance_theme: Option<AppearanceTheme>,
}

impl TryFrom<StoredPreferences> for UserPreferences {
    type Error = PreferenceError;

    fn try_from(stored: StoredPreferences) -> Result<Self, Self::Error> {
        if stored.schema_version != SCHEMA_VERSION {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        let preferences = Self {
            general: stored.general,
            color_favorites: stored.color_favorites,
            recent_colors: stored.recent_colors,
            theme_selection: stored.theme_selection,
            fonts: stored.fonts,
            font_size: stored.font_size,
            appearance_theme: stored.appearance_theme,
            shortcuts: stored.shortcuts,
            presentation: stored.presentation,
            visual: stored.visual,
            extension_features: stored.extension_features,
            package_overrides: Vec::new(),
        };
        preferences.validate()?;
        Ok(preferences)
    }
}

impl TryFrom<Version4Preferences> for UserPreferences {
    type Error = PreferenceError;

    fn try_from(stored: Version4Preferences) -> Result<Self, Self::Error> {
        if stored.schema_version != 4
            || stored
                .visual
                .information_bar
                .custom_recipe
                .as_ref()
                .is_some_and(|recipe| !recipe.visual.is_legacy())
        {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        let preferences = Self {
            general: Default::default(),
            color_favorites: Vec::new(),
            recent_colors: Vec::new(),
            theme_selection: None,
            fonts: Default::default(),
            font_size: stored.font_size,
            appearance_theme: stored.appearance_theme,
            shortcuts: stored.shortcuts,
            presentation: stored.presentation.into(),
            visual: VisualPreferences {
                interface: Default::default(),
                window_controls: WindowControlsAppearance::default(),
                timestamps: TimestampAppearance::default(),
                tables: TableAppearance::default(),
                tags: stored.visual.tags,
                highlight: stored.visual.highlight,
                kubernetes: stored.visual.highlight,
                information_bar: stored.visual.information_bar,
                command_output: CommandOutputAppearancePreferences::default(),
                spacing: CommandSpacing::default(),
            },
            extension_features: stored.extension_features,
            package_overrides: Vec::new(),
        };
        preferences.validate()?;
        Ok(preferences)
    }
}

impl TryFrom<Version3Preferences> for UserPreferences {
    type Error = PreferenceError;

    fn try_from(stored: Version3Preferences) -> Result<Self, Self::Error> {
        if stored.schema_version != 3 {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        let preferences = Self {
            general: Default::default(),
            color_favorites: Vec::new(),
            recent_colors: Vec::new(),
            theme_selection: None,
            fonts: Default::default(),
            font_size: stored.font_size,
            appearance_theme: stored.appearance_theme,
            shortcuts: stored.shortcuts,
            presentation: stored.presentation.into(),
            visual: VisualPreferences {
                tags: stored.visual.tags,
                highlight: stored.visual.highlight,
                kubernetes: stored.visual.highlight,
                ..VisualPreferences::default()
            },
            extension_features: stored.extension_features,
            package_overrides: Vec::new(),
        };
        preferences.validate()?;
        Ok(preferences)
    }
}

impl TryFrom<Version2Preferences> for UserPreferences {
    type Error = PreferenceError;

    fn try_from(stored: Version2Preferences) -> Result<Self, Self::Error> {
        if stored.schema_version != 2 {
            return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
        }
        let preferences = Self {
            general: Default::default(),
            color_favorites: Vec::new(),
            recent_colors: Vec::new(),
            theme_selection: None,
            fonts: Default::default(),
            font_size: stored.font_size,
            appearance_theme: stored.appearance_theme,
            shortcuts: stored.shortcuts,
            presentation: stored.presentation.into(),
            visual: VisualPreferences::default(),
            extension_features: stored.extension_features,
            package_overrides: Vec::new(),
        };
        preferences.validate()?;
        Ok(preferences)
    }
}

impl From<&UserPreferences> for StoredPreferences {
    fn from(preferences: &UserPreferences) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            general: preferences.general.clone(),
            color_favorites: preferences.color_favorites.clone(),
            recent_colors: preferences.recent_colors.clone(),
            theme_selection: preferences.theme_selection.clone(),
            fonts: preferences.fonts.clone(),
            shortcuts: preferences.shortcuts.clone(),
            font_size: preferences.font_size,
            appearance_theme: preferences.appearance_theme,
            presentation: preferences.presentation.clone(),
            visual: preferences.visual.clone(),
            extension_features: preferences.extension_features.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceSource {
    Defaults,
    Primary,
    Previous,
    Version18,
    Version18Previous,
    Version17,
    Version17Previous,
    Version16,
    Version16Previous,
    Version15,
    Version15Previous,
    Version14,
    Version14Previous,
    Version13,
    Version13Previous,
    Version12,
    Version12Previous,
    Version11,
    Version11Previous,
    Version10,
    Version10Previous,
    Version9,
    Version9Previous,
    Version8,
    Version8Previous,
    Version7,
    Version7Previous,
    Version6,
    Version6Previous,
    Version5,
    Version5Previous,
    Version4,
    Version4Previous,
    Version3,
    Version3Previous,
    Version2,
    Version2Previous,
    Legacy,
    LegacyPrevious,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadOutcome {
    pub preferences: UserPreferences,
    pub source: PreferenceSource,
    pub warning: Option<PreferenceErrorCode>,
}

pub fn load() -> LoadOutcome {
    load_from_root(&rio_backend::config::config_dir_path())
}

pub fn writer() -> PreferenceWriter {
    PreferenceWriter::new(rio_backend::config::config_dir_path())
}

fn state_root(root: &Path) -> PathBuf {
    root.join(STATE_DIRECTORY)
}

fn primary_path(root: &Path) -> PathBuf {
    state_root(root).join(PRIMARY_FILE)
}

fn previous_path(root: &Path) -> PathBuf {
    state_root(root).join(PREVIOUS_FILE)
}

fn lock_path(root: &Path) -> PathBuf {
    state_root(root).join(LOCK_FILE)
}

fn parse_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let stored: StoredPreferences = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    stored.try_into()
}

fn read_snapshot(path: &Path) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| bytes.map(|bytes| parse_snapshot(&bytes)).transpose())
}

fn read_version4_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| {
                    let text = std::str::from_utf8(&bytes).map_err(|_| {
                        PreferenceError::new(PreferenceErrorCode::InvalidData)
                    })?;
                    reject_tag_styles_predecessor(text)?;
                    let stored: Version4Preferences =
                        toml::from_str(text).map_err(|_| {
                            PreferenceError::new(PreferenceErrorCode::InvalidData)
                        })?;
                    stored.try_into()
                })
                .transpose()
        })
}

fn reject_color_favorites_predecessor(
    value: &toml::Value,
) -> Result<(), PreferenceError> {
    reject_interface_predecessor(value)?;
    if value.get("color-favorites").is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

fn reject_interface_predecessor(value: &toml::Value) -> Result<(), PreferenceError> {
    if value
        .get("visual")
        .and_then(|v| v.get("interface"))
        .is_some()
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

/// Reject fields added after version 15: `general` (version 16), the table
/// layout options (version 17), command spacing (version 18) and recent colors
/// (version 19). Every older schema shares this guard.
fn reject_general_predecessor(bytes: &[u8]) -> Result<(), PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if value.get("general").is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    reject_table_layout_predecessor(&value)
}

/// Recent colors arrived in version 19; no older file may carry them.
fn reject_recent_colors_predecessor(value: &toml::Value) -> Result<(), PreferenceError> {
    if value.get("recent-colors").is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

/// Version 17 predates command spacing, so a v17 file that carries it is not a
/// v17 file and must not be read as one.
fn reject_spacing_predecessor(value: &toml::Value) -> Result<(), PreferenceError> {
    reject_recent_colors_predecessor(value)?;
    if value
        .get("visual")
        .and_then(|visual| visual.get("spacing"))
        .is_some()
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

/// Version 16 predates the table layout options, so a v16 file that carries
/// them is not a v16 file and must not be read as one.
fn reject_table_layout_predecessor(value: &toml::Value) -> Result<(), PreferenceError> {
    reject_spacing_predecessor(value)?;
    if value
        .get("visual")
        .and_then(|visual| visual.get("tables"))
        .is_some_and(|tables| {
            tables.get("overflow").is_some() || tables.get("semantic-colors").is_some()
        })
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

fn parse_version18_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_recent_colors_predecessor(&value)?;
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 18 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version18_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version18_snapshot(&bytes))
                .transpose()
        })
}

fn parse_version17_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_spacing_predecessor(&value)?;
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 17 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version17_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version17_snapshot(&bytes))
                .transpose()
        })
}

fn parse_version16_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_table_layout_predecessor(&value)?;
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 16 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version16_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version16_snapshot(&bytes))
                .transpose()
        })
}

fn parse_version15_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let mut stored: StoredPreferences = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 15 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}
fn read_version15_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version15_snapshot(&bytes))
                .transpose()
        })
}

fn parse_version14_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let mut stored: StoredPreferences = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 14 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}
fn read_version14_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version14_snapshot(&bytes))
                .transpose()
        })
}
fn reject_tag_styles_predecessor(text: &str) -> Result<(), PreferenceError> {
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if value
        .get("visual")
        .and_then(|v| v.get("information-bar"))
        .and_then(|v| v.get("styles"))
        .is_some()
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

fn parse_version13_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if value
        .get("visual")
        .and_then(|v| v.get("interface"))
        .and_then(|v| v.get("appearance"))
        .and_then(|v| v.get("header"))
        .and_then(|v| v.get("height"))
        .is_some()
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 13 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version13_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version13_snapshot(&bytes))
                .transpose()
        })
}

fn parse_version12_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_interface_predecessor(&value)?;
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 12 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version12_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version12_snapshot(&bytes))
                .transpose()
        })
}

fn parse_version11_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_interface_predecessor(&value)?;
    reject_color_favorites_predecessor(&value)?;
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 11 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version11_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version11_snapshot(&bytes))
                .transpose()
        })
}

fn reject_window_controls_predecessor(
    value: &toml::Value,
) -> Result<(), PreferenceError> {
    reject_color_favorites_predecessor(value)?;
    if value
        .get("visual")
        .and_then(|v| v.get("window-controls"))
        .is_some()
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(())
}

fn parse_version10_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_window_controls_predecessor(&value)?;
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 10 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}
fn read_version10_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version10_snapshot(&bytes))
                .transpose()
        })
}

/// v9 is a read-only rollback format and cannot admit new theme state.
fn parse_version9_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_window_controls_predecessor(&value)?;
    if value.get("theme-selection").is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 9 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}
fn read_version9_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version9_snapshot(&bytes))
                .transpose()
        })
}

/// v8 is a strict read-only rollback format; even an empty new section is rejected.
fn parse_version8_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_window_controls_predecessor(&value)?;
    if value.get("fonts").is_some() || value.get("theme-selection").is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    let mut stored: StoredPreferences = value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 8 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}
fn read_version8_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version8_snapshot(&bytes))
                .transpose()
        })
}

/// Keep timestamp fields out of all predecessor schemas, including empty tables.
fn parse_pre_timestamp_snapshot(bytes: &[u8]) -> Result<toml::Value, PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_tag_styles_predecessor(text)?;
    let value: toml::Value = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    reject_window_controls_predecessor(&value)?;
    if value.get("fonts").is_some() || value.get("theme-selection").is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    if value
        .get("visual")
        .and_then(|v| v.get("timestamps"))
        .is_some()
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(value)
}

fn parse_version7_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let mut stored: StoredPreferences =
        parse_pre_timestamp_snapshot(bytes)?
            .try_into()
            .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 7 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version7_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version7_snapshot(&bytes))
                .transpose()
        })
}

/// Keep additive table fields out of older schemas, including empty tables.
fn parse_pre_table_snapshot(bytes: &[u8]) -> Result<StoredPreferences, PreferenceError> {
    let value = parse_pre_timestamp_snapshot(bytes)?;
    if value.get("visual").and_then(|v| v.get("tables")).is_some() {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    value
        .try_into()
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))
}

fn parse_version6_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let mut stored = parse_pre_table_snapshot(bytes)?;
    if stored.schema_version != 6 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version6_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version6_snapshot(&bytes))
                .transpose()
        })
}

/// Version 5 must never admit the v6 shape choices or v7 table appearance.
fn parse_version5_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    reject_general_predecessor(bytes)?;
    let mut stored = parse_pre_table_snapshot(bytes)?;
    if stored.schema_version != 5
        || stored
            .visual
            .information_bar
            .custom_recipe
            .as_ref()
            .is_some_and(|recipe| !recipe.visual.is_legacy())
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    stored.schema_version = SCHEMA_VERSION;
    stored.try_into()
}

fn read_version5_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version5_snapshot(&bytes))
                .transpose()
        })
}

fn read_version3_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| {
                    let text = std::str::from_utf8(&bytes).map_err(|_| {
                        PreferenceError::new(PreferenceErrorCode::InvalidData)
                    })?;
                    let stored: Version3Preferences =
                        toml::from_str(text).map_err(|_| {
                            PreferenceError::new(PreferenceErrorCode::InvalidData)
                        })?;
                    stored.try_into()
                })
                .transpose()
        })
}

fn parse_version2_snapshot(bytes: &[u8]) -> Result<UserPreferences, PreferenceError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let stored: Version2Preferences = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    stored.try_into()
}

fn read_version2_snapshot(
    path: &Path,
) -> Result<Option<UserPreferences>, PreferenceError> {
    private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)
        .map_err(Into::into)
        .and_then(|bytes| {
            bytes
                .map(|bytes| parse_version2_snapshot(&bytes))
                .transpose()
        })
}

fn read_legacy_snapshot(path: &Path) -> Result<Option<UserPreferences>, PreferenceError> {
    let Some(bytes) = private_fs::read_bounded_regular(path, MAX_PREFERENCE_BYTES)?
    else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let stored: LegacyPreferences = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 1 {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    let preferences = UserPreferences {
        font_size: stored.font_size,
        appearance_theme: stored.appearance_theme,
        shortcuts: stored.shortcuts,
        ..UserPreferences::default()
    };
    preferences.validate()?;
    Ok(Some(preferences))
}

/// None means both files were absent, which is the only migration entry point.
fn load_pair(
    primary: &Path,
    previous: &Path,
    read: fn(&Path) -> Result<Option<UserPreferences>, PreferenceError>,
    primary_source: PreferenceSource,
    previous_source: PreferenceSource,
) -> Option<LoadOutcome> {
    let warning = match read(primary) {
        Ok(Some(preferences)) => {
            return Some(LoadOutcome {
                preferences,
                source: primary_source,
                warning: None,
            })
        }
        Ok(None) => None,
        Err(error) => Some(error.code()),
    };
    match read(previous) {
        Ok(Some(preferences)) => Some(LoadOutcome {
            preferences,
            source: previous_source,
            warning: warning.or(Some(PreferenceErrorCode::InvalidData)),
        }),
        Ok(None) => warning.map(|warning| LoadOutcome {
            preferences: UserPreferences::default(),
            source: PreferenceSource::Defaults,
            warning: Some(warning),
        }),
        Err(error) => Some(LoadOutcome {
            preferences: UserPreferences::default(),
            source: PreferenceSource::Defaults,
            warning: warning.or(Some(error.code())),
        }),
    }
}

pub fn load_from_root(root: &Path) -> LoadOutcome {
    match fs::symlink_metadata(state_root(root)) {
        Ok(_) => {
            if let Err(error) =
                private_fs::validate_private_child_directory(&state_root(root))
            {
                return LoadOutcome {
                    preferences: UserPreferences::default(),
                    source: PreferenceSource::Defaults,
                    warning: Some(PreferenceError::from(error).code()),
                };
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return LoadOutcome {
                preferences: UserPreferences::default(),
                source: PreferenceSource::Defaults,
                warning: Some(PreferenceError::io(error).code()),
            };
        }
    }
    let mut outcome = load_pair(
        &primary_path(root),
        &previous_path(root),
        read_snapshot,
        PreferenceSource::Primary,
        PreferenceSource::Previous,
    )
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION18_PRIMARY_FILE),
            &state_root(root).join(VERSION18_PREVIOUS_FILE),
            read_version18_snapshot,
            PreferenceSource::Version18,
            PreferenceSource::Version18Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION17_PRIMARY_FILE),
            &state_root(root).join(VERSION17_PREVIOUS_FILE),
            read_version17_snapshot,
            PreferenceSource::Version17,
            PreferenceSource::Version17Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION16_PRIMARY_FILE),
            &state_root(root).join(VERSION16_PREVIOUS_FILE),
            read_version16_snapshot,
            PreferenceSource::Version16,
            PreferenceSource::Version16Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION15_PRIMARY_FILE),
            &state_root(root).join(VERSION15_PREVIOUS_FILE),
            read_version15_snapshot,
            PreferenceSource::Version15,
            PreferenceSource::Version15Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION14_PRIMARY_FILE),
            &state_root(root).join(VERSION14_PREVIOUS_FILE),
            read_version14_snapshot,
            PreferenceSource::Version14,
            PreferenceSource::Version14Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION13_PRIMARY_FILE),
            &state_root(root).join(VERSION13_PREVIOUS_FILE),
            read_version13_snapshot,
            PreferenceSource::Version13,
            PreferenceSource::Version13Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION12_PRIMARY_FILE),
            &state_root(root).join(VERSION12_PREVIOUS_FILE),
            read_version12_snapshot,
            PreferenceSource::Version12,
            PreferenceSource::Version12Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION11_PRIMARY_FILE),
            &state_root(root).join(VERSION11_PREVIOUS_FILE),
            read_version11_snapshot,
            PreferenceSource::Version11,
            PreferenceSource::Version11Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION10_PRIMARY_FILE),
            &state_root(root).join(VERSION10_PREVIOUS_FILE),
            read_version10_snapshot,
            PreferenceSource::Version10,
            PreferenceSource::Version10Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION9_PRIMARY_FILE),
            &state_root(root).join(VERSION9_PREVIOUS_FILE),
            read_version9_snapshot,
            PreferenceSource::Version9,
            PreferenceSource::Version9Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION8_PRIMARY_FILE),
            &state_root(root).join(VERSION8_PREVIOUS_FILE),
            read_version8_snapshot,
            PreferenceSource::Version8,
            PreferenceSource::Version8Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION7_PRIMARY_FILE),
            &state_root(root).join(VERSION7_PREVIOUS_FILE),
            read_version7_snapshot,
            PreferenceSource::Version7,
            PreferenceSource::Version7Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION6_PRIMARY_FILE),
            &state_root(root).join(VERSION6_PREVIOUS_FILE),
            read_version6_snapshot,
            PreferenceSource::Version6,
            PreferenceSource::Version6Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION5_PRIMARY_FILE),
            &state_root(root).join(VERSION5_PREVIOUS_FILE),
            read_version5_snapshot,
            PreferenceSource::Version5,
            PreferenceSource::Version5Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION4_PRIMARY_FILE),
            &state_root(root).join(VERSION4_PREVIOUS_FILE),
            read_version4_snapshot,
            PreferenceSource::Version4,
            PreferenceSource::Version4Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(VERSION3_PRIMARY_FILE),
            &state_root(root).join(VERSION3_PREVIOUS_FILE),
            read_version3_snapshot,
            PreferenceSource::Version3,
            PreferenceSource::Version3Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(PREDECESSOR_PRIMARY_FILE),
            &state_root(root).join(PREDECESSOR_PREVIOUS_FILE),
            read_version2_snapshot,
            PreferenceSource::Version2,
            PreferenceSource::Version2Previous,
        )
    })
    .or_else(|| {
        load_pair(
            &state_root(root).join(LEGACY_PRIMARY_FILE),
            &state_root(root).join(LEGACY_PREVIOUS_FILE),
            read_legacy_snapshot,
            PreferenceSource::Legacy,
            PreferenceSource::LegacyPrevious,
        )
    })
    .unwrap_or(LoadOutcome {
        preferences: UserPreferences::default(),
        source: PreferenceSource::Defaults,
        warning: None,
    });
    match load_package_pair(root) {
        Ok((overrides, recovered)) => {
            outcome.preferences.package_overrides = overrides;
            if recovered {
                outcome.warning =
                    outcome.warning.or(Some(PreferenceErrorCode::InvalidData));
            }
        }
        Err(error) => {
            outcome.warning = outcome.warning.or(Some(error.code()));
        }
    }
    outcome
}

fn package_primary_path(root: &Path) -> PathBuf {
    state_root(root).join(PACKAGE_PRIMARY_FILE)
}

fn package_previous_path(root: &Path) -> PathBuf {
    state_root(root).join(PACKAGE_PREVIOUS_FILE)
}

fn read_package_snapshot(
    path: &Path,
) -> Result<Option<Vec<PackageOverride>>, PreferenceError> {
    let Some(bytes) =
        private_fs::read_bounded_regular(path, MAX_PACKAGE_PREFERENCE_BYTES)?
    else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    let stored: StoredPackagePreferences = toml::from_str(text)
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?;
    if stored.schema_version != 1
        || !package_customizations::validate_overrides(&stored.overrides)
    {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    Ok(Some(stored.overrides))
}

fn load_package_pair(
    root: &Path,
) -> Result<(Vec<PackageOverride>, bool), PreferenceError> {
    match read_package_snapshot(&package_primary_path(root)) {
        Ok(Some(overrides)) => Ok((overrides, false)),
        Ok(None) => match read_package_snapshot(&package_previous_path(root)) {
            Ok(Some(overrides)) => Ok((overrides, true)),
            Ok(None) => Ok((Vec::new(), false)),
            Err(error) => Err(error),
        },
        Err(primary_error) => match read_package_snapshot(&package_previous_path(root)) {
            Ok(Some(overrides)) => Ok((overrides, true)),
            _ => Err(primary_error),
        },
    }
}

fn serialize_package(overrides: &[PackageOverride]) -> Result<Vec<u8>, PreferenceError> {
    if !package_customizations::validate_overrides(overrides) {
        return Err(PreferenceError::new(PreferenceErrorCode::InvalidData));
    }
    let bytes = toml::to_string_pretty(&StoredPackagePreferences {
        schema_version: 1,
        overrides: overrides.to_vec(),
    })
    .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?
    .into_bytes();
    if bytes.len() > MAX_PACKAGE_PREFERENCE_BYTES {
        return Err(PreferenceError::new(PreferenceErrorCode::SourceTooLarge));
    }
    Ok(bytes)
}

fn ensure_state_root(root: &Path) -> Result<PathBuf, PreferenceError> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => return Err(PreferenceError::new(PreferenceErrorCode::InvalidRoot)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(root).map_err(PreferenceError::io)?;
        }
        Err(error) => return Err(PreferenceError::io(error)),
    }
    let state = state_root(root);
    private_fs::ensure_private_child_directory(&state)?;
    Ok(state)
}

fn serialize(preferences: &UserPreferences) -> Result<Vec<u8>, PreferenceError> {
    preferences.validate()?;
    let bytes = toml::to_string_pretty(&StoredPreferences::from(preferences))
        .map_err(|_| PreferenceError::new(PreferenceErrorCode::InvalidData))?
        .into_bytes();
    if bytes.len() > MAX_PREFERENCE_BYTES {
        return Err(PreferenceError::new(PreferenceErrorCode::SourceTooLarge));
    }
    Ok(bytes)
}

fn persist_bounded_bytes(
    parent: &Path,
    destination: &Path,
    bytes: &[u8],
    maximum: usize,
) -> Result<(), PreferenceError> {
    private_fs::atomic_write_private(parent, destination, bytes, maximum, STAGING_PREFIX)
        .map_err(Into::into)
}

fn persist_bytes(
    parent: &Path,
    destination: &Path,
    bytes: &[u8],
) -> Result<(), PreferenceError> {
    persist_bounded_bytes(parent, destination, bytes, MAX_PREFERENCE_BYTES)
}

pub fn write_to_root(
    root: &Path,
    preferences: &UserPreferences,
) -> Result<(), PreferenceError> {
    write_to_root_with_package(root, preferences, false)
}

pub fn write_package_to_root(
    root: &Path,
    preferences: &UserPreferences,
) -> Result<(), PreferenceError> {
    write_to_root_with_package(root, preferences, true)
}

type SnapshotReader = fn(&Path) -> Result<Option<UserPreferences>, PreferenceError>;

/// Only an absent current pair permits migration. The newest predecessor pair
/// that is present must be readable, so publication never hides it.
fn validate_predecessors(state: &Path) -> Result<(), PreferenceError> {
    let newest_first: [(&str, &str, SnapshotReader); 14] = [
        (
            VERSION18_PRIMARY_FILE,
            VERSION18_PREVIOUS_FILE,
            read_version18_snapshot,
        ),
        (
            VERSION17_PRIMARY_FILE,
            VERSION17_PREVIOUS_FILE,
            read_version17_snapshot,
        ),
        (
            VERSION16_PRIMARY_FILE,
            VERSION16_PREVIOUS_FILE,
            read_version16_snapshot,
        ),
        (
            VERSION15_PRIMARY_FILE,
            VERSION15_PREVIOUS_FILE,
            read_version15_snapshot,
        ),
        (
            VERSION14_PRIMARY_FILE,
            VERSION14_PREVIOUS_FILE,
            read_version14_snapshot,
        ),
        (
            VERSION13_PRIMARY_FILE,
            VERSION13_PREVIOUS_FILE,
            read_version13_snapshot,
        ),
        (
            VERSION12_PRIMARY_FILE,
            VERSION12_PREVIOUS_FILE,
            read_version12_snapshot,
        ),
        (
            VERSION11_PRIMARY_FILE,
            VERSION11_PREVIOUS_FILE,
            read_version11_snapshot,
        ),
        (
            VERSION10_PRIMARY_FILE,
            VERSION10_PREVIOUS_FILE,
            read_version10_snapshot,
        ),
        (
            VERSION9_PRIMARY_FILE,
            VERSION9_PREVIOUS_FILE,
            read_version9_snapshot,
        ),
        (
            VERSION8_PRIMARY_FILE,
            VERSION8_PREVIOUS_FILE,
            read_version8_snapshot,
        ),
        (
            VERSION7_PRIMARY_FILE,
            VERSION7_PREVIOUS_FILE,
            read_version7_snapshot,
        ),
        (
            VERSION6_PRIMARY_FILE,
            VERSION6_PREVIOUS_FILE,
            read_version6_snapshot,
        ),
        (
            VERSION5_PRIMARY_FILE,
            VERSION5_PREVIOUS_FILE,
            read_version5_snapshot,
        ),
    ];
    for (primary, previous, read) in newest_first {
        let primary = read(&state.join(primary))?;
        let previous = read(&state.join(previous))?;
        if primary.is_some() || previous.is_some() {
            return Ok(());
        }
    }
    // Preserve strict v4, v3 and v2 rollback bytes, including failed transactions.
    read_version4_snapshot(&state.join(VERSION4_PRIMARY_FILE))?;
    read_version4_snapshot(&state.join(VERSION4_PREVIOUS_FILE))?;
    read_version3_snapshot(&state.join(VERSION3_PRIMARY_FILE))?;
    read_version3_snapshot(&state.join(VERSION3_PREVIOUS_FILE))?;
    read_version2_snapshot(&state.join(PREDECESSOR_PRIMARY_FILE))?;
    read_version2_snapshot(&state.join(PREDECESSOR_PREVIOUS_FILE))?;
    Ok(())
}

fn write_to_root_with_package(
    root: &Path,
    preferences: &UserPreferences,
    include_package: bool,
) -> Result<(), PreferenceError> {
    let candidate = serialize(preferences)?;
    let package_candidate = include_package
        .then(|| serialize_package(&preferences.package_overrides))
        .transpose()?;
    let state = ensure_state_root(root)?;
    let lock = private_fs::open_private_lock(&lock_path(root))?;
    let _lock = match WriteLock::try_acquire(lock) {
        Ok(lock) => lock,
        Err(TryLockError::WouldBlock) => {
            return Err(PreferenceError::new(PreferenceErrorCode::Busy));
        }
        Err(TryLockError::Error(error)) => return Err(PreferenceError::io(error)),
    };
    let primary = primary_path(root);
    let current = read_snapshot(&primary)?;
    // Present invalid/future current data cannot be hidden by a predecessor.
    let previous = read_snapshot(&previous_path(root))?;
    if current.is_none() && previous.is_none() {
        validate_predecessors(&state)?;
    }
    if let Some(current) = current {
        let previous = serialize(&current)?;
        persist_bytes(&state, &previous_path(root), &previous)?;
    }
    persist_bytes(&state, &primary, &candidate)?;
    if let Some(package_candidate) = package_candidate {
        let package_primary = package_primary_path(root);
        let package_previous = package_previous_path(root);
        let package_current = read_package_snapshot(&package_primary)?;
        read_package_snapshot(&package_previous)?;
        if let Some(previous) = package_current {
            let previous = serialize_package(&previous)?;
            persist_bounded_bytes(
                &state,
                &package_previous,
                &previous,
                MAX_PACKAGE_PREFERENCE_BYTES,
            )?;
        }
        if !preferences.package_overrides.is_empty() || package_primary.exists() {
            persist_bounded_bytes(
                &state,
                &package_primary,
                &package_candidate,
                MAX_PACKAGE_PREFERENCE_BYTES,
            )?;
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
struct WriterState {
    pending: Option<(u64, UserPreferences, bool)>,
    submitted: u64,
    completed: Option<(u64, Result<(), PreferenceErrorCode>)>,
    writing: bool,
    stopping: bool,
    stopped: bool,
    maximum_pending_depth: usize,
    last_error: Option<PreferenceErrorCode>,
    write_failed: bool,
    // A later core-only edit must also retry a failed package reset/write.
    // This is consumed by the worker, so already-queued edits are covered too.
    retry_package_write: bool,
    // A rejected submission has no queued revision. An older worker receipt
    // must not report that this newer, rejected choice was saved.
    submission_rejected: bool,
}

type SharedWriterState = Arc<(Mutex<WriterState>, Condvar)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceSaveStatus {
    Idle,
    Pending(u64),
    Saved(u64),
    Failed,
}

pub struct PreferenceWriter {
    root: PathBuf,
    shared: SharedWriterState,
    worker: Option<JoinHandle<()>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl PreferenceWriter {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            shared: Arc::new((Mutex::new(WriterState::default()), Condvar::new())),
            worker: None,
            wake: None,
        }
    }

    fn ensure_worker(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let root = self.root.clone();
        let shared = Arc::clone(&self.shared);
        let notify = self.wake.clone();
        match std::thread::Builder::new()
            .name("automexia-preferences".into())
            .spawn(move || writer_loop(root, shared, notify))
        {
            Ok(worker) => self.worker = Some(worker),
            Err(_) => {
                let (lock, wake) = &*self.shared;
                let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
                state.last_error = Some(PreferenceErrorCode::Io);
                state.write_failed = true;
                state.stopped = true;
                wake.notify_all();
            }
        }
    }

    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    pub fn completion(&self) -> Option<(u64, Result<(), PreferenceErrorCode>)> {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .completed
    }

    /// Read durability from the writer, including notices already consumed by
    /// the UI. Reopening an editor must not mistake live values for saved ones.
    pub fn save_status(&self) -> PreferenceSaveStatus {
        let state = self
            .shared
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.submission_rejected {
            PreferenceSaveStatus::Failed
        } else if state.pending.is_some() || state.writing {
            PreferenceSaveStatus::Pending(state.submitted)
        } else if state.write_failed {
            PreferenceSaveStatus::Failed
        } else if let Some((revision, Ok(()))) = state.completed {
            PreferenceSaveStatus::Saved(revision)
        } else {
            PreferenceSaveStatus::Idle
        }
    }

    pub fn submit(&mut self, preferences: UserPreferences) -> u64 {
        self.submit_with_package(preferences, false)
    }

    pub fn submit_package(&mut self, preferences: UserPreferences) -> u64 {
        self.submit_with_package(preferences, true)
    }

    fn submit_with_package(
        &mut self,
        preferences: UserPreferences,
        include_package: bool,
    ) -> u64 {
        if preferences.validate().is_err()
            || (include_package
                && serialize_package(&preferences.package_overrides).is_err())
        {
            let (lock, _) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
            state.last_error = Some(PreferenceErrorCode::InvalidData);
            state.write_failed = true;
            state.submission_rejected = true;
            return 0;
        }
        self.ensure_worker();
        let (lock, wake) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        if state.stopping || state.stopped {
            state.last_error = Some(PreferenceErrorCode::Io);
            state.write_failed = true;
            state.submission_rejected = true;
            return 0;
        }
        state.submitted = state.submitted.saturating_add(1);
        let revision = state.submitted;
        state.submission_rejected = false;
        let include_package = include_package
            || state
                .pending
                .as_ref()
                .is_some_and(|(_, _, pending_package)| *pending_package);
        state.pending = Some((revision, preferences, include_package));
        state.maximum_pending_depth = state.maximum_pending_depth.max(1);
        wake.notify_one();
        revision
    }

    pub fn take_error(&self) -> Option<PreferenceErrorCode> {
        let (lock, _) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|error| error.into_inner())
            .last_error
            .take()
    }

    pub fn maximum_pending_depth(&self) -> usize {
        let (lock, _) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|error| error.into_inner())
            .maximum_pending_depth
    }

    pub fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let (lock, wake) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        while state.pending.is_some() || state.writing {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next, result) = wake
                .wait_timeout(state, remaining)
                .unwrap_or_else(|error| error.into_inner());
            state = next;
            if result.timed_out() && (state.pending.is_some() || state.writing) {
                return false;
            }
        }
        !state.write_failed
    }

    pub fn shutdown(&mut self, timeout: Duration) -> bool {
        if self.worker.is_none() {
            return true;
        }
        let deadline = Instant::now() + timeout;
        let (lock, wake) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        state.stopping = true;
        wake.notify_all();
        while !state.stopped {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next, result) = wake
                .wait_timeout(state, remaining)
                .unwrap_or_else(|error| error.into_inner());
            state = next;
            if result.timed_out() && !state.stopped {
                return false;
            }
        }
        let clean = !state.write_failed;
        drop(state);
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                return false;
            }
        }
        clean
    }
}

impl Drop for PreferenceWriter {
    fn drop(&mut self) {
        let _ = self.shutdown(Duration::from_millis(250));
    }
}

fn writer_loop(
    root: PathBuf,
    shared: SharedWriterState,
    notify: Option<Arc<dyn Fn() + Send + Sync>>,
) {
    loop {
        let (revision, preferences, include_package) = {
            let (lock, wake) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
            while state.pending.is_none() && !state.stopping {
                state = wake.wait(state).unwrap_or_else(|error| error.into_inner());
            }
            if state.pending.is_none() && state.stopping {
                state.stopped = true;
                wake.notify_all();
                return;
            }
            state.writing = true;
            let (revision, preferences, include_package) =
                state.pending.take().expect("pending preference exists");
            (
                revision,
                preferences,
                include_package || state.retry_package_write,
            )
        };

        let result = if include_package {
            write_package_to_root(&root, &preferences)
        } else {
            write_to_root(&root, &preferences)
        };
        let (lock, wake) = &*shared;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        state.writing = false;
        let result = result.map_err(PreferenceError::code);
        if include_package {
            state.retry_package_write = result.is_err();
        }
        if !state.submission_rejected {
            state.last_error = result.err();
        }
        state.write_failed = result.is_err() || state.submission_rejected;
        state.completed = Some((revision, result));
        wake.notify_all();
        drop(state);
        if let Some(notify) = &notify {
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_store_uses_config_without_creating_files() {
        let root = tempfile::tempdir().unwrap();
        let outcome = load_from_root(root.path());

        assert_eq!(outcome.preferences, UserPreferences::default());
        assert_eq!(outcome.source, PreferenceSource::Defaults);
        assert!(outcome.warning.is_none());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn canonical_round_trip_preserves_font_and_theme() {
        let root = tempfile::tempdir().unwrap();
        let expected = UserPreferences {
            font_size: Some(21.5),
            appearance_theme: Some(rio_backend::config::theme::AppearanceTheme::Light),
            ..UserPreferences::default()
        };

        write_to_root(root.path(), &expected).unwrap();
        let outcome = load_from_root(root.path());

        assert_eq!(outcome.preferences, expected);
        assert_eq!(outcome.source, PreferenceSource::Primary);
        assert!(outcome.warning.is_none());
    }

    #[test]
    fn git_changes_choice_round_trips_overlays_the_base_and_stays_out_of_defaults() {
        let root = tempfile::tempdir().unwrap();
        assert!(TagAppearancePreferences::default().is_empty());
        let mut expected = UserPreferences::default();
        expected.visual.tags.git_changes = Some(GitChangesMarker::Tracked);
        assert!(!expected.visual.tags.is_empty());

        write_to_root(root.path(), &expected).unwrap();
        let outcome = load_from_root(root.path());
        assert_eq!(outcome.preferences, expected);
        assert!(outcome.warning.is_none());

        let base = Config::default();
        assert_eq!(base.presentation.tags.git_changes, GitChangesMarker::Off);
        let applied = expected.apply_to(&base);
        assert_eq!(
            applied.presentation.tags.git_changes,
            GitChangesMarker::Tracked
        );
        // An absent choice leaves the configuration file's value alone.
        let from_file =
            Config::parse("[presentation.tags]\ngit-changes = \"all\"").unwrap();
        assert_eq!(
            UserPreferences::default()
                .apply_to(&from_file)
                .presentation
                .tags
                .git_changes,
            GitChangesMarker::All
        );
        assert_eq!(
            expected.apply_to(&from_file).presentation.tags.git_changes,
            GitChangesMarker::Tracked,
            "a saved choice wins over the file"
        );
        // A default store never writes the key, so older builds can still read it.
        let document = toml::to_string(&TagAppearancePreferences::default()).unwrap();
        assert!(!document.contains("git"), "{document}");
    }

    #[test]
    fn package_choices_round_trip_in_a_versioned_private_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let expected = UserPreferences {
            package_overrides: vec![
                crate::automexia::package_customizations::PackageOverride {
                    publisher_id: "example.publisher".into(),
                    extension_id: "example.inspect".into(),
                    feature_id: "summary".into(),
                    option_id: Some("detail".into()),
                    value: crate::automexia::package_customizations::PackageValue::Choice(
                        "short".into(),
                    ),
                },
            ],
            ..UserPreferences::default()
        };
        write_package_to_root(root.path(), &expected).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.preferences, expected);
        assert!(loaded.warning.is_none());
        assert!(state_root(root.path())
            .join("package-preferences-v1.toml")
            .is_file());
    }

    #[test]
    fn package_snapshot_recovers_previous_and_blocks_overwriting_a_corrupt_primary() {
        let root = tempfile::tempdir().unwrap();
        let first = UserPreferences {
            package_overrides: vec![
                crate::automexia::package_customizations::PackageOverride {
                    publisher_id: "example.publisher".into(),
                    extension_id: "example.inspect".into(),
                    feature_id: "summary".into(),
                    option_id: None,
                    value:
                        crate::automexia::package_customizations::PackageValue::Boolean(
                            false,
                        ),
                },
            ],
            ..UserPreferences::default()
        };
        write_package_to_root(root.path(), &first).unwrap();
        write_package_to_root(root.path(), &UserPreferences::default()).unwrap();
        std::fs::write(package_primary_path(root.path()), b"invalid").unwrap();
        let recovered = load_from_root(root.path());
        assert_eq!(
            recovered.preferences.package_overrides,
            first.package_overrides
        );
        assert_eq!(recovered.warning, Some(PreferenceErrorCode::InvalidData));
        assert!(write_package_to_root(root.path(), &first).is_err());
        assert_eq!(
            std::fs::read(package_primary_path(root.path())).unwrap(),
            b"invalid"
        );
    }

    #[test]
    fn corrupt_package_snapshot_does_not_block_unrelated_core_save() {
        let root = tempfile::tempdir().unwrap();
        let first = UserPreferences {
            package_overrides: vec![
                crate::automexia::package_customizations::PackageOverride {
                    publisher_id: "example.publisher".into(),
                    extension_id: "example.inspect".into(),
                    feature_id: "summary".into(),
                    option_id: None,
                    value:
                        crate::automexia::package_customizations::PackageValue::Boolean(
                            false,
                        ),
                },
            ],
            ..UserPreferences::default()
        };
        write_package_to_root(root.path(), &first).unwrap();
        std::fs::write(package_primary_path(root.path()), b"invalid").unwrap();
        let changed = UserPreferences {
            font_size: Some(22.0),
            ..first
        };
        write_to_root(root.path(), &changed).unwrap();
        assert_eq!(
            read_snapshot(&primary_path(root.path()))
                .unwrap()
                .unwrap()
                .font_size,
            Some(22.0)
        );
        assert_eq!(
            std::fs::read(package_primary_path(root.path())).unwrap(),
            b"invalid"
        );
        assert!(write_package_to_root(root.path(), &changed).is_err());
        assert_eq!(
            read_snapshot(&primary_path(root.path()))
                .unwrap()
                .unwrap()
                .font_size,
            Some(22.0)
        );
    }

    #[test]
    fn invalid_primary_recovers_the_last_known_good_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let first = UserPreferences {
            font_size: Some(17.0),
            appearance_theme: None,
            ..UserPreferences::default()
        };
        let second = UserPreferences {
            font_size: Some(19.0),
            appearance_theme: Some(rio_backend::config::theme::AppearanceTheme::Dark),
            ..UserPreferences::default()
        };
        write_to_root(root.path(), &first).unwrap();
        write_to_root(root.path(), &second).unwrap();
        std::fs::write(
            primary_path(root.path()),
            format!("schema-version = {SCHEMA_VERSION}\nfont-size = nan"),
        )
        .unwrap();

        let outcome = load_from_root(root.path());

        assert_eq!(outcome.preferences, first);
        assert_eq!(outcome.source, PreferenceSource::Previous);
        assert_eq!(outcome.warning, Some(PreferenceErrorCode::InvalidData));
    }

    #[test]
    fn malformed_oversized_unknown_future_and_out_of_range_inputs_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let cases = [
            b"not toml".to_vec(),
            format!("schema-version = {}", SCHEMA_VERSION + 1).into_bytes(),
            b"schema-version = 12\nunknown = true".to_vec(),
            b"schema-version = 12\nfont-size = 5.99".to_vec(),
            b"schema-version = 12\nfont-size = 100.01".to_vec(),
            format!("schema-version = {SCHEMA_VERSION}\nunknown = true").into_bytes(),
            format!("schema-version = {SCHEMA_VERSION}\nfont-size = 5.99").into_bytes(),
            format!("schema-version = {SCHEMA_VERSION}\nfont-size = 100.01").into_bytes(),
            vec![b'x'; MAX_PREFERENCE_BYTES + 1],
        ];

        for bytes in cases {
            remove_store(root.path());
            ensure_state_root(root.path()).unwrap();
            std::fs::write(primary_path(root.path()), bytes).unwrap();
            crate::automexia::private_fs::apply_private_file_permissions(&primary_path(
                root.path(),
            ))
            .unwrap();
            let outcome = load_from_root(root.path());
            assert_eq!(outcome.preferences, UserPreferences::default());
            assert_eq!(outcome.source, PreferenceSource::Defaults);
            assert!(outcome.warning.is_some());
        }
    }

    #[test]
    fn application_overlay_changes_only_runtime_owned_fields() {
        let mut base = rio_backend::config::Config::default();
        base.fonts.size = 14.0;
        base.confirm_before_quit = false;
        let preferences = UserPreferences {
            font_size: Some(20.0),
            appearance_theme: Some(rio_backend::config::theme::AppearanceTheme::Light),
            ..UserPreferences::default()
        };

        let effective = preferences.apply_to(&base);

        assert_eq!(base.fonts.size, 14.0);
        assert_eq!(effective.fonts.size, 20.0);
        assert_eq!(
            effective.force_theme,
            Some(rio_backend::config::theme::AppearanceTheme::Light)
        );
        assert!(!effective.confirm_before_quit);
    }

    #[test]
    fn failed_package_reset_is_retried_by_the_next_core_customization() {
        let root = tempfile::tempdir().unwrap();
        let mut saved = UserPreferences::default();
        saved.package_overrides.push(PackageOverride {
            publisher_id: "example.publisher".into(),
            extension_id: "example.inspect".into(),
            feature_id: "summary".into(),
            option_id: None,
            value: crate::automexia::package_customizations::PackageValue::Boolean(false),
        });
        write_package_to_root(root.path(), &saved).unwrap();
        let held =
            crate::automexia::private_fs::open_private_lock(&lock_path(root.path()))
                .unwrap();
        held.try_lock().unwrap();
        let mut writer = PreferenceWriter::new(root.path().into());
        writer.submit_package(UserPreferences::default());
        assert!(!writer.flush(Duration::from_secs(5)));
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        assert_eq!(load_from_root(root.path()).preferences, saved);
        drop(held);
        let fresh = UserPreferences {
            font_size: Some(18.0),
            ..Default::default()
        };
        writer.submit(fresh.clone());
        assert!(writer.flush(Duration::from_secs(5)));
        assert_eq!(
            load_from_root(root.path()).preferences,
            fresh,
            "retry must save both the new font and the package reset"
        );
        assert!(writer.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn bounded_writer_coalesces_to_latest_and_flushes_for_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut writer = PreferenceWriter::new(root.path().to_path_buf());
        for size in 6..=100 {
            writer.submit(UserPreferences {
                font_size: Some(size as f32),
                appearance_theme: None,
                ..UserPreferences::default()
            });
        }

        assert!(writer.flush(std::time::Duration::from_secs(5)));
        let outcome = load_from_root(root.path());
        assert_eq!(outcome.preferences.font_size, Some(100.0));
        assert!(writer.maximum_pending_depth() <= 1);
        assert!(writer.shutdown(std::time::Duration::from_secs(5)));
    }

    #[test]
    fn rejected_submission_survives_an_older_successful_write_until_retry() {
        let root = tempfile::tempdir().unwrap();
        let mut writer = PreferenceWriter::new(root.path().into());
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Idle);
        let (notified, notifications) = std::sync::mpsc::channel();
        let (resume, resumed) = std::sync::mpsc::channel();
        let resumed = Mutex::new(resumed);
        let first_callback = Mutex::new(true);
        writer.set_wake(Arc::new(move || {
            notified.send(()).unwrap();
            if std::mem::take(&mut *first_callback.lock().unwrap()) {
                resumed
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
            }
        }));
        let first = writer.submit(UserPreferences::default());
        notifications.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Saved(first));
        let accepted = UserPreferences {
            font_size: Some(22.0),
            ..UserPreferences::default()
        };
        let second = writer.submit(accepted.clone());
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Pending(second));
        assert_eq!(
            writer.submit(UserPreferences {
                font_size: Some(0.0),
                ..UserPreferences::default()
            }),
            0,
        );
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        resume.send(()).unwrap();
        notifications.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(writer.take_error().is_some());
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        assert!(
            !writer.flush(Duration::from_secs(5)),
            "An older successful write cannot save the rejected latest choice",
        );
        assert_eq!(load_from_root(root.path()).preferences, accepted);
        let retry = UserPreferences {
            font_size: Some(24.0),
            ..UserPreferences::default()
        };
        let last = writer.submit(retry.clone());
        notifications.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(writer.flush(Duration::from_secs(5)));
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Saved(last));
        assert_eq!(load_from_root(root.path()).preferences, retry);
        assert!(writer.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn rejected_first_submission_remains_failed_without_creating_storage() {
        let root = tempfile::tempdir().unwrap();
        let mut writer = PreferenceWriter::new(root.path().into());
        assert_eq!(
            writer.submit(UserPreferences {
                font_size: Some(f32::NAN),
                ..UserPreferences::default()
            }),
            0,
        );
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        assert_eq!(writer.take_error(), Some(PreferenceErrorCode::InvalidData));
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        assert!(!writer.flush(Duration::ZERO));
        assert!(!state_root(root.path()).exists());
    }

    #[test]
    fn writer_notification_follows_publication_and_consuming_error_cannot_fake_durability(
    ) {
        let root = tempfile::tempdir().unwrap();
        write_to_root(root.path(), &UserPreferences::default()).unwrap();
        let held =
            crate::automexia::private_fs::open_private_lock(&lock_path(root.path()))
                .unwrap();
        held.try_lock().unwrap();
        let mut writer = PreferenceWriter::new(root.path().into());
        let shared = writer.shared.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        writer.set_wake(Arc::new(move || {
            let completed = shared.0.lock().unwrap().completed;
            sender.send(completed).unwrap();
        }));
        let candidate = UserPreferences {
            font_size: Some(22.0),
            ..UserPreferences::default()
        };
        let failed = writer.submit(candidate.clone());
        let outcome = receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(outcome.0, failed);
        assert!(outcome.1.is_err());
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        assert!(writer.take_error().is_some());
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Failed);
        assert!(!writer.flush(Duration::from_secs(5)));
        assert_eq!(
            load_from_root(root.path()).preferences,
            UserPreferences::default()
        );
        drop(held);
        let saved = writer.submit(candidate.clone());
        assert!(saved > failed);
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
            Some((saved, Ok(())))
        );
        assert!(writer.flush(Duration::from_secs(5)));
        assert_eq!(writer.save_status(), PreferenceSaveStatus::Saved(saved));
        assert_eq!(load_from_root(root.path()).preferences, candidate);
        assert!(writer.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn reset_snapshot_survives_restart_without_overriding_config() {
        let root = tempfile::tempdir().unwrap();
        let mut writer = PreferenceWriter::new(root.path().to_path_buf());
        writer.submit(UserPreferences {
            font_size: Some(24.0),
            appearance_theme: Some(rio_backend::config::theme::AppearanceTheme::Dark),
            ..UserPreferences::default()
        });
        writer.submit(UserPreferences::default());
        assert!(writer.shutdown(std::time::Duration::from_secs(5)));

        let mut base = rio_backend::config::Config::default();
        base.fonts.size = 15.0;
        let effective = load_from_root(root.path()).preferences.apply_to(&base);
        assert_eq!(effective.fonts.size, 15.0);
        assert_eq!(effective.force_theme, base.force_theme);
    }

    #[test]
    fn concurrent_writer_is_rejected_without_mutating_the_primary_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let original = UserPreferences {
            font_size: Some(16.0),
            appearance_theme: None,
            ..UserPreferences::default()
        };
        write_to_root(root.path(), &original).unwrap();
        let lock =
            crate::automexia::private_fs::open_private_lock(&lock_path(root.path()))
                .unwrap();
        lock.try_lock().unwrap();

        let error = write_to_root(
            root.path(),
            &UserPreferences {
                font_size: Some(22.0),
                appearance_theme: None,
                ..UserPreferences::default()
            },
        )
        .unwrap_err();

        assert_eq!(error.code(), PreferenceErrorCode::Busy);
        assert_eq!(load_from_root(root.path()).preferences, original);
    }

    #[test]
    fn durable_files_use_private_permissions_and_leave_no_staging_artifacts() {
        let root = tempfile::tempdir().unwrap();
        write_to_root(
            root.path(),
            &UserPreferences {
                font_size: Some(18.0),
                appearance_theme: None,
                ..UserPreferences::default()
            },
        )
        .unwrap();

        crate::automexia::private_fs::inspect_private_file(&primary_path(root.path()))
            .unwrap();
        crate::automexia::private_fs::inspect_private_file(&lock_path(root.path()))
            .unwrap();
        let staging = std::fs::read_dir(state_root(root.path()))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(STAGING_PREFIX)
            })
            .count();
        assert_eq!(staging, 0);
    }

    #[cfg(unix)]
    #[test]
    fn linked_preference_file_is_rejected_without_following_it() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        ensure_state_root(root.path()).unwrap();
        let outside = root.path().join("outside.toml");
        std::fs::write(&outside, b"schema-version = 3\nfont-size = 42.0").unwrap();
        symlink(&outside, primary_path(root.path())).unwrap();

        let outcome = load_from_root(root.path());
        assert_eq!(outcome.preferences, UserPreferences::default());
        assert_eq!(outcome.warning, Some(PreferenceErrorCode::LinkRejected));
    }

    #[cfg(unix)]
    #[test]
    fn linked_state_directory_is_rejected_before_reading_a_regular_child() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(
            outside.path().join(PRIMARY_FILE),
            b"schema-version = 3\nfont-size = 42.0",
        )
        .unwrap();
        symlink(outside.path(), state_root(root.path())).unwrap();

        let outcome = load_from_root(root.path());
        assert_eq!(outcome.preferences, UserPreferences::default());
        assert_eq!(outcome.warning, Some(PreferenceErrorCode::LinkRejected));
    }

    fn remove_store(root: &Path) {
        let state = state_root(root);
        if !state.exists() {
            return;
        }
        for path in [primary_path(root), previous_path(root)] {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
#[path = "preferences_migration_tests.rs"]
mod migration_tests;

#[cfg(test)]
#[path = "preferences_v3_tests.rs"]
mod visual_v3_tests;

#[cfg(test)]
#[path = "preferences_v5_tests.rs"]
mod output_v5_tests;

#[cfg(test)]
#[path = "preferences_v6_tests.rs"]
mod shape_v6_tests;

#[cfg(test)]
#[path = "preferences_v7_tests.rs"]
mod table_v7_tests;

#[cfg(test)]
#[path = "preferences_v8_tests.rs"]
mod timestamp_v8_tests;

#[cfg(test)]
#[path = "preferences_v9_tests.rs"]
mod fonts_v9_tests;

#[cfg(test)]
#[path = "preferences_v10_tests.rs"]
mod version10_tests;

#[cfg(test)]
#[path = "preferences_v11_tests.rs"]
mod version11_tests;

#[cfg(test)]
#[path = "preferences_v12_tests.rs"]
mod color_favorites_tests;

#[cfg(test)]
mod tag_style_persistence_tests {
    use super::*;
    use automexia_ui_model::information_bar::TagTypography;
    #[test]
    fn tag_styles_round_trip_and_reset_leave_other_preferences_intact() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = UserPreferences {
            font_size: Some(19.0),
            ..Default::default()
        };
        prefs.visual.information_bar.styles.shared = TagTypography {
            size: Some(120),
            family: Some("Example Mono".into()),
            bold: Some(true),
            ..Default::default()
        };
        prefs.visual.information_bar.styles.tags.insert(
            "user".into(),
            TagTypography {
                bold: Some(false),
                foreground: Some([20, 40, 60]),
                opacity: Some(35),
                ..Default::default()
            },
        );
        write_to_root(root.path(), &prefs).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.preferences, prefs);
        assert_eq!(loaded.source, PreferenceSource::Primary);
        prefs.visual.information_bar.styles = Default::default();
        write_to_root(root.path(), &prefs).unwrap();
        assert_eq!(load_from_root(root.path()).preferences, prefs);
    }
    #[test]
    fn tag_styles_v14_migration_preserves_original_and_rejects_forward_fields() {
        let root = tempfile::tempdir().unwrap();
        private_fs::ensure_private_child_directory(&state_root(root.path())).unwrap();
        let original = b"schema-version = 14\nfont-size = 21.0\n";
        persist_bytes(
            &state_root(root.path()),
            &state_root(root.path()).join(VERSION14_PRIMARY_FILE),
            original,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                state_root(root.path()).join(VERSION14_PRIMARY_FILE),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        let loaded = load_from_root(root.path());
        assert_eq!(
            loaded.source,
            PreferenceSource::Version14,
            "warning: {:?}",
            loaded.warning
        );
        assert_eq!(loaded.preferences.font_size, Some(21.));
        write_to_root(root.path(), &loaded.preferences).unwrap();
        assert_eq!(
            std::fs::read(state_root(root.path()).join(VERSION14_PRIMARY_FILE)).unwrap(),
            original
        );
        assert!(parse_version14_snapshot(
            b"schema-version=14\n[visual.information-bar.styles.shared]\nsize=120"
        )
        .is_err());
        assert!(parse_snapshot(
            b"schema-version=15\n[visual.information-bar.styles.shared]\nsize=151"
        )
        .is_err());
        assert!(parse_snapshot(
            b"schema-version=15\n[visual.information-bar.styles.tags.unknown]\nbold=true"
        )
        .is_err());
    }
}

#[cfg(test)]
mod predecessor_write_regressions {
    use super::*;

    #[test]
    fn writer_does_not_mask_an_invalid_immediate_predecessor() {
        let root = tempfile::tempdir().unwrap();
        let state = ensure_state_root(root.path()).unwrap();
        let predecessor = state.join(VERSION14_PRIMARY_FILE);
        let bytes = b"schema-version = 14\nfont-size = 'invalid'\n";
        persist_bytes(&state, &predecessor, bytes).unwrap();
        let result = write_to_root(root.path(), &UserPreferences::default());
        assert_eq!(result.unwrap_err().code(), PreferenceErrorCode::InvalidData);
        assert!(!primary_path(root.path()).exists());
        assert_eq!(fs::read(&predecessor).unwrap(), bytes);
    }

    #[test]
    fn valid_immediate_predecessor_takes_priority_over_older_invalid_files() {
        let root = tempfile::tempdir().unwrap();
        let state = ensure_state_root(root.path()).unwrap();
        let current_predecessor = state.join(VERSION14_PRIMARY_FILE);
        let older = state.join(VERSION13_PRIMARY_FILE);
        let valid = b"schema-version = 14\nfont-size = 17.0\n";
        let invalid = b"schema-version = 13\nfont-size = 'invalid'\n";
        persist_bytes(&state, &current_predecessor, valid).unwrap();
        persist_bytes(&state, &older, invalid).unwrap();
        let requested = UserPreferences {
            font_size: Some(19.0),
            ..Default::default()
        };
        write_to_root(root.path(), &requested).unwrap();
        assert_eq!(load_from_root(root.path()).preferences, requested);
        assert_eq!(fs::read(current_predecessor).unwrap(), valid);
        assert_eq!(fs::read(older).unwrap(), invalid);
    }
}

#[cfg(test)]
mod general_migration_tests {
    use super::*;
    #[test]
    fn v16_import_preserves_v15_and_invalid_predecessors_block_publication() {
        let root = tempfile::tempdir().unwrap();
        let state = ensure_state_root(root.path()).unwrap();
        let original = b"schema-version=15\nfont-size=18.0\n";
        persist_bytes(&state, &state.join(VERSION15_PRIMARY_FILE), original).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.source, PreferenceSource::Version15);
        assert_eq!(loaded.preferences.font_size, Some(18.0));
        let mut candidate = loaded.preferences;
        candidate.general.copy_on_select = Some(true);
        candidate.general.history_limit = Some(5000);
        write_to_root(root.path(), &candidate).unwrap();
        assert_eq!(load_from_root(root.path()).preferences, candidate);
        assert_eq!(
            std::fs::read(state.join(VERSION15_PRIMARY_FILE)).unwrap(),
            original
        );
        assert!(parse_version15_snapshot(
            b"schema-version=15\n[general]\ncopy-on-select=true"
        )
        .is_err());
        assert!(parse_version14_snapshot(
            b"schema-version=14\n[general]\ncopy-on-select=true"
        )
        .is_err());
        for malformed in [
            "scroll-divider=0.0",
            "history-limit=1000001",
            "unknown=true",
        ] {
            assert!(parse_snapshot(
                format!("schema-version=17\n[general]\n{malformed}").as_bytes()
            )
            .is_err());
        }
        let second = tempfile::tempdir().unwrap();
        let state = ensure_state_root(second.path()).unwrap();
        persist_bytes(
            &state,
            &state.join(VERSION15_PRIMARY_FILE),
            b"schema-version=99",
        )
        .unwrap();
        assert!(write_to_root(second.path(), &UserPreferences::default()).is_err());
        assert!(!primary_path(second.path()).exists());
    }
}

#[cfg(test)]
mod tag_label_detail_persistence_tests {
    use super::*;

    fn text(preferences: &UserPreferences) -> String {
        String::from_utf8(serialize(preferences).unwrap()).unwrap()
    }

    #[test]
    fn unchosen_label_detail_adds_nothing_to_the_saved_file() {
        let saved = text(&UserPreferences::default());
        assert!(!saved.contains("kubernetes-label"), "{saved}");
        assert!(!saved.contains("cloud-label"), "{saved}");
        // Another tag choice alone does not write them either.
        let mut prefs = UserPreferences::default();
        prefs.visual.tags.style = Some(TagStyle::Plain);
        let saved = text(&prefs);
        assert!(!saved.contains("kubernetes-label") && !saved.contains("cloud-label"));
        assert!(!prefs.visual.tags.is_empty());
    }

    #[test]
    fn chosen_label_detail_round_trips_and_resetting_removes_the_keys() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = UserPreferences::default();
        prefs.visual.tags.kubernetes_label =
            Some(KubernetesTagLabel::ContextAndNamespace);
        prefs.visual.tags.cloud_label = Some(CloudTagLabel::Region);
        let saved = text(&prefs);
        assert!(saved.contains("kubernetes-label = \"context-and-namespace\""));
        assert!(saved.contains("cloud-label = \"region\""));
        write_to_root(root.path(), &prefs).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.preferences, prefs);
        assert_eq!(loaded.source, PreferenceSource::Primary);
        // A choice that equals the default is still the user's own and persists.
        prefs.visual.tags.kubernetes_label = Some(KubernetesTagLabel::Namespace);
        write_to_root(root.path(), &prefs).unwrap();
        assert_eq!(load_from_root(root.path()).preferences, prefs);
        prefs.visual.tags.kubernetes_label = None;
        prefs.visual.tags.cloud_label = None;
        assert!(prefs.visual.tags.is_empty());
        write_to_root(root.path(), &prefs).unwrap();
        let reset = text(&load_from_root(root.path()).preferences);
        assert!(!reset.contains("kubernetes-label") && !reset.contains("cloud-label"));
    }

    #[test]
    fn an_unknown_label_detail_value_is_rejected_not_silently_defaulted() {
        for bad in [
            "kubernetes-label = \"everything\"",
            "cloud-label = \"\"",
            "cloud-label = 1",
            "unknown-label = \"region\"",
        ] {
            let snapshot =
                format!("schema-version = {SCHEMA_VERSION}\n[visual.tags]\n{bad}\n");
            assert!(parse_snapshot(snapshot.as_bytes()).is_err(), "{bad}");
        }
        let good = format!(
            "schema-version = {SCHEMA_VERSION}\n[visual.tags]\nkubernetes-label = \"context\"\ncloud-label = \"account\"\n"
        );
        let parsed = parse_snapshot(good.as_bytes()).unwrap();
        assert_eq!(
            parsed.visual.tags.kubernetes_label,
            Some(KubernetesTagLabel::Context)
        );
        assert_eq!(parsed.visual.tags.cloud_label, Some(CloudTagLabel::Account));
    }

    #[test]
    fn preferences_overlay_only_the_chosen_detail_onto_configuration() {
        let mut base = Config::default();
        base.presentation.tags.cloud_label = CloudTagLabel::Account;
        let mut prefs = UserPreferences::default();
        prefs.visual.tags.kubernetes_label = Some(KubernetesTagLabel::Context);
        let effective = prefs.apply_to(&base).presentation.tags;
        assert_eq!(effective.kubernetes_label, KubernetesTagLabel::Context);
        assert_eq!(
            effective.cloud_label,
            CloudTagLabel::Account,
            "an unchosen setting keeps the configured value"
        );
    }
}

#[cfg(test)]
mod table_layout_migration_tests {
    use super::*;
    use rio_backend::config::presentation::TableOverflow;

    #[test]
    fn v16_import_preserves_the_original_and_stores_the_table_layout_choices() {
        let root = tempfile::tempdir().unwrap();
        let state = ensure_state_root(root.path()).unwrap();
        let original =
            b"schema-version=16\nfont-size=18.0\n[general]\ncopy-on-select=true\n";
        persist_bytes(&state, &state.join(VERSION16_PRIMARY_FILE), original).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.source, PreferenceSource::Version16);
        assert_eq!(loaded.preferences.font_size, Some(18.0));
        assert_eq!(loaded.preferences.general.copy_on_select, Some(true));
        let mut candidate = loaded.preferences;
        candidate.visual.tables.overflow = Some(TableOverflow::Truncate);
        candidate.visual.tables.semantic_colors = Some(false);
        write_to_root(root.path(), &candidate).unwrap();
        let reloaded = load_from_root(root.path());
        assert_eq!(reloaded.source, PreferenceSource::Primary);
        assert_eq!(reloaded.preferences, candidate);
        // The predecessor stays byte-for-byte available for a rollback.
        assert_eq!(
            std::fs::read(state.join(VERSION16_PRIMARY_FILE)).unwrap(),
            original
        );
        let saved = std::fs::read_to_string(primary_path(root.path())).unwrap();
        assert!(
            saved.contains(&format!("schema-version = {SCHEMA_VERSION}")),
            "{saved}"
        );
        assert!(saved.contains("overflow = \"truncate\""), "{saved}");
        assert!(saved.contains("semantic-colors = false"), "{saved}");
    }

    #[test]
    fn older_schemas_cannot_carry_the_table_layout_choices() {
        let with = |version: u16, fields: &str| {
            format!("schema-version={version}\n[visual.tables]\n{fields}\n")
        };
        for fields in ["overflow=\"wrap\"", "semantic-colors=false"] {
            assert!(
                parse_version16_snapshot(with(16, fields).as_bytes()).is_err(),
                "{fields}"
            );
            assert!(parse_version15_snapshot(with(15, fields).as_bytes()).is_err());
            assert!(parse_version14_snapshot(with(14, fields).as_bytes()).is_err());
            assert!(parse_version7_snapshot(with(7, fields).as_bytes()).is_err());
            assert!(parse_version17_snapshot(with(17, fields).as_bytes()).is_ok());
            assert!(
                parse_snapshot(with(SCHEMA_VERSION, fields).as_bytes()).is_ok(),
                "{fields}"
            );
        }
        // The same tables without the new choices remain valid in v16.
        assert!(parse_version16_snapshot(
            b"schema-version=16\n[visual.tables]\nbanding=\"rows\"\n"
        )
        .is_ok());
        for malformed in [
            "overflow=\"bogus\"",
            "overflow=1",
            "semantic-colors=\"yes\"",
            "unknown=true",
        ] {
            assert!(parse_snapshot(with(SCHEMA_VERSION, malformed).as_bytes()).is_err());
        }
    }

    #[test]
    fn an_invalid_v16_snapshot_blocks_publication_and_newer_files_outrank_it() {
        let invalid = tempfile::tempdir().unwrap();
        let state = ensure_state_root(invalid.path()).unwrap();
        persist_bytes(
            &state,
            &state.join(VERSION16_PREVIOUS_FILE),
            b"schema-version=99",
        )
        .unwrap();
        assert!(write_to_root(invalid.path(), &UserPreferences::default()).is_err());
        assert!(!primary_path(invalid.path()).exists());

        let both = tempfile::tempdir().unwrap();
        let state = ensure_state_root(both.path()).unwrap();
        persist_bytes(
            &state,
            &state.join(VERSION16_PRIMARY_FILE),
            b"schema-version=16\nfont-size=11.0\n",
        )
        .unwrap();
        let requested = UserPreferences {
            font_size: Some(19.0),
            ..Default::default()
        };
        write_to_root(both.path(), &requested).unwrap();
        assert_eq!(load_from_root(both.path()).preferences, requested);
    }
}

#[cfg(test)]
mod recent_color_migration_tests {
    use super::*;

    #[test]
    fn v19_import_preserves_v18_and_stores_recent_colors() {
        let root = tempfile::tempdir().unwrap();
        let state = ensure_state_root(root.path()).unwrap();
        let original =
            b"schema-version=18\nfont-size=18.0\n[visual.spacing]\nbetween-commands=2\n";
        persist_bytes(&state, &state.join(VERSION18_PRIMARY_FILE), original).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.source, PreferenceSource::Version18);
        assert!(loaded.preferences.recent_colors.is_empty());
        let mut candidate = loaded.preferences;
        assert!(candidate.remember_recent_color([1, 2, 3, 255]));
        write_to_root(root.path(), &candidate).unwrap();
        let reloaded = load_from_root(root.path());
        assert_eq!(reloaded.source, PreferenceSource::Primary);
        assert_eq!(reloaded.preferences, candidate);
        assert_eq!(
            std::fs::read(state.join(VERSION18_PRIMARY_FILE)).unwrap(),
            original
        );
    }

    #[test]
    fn older_schemas_cannot_carry_recent_colors() {
        let with = |version: u16| {
            format!("schema-version={version}\nrecent-colors=[[1,2,3,255]]\n")
        };
        assert!(parse_version18_snapshot(with(18).as_bytes()).is_err());
        assert!(parse_version17_snapshot(with(17).as_bytes()).is_err());
        assert!(parse_version16_snapshot(with(16).as_bytes()).is_err());
        assert!(parse_version7_snapshot(with(7).as_bytes()).is_err());
        assert!(parse_snapshot(with(SCHEMA_VERSION).as_bytes()).is_ok());
    }
}

#[cfg(test)]
mod command_spacing_migration_tests {
    use super::*;
    use rio_backend::config::presentation::SpacingLines;

    #[test]
    fn v18_import_preserves_v17_and_stores_command_spacing() {
        let root = tempfile::tempdir().unwrap();
        let state = ensure_state_root(root.path()).unwrap();
        let original = b"schema-version=17\nfont-size=18.0\n[visual.tables]\noverflow=\"truncate\"\n";
        persist_bytes(&state, &state.join(VERSION17_PRIMARY_FILE), original).unwrap();
        let loaded = load_from_root(root.path());
        assert_eq!(loaded.source, PreferenceSource::Version17);
        assert_eq!(loaded.preferences.font_size, Some(18.0));
        assert!(loaded.preferences.visual.spacing.is_empty());
        let mut candidate = loaded.preferences;
        candidate.visual.spacing.between_commands = SpacingLines::new(2);
        candidate.visual.spacing.above_timestamp = SpacingLines::new(0);
        write_to_root(root.path(), &candidate).unwrap();
        let reloaded = load_from_root(root.path());
        assert_eq!(reloaded.source, PreferenceSource::Primary);
        assert_eq!(reloaded.preferences, candidate);
        // The predecessor stays byte-for-byte available for a rollback.
        assert_eq!(
            std::fs::read(state.join(VERSION17_PRIMARY_FILE)).unwrap(),
            original
        );
        let saved = std::fs::read_to_string(primary_path(root.path())).unwrap();
        assert!(saved.contains("between-commands = 2"), "{saved}");
        assert!(saved.contains("above-timestamp = 0"), "{saved}");
    }

    #[test]
    fn a_chosen_gap_overrides_only_that_configured_value() {
        let config: Config = toml::from_str(
            "[presentation.spacing]\nbetween-commands = 3\nbelow-information-bar = 1\nabove-timestamp = 2\n",
        )
        .unwrap();
        let mut preferences = UserPreferences::default();
        preferences.visual.spacing.between_commands = SpacingLines::new(0);
        let spacing = preferences.apply_to(&config).presentation.spacing;
        assert_eq!(spacing.between_commands(), 0);
        assert_eq!(spacing.below_information_bar(), 1);
        assert_eq!(spacing.above_timestamp(), 2);
    }

    #[test]
    fn older_schemas_cannot_carry_command_spacing_and_bounds_hold() {
        let with = |version: u16, fields: &str| {
            format!("schema-version={version}\n[visual.spacing]\n{fields}\n")
        };
        let fields = "between-commands=1";
        assert!(parse_version17_snapshot(with(17, fields).as_bytes()).is_err());
        assert!(parse_version16_snapshot(with(16, fields).as_bytes()).is_err());
        assert!(parse_version15_snapshot(with(15, fields).as_bytes()).is_err());
        assert!(parse_version14_snapshot(with(14, fields).as_bytes()).is_err());
        assert!(parse_version7_snapshot(with(7, fields).as_bytes()).is_err());
        assert!(parse_snapshot(with(SCHEMA_VERSION, fields).as_bytes()).is_ok());
        for malformed in ["between-commands=5", "above-timestamp=-1", "unknown=1"] {
            assert!(
                parse_snapshot(with(SCHEMA_VERSION, malformed).as_bytes()).is_err(),
                "{malformed}"
            );
        }
    }

    #[test]
    fn an_invalid_predecessor_blocks_publication_until_a_newer_pair_outranks_it() {
        let invalid = tempfile::tempdir().unwrap();
        let state = ensure_state_root(invalid.path()).unwrap();
        persist_bytes(
            &state,
            &state.join(VERSION17_PREVIOUS_FILE),
            b"schema-version=99",
        )
        .unwrap();
        assert!(write_to_root(invalid.path(), &UserPreferences::default()).is_err());
        assert!(!primary_path(invalid.path()).exists());

        // An older unreadable file is irrelevant once a newer predecessor exists.
        let outranked = tempfile::tempdir().unwrap();
        let state = ensure_state_root(outranked.path()).unwrap();
        persist_bytes(
            &state,
            &state.join(VERSION17_PRIMARY_FILE),
            b"schema-version=17\n",
        )
        .unwrap();
        persist_bytes(
            &state,
            &state.join(VERSION16_PRIMARY_FILE),
            b"schema-version=99",
        )
        .unwrap();
        write_to_root(outranked.path(), &UserPreferences::default()).unwrap();
        assert_eq!(
            load_from_root(outranked.path()).source,
            PreferenceSource::Primary
        );
    }
}
