//! The live preview of the open color editor.
//!
//! It changes only the window that shows the editor, never the saved
//! preferences or the configuration, so every way out of the editor, including
//! closing the window, undoes it. It runs before a redraw, which bounds the
//! work to once per frame however fast the pointer moves.
use super::*;
use crate::automexia::{marketplace::MarketItem, runtime};
use crate::settings_view::{ColorPreview, ColorSample};
use automexia_ui_model::settings::{Change, Edit, SettingId, SettingValue};
use rio_backend::config::{colors::Colors, Config};
use rio_backend::event::WindowId;

/// Everything an edit of one color setting is checked and applied against.
#[derive(Clone, Copy)]
struct PreviewSource<'a> {
    revision: u64,
    base: &'a Config,
    preferences: &'a UserPreferences,
    market: &'a [MarketItem],
    palette: &'a Colors,
}

impl PreviewSource<'_> {
    fn apply(&self, id: &SettingId, change: Change) -> Option<UserPreferences> {
        let edit = Edit {
            revision: self.revision,
            id: id.clone(),
            change,
        };
        crate::settings_catalog::apply_edit_with_palette(
            self.revision,
            self.base,
            self.preferences,
            self.market,
            &edit,
            self.palette,
        )
        .ok()
    }

    /// The preferences Apply would save for `color`.
    fn candidate(&self, id: &SettingId, color: [u8; 4]) -> Option<UserPreferences> {
        self.apply(id, Change::Set(SettingValue::Color(color)))
    }

    /// Whether a saved choice sets this color: resetting it changes something.
    fn overridden(&self, id: &SettingId) -> bool {
        // Editing any part of a tag stores the whole recipe, a reset included,
        // so ask the tag itself.
        if let Some(tag) = id
            .as_str()
            .strip_prefix("tags.slot.")
            .and_then(|rest| rest.strip_suffix(".color"))
        {
            return self
                .preferences
                .visual
                .information_bar
                .recipe()
                .slots
                .iter()
                .any(|slot| slot.id == tag && slot.color.is_some());
        }
        self.apply(id, Change::Reset)
            .is_some_and(|reset| reset != *self.preferences)
    }
}

impl Application<'_> {
    /// Show what the window's color editor would apply, or put the saved colors
    /// back once it has no changed draft.
    pub(super) fn sync_color_preview(
        &mut self,
        window: WindowId,
        system_theme: Option<rio_window::window::Theme>,
    ) {
        let Some(route) = self.router.routes.get_mut(&window) else {
            return;
        };
        let screen = &mut route.window.screen;
        let wanted = screen.settings_view.color_preview();
        if screen.color_preview.as_ref().map(|(shown, _)| shown) == wanted.as_ref() {
            return;
        }
        let previous = screen.color_preview.take();
        // A tab color preview lives on the tab, outside its saved color.
        screen.context_manager.preview_tab_color(match &wanted {
            Some(ColorPreview::Tab {
                target,
                draft: Some(color),
            }) => Some((target, *color)),
            _ => None,
        });
        let was_live = matches!(
            previous,
            Some((ColorPreview::Setting { draft: Some(_), .. }, _))
        );
        let mut shown = None;
        let mut overridden = false;
        if let Some(ColorPreview::Setting {
            id,
            revision,
            draft,
        }) = &wanted
        {
            let market = runtime::market_items();
            let source = PreviewSource {
                revision: *revision,
                base: &self.base_config,
                preferences: &self.user_preferences,
                market: &market,
                palette: &self.config.colors,
            };
            // A drag changes the draft many times; the saved state does not.
            overridden = match &previous {
                Some((
                    ColorPreview::Setting {
                        id: old_id,
                        revision: old_revision,
                        ..
                    },
                    known,
                )) if old_id == id && old_revision == revision => *known,
                _ => source.overridden(id),
            };
            shown =
                draft
                    .and_then(|color| source.candidate(id, color))
                    .map(|candidate| {
                        let mut config = resolve_runtime_preference_config(
                            &self.base_config,
                            &candidate,
                            system_theme,
                        );
                        crate::automexia::general_preferences::retain_restart_settings(
                            &self.config,
                            &mut config,
                        );
                        (config, candidate.visual.information_bar.recipe())
                    });
        }
        if let Some((config, recipe)) = &shown {
            screen.preview_appearance(config);
            screen.renderer.information_bar_recipe = recipe.clone();
        } else if was_live {
            screen.preview_appearance(&self.config);
            screen.renderer.information_bar_recipe =
                self.user_preferences.visual.information_bar.recipe();
        }
        let config = shown.as_ref().map_or(&self.config, |(config, _)| config);
        screen
            .settings_view
            .set_color_sample(wanted.as_ref().map(|_| ColorSample {
                colors: config.colors,
                presentation: config.presentation,
                overridden,
            }));
        screen.color_preview = wanted.map(|wanted| (wanted, overridden));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every color setting the two settings catalogs and the lazy pages offer.
    fn color_settings(base: &Config, preferences: &UserPreferences) -> Vec<SettingId> {
        let market = runtime::market_items();
        let snapshot = crate::settings_catalog::slot_page_snapshot_with_config(
            preferences,
            &preferences.apply_to(base),
            base,
            &market,
        );
        crate::settings_catalog::color_setting_ids(base, preferences, &market, &snapshot)
            .unwrap()
    }

    #[test]
    fn a_preview_is_what_apply_would_save_and_leaves_the_preferences_alone() {
        let base = Config::default();
        let preferences = UserPreferences::default();
        let market = runtime::market_items();
        let source = PreviewSource {
            revision: 3,
            base: &base,
            preferences: &preferences,
            market: &market,
            palette: &base.colors,
        };
        let ids = color_settings(&base, &preferences);
        assert!(ids.len() > 80, "every color area is covered: {}", ids.len());
        let color = [12, 34, 56, 255];
        for id in &ids {
            assert!(!source.overridden(id), "{}", id.as_str());
            let candidate = source
                .candidate(id, color)
                .unwrap_or_else(|| panic!("{} cannot be previewed", id.as_str()));
            assert_ne!(candidate, preferences, "{}", id.as_str());
            let saved = PreviewSource {
                preferences: &candidate,
                ..source
            };
            assert!(saved.overridden(id), "{}", id.as_str());
            assert!(
                crate::settings_view::sample_kind(id.as_str()).is_some(),
                "{} has no sample",
                id.as_str()
            );
        }
        assert_eq!(preferences, UserPreferences::default());
    }

    #[test]
    #[ignore = "same-host color preview benchmark; run explicitly with --ignored"]
    fn color_preview_resolve_benchmark() {
        let base = Config::default();
        let preferences = UserPreferences::default();
        let market = runtime::market_items();
        let source = PreviewSource {
            revision: 3,
            base: &base,
            preferences: &preferences,
            market: &market,
            palette: &base.colors,
        };
        let mut reports = Vec::new();
        // A terminal color and a tag color, whichever tags this build offers.
        let tag = color_settings(&base, &preferences)
            .into_iter()
            .find(|id| id.as_str().starts_with("tags.slot."))
            .unwrap();
        for id in [SettingId::new("fonts.colors.background").unwrap(), tag] {
            let mut samples = Vec::new();
            for iteration in 0..220 {
                let color = [iteration as u8, 34, 56, 255];
                let start = std::time::Instant::now();
                // What one frame of a drag computes before drawing.
                let candidate = source.candidate(&id, color).unwrap();
                let config = resolve_runtime_preference_config(&base, &candidate, None);
                let recipe = candidate.visual.information_bar.recipe();
                std::hint::black_box((config, recipe));
                let elapsed = start.elapsed().as_nanos();
                if iteration >= 20 {
                    samples.push(elapsed);
                }
            }
            samples.sort_unstable();
            reports.push(serde_json::json!({"setting": id.as_str(), "samples": samples.len(), "warmup": 20, "resolve_ns": {"p50": samples[99], "p95": samples[189]}}));
        }
        println!("{}", serde_json::json!({"color_preview": reports}));
    }

    #[test]
    fn an_outdated_editor_previews_nothing() {
        let base = Config::default();
        let preferences = UserPreferences::default();
        let market = runtime::market_items();
        let current = PreviewSource {
            revision: 4,
            base: &base,
            preferences: &preferences,
            market: &market,
            palette: &base.colors,
        };
        let id = SettingId::new("fonts.colors.cursor").unwrap();
        let stale = Edit {
            revision: 3,
            id: id.clone(),
            change: Change::Set(SettingValue::Color([1, 2, 3, 255])),
        };
        assert!(crate::settings_catalog::apply_edit_with_palette(
            current.revision,
            &base,
            &preferences,
            &market,
            &stale,
            &base.colors,
        )
        .is_err());
        assert!(current.candidate(&id, [1, 2, 3, 255]).is_some());
    }
}
