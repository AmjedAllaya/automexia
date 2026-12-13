//! Terminal half of Automexia's output structure engine.
//!
//! `automexia_ui_model::output_structure` recognises *shapes* in logical rows
//! and returns byte ranges tagged with a [`FieldRole`]. This module owns what
//! the renderer does with them:
//!
//! * [`OutputAccents`] – a flat, bounded store of per-physical-row column spans
//!   (a field that crosses a soft wrap becomes one span per physical row).
//! * [`OutputStructure`] – the reusable analysis scratch the classification
//!   pass feeds, one logical row at a time.
//! * [`StructureInk`] – role → color and weight, derived from the active
//!   [`UiTheme`] so light and dark palettes stay legible, honoring the
//!   `[presentation.structure]` switches.
//!
//! Nothing here rewrites terminal text. Painting only recolors default-style
//! cells, so colors an application chose always win. A credential prompt also
//! gets an [`OutputIcon`]: one glyph the renderer draws over an empty cell after
//! the prompt, in the frame it paints, never in the terminal's grid.

use automexia_ui_model::output_structure::{
    Analyzer, CredentialKind, Field, FieldRole, RoleGroup,
};
use automexia_ui_model::{ensure_contrast, MIN_TEXT_CONTRAST};
use rio_backend::config::presentation::StructureAppearance;

use crate::renderer::ui_theme::UiTheme;

/// Minimum contrast for deliberately quiet text (timestamps, separators).
/// Quieter than [`MIN_TEXT_CONTRAST`] but still readable.
const MUTED_CONTRAST: f32 = 3.6;

/// One recolored column range of a physical row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OutputAccent {
    pub start: u16,
    pub end: u16,
    pub role: FieldRole,
    /// `true` when the structure engine produced the span. `false` keeps the
    /// established package-progress look and ignores the structure switches.
    pub structure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AccentRow {
    row: u32,
    first: u32,
    len: u32,
}

/// One icon the renderer draws over an empty cell of a physical row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OutputIcon {
    pub column: u16,
    pub kind: CredentialKind,
}

impl OutputIcon {
    /// The ink role of the icon, so it matches its prompt's label.
    pub(crate) const fn role(self) -> FieldRole {
        match self.kind {
            CredentialKind::Secret | CredentialKind::Code => FieldRole::Credential,
            CredentialKind::Identity => FieldRole::Identity,
        }
    }

    /// Nerd Font glyphs (Font Awesome range): lock, shield, user.
    pub(crate) const fn glyph(self) -> char {
        match self.kind {
            CredentialKind::Secret => '\u{f023}',
            CredentialKind::Code => '\u{f132}',
            CredentialKind::Identity => '\u{f007}',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IconRow {
    row: u32,
    icon: OutputIcon,
}

/// Accent spans for the visible rows, stored flat to avoid one allocation per
/// row. Rows are addressed by viewport row index.
#[derive(Clone, Debug, Default)]
pub(crate) struct OutputAccents {
    rows: Vec<AccentRow>,
    spans: Vec<OutputAccent>,
    icons: Vec<IconRow>,
}

impl OutputAccents {
    pub(crate) fn clear(&mut self) {
        self.rows.clear();
        self.spans.clear();
        self.icons.clear();
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Number of rows that carry an entry.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Spans of one physical row; `None` when the row has no entry. An entry
    /// with no spans means "owned by the package recognizer, nothing to color".
    pub(crate) fn row(&self, row: usize) -> Option<&[OutputAccent]> {
        let index = self
            .rows
            .binary_search_by_key(&u32::try_from(row).ok()?, |entry| entry.row)
            .ok()?;
        let entry = self.rows[index];
        let first = entry.first as usize;
        self.spans.get(first..first + entry.len as usize)
    }

    /// The icon of one physical row, if it has one.
    pub(crate) fn icon(&self, row: usize) -> Option<OutputIcon> {
        let index = self
            .icons
            .binary_search_by_key(&u32::try_from(row).ok()?, |entry| entry.row)
            .ok()?;
        Some(self.icons[index].icon)
    }

    pub(crate) fn push_icon(&mut self, row: usize, icon: OutputIcon) {
        if let Ok(row) = u32::try_from(row) {
            self.icons.push(IconRow { row, icon });
        }
    }

    /// Position to hand back to [`Self::finish_row`].
    pub(crate) fn mark(&self) -> usize {
        self.spans.len()
    }

    pub(crate) fn push_span(&mut self, span: OutputAccent) {
        self.spans.push(span);
    }

    /// Close the row whose spans were pushed since `mark`.
    pub(crate) fn finish_row(&mut self, row: usize, mark: usize) {
        let (Ok(row), Ok(first), Ok(len)) = (
            u32::try_from(row),
            u32::try_from(mark),
            u32::try_from(self.spans.len().saturating_sub(mark)),
        ) else {
            self.spans.truncate(mark);
            return;
        };
        self.rows.push(AccentRow { row, first, len });
    }

    /// Engine rows are projected after the legacy rows of the same pass.
    pub(crate) fn sort_rows(&mut self) {
        if !self.rows.windows(2).all(|pair| pair[0].row < pair[1].row) {
            self.rows.sort_unstable_by_key(|entry| entry.row);
        }
        if !self.icons.windows(2).all(|pair| pair[0].row < pair[1].row) {
            self.icons.sort_unstable_by_key(|entry| entry.row);
        }
    }
}

/// Spans of one viewport row, if it has an entry.
pub(crate) fn output_accents_at(
    accents: &OutputAccents,
    row: usize,
) -> Option<&[OutputAccent]> {
    accents.row(row)
}

#[derive(Clone, Copy, Debug)]
struct Logical {
    first: u32,
    last: u32,
    row: u32,
}

/// Reusable per-pane analysis scratch.
#[derive(Default)]
pub(crate) struct OutputStructure {
    /// The user's switches as the renderer last applied them; `None` means the
    /// engine is off (`presentation.output-structure` or the master
    /// `output-highlighting` is false). A disabled engine costs nothing, and a
    /// change here repaints the viewport.
    pub(crate) setting: Option<StructureAppearance>,
    analyzer: Analyzer,
    logical: Vec<Logical>,
}

impl OutputStructure {
    pub(crate) fn enabled(&self) -> bool {
        self.setting.is_some()
    }

    pub(crate) fn begin(&mut self) {
        self.analyzer.clear();
        self.logical.clear();
    }

    /// A prompt or provenance boundary: no block context crosses it.
    pub(crate) fn boundary(&mut self) {
        if self.enabled() {
            self.analyzer.boundary();
            self.analyzer.push_row("");
        }
    }

    /// A row owned by another recognizer, or one whose text is incomplete.
    /// A table continues across it; other blocks do not.
    pub(crate) fn skip(&mut self) {
        if self.enabled() {
            self.analyzer.push_skipped();
        }
    }

    /// Analyze the complete logical row spanning physical rows `first..=last`.
    pub(crate) fn push(&mut self, first: usize, last: usize, text: &str) {
        if !self.enabled() {
            return;
        }
        let row = self.analyzer.push_row(text);
        if let (Ok(first), Ok(last), Ok(row)) = (
            u32::try_from(first),
            u32::try_from(last),
            u32::try_from(row),
        ) {
            self.logical.push(Logical { first, last, row });
        }
    }

    pub(crate) fn finish(&mut self) {
        if self.enabled() && !self.logical.is_empty() {
            self.analyzer.finish();
        }
    }

    /// Visit every analyzed logical row that produced fields. A credential
    /// prompt that should carry an icon reports the kind of its icon.
    pub(crate) fn for_each(
        &self,
        mut visit: impl FnMut(usize, usize, &[Field], Option<CredentialKind>),
    ) {
        let icons = self
            .setting
            .is_some_and(|setting| setting.icons && setting.headings);
        for logical in &self.logical {
            let row = logical.row as usize;
            let fields = self.analyzer.fields(row);
            let icon = self
                .analyzer
                .credential(row)
                .filter(|prompt| icons && prompt.icon)
                .map(|prompt| prompt.kind);
            if !fields.is_empty() || icon.is_some() {
                visit(logical.first as usize, logical.last as usize, fields, icon);
            }
        }
    }
}

const ROLES: usize = FieldRole::ALL.len();

/// Role → ink for one theme and one set of user switches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StructureInk {
    colors: [Option<[u8; 4]>; ROLES],
    bold: [bool; ROLES],
}

impl StructureInk {
    pub(crate) fn new(theme: &UiTheme, appearance: &StructureAppearance) -> Self {
        let palette = Palette::new(theme);
        let mut colors = [None; ROLES];
        let mut bold = [false; ROLES];
        for role in FieldRole::ALL {
            let group_enabled = match role.group() {
                RoleGroup::Structure => appearance.headings,
                RoleGroup::Value => appearance.values,
                RoleGroup::Status => appearance.status,
                RoleGroup::Diff => appearance.diffs,
            };
            let enabled =
                group_enabled && (role != FieldRole::Zero || appearance.dim_zero);
            if enabled {
                colors[role as usize] = Some(to_u8(palette.color(role)));
                bold[role as usize] = appearance.emphasis && role.emphasized();
            }
        }
        Self { colors, bold }
    }

    #[inline]
    pub(crate) fn color(&self, role: FieldRole) -> Option<[u8; 4]> {
        self.colors[role as usize]
    }

    #[inline]
    pub(crate) fn bold(&self, role: FieldRole) -> bool {
        self.bold[role as usize]
    }
}

fn to_u8(color: [f32; 4]) -> [u8; 4] {
    crate::automexia::presentation::normalized_to_u8(color)
}

/// Resolved, contrast-guarded colors every role is drawn from.
struct Palette {
    muted: [f32; 4],
    accent: [f32; 4],
    blue: [f32; 4],
    purple: [f32; 4],
    success: [f32; 4],
    warning: [f32; 4],
    danger: [f32; 4],
    item: [f32; 4],
    label: [f32; 4],
    path: [f32; 4],
    detail: [f32; 4],
}

fn mix(from: [f32; 4], to: [f32; 4], amount: f32) -> [f32; 4] {
    std::array::from_fn(|channel| from[channel] * (1.0 - amount) + to[channel] * amount)
}

impl Palette {
    fn new(theme: &UiTheme) -> Self {
        let background = theme.background;
        let guard = |color| ensure_contrast(color, background, MIN_TEXT_CONTRAST);
        let text = guard(theme.text);
        // A theme that defines no distinct dim color gets a quieter text.
        let muted = if theme.muted_text != theme.text {
            theme.muted_text
        } else {
            mix(text, background, 0.42)
        };
        let muted = ensure_contrast(muted, background, MUTED_CONTRAST);
        Self {
            muted,
            accent: guard(theme.accent),
            blue: guard(theme.blue),
            purple: guard(theme.purple),
            success: guard(theme.success),
            warning: guard(theme.warning),
            danger: guard(theme.danger),
            item: guard(mix(text, theme.success, 0.5)),
            label: guard(mix(text, muted, 0.45)),
            path: guard(mix(text, theme.accent, 0.35)),
            detail: guard(mix(text, theme.accent, 0.25)),
        }
    }

    fn color(&self, role: FieldRole) -> [f32; 4] {
        match role {
            FieldRole::Heading
            | FieldRole::Phase
            | FieldRole::Url
            | FieldRole::Prompt
            | FieldRole::Info
            | FieldRole::Hunk => self.accent,
            FieldRole::Subject
            | FieldRole::Identity
            | FieldRole::Number
            | FieldRole::Counter
            | FieldRole::Size
            | FieldRole::Duration
            | FieldRole::Percent => self.blue,
            FieldRole::Version | FieldRole::Network | FieldRole::Flag => self.purple,
            FieldRole::Quoted | FieldRole::Success | FieldRole::Added => self.success,
            FieldRole::Warning | FieldRole::Credential => self.warning,
            FieldRole::Error | FieldRole::Removed => self.danger,
            FieldRole::Item => self.item,
            FieldRole::Label => self.label,
            FieldRole::Path => self.path,
            FieldRole::Detail => self.detail,
            FieldRole::Marker
            | FieldRole::Muted
            | FieldRole::Timestamp
            | FieldRole::Identifier
            | FieldRole::Zero
            | FieldRole::Debug => self.muted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_ui_model::contrast_ratio;
    use rio_backend::config::colors::Colors;

    fn theme(light: bool) -> UiTheme {
        let mut colors = Colors::default();
        if light {
            colors.background.0 = [0.98, 0.98, 0.97, 1.0];
            colors.foreground = [0.1, 0.1, 0.12, 1.0];
        } else {
            colors.background.0 = [0.05, 0.06, 0.08, 1.0];
            colors.foreground = [0.85, 0.87, 0.9, 1.0];
        }
        UiTheme::from_colors(&colors)
    }

    #[test]
    fn every_role_is_readable_on_light_and_dark_palettes() {
        for light in [false, true] {
            let theme = theme(light);
            let ink = StructureInk::new(&theme, &StructureAppearance::default());
            for role in FieldRole::ALL {
                let color = ink.color(role).expect("all switches default on");
                let normalized = color.map(|channel| f32::from(channel) / 255.0);
                let floor = if matches!(
                    role,
                    FieldRole::Marker
                        | FieldRole::Muted
                        | FieldRole::Timestamp
                        | FieldRole::Identifier
                        | FieldRole::Zero
                        | FieldRole::Debug
                ) {
                    MUTED_CONTRAST
                } else {
                    MIN_TEXT_CONTRAST
                };
                // 8-bit rounding may cost a hair of contrast.
                assert!(
                    contrast_ratio(normalized, theme.background) >= floor - 0.12,
                    "{} on {} palette: {}",
                    role.id(),
                    if light { "light" } else { "dark" },
                    contrast_ratio(normalized, theme.background),
                );
            }
        }
    }

    #[test]
    fn role_indices_follow_declaration_order() {
        for (index, role) in FieldRole::ALL.into_iter().enumerate() {
            assert_eq!(role as usize, index, "{}", role.id());
        }
    }

    #[test]
    fn muted_ink_is_quieter_than_text_but_not_invisible() {
        for light in [false, true] {
            let theme = theme(light);
            let palette = Palette::new(&theme);
            let muted =
                contrast_ratio(palette.color(FieldRole::Timestamp), theme.background);
            let text = contrast_ratio(
                ensure_contrast(theme.text, theme.background, MIN_TEXT_CONTRAST),
                theme.background,
            );
            assert!(muted < text, "light={light}");
            assert!(muted >= MUTED_CONTRAST - 0.01, "light={light}");
        }
    }

    #[test]
    fn switches_remove_whole_groups_and_emphasis() {
        let theme = theme(false);
        let all = StructureInk::new(&theme, &StructureAppearance::default());
        assert!(all.bold(FieldRole::Heading));
        assert!(all.bold(FieldRole::Error));
        assert!(!all.bold(FieldRole::Path));

        let off = StructureAppearance {
            headings: false,
            values: false,
            status: false,
            diffs: false,
            emphasis: false,
            dim_zero: false,
            icons: false,
        };
        let none = StructureInk::new(&theme, &off);
        for role in FieldRole::ALL {
            assert_eq!(none.color(role), None, "{}", role.id());
            assert!(!none.bold(role));
        }

        let only_values = StructureAppearance {
            headings: false,
            status: false,
            diffs: false,
            ..StructureAppearance::default()
        };
        let ink = StructureInk::new(&theme, &only_values);
        assert!(ink.color(FieldRole::Size).is_some());
        assert!(ink.color(FieldRole::Heading).is_none());
        assert!(ink.color(FieldRole::Error).is_none());
        assert!(ink.color(FieldRole::Added).is_none());
        // Emphasis follows its own switch, not the group.
        assert!(!ink.bold(FieldRole::Size));
    }

    #[test]
    fn dim_zero_switch_only_affects_zero() {
        let theme = theme(false);
        let ink = StructureInk::new(
            &theme,
            &StructureAppearance {
                dim_zero: false,
                ..StructureAppearance::default()
            },
        );
        assert_eq!(ink.color(FieldRole::Zero), None);
        assert!(ink.color(FieldRole::Number).is_some());
    }

    #[test]
    fn semantic_hues_stay_distinct() {
        let theme = theme(false);
        let ink = StructureInk::new(&theme, &StructureAppearance::default());
        let error = ink.color(FieldRole::Error);
        let warning = ink.color(FieldRole::Warning);
        let success = ink.color(FieldRole::Success);
        assert_ne!(error, warning);
        assert_ne!(error, success);
        assert_ne!(warning, success);
        assert_ne!(ink.color(FieldRole::Heading), ink.color(FieldRole::Version));
    }

    #[test]
    fn store_addresses_rows_and_keeps_empty_entries() {
        let mut accents = OutputAccents::default();
        let span = |start, end| OutputAccent {
            start,
            end,
            role: FieldRole::Path,
            structure: true,
        };
        let mark = accents.mark();
        accents.push_span(span(2, 5));
        accents.push_span(span(8, 9));
        accents.finish_row(7, mark);
        let mark = accents.mark();
        accents.finish_row(3, mark);
        let mark = accents.mark();
        accents.push_span(span(0, 1));
        accents.finish_row(5, mark);
        let icon = |column| OutputIcon {
            column,
            kind: CredentialKind::Secret,
        };
        accents.push_icon(7, icon(11));
        accents.push_icon(5, icon(4));
        accents.sort_rows();

        assert_eq!(accents.len(), 3);
        assert_eq!(accents.row(7).unwrap().len(), 2);
        assert_eq!(accents.row(5).unwrap()[0].end, 1);
        assert_eq!(accents.row(3), Some(&[][..]));
        assert_eq!(accents.row(4), None);
        assert_eq!(accents.row(usize::MAX), None);
        assert_eq!(accents.icon(7), Some(icon(11)));
        assert_eq!(accents.icon(5), Some(icon(4)));
        assert_eq!(accents.icon(6), None);
        assert_eq!(accents.icon(usize::MAX), None);
        accents.clear();
        assert!(accents.is_empty());
        assert_eq!(accents.row(7), None);
        assert_eq!(accents.icon(7), None);
    }

    #[test]
    fn credential_roles_have_their_own_ink_and_the_icon_follows_its_prompt() {
        let theme = theme(false);
        let ink = StructureInk::new(&theme, &StructureAppearance::default());
        assert!(ink.bold(FieldRole::Credential));
        assert_ne!(
            ink.color(FieldRole::Credential),
            ink.color(FieldRole::Heading)
        );
        let secret = OutputIcon {
            column: 3,
            kind: CredentialKind::Secret,
        };
        let code = OutputIcon {
            kind: CredentialKind::Code,
            ..secret
        };
        let user = OutputIcon {
            kind: CredentialKind::Identity,
            ..secret
        };
        assert_eq!(secret.role(), FieldRole::Credential);
        assert_eq!(code.role(), FieldRole::Credential);
        assert_eq!(user.role(), FieldRole::Identity);
        let glyphs = [secret.glyph(), code.glyph(), user.glyph()];
        assert!(glyphs
            .iter()
            .all(|glyph| ('\u{f000}'..='\u{f2e0}').contains(glyph)));
        assert!(glyphs[0] != glyphs[1] && glyphs[1] != glyphs[2]);
    }

    #[test]
    fn disabled_engine_never_analyzes() {
        let mut structure = OutputStructure::default();
        structure.begin();
        structure.push(0, 0, "Summary:");
        structure.boundary();
        structure.skip();
        structure.finish();
        let mut visited = 0;
        structure.for_each(|_, _, _, _| visited += 1);
        assert_eq!(visited, 0);
    }

    #[test]
    fn enabled_engine_reports_fields_for_logical_rows_only() {
        let mut structure = OutputStructure {
            setting: Some(StructureAppearance::default()),
            ..OutputStructure::default()
        };
        structure.begin();
        structure.skip();
        structure.push(1, 2, "Download size: 12 kB");
        structure.boundary();
        structure.push(4, 4, "just some quiet words here");
        structure.finish();
        let mut seen = Vec::new();
        structure
            .for_each(|first, last, fields, _| seen.push((first, last, fields.len())));
        assert!(seen
            .iter()
            .any(|&(first, last, count)| first == 1 && last == 2 && count >= 2));
        assert!(seen.iter().all(|&(first, _, _)| first != 4));
    }
}
