//! Native gallery view; filesystem and preference effects stay with Application.
use super::*;
use crate::automexia::theme_gallery::{
    self, ThemeDescriptor, ThemeSelection, ThemeSource, ValidationStatus,
};
use automexia_ui_model::settings::{Availability, ChangeScope, SettingOwner};
use rio_backend::config::theme::Theme;

#[derive(Clone)]
pub(crate) struct ThemeContext {
    pub configured: Theme,
    pub saved: Option<ThemeSelection>,
    pub font_colors: bool,
    /// Theme names selected by config.toml.
    pub configured_names: Vec<String>,
}
#[derive(Clone, Debug)]
pub(crate) enum ThemeIntent {
    Load,
    Preview(Option<ThemeSelection>),
    Apply(Option<ThemeSelection>),
    Import,
    Export(ThemeSelection),
    SaveCopy(ThemeSelection),
    /// Remove the local theme with this file name from the library.
    Remove(String),
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GalleryTarget {
    Row(usize),
    Apply,
    Customize,
    Import,
    Export,
    Configuration,
    Back,
    Refresh,
    Delete,
}
#[derive(Default)]
pub(super) struct Gallery {
    entries: Vec<ThemeDescriptor>,
    selected: usize,
    // Applied palette; keyboard selection independently drives temporary preview.
    current: usize,
    source_selected: usize,
    first: usize,
    visible: usize,
    focus: usize,
    draft: Option<ThemeSelection>,
    original: Option<ThemeSelection>,
    fields: Vec<(String, [u8; 4])>,
    targets: Vec<(GalleryTarget, Rect)>,
    list: Rect,
    preview: Rect,
    notice: String,
    busy: bool,
    /// The local entry whose removal waits for a second press.
    confirm_delete: Option<String>,
}
const ACTIONS: [GalleryTarget; 7] = [
    GalleryTarget::Apply,
    GalleryTarget::Customize,
    GalleryTarget::Import,
    GalleryTarget::Export,
    GalleryTarget::Configuration,
    GalleryTarget::Refresh,
    GalleryTarget::Back,
];
/// Delete comes last so that the other buttons keep their places.
const LOCAL_ACTIONS: [GalleryTarget; 8] = [
    GalleryTarget::Apply,
    GalleryTarget::Customize,
    GalleryTarget::Import,
    GalleryTarget::Export,
    GalleryTarget::Configuration,
    GalleryTarget::Refresh,
    GalleryTarget::Back,
    GalleryTarget::Delete,
];

/// Whether the configured theme `name` loads the file `filename` in themes/.
fn names_theme_file(name: &str, filename: &str) -> bool {
    let stem = |text: &str| {
        text.len()
            .checked_sub(5)
            .filter(|split| text.is_char_boundary(*split))
            .filter(|split| text[*split..].eq_ignore_ascii_case(".toml"))
            .map_or(text, |split| &text[..split])
            .to_owned()
    };
    stem(name) == stem(filename)
}

/// Below this contrast against the card a swatch has no visible outline.
const SWATCH_RING_CONTRAST: f32 = 1.5;

fn swatch_needs_ring(color: [f32; 4], card: [f32; 4]) -> bool {
    automexia_ui_model::contrast_ratio(color, card) < SWATCH_RING_CONTRAST
}

fn current_row_theme(theme: UiTheme) -> UiTheme {
    let background = std::array::from_fn(|i| {
        if i == 3 {
            1.0
        } else {
            theme.surface[i] * 0.76 + theme.accent[i] * 0.24
        }
    });
    UiTheme {
        background,
        text: automexia_ui_model::ensure_contrast(theme.text, background, 4.55),
        muted_text: automexia_ui_model::ensure_contrast(
            theme.muted_text,
            background,
            4.55,
        ),
        outline: automexia_ui_model::ensure_contrast(theme.outline, background, 3.1),
        accent: automexia_ui_model::ensure_contrast(theme.accent, background, 3.1),
        ..theme
    }
}

impl SettingsView {
    pub(super) fn gallery_accessibility_surface(
        &self,
        scale: f32,
        viewport: accesskit::Rect,
    ) -> Option<automexia_ui_model::accessibility::Surface> {
        use accesskit::{Node, Role};
        use automexia_ui_model::accessibility::{
            physical_bounds, sanitize_accessible_text, Surface,
        };
        let gallery = self.gallery.as_ref()?;
        let mut surface = Surface::dialog(
            u64::MAX - 16,
            "Themes",
            physical_bounds(self.geometry.card.array(), scale, viewport)
                .unwrap_or(viewport),
        );
        for (target, rect) in gallery.targets.iter().take(256) {
            let Some(bounds) = physical_bounds(rect.array(), scale, viewport) else {
                continue;
            };
            let (id, role, label, focused) = match *target {
                GalleryTarget::Row(index) => {
                    let label = if let Some(draft) = &gallery.draft {
                        if index == 0 {
                            format!("Name: {}", draft.name)
                        } else if let Some((name, color)) = gallery.fields.get(index - 1)
                        {
                            format!(
                                "{}: #{:02x}{:02x}{:02x}{:02x}",
                                name.replace('-', " "),
                                color[0],
                                color[1],
                                color[2],
                                color[3]
                            )
                        } else {
                            continue;
                        }
                    } else if let Some(entry) = gallery.entries.get(index) {
                        format!(
                            "{}. {}. {}{}",
                            entry.name,
                            entry.source.label(),
                            match entry.validation {
                                ValidationStatus::Valid => "Valid",
                                ValidationStatus::LowContrast => "Low contrast",
                                ValidationStatus::Invalid(_) => "Invalid file",
                            },
                            if index == gallery.current {
                                ". Current theme"
                            } else {
                                ""
                            }
                        )
                    } else {
                        continue;
                    };
                    (
                        100 + index as u64,
                        Role::ListBoxOption,
                        label,
                        gallery.focus == 0 && index == gallery.selected,
                    )
                }
                action => {
                    let index = gallery
                        .actions()
                        .iter()
                        .position(|candidate| *candidate == action)?;
                    let label = match action {
                        GalleryTarget::Apply if gallery.draft.is_some() => "Save copy",
                        GalleryTarget::Apply => "Apply",
                        GalleryTarget::Customize => "Customize",
                        GalleryTarget::Import => "Import",
                        GalleryTarget::Export => "Export",
                        GalleryTarget::Configuration => "Use configuration",
                        GalleryTarget::Refresh => "Refresh",
                        GalleryTarget::Back => "Back",
                        GalleryTarget::Delete if gallery.confirming() => "Confirm delete",
                        GalleryTarget::Delete => "Delete",
                        GalleryTarget::Row(_) => unreachable!(),
                    };
                    (
                        index as u64 + 1,
                        Role::Button,
                        label.into(),
                        gallery.focus == index + 1,
                    )
                }
            };
            let mut node = Node::new(role);
            if let GalleryTarget::Row(index) = target {
                if gallery.draft.is_none() {
                    if let Some(entry) = gallery.entries.get(*index) {
                        node.set_author_id(format!("theme:{}", entry.id));
                    }
                } else if *index == 0 {
                    node.set_author_id("draft:name");
                } else if let Some((name, _)) = gallery.fields.get(index - 1) {
                    node.set_author_id(format!("draft:{name}"));
                }
            } else {
                node.set_author_id(format!("action:{target:?}"));
            }
            node.set_label(sanitize_accessible_text(&label));
            node.set_bounds(bounds);
            if let Some(reason) = gallery.unavailable(*target) {
                node.set_disabled();
                node.set_description(reason);
            }
            if let GalleryTarget::Row(index) = target {
                node.set_selected(*index == gallery.selected);
            }
            surface.push(id, node, focused);
        }
        Some(surface)
    }
}

impl Gallery {
    fn reconcile_current(&mut self, saved: Option<&ThemeSelection>) {
        self.entries
            .retain(|entry| entry.source != ThemeSource::Saved);
        self.current = 0;
        let Some(saved) = saved else { return };
        // Preferences own a palette snapshot, not a file ID. A changed file with
        // the same name must not appear to be the applied palette.
        if let Some(index) = self.entries.iter().position(|entry| {
            matches!(entry.source, ThemeSource::BuiltIn | ThemeSource::Local)
                && entry.name == saved.name
                && entry.theme.as_ref() == Some(&saved.theme)
        }) {
            self.current = index;
        } else {
            self.current = self.entries.len();
            self.entries.push(ThemeDescriptor::parsed(
                "saved".into(),
                saved.name.clone(),
                "Your applied palette; its original is not in this library".into(),
                ThemeSource::Saved,
                saved.theme.clone(),
            ));
        }
    }
    fn actions(&self) -> &'static [GalleryTarget] {
        if self.draft.is_some() {
            &[
                GalleryTarget::Apply,
                GalleryTarget::Export,
                GalleryTarget::Back,
            ]
        } else if self.local_filename().is_some() {
            &LOCAL_ACTIONS
        } else {
            &ACTIONS
        }
    }
    /// The file name behind the selected entry, when it is a local theme.
    fn local_filename(&self) -> Option<&str> {
        self.entries
            .get(self.selected)
            .filter(|entry| entry.source == ThemeSource::Local)?
            .id
            .strip_prefix("local:")
    }
    fn confirming(&self) -> bool {
        self.draft.is_none()
            && self.confirm_delete.is_some()
            && self.confirm_delete.as_deref()
                == self
                    .entries
                    .get(self.selected)
                    .map(|entry| entry.id.as_str())
    }
    fn unavailable(&self, target: GalleryTarget) -> Option<&'static str> {
        if matches!(target, GalleryTarget::Back | GalleryTarget::Row(_)) {
            return None;
        }
        if self.busy {
            return Some("Please wait for the current file operation.");
        }
        if matches!(
            target,
            GalleryTarget::Apply | GalleryTarget::Customize | GalleryTarget::Export
        ) && self.draft.is_none()
            && self
                .entries
                .get(self.selected)
                .is_none_or(|entry| entry.theme.is_none())
        {
            return Some("This file is invalid. Choose a valid theme to continue.");
        }
        None
    }
    fn selection(&self) -> Option<ThemeSelection> {
        self.draft
            .clone()
            .or_else(|| self.entries.get(self.selected)?.selection())
    }
    fn count(&self) -> usize {
        if self.draft.is_some() {
            self.fields.len() + 1
        } else {
            self.entries.len()
        }
    }
}
impl SettingsView {
    #[cfg(feature = "native-gui-test-hooks")]
    pub(super) fn gallery_snapshot(&self) -> serde_json::Value {
        self.gallery.as_ref().map_or(serde_json::Value::Null,|g|serde_json::json!({
            "count":g.count(),"selected":g.selected,"current":g.current,"busy":g.busy,"customizing":g.draft.is_some(),
            "builtin":g.entries.get(g.selected).filter(|e|e.source==ThemeSource::BuiltIn).map(|e|e.id.as_str()),
            "targets":g.targets.iter().map(|(target,bounds)|serde_json::json!({"id":format!("{target:?}"),"bounds":bounds.array()})).collect::<Vec<_>>(),
            "preview":g.preview.array(),
        }))
    }
    pub(super) fn gallery_summary(&self) -> Option<String> {
        let g = self.gallery.as_ref()?;
        let entry = g.entries.get(g.selected);
        Some(format!(
            "Themes. Current theme: {}. Preview: {}. {}. Enter: apply. Escape: restore. {}",
            g.entries.get(g.current).map_or("", |e| e.name.as_str()),
            entry.map_or("", |e| e.name.as_str()),
            entry.map_or("", |e| e.description.as_str()),
            g.notice
        ))
    }
    pub(crate) fn set_theme_context(&mut self, context: ThemeContext) {
        self.theme_context = Some(context);
    }
    pub(crate) fn theme_session(&self) -> Option<u64> {
        self.gallery.as_ref().map(|_| self.theme_generation)
    }
    pub(crate) fn take_theme_intent(&mut self) -> Option<ThemeIntent> {
        if self.gallery.is_some() {
            if let Some(edit) = self.pending.take() {
                self.edit_gallery_value(edit);
            }
        }
        self.pending_theme.take()
    }
    pub(crate) fn open_theme_gallery(&mut self) {
        if !self.is_open() {
            return;
        }
        let Some(context) = &self.theme_context else {
            self.set_status("Theme gallery is loading. Reopen Customizations to retry.");
            return;
        };
        self.theme_generation = self.theme_generation.wrapping_add(1);
        let mut gallery = Gallery::default();
        gallery.entries.push(ThemeDescriptor::parsed(
            "configuration".into(),
            "Use configuration".into(),
            "Follow the theme in your configuration".into(),
            ThemeSource::Configuration,
            context.configured.clone(),
        ));
        gallery.reconcile_current(context.saved.as_ref());
        gallery.selected = gallery.current;
        gallery.notice = "Loading theme library…".into();
        gallery.busy = true;
        self.gallery = Some(gallery);
        self.pending_theme = Some(ThemeIntent::Load);
        self.preedit.clear();
        self.pressed = None;
        self.focus = Focus::List;
        self.layout_dirty = true;
        self.reveal_focus = true;
    }
    pub(crate) fn theme_inventory(
        &mut self,
        entries: Vec<ThemeDescriptor>,
        limited: bool,
    ) {
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        let selected = gallery
            .entries
            .get(gallery.selected)
            .map(|entry| (entry.id.clone(), entry.selection()));
        let was_current = gallery.selected == gallery.current;
        gallery
            .entries
            .retain(|e| e.source == ThemeSource::Configuration);
        gallery.entries.extend(entries);
        gallery.reconcile_current(
            self.theme_context.as_ref().and_then(|c| c.saved.as_ref()),
        );
        gallery.selected = selected
            .as_ref()
            .and_then(|(id, _)| gallery.entries.iter().position(|e| &e.id == id))
            .unwrap_or(if was_current { gallery.current } else { 0 });
        let changed = gallery
            .entries
            .get(gallery.selected)
            .map(|entry| (entry.id.clone(), entry.selection()))
            != selected;
        gallery.notice = if limited {
            "Library limit reached; some files were omitted."
        } else {
            "Preview only · Enter applies · Esc restores"
        }
        .into();
        gallery.busy = false;
        gallery.confirm_delete = None;
        gallery.focus = gallery.focus.min(gallery.actions().len());
        self.pressed = None;
        self.layout_dirty = true;
        self.reveal_focus = true;
        if changed {
            self.gallery_preview();
        }
    }
    pub(crate) fn theme_removed(
        &mut self,
        entries: Vec<ThemeDescriptor>,
        limited: bool,
        kept_as: &str,
    ) {
        let Some(gallery) = &self.gallery else {
            return;
        };
        let position = gallery.selected;
        self.theme_inventory(entries, limited);
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        // Stay where the removed entry was instead of jumping to the top.
        gallery.selected = position.min(gallery.entries.len().saturating_sub(1));
        gallery.focus = 0;
        gallery.notice = format!("Removed. The file is kept as themes/{kept_as}");
        self.gallery_preview();
    }
    pub(crate) fn theme_added(&mut self, entry: ThemeDescriptor) {
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        let id = entry.id.clone();
        gallery.entries.retain(|e| e.id != id);
        gallery.entries.push(entry);
        gallery.reconcile_current(
            self.theme_context.as_ref().and_then(|c| c.saved.as_ref()),
        );
        gallery.selected = gallery
            .entries
            .iter()
            .position(|e| e.id == id)
            .unwrap_or(gallery.current);
        gallery.draft = None;
        gallery.original = None;
        gallery.fields.clear();
        gallery.busy = false;
        gallery.focus = 0;
        gallery.confirm_delete = None;
        gallery.notice = "Imported locally. Preview now; Apply to use it.".into();
        self.pressed = None;
        self.gallery_preview();
        self.layout_dirty = true;
        self.reveal_focus = true;
    }
    pub(crate) fn theme_notice(&mut self, message: &str, busy: bool) {
        if let Some(gallery) = &mut self.gallery {
            gallery.notice = message.into();
            gallery.busy = busy;
            self.layout_dirty = true;
        }
    }
    pub(super) fn gallery_target(&self, x: f32, y: f32) -> Option<Target> {
        if self.layout_dirty {
            return None;
        }
        self.gallery
            .as_ref()?
            .targets
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(t, _)| Target::Theme(*t))
    }
    pub(super) fn gallery_scroll(&mut self, delta: f32) {
        if let Some(gallery) = &mut self.gallery {
            if delta > 0.0 {
                gallery.first = gallery.first.saturating_add(1);
            } else {
                gallery.first = gallery.first.saturating_sub(1);
            }
            self.layout_dirty = true;
            self.reveal_focus = false;
            self.pressed = None;
        }
    }
    fn gallery_preview(&mut self) {
        let Some(gallery) = &self.gallery else {
            return;
        };
        if gallery.draft.is_none()
            && gallery
                .entries
                .get(gallery.selected)
                .is_some_and(|e| e.source == ThemeSource::Configuration)
        {
            self.pending_theme = Some(ThemeIntent::Preview(None));
        } else if let Some(selection) = gallery.selection() {
            self.pending_theme = Some(ThemeIntent::Preview(Some(selection)));
        }
    }
    fn gallery_back(&mut self) {
        if let Some(gallery) = &mut self.gallery {
            // Escape first withdraws a pending removal.
            if gallery.confirming() {
                gallery.confirm_delete = None;
                gallery.notice = "Theme kept.".into();
                self.layout_dirty = true;
                return;
            }
            if gallery.draft.take().is_some() {
                gallery.original = None;
                gallery.fields.clear();
                gallery.selected = gallery.source_selected;
                gallery.first = 0;
                gallery.focus = 0;
                self.gallery_preview();
                self.layout_dirty = true;
                return;
            }
        }
        self.gallery = None;
        self.pending_theme = Some(ThemeIntent::Cancel);
        self.layout_dirty = true;
        self.reveal_focus = true;
    }
    pub(super) fn gallery_key(
        &mut self,
        key: &Key,
        modifiers: ModifiersState,
        repeat: bool,
    ) {
        if matches!(key, Key::Named(NamedKey::Escape)) {
            self.gallery_back();
            return;
        }
        if self.width < self.font.max(10.0) * 22.0
            || self.height < self.font.max(10.0) * 17.0
        {
            return;
        }
        if modifiers.control_key() || modifiers.super_key() || modifiers.alt_key() {
            return;
        }
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        match key {
            Key::Named(NamedKey::Tab) => {
                let count = gallery.actions().len() + 1;
                gallery.focus = if modifiers.shift_key() {
                    (gallery.focus + count - 1) % count
                } else {
                    (gallery.focus + 1) % count
                };
            }
            Key::Named(
                NamedKey::ArrowDown
                | NamedKey::ArrowRight
                | NamedKey::ArrowUp
                | NamedKey::ArrowLeft
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::PageUp
                | NamedKey::PageDown,
            ) if gallery.focus == 0 => {
                let last = gallery.count().saturating_sub(1);
                let page = gallery.visible.max(1);
                gallery.selected = match key {
                    Key::Named(NamedKey::Home) => 0,
                    Key::Named(NamedKey::End) => last,
                    Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) => {
                        gallery.selected.saturating_sub(1)
                    }
                    Key::Named(NamedKey::PageUp) => gallery.selected.saturating_sub(page),
                    Key::Named(NamedKey::PageDown) => {
                        gallery.selected.saturating_add(page).min(last)
                    }
                    _ => (gallery.selected + 1).min(last),
                };
                if gallery.draft.is_none() {
                    gallery.confirm_delete = None;
                    self.gallery_preview();
                }
                self.reveal_focus = true;
            }
            Key::Named(NamedKey::Delete)
                if !repeat
                    && gallery.focus == 0
                    && gallery.draft.is_none()
                    && gallery.local_filename().is_some() =>
            {
                self.gallery_activate(GalleryTarget::Delete);
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) if !repeat => {
                let target = if gallery.focus == 0 {
                    if gallery.draft.is_some() {
                        GalleryTarget::Row(gallery.selected)
                    } else {
                        GalleryTarget::Apply
                    }
                } else if let Some(target) = gallery.actions().get(gallery.focus - 1) {
                    *target
                } else {
                    return;
                };
                self.gallery_activate(target);
            }
            _ => {}
        }
        self.layout_dirty = true;
    }
    pub(super) fn gallery_activate(&mut self, target: GalleryTarget) {
        if target == GalleryTarget::Back {
            self.gallery_back();
            return;
        }
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        if let GalleryTarget::Row(index) = target {
            if index >= gallery.count() {
                return;
            }
            gallery.selected = index;
            gallery.focus = 0;
            gallery.confirm_delete = None;
            if gallery.draft.is_some() {
                self.open_gallery_color();
            } else {
                self.gallery_preview();
            }
            self.layout_dirty = true;
            return;
        }
        if let Some(reason) = gallery.unavailable(target) {
            gallery.notice = reason.into();
            self.layout_dirty = true;
            return;
        }
        let confirmed = gallery.confirming();
        gallery.confirm_delete = None;
        match target {
            GalleryTarget::Delete if gallery.draft.is_none() => {
                let Some(filename) = gallery.local_filename().map(str::to_owned) else {
                    return;
                };
                let configured = self.theme_context.as_ref().is_some_and(|context| {
                    context
                        .configured_names
                        .iter()
                        .any(|name| names_theme_file(name, &filename))
                });
                if configured {
                    gallery.notice =
                        "config.toml uses this theme. Change it there first.".into();
                } else if confirmed {
                    self.pending_theme = Some(ThemeIntent::Remove(filename));
                } else {
                    gallery.confirm_delete =
                        gallery.entries.get(gallery.selected).map(|e| e.id.clone());
                    gallery.notice =
                        "Press Delete again to remove this theme. Esc keeps it.".into();
                }
            }
            GalleryTarget::Apply => {
                if let Some(draft) = &gallery.draft {
                    self.pending_theme = Some(ThemeIntent::SaveCopy(draft.clone()));
                } else if gallery
                    .entries
                    .get(gallery.selected)
                    .is_some_and(|e| e.source == ThemeSource::Configuration)
                {
                    self.pending_theme = Some(ThemeIntent::Apply(None));
                } else if let Some(selection) = gallery.selection() {
                    self.pending_theme = Some(ThemeIntent::Apply(Some(selection)));
                }
            }
            GalleryTarget::Customize if gallery.draft.is_none() => {
                if let Some(mut selection) = gallery.selection() {
                    while selection.name.len() > theme_gallery::MAX_NAME_BYTES - 5 {
                        selection.name.pop();
                    }
                    selection.name.push_str(" copy");
                    gallery.source_selected = gallery.selected;
                    gallery.original = Some(selection.clone());
                    gallery.fields = theme_gallery::editable_colors(&selection.theme)
                        .unwrap_or_default();
                    gallery.draft = Some(selection);
                    gallery.selected = 0;
                    gallery.first = 0;
                    gallery.focus = 0;
                    gallery.notice = "Arrows / wheel: browse colors · Enter: edit · Save copy: keep changes".into();
                }
            }
            GalleryTarget::Import if gallery.draft.is_none() => {
                self.pending_theme = Some(ThemeIntent::Import)
            }
            GalleryTarget::Export => {
                if let Some(selection) = gallery.selection() {
                    self.pending_theme = Some(ThemeIntent::Export(selection));
                }
            }
            GalleryTarget::Configuration if gallery.draft.is_none() => {
                self.pending_theme = Some(ThemeIntent::Apply(None))
            }
            GalleryTarget::Refresh if gallery.draft.is_none() => {
                self.pending_theme = Some(ThemeIntent::Load)
            }
            _ => {}
        }
        self.layout_dirty = true;
    }
    fn open_gallery_color(&mut self) {
        let Some(gallery) = &self.gallery else {
            return;
        };
        let Some(draft) = &gallery.draft else {
            return;
        };
        let Some(original) = &gallery.original else {
            return;
        };
        let (key, value, default, kind) = if gallery.selected == 0 {
            (
                "name".to_owned(),
                SettingValue::Text(draft.name.clone()),
                SettingValue::Text(original.name.clone()),
                SettingKind::Text {
                    max_bytes: theme_gallery::MAX_NAME_BYTES,
                    allow_empty: false,
                },
            )
        } else {
            let Some((key, color)) = gallery.fields.get(gallery.selected - 1) else {
                return;
            };
            let default = theme_gallery::editable_colors(&original.theme)
                .ok()
                .and_then(|fields| fields.into_iter().find(|(id, _)| id == key))
                .map_or(*color, |(_, color)| color);
            (
                key.clone(),
                SettingValue::Color(*color),
                SettingValue::Color(default),
                SettingKind::Color { alpha: true },
            )
        };
        let Ok(id) = SettingId::new(format!("themes.{key}")) else {
            return;
        };
        let entry = SettingDescriptor {
            id,
            owner: SettingOwner::Core,
            section: Section::Customizations,
            label: key.replace('-', " "),
            description: "Edit your theme copy".into(),
            keywords: vec![],
            kind,
            value,
            default,
            origin: ValueOrigin::User,
            availability: Availability::Available,
            scope: ChangeScope::Immediate,
        };
        let revision = self.catalog.as_ref().map_or(0, Catalog::revision);
        let Ok(catalog) = Catalog::new(revision, vec![entry]) else {
            return;
        };
        self.theme_editor_backup = self.catalog.take().zip(self.view.take());
        self.view = Some(ViewState::new(&catalog, 1));
        self.catalog = Some(catalog);
        self.open_color();
        if self.color_editor.is_none() {
            self.restore_gallery_catalog();
        }
    }
    pub(super) fn restore_gallery_catalog(&mut self) {
        if self.theme_editor_backup.is_none() {
            return;
        }
        // Resolve Reset while the single-field catalogue still supplies its default.
        if let Some(edit) = self.pending.take() {
            let edit = if matches!(edit.change, Change::Reset) {
                self.catalog
                    .as_ref()
                    .and_then(|catalog| catalog.get(&edit.id))
                    .map(|entry| Edit {
                        change: Change::Set(entry.default.clone()),
                        ..edit.clone()
                    })
                    .unwrap_or(edit)
            } else {
                edit
            };
            self.pending = Some(edit);
        }
        if let Some((catalog, view)) = self.theme_editor_backup.take() {
            self.catalog = Some(catalog);
            self.view = Some(view);
        }
    }
    fn edit_gallery_value(&mut self, edit: Edit) {
        let Some(key) = edit.id.as_str().strip_prefix("themes.") else {
            self.pending = Some(edit);
            return;
        };
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        let Some(draft) = &mut gallery.draft else {
            return;
        };
        match edit.change {
            Change::Set(SettingValue::Text(name))
                if key == "name" && theme_gallery::valid_name(&name) =>
            {
                draft.name = name
            }
            Change::Set(SettingValue::Color(color)) => {
                if let Ok(theme) = theme_gallery::edit_color(&draft.theme, key, color) {
                    draft.theme = theme;
                }
            }
            _ => {
                gallery.notice = "Enter a valid theme name or color.".into();
                return;
            }
        }
        gallery.fields = theme_gallery::editable_colors(&draft.theme).unwrap_or_default();
        self.gallery_preview();
        self.layout_dirty = true;
    }
    pub(super) fn prepare_gallery(&mut self, viewport: Rect) {
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        let f = self.font.max(10.0);
        let pad = 16.0;
        let width = (viewport.width - pad * 2.0).clamp(0.0, 1200.0);
        let card = Rect {
            x: (viewport.width - width) * 0.5,
            y: pad,
            width,
            height: (viewport.height - pad * 2.0).max(0.0),
        };
        self.geometry = Geometry {
            viewport,
            card,
            status: Rect {
                x: card.x + pad,
                y: card.y + card.height - f * 3.0,
                width: (card.width - pad * 2.0).max(0.0),
                height: f * 2.7,
            },
            ..Geometry::default()
        };
        let wide = card.width >= f * 52.0;
        let columns = if wide { 4 } else { 2 };
        let action_rows = gallery.actions().len().div_ceil(columns);
        let body = Rect {
            x: card.x + pad,
            y: card.y + f * 3.5,
            width: (card.width - pad * 2.0).max(0.0),
            height: (card.height - f * (6.5 + action_rows as f32 * 1.9) - 8.0).max(0.0),
        };
        gallery.list = Rect {
            width: if wide { body.width * 0.39 } else { body.width },
            height: if wide { body.height } else { body.height * 0.6 },
            ..body
        };
        gallery.preview = if wide {
            Rect {
                x: body.x + gallery.list.width + pad,
                width: (body.width - gallery.list.width - pad).max(0.0),
                ..body
            }
        } else {
            Rect {
                y: body.y + gallery.list.height + 8.0,
                height: (body.height - gallery.list.height - 8.0).max(0.0),
                ..body
            }
        };
        let row_h = if gallery.draft.is_some() {
            f * 2.0
        } else {
            f * 5.0
        };
        gallery.visible = (gallery.list.height / row_h).floor().max(0.0) as usize;
        if self.reveal_focus {
            if gallery.selected < gallery.first {
                gallery.first = gallery.selected;
            }
            if gallery.selected >= gallery.first + gallery.visible {
                gallery.first = gallery
                    .selected
                    .saturating_sub(gallery.visible.saturating_sub(1));
            }
        }
        gallery.first = gallery
            .first
            .min(gallery.count().saturating_sub(gallery.visible.max(1)));
        gallery.targets.clear();
        for index in gallery.first..(gallery.first + gallery.visible).min(gallery.count())
        {
            gallery.targets.push((
                GalleryTarget::Row(index),
                Rect {
                    y: gallery.list.y + (index - gallery.first) as f32 * row_h,
                    height: row_h - 6.0,
                    ..gallery.list
                },
            ));
        }
        let width = (body.width - (columns - 1) as f32 * 8.0) / columns as f32;
        let top = body.y + body.height + f * 0.5;
        if card.width < f * 22.0 || card.height < f * 17.0 {
            // The compact fallback reserves its bottom edge for the Back button.
            self.geometry.status = Rect::default();
            gallery.targets.clear();
            gallery.targets.push((
                GalleryTarget::Back,
                Rect {
                    x: card.x + 8.0,
                    y: (card.y + card.height - f * 2.0).max(card.y),
                    width: (card.width - 16.0).max(0.0),
                    height: (f * 1.6).min(card.height),
                },
            ));
            gallery.notice = "Enlarge the window to browse themes. Esc returns.".into();
            gallery.preview = Rect::default();
            self.layout_dirty = false;
            self.reveal_focus = false;
            return;
        }
        for (index, target) in gallery.actions().iter().enumerate() {
            gallery.targets.push((
                *target,
                Rect {
                    x: body.x + (index % columns) as f32 * (width + 8.0),
                    y: top + (index / columns) as f32 * f * 1.9,
                    width: width.max(0.0),
                    height: f * 1.65,
                },
            ));
        }
        self.layout_dirty = false;
        self.reveal_focus = false;
    }
    pub(super) fn paint_gallery(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let Some(gallery) = &self.gallery else {
            return;
        };
        let g = self.geometry;
        let f = self.font.max(10.0);
        card_surface(canvas, g.card, theme, g.viewport);
        shortcut_hint(canvas, g.status,
            "Arrows: preview | Tab: focus | Enter: select | Esc / Backspace / Alt+Left: back",
            f * 0.73, theme, g.card);
        label(
            canvas,
            Rect {
                x: g.card.x + 16.0,
                y: g.card.y + 12.0,
                width: g.card.width - 32.0,
                height: f * 1.5,
            },
            if gallery.draft.is_some() {
                "Customize theme copy"
            } else {
                "Themes"
            },
            f * 1.1,
            theme.text,
            true,
            g.card,
        );
        label(
            canvas,
            Rect {
                x: g.card.x + 16.0,
                y: g.card.y + f * 2.1,
                width: g.card.width - 32.0,
                height: f * 1.2,
            },
            &gallery.notice,
            f * 0.73,
            theme.muted_text,
            false,
            g.card,
        );
        for (target, bounds) in &gallery.targets {
            if let GalleryTarget::Row(index) = target {
                let current = gallery.draft.is_none() && *index == gallery.current;
                let row_theme = if current {
                    current_row_theme(theme)
                } else {
                    theme
                };
                control(
                    canvas,
                    *bounds,
                    *index == gallery.selected && gallery.focus == 0,
                    row_theme,
                    gallery.list,
                );
                if let Some(draft) = &gallery.draft {
                    let (name, value) = if *index == 0 {
                        ("Name".into(), draft.name.clone())
                    } else {
                        let (key, color) = &gallery.fields[index - 1];
                        (
                            key.replace('-', " "),
                            format!(
                                "#{:02x}{:02x}{:02x}{:02x}",
                                color[0], color[1], color[2], color[3]
                            ),
                        )
                    };
                    label(
                        canvas,
                        *bounds,
                        &format!("{name}  {value}"),
                        f * 0.77,
                        theme.text,
                        false,
                        gallery.list,
                    );
                } else if let Some(entry) = gallery.entries.get(*index) {
                    let badge_width = if current { f * 8.3 } else { 0.0 };
                    if current {
                        rounded_fill(
                            canvas,
                            Rect {
                                x: bounds.x + 3.0,
                                y: bounds.y + 8.0,
                                width: 3.0,
                                height: (bounds.height - 16.0).max(0.0),
                            },
                            1.5,
                            row_theme.accent,
                            gallery.list,
                        );
                        let badge = Rect {
                            x: bounds.x + bounds.width - badge_width - 8.0,
                            y: bounds.y + 6.0,
                            width: badge_width,
                            height: f * 1.35,
                        };
                        rounded_surface(canvas, badge, row_theme.accent, gallery.list);
                        label(
                            canvas,
                            badge,
                            "Current theme",
                            f * 0.73,
                            automexia_ui_model::ensure_contrast(
                                theme.background,
                                row_theme.accent,
                                4.55,
                            ),
                            true,
                            gallery.list,
                        );
                    }
                    label(
                        canvas,
                        Rect {
                            x: bounds.x + 8.0,
                            width: (bounds.width - badge_width - 24.0).max(0.0),
                            height: f * 1.5,
                            ..*bounds
                        },
                        &entry.name,
                        f * 0.95,
                        row_theme.text,
                        true,
                        gallery.list,
                    );
                    let mode = if entry.appearance
                        == rio_backend::config::theme::AppearanceTheme::Light
                    {
                        "Light"
                    } else {
                        "Dark"
                    };
                    let metadata = match &entry.validation {
                        ValidationStatus::Invalid(_) => "Invalid file".into(),
                        ValidationStatus::LowContrast => {
                            format!("{mode} · {} · Low contrast", entry.source.label())
                        }
                        ValidationStatus::Valid => {
                            format!("{mode} · {}", entry.source.label())
                        }
                    };
                    label(
                        canvas,
                        Rect {
                            x: bounds.x + 8.0,
                            width: (bounds.width - 16.0).max(0.0),
                            y: bounds.y + f * 1.6,
                            height: f,
                        },
                        &metadata,
                        f * 0.69,
                        row_theme.muted_text,
                        false,
                        gallery.list,
                    );
                    for (swatch, color) in entry.palette_preview.iter().enumerate() {
                        let mut dot = Rect {
                            x: bounds.x + 12.0 + swatch as f32 * f * 1.6,
                            y: bounds.y + f * 3.0,
                            width: f * 1.2,
                            height: f * 0.7,
                        };
                        // A swatch close to the card colour, usually the
                        // theme's own background, needs a ring to be seen.
                        if swatch_needs_ring(*color, row_theme.background) {
                            rounded_surface(
                                canvas,
                                dot,
                                row_theme.muted_text,
                                gallery.list,
                            );
                            dot = Rect {
                                x: dot.x + 1.0,
                                y: dot.y + 1.0,
                                width: (dot.width - 2.0).max(0.0),
                                height: (dot.height - 2.0).max(0.0),
                            };
                        }
                        rounded_surface(canvas, dot, *color, gallery.list);
                    }
                }
            } else {
                let index = gallery
                    .actions()
                    .iter()
                    .position(|a| a == target)
                    .unwrap_or(0);
                let enabled = gallery.unavailable(*target).is_none();
                let (caption, key) = match target {
                    GalleryTarget::Apply => {
                        if gallery.draft.is_some() {
                            ("Save copy", "")
                        } else {
                            ("Apply", "Enter")
                        }
                    }
                    GalleryTarget::Customize => ("Customize", ""),
                    GalleryTarget::Import => ("Import…", ""),
                    GalleryTarget::Export => ("Export…", ""),
                    GalleryTarget::Configuration => ("Use configuration", ""),
                    GalleryTarget::Refresh => ("Refresh", ""),
                    GalleryTarget::Delete if gallery.confirming() => {
                        ("Confirm delete", "")
                    }
                    GalleryTarget::Delete => ("Delete", ""),
                    GalleryTarget::Back => {
                        if gallery.draft.is_some() {
                            ("Cancel copy", "Esc")
                        } else {
                            ("Back", "Esc")
                        }
                    }
                    _ => ("", ""),
                };
                action_button(
                    canvas,
                    *bounds,
                    (caption, key),
                    f,
                    (gallery.focus == index + 1, enabled),
                    theme,
                    g.card,
                );
            }
        }
        if gallery.count() > gallery.visible && gallery.visible > 0 {
            let track = gallery.list;
            let height = (track.height * gallery.visible as f32 / gallery.count() as f32)
                .max(8.0)
                .min(track.height);
            let travel = (track.height - height).max(0.0);
            let offset = travel * gallery.first as f32
                / (gallery.count() - gallery.visible).max(1) as f32;
            rounded_surface(
                canvas,
                Rect {
                    x: track.x + track.width - 4.0,
                    y: track.y + offset,
                    width: 3.0,
                    height,
                },
                theme.muted_text,
                track,
            );
        }
        if let Some(selection) = gallery.selection() {
            let c = selection.theme.colors;
            let p = gallery.preview;
            rounded_surface(canvas, p, c.background.0, g.card);
            let caption = Rect {
                x: p.x + 8.0,
                y: (p.y + p.height - f * 2.6).max(p.y),
                width: (p.width - 16.0).max(0.0),
                height: f * 2.3,
            };
            let rows = [
                ("  Terminal preview", c.foreground, true),
                ("", c.foreground, false),
                ("  λ git status", c.cyan, false),
                ("  On branch main", c.foreground, false),
                ("  ✓ Working tree clean", c.green, false),
                ("  warning: example message", c.yellow, false),
                ("  error: example message", c.red, false),
                ("  const theme = 'your style'", c.magenta, false),
            ];
            for (index, (text, color, bold)) in rows.iter().enumerate() {
                let row = Rect {
                    y: p.y + 12.0 + index as f32 * f * 1.7,
                    height: f * 1.6,
                    ..p
                };
                // Keep complete sample lines above the caption in compact layouts.
                if row.y + row.height > caption.y - 4.0 {
                    break;
                }
                label(canvas, row, text, f * 0.83, *color, *bold, p);
            }
            let contrast = theme_gallery::text_contrast(&selection.theme);
            let note = if contrast < 4.5 {
                "Low text/selection contrast: adjust your colors."
            } else if self.theme_context.as_ref().is_some_and(|c| c.font_colors) {
                "Your custom font colors still take precedence."
            } else {
                "Palette preview · your terminal updates instantly"
            };
            label(
                canvas,
                caption,
                note,
                f * 0.68,
                automexia_ui_model::ensure_contrast(
                    theme.muted_text,
                    c.background.0,
                    4.55,
                ),
                false,
                p,
            );
        } else if let Some(entry) = gallery.entries.get(gallery.selected) {
            if let ValidationStatus::Invalid(error) = &entry.validation {
                label(
                    canvas,
                    gallery.preview,
                    error,
                    f * 0.8,
                    theme.text,
                    false,
                    gallery.preview,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gallery() -> SettingsView {
        let mut view = SettingsView::default();
        view.fit(1000.0, 800.0, 16.0);
        let base = rio_backend::config::Config::default();
        let catalog =
            crate::settings_catalog::catalog(1, &base, &Default::default(), &[]).unwrap();
        view.open_with_section(catalog, Some(Section::Customizations));
        view.set_theme_context(ThemeContext {
            configured_names: Vec::new(),
            configured: Theme {
                colors: base.colors,
            },
            saved: None,
            font_colors: false,
        });
        view.open_theme_gallery();
        assert!(matches!(view.take_theme_intent(), Some(ThemeIntent::Load)));
        view.theme_inventory(theme_gallery::builtins(), false);
        view
    }
    fn key(view: &mut SettingsView, key: NamedKey) {
        view.key(&Key::Named(key), None, ModifiersState::empty(), false);
    }
    fn with_local_theme() -> (SettingsView, ThemeDescriptor) {
        let mut view = gallery();
        let mut library = theme_gallery::builtins();
        let mine = ThemeDescriptor::parsed(
            "local:user-mine-1.toml".into(),
            "Mine".into(),
            "Your local palette".into(),
            ThemeSource::Local,
            library[0].theme.clone().unwrap(),
        );
        library.push(mine.clone());
        view.theme_inventory(library, false);
        let index = view.gallery.as_ref().unwrap().entries.len() - 1;
        view.gallery_activate(GalleryTarget::Row(index));
        view.take_theme_intent();
        (view, mine)
    }
    fn offers_delete(view: &SettingsView) -> bool {
        view.gallery
            .as_ref()
            .unwrap()
            .actions()
            .contains(&GalleryTarget::Delete)
    }
    #[test]
    fn only_a_local_theme_offers_delete_and_it_takes_two_presses() {
        let (mut view, _) = with_local_theme();
        assert!(offers_delete(&view));
        view.gallery_activate(GalleryTarget::Delete);
        assert!(view.take_theme_intent().is_none());
        assert!(view.gallery.as_ref().unwrap().confirming());
        // Escape withdraws the request and leaves the gallery open.
        key(&mut view, NamedKey::Escape);
        assert!(view.gallery.as_ref().is_some_and(|g| !g.confirming()));
        key(&mut view, NamedKey::Delete);
        key(&mut view, NamedKey::Delete);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Remove(file)) if file == "user-mine-1.toml"
        ));
        // Moving away withdraws it too, and a built-in theme cannot be deleted.
        view.gallery_activate(GalleryTarget::Delete);
        view.gallery_activate(GalleryTarget::Row(1));
        assert!(!offers_delete(&view));
        view.take_theme_intent();
        view.gallery_activate(GalleryTarget::Delete);
        assert!(view.take_theme_intent().is_none());
    }
    #[test]
    fn a_theme_named_in_the_configuration_is_not_deleted() {
        for configured in ["user-mine-1", "user-mine-1.toml"] {
            let (mut view, _) = with_local_theme();
            view.theme_context.as_mut().unwrap().configured_names =
                vec![configured.into()];
            view.gallery_activate(GalleryTarget::Delete);
            view.gallery_activate(GalleryTarget::Delete);
            assert!(view.take_theme_intent().is_none(), "{configured}");
            assert!(view
                .gallery
                .as_ref()
                .unwrap()
                .notice
                .contains("config.toml uses this theme"));
        }
    }
    #[test]
    fn after_a_removal_the_selection_stays_in_place_and_focus_is_valid() {
        let (mut view, mine) = with_local_theme();
        let position = view.gallery.as_ref().unwrap().selected;
        // Focus the last button, which the next inventory no longer offers.
        view.gallery.as_mut().unwrap().focus = 8;
        view.theme_removed(theme_gallery::builtins(), false, "user-mine-1.toml.removed");
        let g = view.gallery.as_ref().unwrap();
        assert!(g.entries.iter().all(|entry| entry.id != mine.id));
        assert_eq!(g.selected, position - 1);
        assert_eq!(g.focus, 0);
        assert!(g.notice.ends_with("themes/user-mine-1.toml.removed"));
        key(&mut view, NamedKey::Enter);
    }
    #[test]
    fn a_swatch_that_would_vanish_into_its_card_gets_a_ring() {
        for entry in theme_gallery::builtins() {
            let theme = UiTheme::from_colors(&entry.theme.unwrap().colors);
            assert!(swatch_needs_ring(theme.background, theme.background));
            assert!(
                !swatch_needs_ring(theme.text, theme.background),
                "{}",
                entry.name
            );
        }
    }

    #[test]
    fn gallery_applied_theme_uses_one_stable_library_row() {
        let library = theme_gallery::builtins();
        for entry in &library {
            let mut view = gallery();
            view.theme_context.as_mut().unwrap().saved = entry.selection();
            view.open_theme_gallery();
            view.take_theme_intent();
            view.theme_inventory(library.clone(), false);
            let gallery = view.gallery.as_ref().unwrap();
            let ids: Vec<_> = gallery.entries.iter().map(|e| e.id.as_str()).collect();
            let expected: Vec<_> = std::iter::once("configuration")
                .chain(library.iter().map(|e| e.id.as_str()))
                .collect();
            assert_eq!(
                ids, expected,
                "saved choice must not duplicate or reorder the library"
            );
            assert_eq!(gallery.entries[gallery.selected].id, entry.id);
            assert_eq!(gallery.current, gallery.selected);
        }
    }
    #[test]
    fn gallery_current_marker_does_not_follow_preview_or_customize() {
        let mut view = gallery();
        let saved = theme_gallery::builtins()[0].selection();
        view.theme_context.as_mut().unwrap().saved = saved.clone();
        view.open_theme_gallery();
        view.theme_inventory(theme_gallery::builtins(), false);
        view.take_theme_intent();
        key(&mut view, NamedKey::ArrowDown);
        assert_eq!(view.gallery.as_ref().unwrap().current, 1);
        assert_eq!(view.gallery.as_ref().unwrap().selected, 2);
        assert!(
            matches!(view.take_theme_intent(), Some(ThemeIntent::Preview(Some(s))) if s.name == "Solar Dusk")
        );
        view.gallery_activate(GalleryTarget::Customize);
        assert_eq!(view.gallery.as_ref().unwrap().current, 1);
        key(&mut view, NamedKey::Escape);
        assert_eq!(view.gallery.as_ref().unwrap().selected, 2);
        view.gallery_activate(GalleryTarget::Apply);
        assert!(
            matches!(view.take_theme_intent(), Some(ThemeIntent::Apply(Some(s))) if s.name == "Solar Dusk")
        );
        // Only Application may commit the selection after successful persistence.
        assert_eq!(view.theme_context.as_ref().unwrap().saved, saved);
        assert_eq!(view.gallery.as_ref().unwrap().current, 1);
        key(&mut view, NamedKey::Escape);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Cancel)
        ));
        view.open_theme_gallery();
        view.theme_inventory(theme_gallery::builtins(), false);
        assert_eq!(view.gallery.as_ref().unwrap().selected, 1);
    }
    #[test]
    fn gallery_configuration_remains_current_until_an_override_is_applied() {
        let mut view = gallery();
        key(&mut view, NamedKey::ArrowDown);
        assert_eq!(view.gallery.as_ref().unwrap().current, 0);
        view.gallery_activate(GalleryTarget::Configuration);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Apply(None))
        ));
        assert!(view.theme_context.as_ref().unwrap().saved.is_none());
    }
    #[test]
    fn gallery_current_matches_name_and_palette_and_survives_missing_sources() {
        let mut view = gallery();
        let mut local = theme_gallery::builtins().remove(0);
        local.id = "local:workspace.toml".into();
        local.name = "Workspace".into();
        local.source = ThemeSource::Local;
        let saved = local.selection();
        view.theme_context.as_mut().unwrap().saved = saved.clone();
        view.open_theme_gallery();
        let mut renamed = local.clone();
        renamed.name = "Different name".into();
        let mut changed = local.clone();
        changed.theme = theme_gallery::builtins().remove(1).theme;
        let invalid = ThemeDescriptor::invalid(
            local.id.clone(),
            local.name.clone(),
            "Invalid colors".into(),
        );
        for library in [vec![], vec![renamed], vec![changed], vec![invalid]] {
            view.theme_inventory(library, false);
            let g = view.gallery.as_ref().unwrap();
            assert_eq!(g.entries[g.current].id, "saved");
            assert_eq!(g.entries[g.current].selection(), saved);
            assert_eq!(
                g.entries
                    .iter()
                    .filter(|e| e.source == ThemeSource::Saved)
                    .count(),
                1
            );
        }
        view.theme_inventory(vec![local.clone()], false);
        let g = view.gallery.as_ref().unwrap();
        assert_eq!(g.entries.len(), 2);
        assert_eq!(g.entries[g.current].id, local.id);
        assert_eq!(g.selected, g.current);
        view.theme_inventory(vec![], false);
        let g = view.gallery.as_ref().unwrap();
        assert_eq!(g.entries[g.current].id, "saved");
        assert_eq!(g.selected, g.current);
        view.theme_added(local.clone());
        let g = view.gallery.as_ref().unwrap();
        assert_eq!(g.entries.len(), 2);
        assert_eq!(g.entries[g.current].id, local.id);
        assert_eq!(g.selected, g.current);
    }
    #[test]
    fn gallery_refresh_keeps_preview_identity_when_current_source_changes() {
        let mut view = gallery();
        let mut library = theme_gallery::builtins();
        let saved = library[0].selection();
        view.theme_context.as_mut().unwrap().saved = saved.clone();
        view.open_theme_gallery();
        view.theme_inventory(library.clone(), false);
        view.take_theme_intent();
        library[0].theme = library[1].theme.clone();
        view.theme_inventory(library.clone(), false);
        let g = view.gallery.as_ref().unwrap();
        assert_eq!(g.selected, 1);
        assert_eq!(g.entries[g.current].selection(), saved);
        assert_ne!(g.selected, g.current);
        assert!(
            matches!(view.take_theme_intent(), Some(ThemeIntent::Preview(selection)) if selection == library[0].selection())
        );
        // Replacing an earlier entry during import must also recalculate indices.
        view.theme_added(library[0].clone());
        let g = view.gallery.as_ref().unwrap();
        assert_eq!(g.entries[g.current].selection(), saved);
        assert_eq!(g.entries[g.selected].id, library[0].id);
        assert_ne!(g.current, g.selected);
    }
    #[test]
    fn gallery_current_palette_preserves_text_and_indicator_contrast() {
        for entry in theme_gallery::builtins() {
            let base = UiTheme::from_colors(&entry.theme.unwrap().colors);
            let row = current_row_theme(base);
            assert_ne!(row.background, base.background);
            assert_eq!(row.background[3], 1.0);
            for ink in [row.text, row.muted_text] {
                assert!(automexia_ui_model::contrast_ratio(ink, row.background) >= 4.5);
            }
            for marker in [row.accent, row.outline] {
                assert!(
                    automexia_ui_model::contrast_ratio(marker, row.background) >= 3.0
                );
            }
            let badge_ink =
                automexia_ui_model::ensure_contrast(base.background, row.accent, 4.55);
            assert!(automexia_ui_model::contrast_ratio(badge_ink, row.accent) >= 4.5);
        }
    }
    #[test]
    fn menu_back_leaves_gallery_and_cancels_preview_once() {
        for (key, modifiers) in [
            (NamedKey::ArrowLeft, ModifiersState::ALT),
            (NamedKey::Backspace, ModifiersState::empty()),
        ] {
            let mut view = gallery();
            view.key(&Key::Named(key), None, modifiers, false);
            assert!(view.gallery.is_none());
            assert!(view.is_category_root());
            assert!(matches!(
                view.take_theme_intent(),
                Some(ThemeIntent::Cancel)
            ));
            view.key(&Key::Named(key), None, modifiers, true);
            assert!(view.is_open());
            view.key(&Key::Named(key), None, modifiers, false);
            assert!(!view.is_open());
        }
    }
    #[test]
    fn gallery_cannot_open_after_settings_closes() {
        let mut view = gallery();
        view.close();
        view.open_theme_gallery();
        assert!(view.theme_session().is_none());
        assert!(!matches!(view.take_theme_intent(), Some(ThemeIntent::Load)));
    }
    #[test]
    fn gallery_arrows_preview_enter_applies_escape_restores_without_setting_edits() {
        let mut view = gallery();
        key(&mut view, NamedKey::ArrowDown);
        assert!(
            matches!(view.take_theme_intent(),Some(ThemeIntent::Preview(Some(s))) if s.name=="Aurora Night")
        );
        assert!(view.take_edit().is_none());
        for _ in 0..8 {
            key(&mut view, NamedKey::Tab);
        }
        assert_eq!(view.gallery.as_ref().unwrap().focus, 0);
        key(&mut view, NamedKey::Enter);
        assert!(
            matches!(view.take_theme_intent(),Some(ThemeIntent::Apply(Some(s))) if s.name=="Aurora Night")
        );
        key(&mut view, NamedKey::Escape);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Cancel)
        ));
        assert!(view.theme_session().is_none());
        assert!(view.is_open());
    }
    #[test]
    fn gallery_copy_uses_existing_color_editor_and_never_mutates_builtin() {
        let mut view = gallery();
        key(&mut view, NamedKey::ArrowDown);
        view.take_theme_intent();
        let original = view.gallery.as_ref().unwrap().entries[1].theme.clone();
        view.gallery_activate(GalleryTarget::Customize);
        key(&mut view, NamedKey::Enter);
        assert!(view.color_editor.is_some());
        assert!(view.paste_color("My palette"));
        view.activate_color(ColorFocus::Apply);
        assert!(
            matches!(view.take_theme_intent(),Some(ThemeIntent::Preview(Some(s))) if s.name=="My palette")
        );
        key(&mut view, NamedKey::ArrowDown);
        key(&mut view, NamedKey::Enter);
        assert!(view.paste_color("#123456"));
        view.activate_color(ColorFocus::Apply);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Preview(Some(_)))
        ));
        assert_eq!(view.gallery.as_ref().unwrap().entries[1].theme, original);
        assert!(view.theme_editor_backup.is_none());
        view.gallery_activate(GalleryTarget::Apply);
        assert!(
            matches!(view.take_theme_intent(),Some(ThemeIntent::SaveCopy(s)) if s.name=="My palette")
        );
        key(&mut view, NamedKey::Escape);
        assert!(view.gallery.as_ref().unwrap().draft.is_none());
        view.take_theme_intent();
        key(&mut view, NamedKey::Escape);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Cancel)
        ));
    }
    #[test]
    fn gallery_refresh_previews_changed_or_removed_local_selection() {
        let mut view = gallery();
        let mut local = theme_gallery::builtins().remove(0);
        local.id = "local:example.toml".into();
        local.source = ThemeSource::Local;
        view.theme_added(local.clone());
        view.take_theme_intent();
        local.theme = theme_gallery::builtins().remove(1).theme;
        let expected = local.selection();
        view.theme_inventory(vec![local], false);
        assert!(
            matches!(view.take_theme_intent(), Some(ThemeIntent::Preview(selection)) if selection == expected)
        );
        view.theme_inventory(theme_gallery::builtins(), false);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Preview(None))
        ));
    }
    #[test]
    fn gallery_after_reset_all_accepts_valid_themes_but_rejects_invalid_files() {
        let mut view = gallery();
        view.theme_added(ThemeDescriptor::invalid(
            "bad".into(),
            "Broken".into(),
            "Invalid colors".into(),
        ));
        assert!(view.take_theme_intent().is_none());
        view.gallery_activate(GalleryTarget::Apply);
        assert!(view.take_theme_intent().is_none());
        view.gallery_activate(GalleryTarget::Row(1));
        view.take_theme_intent();
        view.set_restore_available(true);
        view.gallery_activate(GalleryTarget::Apply);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Apply(Some(_)))
        ));
        view.gallery_activate(GalleryTarget::Configuration);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Apply(None))
        ));
        view.gallery_activate(GalleryTarget::Customize);
        assert!(view.gallery.as_ref().unwrap().draft.is_some());
        view.gallery_activate(GalleryTarget::Apply);
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::SaveCopy(_))
        ));
        view.gallery_back();
        view.take_theme_intent();
        view.gallery_back();
        assert!(matches!(
            view.take_theme_intent(),
            Some(ThemeIntent::Cancel)
        ));
    }
    #[test]
    fn gallery_layout_and_scrolling_keep_targets_within_viewport() {
        for (w, h, f) in [
            (1920.0, 1080.0, 16.0),
            (1000.0, 800.0, 16.0),
            (500.0, 700.0, 16.0),
            (900.0, 640.0, 24.0),
        ] {
            let mut view = gallery();
            view.fit(w, h, f);
            view.prepare_gallery(Rect {
                x: 0.0,
                y: 0.0,
                width: w,
                height: h,
            });
            let gallery = view.gallery.as_ref().unwrap();
            assert!(gallery.visible > 0);
            assert!(view.geometry.card.width <= 1200.0);
            if w > 1200.0 {
                assert!(view.geometry.card.x >= (w - 1200.0) * 0.5);
            }
            for (_, r) in &gallery.targets {
                assert!(
                    r.x >= 0.0 && r.y >= 0.0 && r.x + r.width <= w && r.y + r.height <= h,
                    "{r:?}"
                );
                assert!(r.y + r.height <= view.geometry.status.y);
            }
            key(&mut view, NamedKey::End);
            view.prepare_gallery(Rect {
                x: 0.0,
                y: 0.0,
                width: w,
                height: h,
            });
            let gallery = view.gallery.as_ref().unwrap();
            let last = gallery.count() - 1;
            assert!(gallery
                .targets
                .iter()
                .any(|(t, _)| *t == GalleryTarget::Row(last)));
            for (target, rect) in &gallery.targets {
                if matches!(target, GalleryTarget::Row(_)) {
                    assert!(
                        rect.y >= gallery.list.y
                            && rect.y + rect.height
                                <= gallery.list.y + gallery.list.height + 0.01,
                        "keyboard End must reveal entire theme cards"
                    );
                }
            }
        }
    }

    #[test]
    fn gallery_compact_back_target_does_not_overlap_footer_hints() {
        let mut view = gallery();
        view.fit(320.0, 240.0, 16.0);
        view.prepare_gallery(Rect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 240.0,
        });
        let gallery = view.gallery.as_ref().unwrap();
        assert_eq!(gallery.targets.len(), 1);
        assert_eq!(gallery.targets[0].0, GalleryTarget::Back);
        assert_eq!(view.geometry.status.height, 0.0);
    }
}
