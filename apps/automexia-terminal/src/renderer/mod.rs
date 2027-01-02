pub(crate) mod agent_status;
pub mod assistant;
mod command_info;
pub(crate) mod command_input;
pub mod command_palette;
pub mod command_results;
pub mod compatibility_inspector;
pub mod confirm_quit;
pub mod connection_hub;
pub(crate) mod context_menu;
pub mod custom_cursor;
pub(crate) mod decision_card;
pub mod devops_status;
pub mod helpers;
#[cfg(test)]
mod inline_table_tests;
mod inline_tables;
pub(crate) use inline_tables::{status_row_colors, RoleColors, RowStatus};
pub mod island;
#[cfg(test)]
mod output_snapshot_tests;
pub(crate) mod paste_preview;
pub(crate) mod remote_session_metadata;
#[cfg(test)]
mod remote_session_metadata_tests;
pub mod responsive;
pub mod scrollbar;
pub mod search;
pub mod session_footer;
pub(crate) mod session_metadata;
#[cfg(test)]
mod session_metadata_tests;
mod suggestion_text;
pub mod suggestions;
pub(crate) mod tab_menu;
pub(crate) mod tab_sidebar;
pub(crate) mod table_style;
pub(crate) mod text_fit;
pub(crate) mod timestamps;
pub mod trail_cursor;
pub(crate) mod ui_theme;
pub mod utils;
#[cfg(windows)]
pub(crate) mod wsl_setup;
mod wsl_start;

use rio_backend::crosswords::grid::row::{Row, SemanticPrompt};
use rio_backend::crosswords::grid::Dimensions;
use rio_backend::crosswords::pos::Line;
use rio_backend::crosswords::square::Square;
use rio_backend::event::TerminalDamage;

use crate::context::renderable::{PendingUpdate, RenderableContent};
use crate::context::ContextManager;
use crate::crosswords::style::{Style as CellStyle, StyleFlags};
use rio_backend::config::colors::term::TermColors;
use rio_backend::config::colors::{
    term::List, AnsiColor, ColorArray, Colors, NamedColor,
};
use rio_backend::config::navigation::Navigation;
use rio_backend::config::presentation::StructureAppearance;
use rio_backend::config::Config;
use rio_backend::event::EventProxy;
use rio_backend::sugarloaf::Sugarloaf;
use rustc_hash::FxHashMap;

/// The window-bg clear alpha that flows into sugarloaf's
/// `set_background_color`. Stored on the renderer and re-applied on
/// every `effective_bg` write so OSC 11 changes don't reset
/// transparency to 1.0.
///
/// - Supported glass blur styles force `0.0` so the macOS-26 `NSGlassEffectView`
///   under the metal layer is what shows through.
/// - Otherwise it's the configured `window.opacity`, clamped to
///   `[0, 1]`.
#[inline]
pub(crate) fn window_bg_alpha(config: &Config) -> f32 {
    #[cfg(target_os = "macos")]
    let glass_available = config.window.blur.is_glass()
        && rio_window::platform::macos::liquid_glass_available();
    #[cfg(not(target_os = "macos"))]
    let glass_available = false;
    window_bg_alpha_with_glass(config, glass_available)
}

fn window_bg_alpha_with_glass(config: &Config, glass_available: bool) -> f32 {
    if !config.renderer.supports_window_transparency() {
        1.0
    } else if glass_available && config.window.blur.is_glass() {
        0.0
    } else {
        config.window.effective_opacity()
    }
}

#[inline]
fn dynamic_background_for(
    config: &Config,
    named_colors: &Colors,
) -> ([f32; 4], rio_backend::sugarloaf::Color, bool) {
    let mut dynamic_background =
        (named_colors.background.0, named_colors.background.1, false);
    // Startup and later OSC/background updates must use the same window alpha.
    // Theme RGBA and partially transparent wallpaper never replace this clear;
    // images blend over it while default grid cells remain transparent to them.
    let alpha = window_bg_alpha(config);
    dynamic_background.1.a = f64::from(alpha);
    dynamic_background.2 = alpha < 1.0 || config.window.background_image.is_some();
    dynamic_background
}

pub use rio_backend::sugarloaf::{atlas_image_key, kitty_image_key};

/// Publish bounded logical-row classifications and source-style ownership with
/// their dirty-row invalidation. UI/cursor-only frames retain these allocations.
fn refresh_output_classifications(
    content: &mut RenderableContent,
    damage: TerminalDamage,
    output_eligible: bool,
    structure: Option<StructureAppearance>,
    first_continues: bool,
) {
    let eligibility_changed = content.output_colors_eligible != output_eligible;
    // Turning the structure engine on or off, or changing what it colors,
    // repaints the whole viewport.
    let structure_changed = content.output_structure.setting != structure;
    content.output_structure.setting = structure;
    if structure_changed {
        content.frame_damage = TerminalDamage::Full;
    }
    if eligibility_changed {
        content.output_colors_eligible = output_eligible;
        content.frame_damage = TerminalDamage::Full;
        if !output_eligible {
            // Alternate-screen/mouse applications own their complete native
            // viewport, including initially blank rows after a shell clear.
            content.command_rows.clear_before(0);
        }
    }
    if eligibility_changed
        || structure_changed
        || !matches!(damage, TerminalDamage::Noop | TerminalDamage::CursorOnly)
    {
        content.input_accents.refresh(
            &mut content.visible_rows,
            content.columns,
            output_eligible,
        );
        if output_eligible {
            crate::grid_emit::classify_visible_output_structured(
                &content.visible_rows,
                content.columns,
                first_continues,
                &mut content.output_classification_pending,
                &mut content.output_accents_pending,
                &mut content.output_classification_scratch,
                &mut content.output_structure,
            );
            // A write to the final softwrapped fragment can change the entire
            // logical row's status or move fields on retained source fragments.
            for (index, row) in content.visible_rows.iter_mut().enumerate() {
                let accents_changed = content.output_accents.row(index)
                    != content.output_accents_pending.row(index)
                    || content.output_accents.icon(index)
                        != content.output_accents_pending.icon(index);
                if content.output_classifications.get(index)
                    != content.output_classification_pending.get(index)
                    || accents_changed
                {
                    row.dirty = true;
                }
            }
            std::mem::swap(
                &mut content.output_classifications,
                &mut content.output_classification_pending,
            );
            std::mem::swap(
                &mut content.output_accents,
                &mut content.output_accents_pending,
            );
            command_results::protect_source_rows(content);
        } else {
            content.output_classifications.clear();
            content.output_accents.clear();
            content.output_background_protected.clear();
        }
    }
}

#[inline]
fn terminal_row_is_blank(row: &Row<Square>) -> bool {
    row.inner
        .iter()
        .all(|square| square.is_bg_only() || matches!(square.c(), '\0' | ' '))
}

#[inline]
fn terminal_row_first_character(row: &Row<Square>) -> Option<char> {
    row.inner
        .iter()
        .map(|square| square.c())
        .find(|character| !matches!(character, '\0' | ' '))
}

#[inline]
fn terminal_row_starts_like_path(row: &Row<Square>) -> bool {
    let mut characters = row
        .inner
        .iter()
        .map(|square| square.c())
        .filter(|character| !matches!(character, '\0' | ' '));
    let first = characters.next();
    let second = characters.next();
    matches!(first, Some('/' | '~' | '\\')) || second == Some(':')
}

/// Recover Automexia's reserved context row when Readline/ZLE/PSReadLine has
/// dropped OSC row metadata during resize. The lambda-owned command row plus a
/// path-shaped nonblank run and a blank predecessor form a narrow, deterministic
/// signature; ordinary command output is not treated as a prompt.
#[inline]
fn synthetic_prompt_visual_anchor(
    rows: &[Row<Square>],
    command_index: usize,
) -> Option<usize> {
    if command_index < 2
        || terminal_row_first_character(&rows[command_index]) != Some('λ')
        || terminal_row_is_blank(&rows[command_index - 1])
    {
        return None;
    }

    let mut first_path_row = command_index - 1;
    while first_path_row > 0 && !terminal_row_is_blank(&rows[first_path_row - 1]) {
        first_path_row -= 1;
    }
    if first_path_row == 0
        || !terminal_row_starts_like_path(&rows[first_path_row])
        || !terminal_row_is_blank(&rows[first_path_row - 1])
    {
        return None;
    }
    Some(first_path_row - 1)
}

/// The first-paint fallback is intentionally conservative. During an extreme
/// resize the reserved context row can be reflowed above the viewport while
/// the editable prompt lands on row one. Treating the first *nonblank* row as
/// the context anchor would then paint metadata over the complete path until
/// the shell finishes its SIGWINCH redisplay.
#[inline]
fn first_paint_prompt_visual_anchor(
    rows: &[Row<Square>],
    cursor_row: i32,
) -> Option<usize> {
    if cursor_row != 1 {
        return None;
    }
    rows.first()
        .filter(|row| terminal_row_is_blank(row))
        .map(|_| 0)
}

/// Return the physical row where renderer-owned prompt context belongs.
///
/// Readline can move the managed `Prompt` marker onto the first path row while
/// handling a resize. The reserved blank row is still directly above it; use
/// that row for overlays so neither context nor completion status obscures the
/// complete path. Legacy OSC prompts without a stable `aid` remain untouched.
#[inline]
fn prompt_visual_anchor(rows: &[Row<Square>], semantic_index: usize) -> Option<usize> {
    let row = &rows[semantic_index];
    if row.semantic_prompt == SemanticPrompt::Prompt
        && row.semantic_prompt_id.is_some()
        && !terminal_row_is_blank(row)
    {
        if semantic_index == 0 {
            // The managed context row was reflowed just above the visible
            // viewport. Row zero is the path tail, never a safe substitute.
            return None;
        }
        let mut first_path_row = semantic_index;
        while first_path_row > 0 && !terminal_row_is_blank(&rows[first_path_row - 1]) {
            first_path_row -= 1;
        }
        if first_path_row > 0 && terminal_row_is_blank(&rows[first_path_row - 1]) {
            return Some(first_path_row - 1);
        }
        // The reserved context row is above the visible viewport. Do not draw
        // over the remaining visible path tail; scrolling up will make the
        // real anchor recoverable again.
        return None;
    }

    // Repeated native resize events can rotate a blank managed Prompt row to
    // the end of its already-wrapped path run. Recover the reserved blank row
    // immediately before that run, preserving the visual contract even while
    // Readline is concurrently processing SIGWINCH.
    if let Some(prompt_id) = row.semantic_prompt_id {
        if row.semantic_prompt == SemanticPrompt::Prompt
            && terminal_row_is_blank(row)
            && semantic_index > 0
            && rows[semantic_index - 1].semantic_prompt
                == SemanticPrompt::PromptContinuation
            && rows[semantic_index - 1].semantic_prompt_id == Some(prompt_id)
        {
            let mut first_path_row = semantic_index - 1;
            while first_path_row > 0
                && rows[first_path_row - 1].semantic_prompt
                    == SemanticPrompt::PromptContinuation
                && rows[first_path_row - 1].semantic_prompt_id == Some(prompt_id)
            {
                first_path_row -= 1;
            }
            if first_path_row > 0 && terminal_row_is_blank(&rows[first_path_row - 1]) {
                return Some(first_path_row - 1);
            }
        }

        // Some Readline redisplays drop continuation metadata while keeping
        // the cell order. The lambda row is an unambiguous managed-prompt
        // boundary: when it follows a blank Prompt marker and nonblank rows
        // precede that marker, those rows are the complete path run. Move the
        // visual context to the blank row immediately before the run.
        if row.semantic_prompt == SemanticPrompt::Prompt
            && terminal_row_is_blank(row)
            && semantic_index > 0
            && semantic_index + 1 < rows.len()
            && terminal_row_first_character(&rows[semantic_index + 1]) == Some('λ')
            && !terminal_row_is_blank(&rows[semantic_index - 1])
        {
            let mut first_path_row = semantic_index - 1;
            while first_path_row > 0 && !terminal_row_is_blank(&rows[first_path_row - 1])
            {
                first_path_row -= 1;
            }
            if first_path_row > 0 && terminal_row_is_blank(&rows[first_path_row - 1]) {
                return Some(first_path_row - 1);
            }
        }
    }

    Some(semantic_index)
}

/// `prompt_visual_anchor`, except around a prompt the person kept. Those rows
/// are theirs, so only a blank one takes overlays and nothing is searched for
/// above it.
#[inline]
fn anchor_row(
    rows: &[Row<Square>],
    semantic_index: usize,
    own_prompt: bool,
) -> Option<usize> {
    if own_prompt {
        return terminal_row_is_blank(&rows[semantic_index]).then_some(semantic_index);
    }
    prompt_visual_anchor(rows, semantic_index)
}

/// Synchronize a small optional terminal-metadata string without allocating
/// when its value is unchanged. This sits on the PTY-damage path, where the
/// title and shell facts are usually stable across thousands of frames.
#[inline]
fn sync_optional_metadata(target: &mut Option<String>, source: Option<&String>) {
    let source = source.filter(|value| {
        value.len() <= automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES
            && !value.trim().is_empty()
    });
    match (target.as_mut(), source) {
        (Some(current), Some(source)) if current == source => {}
        (Some(current), Some(source)) => current.clone_from(source),
        (None, Some(source)) => *target = Some(source.clone()),
        (Some(_), None) => *target = None,
        (None, None) => {}
    }
}

/// Publish the terminal's shell facts into the renderer-owned session snapshot.
fn sync_session_metadata<T: rio_backend::event::EventListener>(
    content: &mut RenderableContent,
    terminal: &rio_backend::crosswords::Crosswords<T>,
) {
    content.remote_session.observe(terminal);
    if content.remote_session.active() {
        // Scoped remote strings never authorize local discovery, clone paths,
        // executable selection or WSL inference. Keep the display owner separate.
        content.current_directory = None;
        content.terminal_title.clear();
        content.shell_distro = None;
        content.shell_os_name = None;
        content.shell_os_version = None;
        content.shell_name = None;
        content.shell_user = None;
        content.shell_path = None;
        content.shell_environment.clear();
        content.seeded_session_metadata = false;
        content.shell_integration = content
            .remote_session
            .presentation()
            .is_some_and(|remote| remote.ready);
        content.session_context_rejected = true;
        return;
    }
    let limit = automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES;
    let oversized_title = terminal.title.len() > limit;
    let oversized_cwd = terminal
        .current_directory
        .as_ref()
        .is_some_and(|path| path.as_os_str().len() > limit);
    if oversized_title {
        content.terminal_title.clear();
    }
    if oversized_cwd {
        content.current_directory = None;
    }
    if oversized_title || oversized_cwd {
        content.session_context_rejected = true;
    }
    let admission = content.session_metadata.observe(terminal);
    if matches!(admission, session_metadata::Admission::Retain) {
        return;
    }
    let metadata = |name: &str| admission.value(terminal, name);
    let live_shell_integration =
        metadata("automexia_shell").is_some_and(|value| value == "1");
    let oversized_shell_metadata = [
        "automexia_distro",
        "automexia_os_version",
        "automexia_shell_name",
        "automexia_shell_user",
        "automexia_shell_path",
    ]
    .into_iter()
    .filter_map(metadata)
    .any(|value| value.len() > limit);
    let invalid_location_hint = [
        "automexia_env_HOME",
        "automexia_env_KUBECONFIG",
        "automexia_env_HOMEDRIVE",
        "automexia_env_HOMEPATH",
        "automexia_env_USERPROFILE",
    ]
    .into_iter()
    .filter_map(metadata)
    .any(|value| value.len() > limit || value.chars().any(char::is_control));
    let invalid_selector_hint = automexia_devops::SHELL_SELECTOR_HINTS
        .into_iter()
        .filter_map(|(_, source)| metadata(source))
        .any(|value| value.len() > 256 || value.chars().any(char::is_control));
    content.session_context_rejected = oversized_title
        || oversized_cwd
        || metadata("automexia_os_name").is_some_and(|name| {
            !name.is_empty() && !automexia_extension_api::valid_os_name(name)
        })
        || oversized_shell_metadata
        || invalid_location_hint
        || invalid_selector_hint;
    let retain_seed = content.seeded_session_metadata && !live_shell_integration;
    let bounded_cwd = terminal
        .current_directory
        .as_ref()
        .filter(|path| path.as_os_str().len() <= limit);
    if (oversized_cwd || !retain_seed || bounded_cwd.is_some())
        && content.current_directory.as_ref() != bounded_cwd
    {
        content.current_directory = bounded_cwd.cloned();
    }
    let bounded_title = if !oversized_title {
        terminal.title.as_str()
    } else {
        ""
    };
    if (oversized_title || !retain_seed || !terminal.title.trim().is_empty())
        && content.terminal_title != bounded_title
    {
        content.terminal_title.clear();
        content.terminal_title.push_str(bounded_title);
    }
    if !retain_seed {
        sync_optional_metadata(&mut content.shell_distro, metadata("automexia_distro"));
        sync_optional_metadata(
            &mut content.shell_os_name,
            metadata("automexia_os_name").filter(|value| {
                value.is_empty() || automexia_extension_api::valid_os_name(value)
            }),
        );
        sync_optional_metadata(
            &mut content.shell_os_version,
            metadata("automexia_os_version"),
        );
        sync_optional_metadata(&mut content.shell_name, metadata("automexia_shell_name"));
        sync_optional_metadata(&mut content.shell_user, metadata("automexia_shell_user"));
        sync_optional_metadata(&mut content.shell_path, metadata("automexia_shell_path"));
        content.shell_integration = live_shell_integration;
        automexia_devops::sync_location_hints(
            &mut content.shell_environment,
            |name| metadata(name).map(String::as_str),
            live_shell_integration,
            content.shell_name.as_deref(),
        );
        content.seeded_session_metadata = false;
    }
}

/// Renderer-neutral data needed to paint one pane's operational context.
/// Keeping this snapshot per route prevents the active pane from lending its
/// Git/cloud/user state to another visible split.
struct SemanticPaneRenderState {
    origin_y: f32,
    bottom_y: f32,
    cell_height: f32,
    completion_labels: Vec<crate::automexia::ui::command_info::CompletionLabel>,
    session: crate::automexia::api::SessionFacts,
    remote_context: Option<remote_session_metadata::RemotePresentation>,
    remote_active: bool,
    metadata_readiness: session_metadata::MetadataReadiness,
    prompt_active: bool,
    historical_anchors: Vec<crate::automexia::ui::PromptAnchor>,
    live_anchor: Option<crate::automexia::ui::PromptAnchor>,
    command_results: Vec<crate::automexia::ui::CommandResultAnchor>,
    output_background_protected: Vec<bool>,
    allow_result_animation: bool,
    is_active: bool,
}

impl SemanticPaneRenderState {
    fn needs_local_context_refresh(&self) -> bool {
        self.prompt_active
            && self.live_anchor.is_some()
            && !self.remote_active
            && self.metadata_readiness == session_metadata::MetadataReadiness::Complete
    }
}

const MAX_LEGACY_PROMPT_SCAN_ROWS: usize = 8;

#[inline]
fn result_animation_enabled(requested: bool) -> bool {
    #[cfg(feature = "visual-test-hooks")]
    {
        requested && crate::automexia::visual_test_hooks::animations_enabled()
    }
    #[cfg(not(feature = "visual-test-hooks"))]
    requested
}

/// Locate the first output row without inspecting terminal text beyond the
/// narrow legacy lambda fallback. Managed prompts use their semantic identity;
/// their contiguous block is already bounded by the pane's visible snapshot,
/// so wrapped or multiline input cannot be mistaken for command output.
/// Uncertain layouts return None so renderer chrome never claims output.
fn command_output_top(
    rows: &[Row<Square>],
    prompt_index: usize,
    origin_y: f32,
    cell_height: f32,
) -> Option<f32> {
    let prompt = rows.get(prompt_index)?;
    let command_index = if let Some(generation) = prompt.semantic_prompt_id {
        rows.iter()
            .enumerate()
            .skip(prompt_index.saturating_add(1))
            .take_while(|(_, row)| {
                row.semantic_prompt == SemanticPrompt::PromptContinuation
                    && row.semantic_prompt_id == Some(generation)
            })
            .map(|(index, _)| index)
            .last()
            // A managed prompt may fit on its first row, but an empty marker
            // alone does not prove that the shell-owned command row exists.
            .or_else(|| (!terminal_row_is_blank(prompt)).then_some(prompt_index))
    } else {
        rows.iter()
            .enumerate()
            .skip(prompt_index.saturating_add(1))
            .take(MAX_LEGACY_PROMPT_SCAN_ROWS)
            .find(|(_, row)| terminal_row_first_character(row) == Some('λ'))
            .map(|(index, _)| index)
    }?;
    Some(origin_y + command_index.saturating_add(1) as f32 * cell_height)
}

/// Move completion metadata to the first prompt below its command output.
/// Prompt anchors are pane-local and sorted by visual `y`, so a logarithmic
/// lookup preserves the renderer hot path even on very tall viewports.
#[inline]
fn command_result_boundary(
    mut result: crate::automexia::ui::CommandResultAnchor,
    prompt_anchors: &[crate::automexia::ui::PromptAnchor],
) -> crate::automexia::ui::CommandResultAnchor {
    let current_row_end = result.y + result.height * 0.5;
    let next_index = prompt_anchors.partition_point(|anchor| anchor.y <= current_row_end);
    let Some(next_prompt) = prompt_anchors.get(next_index) else {
        return result;
    };

    result.x = next_prompt.x;
    result.y = next_prompt.y;
    result.width = next_prompt.width;
    result.height = next_prompt.height;
    result.separates_next_prompt = true;
    result
}

#[inline]
fn command_result_anchor_is_valid(
    anchor: &crate::automexia::ui::CommandResultAnchor,
) -> bool {
    anchor.x.is_finite()
        && anchor.y.is_finite()
        && anchor.width.is_finite()
        && anchor.height.is_finite()
        && anchor.width > 0.0
        && anchor.height > 0.0
        && anchor.output_top.is_none_or(f32::is_finite)
}

#[inline]
fn command_result_anchor_priority(
    anchor: &crate::automexia::ui::CommandResultAnchor,
) -> (bool, bool, u64) {
    // A following-prompt boundary is the truthful end of the preceding
    // output. It owns a shared prompt row ahead of the just-completed command
    // whose own following boundary is outside the visible snapshot.
    let has_visible_output = anchor
        .output_top
        .is_some_and(|output_top| output_top < anchor.y);
    (anchor.separates_next_prompt, has_visible_output, anchor.key)
}

#[inline]
fn command_result_timestamp_sort_key(
    timestamp: Option<rio_backend::crosswords::grid::row::SemanticCommandTimestamp>,
) -> (bool, u64, u16, u8, u8, u8, u8, u8) {
    timestamp.map_or((false, 0, 0, 0, 0, 0, 0, 0), |timestamp| {
        (
            true,
            timestamp.unix_ms,
            timestamp.year,
            timestamp.month,
            timestamp.day,
            timestamp.hour,
            timestamp.minute,
            timestamp.second,
        )
    })
}

#[inline]
fn compare_command_result_anchor_preference(
    left: &crate::automexia::ui::CommandResultAnchor,
    right: &crate::automexia::ui::CommandResultAnchor,
) -> std::cmp::Ordering {
    command_result_anchor_priority(left)
        .cmp(&command_result_anchor_priority(right))
        .then_with(|| left.generation.cmp(&right.generation))
        .then_with(|| left.exit_code.cmp(&right.exit_code))
        .then_with(|| left.elapsed_ms.cmp(&right.elapsed_ms))
        .then_with(|| {
            command_result_timestamp_sort_key(left.completed_at)
                .cmp(&command_result_timestamp_sort_key(right.completed_at))
        })
        .then_with(|| left.output_top.is_some().cmp(&right.output_top.is_some()))
        .then_with(|| match (left.output_top, right.output_top) {
            (Some(left), Some(right)) => left.total_cmp(&right),
            _ => std::cmp::Ordering::Equal,
        })
        .then_with(|| left.x.total_cmp(&right.x))
        .then_with(|| left.y.total_cmp(&right.y))
        .then_with(|| left.width.total_cmp(&right.width))
        .then_with(|| left.height.total_cmp(&right.height))
}

#[inline]
fn command_result_anchors_share_row(
    left: &crate::automexia::ui::CommandResultAnchor,
    right: &crate::automexia::ui::CommandResultAnchor,
) -> bool {
    left.y < right.y + right.height && right.y < left.y + left.height
}

/// Collapse source/boundary aliases and enforce one completion badge owner per
/// visible terminal row. A prompt can legitimately carry the preceding
/// command's boundary and its own completion metadata at the same time; only
/// the preceding boundary is paintable until the latter command's following
/// prompt enters the snapshot.
fn normalize_command_result_anchors(
    anchors: &mut Vec<crate::automexia::ui::CommandResultAnchor>,
) {
    anchors.retain(command_result_anchor_is_valid);

    // First collapse repeated projections of one pane-local result identity.
    // Prefer its following-prompt boundary over a source-row fallback.
    anchors.sort_by(|left, right| {
        left.key
            .cmp(&right.key)
            .then_with(|| compare_command_result_anchor_preference(left, right))
    });
    let mut write = 0;
    for read in 0..anchors.len() {
        let candidate = anchors[read];
        if write > 0 && anchors[write - 1].key == candidate.key {
            anchors[write - 1] = candidate;
        } else {
            anchors[write] = candidate;
            write += 1;
        }
    }
    anchors.truncate(write);

    // Then make display-row ownership exclusive. The higher-priority anchor
    // wins deterministically, so input ordering and resize history cannot
    // change which badge is painted.
    anchors.sort_by(|left, right| {
        left.y
            .total_cmp(&right.y)
            .then_with(|| left.key.cmp(&right.key))
    });
    write = 0;
    for read in 0..anchors.len() {
        let candidate = anchors[read];
        if write > 0 && command_result_anchors_share_row(&anchors[write - 1], &candidate)
        {
            if compare_command_result_anchor_preference(&candidate, &anchors[write - 1])
                .is_gt()
            {
                anchors[write - 1] = candidate;
            }
        } else {
            anchors[write] = candidate;
            write += 1;
        }
    }
    anchors.truncate(write);
}

fn command_result_anchors(
    rows: &[Row<Square>],
    origin_x: f32,
    origin_y: f32,
    grid_width: f32,
    cell_height: f32,
    prompt_anchors: &[crate::automexia::ui::PromptAnchor],
    own_prompt: bool,
) -> Vec<crate::automexia::ui::CommandResultAnchor> {
    let mut anchors = rows
        .iter()
        .enumerate()
        .filter_map(|(row_index, row)| {
            if row.semantic_prompt != SemanticPrompt::Prompt {
                return None;
            }
            let result = row.semantic_command_result?;
            let synthetic_index = (row_index..rows.len())
                .take(MAX_LEGACY_PROMPT_SCAN_ROWS)
                .filter(|_| !own_prompt)
                .find_map(|command_index| {
                    synthetic_prompt_visual_anchor(rows, command_index)
                });
            let visual_index =
                synthetic_index.or_else(|| anchor_row(rows, row_index, own_prompt))?;
            let anchor = crate::automexia::ui::CommandResultAnchor {
                generation: row.semantic_prompt_id,
                key: result.id,
                x: origin_x,
                y: origin_y + visual_index as f32 * cell_height,
                width: grid_width,
                height: cell_height,
                output_top: command_output_top(rows, row_index, origin_y, cell_height),
                separates_next_prompt: false,
                exit_code: result.exit_code,
                elapsed_ms: result.elapsed_ms,
                completed_at: result.completed_at,
            };
            Some(command_result_boundary(anchor, prompt_anchors))
        })
        .collect::<Vec<_>>();

    // The source prompt can sit just above the viewport while its output tail
    // and the following prompt remain visible. The terminal attaches one
    // bounded completion projection to that following prompt; use it only
    // when the exact source result is absent from this visible snapshot.
    for (row_index, row) in rows.iter().enumerate() {
        if row.semantic_prompt != SemanticPrompt::Prompt {
            continue;
        }
        let Some(boundary) = row.semantic_command_boundary else {
            continue;
        };
        if anchors
            .iter()
            .any(|anchor| anchor.key == boundary.result.id)
        {
            continue;
        }
        let Some(visual_index) = anchor_row(rows, row_index, own_prompt) else {
            continue;
        };
        anchors.push(crate::automexia::ui::CommandResultAnchor {
            generation: boundary.source_prompt_id,
            key: boundary.result.id,
            x: origin_x,
            y: origin_y + visual_index as f32 * cell_height,
            width: grid_width,
            height: cell_height,
            output_top: Some(origin_y),
            separates_next_prompt: true,
            exit_code: boundary.result.exit_code,
            elapsed_ms: boundary.result.elapsed_ms,
            completed_at: boundary.result.completed_at,
        });
    }
    normalize_command_result_anchors(&mut anchors);
    anchors
}

fn semantic_pane_render_state(
    context: &crate::context::Context<EventProxy>,
    margin: rio_backend::config::layout::Margin,
    scale_factor: f32,
    is_active: bool,
) -> SemanticPaneRenderState {
    semantic_snapshot(
        &context.renderable_content,
        (
            context.dimension.cell.cell_width as f32,
            context.dimension.cell.cell_height as f32,
        ),
        margin,
        scale_factor,
        is_active,
        (context.route_id, context.shell_pid),
    )
}

fn semantic_snapshot(
    rc: &RenderableContent,
    cell: (f32, f32),
    margin: rio_backend::config::layout::Margin,
    scale_factor: f32,
    is_active: bool,
    identity: (usize, u32),
) -> SemanticPaneRenderState {
    let scale = scale_factor.max(f32::EPSILON);
    let cell_height = cell.1 / scale;
    let cell_width = cell.0 / scale;
    let origin_x = margin.left / scale;
    let origin_y = margin.top / scale;
    let grid_width = rc.columns.max(1) as f32 * cell_width;
    let first_absolute_row = rc
        .lines_evicted
        .saturating_add(rc.history_size.saturating_sub(rc.display_offset) as u64);
    let mut historical_anchors = rc
        .visible_rows
        .iter()
        .enumerate()
        .filter_map(|(row_index, row)| {
            if row.semantic_prompt != SemanticPrompt::Prompt {
                return None;
            }
            let blank = terminal_row_is_blank(row);
            if row.semantic_prompt_id.is_none() && !blank {
                return None;
            }
            let visual_index =
                anchor_row(&rc.visible_rows, row_index, rc.shell_owns_prompt)?;
            Some(crate::automexia::ui::PromptAnchor {
                generation: row.semantic_prompt_id,
                key: first_absolute_row.saturating_add(row_index as u64),
                x: origin_x,
                y: origin_y + visual_index as f32 * cell_height,
                width: grid_width,
                height: cell_height,
            })
        })
        .collect::<Vec<_>>();

    // The legacy recovery looks for Automexia's own prompt glyph.
    let recoverable_rows = if rc.shell_owns_prompt {
        0
    } else {
        rc.visible_rows.len()
    };
    for command_index in 0..recoverable_rows {
        let Some(visual_index) =
            synthetic_prompt_visual_anchor(&rc.visible_rows, command_index)
        else {
            continue;
        };
        let y = origin_y + visual_index as f32 * cell_height;
        if historical_anchors
            .iter()
            .any(|anchor| (anchor.y - y).abs() < f32::EPSILON)
        {
            continue;
        }
        let generation = rc.visible_rows[visual_index..=command_index]
            .iter()
            .find_map(|row| row.semantic_prompt_id);
        historical_anchors.push(crate::automexia::ui::PromptAnchor {
            generation,
            key: first_absolute_row.saturating_add(visual_index as u64),
            x: origin_x,
            y,
            width: grid_width,
            height: cell_height,
        });
    }
    historical_anchors.sort_by(|left, right| left.y.total_cmp(&right.y));

    let cursor_row = rc.cursor.state.pos.row.0;
    let cursor_on_completed_input = usize::try_from(cursor_row)
        .ok()
        .and_then(|index| rc.visible_rows.get(index))
        .is_some_and(|row| {
            row.semantic_command_result.is_some()
                || row
                    .semantic_input
                    .is_some_and(|input| input.command_complete)
        });
    let semantic_live_anchor = if cursor_row >= 0 {
        let cursor_index = cursor_row as usize;
        rc.visible_rows
            .iter()
            .enumerate()
            .rev()
            .filter(|(row_index, _)| *row_index <= cursor_index)
            // A ready flag can precede the next A/P rows in a fragmented PTY
            // read. Never cross executed input to borrow an older prompt.
            .take_while(|(_, row)| {
                row.semantic_command_result.is_none()
                    && row
                        .semantic_input
                        .is_none_or(|input| !input.command_complete)
            })
            .find_map(|(row_index, row)| {
                if row_index == 0
                    || row.semantic_prompt != SemanticPrompt::PromptContinuation
                {
                    return None;
                }
                let prompt_index = row_index - 1;
                let prompt_row = &rc.visible_rows[prompt_index];
                if prompt_row.semantic_prompt != SemanticPrompt::Prompt
                    || prompt_row.semantic_command_result.is_some()
                {
                    return None;
                }
                let blank = terminal_row_is_blank(prompt_row);
                if prompt_row.semantic_prompt_id.is_none() && !blank {
                    return None;
                }
                let visual_index =
                    anchor_row(&rc.visible_rows, prompt_index, rc.shell_owns_prompt)?;
                Some(crate::automexia::ui::PromptAnchor {
                    generation: prompt_row.semantic_prompt_id,
                    key: first_absolute_row.saturating_add(prompt_index as u64),
                    x: origin_x,
                    y: origin_y + visual_index as f32 * cell_height,
                    width: grid_width,
                    height: cell_height,
                })
            })
    } else {
        None
    };
    let live_anchor = if rc.shell_integration
        && rc.shell_prompt_active
        && !cursor_on_completed_input
        && (rc.display_offset == 0 || rc.active_prompt_follow)
    {
        // The fallbacks recognise Automexia's own prompt layout.
        let recovery_row = (!rc.shell_owns_prompt).then_some(cursor_row);
        semantic_live_anchor
            .or_else(|| {
                let cursor_index = usize::try_from(recovery_row?).ok()?;
                let visual_index =
                    synthetic_prompt_visual_anchor(&rc.visible_rows, cursor_index)?;
                Some(crate::automexia::ui::PromptAnchor {
                    generation: rc.visible_rows[visual_index..=cursor_index]
                        .iter()
                        .find_map(|row| row.semantic_prompt_id),
                    key: first_absolute_row.saturating_add(visual_index as u64),
                    x: origin_x,
                    y: origin_y + visual_index as f32 * cell_height,
                    width: grid_width,
                    height: cell_height,
                })
            })
            .or_else(|| {
                let visual_index =
                    first_paint_prompt_visual_anchor(&rc.visible_rows, recovery_row?)?;
                let row = &rc.visible_rows[visual_index];
                Some(crate::automexia::ui::PromptAnchor {
                    generation: row.semantic_prompt_id,
                    key: first_absolute_row.saturating_add(visual_index as u64),
                    x: origin_x,
                    y: origin_y + visual_index as f32 * cell_height,
                    width: grid_width,
                    height: cell_height,
                })
            })
    } else {
        None
    };
    let command_results = command_result_anchors(
        &rc.visible_rows,
        origin_x,
        origin_y,
        grid_width,
        cell_height,
        &historical_anchors,
        rc.shell_owns_prompt,
    );

    // Seeds and imported pane state also pass this check before any variable-
    // sized clone. Rejected metadata cannot lend an old context to this route.
    let context_bounded = !rc.session_context_rejected
        && rc
            .shell_os_name
            .as_deref()
            .is_none_or(automexia_extension_api::valid_os_name)
        && automexia_extension_runtime::discovery_inputs_bounded(
            &rc.terminal_title,
            rc.current_directory.as_deref(),
            [
                rc.shell_distro.as_deref(),
                rc.shell_os_version.as_deref(),
                rc.shell_name.as_deref(),
                rc.shell_user.as_deref(),
                rc.shell_path.as_deref(),
            ],
            &rc.shell_environment,
        );
    let session = if context_bounded {
        crate::automexia::api::SessionFacts {
            session_id: identity.0,
            cwd: rc.current_directory.clone(),
            title: rc.terminal_title.clone(),
            distro: rc.shell_distro.clone(),
            os_name: rc.shell_os_name.clone(),
            os_version: rc.shell_os_version.clone(),
            shell_name: rc.shell_name.clone(),
            shell_user: rc.shell_user.clone(),
            shell_path: rc.shell_path.clone(),
            environment: rc.shell_environment.clone(),
            shell_integration: rc.shell_integration,
            shell_pid: identity.1,
        }
    } else {
        crate::automexia::api::SessionFacts {
            session_id: identity.0,
            cwd: None,
            title: String::new(),
            distro: None,
            os_name: None,
            os_version: None,
            shell_name: rc
                .shell_name
                .as_ref()
                .filter(|name| {
                    name.len() <= automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES
                })
                .cloned(),
            shell_user: None,
            shell_path: None,
            environment: Default::default(),
            shell_integration: false,
            shell_pid: identity.1,
        }
    };

    SemanticPaneRenderState {
        session,
        remote_context: rc.remote_session.presentation().cloned(),
        remote_active: rc.remote_session.active(),
        metadata_readiness: if context_bounded {
            rc.session_metadata.readiness()
        } else {
            session_metadata::MetadataReadiness::Unavailable
        },
        prompt_active: rc.shell_prompt_active,
        origin_y,
        bottom_y: origin_y + rc.screen_lines as f32 * cell_height,
        cell_height,
        completion_labels: Vec::new(),
        historical_anchors,
        live_anchor,
        command_results,
        output_background_protected: Vec::new(),
        allow_result_animation: (rc.display_offset == 0 || rc.active_prompt_follow)
            && rc.shell_prompt_active,
        is_active,
    }
}

/// WCAG ratios run from 1 (no difference) to 21 (black on white).
fn bounded_contrast(configured: f64) -> f32 {
    if configured.is_finite() {
        configured.clamp(1.0, 21.0) as f32
    } else {
        1.0
    }
}

pub struct Renderer {
    is_game_mode_enabled: bool,
    pub is_window_focused: bool,
    draw_bold_text_with_light_colors: bool,
    /// Contrast terminal text is lifted to; 1 changes nothing.
    pub(crate) minimum_contrast: f32,
    use_drawable_chars: bool,
    pub named_colors: Colors,
    pub colors: List,
    pub navigation: Navigation,
    pub margin: rio_backend::config::layout::Margin,
    pub island: Option<island::Island>,
    // Native decoration mode is fixed when the OS window is created. Keep
    // its drawing policy even across reloads and tab-strip removal/recreation.
    custom_chrome: bool,
    pub command_palette: command_palette::CommandPalette,
    pub compatibility_inspector: compatibility_inspector::CompatibilityInspector,
    pub connection_hub: connection_hub::ConnectionHub,
    pub devops_context_enabled: bool,
    pub git_context_enabled: bool,
    pub presentation: rio_backend::config::presentation::Presentation,
    /// Application-owned recipe shared by every prompt row in this window.
    pub information_bar_recipe: automexia_ui_model::information_bar::BarRecipe,
    extension_generation: u32,
    context_revision: u64,
    /// Operational prompt state for the selected route.
    pub devops_status: devops_status::DevOpsStatus,
    /// The public active status and inactive map are two storage locations for
    /// one status per live route; focus changes transfer ownership between them.
    devops_status_route: Option<usize>,
    /// Retained status for open inactive panes and hidden tabs in this window.
    devops_statuses: FxHashMap<usize, devops_status::DevOpsStatus>,
    /// Core command-result state for the selected route; independent of extensions.
    pub command_results: command_results::CommandResults,
    /// Isolated core command-result state for every inactive visible route.
    command_result_states: FxHashMap<usize, command_results::CommandResults>,
    command_result_route: Option<usize>,
    unfocused_split_opacity: f32,
    unfocused_split_fill: Option<ColorArray>,
    /// Route id of the pane rendered as active last frame. Keyed on
    /// `route_id` (globally unique) rather than the grid's taffy `NodeId`:
    /// each tab owns its own taffy tree and identically-shaped trees hand
    /// out identical NodeIds, so a tab switch would compare equal and skip
    /// the full-damage refresh the incoming tab needs.
    last_active: Option<usize>,
    /// Last `rio_backend::sugarloaf::Color` we applied to sugarloaf's window clear via
    /// `set_background_color`. Lets the per-frame "derive bg from
    /// active panel's OSC state" loop avoid redundant resyncs.
    last_window_bg: Option<rio_backend::sugarloaf::Color>,
    pub config_has_blinking_enabled: bool,
    pub config_blinking_interval: u64,
    pub(crate) ignore_selection_fg_color: bool,
    pub search: search::SearchOverlay,
    pub suggestions: suggestions::SuggestionOverlay,
    /// Questions extensions ask, drawn above the terminal.
    pub(crate) decision_cards: decision_card::DecisionCards,
    /// Set for a frame in which another overlay covers the window.
    pub(crate) decision_cards_covered: bool,
    pub assistant: assistant::AssistantOverlay,
    pub confirm_quit: confirm_quit::ConfirmQuit,
    pub(crate) context_menu: context_menu::ContextMenu,
    pub scrollbar: scrollbar::Scrollbar,
    pub session_footer: session_footer::SessionFooter,
    pub option_as_alt: String,
    pub macos_use_unified_titlebar: bool,
    // Dynamic background keep track of the original bg color and
    // the same r,g,b with the mutated alpha channel.
    pub dynamic_background: ([f32; 4], rio_backend::sugarloaf::Color, bool),
    /// `window.opacity-cells` — apply window opacity to cells with an
    /// SGR-set background too. Off by default. `cell_bg_alpha` is the
    /// precomputed `(window.opacity * 255) as u8` to avoid a multiply
    /// per cell.
    pub opacity_cells: bool,
    pub cell_bg_alpha: u8,
    /// Target alpha for the window-bg clear (`0..=1`). 0 in glass
    /// mode, otherwise `window.opacity`. Re-applied to `effective_bg`
    /// every frame so OSC 11 doesn't undo the user's transparency.
    pub window_bg_alpha: f32,
    pub custom_mouse_cursor: bool,
    pub trail_cursor_enabled: bool,
    pub trail_cursor: trail_cursor::TrailCursor,
}

impl Renderer {
    /// Effective visibility belongs to the painter, including its exception
    /// for application caption controls when a single tab is hidden.
    pub fn island_visible(&self, num_tabs: usize) -> bool {
        self.island
            .as_ref()
            .is_some_and(|island| island.is_visible(num_tabs))
    }

    /// Where the approval card goes in this window, if one waits. `margin_top`
    /// is the physical height of the chrome above the terminal.
    pub(crate) fn decision_layout(
        &self,
        sugarloaf: &mut Sugarloaf,
        margin_top: f32,
    ) -> Option<decision_card::Layout> {
        if self.decision_cards.is_empty() {
            return None;
        }
        let size = sugarloaf.window_size();
        let scale = sugarloaf.scale_factor();
        let theme = ui_theme::UiTheme::from_colors(&self.named_colors);
        let advance = sugarloaf
            .text_mut()
            .measure("0", &decision_card::code_options(theme));
        decision_card::Layout::new(
            &self.decision_cards,
            decision_card::Frame {
                width: size.width,
                height: size.height,
                scale,
                top: margin_top / scale.max(0.1),
                advance,
            },
        )
    }

    /// Final modal producer for both terminal and Welcome frames. A problem
    /// report owns the keyboard, so it is painted above every other overlay,
    /// including Settings; Quit goes above that. Covered UI keeps its state,
    /// while its queued modal pixels are replaced.
    pub(crate) fn render_topmost_dialogs(&mut self, sugarloaf: &mut Sugarloaf) {
        let size = sugarloaf.window_size();
        let dimensions = (size.width, size.height, sugarloaf.scale_factor());
        if self.context_menu.is_open() {
            self.context_menu.render(
                sugarloaf,
                ui_theme::UiTheme::from_colors(&self.named_colors),
            );
        }
        if self.assistant.is_active() {
            sugarloaf.replace_modal_layer();
            self.assistant
                .render(sugarloaf, dimensions, &self.named_colors);
        }
        if self.confirm_quit.is_active() || self.confirm_quit.has_notice() {
            let footer = self.presentation.interface.footer;
            let bar = if footer.is_visible() {
                footer.height()
            } else {
                0.0
            };
            self.confirm_quit.render(
                sugarloaf,
                dimensions,
                &ui_theme::UiTheme::from_colors(&self.named_colors),
                bar,
            );
        }
    }

    pub fn new(config: &Config) -> Renderer {
        let extension_generation = crate::automexia::runtime::generation();
        let (context_revision, devops_context_enabled, git_context_enabled) =
            crate::automexia::runtime::context_activation();
        let named_colors = config.colors;
        let colors = List::from(&named_colors);

        // Window-bg target alpha. Cached here at init and re-applied
        // to every OSC-11-driven `effective_bg` refresh in
        // `Renderer::run` so a runtime bg change doesn't reset
        // transparency to 1.0. Glass styles force alpha = 0 so the
        // NSGlassEffectView underneath the metal layer can provide
        // the actual translucent bg — `window_bg_alpha` returns 0 in
        // that case, so the glass and `opacity < 1` paths share one
        // assignment.
        let target_bg_alpha = window_bg_alpha(config);
        let dynamic_background = dynamic_background_for(config, &named_colors);

        let custom_chrome = config.window.decorations.uses_custom_controls();
        let mut island = if config.navigation.is_enabled() {
            Some(island::Island::new(
                named_colors.tabs,
                named_colors.tabs_active,
                config.navigation.hide_if_single,
                config.navigation.max_tab_width,
                custom_chrome,
            ))
        } else {
            None
        };

        if let Some(island) = island.as_mut() {
            island.update_appearance(config.presentation.interface.header);
            island.vertical_tabs = config.navigation.vertical_tabs;
        }
        Renderer {
            unfocused_split_opacity: config.navigation.unfocused_split_opacity,
            unfocused_split_fill: config.navigation.unfocused_split_fill,
            last_active: None,
            last_window_bg: None,
            use_drawable_chars: config.fonts.use_drawable_chars,
            draw_bold_text_with_light_colors: config.draw_bold_text_with_light_colors,
            minimum_contrast: bounded_contrast(config.minimum_contrast),
            macos_use_unified_titlebar: config.window.macos_use_unified_titlebar,
            config_blinking_interval: config.cursor.blinking_interval.clamp(350, 1200),
            option_as_alt: config.option_as_alt.to_lowercase(),
            config_has_blinking_enabled: config.cursor.blinking,
            is_window_focused: true,
            ignore_selection_fg_color: config.ignore_selection_fg_color,
            colors,
            navigation: config.navigation.clone(),
            margin: config.margin,
            island,
            custom_chrome,
            command_palette: {
                let mut palette = command_palette::CommandPalette::new();
                palette.has_adaptive_theme = config.adaptive_colors.is_some();
                palette
            },
            compatibility_inspector:
                compatibility_inspector::CompatibilityInspector::default(),
            connection_hub: connection_hub::ConnectionHub::default(),
            devops_context_enabled,
            git_context_enabled,
            presentation: config.presentation,
            information_bar_recipe: automexia_ui_model::information_bar::preset_recipe(
                automexia_ui_model::information_bar::InformationBarPreset::default(),
            ),
            extension_generation,
            context_revision,
            devops_status: devops_status::DevOpsStatus::default(),
            devops_status_route: None,
            devops_statuses: FxHashMap::default(),
            command_results: command_results::CommandResults::default(),
            command_result_states: FxHashMap::default(),
            command_result_route: None,
            named_colors,
            dynamic_background,
            opacity_cells: config.window.opacity_cells
                && config.renderer.supports_window_transparency(),
            cell_bg_alpha: (config.window.effective_opacity() * 255.0).round() as u8,
            window_bg_alpha: target_bg_alpha,
            search: search::SearchOverlay::default(),
            suggestions: suggestions::SuggestionOverlay::default(),
            decision_cards: decision_card::DecisionCards::default(),
            decision_cards_covered: false,
            assistant: assistant::AssistantOverlay::default(),
            confirm_quit: confirm_quit::ConfirmQuit::default(),
            context_menu: context_menu::ContextMenu::default(),
            scrollbar: scrollbar::Scrollbar::new(config.enable_scroll_bar),
            session_footer: session_footer::SessionFooter::default(),
            is_game_mode_enabled: config.renderer.strategy.is_game(),
            custom_mouse_cursor: config.effects.custom_mouse_cursor,
            trail_cursor_enabled: config.effects.trail_cursor,
            trail_cursor: trail_cursor::TrailCursor::new(),
        }
    }

    /// Whether the palette in effect is light or dark, judged by the default
    /// background. Programs read this through `CSI ? 996 n` and mode 2031, so the
    /// answer follows whatever theme the window shows, built in or user-defined.
    pub fn color_scheme(&self) -> rio_backend::ansi::color_scheme::ColorScheme {
        let [red, green, blue, _] = self.named_colors.background.0;
        rio_backend::ansi::color_scheme::ColorScheme::from_srgb([red, green, blue])
    }

    /// Apply live configuration without replacing the renderer object.
    ///
    /// Renderer replacement is unsafe for runtime UI: it resets the command
    /// palette, search overlay, assistant diagnostics, quit confirmation,
    /// DevOps prompt caches, VI presentation state, tab-progress state, and
    /// animation state. A filesystem notification can arrive at any point, so
    /// config reload must update only config-owned fields and deliberately
    /// preserve transient interaction state.
    pub fn update_config(&mut self, config: &Config) {
        let named_colors = config.colors;
        let colors = List::from(&named_colors);
        let custom_chrome = self.custom_chrome;

        if config.navigation.is_enabled() {
            match self.island.as_mut() {
                Some(island) => island.update_config(
                    named_colors.tabs,
                    named_colors.tabs_active,
                    config.navigation.hide_if_single,
                    config.navigation.max_tab_width,
                    custom_chrome,
                ),
                None => {
                    self.island = Some(island::Island::new(
                        named_colors.tabs,
                        named_colors.tabs_active,
                        config.navigation.hide_if_single,
                        config.navigation.max_tab_width,
                        custom_chrome,
                    ));
                }
            }
        } else {
            self.island = None;
        }

        if let Some(island) = self.island.as_mut() {
            island.update_appearance(config.presentation.interface.header);
            island.vertical_tabs = config.navigation.vertical_tabs;
        }
        self.unfocused_split_opacity = config.navigation.unfocused_split_opacity;
        self.unfocused_split_fill = config.navigation.unfocused_split_fill;
        self.use_drawable_chars = config.fonts.use_drawable_chars;
        self.draw_bold_text_with_light_colors = config.draw_bold_text_with_light_colors;
        self.minimum_contrast = bounded_contrast(config.minimum_contrast);
        self.macos_use_unified_titlebar = config.window.macos_use_unified_titlebar;
        self.config_blinking_interval = config.cursor.blinking_interval.clamp(350, 1200);
        self.option_as_alt = config.option_as_alt.to_lowercase();
        self.config_has_blinking_enabled = config.cursor.blinking;
        self.ignore_selection_fg_color = config.ignore_selection_fg_color;
        self.colors = colors;
        self.navigation = config.navigation.clone();
        self.margin = config.margin;
        self.presentation = config.presentation;
        self.named_colors = named_colors;
        self.dynamic_background = dynamic_background_for(config, &self.named_colors);
        self.opacity_cells =
            config.window.opacity_cells && config.renderer.supports_window_transparency();
        self.cell_bg_alpha = (config.window.effective_opacity() * 255.0).round() as u8;
        self.window_bg_alpha = window_bg_alpha(config);
        self.command_palette.has_adaptive_theme = config.adaptive_colors.is_some();

        if self.scrollbar.is_enabled() != config.enable_scroll_bar {
            self.scrollbar = scrollbar::Scrollbar::new(config.enable_scroll_bar);
        }

        self.is_game_mode_enabled = config.renderer.strategy.is_game();
        self.custom_mouse_cursor = config.effects.custom_mouse_cursor;
        if self.trail_cursor_enabled != config.effects.trail_cursor {
            // Do not resume an old cursor trajectory after the feature has
            // been toggled through live config.
            self.trail_cursor = trail_cursor::TrailCursor::new();
        }
        self.trail_cursor_enabled = config.effects.trail_cursor;

        // Config changes can alter layout and background semantics. Force the
        // next frame to refresh active-pane and native-window derived state,
        // while preserving user interaction state above.
        self.last_active = None;
        self.last_window_bg = None;
    }

    fn sync_devops_routes<
        T: rio_backend::event::EventListener + Clone + Send + 'static,
    >(
        &mut self,
        context_manager: &ContextManager<T>,
    ) {
        let active_route = context_manager.current().route_id;
        // With no inactive state and no ownership change, there is nothing to
        // transfer or prune. Keep the ordinary single-session frame allocation-free.
        if self.devops_statuses.is_empty()
            && (self.devops_status_route.is_none()
                || self.devops_status_route == Some(active_route))
        {
            self.devops_status_route = Some(active_route);
            return;
        }
        // Include hidden top-level and pane-local tabs, but never keep status
        // for routes removed from the window's authoritative live inventory.
        let live_routes: rustc_hash::FxHashSet<_> =
            context_manager.route_ids().into_iter().collect();
        self.devops_statuses
            .retain(|route, _| live_routes.contains(route));
        if self.devops_status_route != Some(active_route) {
            let previous = std::mem::take(&mut self.devops_status);
            if let Some(previous_route) = self
                .devops_status_route
                .filter(|route| live_routes.contains(route))
            {
                self.devops_statuses.insert(previous_route, previous);
            }
            self.devops_status = self
                .devops_statuses
                .remove(&active_route)
                .unwrap_or_default();
            self.devops_status_route = Some(active_route);
        }
    }

    /// Core prompt identity is always available. Optional DevOps and Git
    /// discovery share one admitted, bounded worker and route-scoped wake.
    fn prepare_prompt_context<
        T: rio_backend::event::EventListener + Clone + Send + 'static,
    >(
        &mut self,
        context_manager: &mut ContextManager<T>,
        active: &SemanticPaneRenderState,
        inactive: &[SemanticPaneRenderState],
    ) {
        self.sync_devops_routes(context_manager);
        let active_route = active.session.session_id;
        self.devops_status.set_remote_context(
            &active.session,
            active.remote_active,
            active.remote_context.as_ref(),
        );
        if !active.remote_active {
            self.devops_status
                .set_metadata_readiness(active_route, active.metadata_readiness);
        }
        let discovery_enabled = self.devops_context_enabled || self.git_context_enabled;
        let active_discovery = discovery_enabled && active.needs_local_context_refresh();
        let mut visible_discovery = active_discovery;
        let refresh_pending = active_discovery
            && self
                .devops_status
                .refresh_session_context(&active.session, || {
                    context_manager.devops_refresh_completion(active_route)
                });
        let new_prompt = self.devops_status.prepare_prompt_rows(
            &active.session,
            active.prompt_active,
            &active.historical_anchors,
            active.live_anchor,
        );
        if active_discovery && new_prompt {
            self.devops_status
                .request_prompt_refresh(&active.session, || {
                    context_manager.devops_refresh_completion(active_route)
                });
        }

        let mut inactive_refresh_pending = false;
        for pane in inactive {
            debug_assert!(!pane.is_active);
            let route = pane.session.session_id;
            let status = self.devops_statuses.entry(route).or_default();
            status.set_remote_context(
                &pane.session,
                pane.remote_active,
                pane.remote_context.as_ref(),
            );
            if !pane.remote_active {
                status.set_metadata_readiness(route, pane.metadata_readiness);
            }
            let pane_discovery = discovery_enabled && pane.needs_local_context_refresh();
            visible_discovery |= pane_discovery;
            if pane_discovery {
                inactive_refresh_pending |= status
                    .refresh_visible_session(&pane.session, || {
                        context_manager.devops_refresh_completion(route)
                    });
            }
            let new_prompt = status.prepare_prompt_rows(
                &pane.session,
                pane.prompt_active,
                &pane.historical_anchors,
                pane.live_anchor,
            );
            if pane_discovery && new_prompt {
                status.request_prompt_refresh(&pane.session, || {
                    context_manager.devops_refresh_completion(route)
                });
            }
        }
        // Hidden/history-only prompts and remote metadata have no local
        // discovery work. Worker completions retain their route-owned wake.
        if visible_discovery {
            context_manager.schedule_render_on_route(
                devops_status::next_context_wake_millis(
                    refresh_pending || inactive_refresh_pending,
                ),
            );
        }
    }

    fn prompt_status_for_route(
        &self,
        route: usize,
        active_route: usize,
    ) -> Option<&devops_status::DevOpsStatus> {
        if route == active_route {
            Some(&self.devops_status)
        } else {
            self.devops_statuses.get(&route)
        }
    }

    /// Synchronize the cached extension activation state. The fast path is one
    /// atomic generation load; filesystem state is never checked per frame.
    pub fn sync_extension_state(&mut self) -> bool {
        let generation = crate::automexia::runtime::generation();
        if generation == self.extension_generation {
            return false;
        }
        self.extension_generation = generation;
        self.apply_context_activation(crate::automexia::runtime::context_activation())
    }

    fn apply_context_activation(
        &mut self,
        (revision, context_enabled, git_enabled): (u64, bool, bool),
    ) -> bool {
        let changed = context_enabled != self.devops_context_enabled
            || git_enabled != self.git_context_enabled
            || revision != self.context_revision;
        self.context_revision = revision;
        self.devops_context_enabled = context_enabled;
        self.git_context_enabled = git_enabled;
        if changed {
            self.devops_status.clear_optional_contribution();
            for status in self.devops_statuses.values_mut() {
                status.clear_optional_contribution();
            }
        }
        changed
    }

    /// Renderer-neutral per-pane context exposed only to controlled native GUI
    /// automation. Product builds contain neither this method nor its data
    /// serialization path.
    #[cfg(feature = "native-gui-test-hooks")]
    pub(crate) fn native_test_pane_context(
        &self,
        route_id: usize,
    ) -> Option<(usize, Vec<String>)> {
        if self.last_active == Some(route_id) {
            self.devops_status.native_test_context()
        } else {
            self.devops_statuses
                .get(&route_id)
                .and_then(devops_status::DevOpsStatus::native_test_context)
        }
    }

    #[cfg(feature = "native-gui-test-hooks")]
    pub(crate) fn native_test_active_prompt_context_paints(
        &self,
    ) -> Vec<devops_status::NativePromptContextPaint> {
        self.devops_status.native_test_prompt_paints()
    }

    #[inline]
    pub fn use_drawable_chars(&self) -> bool {
        self.use_drawable_chars
    }

    #[inline]
    pub fn set_active_search(
        &mut self,
        active_search: Option<String>,
        scope: search::SearchScope,
        results: search::SearchResultSummary,
    ) {
        self.search.set_active_search(active_search, scope, results);
    }

    #[inline]
    pub(crate) fn compute_color(
        &self,
        color: &AnsiColor,
        flags: StyleFlags,
        term_colors: &TermColors,
    ) -> ColorArray {
        let dim = flags.contains(StyleFlags::DIM);
        let bold = flags.contains(StyleFlags::BOLD);
        match color {
            AnsiColor::Named(ansi) => {
                match (self.draw_bold_text_with_light_colors, dim, bold) {
                    // If no bright foreground is set, treat it like the BOLD flag doesn't exist.
                    (_, true, true)
                        if ansi == &NamedColor::Foreground
                            && self.named_colors.light_foreground.is_none() =>
                    {
                        self.color(NamedColor::DimForeground as usize, term_colors)
                    }
                    // Draw bold text in bright colors *and* contains bold flag.
                    (true, false, true) => {
                        self.color(ansi.to_light() as usize, term_colors)
                    }
                    // Cell is marked as dim and not bold.
                    (_, true, false) | (false, true, true) => {
                        self.color(ansi.to_dim() as usize, term_colors)
                    }
                    // None of the above, keep original color..
                    _ => self.color(*ansi as usize, term_colors),
                }
            }
            AnsiColor::Spec(rgb) => {
                if !dim {
                    rgb.to_arr()
                } else {
                    rgb.to_arr_with_dim()
                }
            }
            AnsiColor::Indexed(index) => {
                let index = match (dim, index) {
                    (true, 8..=15) => *index as usize - 8,
                    (true, 0..=7) => NamedColor::DimBlack as usize + *index as usize,
                    _ => *index as usize,
                };

                self.color(index, term_colors)
            }
        }
    }

    #[inline]
    pub(crate) fn compute_bg_color(
        &self,
        cell_style: &CellStyle,
        term_colors: &TermColors,
    ) -> ColorArray {
        // DIM and BOLD affect glyph intensity. They only affect this
        // slot under INVERSE, where it contains the logical foreground.
        let inverse = cell_style.flags.contains(StyleFlags::INVERSE);
        let dim = inverse && cell_style.flags.contains(StyleFlags::DIM);
        let bold = inverse && cell_style.flags.contains(StyleFlags::BOLD);
        match cell_style.bg {
            AnsiColor::Named(ansi) => {
                let index = match (self.draw_bold_text_with_light_colors, dim, bold) {
                    (_, true, true)
                        if ansi == NamedColor::Foreground
                            && self.named_colors.light_foreground.is_none() =>
                    {
                        NamedColor::DimForeground as usize
                    }
                    (true, false, true) => ansi.to_light() as usize,
                    (_, true, false) | (false, true, true) => ansi.to_dim() as usize,
                    _ => ansi as usize,
                };
                self.color(index, term_colors)
            }
            AnsiColor::Spec(rgb) => {
                if dim {
                    rgb.to_arr_with_dim()
                } else {
                    (&rgb).into()
                }
            }
            AnsiColor::Indexed(idx) => {
                let idx = match (dim, bold, idx) {
                    (true, _, 8..=15) => idx as usize - 8,
                    (true, _, 0..=7) => NamedColor::DimBlack as usize + idx as usize,
                    (false, true, 0..=7) if self.draw_bold_text_with_light_colors => {
                        idx as usize + 8
                    }
                    _ => idx as usize,
                };

                self.color(idx, term_colors)
            }
        }
    }

    /// Cursor colour for a pane. In Vi mode the configured `vi-cursor` colour
    /// is used; otherwise OSC 12 wins over the theme's `cursor`. The indexed
    /// colour list does not hold the cursor slot (`List::fill_named` skips it),
    /// so the named colours are read directly instead of through
    /// `Renderer::color`.
    #[inline]
    pub fn cursor_color(&self, term_colors: &TermColors, is_vi_mode: bool) -> ColorArray {
        if is_vi_mode {
            return self.named_colors.vi_cursor;
        }
        term_colors[NamedColor::Cursor as usize].unwrap_or(self.named_colors.cursor)
    }

    // Get the RGB value for a color index.
    #[inline]
    pub fn color(&self, color: usize, term_colors: &TermColors) -> ColorArray {
        term_colors[color].unwrap_or(self.colors[color])
    }

    #[inline]
    pub fn run(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        context_manager: &mut ContextManager<EventProxy>,
    ) -> (Option<crate::context::renderable::WindowUpdate>, bool) {
        let extension_state_changed = self.sync_extension_state();
        let ui_theme = ui_theme::UiTheme::from_colors(&self.named_colors);
        let mut any_panel_dirty = false;
        let grid = context_manager.current_grid_mut();
        let active_route = grid.current().route_id;
        let grid_scaled_margin = grid.get_scaled_margin();
        let mut has_active_changed = false;
        if self.last_active != Some(active_route) {
            has_active_changed = true;
            self.last_active = Some(active_route);
        }

        for (_key, grid_context) in grid.contexts_mut().iter_mut() {
            let context = grid_context.context_mut();

            let mut has_ime = false;
            if let Some(preedit) = context.ime.preedit() {
                if let Some(content) = preedit.text.chars().next() {
                    context.renderable_content.cursor.content = content;
                    context.renderable_content.cursor.is_ime_enabled = true;
                    has_ime = true;
                }
            }

            if !has_ime {
                context.renderable_content.cursor.is_ime_enabled = false;
                context.renderable_content.cursor.content =
                    context.renderable_content.cursor.content_ref;
            }

            let force_full_damage = has_active_changed
                || self.is_game_mode_enabled
                || extension_state_changed;

            let is_dirty = context.renderable_content.pending_update.is_dirty();

            // Check if we need to render
            if !is_dirty && !force_full_damage {
                // No updates pending, skip rendering
                continue;
            }
            any_panel_dirty = true;

            // UI-side damage (scroll, selection, resize, etc.)
            let ui_terminal_damage = context
                .renderable_content
                .pending_update
                .take_terminal_damage();
            context.renderable_content.pending_update.reset();

            let inline_snapshot;
            {
                let mut terminal = context.terminal.lock();

                let rc = &mut context.renderable_content;
                let previous_first = rc.lines_evicted.saturating_add(
                    rc.history_size.saturating_sub(rc.display_offset) as u64,
                );
                let current_first = terminal.lines_evicted().saturating_add(
                    terminal
                        .history_size()
                        .saturating_sub(terminal.display_offset())
                        as u64,
                );
                if terminal.columns() != rc.columns
                    || terminal.screen_lines() != rc.screen_lines
                    || (!rc.command_rows.pending_scroll()
                        && terminal.display_offset() != rc.display_offset
                        && current_first != previous_first)
                {
                    rc.command_rows.follow();
                } else if let Some((anchor, inset)) =
                    rc.command_rows.retained_anchor(previous_first)
                {
                    let live = terminal
                        .lines_evicted()
                        .saturating_add(terminal.history_size() as u64);
                    let offset = live
                        .saturating_sub(anchor)
                        .min(terminal.history_size() as u64)
                        as usize;
                    if offset != terminal.display_offset() {
                        let delta = offset as i32 - terminal.display_offset() as i32;
                        terminal.scroll_display(
                            rio_backend::crosswords::grid::Scroll::Delta(delta),
                        );
                    }
                    let first = live.saturating_sub(offset as u64);
                    rc.command_rows.retain_view(
                        anchor.saturating_sub(first) as usize,
                        if anchor < first { 0 } else { inset },
                    );
                }

                // Clear in-flight flag so PTY thread can notify again
                terminal.damage_event_in_flight = false;

                let pty_damage = terminal.peek_damage_event();

                let damage = if force_full_damage {
                    TerminalDamage::Full
                } else {
                    match (ui_terminal_damage, pty_damage) {
                        (Some(ui), Some(pty)) => {
                            PendingUpdate::merge_terminal_damages(ui, pty)
                        }
                        (Some(d), None) | (None, Some(d)) => d,
                        // UI-only damage (overlay hover, command-palette
                        // input, etc.): cells didn't change, but the
                        // panel still has to go through the render path
                        // so UI overlays paint on top of a fresh frame.
                        // Noop propagates to `RowsToRebuild::None` in
                        // `screen::render`'s emit loop — grid keeps its
                        // resident CPU bg/fg buffers, zero row work.
                        (None, None) => TerminalDamage::Noop,
                    }
                };

                terminal.reset_damage();

                let snapshot_cols = terminal.columns();
                terminal.snapshot_visible(
                    &damage,
                    snapshot_cols,
                    &mut context.renderable_content.visible_rows,
                    &mut context.renderable_content.style_table,
                    &mut context.renderable_content.extras,
                );
                context.renderable_content.term_colors = terminal.colors;
                sync_session_metadata(&mut context.renderable_content, &*terminal);
                context.renderable_content.shell_prompt_active =
                    if terminal.integration_scope_active() {
                        terminal.integration_scope_prompt_active()
                    } else {
                        terminal
                            .user_vars
                            .get("automexia_prompt_active")
                            .is_some_and(|value| value == "1")
                    };
                context.renderable_content.shell_owns_prompt =
                    terminal.shell_owns_prompt();
                context.renderable_content.display_offset = terminal.display_offset();
                context.renderable_content.active_prompt_follow =
                    terminal.active_prompt_follow();
                context.renderable_content.columns = snapshot_cols;
                context.renderable_content.screen_lines = terminal.screen_lines();
                context.renderable_content.history_size = terminal.history_size();
                context.renderable_content.lines_evicted = terminal.lines_evicted();
                context.renderable_content.blinking_cursor = terminal.blinking_cursor;
                context.renderable_content.wsl_start = terminal.wsl_start();
                context.renderable_content.snapshot_mode(terminal.mode());
                context.renderable_content.cursor.state = terminal.viewport_cursor();
                if terminal.graphics.kitty_graphics_dirty {
                    context.renderable_content.kitty_virtual_placements =
                        terminal.graphics.kitty_virtual_placements.clone();
                    context.renderable_content.kitty_images =
                        terminal.graphics.kitty_images.clone();
                    context.renderable_content.kitty_placements = {
                        let mut placements: Vec<_> = terminal
                            .graphics
                            .kitty_placements
                            .values()
                            .filter(|p| {
                                terminal.graphics.kitty_images.contains_key(&p.image_id)
                            })
                            .cloned()
                            .collect();
                        // Tie-break on the unique key so equal
                        // z-indexes keep a stable paint order across
                        // frames (map iteration order is not).
                        placements
                            .sort_by_key(|p| (p.z_index, p.image_id, p.placement_id));
                        placements
                    };
                    context.renderable_content.atlas_placements =
                        terminal.graphics.atlas_placements.clone();
                    context.renderable_content.kitty_graphics_dirty = true;
                    terminal.graphics.kitty_graphics_dirty = false;
                } else {
                    context.renderable_content.kitty_graphics_dirty = false;
                }
                let table_layout = crate::automexia::inline_tables::layout_options(
                    &self.presentation.tables,
                );
                inline_snapshot = (!matches!(
                    damage,
                    TerminalDamage::Noop | TerminalDamage::CursorOnly
                ) || (self.presentation.inline_tables
                    && (context
                        .renderable_content
                        .inline_tables
                        .needs_snapshot(&*terminal)
                        || context
                            .renderable_content
                            .inline_tables
                            .layout_changed(table_layout))))
                .then(|| {
                    if context.renderable_content.hint_labels.is_some()
                        || context.renderable_content.hint_matches.is_some()
                    {
                        crate::automexia::inline_tables::Snapshot::default()
                    } else {
                        crate::automexia::inline_tables::Snapshot::capture_for(
                            &*terminal,
                            self.presentation.inline_tables,
                        )
                        .with_layout(table_layout)
                    }
                });
                context.renderable_content.frame_damage = damage;
                let first = Line(-(terminal.display_offset() as i32));
                let first_continues = if first > terminal.grid.topmost_line() {
                    terminal.grid[first - 1i32][terminal.grid.last_column()].wrapline()
                } else {
                    terminal.lines_evicted() > 0
                };
                let output_eligible = !terminal.mode().intersects(
                    rio_backend::crosswords::Mode::ALT_SCREEN
                        | rio_backend::crosswords::Mode::MOUSE_MODE,
                );
                drop(terminal);
                refresh_output_classifications(
                    &mut context.renderable_content,
                    damage,
                    output_eligible,
                    (self.presentation.output_highlighting
                        && self.presentation.output_structure)
                        .then_some(self.presentation.structure),
                    first_continues,
                );
            }

            if let Some(snapshot) = inline_snapshot {
                if context.renderable_content.inline_tables.refresh(snapshot) {
                    context.renderable_content.frame_damage = TerminalDamage::Full;
                }
            }

            context.renderable_content.has_blinking_enabled =
                context.renderable_content.blinking_cursor;

            if context.renderable_content.blinking_cursor {
                let has_selection = context.renderable_content.selection_range.is_some();
                if !has_selection {
                    let mut should_blink = self.is_window_focused;
                    if let Some(last_typing_time) = context.renderable_content.last_typing
                    {
                        if last_typing_time.elapsed() < std::time::Duration::from_secs(1)
                        {
                            should_blink = false;
                        }
                    }

                    if should_blink {
                        let now = std::time::Instant::now();
                        let should_toggle = if let Some(last_blink) =
                            context.renderable_content.last_blink_toggle
                        {
                            now.duration_since(last_blink).as_millis()
                                >= self.config_blinking_interval as u128
                        } else {
                            // First time: start with cursor visible and set initial timing
                            context.renderable_content.is_blinking_cursor_visible = true;
                            context.renderable_content.last_blink_toggle = Some(now);
                            false // Don't toggle on first frame
                        };

                        if should_toggle {
                            context.renderable_content.is_blinking_cursor_visible =
                                !context.renderable_content.is_blinking_cursor_visible;
                            context.renderable_content.last_blink_toggle = Some(now);
                        }
                    } else {
                        // When not blinking (e.g., during typing), ensure cursor is visible
                        context.renderable_content.is_blinking_cursor_visible = true;
                        // Reset blink timing when not blinking so it starts fresh when blinking resumes
                        context.renderable_content.last_blink_toggle = None;
                    }
                } else {
                    // When there's a selection, keep cursor visible and reset blink timing
                    context.renderable_content.is_blinking_cursor_visible = true;
                    context.renderable_content.last_blink_toggle = None;
                }
            }
        }

        let window_size = sugarloaf.window_size();
        let scale_factor = sugarloaf.scale_factor();

        // Dim overlay for unfocused splits. Drawn after the split content is
        // built so it composites on top. The tint comes from
        // `unfocused_split_fill` (falling back to the terminal background)
        // and its strength is `1.0 - unfocused_split_opacity`. Skipped
        // entirely when the feature is disabled.
        if self.unfocused_split_opacity < 1.0 {
            let tint = self
                .unfocused_split_fill
                .unwrap_or(self.dynamic_background.0);
            let dim_color = [
                tint[0],
                tint[1],
                tint[2],
                1.0 - self.unfocused_split_opacity,
            ];
            // Within-grid comparison: taffy keys are only meaningful
            // inside a single tab's tree.
            let active_key = grid.current;
            let zoomed = grid.zoomed_pane();
            for (key, grid_context) in grid.contexts_mut().iter() {
                if &active_key == key || zoomed.is_some_and(|shown| shown != *key) {
                    continue;
                }
                // Match the grid renderer's actual paint region —
                // `.round()`ed integer-pixel origin +
                // `cols * round(cell_w)` × `rows * round(cell_h)`
                // content size (same math as `GridUniforms.grid_padding`
                // / `cell_size` in `screen/mod.rs:~3717`). Using raw
                // `layout_rect` leaves a sub-pixel un-dimmed fringe at
                // the right/bottom edges of inactive splits because
                // taffy allocates fractional sizes while the grid
                // snaps to whole cells.
                let dim = grid_context.val.dimension;
                let cell_w = dim.cell.cell_width as f32;
                let cell_h = dim.cell.cell_height as f32;
                let cols = dim.columns.max(1) as f32;
                let rows = dim.lines.max(1) as f32;
                let terminal_rect = crate::layout::pane_terminal_rect_with_footer(
                    grid_context.layout_rect,
                    scale_factor,
                    grid_context.tab_count(),
                    self.presentation.interface.footer,
                );
                let panel_left = (terminal_rect[0] + grid_scaled_margin.left).round();
                let panel_top = (terminal_rect[1] + grid_scaled_margin.top).round();
                let x = panel_left / scale_factor;
                let y = panel_top / scale_factor;
                let w = (cols * cell_w) / scale_factor;
                let h = (rows * cell_h) / scale_factor;
                sugarloaf.rect(None, x, y, w, h, dim_color, 0.0, 3);
            }
        }

        if let Some(island) = &mut self.island {
            let island_bg = self
                .last_window_bg
                .map(|c| [c.r as f32, c.g as f32, c.b as f32, c.a as f32])
                .unwrap_or(self.named_colors.background.0);
            let mut chrome_colors = self.named_colors;
            chrome_colors.background.0 = island_bg;
            island.render(
                sugarloaf,
                (window_size.width, window_size.height, scale_factor),
                context_manager,
                island_bg,
                self.is_window_focused,
                &ui_theme::UiTheme::from_colors(&chrome_colors),
                self.presentation.window_controls,
            );
        }

        // Semantic prompt/result geometry is derived for every visible pane.
        // Core result paint remains available with every extension disabled;
        // only optional prompt context enters the DevOps activation branch.
        let (mut active_pane, mut inactive_panes) = {
            let grid = context_manager.current_grid();
            let (active_context, active_margin) =
                grid.current_context_with_computed_dimension();
            let active_pane = semantic_pane_render_state(
                active_context,
                active_margin,
                scale_factor,
                true,
            );
            let active_route = active_pane.session.session_id;
            let base_margin = grid.get_scaled_margin();
            let zoomed = grid.zoomed_pane();
            let inactive_panes = grid
                .contexts()
                .iter()
                .filter(|(key, item)| {
                    item.context().route_id != active_route
                        && zoomed.is_none_or(|shown| shown == **key)
                })
                .map(|(_, item)| {
                    let [panel_x, panel_y, _, _] =
                        crate::layout::pane_terminal_rect_with_footer(
                            item.layout_rect,
                            scale_factor,
                            item.tab_count(),
                            self.presentation.interface.footer,
                        );
                    let margin = rio_backend::config::layout::Margin {
                        left: base_margin.left + panel_x,
                        top: base_margin.top + panel_y,
                        right: base_margin.right,
                        bottom: base_margin.bottom,
                    };
                    semantic_pane_render_state(
                        item.context(),
                        margin,
                        scale_factor,
                        false,
                    )
                })
                .collect::<Vec<_>>();
            (active_pane, inactive_panes)
        };

        let active_route = active_pane.session.session_id;
        let visible_inactive_routes = inactive_panes
            .iter()
            .map(|pane| pane.session.session_id)
            .collect::<Vec<_>>();
        self.prepare_prompt_context(context_manager, &active_pane, &inactive_panes);
        self.command_result_states
            .retain(|route, _| visible_inactive_routes.contains(route));

        let visible_information_bar = self.information_bar_recipe.with_context(
            automexia_ui_model::information_bar::BarContextAvailability {
                devops: self.devops_context_enabled,
                git: self.git_context_enabled,
            },
        );

        for item in context_manager
            .current_grid_mut()
            .contexts_mut()
            .values_mut()
        {
            let panel_rect = crate::layout::pane_terminal_rect_with_footer(
                item.layout_rect,
                scale_factor,
                item.tab_count(),
                self.presentation.interface.footer,
            );
            let context = item.context_mut();
            let pane = if context.route_id == active_route {
                &mut active_pane
            } else {
                let Some(pane) = inactive_panes
                    .iter_mut()
                    .find(|pane| pane.session.session_id == context.route_id)
                else {
                    continue;
                };
                pane
            };
            let status = self.prompt_status_for_route(context.route_id, active_route);
            if command_info::layout(
                pane,
                status,
                &mut context.renderable_content,
                sugarloaf,
                self.named_colors,
                &self.presentation,
                &visible_information_bar,
            ) {
                context.renderable_content.frame_damage = TerminalDamage::Full;
                any_panel_dirty = true;
            }
            command_results::project_protected_rows(
                &context.renderable_content,
                &mut pane.output_background_protected,
                self.presentation.output_highlighting,
            );
            inline_tables::draw(
                sugarloaf,
                &context.renderable_content,
                [
                    (panel_rect[0] + grid_scaled_margin.left).round() / scale_factor,
                    (panel_rect[1] + grid_scaled_margin.top).round() / scale_factor,
                    context.dimension.cell.cell_width as f32 / scale_factor,
                    context.dimension.cell.cell_height as f32 / scale_factor,
                ],
                context.dimension.scaled_font_size / scale_factor,
                scale_factor,
                inline_tables::PaintOptions {
                    colors: self.named_colors,
                    tables: self.presentation.tables,
                    cell_baseline: Some(
                        context.dimension.cell.cell_baseline as f32 / scale_factor,
                    ),
                    command_output: self
                        .presentation
                        .command_output_highlighting
                        .then_some(self.presentation.command_output),
                    command_results: &pane.command_results,
                    pulse: (context.route_id == active_route
                        && self.command_result_route == Some(active_route)
                        && result_animation_enabled(pane.allow_result_animation))
                    .then_some(&self.command_results),
                    preserve_selection_foreground: self.ignore_selection_fg_color,
                    active: context.route_id == active_route,
                    highlight: self
                        .presentation
                        .output_highlighting
                        .then_some(self.presentation.highlight),
                    kubernetes_highlight: self
                        .presentation
                        .kubernetes_highlighting
                        .then_some(self.presentation.kubernetes),
                },
                |style| {
                    let mut style = *style;
                    if style.flags.contains(StyleFlags::INVERSE) {
                        std::mem::swap(&mut style.fg, &mut style.bg);
                    }
                    (
                        self.compute_color(
                            &style.fg,
                            style.flags,
                            &context.renderable_content.term_colors,
                        ),
                        self.compute_bg_color(
                            &style,
                            &context.renderable_content.term_colors,
                        ),
                    )
                },
            );
            // Image positions follow the newly published row projection.
            // Rebuild on content/geometry damage, retaining idle quads.
            let rc = &context.renderable_content;
            let has_overlays = !rc.kitty_placements.is_empty();
            let has_virtual = !rc.kitty_virtual_placements.is_empty();
            let has_atlas = !rc.atlas_placements.is_empty();
            if (has_overlays || has_virtual || has_atlas)
                && (!matches!(rc.frame_damage, TerminalDamage::Noop)
                    || rc.kitty_graphics_dirty)
            {
                let layout = context.dimension;
                // Canonical integer cell stride — line_height already
                // baked into `cell.cell_height`. Same value the GPU
                // grid uniform paints with.
                let cell_width = layout.cell.cell_width as f32;
                let cell_height = layout.cell.cell_height as f32;
                // Rounded like the grid's own paint origin
                // (screen/mod.rs panel_left/panel_top), so image quads
                // and the clip rect sit exactly on the painted cell
                // grid instead of up to half a pixel off.
                let origin_x = (panel_rect[0] + grid_scaled_margin.left).round();
                let origin_y = (panel_rect[1] + grid_scaled_margin.top).round();

                // Images clip to the panel's cell grid, exactly like
                // text: without this a wide image paints across split
                // dividers onto neighbor panels.
                let clip_x0 = origin_x;
                let clip_y0 = origin_y;
                let clip_x1 = origin_x + rc.columns as f32 * cell_width;
                let clip_y1 = origin_y + rc.screen_lines as f32 * cell_height;

                let overlays = sugarloaf
                    .image_overlays
                    .entry(context.rich_text_id)
                    .or_default();
                overlays.clear();

                let viewport = rio_backend::ansi::graphics::OverlayViewport {
                    cell_width,
                    cell_height,
                    origin_x,
                    origin_y,
                    // Absolute lines above the screen top: ring
                    // evictions + current history.
                    history_size: rc.lines_evicted as i64 + rc.history_size as i64,
                    display_offset: rc.display_offset as i64,
                    screen_lines: rc.screen_lines as i64,
                };

                if has_atlas {
                    // Sixel/iTerm2 grid-plane images draw below text
                    // and below kitty overlays at the same z.
                    for p in &rc.atlas_placements {
                        let Some(geometry) =
                            rio_backend::ansi::graphics::atlas_overlay_geometry(
                                p, &viewport,
                            )
                        else {
                            continue;
                        };
                        let mut overlay = rio_backend::sugarloaf::GraphicOverlay {
                            image_id: p.image_key,
                            x: geometry.x,
                            y: geometry.y,
                            width: geometry.width,
                            height: geometry.height,
                            z_index: -1,
                            source_rect: geometry.source_rect,
                        };
                        if rio_backend::ansi::graphics::clip_overlay_to_rect(
                            &mut overlay,
                            clip_x0,
                            clip_y0,
                            clip_x1,
                            clip_y1,
                        ) {
                            overlays.push(overlay);
                        }
                    }
                }

                if has_overlays {
                    for p in &rc.kitty_placements {
                        let (image_width, image_height) = rc
                            .kitty_images
                            .get(&p.image_id)
                            .map(|stored| (stored.data.width, stored.data.height))
                            .unwrap_or((0, 0));
                        let Some(geometry) =
                            rio_backend::ansi::graphics::kitty_overlay_geometry(
                                p,
                                image_width,
                                image_height,
                                &viewport,
                            )
                        else {
                            continue;
                        };
                        let mut overlay = rio_backend::sugarloaf::GraphicOverlay {
                            image_id: kitty_image_key(p.image_id),
                            x: geometry.x,
                            y: geometry.y,
                            width: geometry.width,
                            height: geometry.height,
                            z_index: p.z_index,
                            source_rect: geometry.source_rect,
                        };
                        if rio_backend::ansi::graphics::clip_overlay_to_rect(
                            &mut overlay,
                            clip_x0,
                            clip_y0,
                            clip_x1,
                            clip_y1,
                        ) {
                            overlays.push(overlay);
                        }
                    }
                }

                if has_virtual {
                    Self::push_virtual_placeholder_overlays(
                        overlays,
                        rc,
                        origin_x,
                        origin_y,
                        cell_width,
                        cell_height,
                        (clip_x0, clip_y0, clip_x1, clip_y1),
                    );
                }
                command_info::project_images(overlays, rc, origin_y, cell_height);
            } else if rc.kitty_graphics_dirty {
                // All placements (kitty and atlas) were removed, so drop
                // this panel's overlay vec.
                sugarloaf.clear_image_overlays_for(context.rich_text_id);
            }
        }

        if self.command_result_route != Some(active_route) {
            // Route changes must never inherit pulse identity from another pane.
            // Initial observation suppresses replay for already completed output.
            self.command_results.clear();
            self.command_result_route = Some(active_route);
        }
        let prefer_untagged_results = active_pane
            .session
            .shell_name
            .as_deref()
            .is_some_and(|shell| shell.eq_ignore_ascii_case("cmd"));
        self.command_results.render_command_results(
            sugarloaf,
            self.named_colors,
            &active_pane.command_results,
            command_results::ResultOptions {
                allow_animation: result_animation_enabled(
                    active_pane.allow_result_animation,
                ),
                prefer_untagged: prefer_untagged_results,
                show_timestamps: self.presentation.command_timestamps,
                timestamps: self.presentation.timestamps,
                background: self
                    .presentation
                    .command_output_highlighting
                    .then_some(self.presentation.command_output),
                protected_rows: &active_pane.output_background_protected,
            },
            (
                &active_pane.completion_labels,
                [active_pane.origin_y, active_pane.bottom_y],
            ),
        );

        for pane in inactive_panes {
            debug_assert!(!pane.is_active);
            let prefer_untagged_results = pane
                .session
                .shell_name
                .as_deref()
                .is_some_and(|shell| shell.eq_ignore_ascii_case("cmd"));
            self.command_result_states
                .entry(pane.session.session_id)
                .or_default()
                .render_command_results(
                    sugarloaf,
                    self.named_colors,
                    &pane.command_results,
                    command_results::ResultOptions {
                        allow_animation: result_animation_enabled(
                            pane.allow_result_animation,
                        ),
                        prefer_untagged: prefer_untagged_results,
                        show_timestamps: self.presentation.command_timestamps,
                        timestamps: self.presentation.timestamps,
                        background: self
                            .presentation
                            .command_output_highlighting
                            .then_some(self.presentation.command_output),
                        protected_rows: &pane.output_background_protected,
                    },
                    (&pane.completion_labels, [pane.origin_y, pane.bottom_y]),
                );
        }
        if self.scrollbar.is_enabled() {
            self.scrollbar.clear_panel_states();
            let grid = context_manager.current_grid();
            for (key, grid_context) in grid.contexts() {
                if grid.zoomed_pane().is_some_and(|shown| shown != *key) {
                    continue;
                }
                let panel_rect = crate::layout::pane_terminal_rect_with_footer(
                    grid_context.layout_rect,
                    grid_context.context().dimension.dimension.scale,
                    grid_context.tab_count(),
                    self.presentation.interface.footer,
                );
                let ctx = grid_context.context();
                // The pane footer owns the remaining bottom strip. Keep the
                // terminal scrollbar on the PTY grid instead of letting its
                // track cross into footer controls.
                let rc = &ctx.renderable_content;
                self.scrollbar
                    .push_panel_state(scrollbar::PanelScrollState {
                        rich_text_id: ctx.rich_text_id,
                        panel_rect,
                        display_offset: rc
                            .command_rows
                            .scrollbar(rc.display_offset, rc.history_size)
                            .0,
                        history_size: rc
                            .command_rows
                            .scrollbar(rc.display_offset, rc.history_size)
                            .1,
                        screen_lines: rc.screen_lines,
                    });
            }
        }
        // Every visible pane receives its own operational footer. Rendering
        // it after terminal/prompt overlays but before modal overlays keeps it
        // legible without ever entering PTY history or covering grid cells.
        let suppressed_footer_route = self.search.pane_route();
        self.session_footer.render(
            sugarloaf,
            context_manager,
            &ui_theme,
            suppressed_footer_route,
        );
        agent_status::draw_pane_badges(
            sugarloaf,
            context_manager,
            self.presentation.interface.footer,
            &ui_theme,
        );
        wsl_start::render(sugarloaf, context_manager, &ui_theme);
        let pane_footer = suppressed_footer_route.and_then(|route_id| {
            session_footer::surface_for_route(context_manager, route_id, scale_factor)
        });
        if self.search.is_active() {
            // Search is interactive chrome, not terminal content. Record it in
            // the final overlay phase so terminal grids cannot obscure the
            // footer surface. Later modal producers still paint above it.
            sugarloaf.begin_modal_layer();
            self.search.render(
                sugarloaf,
                (window_size.width, window_size.height, scale_factor),
                pane_footer,
                &self.named_colors,
            );
            sugarloaf.end_modal_layer();
        } else if self.suggestions.is_active() {
            // Suggestions are pane-owned application chrome. They render above
            // terminal cells and below every application modal; active search
            // wins to keep a single keyboard owner.
            sugarloaf.begin_modal_layer();
            self.suggestions.render(sugarloaf, &self.named_colors);
            sugarloaf.end_modal_layer();
        }

        // Approval cards sit above the terminal and are hidden while anything
        // else covers the window.
        if !self.decision_cards_covered {
            let top = context_manager.get_current_grid_scaled_margin().top;
            if let Some(layout) = self.decision_layout(sugarloaf, top) {
                layout.render(
                    sugarloaf,
                    ui_theme,
                    &self.decision_cards,
                    self.command_palette.effective_shortcut(
                        command_palette::PaletteAction::ReviewApproval,
                    ),
                );
            }
        }

        let modal_dimensions = (window_size.width, window_size.height, scale_factor);
        // Screen records the problem report and the close confirmation after
        // every overlay, including those owned outside Renderer (settings,
        // tables and hints).
        if self.connection_hub.is_active() {
            self.connection_hub
                .render(sugarloaf, modal_dimensions, &ui_theme);
        } else if self.command_palette.is_enabled() {
            self.command_palette
                .render(sugarloaf, modal_dimensions, &ui_theme);
        } else if !self.assistant.is_active() {
            self.compatibility_inspector.render(
                sugarloaf,
                modal_dimensions,
                &self.named_colors,
            );
        }

        // Render scrollbars for each panel
        let grid_scaled_margin_sb = context_manager.get_current_grid_scaled_margin();
        let grid_margin_sb = (grid_scaled_margin_sb.left, grid_scaled_margin_sb.top);
        let panel_count = self.scrollbar.panel_states().len();
        for i in 0..panel_count {
            let state = self.scrollbar.panel_states()[i];
            self.scrollbar.render(
                sugarloaf,
                state.panel_rect,
                scale_factor,
                state.display_offset,
                state.history_size,
                state.screen_lines,
                state.rich_text_id,
                grid_margin_sb,
                &ui_theme,
            );
        }

        // Render panel borders (on top of terminal content). Borders
        // are flat rects today — the previous `Object` enum
        // (Rect / Quad / RichText) was only ever populated with the
        // Rect variant, so the dispatch is direct now.
        let grid_scaled_margin = context_manager.get_current_grid_scaled_margin();
        let borders = context_manager.get_panel_borders();
        // The panes that get what is typed in the focused one.
        let typing = context_manager
            .current_grid()
            .typing_outlines(ui_theme.warning);
        for rect in borders.into_iter().chain(typing) {
            let x = (rect.x + grid_scaled_margin.left) / scale_factor;
            let y = (rect.y + grid_scaled_margin.top) / scale_factor;
            let width = rect.width / scale_factor;
            let height = rect.height / scale_factor;
            sugarloaf.rect(None, x, y, width, height, rect.color, 0.0, 1);
        }

        // Derive the window bg color from the currently-active panel's
        // OSC 11 state (sticky on `renderable_content.background`) on
        // every frame, not just the frame where OSC arrived. Without
        // this, switching from a panel that ran OSC 11 to one that
        // didn't keeps sugarloaf's bg stuck at the OSC color — we
        // want it to follow focus the way does (each surface's
        // `terminal.colors.background` drives its own window chrome).
        let current_context = context_manager.current_grid_mut().current_mut();
        let mut effective_bg = match &current_context.renderable_content.background {
            Some(crate::context::renderable::BackgroundState::Set(color)) => *color,
            // Explicit OSC 111 reset OR panel that never ran OSC 11 →
            // fall back to the config / dynamic_background (honors
            // window-opacity / background-image).
            Some(crate::context::renderable::BackgroundState::Reset) | None => {
                self.dynamic_background.1
            }
        };
        // Re-apply the configured window-bg alpha. Without this, an
        // OSC 11 sequence that sets a new bg color resets the alpha
        // to 1.0 and the window goes opaque even when
        // `window.opacity < 1`. Glass mode forces alpha 0 so the
        // backdrop view shows through.
        effective_bg.a = self.window_bg_alpha as f64;

        let window_update = if self.last_window_bg != Some(effective_bg) {
            sugarloaf.set_background_color(Some(effective_bg));
            self.last_window_bg = Some(effective_bg);
            // Native-window chrome (`setBackgroundColor` on macOS,
            // titlebar color on Windows) follows the same value.
            Some(crate::context::renderable::WindowUpdate::Background(
                crate::context::renderable::BackgroundState::Set(effective_bg),
            ))
        } else {
            None
        };

        (window_update, any_panel_dirty)
    }

    /// Check if the renderer needs continuous redraw (for animations)
    #[inline]
    pub fn needs_redraw(&mut self) -> bool {
        if self.search.needs_redraw() {
            return true;
        }
        if self.command_results.needs_redraw()
            || self
                .command_result_states
                .values_mut()
                .any(command_results::CommandResults::needs_redraw)
        {
            return true;
        }
        if self.trail_cursor_enabled && self.trail_cursor.is_animating() {
            return true;
        }
        if self.scrollbar.needs_redraw() {
            return true;
        }
        if let Some(island) = &self.island {
            island.needs_redraw()
        } else {
            false
        }
    }

    /// Scan visible rows for kitty Unicode-placeholder cells (U+10EEEE) and
    /// push one `GraphicOverlay` per row-run. Implements four key behaviors
    /// of the Kitty graphics Unicode-placeholder protocol:
    ///
    /// 1. Per-row `kitty_virtual_placeholder` flag check skips rows
    ///    with no placeholders.
    /// 2. Continuation rules — a cell with missing diacritics inherits
    ///    from the previous cell on the row (`canAppend`).
    /// 3. Run aggregation — consecutive cells with same image / row /
    ///    sequential column collapse into one Placement
    ///    (`PlacementIterator.next`, `graphics_unicode.zig:36-99`).
    /// 4. Per-run source rect with aspect-fit + centering — handles
    ///    partial visibility (placement scrolled half off-screen) and
    ///    cells that fall in the centering padding
    ///    (`renderPlacement`, `graphics_unicode.zig:212-329`).
    #[allow(clippy::too_many_arguments)]
    fn push_virtual_placeholder_overlays(
        overlays: &mut Vec<rio_backend::sugarloaf::GraphicOverlay>,
        rc: &RenderableContent,
        origin_x: f32,
        origin_y: f32,
        cell_width: f32,
        cell_height: f32,
        clip: (f32, f32, f32, f32),
    ) {
        use rio_backend::ansi::kitty_virtual::{
            resolve_virtual_placement, IncompletePlacement, PlaceholderRun, PLACEHOLDER,
        };

        // Below text by default for virtual placements — apps that
        // want them above the glyphs set z-index explicitly via the
        // graphics protocol.
        const VIRTUAL_Z_INDEX: i32 = -1;

        for (line_idx, row) in rc.visible_rows.iter().enumerate() {
            // Per-row dirty flag: skip rows that never had a placeholder
            // written. O(visible_w · visible_h) → O(rows_with_placeholders).
            if !row.kitty_virtual_placeholder {
                continue;
            }

            // Walk the row left-to-right, building a single in-flight run.
            // When the next cell can't extend it (different image, col
            // discontinuity, etc.) we flush the run as one overlay and
            // start a new one. Mirrors `PlacementIterator.next`.
            let mut run: Option<(IncompletePlacement, usize)> = None;

            for (col_idx, square) in row.inner.iter().enumerate() {
                if square.c() != PLACEHOLDER {
                    if let Some((p, start_col)) = run.take() {
                        flush_run(
                            overlays,
                            rc,
                            p.complete(),
                            line_idx,
                            start_col,
                            origin_x,
                            origin_y,
                            cell_width,
                            cell_height,
                            VIRTUAL_Z_INDEX,
                            clip,
                        );
                    }
                    continue;
                }

                let style = crate::grid_emit::resolve_style(&rc.style_table, *square);
                let combining: &[char] = square
                    .extras_id()
                    .and_then(|eid| rc.extras.get(&eid))
                    .map(|e| e.zerowidth.as_slice())
                    .unwrap_or(&[]);

                let mut cell = IncompletePlacement::from_cell(
                    style.fg,
                    style.underline_color,
                    combining,
                );

                match &mut run {
                    Some((current, _)) if current.can_append(&cell) => {
                        current.append();
                    }
                    _ => {
                        if let Some((p, start_col)) = run.take() {
                            flush_run(
                                overlays,
                                rc,
                                p.complete(),
                                line_idx,
                                start_col,
                                origin_x,
                                origin_y,
                                cell_width,
                                cell_height,
                                VIRTUAL_Z_INDEX,
                                clip,
                            );
                        }
                        // Default missing row/col on the FIRST cell of a
                        // run. Without this, a subsequent cell with
                        // `Some(col)` couldn't sequentially extend a
                        // run started by a cell with `None`.
                        if cell.row.is_none() {
                            cell.row = Some(0);
                        }
                        if cell.col.is_none() {
                            cell.col = Some(0);
                        }
                        run = Some((cell, col_idx));
                    }
                }
            }

            if let Some((p, start_col)) = run {
                flush_run(
                    overlays,
                    rc,
                    p.complete(),
                    line_idx,
                    start_col,
                    origin_x,
                    origin_y,
                    cell_width,
                    cell_height,
                    VIRTUAL_Z_INDEX,
                    clip,
                );
            }
        }

        /// Look up metadata + image for a completed `PlaceholderRun`,
        /// compute its on-screen geometry via
        /// `kitty_virtual::compute_run_geometry`, and push one
        /// `GraphicOverlay`. Returns silently when the placement isn't
        /// registered, the image isn't transmitted yet, or the run lies
        /// entirely in the aspect-fit centering padding.
        #[allow(clippy::too_many_arguments)]
        fn flush_run(
            overlays: &mut Vec<rio_backend::sugarloaf::GraphicOverlay>,
            rc: &RenderableContent,
            run: PlaceholderRun,
            screen_line: usize,
            start_screen_col: usize,
            origin_x: f32,
            origin_y: f32,
            cell_width: f32,
            cell_height: f32,
            z_index: i32,
            clip: (f32, f32, f32, f32),
        ) {
            let vp = resolve_virtual_placement(
                &rc.kitty_virtual_placements,
                run.image_id,
                run.placement_id,
            );
            let vp = match vp {
                Some(v) => v,
                None => return,
            };
            let img = match rc.kitty_images.get(&run.image_id) {
                Some(i) => i,
                None => return,
            };

            let geom = match rio_backend::ansi::kitty_virtual::compute_run_geometry(
                &run,
                vp.columns,
                vp.rows,
                img.data.width as u32,
                img.data.height as u32,
                (vp.x, vp.y, vp.width, vp.height),
                cell_width,
                cell_height,
                origin_x,
                origin_y,
                screen_line,
                start_screen_col,
            ) {
                Some(g) => g,
                None => return,
            };

            let mut overlay = rio_backend::sugarloaf::GraphicOverlay {
                image_id: kitty_image_key(run.image_id),
                x: geom.x,
                y: geom.y,
                width: geom.width,
                height: geom.height,
                z_index,
                source_rect: geom.source_rect,
            };
            if rio_backend::ansi::graphics::clip_overlay_to_rect(
                &mut overlay,
                clip.0,
                clip.1,
                clip.2,
                clip.3,
            ) {
                overlays.push(overlay);
            }
        }
    }
}

#[cfg(test)]
mod prompt_visual_anchor_tests {
    use super::*;
    use proptest::prelude::*;
    use rio_backend::config::colors::ColorRgb;
    use rio_backend::crosswords::pos::Column;
    use rio_backend::crosswords::{Crosswords, CrosswordsSize};
    use rio_backend::event::{TerminalDamage, VoidListener, WindowId};
    use rio_backend::performer::handler::Processor;

    #[derive(Clone, Default)]
    struct ContextWakeRecorder(std::sync::Arc<std::sync::Mutex<Vec<u64>>>);

    impl rio_backend::event::EventListener for ContextWakeRecorder {
        fn send_event(&self, event: rio_backend::event::RioEvent, _: WindowId) {
            if let rio_backend::event::RioEvent::PrepareRenderOnRoute(delay, _) = event {
                self.0.lock().unwrap().push(delay);
            }
        }
    }

    fn context_wake_fixture() -> (
        Renderer,
        ContextManager<ContextWakeRecorder>,
        SemanticPaneRenderState,
        ContextWakeRecorder,
    ) {
        let listener = ContextWakeRecorder::default();
        let manager =
            ContextManager::start_with_capacity(1, listener.clone(), WindowId::from(0))
                .unwrap();
        let mut renderer = Renderer::new(&Config::default());
        renderer.git_context_enabled = true;
        let content =
            RenderableContent::new(crate::context::renderable::Cursor::default());
        let mut pane = semantic_snapshot(
            &content,
            (8.0, 16.0),
            rio_backend::config::layout::Margin::default(),
            1.0,
            true,
            (manager.current().route_id, 0),
        );
        pane.metadata_readiness = session_metadata::MetadataReadiness::Complete;
        (renderer, manager, pane, listener)
    }

    fn live_context_anchor() -> crate::automexia::ui::PromptAnchor {
        crate::automexia::ui::PromptAnchor {
            generation: Some(1),
            key: 1,
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 16.0,
        }
    }

    #[test]
    fn native_idle_context_without_a_visible_local_prompt_schedules_no_discovery_frames()
    {
        for scenario in 0..5 {
            let (mut renderer, mut manager, mut pane, listener) = context_wake_fixture();
            if scenario != 0 {
                pane.live_anchor = Some(live_context_anchor());
            }
            pane.prompt_active = scenario != 1;
            match scenario {
                2 => {
                    pane.metadata_readiness = session_metadata::MetadataReadiness::Pending
                }
                3 => {
                    pane.metadata_readiness =
                        session_metadata::MetadataReadiness::Unavailable
                }
                4 => pane.remote_active = true,
                _ => {}
            }
            renderer.prepare_prompt_context(&mut manager, &pane, &[]);
            assert!(
                listener.0.lock().unwrap().is_empty(),
                "no optional discovery repaint for scenario {scenario}"
            );
        }
    }

    #[test]
    fn native_visible_local_prompt_keeps_bounded_context_refresh() {
        for inactive in [false, true] {
            let (mut renderer, mut manager, mut pane, listener) = context_wake_fixture();
            pane.live_anchor = Some(live_context_anchor());
            pane.prompt_active = true;
            if inactive {
                let content =
                    RenderableContent::new(crate::context::renderable::Cursor::default());
                let empty = semantic_snapshot(
                    &content,
                    (8.0, 16.0),
                    rio_backend::config::layout::Margin::default(),
                    1.0,
                    true,
                    (manager.current().route_id, 0),
                );
                pane.is_active = false;
                pane.session.session_id += 1;
                renderer.prepare_prompt_context(&mut manager, &empty, &[pane]);
            } else {
                renderer.prepare_prompt_context(&mut manager, &pane, &[]);
            }
            let wakes = listener.0.lock().unwrap();
            assert_eq!(wakes.len(), 1);
            assert!(matches!(wakes[0], 100 | 3000));
        }
    }

    #[test]
    fn oversized_osc_context_clears_old_facts_before_renderer_or_worker_clone() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(96, 10),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        let mut processor = Processor::default();
        let mut content =
            RenderableContent::new(crate::context::renderable::Cursor::default());
        processor.advance(
            &mut terminal,
            b"\x1b]0;previous\x07\x1b]7;file:///fixture/previous\x07",
        );
        sync_session_metadata(&mut content, &terminal);
        assert_eq!(content.terminal_title, "previous");
        assert!(content.current_directory.is_some());

        let oversized =
            "x".repeat(automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES + 1);
        let update = format!("\x1b]0;{oversized}\x07\x1b]7;file:///{oversized}\x07");
        processor.advance(&mut terminal, update.as_bytes());
        sync_session_metadata(&mut content, &terminal);
        // The engine keeps only the start of a long title. An oversized
        // directory is dropped whole.
        let kept = "x".repeat(rio_backend::crosswords::TITLE_MAX_CHARS);
        assert_eq!(content.terminal_title, kept);
        assert!(content.current_directory.is_none());
        let pane = semantic_snapshot(
            &content,
            (8.0, 16.0),
            rio_backend::config::layout::Margin::default(),
            1.0,
            true,
            (7, 9),
        );
        assert!(pane.session.title.len() <= kept.len());
        assert!(!pane.session.title.contains("previous"));
        assert!(pane.session.cwd.is_none());
    }

    #[test]
    fn oversized_seeded_metadata_does_not_enter_pane_context() {
        let mut content =
            RenderableContent::new(crate::context::renderable::Cursor::default());
        let oversized =
            "x".repeat(automexia_extension_runtime::MAX_DISCOVERY_TEXT_BYTES + 1);
        content.terminal_title = oversized.clone();
        content.current_directory = Some(std::path::PathBuf::from(oversized));
        content
            .shell_environment
            .insert("TOKEN".into(), "private".into());
        let pane = semantic_snapshot(
            &content,
            (8.0, 16.0),
            rio_backend::config::layout::Margin::default(),
            1.0,
            true,
            (8, 10),
        );
        assert_eq!(pane.session.session_id, 8);
        assert!(pane.session.title.is_empty());
        assert!(pane.session.cwd.is_none());
        assert!(pane.session.environment.is_empty());
        assert_eq!(
            pane.metadata_readiness,
            session_metadata::MetadataReadiness::Unavailable,
        );
    }

    fn bg_style(bg: AnsiColor, flags: StyleFlags) -> CellStyle {
        CellStyle {
            bg,
            flags,
            ..CellStyle::default()
        }
    }

    #[test]
    fn interface_catalog_edits_publish_to_existing_renderer_and_reset_inherits() {
        use crate::automexia::preferences::UserPreferences;
        use automexia_ui_model::settings::{Change, Edit, SettingId, SettingValue};
        let base = Config::default();
        let mut renderer = Renderer::new(&base);
        let mut prefs = UserPreferences::default();
        for (id, value) in [
            ("interface.header.height", SettingValue::Number(72.0)),
            (
                "interface.header.background",
                SettingValue::Color([20, 40, 60, 200]),
            ),
            ("interface.footer.height", SettingValue::Number(52.0)),
            ("interface.header.tab-width", SettingValue::Number(240.0)),
            ("interface.footer.visible", SettingValue::Boolean(false)),
        ] {
            let edit = Edit {
                revision: 1,
                id: SettingId::new(id).unwrap(),
                change: Change::Set(value),
            };
            prefs = crate::settings_catalog::apply_edit(1, &base, &prefs, &[], &edit)
                .unwrap();
            let config = prefs.apply_to(&base);
            renderer.update_config(&config);
            assert_eq!(
                renderer.presentation.interface,
                config.presentation.interface
            );
            assert_eq!(
                renderer.island.as_ref().unwrap().appearance,
                config.presentation.interface.header
            );
            assert_eq!(
                renderer.island.as_ref().unwrap().max_tab_width,
                config.navigation.max_tab_width
            );
        }
        renderer.update_config(&base);
        assert_eq!(
            renderer.island.as_ref().unwrap().appearance,
            base.presentation.interface.header
        );
    }

    #[test]
    fn color_scheme_follows_the_live_theme_background() {
        use rio_backend::ansi::color_scheme::ColorScheme;
        use rio_backend::config::theme::AppearanceTheme;
        let mut config = Config::default();
        let mut renderer = Renderer::new(&config);
        let mut seen = [false; 2];
        for entry in crate::automexia::theme_gallery::builtins() {
            let theme = entry.theme.unwrap();
            config.colors = theme.colors;
            renderer.update_config(&config);
            // Programs hear what the gallery shows for the same theme.
            let expected = match theme.appearance() {
                AppearanceTheme::Light => ColorScheme::Light,
                AppearanceTheme::Dark => ColorScheme::Dark,
            };
            assert_eq!(renderer.color_scheme(), expected, "{}", entry.name);
            seen[(expected == ColorScheme::Light) as usize] = true;
        }
        assert!(
            seen == [true, true],
            "the built-in themes must cover both a dark and a light theme"
        );
    }

    #[test]
    fn appearance_prompt_palette_follows_live_theme_with_readable_inks() {
        let mut config = Config::default();
        let mut renderer = Renderer::new(&config);
        for entry in crate::automexia::theme_gallery::builtins() {
            config.colors = entry.theme.unwrap().colors;
            renderer.update_config(&config);
            for color in [
                NamedColor::Blue,
                NamedColor::Cyan,
                NamedColor::Magenta,
                NamedColor::LightBlue,
                NamedColor::Green,
                NamedColor::LightBlack,
            ] {
                let actual = renderer.compute_color(
                    &AnsiColor::Named(color),
                    StyleFlags::empty(),
                    &TermColors::default(),
                );
                assert_eq!(actual, List::from(&config.colors)[color as usize]);
                assert!(
                    automexia_ui_model::contrast_ratio(
                        actual,
                        config.colors.background.0
                    ) >= 4.5,
                    "{} {color:?} is not readable",
                    entry.name
                );
            }
        }
    }

    #[test]
    fn configured_palette_survives_construction_reload_and_session_overrides() {
        let mut config = Config::default();
        config.colors.red = [0.1, 0.2, 0.3, 1.0];
        config.colors.foreground = [1.0; 4];
        let mut renderer = Renderer::new(&config);
        assert_eq!(renderer.named_colors, config.colors);
        assert_eq!(
            renderer.color(NamedColor::Red as usize, &TermColors::default()),
            config.colors.red
        );
        config.colors.red = [0.3, 0.2, 0.1, 1.0];
        renderer.update_config(&config);
        assert_eq!(renderer.named_colors, config.colors);
        let mut session_colors = TermColors::default();
        let override_red = [0.7, 0.8, 0.9, 1.0];
        session_colors[NamedColor::Red] = Some(override_red);
        assert_eq!(
            renderer.color(NamedColor::Red as usize, &session_colors),
            override_red
        );
        assert_eq!(
            renderer.color(NamedColor::Red as usize, &TermColors::default()),
            config.colors.red
        );
        let rgb = ColorRgb {
            r: 12,
            g: 34,
            b: 56,
        };
        assert_eq!(
            renderer.compute_color(
                &AnsiColor::Spec(rgb),
                StyleFlags::empty(),
                &session_colors
            ),
            rgb.to_arr()
        );
    }

    #[test]
    fn live_reload_keeps_controls_owned_by_the_existing_native_frame() {
        use rio_backend::config::window::Decorations;
        for initial in [
            Decorations::Disabled,
            Decorations::Buttonless,
            Decorations::Enabled,
            Decorations::Transparent,
        ] {
            let mut config = Config::default();
            config.window.decorations = initial;
            let mut renderer = Renderer::new(&config);
            let original_action = renderer
                .island
                .as_ref()
                .unwrap()
                .chrome_action_at(900.0, 600.0, 1.0, 4, 790.0, 20.0);
            let original = renderer
                .island
                .as_ref()
                .unwrap()
                .tab_strip_layout(900.0, 600.0, 1.0, 4, 240.0);
            config.window.decorations =
                if matches!(initial, Decorations::Enabled | Decorations::Transparent) {
                    Decorations::Disabled
                } else {
                    Decorations::Enabled
                };
            renderer.update_config(&config);
            let updated = renderer
                .island
                .as_ref()
                .unwrap()
                .tab_strip_layout(900.0, 600.0, 1.0, 4, 240.0);
            assert_eq!(
                renderer
                    .island
                    .as_ref()
                    .unwrap()
                    .chrome_action_at(900.0, 600.0, 1.0, 4, 790.0, 20.0),
                original_action
            );
            assert_eq!(updated.controls_x, original.controls_x);
            assert_eq!(updated.left_margin, original.left_margin);
            config.navigation.mode =
                rio_backend::config::navigation::NavigationMode::Plain;
            renderer.update_config(&config);
            assert!(renderer.island.is_none());
            config.navigation.mode = rio_backend::config::navigation::NavigationMode::Tab;
            renderer.update_config(&config);
            let reopened = renderer
                .island
                .as_ref()
                .unwrap()
                .tab_strip_layout(900.0, 600.0, 1.0, 4, 240.0);
            assert_eq!(reopened.controls_x, original.controls_x);
            assert_eq!(reopened.left_margin, original.left_margin);
        }
    }

    #[test]
    fn live_config_update_preserves_transient_renderer_state() {
        let mut renderer = Renderer::new(&Config::default());
        renderer.command_palette.set_enabled(true);
        renderer.command_palette.set_query("git status".to_string());
        renderer.search.set_active_search(
            Some("needle".to_string()),
            search::SearchScope::Pane { route_id: 0 },
            search::SearchResultSummary::Matches {
                visible: 1,
                limited: false,
            },
        );
        renderer.confirm_quit.set_active(true);
        renderer.is_window_focused = false;

        let mut updated = Config::default();
        updated.cursor.blinking_interval = 975;
        updated.draw_bold_text_with_light_colors = true;
        updated.minimum_contrast = 99.0;
        updated.ignore_selection_fg_color = true;
        updated.effects.custom_mouse_cursor = true;
        renderer.update_config(&updated);

        assert!(renderer.command_palette.is_enabled());
        assert_eq!(renderer.command_palette.query, "git status");
        assert!(renderer.search.is_active());
        assert!(renderer.confirm_quit.is_active());
        assert!(!renderer.is_window_focused);

        assert_eq!(renderer.config_blinking_interval, 975);
        assert!(renderer.draw_bold_text_with_light_colors);
        // Out-of-range ratios stop at black on white.
        assert_eq!(renderer.minimum_contrast, 21.0);
        assert_eq!(super::bounded_contrast(f64::NAN), 1.0);
        assert_eq!(super::bounded_contrast(0.0), 1.0);
        assert!(renderer.ignore_selection_fg_color);
        assert!(renderer.custom_mouse_cursor);
    }

    #[test]
    fn context_ownership_fragmented_shell_frame_publishes_identity_and_hints_together() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(96, 10),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        let mut processor = Processor::default();
        let mut content =
            RenderableContent::new(crate::context::renderable::Cursor::default());
        let initial = b"\x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
                        \x1b]1337;SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==\x07\
                        \x1b]1337;SetUserVar=automexia_shell_user=aG9zdA==\x07\
                        \x1b]1337;SetUserVar=automexia_shell_path=aG9zdC1zaGVsbA==\x07\
                        \x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvaG9zdA==\x07\
                        \x1b]1337;SetUserVar=automexia_env_KUBECONFIG=L2ZpeHR1cmUvaG9zdC9rdWJl\x07";
        processor.advance(&mut terminal, initial);
        sync_session_metadata(&mut content, &terminal);
        assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
        let previous_hints = content.shell_environment.clone();
        let pending = b"\x1b]1337;SetUserVar=automexia_env_pending=MQ==\x07\
                        \x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
                        \x1b]1337;SetUserVar=automexia_distro=VWJ1bnR1\x07\
                        \x1b]1337;SetUserVar=automexia_os_version=MjQuMDQ=\x07\
                        \x1b]1337;SetUserVar=automexia_shell_name=YmFzaA==\x07\
                        \x1b]1337;SetUserVar=automexia_shell_user=Z3Vlc3Q=\x07\
                        \x1b]1337;SetUserVar=automexia_shell_path=L2Jpbi9iYXNo\x07\
                        \x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvZ3Vlc3Q=\x07\
                        \x1b]1337;SetUserVar=automexia_env_KUBECONFIG=\x07";
        for byte in pending {
            processor.advance(&mut terminal, std::slice::from_ref(byte));
            sync_session_metadata(&mut content, &terminal);
            assert_eq!(
                content.shell_distro, None,
                "partial frame changed shell identity"
            );
            assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
            assert_eq!(content.shell_user.as_deref(), Some("host"));
            assert_eq!(content.shell_path.as_deref(), Some("host-shell"));
            assert_eq!(content.shell_environment, previous_hints);
        }
        let commit = b"\x1b]1337;SetUserVar=automexia_env_pending=MA==\x07";
        for byte in &commit[..commit.len() - 1] {
            processor.advance(&mut terminal, std::slice::from_ref(byte));
            sync_session_metadata(&mut content, &terminal);
            assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
        }
        processor.advance(&mut terminal, &commit[commit.len() - 1..]);
        sync_session_metadata(&mut content, &terminal);
        assert_eq!(content.shell_distro.as_deref(), Some("Ubuntu"));
        assert_eq!(content.shell_os_version.as_deref(), Some("24.04"));
        assert_eq!(content.shell_name.as_deref(), Some("bash"));
        assert_eq!(content.shell_user.as_deref(), Some("guest"));
        assert_eq!(content.shell_path.as_deref(), Some("/bin/bash"));
        assert_eq!(content.shell_environment["HOME"], "/fixture/guest");
        assert_eq!(content.shell_environment["KUBECONFIG"], "");
        let guest_hints = content.shell_environment.clone();
        let return_to_host = b"\x1b]1337;SetUserVar=automexia_env_pending=MQ==\x07\
                        \x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
                              \x1b]1337;SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==\x07\
                              \x1b]1337;SetUserVar=automexia_shell_user=aG9zdA==\x07\
                              \x1b]1337;SetUserVar=automexia_shell_path=aG9zdC1zaGVsbA==\x07\
                              \x1b]1337;SetUserVar=automexia_distro=\x07\
                              \x1b]1337;SetUserVar=automexia_os_version=\x07\
                              \x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvaG9zdA==\x07\
                              \x1b]1337;SetUserVar=automexia_env_KUBECONFIG=L2ZpeHR1cmUvaG9zdC9rdWJl\x07";
        for byte in return_to_host {
            processor.advance(&mut terminal, std::slice::from_ref(byte));
            sync_session_metadata(&mut content, &terminal);
            assert_eq!(content.shell_distro.as_deref(), Some("Ubuntu"));
            assert_eq!(content.shell_environment, guest_hints);
        }
        processor.advance(&mut terminal, commit);
        sync_session_metadata(&mut content, &terminal);
        assert_eq!(content.shell_distro, None);
        assert_eq!(content.shell_os_version, None);
        assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
        assert_eq!(content.shell_user.as_deref(), Some("host"));
        assert_eq!(content.shell_environment["HOME"], "/fixture/host");
        assert_eq!(terminal.grid.cursor.pos.row.0, 0);
        assert_eq!(terminal.grid.cursor.pos.col.0, 0);
    }

    #[test]
    fn context_ownership_malformed_shell_frame_marker_retains_complete_snapshot() {
        // Literal wire payloads independently encode "invalid", "", and "00".
        for marker in [
            b"\x1b]1337;SetUserVar=automexia_env_pending=aW52YWxpZA==\x07".as_slice(),
            b"\x1b]1337;SetUserVar=automexia_env_pending=\x07".as_slice(),
            b"\x1b]1337;SetUserVar=automexia_env_pending=MDA=\x07".as_slice(),
        ] {
            let mut terminal = Crosswords::new(
                CrosswordsSize::new(96, 10),
                rio_backend::ansi::CursorShape::Block,
                VoidListener {},
                WindowId::from(0),
                0,
                128,
            );
            let mut processor = Processor::default();
            let mut content =
                RenderableContent::new(crate::context::renderable::Cursor::default());
            processor.advance(
                &mut terminal,
                b"\x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
                \x1b]1337;SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==\x07\
                \x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvaG9zdA==\x07",
            );
            sync_session_metadata(&mut content, &terminal);
            assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
            let complete_hints = content.shell_environment.clone();
            processor.advance(&mut terminal, marker);
            for byte in b"\x1b]1337;SetUserVar=automexia_shell_name=YmFzaA==\x07\
                \x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvZ3Vlc3Q=\x07"
            {
                processor.advance(&mut terminal, std::slice::from_ref(byte));
                sync_session_metadata(&mut content, &terminal);
                assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
                assert_eq!(content.shell_environment, complete_hints);
            }
            processor.advance(
                &mut terminal,
                b"\x1b]1337;SetUserVar=automexia_env_pending=MA==\x07",
            );
            sync_session_metadata(&mut content, &terminal);
            assert_eq!(
                content.session_metadata.readiness(),
                session_metadata::MetadataReadiness::Unavailable
            );
            assert_eq!(content.shell_name.as_deref(), Some("PowerShell"));
            assert_eq!(content.shell_environment, complete_hints);
            processor.advance(
                &mut terminal,
                b"\x1b]1337;SetUserVar=automexia_env_pending=MQ==\x07\
                \x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
                \x1b]1337;SetUserVar=automexia_shell_name=YmFzaA==\x07\
                \x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvZ3Vlc3Q=\x07\
                \x1b]1337;SetUserVar=automexia_env_KUBECONFIG=\x07\
                \x1b]1337;SetUserVar=automexia_env_pending=MA==\x07",
            );
            sync_session_metadata(&mut content, &terminal);
            assert_eq!(content.shell_name.as_deref(), Some("bash"));
            assert_eq!(content.shell_environment["HOME"], "/fixture/guest");
        }
    }

    #[test]
    fn context_ownership_legacy_unframed_metadata_and_incomplete_seed_frame() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(96, 10),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        let mut processor = Processor::default();
        let mut content =
            RenderableContent::new(crate::context::renderable::Cursor::default());
        content.seeded_session_metadata = true;
        content.shell_name = Some("seed-shell".to_string());
        processor.advance(
            &mut terminal,
            b"\x1b]1337;SetUserVar=automexia_env_pending=MQ==\x07\
            \x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
            \x1b]1337;SetUserVar=automexia_shell_name=YmFzaA==\x07",
        );
        sync_session_metadata(&mut content, &terminal);
        assert!(content.seeded_session_metadata);
        assert_eq!(content.shell_name.as_deref(), Some("seed-shell"));
        terminal.user_vars.remove("automexia_env_pending");
        sync_session_metadata(&mut content, &terminal);
        assert!(content.seeded_session_metadata);
        assert_eq!(content.shell_name.as_deref(), Some("seed-shell"));
        assert_eq!(
            content.session_metadata.readiness(),
            session_metadata::MetadataReadiness::Unavailable
        );
        // A separate terminal that never observed framing still supports old hooks.
        let mut legacy = Crosswords::new(
            CrosswordsSize::new(96, 10),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        processor.advance(
            &mut legacy,
            b"\x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
            \x1b]1337;SetUserVar=automexia_shell_name=YmFzaA==\x07",
        );
        let mut legacy_content =
            RenderableContent::new(crate::context::renderable::Cursor::default());
        sync_session_metadata(&mut legacy_content, &legacy);
        assert_eq!(legacy_content.shell_name.as_deref(), Some("bash"));
        assert!(legacy_content.shell_integration);
    }

    #[test]
    fn fragmented_location_metadata_updates_vt_hints_without_visible_cells() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(96, 10),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        let mut processor = Processor::default();
        let mut hints = std::collections::BTreeMap::new();
        // Literal wire bytes use an independent base64 oracle. One-byte delivery
        // covers splits inside names, padding and terminators, not just complete OSCs.
        let wire = b"\x1b]1337;SetUserVar=automexia_env_HOME=L2ZpeHR1cmUvaG9tZQ==\x07\
                     \x1b]1337;SetUserVar=automexia_env_KUBECONFIG=L2ZpeHR1cmUvY29uZmln\x07";
        for byte in wire {
            processor.advance(&mut terminal, std::slice::from_ref(byte));
        }
        automexia_devops::sync_location_hints(
            &mut hints,
            |name| terminal.user_vars.get(name).map(String::as_str),
            true,
            Some("bash"),
        );
        assert_eq!(hints["HOME"], "/fixture/home");
        assert_eq!(hints["KUBECONFIG"], "/fixture/config");
        let clear = b"\x1b]1337;SetUserVar=automexia_env_HOME=\x07\
                      \x1b]1337;SetUserVar=automexia_env_KUBECONFIG=\x07";
        processor.advance(&mut terminal, clear);
        automexia_devops::sync_location_hints(
            &mut hints,
            |name| terminal.user_vars.get(name).map(String::as_str),
            true,
            Some("bash"),
        );
        assert!(hints.values().all(String::is_empty));
        assert_eq!(terminal.grid.cursor.pos.row.0, 0);
        assert_eq!(terminal.grid.cursor.pos.col.0, 0);
    }

    #[test]
    fn dim_and_bold_leave_explicit_backgrounds_unchanged() {
        let renderer = Renderer::new(&Config::default());
        let term_colors = TermColors::default();
        let rgb = ColorRgb {
            r: 0x28,
            g: 0x2c,
            b: 0x34,
        };
        let expected: ColorArray = (&rgb).into();

        for flags in [
            StyleFlags::DIM,
            StyleFlags::BOLD,
            StyleFlags::DIM | StyleFlags::BOLD,
        ] {
            assert_eq!(
                renderer.compute_bg_color(
                    &bg_style(AnsiColor::Spec(rgb), flags),
                    &term_colors
                ),
                expected
            );
            assert_eq!(
                renderer.compute_bg_color(
                    &bg_style(AnsiColor::Indexed(1), flags),
                    &term_colors
                ),
                renderer.colors[1]
            );
        }
    }

    #[test]
    fn inverse_preserves_foreground_intensity_rules() {
        let renderer = Renderer::new(&Config {
            draw_bold_text_with_light_colors: true,
            ..Config::default()
        });
        let term_colors = TermColors::default();

        let dimmed = renderer.compute_bg_color(
            &bg_style(AnsiColor::Indexed(1), StyleFlags::DIM | StyleFlags::INVERSE),
            &term_colors,
        );
        assert_eq!(dimmed, renderer.colors[NamedColor::DimBlack as usize + 1]);

        let bold = renderer.compute_bg_color(
            &bg_style(
                AnsiColor::Indexed(1),
                StyleFlags::BOLD | StyleFlags::INVERSE,
            ),
            &term_colors,
        );
        assert_eq!(bold, renderer.colors[9]);
    }

    #[test]
    fn a_kept_prompt_takes_overlays_only_on_its_own_blank_row() {
        let mut rows = vec![Row::<Square>::new(8), Row::<Square>::new(8)];
        rows[1].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        assert_eq!(anchor_row(&rows, 1, true), Some(1));
        rows[1][Column(0)].set_c('>');
        // A managed prompt would borrow the blank row above; this one must not.
        assert_eq!(anchor_row(&rows, 1, false), Some(0));
        assert_eq!(anchor_row(&rows, 1, true), None);
    }

    #[test]
    fn managed_prompt_repaint_recovers_reserved_blank_row() {
        let mut rows = vec![Row::<Square>::new(8), Row::<Square>::new(8)];
        rows[1].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[1][Column(0)].set_c('/');
        assert_eq!(prompt_visual_anchor(&rows, 1), Some(0));
    }

    #[test]
    fn managed_prompt_on_wrapped_path_tail_recovers_row_before_path() {
        let mut rows = vec![
            Row::<Square>::new(8),
            Row::<Square>::new(8),
            Row::<Square>::new(8),
        ];
        rows[1][Column(0)].set_c('/');
        rows[2].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[2][Column(0)].set_c('t');
        assert_eq!(prompt_visual_anchor(&rows, 2), Some(0));
    }

    #[test]
    fn managed_path_at_viewport_top_is_not_used_as_an_overlay_anchor() {
        let mut rows = vec![Row::<Square>::new(8), Row::<Square>::new(8)];
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[0][Column(0)].set_c('C');
        rows[0][Column(1)].set_c(':');
        assert_eq!(prompt_visual_anchor(&rows, 0), None);
    }

    #[test]
    fn blank_and_legacy_prompts_keep_their_semantic_row() {
        let mut managed = vec![Row::<Square>::new(8), Row::<Square>::new(8)];
        managed[1].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        assert_eq!(prompt_visual_anchor(&managed, 1), Some(1));

        managed[1].set_semantic_prompt(SemanticPrompt::Prompt, None);
        managed[1][Column(0)].set_c('$');
        assert_eq!(prompt_visual_anchor(&managed, 1), Some(1));
    }

    #[test]
    fn rotated_context_row_moves_before_wrapped_path_run() {
        let mut rows = vec![
            Row::<Square>::new(8),
            Row::<Square>::new(8),
            Row::<Square>::new(8),
            Row::<Square>::new(8),
        ];
        rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        rows[1][Column(0)].set_c('/');
        rows[2].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[3].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        rows[3][Column(0)].set_c('λ');
        assert_eq!(prompt_visual_anchor(&rows, 2), Some(0));
    }

    #[test]
    fn readline_rotation_recovers_path_without_continuation_metadata() {
        let mut rows = vec![
            Row::<Square>::new(8),
            Row::<Square>::new(8),
            Row::<Square>::new(8),
            Row::<Square>::new(8),
        ];
        rows[1][Column(0)].set_c('/');
        rows[2].set_semantic_prompt(SemanticPrompt::Prompt, Some(9));
        rows[3][Column(0)].set_c('λ');
        assert_eq!(prompt_visual_anchor(&rows, 2), Some(0));
    }

    #[test]
    fn three_row_contract_recovers_an_entirely_missing_osc_anchor() {
        let mut rows = vec![
            Row::<Square>::new(12),
            Row::<Square>::new(12),
            Row::<Square>::new(12),
        ];
        rows[1][Column(0)].set_c('/');
        rows[1][Column(1)].set_c('w');
        rows[2][Column(0)].set_c('λ');
        assert_eq!(synthetic_prompt_visual_anchor(&rows, 2), Some(0));
    }

    #[test]
    fn first_paint_fallback_never_overlays_a_reflowed_path() {
        let mut rows = vec![Row::<Square>::new(12), Row::<Square>::new(12)];
        assert_eq!(first_paint_prompt_visual_anchor(&rows, 1), Some(0));

        rows[0][Column(0)].set_c('C');
        rows[0][Column(1)].set_c(':');
        assert_eq!(first_paint_prompt_visual_anchor(&rows, 1), None);
        assert_eq!(first_paint_prompt_visual_anchor(&rows, 0), None);
    }

    #[test]
    fn command_output_starts_after_the_owned_editable_prompt_row() {
        let mut rows = vec![
            Row::<Square>::new(12),
            Row::<Square>::new(12),
            Row::<Square>::new(12),
            Row::<Square>::new(12),
            Row::<Square>::new(12),
        ];
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        rows[1][Column(0)].set_c('/');
        rows[2].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        rows[2][Column(0)].set_c('λ');
        rows[3][Column(0)].set_c('o');
        rows[4].set_semantic_prompt(SemanticPrompt::Prompt, Some(8));

        assert_eq!(command_output_top(&rows, 0, 4.0, 20.0), Some(64.0));
    }

    #[test]
    fn command_output_starts_after_an_entire_wrapped_managed_prompt() {
        let mut rows = (0..16).map(|_| Row::<Square>::new(12)).collect::<Vec<_>>();
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        for row in &mut rows[1..=12] {
            row.set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        }
        rows[12][Column(0)].set_c('λ');
        rows[13][Column(0)].set_c('o');
        rows[14].set_semantic_prompt(SemanticPrompt::Prompt, Some(8));

        assert_eq!(command_output_top(&rows, 0, 4.0, 20.0), Some(264.0));
    }

    #[test]
    fn managed_output_bounds_stop_at_the_first_unowned_row() {
        let mut rows = (0..5).map(|_| Row::<Square>::new(12)).collect::<Vec<_>>();
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        rows[1][Column(0)].set_c('λ');
        rows[2][Column(0)].set_c('o');
        rows[3].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));

        assert_eq!(command_output_top(&rows, 0, 0.0, 20.0), Some(40.0));
    }

    #[test]
    fn single_row_managed_prompt_starts_output_on_the_following_row() {
        let mut rows = (0..3).map(|_| Row::<Square>::new(12)).collect::<Vec<_>>();
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(17));
        rows[0][Column(0)].set_c('>');
        rows[1][Column(0)].set_c('o');

        assert_eq!(command_output_top(&rows, 0, 4.0, 20.0), Some(24.0));
    }

    #[test]
    fn parser_snapshot_keeps_result_surface_when_output_pushes_owner_above_viewport() {
        const SCREEN_LINES: usize = 8;
        for output_rows in [4usize, 5, 6, 7, 8, 9, 16] {
            let mut terminal = Crosswords::new(
                CrosswordsSize::new(80, SCREEN_LINES),
                rio_backend::ansi::CursorShape::Block,
                VoidListener {},
                WindowId::from(0),
                0,
                1_024,
            );
            let mut processor = Processor::default();
            let mut stream = Vec::new();
            stream.extend_from_slice(
                b"\x1b]133;A;aid=41\x07 \r\n\
                  \x1b]133;P;k=c;aid=41\x07/work\r\n\
                  \x1b]133;P;k=c;aid=41\x07lambda command\x1b]133;B\x07\r\n\
                  \x1b]133;C\x07",
            );
            for index in 0..output_rows {
                stream.extend_from_slice(format!("result-{index}\r\n").as_bytes());
            }
            stream.extend_from_slice(
                b"\x1b]133;D;0\x07\
                  \x1b]133;A;aid=42\x07 \r\n\
                  \x1b]133;P;k=c;aid=42\x07/work\r\n\
                  \x1b]133;P;k=c;aid=42\x07lambda \x1b]133;B\x07",
            );
            processor.advance(&mut terminal, &stream);

            let first_absolute_row = terminal
                .lines_evicted()
                .saturating_add(terminal.history_size() as u64);
            let mut visible_rows = Vec::new();
            let mut styles = Vec::new();
            let mut extras = rustc_hash::FxHashMap::default();
            terminal.snapshot_visible(
                &TerminalDamage::Full,
                terminal.columns(),
                &mut visible_rows,
                &mut styles,
                &mut extras,
            );
            assert!(
                visible_rows
                    .iter()
                    .all(|row| row.semantic_command_result.is_none()),
                "fixture must move the result owner above the {SCREEN_LINES}-row viewport for output_rows={output_rows}"
            );

            let prompt_anchors = visible_rows
                .iter()
                .enumerate()
                .filter_map(|(row_index, row)| {
                    (row.semantic_prompt == SemanticPrompt::Prompt)
                        .then(|| prompt_visual_anchor(&visible_rows, row_index))
                        .flatten()
                        .map(|visual_index| crate::automexia::ui::PromptAnchor {
                            generation: row.semantic_prompt_id,
                            key: first_absolute_row.saturating_add(row_index as u64),
                            x: 4.0,
                            y: visual_index as f32 * 20.0,
                            width: 720.0,
                            height: 20.0,
                        })
                })
                .collect::<Vec<_>>();
            let results = command_result_anchors(
                &visible_rows,
                4.0,
                0.0,
                720.0,
                20.0,
                &prompt_anchors,
                false,
            );

            assert_eq!(results.len(), 1, "output_rows={output_rows}");
            assert_eq!(results[0].generation, Some(41));
            assert_eq!(results[0].output_top, Some(0.0));
            assert!(results[0].separates_next_prompt);
            assert_eq!(results[0].exit_code, Some(0));
            assert!(
                results[0].output_top.is_some_and(|top| top < results[0].y),
                "the visible output tail must retain nonempty paint bounds for output_rows={output_rows}"
            );
        }
    }

    fn snapshot_result_anchors(
        terminal: &mut Crosswords<VoidListener>,
    ) -> Vec<crate::automexia::ui::CommandResultAnchor> {
        let first_absolute_row = terminal
            .lines_evicted()
            .saturating_add(terminal.history_size() as u64)
            .saturating_sub(terminal.display_offset() as u64);
        let mut visible_rows = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        terminal.snapshot_visible(
            &TerminalDamage::Full,
            terminal.columns(),
            &mut visible_rows,
            &mut styles,
            &mut extras,
        );
        let prompt_anchors = visible_rows
            .iter()
            .enumerate()
            .filter_map(|(row_index, row)| {
                (row.semantic_prompt == SemanticPrompt::Prompt)
                    .then(|| prompt_visual_anchor(&visible_rows, row_index))
                    .flatten()
                    .map(|visual_index| crate::automexia::ui::PromptAnchor {
                        generation: row.semantic_prompt_id,
                        key: first_absolute_row.saturating_add(row_index as u64),
                        x: 4.0,
                        y: visual_index as f32 * 20.0,
                        width: 720.0,
                        height: 20.0,
                    })
            })
            .collect::<Vec<_>>();
        command_result_anchors(
            &visible_rows,
            4.0,
            0.0,
            720.0,
            20.0,
            &prompt_anchors,
            false,
        )
    }

    #[test]
    fn resize_then_command_navigation_never_projects_overlapping_result_badges() {
        for policy in [
            rio_backend::crosswords::ResizePolicy::Reflow,
            rio_backend::crosswords::ResizePolicy::Conpty,
        ] {
            assert_resize_navigation_projection(policy);
        }
    }

    fn assert_resize_navigation_projection(
        policy: rio_backend::crosswords::ResizePolicy,
    ) {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(96, 10),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            1_024,
        );
        terminal.set_resize_policy(policy);
        let mut processor = Processor::default();
        let mut stream = Vec::new();
        for command in 1..=6 {
            stream.extend_from_slice(
                format!(
                    "\x1b]133;A;aid={command}\x07 \r\n\
                     \x1b]133;P;k=c;aid={command}\x07/workspaces/example-project\r\n\
                     \x1b]133;P;k=c;aid={command}\x07lambda command-{command}\x1b]133;B\x07\r\n\
                     \x1b]133;C\x07result-{command}-abcdefghijklmnopqrstuvwxyz\r\n\
                     \x1b]133;D;0\x07"
                )
                .as_bytes(),
            );
        }
        stream.extend_from_slice(
            b"\x1b]133;A;aid=7\x07 \r\n\
              \x1b]133;P;k=c;aid=7\x07/workspaces/example-project\r\n\
              \x1b]133;P;k=c;aid=7\x07lambda \x1b]133;B\x07",
        );
        processor.advance(&mut terminal, &stream);

        for (columns, rows) in [(23, 8), (96, 10), (31, 7), (72, 9)] {
            terminal.resize(CrosswordsSize::new(columns, rows));
            for forward in [false, false, true, false, true, true] {
                let _ = terminal.scroll_to_prompt(forward);
                let anchors = snapshot_result_anchors(&mut terminal);
                for pair in anchors.windows(2) {
                    assert_ne!(
                        pair[0].key, pair[1].key,
                        "one result identity must be projected once after {columns}x{rows} reflow"
                    );
                    assert!(
                        !command_result_anchors_share_row(&pair[0], &pair[1]),
                        "result badges overlap after {columns}x{rows} reflow and navigation: {pair:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn shared_prompt_row_belongs_to_the_preceding_output_boundary() {
        let preceding_boundary = crate::automexia::ui::CommandResultAnchor {
            generation: Some(5),
            key: 5,
            x: 4.0,
            y: 120.0,
            width: 720.0,
            height: 20.0,
            output_top: Some(80.0),
            separates_next_prompt: true,
            exit_code: Some(0),
            elapsed_ms: Some(200),
            completed_at: None,
        };
        let next_source = crate::automexia::ui::CommandResultAnchor {
            generation: Some(6),
            key: 6,
            output_top: Some(160.0),
            separates_next_prompt: false,
            elapsed_ms: Some(900),
            ..preceding_boundary
        };

        // This is the exact valid VT state behind the reported overdraw: one
        // prompt row carries the prior result boundary and its own result.
        for mut anchors in [
            vec![preceding_boundary, next_source],
            vec![next_source, preceding_boundary],
        ] {
            normalize_command_result_anchors(&mut anchors);
            assert_eq!(anchors, vec![preceding_boundary]);
        }
    }

    #[test]
    fn repeated_result_identity_keeps_only_its_following_prompt_boundary() {
        let source = crate::automexia::ui::CommandResultAnchor {
            generation: Some(11),
            key: 41,
            x: 4.0,
            y: 20.0,
            width: 720.0,
            height: 20.0,
            output_top: Some(40.0),
            separates_next_prompt: false,
            exit_code: Some(7),
            elapsed_ms: Some(25),
            completed_at: None,
        };
        let boundary = crate::automexia::ui::CommandResultAnchor {
            y: 100.0,
            output_top: Some(40.0),
            separates_next_prompt: true,
            ..source
        };
        let mut anchors = vec![boundary, source, source];

        normalize_command_result_anchors(&mut anchors);

        assert_eq!(anchors, vec![boundary]);
    }

    proptest! {
        #[test]
        fn result_projection_is_order_independent_and_never_overlaps(
            raw in proptest::collection::vec(
                (0u64..48, 0u8..24, any::<bool>(), 0u16..2_000),
                0..192,
            ),
        ) {
            let anchors = raw
                .into_iter()
                .map(|(key, row, boundary, elapsed_ms)| {
                    let y = f32::from(row) * 20.0;
                    crate::automexia::ui::CommandResultAnchor {
                        generation: Some(key),
                        key,
                        x: 4.0,
                        y,
                        width: 720.0,
                        height: 20.0,
                        output_top: Some(if boundary { y - 20.0 } else { y + 20.0 }),
                        separates_next_prompt: boundary,
                        exit_code: Some(0),
                        elapsed_ms: Some(u64::from(elapsed_ms)),
                        completed_at: None,
                    }
                })
                .collect::<Vec<_>>();
            let mut forward = anchors.clone();
            let mut reversed = anchors;
            reversed.reverse();

            normalize_command_result_anchors(&mut forward);
            normalize_command_result_anchors(&mut reversed);

            prop_assert_eq!(&forward, &reversed);
            for (index, left) in forward.iter().enumerate() {
                for right in &forward[index + 1..] {
                    prop_assert_ne!(left.key, right.key);
                    prop_assert!(!command_result_anchors_share_row(left, right));
                }
            }
        }
    }

    #[test]
    fn result_anchors_cover_success_error_single_and_multiline_output() {
        for (exit_code, output_row_count) in [(0, 1usize), (7, 3usize)] {
            let next_prompt_index = 3 + output_row_count;
            let mut rows = (0..=next_prompt_index)
                .map(|_| Row::<Square>::new(12))
                .collect::<Vec<_>>();
            rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
            rows[0].set_semantic_command_result(
                rio_backend::crosswords::grid::row::SemanticCommandResult {
                    id: 10,
                    exit_code: Some(exit_code),
                    elapsed_ms: Some(18),
                    completed_at: None,
                },
            );
            rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
            rows[1][Column(0)].set_c('/');
            rows[2].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
            rows[2][Column(0)].set_c('λ');
            for row in &mut rows[3..next_prompt_index] {
                row[Column(0)].set_c('o');
            }
            rows[next_prompt_index].set_semantic_prompt(SemanticPrompt::Prompt, Some(8));

            let prompts = [
                crate::automexia::ui::PromptAnchor {
                    generation: Some(7),
                    key: 10,
                    x: 4.0,
                    y: 0.0,
                    width: 720.0,
                    height: 20.0,
                },
                crate::automexia::ui::PromptAnchor {
                    generation: Some(8),
                    key: 10 + next_prompt_index as u64,
                    x: 4.0,
                    y: next_prompt_index as f32 * 20.0,
                    width: 720.0,
                    height: 20.0,
                },
            ];

            let results =
                command_result_anchors(&rows, 4.0, 0.0, 720.0, 20.0, &prompts, false);

            assert_eq!(results.len(), 1);
            assert_eq!(results[0].output_top, Some(60.0));
            assert_eq!(results[0].y, next_prompt_index as f32 * 20.0);
            assert_eq!(results[0].exit_code, Some(exit_code));
            assert!(results[0].separates_next_prompt);
        }
    }

    #[test]
    fn visible_source_and_following_boundary_render_one_result_surface() {
        let result = rio_backend::crosswords::grid::row::SemanticCommandResult {
            id: 33,
            exit_code: Some(0),
            elapsed_ms: Some(9),
            completed_at: Some(
                rio_backend::crosswords::grid::row::SemanticCommandTimestamp {
                    unix_ms: 1_777_575_942_000,
                    year: 2026,
                    month: 8,
                    day: 26,
                    hour: 19,
                    minute: 5,
                    second: 42,
                },
            ),
        };
        let mut rows = (0..=3).map(|_| Row::<Square>::new(12)).collect::<Vec<_>>();
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[0].set_semantic_command_result(result);
        rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(7));
        rows[1][Column(0)].set_c('λ');
        rows[2][Column(0)].set_c('o');
        rows[3].set_semantic_prompt(SemanticPrompt::Prompt, Some(8));
        rows[3].set_semantic_command_boundary(
            rio_backend::crosswords::grid::row::SemanticCommandBoundary {
                source_prompt_id: Some(7),
                result,
            },
        );
        let prompts = [
            crate::automexia::ui::PromptAnchor {
                generation: Some(7),
                key: 10,
                x: 4.0,
                y: 0.0,
                width: 720.0,
                height: 20.0,
            },
            crate::automexia::ui::PromptAnchor {
                generation: Some(8),
                key: 13,
                x: 4.0,
                y: 60.0,
                width: 720.0,
                height: 20.0,
            },
        ];

        let results =
            command_result_anchors(&rows, 4.0, 0.0, 720.0, 20.0, &prompts, false);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].key, 33);
        assert_eq!(results[0].generation, Some(7));
        assert_eq!(results[0].output_top, Some(40.0));
        assert_eq!(results[0].y, 60.0);
        assert!(results[0].separates_next_prompt);
        assert_eq!(results[0].completed_at, result.completed_at);
    }
    #[test]
    fn legacy_cmd_result_uses_lambda_and_next_prompt_without_claiming_status() {
        let mut rows = (0..=5).map(|_| Row::<Square>::new(12)).collect::<Vec<_>>();
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, None);
        rows[0].set_semantic_command_result(
            rio_backend::crosswords::grid::row::SemanticCommandResult {
                id: 10,
                exit_code: None,
                elapsed_ms: None,
                completed_at: None,
            },
        );
        rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, None);
        rows[1][Column(0)].set_c('/');
        rows[2].set_semantic_prompt(SemanticPrompt::PromptContinuation, None);
        rows[2][Column(0)].set_c('λ');
        rows[3][Column(0)].set_c('o');
        rows[5].set_semantic_prompt(SemanticPrompt::Prompt, None);
        let prompts = [
            crate::automexia::ui::PromptAnchor {
                generation: None,
                key: 10,
                x: 4.0,
                y: 0.0,
                width: 720.0,
                height: 20.0,
            },
            crate::automexia::ui::PromptAnchor {
                generation: None,
                key: 15,
                x: 4.0,
                y: 100.0,
                width: 720.0,
                height: 20.0,
            },
        ];

        let results =
            command_result_anchors(&rows, 4.0, 0.0, 720.0, 20.0, &prompts, false);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].generation, None);
        assert_eq!(results[0].output_top, Some(60.0));
        assert_eq!(results[0].y, 100.0);
        assert_eq!(results[0].exit_code, None);
        assert_eq!(results[0].elapsed_ms, None);
        assert!(results[0].separates_next_prompt);
    }

    #[test]
    fn stale_completion_on_prompt_continuation_is_not_a_result_owner() {
        let mut rows = (0..=6).map(|_| Row::<Square>::new(12)).collect::<Vec<_>>();
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, None);
        rows[0].set_semantic_command_result(
            rio_backend::crosswords::grid::row::SemanticCommandResult {
                id: 10,
                exit_code: None,
                elapsed_ms: None,
                completed_at: None,
            },
        );
        rows[1].set_semantic_prompt(SemanticPrompt::PromptContinuation, None);
        rows[1][Column(0)].set_c('λ');
        rows[2][Column(0)].set_c('o');
        rows[3].set_semantic_prompt(SemanticPrompt::PromptContinuation, None);
        rows[3].set_semantic_command_result(
            rio_backend::crosswords::grid::row::SemanticCommandResult {
                id: 10,
                exit_code: Some(0),
                elapsed_ms: Some(1),
                completed_at: None,
            },
        );
        rows[4].set_semantic_prompt(SemanticPrompt::PromptContinuation, None);
        rows[4][Column(0)].set_c('λ');
        rows[5][Column(0)].set_c('x');
        rows[6].set_semantic_prompt(SemanticPrompt::Prompt, None);
        let prompts = [
            crate::automexia::ui::PromptAnchor {
                generation: None,
                key: 10,
                x: 4.0,
                y: 0.0,
                width: 720.0,
                height: 20.0,
            },
            crate::automexia::ui::PromptAnchor {
                generation: None,
                key: 16,
                x: 4.0,
                y: 120.0,
                width: 720.0,
                height: 20.0,
            },
        ];

        let results =
            command_result_anchors(&rows, 4.0, 0.0, 720.0, 20.0, &prompts, false);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].key, 10);
        assert_eq!(results[0].exit_code, None);
    }

    #[test]
    fn command_output_bounds_fail_closed_without_an_owned_command_row() {
        let mut rows = vec![Row::<Square>::new(12), Row::<Square>::new(12)];
        rows[0].set_semantic_prompt(SemanticPrompt::Prompt, Some(7));
        rows[1][Column(0)].set_c('u');

        assert_eq!(command_output_top(&rows, 0, 4.0, 20.0), None);
    }

    #[test]
    fn completed_command_result_moves_to_the_following_prompt_boundary() {
        let result = crate::automexia::ui::CommandResultAnchor {
            generation: Some(1),
            key: 2,
            x: 4.0,
            y: 40.0,
            width: 720.0,
            height: 20.0,
            output_top: Some(100.0),
            separates_next_prompt: false,
            exit_code: Some(0),
            elapsed_ms: Some(18),
            completed_at: Some(
                rio_backend::crosswords::grid::row::SemanticCommandTimestamp {
                    unix_ms: 1_777_575_942_000,
                    year: 2026,
                    month: 8,
                    day: 26,
                    hour: 19,
                    minute: 5,
                    second: 42,
                },
            ),
        };
        let prompts = [
            crate::automexia::ui::PromptAnchor {
                generation: Some(1),
                key: 2,
                x: 4.0,
                y: 40.0,
                width: 720.0,
                height: 20.0,
            },
            crate::automexia::ui::PromptAnchor {
                generation: Some(2),
                key: 8,
                x: 8.0,
                y: 160.0,
                width: 704.0,
                height: 24.0,
            },
        ];

        let boundary = command_result_boundary(result, &prompts);

        assert_eq!(boundary.x, 8.0);
        assert_eq!(boundary.y, 160.0);
        assert_eq!(boundary.width, 704.0);
        assert_eq!(boundary.height, 24.0);
        assert!(boundary.separates_next_prompt);
        assert_eq!(boundary.exit_code, Some(0));
        assert_eq!(boundary.elapsed_ms, Some(18));
        assert_eq!(boundary.completed_at, result.completed_at);
    }

    #[test]
    fn last_visible_command_result_keeps_its_truthful_origin() {
        let result = crate::automexia::ui::CommandResultAnchor {
            generation: Some(2),
            key: 8,
            x: 4.0,
            y: 160.0,
            width: 720.0,
            height: 20.0,
            output_top: Some(180.0),
            separates_next_prompt: false,
            exit_code: Some(7),
            elapsed_ms: Some(1_250),
            completed_at: None,
        };
        let prompts = [crate::automexia::ui::PromptAnchor {
            generation: Some(2),
            key: 8,
            x: 4.0,
            y: 160.0,
            width: 720.0,
            height: 20.0,
        }];

        assert_eq!(command_result_boundary(result, &prompts), result);
    }

    #[test]
    fn stable_metadata_reuses_its_existing_allocation() {
        let mut cached = Some(String::with_capacity(64));
        cached.as_mut().unwrap().push_str("PowerShell");
        let pointer = cached.as_ref().unwrap().as_ptr();
        let source = "PowerShell".to_string();

        sync_optional_metadata(&mut cached, Some(&source));

        assert_eq!(cached.as_deref(), Some("PowerShell"));
        assert_eq!(cached.as_ref().unwrap().as_ptr(), pointer);
        sync_optional_metadata(&mut cached, Some(&String::new()));
        assert_eq!(cached, None);
    }
}

#[cfg(test)]
mod opacity_tests {
    use super::*;
    use rio_backend::config::window::WindowBlur;

    #[test]
    fn unsupported_glass_retains_opacity_and_supported_glass_uses_native_tint() {
        let mut config = Config::default();
        config.window.blur = WindowBlur::MacosGlassClear;
        for alpha in [0.0, 0.2, 0.5, 0.8, 1.0] {
            config.window.opacity = alpha;
            for available in [false, true] {
                let expected = if !config.renderer.supports_window_transparency() {
                    1.0
                } else if available {
                    0.0
                } else {
                    alpha
                };
                assert_eq!(window_bg_alpha_with_glass(&config, available), expected);
                assert_eq!(config.window.opacity, alpha);
            }
        }
    }

    #[test]
    fn appearance_initial_clear_does_not_inherit_saved_theme_alpha() {
        let mut config = Config::default();
        for theme_alpha in [0.0, 0.25, 1.0] {
            config.colors.background.1.a = theme_alpha;
            for window_alpha in [0.0, 0.5, 1.0] {
                config.window.opacity = window_alpha;
                let initial = dynamic_background_for(&config, &config.colors);
                assert_eq!(initial.1.a, f64::from(window_bg_alpha(&config)));
            }
        }
    }

    #[test]
    fn appearance_invalid_opacity_falls_back_to_readable_opaque_window() {
        let mut config = Config::default();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.1] {
            config.window.opacity = value;
            assert_eq!(window_bg_alpha_with_glass(&config, false), 1.0);
        }
    }

    #[test]
    fn default_is_opaque_and_cpu_fallback_never_publishes_transparent_pixels() {
        let mut config = Config::default();
        #[cfg(target_os = "macos")]
        let glass_available = rio_window::platform::macos::liquid_glass_available();
        #[cfg(not(target_os = "macos"))]
        let glass_available = false;
        assert_eq!(config.window.opacity, 1.0);
        assert_eq!(window_bg_alpha(&config), 1.0);
        for cpu in [false, true] {
            config.renderer.use_cpu = cpu;
            for alpha in [0.0, 0.2, 0.4, 0.6, 0.8, 1.0] {
                config.window.opacity = alpha;
                for blur in [
                    WindowBlur::Off,
                    WindowBlur::System,
                    WindowBlur::MacosGlassClear,
                ] {
                    config.window.blur = blur;
                    let expected = if !config.renderer.supports_window_transparency() {
                        1.0
                    } else if glass_available && blur.is_glass() {
                        0.0
                    } else {
                        alpha
                    };
                    assert_eq!(window_bg_alpha(&config), expected);
                    let (_, clear, dynamic) =
                        dynamic_background_for(&config, &config.colors);
                    assert_eq!(clear.a as f32, expected);
                    assert_eq!(dynamic, expected < 1.0);
                    assert_eq!(
                        config.window.opacity, alpha,
                        "fallback must preserve the setting"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod cursor_color_tests {
    use super::*;
    use rio_backend::config::colors::Colors;

    const CURSOR: ColorArray = [1.0, 0.4, 0.0, 1.0];
    const VI_CURSOR: ColorArray = [1.0, 1.0, 0.0, 1.0];
    const OSC_12: ColorArray = [0.0, 0.5, 1.0, 1.0];

    fn renderer() -> Renderer {
        Renderer::new(&Config {
            colors: Colors {
                cursor: CURSOR,
                vi_cursor: VI_CURSOR,
                ..Colors::default()
            },
            ..Config::default()
        })
    }

    #[test]
    fn uses_the_cursor_colour_outside_vi_mode() {
        let r = renderer();
        assert_eq!(r.cursor_color(&TermColors::default(), false), CURSOR);
    }

    /// The reported bug: `vi-cursor` was read from the theme and the settings
    /// but the cursor kept the `cursor` colour after entering Vi mode.
    #[test]
    fn uses_the_vi_cursor_colour_in_vi_mode() {
        let r = renderer();
        assert_eq!(r.cursor_color(&TermColors::default(), true), VI_CURSOR);
    }

    #[test]
    fn osc_12_overrides_the_cursor_colour_only_outside_vi_mode() {
        let r = renderer();
        let mut colors = TermColors::default();
        colors[NamedColor::Cursor as usize] = Some(OSC_12);

        assert_eq!(r.cursor_color(&colors, false), OSC_12);
        assert_eq!(r.cursor_color(&colors, true), VI_CURSOR);
    }
}
