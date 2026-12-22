//! One layout authority for optional context and core completion information.

use super::{
    command_results, devops_status, timestamps::TimestampText, SemanticPaneRenderState,
};
#[cfg(test)]
use crate::automexia::ui::command_info::{pack, pack_with_layout};
use crate::automexia::ui::command_info::{Band, CompletionLabel, Fragment, Label};
use crate::automexia::ui::{CommandResultAnchor, PromptAnchor};
use crate::context::renderable::RenderableContent;
use automexia_ui_model::information_bar::{
    bar_layout_hints, resolve_recipe_with_detail, BarArrangement, BarLane, BarRecipe,
    ResolvedBarItem, TagLabelDetail,
};
use rio_backend::config::colors::Colors;
use rio_backend::config::presentation::CommandSpacing;
use rio_backend::crosswords::grid::row::{Row, SemanticPrompt};
use rio_backend::crosswords::square::Square;
use rio_backend::sugarloaf::{text::DrawOpts, Sugarloaf};
use std::collections::BTreeMap;
use std::sync::Arc;

struct Header {
    row: usize,
    prompt: Option<PromptAnchor>,
    result: Option<CommandResultAnchor>,
    completion: TimestampText,
    band: Band,
    items: Vec<ResolvedBarItem>,
}

struct PromptPaint {
    anchor: PromptAnchor,
    fragment: Fragment,
    items: Arc<[ResolvedBarItem]>,
}

/// Blank display lines around one prompt block. `above` lines follow the
/// previous native row; `inside` lines are inserted before band row `split`;
/// `below` lines trail the band, separating it from the command line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BlockGaps {
    above: usize,
    split: usize,
    inside: usize,
    below: usize,
}

/// `tags` is the first and last band row of the information bar, and `time`
/// the first band row of the previous command's completion time and result.
fn block_gaps(
    spacing: CommandSpacing,
    tags: Option<(usize, usize)>,
    time: Option<usize>,
) -> BlockGaps {
    let between = spacing.between_commands();
    let (above, split, inside) = match (tags, time) {
        // The time has its own line above the bar: it closes the output.
        (Some((first, _)), Some(time)) if time < first => {
            (spacing.above_timestamp(), first, between)
        }
        // The time has its own line below the bar.
        (Some((_, last)), Some(time)) if time > last => {
            (between, time, spacing.above_timestamp())
        }
        // One boundary serves both settings, so the larger one applies.
        (_, Some(_)) => (between.max(spacing.above_timestamp()), 0, 0),
        (_, None) => (between, 0, 0),
    };
    BlockGaps {
        above,
        split,
        inside,
        below: tags.map_or(0, |_| spacing.below_information_bar()),
    }
}

/// A prompt marked by a shell that reserves no information line starts on its
/// own text row, so the line before it has to hold the gap.
fn starts_unreserved_prompt(previous: &Row<Square>, row: &Row<Square>) -> bool {
    if row.semantic_prompt != SemanticPrompt::Prompt
        || super::terminal_row_is_blank(row)
        || super::terminal_row_is_blank(previous)
    {
        return false;
    }
    // Output above always ends a block. Without a prompt identity, so does an
    // earlier input line, such as one from a command that printed nothing.
    previous.semantic_prompt == SemanticPrompt::None
        || (row.semantic_prompt_id.is_none()
            && (previous.semantic_prompt == SemanticPrompt::PromptContinuation
                || previous.semantic_input.is_some()))
}

/// Add blank display lines after a native row, keeping any band it already has.
fn widen(spans: &mut Vec<(usize, usize)>, row: usize, extra: usize) {
    if extra == 0 {
        return;
    }
    let index = spans.partition_point(|&(other, _)| other < row);
    match spans.get(index) {
        Some(&(other, span)) if other == row => spans[index].1 = span.max(1) + extra,
        _ => spans.insert(index, (row, 1 + extra)),
    }
}

/// Insert the configured blank lines into the display map. Native rows, PTY
/// bytes and terminal coordinates never change.
fn apply_command_spacing(
    spacing: CommandSpacing,
    headers: &mut BTreeMap<usize, Header>,
    rows: &[Row<Square>],
    spans: &mut Vec<(usize, usize)>,
) {
    for header in headers.values_mut() {
        // Fragments past the tag items belong to the completion label.
        let items = header.items.len();
        let mut tags: Option<(usize, usize)> = None;
        let mut time: Option<usize> = None;
        for fragment in &header.band.fragments {
            let row = fragment.row;
            if fragment.item < items {
                tags =
                    Some(tags.map_or((row, row), |(first, last)| {
                        (first.min(row), last.max(row))
                    }));
            } else {
                time = Some(time.map_or(row, |first| first.min(row)));
            }
        }
        let gaps = block_gaps(spacing, tags, time);
        if gaps.inside > 0 {
            for fragment in &mut header.band.fragments {
                if fragment.row >= gaps.split {
                    fragment.row += gaps.inside;
                }
            }
        }
        // Nothing is added above the first line of the viewport or buffer.
        if let Some(previous) = header.row.checked_sub(1) {
            widen(spans, previous, gaps.above);
        }
        widen(spans, header.row, gaps.inside + gaps.below);
    }
    // Reserved information rows are blank, so this never counts a block twice.
    for (previous, pair) in rows.windows(2).enumerate() {
        if starts_unreserved_prompt(&pair[0], &pair[1]) {
            widen(spans, previous, spacing.between_commands());
        }
    }
}

/// Shared text emission for context and completion fragments. Geometry values
/// are logical pixels: row height, font size, and tag height respectively.
#[cfg(test)]
pub(super) fn draw_fragment_text(
    engine: &mut rio_backend::sugarloaf::text::Text,
    value: &str,
    fragment: &Fragment,
    origin: [f32; 2],
    metrics: [f32; 3],
    color: [u8; 4],
) {
    let [row_height, base_font_size, tag_height] = metrics;
    let inset =
        automexia_ui_model::prompt_context_top_inset(row_height, tag_height, true)
            .unwrap_or(0.0);
    let font_size = base_font_size * fragment.text_scale;
    engine.draw(
        origin[0] + 2.0 + fragment.x + fragment.padding + fragment.leading,
        origin[1]
            + fragment.row as f32 * row_height
            + inset
            + (tag_height - font_size) * 0.5
            - 1.0,
        value,
        &DrawOpts {
            font_size,
            color,
            ..DrawOpts::default()
        },
    );
}

/// Slice native image quads only at display discontinuities. Texture coordinates
/// are cropped, not stretched, so images cannot cover inserted information rows.
pub(super) fn project_images(
    overlays: &mut Vec<rio_backend::sugarloaf::GraphicOverlay>,
    content: &RenderableContent,
    origin_y: f32,
    cell_height: f32,
) {
    if !content.command_rows.expanded() {
        return;
    }
    let mut runs = Vec::new();
    let mut first = 0;
    for row in 1..=content.visible_rows.len() {
        if row == content.visible_rows.len()
            || content.command_rows.origin(row)
                != content.command_rows.origin(row - 1) + 1
        {
            runs.push((first, row));
            first = row;
        }
    }
    let native = std::mem::take(overlays);
    for overlay in native {
        for &(start, end) in &runs {
            let top = origin_y + start as f32 * cell_height;
            let bottom = origin_y + end as f32 * cell_height;
            if overlay.y >= bottom || overlay.y + overlay.height <= top {
                continue;
            }
            let mut slice = overlay.clone();
            let right = slice.x + slice.width;
            let left = slice.x;
            if !rio_backend::ansi::graphics::clip_overlay_to_rect(
                &mut slice, left, top, right, bottom,
            ) {
                continue;
            }
            slice.y += (content.command_rows.visual_row(start) - start as isize) as f32
                * cell_height;
            if rio_backend::ansi::graphics::clip_overlay_to_rect(
                &mut slice,
                left,
                origin_y,
                right,
                origin_y + content.screen_lines as f32 * cell_height,
            ) {
                overlays.push(slice);
            }
        }
    }
}

pub(super) fn layout(
    pane: &mut SemanticPaneRenderState,
    status: Option<&devops_status::DevOpsStatus>,
    content: &mut RenderableContent,
    sugarloaf: &mut Sugarloaf,
    colors: Colors,
    presentation: &rio_backend::config::presentation::Presentation,
    recipe: &BarRecipe,
) -> bool {
    // Visibility is presentation-owned: context collection and route metadata
    // remain available, while hidden tags reserve no prompt-band space.
    let status = visible_status(status, &presentation.tags);
    let (changed, prompts) = prepare_with_recipe(
        pane,
        status,
        content,
        sugarloaf.text_mut(),
        presentation.command_timestamps,
        presentation.timestamps,
        BarDisplay {
            recipe,
            label_detail: crate::automexia::presentation::tag_label_detail(
                &presentation.tags,
            ),
            spacing: presentation.spacing,
        },
    );
    if let Some(status) = status {
        for paint in prompts {
            if let Some(item) = paint.items.get(paint.fragment.item) {
                status.draw_prompt_fragment(
                    sugarloaf,
                    colors,
                    &presentation.tags,
                    devops_status::PromptFragmentPaint {
                        item,
                        visual: recipe.visual,
                        anchor: &paint.anchor,
                        fragment: &paint.fragment,
                    },
                );
            }
        }
    }
    changed
}

fn visible_status<'a>(
    status: Option<&'a devops_status::DevOpsStatus>,
    tags: &rio_backend::config::presentation::TagAppearance,
) -> Option<&'a devops_status::DevOpsStatus> {
    status.filter(|_| tags.enabled)
}

/// How the information bar's items are chosen and worded: the recipe, how much
/// of each two-part tag label (cloud account and region, Kubernetes context and
/// namespace) to show, and the blank lines around each prompt block.
#[derive(Clone, Copy)]
struct BarDisplay<'a> {
    recipe: &'a BarRecipe,
    label_detail: TagLabelDetail,
    spacing: CommandSpacing,
}

impl<'a> BarDisplay<'a> {
    /// A recipe with the default label detail.
    #[cfg(test)]
    fn plain(recipe: &'a BarRecipe) -> Self {
        Self {
            recipe,
            label_detail: TagLabelDetail::default(),
            spacing: CommandSpacing::default(),
        }
    }
}

fn prepare_with_recipe(
    pane: &mut SemanticPaneRenderState,
    status: Option<&devops_status::DevOpsStatus>,
    content: &mut RenderableContent,
    text_engine: &mut rio_backend::sugarloaf::text::Text,
    show_timestamps: bool,
    timestamp_appearance: rio_backend::config::presentation::TimestampAppearance,
    display: BarDisplay<'_>,
) -> (bool, Vec<PromptPaint>) {
    let BarDisplay {
        recipe,
        label_detail,
        spacing,
    } = display;
    let mut prompts = Vec::new();
    let height = pane.cell_height;
    if !height.is_finite() || height <= 0.0 {
        return (false, prompts);
    }
    let native_row = |y: f32| ((y - pane.origin_y) / height).round().max(0.0) as usize;
    let mut headers = BTreeMap::<usize, Header>::new();
    let blank = |row: usize| {
        content
            .visible_rows
            .get(row)
            .is_some_and(super::terminal_row_is_blank)
    };
    // Spacing needs every block start, including with the tags turned off.
    if status.is_some() || !spacing.is_zero() {
        for anchor in pane
            .historical_anchors
            .iter()
            .chain(pane.live_anchor.iter())
        {
            let row = native_row(anchor.y);
            if blank(row) {
                headers
                    .entry(row)
                    .or_insert_with(|| Header {
                        row,
                        prompt: None,
                        result: None,
                        completion: TimestampText::default(),
                        band: Band::default(),
                        items: Vec::new(),
                    })
                    .prompt = Some(*anchor);
            }
        }
    }
    for anchor in &pane.command_results {
        let row = native_row(anchor.y);
        if blank(row) {
            let header = headers.entry(row).or_insert_with(|| Header {
                row,
                prompt: None,
                result: None,
                completion: TimestampText::default(),
                band: Band::default(),
                items: Vec::new(),
            });
            header.result = Some(*anchor);
            header.completion = command_results::completion_text(
                anchor,
                show_timestamps,
                timestamp_appearance,
            );
        }
    }
    let metrics = devops_status::prompt_tag_metrics(height);
    let mut spans = Vec::with_capacity(headers.len());
    for header in headers.values_mut() {
        header.items = header
            .prompt
            .as_ref()
            .zip(status)
            .and_then(|(anchor, status)| {
                resolve_recipe_with_detail(
                    recipe,
                    status.segments_for_prompt(pane.session.session_id, anchor),
                    label_detail,
                )
                .ok()
            })
            .unwrap_or_default();
        if matches!(
            recipe.arrangement,
            BarArrangement::Split | BarArrangement::TwoLine
        ) {
            header
                .items
                .sort_by_key(|item| item.lane == BarLane::Trailing);
        }
        let width = header
            .prompt
            .map(|a| a.width)
            .or_else(|| header.result.map(|a| a.width))
            .unwrap_or(0.0);
        let available_width = (width - 12.0).max(1.0);
        let (padding, gap, break_before, trailing_start) =
            bar_layout_hints(recipe, &header.items, metrics, available_width);
        let labels: Vec<_> = header
            .items
            .iter()
            .map(|item| {
                let m = item.style.metrics(height);
                Label {
                    text: &item.value,
                    leading: item.icon.map_or(0.0, |_| m.icon_slot + m.icon_gap),
                    padding: item.style.layout_padding(recipe.visual, height, padding),
                    align_end: false,
                }
            })
            .collect();
        let options: Vec<_> = header
            .items
            .iter()
            .map(|item| {
                crate::automexia::presentation::tag_text_options(
                    text_engine,
                    &item.style,
                    item.style.metrics(height).font_size,
                )
            })
            .collect();
        let timestamp_options = DrawOpts {
            font_size: metrics.font_size
                * timestamp_appearance.size.unwrap_or_default().scale(),
            bold: timestamp_appearance.bold.unwrap_or(false),
            ..DrawOpts::default()
        };
        if let Some(band) = header.completion.pack_styled(
            &labels,
            available_width,
            gap,
            &break_before,
            trailing_start,
            automexia_ui_model::information_bar::styled_tag_join_overlap(
                recipe.visual,
                &header.items,
                height,
                available_width,
            ),
            |completion, text| {
                text_engine.measure(
                    text,
                    completion
                        .and_then(|index| options.get(index))
                        .unwrap_or(&timestamp_options),
                )
            },
        ) {
            spans.push((header.row, band.rows));
            header.band = band;
        }
    }
    spans.extend(content.inline_tables.bands());
    spans.sort_unstable();
    if !spacing.is_zero() {
        apply_command_spacing(spacing, &mut headers, &content.visible_rows, &mut spans);
    }
    let previous_top = content.command_rows.top();
    content.command_rows.retain_clear_prefix(
        content
            .visible_rows
            .iter()
            .take_while(|row| {
                row.semantic_prompt == SemanticPrompt::None
                    && super::terminal_row_is_blank(row)
            })
            .count(),
    );
    let changed = content
        .command_rows
        .rebuild(content.visible_rows.len(), &spans);
    let cursor = (content.display_offset == 0 || content.active_prompt_follow)
        .then_some(content.cursor.state.pos.row.0.max(0) as usize);
    if let Some(cursor) = cursor {
        let last = content
            .visible_rows
            .iter()
            .rposition(|row| !super::terminal_row_is_blank(row))
            .unwrap_or(0)
            .max(cursor);
        content.command_rows.limit_to_native_end(
            (last + 1).min(content.visible_rows.len()),
            content.screen_lines,
        );
    }
    content.command_rows.settle(cursor, content.screen_lines);
    let projection = &content.command_rows;
    let bottom = pane.origin_y + content.screen_lines as f32 * height;
    let project_y = |y: f32| {
        let row = native_row(y);
        pane.origin_y
            + projection.visual_row(row) as f32 * height
            + (y - pane.origin_y - row as f32 * height)
    };
    pane.completion_labels.clear();
    for header in headers.into_values() {
        let first = projection.visual_row(header.row);
        let item_count = header.items.len();
        let items: Arc<[ResolvedBarItem]> = header.items.into();
        let mut completion = header.result.map(|mut anchor| {
            anchor.y = project_y(anchor.y);
            CompletionLabel {
                anchor,
                text: header.completion.text,
                spans: header.completion.spans,
                fragments: Vec::new(),
            }
        });
        for fragment in header.band.fragments {
            let visual = first + fragment.row as isize;
            if visual < 0 || visual >= content.screen_lines as isize {
                continue;
            }
            let is_completion = completion.is_some() && item_count == fragment.item;
            if is_completion {
                completion.as_mut().unwrap().fragments.push(fragment);
            } else if let Some(mut anchor) = header.prompt {
                anchor.y = project_y(anchor.y);
                prompts.push(PromptPaint {
                    anchor,
                    fragment,
                    items: Arc::clone(&items),
                });
            }
        }
        if let Some(completion) = completion {
            pane.completion_labels.push(completion);
        }
    }
    for anchor in &mut pane.command_results {
        anchor.y = project_y(anchor.y).clamp(pane.origin_y, bottom);
        anchor.output_top = anchor
            .output_top
            .map(|y| project_y(y).clamp(pane.origin_y, bottom));
    }
    (
        changed || previous_top != content.command_rows.top(),
        prompts,
    )
}

#[cfg(test)]
fn prepare(
    pane: &mut SemanticPaneRenderState,
    status: Option<&devops_status::DevOpsStatus>,
    content: &mut RenderableContent,
    text_engine: &mut rio_backend::sugarloaf::text::Text,
    show_timestamps: bool,
) -> (bool, Vec<(PromptAnchor, Fragment)>) {
    let recipe = automexia_ui_model::information_bar::preset_recipe(Default::default());
    let (changed, paints) = prepare_with_recipe(
        pane,
        status,
        content,
        text_engine,
        show_timestamps,
        Default::default(),
        BarDisplay::plain(&recipe),
    );
    (
        changed,
        paints
            .into_iter()
            .map(|paint| (paint.anchor, paint.fragment))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rio_backend::crosswords::{Crosswords, CrosswordsSize};
    use rio_backend::event::{TerminalDamage, VoidListener, WindowId};
    use rio_backend::performer::handler::Processor;
    use rio_backend::sugarloaf::font::{
        constants, FontData, FontLibrary, FontLibraryData,
    };
    use std::sync::Arc;

    fn fonts() -> FontLibrary {
        let mut data = FontLibraryData::default();
        data.insert(
            FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap(),
        );
        FontLibrary {
            inner: Arc::new(parking_lot::RwLock::new(data)),
        }
    }

    #[test]
    fn all_twelve_presets_pack_factual_items_inside_narrow_and_wide_bands() {
        use automexia_extension_api::{Freshness, IconKind, SegmentRole};
        use automexia_ui_model::information_bar::{preset_recipe, InformationBarPreset};
        use automexia_ui_model::Segment;
        let segments = [
            (SegmentRole::Windows, "Windows", IconKind::Windows),
            (SegmentRole::Git, "main", IconKind::Git),
            (SegmentRole::User, "alice", IconKind::User),
        ]
        .map(|(role, value, icon)| Segment {
            os_brand: None,
            value: value.into(),
            accessibility_label: value.into(),
            role,
            icon,
            priority: 0,
            freshness: Freshness::Current,
            observed_at_ms: 0,
            details_action: None,
        });
        let metrics = devops_status::prompt_tag_metrics(24.0);
        for preset in InformationBarPreset::ALL {
            let recipe = preset_recipe(preset);
            let mut items =
                automexia_ui_model::information_bar::resolve_recipe(&recipe, &segments)
                    .unwrap();
            if matches!(
                recipe.arrangement,
                BarArrangement::Split | BarArrangement::TwoLine
            ) {
                items.sort_by_key(|item| item.lane == BarLane::Trailing);
            }
            assert!(!items.is_empty(), "{} resolves real context", preset.id());
            for width in [18.0, 64.0, 240.0] {
                let (padding, gap, breaks, trailing) =
                    bar_layout_hints(&recipe, &items, metrics, width);
                let labels: Vec<_> = items
                    .iter()
                    .map(|item| Label {
                        text: &item.value,
                        leading: item
                            .icon
                            .map_or(0.0, |_| metrics.icon_slot + metrics.icon_gap),
                        padding,
                        align_end: false,
                    })
                    .collect();
                let band = pack_with_layout(
                    &labels,
                    width,
                    gap,
                    &breaks,
                    trailing,
                    |_, value| value.chars().count() as f32 * 7.0,
                )
                .unwrap();
                assert!(band.rows > 0, "{} at {width}", preset.id());
                for (index, item) in items.iter().enumerate() {
                    let restored: String = band
                        .fragments
                        .iter()
                        .filter(|f| f.item == index)
                        .map(|f| &item.value[f.bytes.clone()])
                        .collect();
                    assert_eq!(restored, item.value, "{} at {width}", preset.id());
                }
                for (index, a) in band.fragments.iter().enumerate() {
                    assert!(
                        a.x >= 0.0 && a.x + a.width <= width + 0.001,
                        "{} escaped at {width}",
                        preset.id()
                    );
                    for b in &band.fragments[index + 1..] {
                        assert!(
                            a.row != b.row
                                || a.x + a.width <= b.x
                                || b.x + b.width <= a.x,
                            "{} collided at {width}",
                            preset.id()
                        );
                    }
                }
                if preset == InformationBarPreset::TwoLinePrompt && items.len() > 1 {
                    assert!(!breaks.is_empty());
                }
            }
            if preset == InformationBarPreset::CompactIconMode {
                assert!(items
                    .iter()
                    .any(|item| item.icon_only && item.value.is_empty()));
            }
        }
    }

    #[test]
    fn custom_tag_spacing_changes_only_the_gap_and_keeps_narrow_layout_bounded() {
        use automexia_ui_model::information_bar::preset_recipe;
        let metrics = devops_status::prompt_tag_metrics(24.0);
        let mut recipe = preset_recipe(Default::default());
        let (padding, base_gap, breaks, trailing) =
            bar_layout_hints(&recipe, &[], metrics, 240.0);
        assert!(base_gap > 0.0);
        recipe.spacing_percent = 0;
        let (zero_padding, zero_gap, zero_breaks, zero_trailing) =
            bar_layout_hints(&recipe, &[], metrics, 240.0);
        assert_eq!(padding, zero_padding);
        assert_eq!(zero_gap, 0.0);
        assert_eq!(breaks, zero_breaks);
        assert_eq!(trailing, zero_trailing);

        recipe.spacing_percent = 175;
        let (wide_padding, wide_gap, _, _) =
            bar_layout_hints(&recipe, &[], metrics, 240.0);
        assert_eq!(padding, wide_padding);
        assert!((wide_gap - base_gap * 1.75).abs() < 0.001);
        let labels = [
            Label {
                text: "Windows",
                leading: 0.0,
                padding,
                align_end: false,
            },
            Label {
                text: "main",
                leading: 0.0,
                padding,
                align_end: false,
            },
        ];
        for width in [18.0, 40.0, 240.0] {
            let band =
                pack_with_layout(&labels, width, wide_gap, &[], None, |_, text| {
                    text.chars().count() as f32 * 7.0
                })
                .unwrap();
            assert!(band.fragments.iter().all(|fragment| {
                fragment.x >= 0.0 && fragment.x + fragment.width <= width + 0.001
            }));
        }
    }

    #[test]
    fn prompt_renderer_paints_swapped_icon_and_username_from_same_resolved_item() {
        use automexia_extension_api::{IconKind, SegmentRole};
        use automexia_ui_model::information_bar::{
            BarIconSource, BarSlot, BarTextSource,
        };
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(40, 12),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        Processor::default().advance(&mut terminal,
            b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda \x1b]133;B\x07");
        let mut content = RenderableContent::default();
        let mut pane = snapshot(&mut terminal, &mut content);
        let mut status = devops_status::DevOpsStatus::default();
        status.prepare_prompt_rows(
            &pane.session,
            true,
            &pane.historical_anchors,
            pane.live_anchor,
        );
        let mut recipe =
            automexia_ui_model::information_bar::preset_recipe(Default::default());
        recipe.slots = vec![BarSlot {
            id: "windows-icon-username".into(),
            enabled: true,
            text: BarTextSource::Role(SegmentRole::User),
            icon: BarIconSource::Fixed(IconKind::Windows),
            lane: BarLane::Leading,
            color: None,
            prefix: String::new(),
            suffix: String::new(),
        }];
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        let (_, paints) = prepare_with_recipe(
            &mut pane,
            Some(&status),
            &mut content,
            &mut text,
            true,
            Default::default(),
            BarDisplay::plain(&recipe),
        );
        assert!(!paints.is_empty());
        for paint in paints {
            let item = &paint.items[paint.fragment.item];
            assert_eq!(item.value, "alice");
            assert_eq!(item.icon, Some(IconKind::Windows));
            assert_eq!(item.source_role, Some(SegmentRole::User));
            assert!(item.accessibility_label.starts_with("User "));
        }
    }

    #[test]
    fn devops_toggle_hides_customized_terminal_bands_without_changing_the_recipe() {
        use automexia_ui_model::information_bar::{BarIconSource, BarTextSource};
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(120, 20),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        Processor::default().advance(&mut terminal, b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda \x1b]133;B\x07");
        let mut recipe =
            automexia_ui_model::information_bar::preset_recipe(Default::default());
        // Literal labels can render even with no current provider contribution.
        // The display gate must therefore cover more than discovery revocation.
        for slot in &mut recipe.slots {
            slot.enabled = true;
            slot.text = BarTextSource::Literal(slot.id.clone());
            slot.icon = BarIconSource::None;
        }
        let saved = recipe.clone();
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        for (enabled, git) in [
            (true, true),
            (false, true),
            (false, false),
            (true, false),
            (true, true),
        ] {
            let mut content = RenderableContent::default();
            let mut pane = snapshot(&mut terminal, &mut content);
            let mut status = devops_status::DevOpsStatus::default();
            status.prepare_prompt_rows(
                &pane.session,
                true,
                &pane.historical_anchors,
                pane.live_anchor,
            );
            let visible = recipe.with_context(
                automexia_ui_model::information_bar::BarContextAvailability {
                    devops: enabled,
                    git,
                },
            );
            let (_, paints) = prepare_with_recipe(
                &mut pane,
                Some(&status),
                &mut content,
                &mut text,
                true,
                Default::default(),
                BarDisplay::plain(&visible),
            );
            let ids: std::collections::BTreeSet<_> = paints
                .iter()
                .map(|paint| paint.items[paint.fragment.item].slot_id.as_str())
                .collect();
            assert_eq!(ids.contains("git"), git);
            for id in ["ubuntu-wsl", "windows", "user"] {
                assert!(ids.contains(id), "core tag {id} must remain visible");
            }
            for id in [
                "production",
                "kubernetes",
                "docker",
                "azure",
                "aws",
                "gcp",
                "unknown-cloud",
                "terraform",
                "environment",
            ] {
                assert_eq!(ids.contains(id), enabled, "DevOps tag {id}");
            }
            assert_eq!(recipe, saved);
        }
    }

    fn projected_grid_pixels(
        content: &RenderableContent,
        width: u32,
        height: u32,
    ) -> Vec<u32> {
        use rio_backend::sugarloaf::grid::{
            cpu::CpuGridRenderer, GridRenderer, GridUniforms,
        };
        let config = rio_backend::config::Config::default();
        let mut renderer = super::super::Renderer::new(&config);
        renderer.named_colors = config.colors;
        renderer.colors = rio_backend::config::colors::term::List::from(&config.colors);
        let mut grid = GridRenderer::Cpu(CpuGridRenderer::new(
            content.columns as u32,
            content.screen_lines as u32,
        ));
        let mut rasterizer = crate::grid_emit::GridGlyphRasterizer::new();
        let mut glyphs = Vec::new();
        let fonts = fonts();
        for visual_row in 0..content.screen_lines {
            let Some(native_row) = content.command_rows.source_row(visual_row) else {
                grid.write_row(visual_row as u32, &[], &[]);
                continue;
            };
            crate::grid_emit::build_row_fg(
                &content.visible_rows[native_row],
                content.columns,
                visual_row as u16,
                &content.style_table,
                &content.extras,
                &renderer,
                &content.term_colors,
                &mut rasterizer,
                &mut grid,
                16.0,
                10.0,
                24.0,
                None,
                &[],
                &fonts,
                1,
                None,
                &mut glyphs,
            );
            grid.write_row(visual_row as u32, &[], &glyphs);
        }
        let uniforms = GridUniforms {
            projection: [0.0; 16],
            grid_padding: [4.0, 8.0, 0.0, 0.0],
            cursor_color: [0.0; 4],
            cursor_bg_color: [0.0; 4],
            cell_size: [10.0, 24.0],
            grid_size: [content.columns as u32, content.screen_lines as u32],
            cursor_pos: [u32::MAX; 2],
            _pad_cursor: [0; 2],
            min_contrast: 0.0,
            flags: 0,
            padding_extend: 0,
            input_colorspace: 0,
        };
        let mut pixels = vec![0x00081218; (width * height) as usize];
        grid.render_text_cpu(&mut pixels, width, height, &uniforms);
        assert!(
            pixels.iter().any(|pixel| *pixel != 0x00081218),
            "native glyphs reach pixels"
        );
        pixels
    }

    #[test]
    fn wrapped_real_font_ink_stays_inside_narrow_panes_at_fractional_scales() {
        let values = [
            "Ubuntu",
            "topic/a\u{301}-example",
            "example-space",
            "alice",
            "ok 21ms 2026-01-01 12:00:00",
        ];
        let labels: Vec<_> = values
            .iter()
            .map(|value| Label {
                text: value,
                leading: 18.0,
                padding: 4.0,
                align_end: false,
            })
            .collect();
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
            text.init_cpu();
            text.set_scale_factor(scale);
            for width in [24.0, 64.0, 120.0, 240.0, 720.0] {
                text.clear();
                let options = DrawOpts {
                    font_size: 14.0,
                    ..DrawOpts::default()
                };
                let band = pack(&labels, width - 12.0, 4.0, |_, value| {
                    text.measure(value, &options)
                })
                .unwrap();
                for fragment in &band.fragments {
                    draw_fragment_text(
                        &mut text,
                        &values[fragment.item][fragment.bytes.clone()],
                        fragment,
                        [4.0, 8.0],
                        [24.0, 14.0, 18.0],
                        [255; 4],
                    );
                }
                assert!(text.instance_count() > 0);
                for glyph in text.instances() {
                    let x = glyph.pos[0] + glyph.bearings[0] as f32;
                    assert!(
                        x >= 4.0 * scale
                            && x + glyph.glyph_size[0] as f32 <= (4.0 + width) * scale,
                        "real ink fits {width} logical pixels at scale {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn conpty_prompt_follow_keeps_live_header_and_inverse_cursor_projection() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(140, 14),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        terminal.set_resize_policy(rio_backend::crosswords::ResizePolicy::Conpty);
        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let stream = format!("\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07\x1b[36m{path}\x1b[0m\r\n\x1b]133;P;k=c;aid=1\x07λ \x1b]133;B\x07");
        Processor::default().advance(&mut terminal, stream.as_bytes());
        terminal.resize(CrosswordsSize::new(3, 2));
        terminal.resize(CrosswordsSize::new(32, 15));
        let native = terminal.grid.cursor.pos;
        let mut content = RenderableContent::default();
        let mut pane = snapshot(&mut terminal, &mut content);
        assert!(content.active_prompt_follow);
        assert!(pane.live_anchor.is_some());
        let mut status = devops_status::DevOpsStatus::default();
        status.prepare_prompt_rows(
            &pane.session,
            true,
            &pane.historical_anchors,
            pane.live_anchor,
        );
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        let (_, labels) =
            prepare(&mut pane, Some(&status), &mut content, &mut text, true);
        assert!(!labels.is_empty());
        let source_cursor = content.cursor.state.pos.row.0 as usize;
        let projected = content.command_rows.visual_row(source_cursor);
        assert!((0..content.screen_lines as isize).contains(&projected));
        assert_eq!(
            content.command_rows.native_row(projected as usize) as i32
                - content.display_offset as i32,
            native.row.0
        );
        assert_eq!(terminal.grid.cursor.pos, native);
        for (index, row) in content.visible_rows.iter().enumerate() {
            let source = rio_backend::crosswords::pos::Line(
                index as i32 - content.display_offset as i32,
            );
            assert_eq!(
                row.inner, terminal.grid[source].inner,
                "source cells and styles unchanged"
            );
        }
    }

    #[test]
    fn short_pane_keeps_all_context_reachable_without_native_history() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(12, 3),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        Processor::default().advance(&mut terminal, b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda \x1b]133;B\x07");
        let mut content = RenderableContent::default();
        let mut pane = snapshot(&mut terminal, &mut content);
        let mut status = devops_status::DevOpsStatus::default();
        status.prepare_prompt_rows(
            &pane.session,
            true,
            &pane.historical_anchors,
            pane.live_anchor,
        );
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        let (_, initial) =
            prepare(&mut pane, Some(&status), &mut content, &mut text, true);
        assert_eq!(terminal.history_size(), 0);
        assert!(content.command_rows.top() > 0);
        assert_eq!(content.command_rows.visual_row(2), 2);
        let mut seen = std::collections::BTreeSet::new();
        for (_, fragment) in initial {
            seen.insert(fragment.item);
        }
        for _ in 0..8 {
            content.scroll_lines(&mut terminal, 1);
            pane = snapshot(&mut terminal, &mut content);
            let (_, prompts) =
                prepare(&mut pane, Some(&status), &mut content, &mut text, true);
            for (_, fragment) in prompts {
                seen.insert(fragment.item);
            }
        }
        let anchor = pane.live_anchor.unwrap();
        assert_eq!(seen.len(), status.segments_for_prompt(1, &anchor).len());
        assert_eq!(content.command_rows.top(), 0);
        assert_eq!(terminal.history_size(), 0);
        let before = content.visible_rows.clone();
        pane = snapshot(&mut terminal, &mut content);
        prepare(&mut pane, None, &mut content, &mut text, true);
        assert!(!content.command_rows.expanded());
        assert_eq!(content.visible_rows, before);
    }

    #[test]
    fn tag_visibility_recomposes_prompt_rows_without_discarding_detected_context() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(12, 12),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        Processor::default().advance(&mut terminal, b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda \x1b]133;B\x07");
        let mut content = RenderableContent::default();
        let mut status = devops_status::DevOpsStatus::default();
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        text.init_cpu();
        let mut tags = rio_backend::config::presentation::TagAppearance::default();
        for enabled in [true, false, true] {
            tags.enabled = enabled;
            let mut pane = snapshot(&mut terminal, &mut content);
            let source = content.visible_rows.clone();
            status.prepare_prompt_rows(
                &pane.session,
                true,
                &pane.historical_anchors,
                pane.live_anchor,
            );
            let anchor = pane.live_anchor.unwrap();
            let detected = status
                .segments_for_prompt(pane.session.session_id, &anchor)
                .len();
            assert!(detected > 0);
            let (_, prompts) = prepare(
                &mut pane,
                visible_status(Some(&status), &tags),
                &mut content,
                &mut text,
                true,
            );
            assert_eq!(!prompts.is_empty(), enabled);
            assert_eq!(content.command_rows.expanded(), enabled);
            assert_eq!(
                status
                    .segments_for_prompt(pane.session.session_id, &anchor)
                    .len(),
                detected,
                "visibility must not erase collected context"
            );
            assert_eq!(terminal.history_size(), 0);
            assert_eq!(content.visible_rows, source);
        }
    }

    #[test]
    fn image_slices_leave_wrapped_rows_clear_and_preserve_texture_coordinates() {
        use rio_backend::crosswords::{grid::row::Row, square::Square};
        let mut content = RenderableContent {
            screen_lines: 6,
            visible_rows: vec![Row::<Square>::new(8); 6],
            ..Default::default()
        };
        content.command_rows.rebuild(6, &[(1, 3)]);
        let original = rio_backend::sugarloaf::GraphicOverlay {
            image_id: 1,
            x: 10.0,
            y: 100.0,
            width: 80.0,
            height: 60.0,
            z_index: 0,
            source_rect: [0.0, 0.0, 1.0, 1.0],
        };
        let mut images = vec![original.clone()];
        project_images(&mut images, &content, 100.0, 10.0);
        assert_eq!(images.len(), 2);
        assert_eq!((images[0].y, images[0].height), (100.0, 20.0));
        assert_eq!((images[1].y, images[1].height), (140.0, 20.0));
        assert!((images[0].source_rect[3] - 1.0 / 3.0).abs() < 0.00001);
        assert!((images[1].source_rect[1] - 1.0 / 3.0).abs() < 0.00001);
        assert!((images[1].source_rect[3] - 2.0 / 3.0).abs() < 0.00001);
        assert_eq!(content.command_rows.scroll(-2, 0, 0), 0);
        content.command_rows.rebuild(6, &[(1, 3)]);
        content.command_rows.settle(None, 6);
        let mut images = vec![original];
        project_images(&mut images, &content, 100.0, 10.0);
        assert_eq!(images.len(), 1);
        assert_eq!((images[0].y, images[0].height), (120.0, 40.0));
        assert_eq!(images[0].source_rect[3], 1.0);
    }

    fn snapshot(
        terminal: &mut Crosswords<VoidListener>,
        content: &mut RenderableContent,
    ) -> SemanticPaneRenderState {
        terminal.snapshot_visible(
            &TerminalDamage::Full,
            terminal.columns(),
            &mut content.visible_rows,
            &mut content.style_table,
            &mut content.extras,
        );
        content.columns = terminal.columns();
        content.screen_lines = terminal.screen_lines();
        content.display_offset = terminal.display_offset();
        content.active_prompt_follow = terminal.active_prompt_follow();
        content.history_size = terminal.history_size();
        content.lines_evicted = terminal.lines_evicted();
        content.cursor.state = terminal.viewport_cursor();
        content.shell_integration = true;
        content.shell_prompt_active = true;
        content.shell_name = Some("bash".into());
        content.shell_distro = Some("Ubuntu".into());
        content.shell_user = Some("alice".into());
        let mut pane = super::super::semantic_snapshot(
            content,
            (10.0, 24.0),
            rio_backend::config::layout::Margin {
                left: 4.0,
                top: 8.0,
                right: 0.0,
                bottom: 0.0,
            },
            1.0,
            true,
            (1, 0),
        );
        // Freeze only the clock fields; prompt identities, blank rows, and
        // result ownership must come from the parser, never fixture injection.
        for result in &mut pane.command_results {
            result.elapsed_ms = Some(21);
            result.completed_at = Some(
                rio_backend::crosswords::grid::row::SemanticCommandTimestamp {
                    unix_ms: 1767268800000,
                    year: 2026,
                    month: 1,
                    day: 1,
                    hour: 12,
                    minute: 0,
                    second: 0,
                },
            );
        }
        pane
    }

    fn gaps(between: u8, below: u8, above: u8) -> CommandSpacing {
        use rio_backend::config::presentation::SpacingLines;
        CommandSpacing {
            between_commands: SpacingLines::new(between),
            below_information_bar: SpacingLines::new(below),
            above_timestamp: SpacingLines::new(above),
        }
    }

    #[test]
    fn block_gaps_place_each_setting_around_the_bar_and_completion_time() {
        let spacing = gaps(2, 1, 3);
        let block = |above, split, inside, below| BlockGaps {
            above,
            split,
            inside,
            below,
        };
        // On the bar's own line both settings share one boundary.
        assert_eq!(
            block_gaps(spacing, Some((0, 0)), Some(0)),
            block(3, 0, 0, 1)
        );
        assert_eq!(
            block_gaps(spacing, Some((0, 1)), Some(1)),
            block(3, 0, 0, 1)
        );
        // A time line above or below the bar is spaced on its own.
        assert_eq!(
            block_gaps(spacing, Some((1, 2)), Some(0)),
            block(3, 1, 2, 1)
        );
        assert_eq!(
            block_gaps(spacing, Some((0, 0)), Some(1)),
            block(2, 1, 3, 1)
        );
        // A first prompt has no completion; hidden tags have no bar to space.
        assert_eq!(block_gaps(spacing, Some((0, 0)), None), block(2, 0, 0, 1));
        assert_eq!(block_gaps(spacing, None, Some(0)), block(3, 0, 0, 0));
        assert_eq!(block_gaps(spacing, None, None), block(2, 0, 0, 0));
        assert_eq!(
            block_gaps(CommandSpacing::default(), Some((0, 0)), Some(0)),
            BlockGaps::default()
        );
    }

    #[test]
    fn spacing_widens_existing_bands_without_replacing_them() {
        let mut spans = vec![(2, 3)];
        widen(&mut spans, 2, 2);
        widen(&mut spans, 0, 1);
        widen(&mut spans, 4, 1);
        widen(&mut spans, 3, 0);
        assert_eq!(spans, [(0, 2), (2, 5), (4, 2)]);
    }

    const TWO_COMMANDS: &[u8] = b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda one\x1b]133;B\x07\r\n\x1b]133;C\x07output\r\n\x1b]133;D;0\x07\x1b]133;A;aid=2\x07 \r\n\x1b]133;P;k=c;aid=2\x07/work\r\n\x1b]133;P;k=c;aid=2\x07lambda \x1b]133;B\x07";

    struct Spaced {
        content: RenderableContent,
        pane: SemanticPaneRenderState,
        prompts: Vec<PromptPaint>,
    }

    /// Lay out real parser output, checking that the terminal is left alone.
    fn spaced(
        stream: &[u8],
        spacing: CommandSpacing,
        position: rio_backend::config::presentation::TimestampPosition,
        tags: bool,
    ) -> Spaced {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(80, 40),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        let mut parser = Processor::default();
        let mut content = RenderableContent::default();
        let mut status = devops_status::DevOpsStatus::default();
        // A prompt keeps its context only if it was seen while it was live, so
        // capture the first one before its command runs.
        let split = stream
            .windows(7)
            .position(|window| window == b"\x1b]133;C")
            .unwrap_or(0);
        for chunk in [&stream[..split], &stream[split..]] {
            parser.advance(&mut terminal, chunk);
            let pane = snapshot(&mut terminal, &mut content);
            status.prepare_prompt_rows(
                &pane.session,
                true,
                &pane.historical_anchors,
                pane.live_anchor,
            );
        }
        let cursor = terminal.grid.cursor.pos;
        let mut pane = snapshot(&mut terminal, &mut content);
        let source = content.visible_rows.clone();
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        text.init_cpu();
        let recipe =
            automexia_ui_model::information_bar::preset_recipe(Default::default());
        let (_, prompts) = prepare_with_recipe(
            &mut pane,
            tags.then_some(&status),
            &mut content,
            &mut text,
            true,
            rio_backend::config::presentation::TimestampAppearance {
                date_position: Some(position),
                time_position: Some(position),
                result_position: Some(position),
                ..Default::default()
            },
            BarDisplay {
                spacing,
                ..BarDisplay::plain(&recipe)
            },
        );
        assert_eq!(content.visible_rows, source);
        assert_eq!(terminal.grid.cursor.pos, cursor);
        assert_eq!(terminal.history_size(), 0);
        Spaced {
            content,
            pane,
            prompts,
        }
    }

    fn visual_rows(content: &RenderableContent, count: usize) -> Vec<isize> {
        (0..count)
            .map(|row| content.command_rows.visual_row(row))
            .collect()
    }

    #[test]
    fn command_spacing_adds_blank_display_lines_only_where_configured() {
        use rio_backend::config::presentation::TimestampPosition::Right;
        // Rows: bar, path, input, output, bar with completion, path, input.
        let plain = spaced(TWO_COMMANDS, CommandSpacing::default(), Right, false);
        assert!(!plain.content.command_rows.expanded());

        let between = spaced(TWO_COMMANDS, gaps(2, 0, 0), Right, false);
        assert_eq!(visual_rows(&between.content, 7), [0, 1, 2, 3, 6, 7, 8]);
        for blank in [4, 5] {
            assert_eq!(between.content.command_rows.source_row(blank), None);
            assert_eq!(between.content.command_rows.native_row(blank), 3);
        }
        assert_eq!(between.content.command_rows.source_row(6), Some(4));
        // The completion label moves with its line.
        let label = &between.pane.completion_labels[0];
        assert_eq!(label.anchor.y, 8.0 + 6.0 * 24.0);
        assert!(label.fragments.iter().all(|fragment| fragment.row == 0));

        // Sharing the bar's line, the larger of the two settings applies.
        let shared = spaced(TWO_COMMANDS, gaps(2, 0, 3), Right, false);
        assert_eq!(visual_rows(&shared.content, 7), [0, 1, 2, 3, 7, 8, 9]);

        // Without tags there is no information bar to space.
        let unused = spaced(TWO_COMMANDS, gaps(0, 3, 0), Right, false);
        assert!(!unused.content.command_rows.expanded());
    }

    #[test]
    fn command_spacing_separates_the_information_bar_from_the_input_lines() {
        use rio_backend::config::presentation::TimestampPosition::Right;
        let plain = spaced(TWO_COMMANDS, CommandSpacing::default(), Right, true);
        let below = spaced(TWO_COMMANDS, gaps(0, 2, 0), Right, true);
        for block in [1, 2] {
            assert!(below
                .prompts
                .iter()
                .any(|paint| paint.anchor.generation == Some(block)));
        }
        assert_eq!(below.prompts.len(), plain.prompts.len());
        let shift = |row: usize| {
            below.content.command_rows.visual_row(row)
                - plain.content.command_rows.visual_row(row)
        };
        // Each bar stays put; its path and input lines move two lines down.
        assert_eq!((shift(0), shift(1), shift(2), shift(3)), (0, 2, 2, 2));
        assert_eq!((shift(4), shift(5), shift(6)), (2, 4, 4));
    }

    #[test]
    fn command_spacing_above_the_completion_time_splits_it_from_the_next_bar() {
        use rio_backend::config::presentation::TimestampPosition::{
            AboveRight, BelowRight,
        };
        for (position, between, above, lead, inside) in
            [(AboveRight, 2, 1, 1, 2), (BelowRight, 2, 1, 2, 1)]
        {
            let plain = spaced(TWO_COMMANDS, CommandSpacing::default(), position, true);
            let gapped = spaced(TWO_COMMANDS, gaps(between, 0, above), position, true);
            // Lines before the second block, then lines inside it.
            let shift = |row: usize| {
                gapped.content.command_rows.visual_row(row)
                    - plain.content.command_rows.visual_row(row)
            };
            assert_eq!(shift(3), 0, "{position:?}");
            assert_eq!(shift(4), lead as isize, "{position:?}");
            assert_eq!(shift(5), (lead + inside) as isize, "{position:?}");
            let second_bar = |layout: &Spaced| {
                layout
                    .prompts
                    .iter()
                    .filter(|paint| paint.anchor.generation == Some(2))
                    .map(|paint| paint.fragment.row)
                    .min()
                    .unwrap()
            };
            let time =
                |layout: &Spaced| layout.pane.completion_labels[0].fragments[0].row;
            let distance = |layout: &Spaced| {
                (second_bar(layout) as isize - time(layout) as isize).unsigned_abs()
            };
            assert_eq!(distance(&gapped), distance(&plain) + inside, "{position:?}");
        }
    }

    #[test]
    fn command_spacing_covers_prompts_without_a_reserved_information_line() {
        use rio_backend::config::presentation::TimestampPosition::Right;
        // Plain OSC 133 shells: output, then a command that prints nothing.
        let stream = b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07file\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07true\r\n\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07";
        let layout = spaced(stream, gaps(1, 0, 0), Right, false);
        // Rows: prompt, output, prompt, prompt. One line before each later one.
        assert_eq!(visual_rows(&layout.content, 4), [0, 1, 3, 5]);
        assert_eq!(layout.content.command_rows.source_row(2), None);

        // Unmarked output has no command boundaries to space.
        let unmarked = spaced(b"one\r\ntwo\r\nthree", gaps(4, 4, 4), Right, true);
        assert!(!unmarked.content.command_rows.expanded());
    }

    #[test]
    fn presentation_timestamp_toggle_recomposes_parser_owned_labels_at_each_width() {
        let stream = b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda one\x1b]133;B\x07\r\n\x1b]133;C\x07output\r\n\x1b]133;D;0\x07\x1b]133;A;aid=2\x07 \r\n\x1b]133;P;k=c;aid=2\x07/work\r\n\x1b]133;P;k=c;aid=2\x07lambda \x1b]133;B\x07";
        for cols in [80, 24, 12] {
            let mut terminal = Crosswords::new(
                CrosswordsSize::new(cols, 32),
                rio_backend::ansi::CursorShape::Block,
                VoidListener {},
                WindowId::from(0),
                0,
                256,
            );
            let mut parser = Processor::default();
            for chunk in stream.chunks(3) {
                parser.advance(&mut terminal, chunk);
            }
            let mut content = RenderableContent::default();
            let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
            text.init_cpu();
            for show in [true, false, true] {
                let mut pane = snapshot(&mut terminal, &mut content);
                assert_eq!(pane.command_results.len(), 1);
                let result = pane.command_results[0];
                let expected = command_results::complete_result_label(&result, show);
                let source = content.visible_rows.clone();
                let cursor = terminal.grid.cursor.pos;
                let history = terminal.history_size();
                prepare(&mut pane, None, &mut content, &mut text, show);
                assert_eq!(pane.completion_labels.len(), 1);
                let label = &pane.completion_labels[0];
                let restored: String = label
                    .fragments
                    .iter()
                    .map(|fragment| &label.text[fragment.bytes.clone()])
                    .collect();
                assert_eq!(restored, expected);
                assert_eq!(restored.contains("2026-01-01 12:00:00"), show);
                assert_eq!(terminal.grid.cursor.pos, cursor);
                assert_eq!(terminal.history_size(), history);
                assert_eq!(content.visible_rows, source);
                assert_eq!(pane.command_results[0].completed_at, result.completed_at);
                assert_eq!(pane.command_results[0].elapsed_ms, result.elapsed_ms);
                assert_eq!(pane.command_results[0].exit_code, result.exit_code);
            }
        }
    }

    #[test]
    fn timestamp_positions_recompose_real_prompt_bands_without_mutating_terminal_rows() {
        use rio_backend::config::presentation::{TimestampAppearance, TimestampPosition};
        let stream = b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda one\x1b]133;B\x07\r\n\x1b]133;C\x07output\r\n\x1b]133;D;0\x07\x1b]133;A;aid=2\x07 \r\n\x1b]133;P;k=c;aid=2\x07/work\r\n\x1b]133;P;k=c;aid=2\x07lambda \x1b]133;B\x07";
        for cols in [80, 24, 12, 80] {
            let mut terminal = Crosswords::new(
                CrosswordsSize::new(cols, 48),
                rio_backend::ansi::CursorShape::Block,
                VoidListener {},
                WindowId::from(0),
                0,
                256,
            );
            let mut parser = Processor::default();
            for chunk in stream.chunks(3) {
                parser.advance(&mut terminal, chunk);
            }
            let mut content = RenderableContent::default();
            let mut text_engine = rio_backend::sugarloaf::text::Text::new(&fonts());
            text_engine.init_cpu();
            let recipe =
                automexia_ui_model::information_bar::preset_recipe(Default::default());
            for position in TimestampPosition::ALL {
                let mut pane = snapshot(&mut terminal, &mut content);
                let mut status = devops_status::DevOpsStatus::default();
                status.prepare_prompt_rows(
                    &pane.session,
                    true,
                    &pane.historical_anchors,
                    pane.live_anchor,
                );
                let source = content.visible_rows.clone();
                let cursor = terminal.grid.cursor.pos;
                let result = pane.command_results[0];
                let appearance = TimestampAppearance {
                    date_position: Some(*position),
                    time_position: Some(TimestampPosition::BelowRight),
                    result_position: Some(TimestampPosition::AboveLeft),
                    ..Default::default()
                };
                let (_, prompts) = prepare_with_recipe(
                    &mut pane,
                    Some(&status),
                    &mut content,
                    &mut text_engine,
                    true,
                    appearance,
                    BarDisplay::plain(&recipe),
                );
                assert!(!prompts.is_empty());
                assert_eq!(pane.completion_labels.len(), 1);
                let label = &pane.completion_labels[0];
                let restored: String = label
                    .fragments
                    .iter()
                    .map(|fragment| &label.text[fragment.bytes.clone()])
                    .collect();
                assert_eq!(restored, label.text);
                assert!(restored.contains("2026-01-01"));
                assert!(restored.contains("12:00:00"));
                assert_eq!(content.visible_rows, source);
                assert_eq!(terminal.grid.cursor.pos, cursor);
                assert_eq!(pane.command_results[0].completed_at, result.completed_at);
                assert_eq!(pane.command_results[0].key, result.key);
            }
        }
    }

    #[test]
    fn narrow_prompt_band_cannot_give_all_its_width_to_the_timestamp() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(80, 16),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            256,
        );
        let stream = b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07lambda one\x1b]133;B\x07\r\n\x1b]133;C\x07output\r\n\x1b]133;D;0\x07\x1b]133;A;aid=2\x07 \r\n\x1b]133;P;k=c;aid=2\x07/work\r\n\x1b]133;P;k=c;aid=2\x07lambda \x1b]133;B\x07";
        let mut parser = Processor::default();
        for chunk in stream.chunks(3) {
            parser.advance(&mut terminal, chunk);
        }
        let mut content = RenderableContent::default();
        let mut status = devops_status::DevOpsStatus::default();
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts());
        text.init_cpu();
        let mut original_pixels: Option<Vec<u32>> = None;
        for cols in [80, 24, 12, 24, 80] {
            terminal.resize(CrosswordsSize::new(cols, 16));
            let mut pane = snapshot(&mut terminal, &mut content);
            assert_eq!(pane.command_results.len(), 1);
            status.prepare_prompt_rows(
                &pane.session,
                true,
                &pane.historical_anchors,
                pane.live_anchor,
            );
            let source = content.visible_rows.clone();
            let cursor = terminal.grid.cursor.pos;
            let history = terminal.history_size();
            let (_, paints) =
                prepare(&mut pane, Some(&status), &mut content, &mut text, true);
            assert_eq!(terminal.grid.cursor.pos, cursor);
            assert_eq!(terminal.history_size(), history);
            assert_eq!(content.visible_rows, source);
            let anchor = pane.live_anchor.unwrap();
            let expected = status.segments_for_prompt(1, &anchor);
            assert!(!expected.is_empty());
            for (item, segment) in expected.iter().enumerate() {
                let restored: String = paints
                    .iter()
                    .filter(|(a, f)| a.generation == anchor.generation && f.item == item)
                    .map(|(_, f)| &segment.value[f.bytes.clone()])
                    .collect();
                assert_eq!(
                    restored, segment.value,
                    "all context survives at {cols} columns"
                );
            }
            let completion = &pane.completion_labels[0];
            let restored: String = completion
                .fragments
                .iter()
                .map(|f| &completion.text[f.bytes.clone()])
                .collect();
            assert_eq!(restored, completion.text);
            assert!(restored.contains("2026-01-01 12:00:00"));
            let mut rectangles = Vec::new();
            for (anchor, fragment) in &paints {
                rectangles.push((
                    anchor.y + fragment.row as f32 * 24.0,
                    fragment.x,
                    fragment.width,
                ));
            }
            for fragment in &completion.fragments {
                rectangles.push((
                    completion.anchor.y + fragment.row as f32 * 24.0,
                    fragment.x,
                    fragment.width,
                ));
            }
            for (index, &(y, x, width)) in rectangles.iter().enumerate() {
                assert!(x >= 0.0 && x + width <= cols as f32 * 10.0 - 12.0 + 0.001);
                for &(other_y, other_x, other_width) in &rectangles[index + 1..] {
                    assert!(
                        y != other_y
                            || x + width <= other_x
                            || other_x + other_width <= x
                    );
                }
            }
            assert_eq!(content.command_rows.expanded(), cols < 80);
            if cols == 24 {
                let origins: Vec<_> =
                    (0..8).map(|row| content.command_rows.origin(row)).collect();
                // Two context chips fit the first line; the complete status,
                // date and time require two further lines at this font size.
                assert_eq!(origins, [0, 1, 2, 3, 4, 7, 8, 9]);
            }

            text.clear();
            let metrics = devops_status::prompt_tag_metrics(24.0);
            for (anchor, fragment) in &paints {
                let value = &status.segments_for_prompt(1, anchor)[fragment.item].value
                    [fragment.bytes.clone()];
                draw_fragment_text(
                    &mut text,
                    value,
                    fragment,
                    [anchor.x, anchor.y],
                    [24.0, metrics.font_size, metrics.height],
                    [80, 210, 240, 255],
                );
            }
            for fragment in &completion.fragments {
                draw_fragment_text(
                    &mut text,
                    &completion.text[fragment.bytes.clone()],
                    fragment,
                    [completion.anchor.x, completion.anchor.y],
                    [24.0, metrics.font_size, metrics.height],
                    [90, 240, 150, 255],
                );
            }
            assert!(text.instance_count() > 0);
            let width = cols as u32 * 10 + 8;
            let height = 16 * 24 + 16;
            for glyph in text.instances() {
                let left = glyph.pos[0] + glyph.bearings[0] as f32;
                let top = glyph.pos[1] + glyph.bearings[1] as f32;
                assert!(
                    left >= 4.0
                        && left + glyph.glyph_size[0] as f32 <= width as f32 - 4.0,
                    "metadata ink fits pane at {cols} columns"
                );
                assert!(
                    top >= 8.0 && top + glyph.glyph_size[1] as f32 <= height as f32 - 8.0
                );
            }
            let mut pixels = projected_grid_pixels(&content, width, height);
            let grid_pixels = pixels.clone();
            text.render_cpu_base(&mut pixels, width, height);
            // Standalone Text has no window frame finalizer. Paint both
            // partitions so a nonempty draw queue must produce real pixels.
            text.render_cpu_modal(&mut pixels, width, height);
            assert!(
                pixels.iter().zip(&grid_pixels).any(|(a, b)| a != b),
                "metadata reaches the actual grid frame"
            );
            if cols == 80 {
                if let Some(original) = &original_pixels {
                    assert_eq!(
                        pixels.iter().zip(original).filter(|(a, b)| a != b).count(),
                        0,
                        "exact metadata pixels after restore"
                    );
                } else {
                    original_pixels = Some(pixels.clone());
                }
            }
            if cols == 24 {
                if let Some(path) = std::env::var_os("AUTOMEXIA_COMMAND_INFO_PREVIEW") {
                    image_rs::RgbImage::from_fn(width, height, |x, y| {
                        let pixel = pixels[(y * width + x) as usize];
                        image_rs::Rgb([
                            (pixel >> 16) as u8,
                            (pixel >> 8) as u8,
                            pixel as u8,
                        ])
                    })
                    .save(path)
                    .expect("fictional command information preview");
                }
            }
        }
    }
}
