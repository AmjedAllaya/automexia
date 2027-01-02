// MIT License
// Copyright 2022-present Raphael Amorim
//
// The functions (including comments) and logic of process_key_event, build_key_sequence, process_mouse_bindings, copy_selection, start_selection, update_selection_scrolling,
// side_by_pos, on_left_click, paste, sgr_mouse_report, mouse_report, normal_mouse_report, scroll,
// were retired from https://github.com/alacritty/alacritty/blob/c39c3c97f1a1213418c3629cc59a1d46e34070e0/alacritty/src/input.rs
// which is licensed under Apache 2.0 license.

mod accessibility;
pub(crate) mod action_surface;
mod close;
mod command_actions;
mod compatibility;
mod connection_hub;
mod context_menu;
mod decision_card;
mod file_link;
mod git_screen;
mod grid_lifecycle;
pub mod hint;
mod ime;
mod link_hover;
mod paste_preview;
mod picture_paste;
mod problem_report;
mod search_keys;
mod settings;
pub(crate) mod suggestions;
mod tab_list;
pub mod touch;
#[cfg(windows)]
mod wsl_setup;

use crate::bindings::kitty_keyboard::build_key_sequence;
use crate::bindings::{
    Action as Act, BindingKey, BindingMode, FontSizeAction, MouseBinding, SearchAction,
    ViAction,
};
use crate::context;
use crate::context::activity::CloseRequest;
use crate::context::renderable::Cursor;
#[cfg(feature = "native-gui-test-hooks")]
use crate::context::renderable::RenderableContent;
use crate::context::{next_rich_text_id, process_open_url, ContextManager};
use crate::crosswords::{
    grid::{Dimensions, Scroll},
    pos::{Column, Pos, Side},
    vi_mode::ViMotion,
    Mode,
};
use crate::hints::HintState;
use crate::layout::ContextDimension;
use crate::mouse::{calculate_mouse_position, Mouse};
use crate::renderer::island::{self, ChromeAction, LocalTabAction, TabStripLayout};
#[cfg(feature = "native-gui-test-hooks")]
use crate::renderer::search::SearchToggle;
use crate::renderer::search::{
    SearchFocusTarget, SearchResultSummary, SearchScope, SearchScopeKind,
};
use crate::renderer::session_footer;
use crate::renderer::tab_sidebar;
use crate::renderer::{utils::padding_top_from_config, Renderer};
use crate::screen::hint::{visible_regex_match_iter, HintMatches};
use crate::selection::{Anchor, Selection, SelectionMotion, SelectionType};
use core::fmt::Debug;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use rio_backend::clipboard::Clipboard;
use rio_backend::clipboard::ClipboardType;
use rio_backend::config::layout::Margin;
use rio_backend::crosswords::pos::{Boundary, Direction, Line};
use rio_backend::crosswords::search::RegexSearch;
use rio_backend::error::{RioError, RioErrorLevel, RioErrorType};
use rio_backend::event::{ClickState, EventProxy, SearchState};
use rio_backend::sugarloaf::{
    layout::RootStyle, Sugarloaf, SugarloafBackend, SugarloafErrors, SugarloafRenderer,
    SugarloafWindow, SugarloafWindowSize,
};
use rio_window::event::ElementState;
use rio_window::event::Modifiers;
use rio_window::event::MouseButton;
#[cfg(target_os = "macos")]
use rio_window::keyboard::ModifiersKeyState;
use rio_window::keyboard::PhysicalKey;
use rio_window::keyboard::{Key, KeyLocation, ModifiersState, NamedKey};
use rio_window::platform::modifier_supplement::KeyEventExtModifierSupplement;
use std::error::Error;
use std::ffi::OsStr;
use touch::TouchPurpose;

/// Maximum number of lines for the blocking search while still typing the search regex.
const MAX_SEARCH_WHILE_TYPING: Option<usize> = Some(1000);

/// Maximum number of search terms stored in the history.
const MAX_SEARCH_HISTORY_SIZE: usize = 255;

/// Bound untrusted terminal-search input before compiling a regex.
const MAX_SEARCH_QUERY_BYTES: usize = 4 * 1024;

fn visible_search_route_order(
    mut routes: Vec<usize>,
    current_route: usize,
) -> Vec<usize> {
    if let Some(index) = routes.iter().position(|route| *route == current_route) {
        routes.rotate_left(index);
    }
    routes
}

fn search_match_wrapped(
    search_match: &rio_backend::crosswords::search::Match,
    origin: Pos,
    direction: Direction,
) -> bool {
    match direction {
        Direction::Right => *search_match.start() < origin,
        Direction::Left => *search_match.end() > origin,
    }
}

fn search_query_accepts_char(current_bytes: usize, character: char) -> bool {
    current_bytes.saturating_add(character.len_utf8()) <= MAX_SEARCH_QUERY_BYTES
}

const MAX_VISIBLE_SEARCH_RESULT_COUNT: usize = 999;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveSearchScopeTransition {
    Refocused,
    Switched(SearchScope),
}

fn transition_active_search_scope(
    state: &mut SearchState,
    current_scope: SearchScope,
    requested_scope: SearchScope,
) -> ActiveSearchScopeTransition {
    if current_scope == requested_scope {
        return ActiveSearchScopeTransition::Refocused;
    }

    state.focused_match = None;
    state.display_offset_delta = 0;
    ActiveSearchScopeTransition::Switched(requested_scope)
}

fn adjacent_preview_index(len: usize, current: Option<usize>, direction: isize) -> usize {
    debug_assert!(len > 0);
    match (current, direction.is_negative()) {
        (Some(0), true) | (None, true) => len - 1,
        (Some(index), true) => index - 1,
        (Some(index), false) => (index + 1) % len,
        (None, false) => 0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SecondaryClickClipboardAction {
    CopySelectionAndClear,
    PasteClipboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointerPaneFocusReason {
    Click,
    Wheel,
    ClipboardClick,
}

impl PointerPaneFocusReason {
    #[inline]
    fn clears_target_selection(self) -> bool {
        matches!(self, Self::Click)
    }
}

fn secondary_click_clipboard_action(
    has_selection: bool,
) -> SecondaryClickClipboardAction {
    if has_selection {
        SecondaryClickClipboardAction::CopySelectionAndClear
    } else {
        SecondaryClickClipboardAction::PasteClipboard
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CompatibilityInspectorKeyAction {
    Consume,
    Close,
    CancelClear,
    RestoreNewest,
    RequestClear,
    ConfirmClear,
}

fn compatibility_inspector_key_action(
    key: &Key,
    state: ElementState,
    modifiers: ModifiersState,
    clear_confirmation: bool,
) -> CompatibilityInspectorKeyAction {
    if state != ElementState::Pressed {
        return CompatibilityInspectorKeyAction::Consume;
    }
    match key {
        Key::Named(NamedKey::Escape) if clear_confirmation => {
            CompatibilityInspectorKeyAction::CancelClear
        }
        Key::Named(NamedKey::Escape) => CompatibilityInspectorKeyAction::Close,
        Key::Named(NamedKey::Enter) if clear_confirmation => {
            CompatibilityInspectorKeyAction::ConfirmClear
        }
        Key::Character(character)
            if !modifiers.intersects(
                ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER,
            ) && character.eq_ignore_ascii_case("r") =>
        {
            CompatibilityInspectorKeyAction::RestoreNewest
        }
        Key::Character(character)
            if !modifiers.intersects(
                ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER,
            ) && character.eq_ignore_ascii_case("c") =>
        {
            if clear_confirmation {
                CompatibilityInspectorKeyAction::ConfirmClear
            } else {
                CompatibilityInspectorKeyAction::RequestClear
            }
        }
        _ => CompatibilityInspectorKeyAction::Consume,
    }
}

fn should_copy_selection_on_ctrl_c(
    key: &Key,
    mods: ModifiersState,
    has_selection: bool,
) -> bool {
    has_selection
        && mods == ModifiersState::CONTROL
        && matches!(key, Key::Character(character) if character.as_str().eq_ignore_ascii_case("c"))
}

fn keyboard_selection_origin(
    selection: Option<&Selection>,
    cursor: Pos,
) -> (Anchor, bool) {
    let selection = selection.filter(|selection| !selection.is_empty());
    (
        selection
            .map(Selection::active_anchor)
            .unwrap_or_else(|| Anchor::new(cursor, Side::Left)),
        selection.is_some(),
    )
}

fn should_clear_selection_before_input(search_active: bool, text: &str) -> bool {
    !search_active && !text.is_empty()
}

#[cfg(any(test, feature = "native-gui-test-hooks"))]
fn decode_native_test_hex(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(2)
        || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}

#[cfg(any(test, feature = "native-gui-test-hooks"))]
fn native_test_text_input(text: &str, win32_input: bool) -> Vec<u8> {
    #[cfg(windows)]
    if win32_input {
        return rio_backend::event::win32_text_input(text);
    }

    let _ = win32_input;
    text.as_bytes().to_vec()
}

#[cfg(any(test, feature = "native-gui-test-hooks"))]
fn native_test_line_input(line: &str, win32_input: bool) -> Vec<u8> {
    let mut bytes = native_test_text_input(line, win32_input);
    #[cfg(windows)]
    if win32_input {
        // Enter uses VK_RETURN / scan 0x1c. Key-up carries no text, matching
        // the normal winit Win32-input path.
        bytes.extend_from_slice(b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_");
        return bytes;
    }
    let _ = win32_input;
    bytes.push(b'\r');
    bytes
}

#[cfg(windows)]
fn build_win32_key_sequence(key: &rio_window::event::KeyEvent) -> Option<Vec<u8>> {
    use rio_window::keyboard::NamedKey::{Alt, Control, Shift, Super};
    use rio_window::platform::windows::KeyEventExtWindows;

    // Modifier state is included losslessly on the actual key record. Avoid
    // forwarding standalone modifier events since an Automexia shortcut may
    // consume the following key and must not leave ConPTY with a stuck Ctrl,
    // Alt, Shift, or Windows key.
    if matches!(key.logical_key, Key::Named(Alt | Control | Shift | Super)) {
        return None;
    }

    let native = key.win32_key_event();
    let unicode = key
        .text_with_all_modifiers()
        .and_then(|text| {
            let mut characters = text.encode_utf16();
            let first = characters.next()?;
            characters.next().is_none().then_some(first)
        })
        .unwrap_or(0);
    let key_down = u8::from(key.state == ElementState::Pressed);
    Some(encode_win32_key_sequence(native, unicode, key_down))
}

#[cfg(windows)]
fn encode_win32_key_sequence(
    native: rio_window::platform::windows::Win32KeyEvent,
    unicode: u16,
    key_down: u8,
) -> Vec<u8> {
    let sequence = format!(
        "\x1b[{};{};{};{};{};1_",
        native.virtual_key,
        native.scan_code & 0xff,
        unicode,
        key_down,
        native.control_key_state,
    );
    sequence.into_bytes()
}

/// Emit a renderer-neutral state snapshot for the opt-in native resize driver.
/// The feature is absent from product builds, so normal rendering performs no
/// filesystem access and exposes no test-only environment surface.
#[cfg(feature = "native-gui-test-hooks")]
fn publish_native_resize_snapshot(
    path: &std::path::Path,
    payload: &[u8],
) -> std::io::Result<()> {
    use std::io::Write;

    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(payload)?;
    staged.flush()?;
    staged
        .persist(path)
        .map(|_| ())
        .map_err(|error| error.error)
}

#[cfg(any(test, feature = "native-gui-test-hooks"))]
const MAX_NATIVE_SNAPSHOT_PATHS: usize = 32;

/// The native driver may request snapshots from more than one window. Keep the
/// last committed generation per bounded target so a slower old render can
/// never replace a newer complete snapshot.
#[cfg(any(test, feature = "native-gui-test-hooks"))]
#[derive(Default)]
struct NativeSnapshotPublicationLedger {
    latest_by_path: std::collections::BTreeMap<std::path::PathBuf, u64>,
}

#[cfg(any(test, feature = "native-gui-test-hooks"))]
impl NativeSnapshotPublicationLedger {
    fn publish_with(
        &mut self,
        path: &std::path::Path,
        generation: u64,
        publish: impl FnOnce() -> std::io::Result<()>,
    ) -> std::io::Result<bool> {
        if generation == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "native snapshot generation must be positive",
            ));
        }
        if self
            .latest_by_path
            .get(path)
            .is_some_and(|latest| generation <= *latest)
        {
            return Ok(false);
        }
        if !self.latest_by_path.contains_key(path)
            && self.latest_by_path.len() >= MAX_NATIVE_SNAPSHOT_PATHS
        {
            return Err(std::io::Error::other(
                "native snapshot target limit reached",
            ));
        }

        publish()?;
        self.latest_by_path.insert(path.to_path_buf(), generation);
        Ok(true)
    }
}

#[cfg(feature = "native-gui-test-hooks")]
fn publish_native_resize_snapshot_generation(
    path: &std::path::Path,
    payload: &[u8],
    generation: u64,
) -> std::io::Result<bool> {
    static LEDGER: std::sync::OnceLock<
        std::sync::Mutex<NativeSnapshotPublicationLedger>,
    > = std::sync::OnceLock::new();
    let mut ledger = LEDGER
        .get_or_init(|| std::sync::Mutex::new(NativeSnapshotPublicationLedger::default()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ledger.publish_with(path, generation, || {
        publish_native_resize_snapshot(path, payload)
    })
}

#[cfg(feature = "native-gui-test-hooks")]
const MAX_PENDING_NATIVE_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;

#[cfg(feature = "native-gui-test-hooks")]
struct PendingNativeResizeSnapshot {
    path: std::path::PathBuf,
    payload: Vec<u8>,
    generation: u64,
}

#[cfg(feature = "native-gui-test-hooks")]
impl PendingNativeResizeSnapshot {
    fn publish(self) -> std::io::Result<bool> {
        publish_native_resize_snapshot_generation(
            &self.path,
            &self.payload,
            self.generation,
        )
    }
}

#[cfg(feature = "native-gui-test-hooks")]
fn native_test_control_checkpoint() -> String {
    std::env::var_os("AUTOMEXIA_NATIVE_TEST_CONTROL")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|control| control.trim().to_string())
        .unwrap_or_default()
}

/// Claim one feature-gated native test command once for the whole process.
/// A per-window checkpoint alone cannot close the race where a new Screen is
/// constructed while the creating window is still processing the same token.
#[cfg(feature = "native-gui-test-hooks")]
fn claim_native_test_control(control: &str) -> bool {
    static LAST_CLAIMED: std::sync::OnceLock<std::sync::Mutex<String>> =
        std::sync::OnceLock::new();
    let mut last = LAST_CLAIMED
        .get_or_init(|| std::sync::Mutex::new(String::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *last == control {
        return false;
    }
    last.clear();
    last.push_str(control);
    true
}

#[cfg(feature = "native-gui-test-hooks")]
struct NativeWindowSnapshot {
    appearance: serde_json::Value,
    chrome: serde_json::Value,
    window_width: f32,
    window_height: f32,
    scale_factor: f32,
    renderer_backend: &'static str,
    first_frame_ui_glyphs: usize,
    renderer_grid_count: usize,
    owned_route_count: usize,
    retired_renderer_grid_count: usize,
    window_tab_count: usize,
    active_window_tab_index: usize,
    grid_width: f32,
    grid_height: f32,
    grid_margin: Margin,
    active_tab_profile: Option<String>,
    window_tab_titles: Vec<String>,
    tab_appearance_open: bool,
    palette_enabled: bool,
    palette_scroll_offset: usize,
    palette_selected_index: usize,
    palette_visible_results: usize,
    palette_total_results: usize,
    palette_accessibility_summary: Option<String>,
    confirm_quit_active: bool,
    #[cfg(windows)]
    wsl_setup: serde_json::Value,
    recovery_active: bool,
    recovery_ready: bool,
    settings: serde_json::Value,
    font_primary: Option<String>,
    connection_hub_active: bool,
    connection_hub_ssh_picker: bool,
    connection_hub_route: Option<&'static str>,
    connection_hub_literal_entry: bool,
    connection_hub_credentials_active: bool,
    connection_hub_credentials_editing: bool,
    connection_hub_credentials_count: usize,
    connection_hub_profiles_active: bool,
    connection_hub_profiles_editing: bool,
    connection_hub_profiles_count: usize,
    connection_hub_pointer_hit: Option<String>,
    connection_hub_last_hit: Option<String>,
    compatibility_inspector_active: bool,
    compatibility_inspector_accessibility_summary: Option<String>,
    compatibility_inspector_clear_confirmation: bool,
    search_active: bool,
    search_scope: Option<&'static str>,
    search_focus: Option<&'static str>,
    search_query_bytes: Option<usize>,
    search_result_status: Option<String>,
    search_live_announcement: Option<String>,
    search_announcement_generation: Option<u64>,
    search_surface: Option<[f32; 4]>,
    command_result_surface: Option<[f32; 4]>,
    command_result_divider: Option<[f32; 4]>,
    command_result_opacity: Option<[f32; 3]>,
    command_result_generation: Option<u64>,
    command_result_key: Option<u64>,
    command_result_exit_code: Option<i32>,
    command_result_completed_at_unix_ms: Option<u64>,
    command_result_label: Option<String>,
    command_result_paints:
        Vec<crate::renderer::command_results::NativeCommandResultPaint>,
    command_result_backgrounds: Vec<([f32; 4], [f32; 4])>,
    prompt_context_paints: Vec<crate::renderer::devops_status::NativePromptContextPaint>,
    command_result_pulse_duration_ms: Option<u64>,
    command_result_pulse_hold_fraction: Option<f32>,
    command_result_pulse_generation: u64,
}

#[cfg(feature = "native-gui-test-hooks")]
fn write_native_resize_snapshot(
    content: &RenderableContent,
    panels: Vec<serde_json::Value>,
    window: NativeWindowSnapshot,
    last_control: &str,
    image_preview: crate::image_preview::NativeImagePreviewState,
    pointer: serde_json::Value,
) -> Option<PendingNativeResizeSnapshot> {
    use rio_backend::crosswords::grid::row::SemanticPrompt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    #[cfg(target_os = "windows")]
    let fullscreen_display_request_active =
        crate::platform::windows::active_fullscreen_display_requests() > 0;
    #[cfg(not(target_os = "windows"))]
    let fullscreen_display_request_active = false;

    let path = std::env::var_os("AUTOMEXIA_RESIZE_SNAPSHOT")?;

    let mut visible_text = String::new();
    let mut visible_row_texts = Vec::with_capacity(content.visible_rows.len());
    let mut prompt_ids = std::collections::BTreeSet::new();
    let mut prompt_starts = 0_usize;
    for row in &content.visible_rows {
        if row.semantic_prompt == SemanticPrompt::Prompt {
            prompt_starts += 1;
        }
        if let Some(id) = row.semantic_prompt_id {
            prompt_ids.insert(id);
        }
        let row_text = row
            .inner
            .iter()
            .map(|square| square.c())
            .collect::<String>();
        let row_text = row_text.trim_end_matches(['\0', ' ']).to_string();
        visible_text.push_str(&row_text);
        visible_row_texts.push(row_text);
    }
    let semantic_rows = content
        .visible_rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            row.semantic_prompt != SemanticPrompt::None
                || row.semantic_command_result.is_some()
                || row.semantic_command_boundary.is_some()
        })
        .map(|(index, row)| {
            let kind = match row.semantic_prompt {
                SemanticPrompt::None => "none",
                SemanticPrompt::Prompt => "prompt",
                SemanticPrompt::PromptContinuation => "continuation",
            };
            serde_json::json!({
                "row": index,
                "kind": kind,
                "generation": row.semantic_prompt_id,
                "result_exit_code": row
                    .semantic_command_result
                    .and_then(|result| result.exit_code),
                "result_elapsed_ms": row
                    .semantic_command_result
                    .and_then(|result| result.elapsed_ms),
                "result_completed_at_unix_ms": row
                    .semantic_command_result
                    .and_then(|result| result.completed_at)
                    .map(|timestamp| timestamp.unix_ms),
                "has_result": row.semantic_command_result.is_some(),
                "input_ready": row.semantic_input.is_some_and(|input| {
                    !input.command_complete && !input.continuation
                }),
                "boundary_source_generation": row
                    .semantic_command_boundary
                    .and_then(|boundary| boundary.source_prompt_id),
                "boundary_result_id": row
                    .semantic_command_boundary
                    .map(|boundary| boundary.result.id),
                "boundary_completed_at_unix_ms": row
                    .semantic_command_boundary
                    .and_then(|boundary| boundary.result.completed_at)
                    .map(|timestamp| timestamp.unix_ms),
            })
        })
        .collect::<Vec<_>>();

    let current_directory = content
        .current_directory
        .as_ref()
        .map(|directory| directory.to_string_lossy().into_owned());
    let full_path_visible = current_directory.as_ref().is_some_and(|directory| {
        let visible = visible_text.replace('\\', "/");
        let directory = directory.replace('\\', "/");
        visible.contains(&directory)
    });
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1;
    let latest_prompt_id = prompt_ids.last().copied();
    let latest_prompt_start_count = latest_prompt_id.map_or(0, |latest| {
        content
            .visible_rows
            .iter()
            .filter(|row| {
                row.semantic_prompt == SemanticPrompt::Prompt
                    && row.semantic_prompt_id == Some(latest)
            })
            .count()
    });
    let active_prompt_gap_rows = latest_prompt_id.and_then(|latest| {
        let prompt_start = content
            .visible_rows
            .iter()
            .position(|row| row.semantic_prompt_id == Some(latest))?;
        let previous_output = (0..prompt_start).rev().find(|index| {
            content.visible_rows[*index].semantic_prompt_id != Some(latest)
                && !visible_row_texts[*index].is_empty()
        })?;
        Some(prompt_start.saturating_sub(previous_output + 1))
    });
    let mut snapshot = serde_json::json!({
        "sequence": sequence,
        "columns": content.columns,
        "rows": content.screen_lines,
        "window_width": window.window_width,
        "window_height": window.window_height,
        "scale_factor": window.scale_factor,
        "window_tab_count": window.window_tab_count,
        "active_window_tab_index": window.active_window_tab_index,
        "grid_width": window.grid_width,
        "grid_height": window.grid_height,
        "grid_margin": {
            "top": window.grid_margin.top,
            "right": window.grid_margin.right,
            "bottom": window.grid_margin.bottom,
            "left": window.grid_margin.left,
        },
        "active_tab_profile": window.active_tab_profile,
        "cursor_column": content.cursor.state.pos.col.0,
        "cursor_row": content.cursor.state.pos.row.0,
        "current_directory": current_directory,
        "full_path_visible": full_path_visible,
        "prompt_active": content.shell_prompt_active,
        "prompt_starts": prompt_starts,
        "prompt_ids": prompt_ids,
        "latest_prompt_id": latest_prompt_id,
        "latest_prompt_start_count": latest_prompt_start_count,
        "active_prompt_gap_rows": active_prompt_gap_rows,
        "last_control": last_control,
        "confirm_quit_active": window.confirm_quit_active,
        "settings": window.settings,
        "fullscreen_display_request_active": fullscreen_display_request_active,
        "image_preview": {
            "visible": image_preview.visible,
            "overlay_present": image_preview.overlay_present,
            "decoded_dimensions": image_preview.decoded_dimensions,
            "pinned": image_preview.pinned,
            "candidate": image_preview.candidate,
            "overlay_rect": image_preview.overlay_rect,
            "pixel_entries": image_preview.pixel_entries,
            "overlay_entries": image_preview.overlay_entries,
            "texture_entries": image_preview.texture_entries,
            "texture_bytes": image_preview.texture_bytes,
            "thumbnail_cache_entries": image_preview.thumbnail_cache_entries,
            "thumbnail_cache_bytes": image_preview.thumbnail_cache_bytes,
            "queued_requests": image_preview.queued_requests,
            "completion_pending": image_preview.completion_pending,
        },
        "pointer": pointer,
        "panel_count": panels.len(),
        "panels": panels,
    });
    snapshot["chrome"] = window.chrome;
    #[cfg(windows)]
    {
        snapshot["wsl_setup"] = window.wsl_setup;
    }
    snapshot["font_primary"] = serde_json::json!(window.font_primary);
    snapshot["recovery_active"] = serde_json::json!(window.recovery_active);
    snapshot["recovery_ready"] = serde_json::json!(window.recovery_ready);
    snapshot["window_tab_titles"] = serde_json::json!(window.window_tab_titles);
    snapshot["tab_appearance_open"] = serde_json::json!(window.tab_appearance_open);
    snapshot["semantic_rows"] = serde_json::json!(semantic_rows);
    snapshot["appearance"] = window.appearance;
    snapshot["renderer_backend"] = serde_json::json!(window.renderer_backend);
    snapshot["first_frame_ui_glyphs"] = serde_json::json!(window.first_frame_ui_glyphs);
    snapshot["renderer_grid_count"] = serde_json::json!(window.renderer_grid_count);
    snapshot["owned_route_count"] = serde_json::json!(window.owned_route_count);
    snapshot["retired_renderer_grid_count"] =
        serde_json::json!(window.retired_renderer_grid_count);
    snapshot["display_offset"] = serde_json::json!(content.display_offset);
    snapshot["palette_enabled"] = serde_json::json!(window.palette_enabled);
    snapshot["connection_hub_active"] = serde_json::json!(window.connection_hub_active);
    snapshot["connection_hub_ssh_picker"] =
        serde_json::json!(window.connection_hub_ssh_picker);
    snapshot["connection_hub_route"] = serde_json::json!(window.connection_hub_route);
    snapshot["connection_hub_literal_entry"] =
        serde_json::json!(window.connection_hub_literal_entry);
    snapshot["connection_hub_credentials_active"] =
        serde_json::json!(window.connection_hub_credentials_active);
    snapshot["connection_hub_credentials_editing"] =
        serde_json::json!(window.connection_hub_credentials_editing);
    snapshot["connection_hub_credentials_count"] =
        serde_json::json!(window.connection_hub_credentials_count);
    snapshot["connection_hub_profiles_active"] =
        serde_json::json!(window.connection_hub_profiles_active);
    snapshot["connection_hub_profiles_editing"] =
        serde_json::json!(window.connection_hub_profiles_editing);
    snapshot["connection_hub_profiles_count"] =
        serde_json::json!(window.connection_hub_profiles_count);
    snapshot["connection_hub_pointer_hit"] =
        serde_json::json!(window.connection_hub_pointer_hit);
    snapshot["connection_hub_last_hit"] =
        serde_json::json!(window.connection_hub_last_hit);
    snapshot["palette_scroll_offset"] = serde_json::json!(window.palette_scroll_offset);
    snapshot["palette_selected_index"] = serde_json::json!(window.palette_selected_index);
    snapshot["palette_visible_results"] =
        serde_json::json!(window.palette_visible_results);
    snapshot["palette_total_results"] = serde_json::json!(window.palette_total_results);
    snapshot["palette_accessibility_summary"] =
        serde_json::json!(window.palette_accessibility_summary);
    snapshot["compatibility_inspector_active"] =
        serde_json::json!(window.compatibility_inspector_active);
    snapshot["compatibility_inspector_accessibility_summary"] =
        serde_json::json!(window.compatibility_inspector_accessibility_summary);
    snapshot["compatibility_inspector_clear_confirmation"] =
        serde_json::json!(window.compatibility_inspector_clear_confirmation);
    snapshot["search_active"] = serde_json::json!(window.search_active);
    snapshot["search_scope"] = serde_json::json!(window.search_scope);
    snapshot["search_focus"] = serde_json::json!(window.search_focus);
    snapshot["search_query_bytes"] = serde_json::json!(window.search_query_bytes);
    snapshot["search_result_status"] = serde_json::json!(window.search_result_status);
    snapshot["search_live_announcement"] =
        serde_json::json!(window.search_live_announcement);
    snapshot["search_announcement_generation"] =
        serde_json::json!(window.search_announcement_generation);
    snapshot["search_surface"] = serde_json::json!(window.search_surface);
    snapshot["command_result_surface"] = serde_json::json!(window.command_result_surface);
    snapshot["command_result_divider"] = serde_json::json!(window.command_result_divider);
    snapshot["command_result_opacity"] = serde_json::json!(window.command_result_opacity);
    snapshot["command_result_generation"] =
        serde_json::json!(window.command_result_generation);
    snapshot["command_result_key"] = serde_json::json!(window.command_result_key);
    snapshot["command_result_exit_code"] =
        serde_json::json!(window.command_result_exit_code);
    snapshot["command_result_completed_at_unix_ms"] =
        serde_json::json!(window.command_result_completed_at_unix_ms);
    snapshot["command_result_label"] = serde_json::json!(window.command_result_label);
    snapshot["command_result_paints"] = serde_json::json!(window.command_result_paints);
    snapshot["command_result_backgrounds"] =
        serde_json::json!(window.command_result_backgrounds);
    snapshot["inline_table_count"] =
        serde_json::json!(content.inline_tables.surfaces.len());
    snapshot["prompt_context_paints"] = serde_json::json!(window.prompt_context_paints);
    snapshot["command_result_pulse_duration_ms"] =
        serde_json::json!(window.command_result_pulse_duration_ms);
    snapshot["command_result_pulse_hold_fraction"] =
        serde_json::json!(window.command_result_pulse_hold_fraction);
    snapshot["command_result_pulse_generation"] =
        serde_json::json!(window.command_result_pulse_generation);
    #[cfg(feature = "visual-test-hooks")]
    {
        snapshot["visual_test_fixture"] =
            serde_json::json!(crate::automexia::visual_test_hooks::fixture_active()
                .then_some(crate::automexia::visual_test_hooks::FIXTURE_ID));
        snapshot["visual_test_clock"] =
            serde_json::json!(crate::automexia::visual_test_hooks::frozen_clock_label());
        snapshot["visual_test_animations_enabled"] =
            serde_json::json!(crate::automexia::visual_test_hooks::animations_enabled());
    }

    let payload = snapshot.to_string().into_bytes();
    if payload.len() > MAX_PENDING_NATIVE_SNAPSHOT_BYTES {
        tracing::warn!(
            payload_bytes = payload.len(),
            "native resize snapshot exceeded its pending publication bound"
        );
        return None;
    }
    Some(PendingNativeResizeSnapshot {
        path: path.into(),
        payload,
        generation: sequence,
    })
}

/// Reusable buffers for the hottest row-emission path. Keeping these on the
/// screen avoids allocating foreground/background vectors after every command,
/// shortcut, cursor animation, or split redraw. Their capacity grows to the
/// widest observed panel and is then reused for the lifetime of the window.
#[derive(Default)]
struct RowRenderScratch {
    backgrounds: Vec<rio_backend::sugarloaf::grid::CellBg>,
    foregrounds: Vec<rio_backend::sugarloaf::grid::CellText>,
    hints: Vec<crate::grid_emit::RowHint>,
}

impl RowRenderScratch {
    fn reserve_columns(&mut self, columns: usize) {
        if self.backgrounds.capacity() < columns {
            self.backgrounds
                .reserve(columns.saturating_sub(self.backgrounds.len()));
        }
        if self.foregrounds.capacity() < columns {
            self.foregrounds
                .reserve(columns.saturating_sub(self.foregrounds.len()));
        }
    }
}

#[cfg(windows)]
#[derive(Default)]
struct ConsumedWin32KeyReleases(rustc_hash::FxHashSet<PhysicalKey>);

#[cfg(windows)]
impl ConsumedWin32KeyReleases {
    fn record_press(&mut self, key: PhysicalKey) {
        self.0.insert(key);
    }

    fn take_release(&mut self, key: &PhysicalKey) -> bool {
        self.0.remove(key)
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

fn consume_menu_back_repeat(
    held: &mut Option<PhysicalKey>,
    key: PhysicalKey,
    repeat: bool,
) -> bool {
    if *held != Some(key) {
        return false;
    }
    if repeat {
        return true;
    }
    // A release (or a fresh press after a missed release/focus change) ends
    // ownership. A changed menu/editor does not make a held Back into text.
    *held = None;
    false
}

pub(crate) struct ScreenServices {
    pub(crate) workers: crate::performer::PtyWorkerRegistry,
    pub(crate) action_surface: action_surface::Controller,
    pub(crate) suggestions: crate::automexia::suggestions::SuggestionService,
    pub(crate) connection_hub: crate::automexia::connections::ConnectionHubController,
    pub(crate) external_tool_runner:
        crate::context::external_tool_runner::ExternalToolRunner,
}

/// Remote terminal paths never become local file/protocol authority. Ordinary
/// web and mail links retain their explicit click behavior without filesystem IO.
fn remote_hint_can_open(text: &str) -> bool {
    url::Url::parse(text)
        .is_ok_and(|url| matches!(url.scheme(), "https" | "http" | "mailto"))
}

/// The logical and physical spellings of a key press, as bindings store them.
/// Kept separate so explicit scancodes retain ownership.
fn binding_keys(
    key: &rio_window::event::KeyEvent,
    mods: ModifiersState,
) -> (BindingKey, BindingKey) {
    let logical_key = if cfg!(windows) && mods.control_key() && mods.alt_key() {
        // Windows may expose Ctrl+Alt as AltGr and mangle the logical
        // key into an unidentified/composed value. Normalize before
        // character classification so explicit Ctrl+Alt remains reachable.
        match key.key_without_modifiers() {
            Key::Character(character) => Key::Character(character.to_lowercase().into()),
            key => key,
        }
    } else if let Key::Character(ch) = key.logical_key.as_ref() {
        // Modified character bindings use the uncomposed spelling; ordinary
        // characters retain the layout's logical value, case-insensitively.
        if mods.shift_key() || mods.alt_key() {
            key.key_without_modifiers()
        } else {
            Key::Character(ch.to_lowercase().into())
        }
    } else {
        key.logical_key.clone()
    };
    (
        BindingKey::Keycode {
            key: logical_key,
            location: key.location,
        },
        BindingKey::Scancode(key.physical_key),
    )
}

pub struct Screen<'screen> {
    #[cfg(feature = "application-benchmarks")]
    benchmark_window: rio_window::window::WindowId,
    bindings: crate::bindings::KeyBindings,
    binding_registry: Option<crate::bindings::registry::RegistrySnapshot>,
    binding_states:
        rustc_hash::FxHashMap<usize, automexia_keybindings::SurfaceBindingState>,
    last_compatibility_bindings:
        rustc_hash::FxHashMap<usize, (String, automexia_keybindings::BindingOrigin)>,
    mouse_bindings: Vec<MouseBinding>,
    pub modifiers: Modifiers,
    #[cfg(windows)]
    consumed_win32_key_releases: ConsumedWin32KeyReleases,
    pub mouse: Mouse,
    pub touchpurpose: TouchPurpose,
    pub search_state: SearchState,
    search_scope: SearchScope,
    search_results: SearchResultSummary,
    pub hint_state: HintState,
    hint_route: Option<usize>,
    image_preview: crate::image_preview::ImagePreview,
    link_hover: link_hover::LinkHover,
    pub(crate) table_view: crate::table_view::TableView,
    pub(crate) settings_view: crate::settings_view::SettingsView,
    /// The color preview this window shows, and whether a saved choice sets
    /// that color.
    pub(crate) color_preview: Option<(crate::settings_view::ColorPreview, bool)>,
    /// The cell a color pick waits to read from the next drawn frame.
    pub(crate) pending_cell_pick: Option<crate::layout::CellPick>,
    paste_preview: Option<paste_preview::PastePreview>,
    /// The clipboard picture being saved, and the pane that asked for it.
    picture_paste: Option<picture_paste::PendingPicturePaste>,
    /// Set while a performable binding runs where only the worker can tell
    /// whether the clipboard holds a picture. Its key is passed on when there
    /// is no text, so no picture may arrive later as well.
    paste_text_only: bool,
    #[cfg(windows)]
    wsl_setup: Option<wsl_setup::WslSetupPopup>,
    profile_base_config: rio_backend::config::Config,
    profile_theme_route: Option<usize>,
    /// Where background work sends a warning for this window.
    report_target: (EventProxy, rio_window::window::WindowId),
    /// Which window system shows this window, named in a problem report.
    window_system: RawDisplayHandle,
    /// The scheme last reported to programs, so a palette change that keeps it
    /// (dark to another dark) sends nothing.
    reported_color_scheme: rio_backend::ansi::color_scheme::ColorScheme,
    overlay_key_releases: Vec<PhysicalKey>,
    overlay_back_key: Option<PhysicalKey>,
    action_surface: action_surface::Controller,
    suggestions: crate::automexia::suggestions::SuggestionUiController,
    connection_hub: crate::automexia::connections::ConnectionHubController,
    external_tool_runner: crate::context::external_tool_runner::ExternalToolRunner,
    connection_hub_review_request: Option<u64>,
    /// A close that waits for the answer to "still running".
    pending_close: Option<close::PendingClose>,
    window_close_agreed: bool,
    export_manager: crate::automexia::export::ExportManager,
    pub renderer: Renderer,
    pub sugarloaf: Sugarloaf<'screen>,
    pub context_manager: context::ContextManager<EventProxy>,
    last_ime_cursor_pos: Option<(f32, f32)>,
    composition_owner: crate::ime::CompositionOwner,
    composition_caret: Option<(f32, f32, f32)>,
    hints_config: Vec<std::rc::Rc<rio_backend::config::hints::Hint>>,
    pub resize_state: Option<crate::layout::ResizeState>,
    #[cfg(target_os = "macos")]
    pub allow_manual_dragging: bool,
    /// True when Automexia owns the non-client title bar and window controls.
    pub custom_chrome: bool,
    last_chrome_press: Option<ChromePress>,
    last_close_press: Option<(std::time::Instant, f32)>,
    pub grids: rustc_hash::FxHashMap<usize, rio_backend::sugarloaf::grid::GridRenderer>,
    pub grid_rasterizer: crate::grid_emit::GridGlyphRasterizer,
    row_render_scratch: RowRenderScratch,
    #[cfg(feature = "native-gui-test-hooks")]
    native_test_last_control: String,
    #[cfg(feature = "native-gui-test-hooks")]
    pending_native_snapshot: Option<PendingNativeResizeSnapshot>,
    #[cfg(feature = "native-gui-test-hooks")]
    native_test_present_after_control: bool,
    /// UI label glyphs queued by this window's first frame.
    #[cfg(feature = "native-gui-test-hooks")]
    native_first_frame_ui_glyphs: Option<usize>,
}

pub struct ChromePress {
    window_origin: Option<rio_window::dpi::PhysicalPosition<i32>>,
    at: std::time::Instant,
}

impl ChromePress {
    fn validates_double_click(
        &self,
        window_origin: Option<rio_window::dpi::PhysicalPosition<i32>>,
    ) -> bool {
        self.at.elapsed() <= crate::constants::MULTI_CLICK_THRESHOLD
            && self.window_origin == window_origin
    }
}

pub struct ScreenWindowProperties {
    pub size: rio_window::dpi::PhysicalSize<u32>,
    pub scale: f64,
    pub raw_window_handle: RawWindowHandle,
    pub raw_display_handle: RawDisplayHandle,
    pub window_id: rio_window::window::WindowId,
}

#[inline]
fn window_should_be_opaque(config: &rio_backend::config::Config) -> bool {
    crate::renderer::window_bg_alpha(config) >= 1.0
}

fn renderer_backend(config: &rio_backend::config::Config) -> SugarloafBackend {
    config.renderer.sugarloaf_backend()
}

#[cfg(all(test, windows))]
#[test]
fn default_windows_renderer_uses_compiled_gpu_support_without_opt_in_feature() {
    let mut config = rio_backend::config::Config::default();
    assert!(matches!(
        renderer_backend(&config),
        SugarloafBackend::Wgpu(_)
    ));
    config.renderer.use_cpu = true;
    assert!(matches!(renderer_backend(&config), SugarloafBackend::Cpu));
}

impl Screen<'_> {
    pub fn new<'screen>(
        window_properties: ScreenWindowProperties,
        config: &rio_backend::config::Config,
        event_proxy: EventProxy,
        font_library: &rio_backend::sugarloaf::font::FontLibrary,
        open_url: Option<String>,
        services: ScreenServices,
    ) -> Result<Screen<'screen>, Box<dyn Error>> {
        let environment = context::launch::environment_overrides(&config.env_vars)?;
        let size = window_properties.size;
        let scale = window_properties.scale;
        let raw_window_handle = window_properties.raw_window_handle;
        let raw_display_handle = window_properties.raw_display_handle;
        let ScreenServices {
            workers,
            action_surface,
            suggestions,
            connection_hub,
            external_tool_runner,
        } = services;
        let window_id = window_properties.window_id;

        let padding_y_top = padding_top_from_config(
            &config.navigation,
            config.presentation.interface.header,
            config.margin.top,
            config.window.macos_use_unified_titlebar,
            size.width as f32,
            size.height as f32,
            scale as f32,
        );

        let padding_y_bottom = config.margin.bottom;
        let sugarloaf_layout =
            RootStyle::new(scale as f32, config.fonts.size, config.line_height);

        let mut sugarloaf_errors: Option<SugarloafErrors> = None;

        let sugarloaf_window = SugarloafWindow {
            handle: raw_window_handle,
            display: raw_display_handle,
            scale: scale as f32,
            size: SugarloafWindowSize {
                width: size.width as f32,
                height: size.height as f32,
            },
        };

        let backend = renderer_backend(config);

        let sugarloaf_renderer = SugarloafRenderer {
            backend,
            font_features: config.fonts.features.clone(),
            colorspace: config.window.colorspace.to_sugarloaf_colorspace(),
        };

        let mut sugarloaf: Sugarloaf = match Sugarloaf::new(
            sugarloaf_window,
            sugarloaf_renderer,
            font_library,
            sugarloaf_layout,
        ) {
            Ok(instance) => instance,
            Err(instance_with_errors) => {
                sugarloaf_errors = Some(instance_with_errors.errors);
                instance_with_errors.instance
            }
        };

        #[cfg(any(feature = "wgpu", windows, target_arch = "wasm32"))]
        sugarloaf.update_filters(config.renderer.filters.as_slice());

        let mut renderer = Renderer::new(config);
        let reported_color_scheme = renderer.color_scheme();

        let bindings = crate::bindings::default_key_bindings(config);
        let binding_registry = crate::bindings::registry::build(config)?;
        let legacy_unbinds = binding_registry
            .as_ref()
            .map_or_else(Vec::new, |snapshot| snapshot.legacy_unbind_labels());
        renderer.command_palette.set_binding_registry(
            binding_registry
                .as_ref()
                .map(|snapshot| snapshot.registry.as_ref()),
            config.keyboard.binding_profile,
            &legacy_unbinds,
        );
        renderer
            .command_palette
            .set_effective_bindings(&bindings, binding_registry.as_ref());

        let is_native = config.navigation.is_native();

        let (shell, working_dir) = process_open_url(
            config.shell.to_owned(),
            config.working_dir.to_owned(),
            config.editor.to_owned(),
            open_url.as_deref(),
        );

        let context_manager_config = context::ContextManagerConfig {
            defer_initial_pty: config.defer_initial_pty,
            workers,
            #[cfg(test)]
            dead_pty: false,
            cwd: config.navigation.current_working_directory,
            shell,
            environment,
            profile_identity: config
                .named_profile_identity
                .clone()
                .or_else(|| config.shell.program.clone()),
            working_dir,
            spawn_performer: true,
            #[cfg(not(target_os = "windows"))]
            use_fork: config.use_fork,
            is_native,
            // When navigation does not contain any color rule
            // does not make sense fetch for foreground process names/path
            should_update_title_extra: !config.navigation.color_automation.is_empty(),
            split_color: config.colors.split,
            split_active_color: config.colors.split_active,
            panel: config.panel,
            footer_appearance: config.presentation.interface.footer,
            title: config.title.clone(),
            keyboard: config.keyboard.clone(),
            scrollback_history_limit: config.scrollback_history_limit,
            program_clipboard_write: config.program_clipboard_write,
            keep_shell_prompt: config.keep_shell_prompt,
        };
        crate::automexia::builtins::agent_workspace::publish_settings(config);

        let rich_text_id = next_rich_text_id();
        let margin_left = config.margin.left
            + tab_sidebar::width_for(&config.navigation, size.width as f32, scale as f32);
        let margin = Margin::new(
            padding_y_top,
            config.margin.right,
            padding_y_bottom,
            margin_left,
        );
        let scaled_margin = Margin::new(
            padding_y_top * scale as f32,
            config.margin.right * scale as f32,
            padding_y_bottom * scale as f32,
            margin_left * scale as f32,
        );
        let (text_dimensions, cell_metrics) = sugarloaf.compute_cell_metrics(
            config.fonts.size,
            config.line_height,
            scale as f32,
        );
        let context_dimension = ContextDimension::build(
            size.width as f32,
            size.height as f32,
            text_dimensions,
            cell_metrics,
            config.line_height,
            config.fonts.size,
            margin,
        );

        let cursor = Cursor::from_cursor_config(&config.cursor);

        let report_target = (event_proxy.clone(), window_id);
        let context_manager = context::ContextManager::start(
            // config.cursor.blinking
            (&cursor, config.cursor.blinking),
            event_proxy,
            window_id.into(),
            0,
            rich_text_id,
            context_manager_config,
            context_dimension,
            scaled_margin,
            sugarloaf_errors,
        )?;

        sugarloaf.set_window_opaque(window_should_be_opaque(config));
        sugarloaf.set_background_color(Some(renderer.dynamic_background.1));

        if let Some(image) = &config.window.background_image {
            if let Err(message) = sugarloaf.set_background_image(image) {
                renderer.assistant.set_error(RioError {
                    level: RioErrorLevel::Warning,
                    report: RioErrorType::BackgroundImageLoadFailure(message),
                });
            }
        } else {
            sugarloaf.clear_background_image();
        }

        Ok(Screen {
            #[cfg(feature = "application-benchmarks")]
            benchmark_window: window_id,
            search_state: SearchState::default(),
            search_scope: SearchScope::Pane { route_id: 0 },
            search_results: SearchResultSummary::EmptyQuery,
            hint_state: HintState::new(config.hints.alphabet.clone()),
            hint_route: None,
            image_preview: crate::image_preview::ImagePreview::default(),
            link_hover: link_hover::LinkHover::default(),
            table_view: crate::table_view::TableView::default(),
            settings_view: crate::settings_view::SettingsView::default(),
            color_preview: None,
            pending_cell_pick: None,
            paste_preview: None,
            picture_paste: None,
            paste_text_only: false,
            #[cfg(windows)]
            wsl_setup: None,
            profile_base_config: config.clone(),
            profile_theme_route: None,
            report_target,
            window_system: raw_display_handle,
            reported_color_scheme,
            overlay_key_releases: Vec::new(),
            overlay_back_key: None,
            pending_close: None,
            window_close_agreed: false,
            action_surface,
            suggestions: crate::automexia::suggestions::SuggestionUiController::new(
                suggestions,
            ),
            connection_hub,
            external_tool_runner,
            connection_hub_review_request: None,
            export_manager: crate::automexia::export::ExportManager::new(),
            hints_config: config
                .hints
                .rules
                .iter()
                .map(|h| std::rc::Rc::new(h.clone()))
                .collect(),
            mouse_bindings: crate::bindings::default_mouse_bindings(),
            modifiers: Modifiers::default(),
            #[cfg(windows)]
            consumed_win32_key_releases: ConsumedWin32KeyReleases::default(),
            context_manager,
            sugarloaf,
            mouse: Mouse::new(config.scroll.multiplier, config.scroll.divider),
            touchpurpose: TouchPurpose::default(),
            renderer,
            bindings,
            binding_registry,
            binding_states: rustc_hash::FxHashMap::default(),
            last_compatibility_bindings: rustc_hash::FxHashMap::default(),
            last_ime_cursor_pos: None,
            composition_owner: crate::ime::CompositionOwner::default(),
            composition_caret: None,
            resize_state: None,
            #[cfg(target_os = "macos")]
            allow_manual_dragging: config.navigation.is_enabled(),
            custom_chrome: config.window.decorations.uses_custom_controls(),
            last_chrome_press: None,
            last_close_press: None,
            grids: rustc_hash::FxHashMap::default(),
            grid_rasterizer: crate::grid_emit::GridGlyphRasterizer::new(),
            row_render_scratch: RowRenderScratch::default(),
            #[cfg(feature = "native-gui-test-hooks")]
            native_test_last_control: native_test_control_checkpoint(),
            #[cfg(feature = "native-gui-test-hooks")]
            pending_native_snapshot: None,
            #[cfg(feature = "native-gui-test-hooks")]
            native_test_present_after_control: false,
            #[cfg(feature = "native-gui-test-hooks")]
            native_first_frame_ui_glyphs: None,
        })
    }

    #[inline]
    pub fn ensure_grid(&mut self, route_id: usize, cols: u32, rows: u32) {
        use std::collections::hash_map::Entry;
        match self.grids.entry(route_id) {
            Entry::Occupied(mut e) => e.get_mut().resize(cols, rows),
            Entry::Vacant(e) => {
                e.insert(rio_backend::sugarloaf::grid::GridRenderer::new(
                    &self.sugarloaf.ctx,
                    cols,
                    rows,
                ));
            }
        }
    }

    #[inline]
    pub fn ctx(&self) -> &ContextManager<EventProxy> {
        &self.context_manager
    }

    #[inline]
    pub fn ctx_mut(&mut self) -> &mut ContextManager<EventProxy> {
        &mut self.context_manager
    }

    #[inline]
    pub fn mark_dirty(&mut self) {
        self.context_manager
            .current_mut()
            .renderable_content
            .pending_update
            .set_dirty();
    }

    #[inline]
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    #[inline]
    fn image_preview_pointer_allowed(&self) -> bool {
        // Applications using terminal mouse reporting keep ownership. Shift is
        // the established terminal override for selecting/interacting with
        // host UI without leaking half a mouse event to the child process.
        self.modifiers.state().shift_key() || !self.mouse_mode()
    }

    fn image_preview_candidate_at_pointer(
        &self,
    ) -> Option<crate::image_preview::PreviewCandidate> {
        if !self.mouse.inside_text_area {
            return None;
        }

        let point = self.mouse_position(self.display_offset());
        let current = self.context_manager.current();
        if current.terminal.lock().integration_scope_active() {
            return None;
        }
        let mut cwd = current
            .renderable_content
            .current_directory
            .clone()
            .or_else(|| {
                current
                    .launch_descriptor
                    .starting_directory()
                    .map(Into::into)
            });
        let wsl_distro = current.renderable_content.shell_distro.clone().or_else(|| {
            current
                .launch_descriptor
                .wsl_distro()
                .map(ToOwned::to_owned)
        });
        let hinted = current
            .renderable_content
            .highlighted_hint
            .as_ref()
            .map(|hint| hint.text.clone());
        let terminal = current.terminal.lock();
        cwd = cwd.or_else(|| terminal.current_directory.clone());
        if point.row >= terminal.grid.total_lines() as i32
            || point.col.0 >= terminal.grid.columns()
        {
            return None;
        }

        let mut line = String::with_capacity(terminal.grid.columns());
        let mut hovered_character = 0usize;
        let mut character_index = 0usize;
        for column in 0..terminal.grid.columns() {
            if column == point.col.0 {
                hovered_character = character_index;
            }
            let character = terminal.grid[point.row]
                [rio_backend::crosswords::pos::Column(column)]
            .c();
            if character != '\0' {
                line.push(character);
                character_index += 1;
            }
        }
        drop(terminal);

        let text = hinted
            .filter(|text| crate::image_preview::has_supported_extension(text))
            .or_else(|| {
                crate::image_preview::path_token_at_line(&line, hovered_character)
            })?;
        crate::image_preview::PreviewCandidate::new(text, cwd, wsl_distro)
    }

    /// Refresh plain-hover quick look without touching the filesystem on the
    /// UI thread. Returns true when the overlay lifecycle changed.
    pub fn update_image_preview_hover(&mut self) -> bool {
        let candidate = if self.image_preview_pointer_allowed() {
            self.image_preview_candidate_at_pointer()
        } else {
            None
        };
        let route_id = self.context_manager.current().route_id;
        let changed = self.image_preview.arm_hover(
            candidate,
            route_id,
            crate::image_preview::PreviewAnchor {
                x: self.mouse.x as f32,
                y: self.mouse.y as f32,
            },
            &mut self.sugarloaf,
        );
        if changed {
            self.mark_dirty();
        }
        changed
    }

    /// Pin the image path currently under the pointer. A pinned preview owns
    /// arrow-key browsing until Escape, typing, or an outside click dismisses
    /// it. Returns false when the pointer is not over a safe image candidate.
    pub fn activate_image_preview_at_pointer(&mut self) -> bool {
        if !self.image_preview_pointer_allowed() {
            return false;
        }
        let Some(candidate) = self.image_preview_candidate_at_pointer() else {
            return false;
        };
        let route_id = self.context_manager.current().route_id;
        self.image_preview.show_selection(
            candidate,
            route_id,
            crate::image_preview::PreviewAnchor {
                x: self.mouse.x as f32,
                y: self.mouse.y as f32,
            },
            &mut self.sugarloaf,
        );
        self.mark_dirty();
        self.context_manager.request_render();
        true
    }

    #[inline]
    pub fn image_preview_pointer_targeted(&self) -> bool {
        self.image_preview.has_candidate()
    }

    pub fn dismiss_image_preview_hover(&mut self) -> bool {
        let changed = self.image_preview.dismiss_hover(&mut self.sugarloaf);
        if changed {
            self.mark_dirty();
        }
        changed
    }

    fn visible_image_preview_candidates(
        &self,
    ) -> Vec<(
        crate::image_preview::PreviewCandidate,
        crate::image_preview::PreviewAnchor,
    )> {
        let current_grid = self.context_manager.current_grid();
        let (current, margin) = current_grid.current_context_with_computed_dimension();
        if current.terminal.lock().integration_scope_active() {
            return Vec::new();
        }
        let mut cwd = current
            .renderable_content
            .current_directory
            .clone()
            .or_else(|| {
                current
                    .launch_descriptor
                    .starting_directory()
                    .map(Into::into)
            });
        let wsl_distro = current.renderable_content.shell_distro.clone().or_else(|| {
            current
                .launch_descriptor
                .wsl_distro()
                .map(ToOwned::to_owned)
        });
        let cell_width = current.dimension.cell.cell_width as f32;
        let cell_height = current.dimension.cell.cell_height as f32;
        let terminal = current.terminal.lock();
        cwd = cwd.or_else(|| terminal.current_directory.clone());
        let display_offset = terminal.grid.display_offset();
        let visible_lines = terminal.grid.screen_lines();
        let columns = terminal.grid.columns();
        let mut candidates = Vec::new();

        for visible_row in 0..visible_lines {
            let visual_row = current
                .renderable_content
                .command_rows
                .visual_row(visible_row);
            if !(0..visible_lines as isize).contains(&visual_row) {
                continue;
            }
            let line = Line(visible_row as i32 - display_offset as i32);
            let text = (0..columns)
                .map(|column| {
                    let character = terminal.grid[line][Column(column)].c();
                    if character == '\0' {
                        ' '
                    } else {
                        character
                    }
                })
                .collect::<String>();
            for token in crate::image_preview::image_path_tokens_in_line(&text) {
                let Some(candidate) = crate::image_preview::PreviewCandidate::new(
                    token.text,
                    cwd.clone(),
                    wsl_distro.clone(),
                ) else {
                    continue;
                };
                candidates.push((
                    candidate,
                    crate::image_preview::PreviewAnchor {
                        x: margin.left + (token.start as f32 + 0.5) * cell_width,
                        y: margin.top + (visual_row as f32 + 0.5) * cell_height,
                    },
                ));
            }
        }
        candidates
    }

    fn navigate_image_preview(&mut self, direction: isize) -> bool {
        if !self.image_preview.is_pinned() {
            return false;
        }
        let candidates = self.visible_image_preview_candidates();
        if candidates.is_empty() {
            return true;
        }
        let current = self.image_preview.current_candidate().cloned();
        let current_index = current.as_ref().and_then(|candidate| {
            candidates.iter().position(|item| &item.0 == candidate)
        });
        let index = adjacent_preview_index(candidates.len(), current_index, direction);
        let (candidate, anchor) = candidates[index].clone();
        let route_id = self.context_manager.current().route_id;
        self.image_preview.show_selection(
            candidate,
            route_id,
            anchor,
            &mut self.sugarloaf,
        );
        self.mark_dirty();
        self.context_manager.request_render();
        true
    }

    fn handle_image_preview_key(&mut self, key: &rio_window::event::KeyEvent) -> bool {
        if key.state != ElementState::Pressed {
            return false;
        }
        if key.logical_key == Key::Named(NamedKey::Escape)
            && self.image_preview.has_candidate()
        {
            let _ = self.dismiss_image_preview();
            return true;
        }
        if self.modifiers.state() != ModifiersState::empty()
            || !self.image_preview.is_pinned()
        {
            return false;
        }
        match key.logical_key {
            Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowRight) => {
                self.navigate_image_preview(1)
            }
            Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::ArrowLeft) => {
                self.navigate_image_preview(-1)
            }
            _ => false,
        }
    }

    pub fn preview_selected_image(&mut self) {
        if self
            .context_manager
            .current()
            .terminal
            .lock()
            .integration_scope_active()
        {
            let _ = self.dismiss_image_preview();
            return;
        }
        let (selection, cwd, wsl_distro, route_id) = {
            let current = self.context_manager.current();
            let terminal = current.terminal.lock();
            let selection = terminal.selection_to_string();
            let cwd = current
                .renderable_content
                .current_directory
                .clone()
                .or_else(|| terminal.current_directory.clone())
                .or_else(|| {
                    current
                        .launch_descriptor
                        .starting_directory()
                        .map(Into::into)
                });
            let wsl_distro =
                current.renderable_content.shell_distro.clone().or_else(|| {
                    current
                        .launch_descriptor
                        .wsl_distro()
                        .map(ToOwned::to_owned)
                });
            (selection, cwd, wsl_distro, current.route_id)
        };
        let candidate = selection
            .and_then(|text| {
                crate::image_preview::PreviewCandidate::new(text, cwd, wsl_distro)
            })
            .or_else(|| self.image_preview_candidate_at_pointer());
        let Some(candidate) = candidate else {
            let _ = self.dismiss_image_preview();
            return;
        };
        self.image_preview.show_selection(
            candidate,
            route_id,
            crate::image_preview::PreviewAnchor {
                x: self.mouse.x as f32,
                y: self.mouse.y as f32,
            },
            &mut self.sugarloaf,
        );
        self.mark_dirty();
        self.context_manager.request_render();
    }

    pub fn dismiss_image_preview(&mut self) -> bool {
        let changed = self.image_preview.dismiss(&mut self.sugarloaf);
        if changed {
            self.mark_dirty();
        }
        changed
    }
    #[inline]
    pub fn search_active(&self) -> bool {
        self.search_state.history_index.is_some()
    }

    #[inline]
    pub fn reset_mouse(&mut self) {
        self.mouse.reset_accumulated_scroll();
    }

    #[inline]
    pub fn select_current_based_on_mouse(&mut self) -> bool {
        self.select_current_based_on_pointer(PointerPaneFocusReason::Click)
    }

    #[inline]
    pub fn select_current_based_on_wheel(&mut self) -> bool {
        self.select_current_based_on_pointer(PointerPaneFocusReason::Wheel)
    }

    pub fn select_mouse_clipboard_target(&mut self) -> Option<bool> {
        if self.renderer.command_palette.is_enabled() || self.search_active() {
            return None;
        }
        let mouse = &self.mouse;
        self.context_manager
            .current_grid()
            .find_terminal_at_position(mouse.x as f32, mouse.y as f32)?;
        Some(self.select_current_based_on_pointer(PointerPaneFocusReason::ClipboardClick))
    }

    #[inline]
    fn select_current_based_on_pointer(
        &mut self,
        reason: PointerPaneFocusReason,
    ) -> bool {
        if self
            .context_manager
            .current_grid_mut()
            .select_current_based_on_pointer(&self.mouse)
        {
            self.context_manager.select_route_from_current_grid();
            // Before the click or wheel itself reaches the newly focused pane.
            self.sync_terminal_focus();
            self.dismiss_suggestions(
                crate::automexia::suggestions::SuggestionInvalidation::PaneChanged,
            );
            self.resize_top_or_bottom_line();
            self.reset_mouse();
            if reason.clears_target_selection() {
                // A focusing click never reaches on_left_click, so a stale
                // target selection would otherwise drag-extend.
                self.clear_selection();
            }
            return true;
        }
        false
    }

    #[inline]
    fn native_mouse_position(&self, display_offset: usize) -> Pos {
        let current_grid = self.context_manager.current_grid();
        let (context, margin) = current_grid.current_context_with_computed_dimension();
        let context_dimension = context.dimension;
        calculate_mouse_position(
            &self.mouse,
            display_offset,
            (context_dimension.columns, context_dimension.lines),
            margin.left,
            margin.top,
            (
                context_dimension.cell.cell_width,
                context_dimension.cell.cell_height,
            ),
        )
    }

    pub fn mouse_position(&self, display_offset: usize) -> Pos {
        let current_grid = self.context_manager.current_grid();
        let (context, _) = current_grid.current_context_with_computed_dimension();
        let mut position = self.native_mouse_position(0);
        if let Some((row, column)) =
            context.renderable_content.inline_tables.source_position(
                &context.renderable_content.command_rows,
                position.row.0.max(0) as usize,
                position.col.0,
            )
        {
            position.row = Line(row - display_offset as i32);
            position.col = Column(column);
            return position;
        }
        position.row = Line(
            context
                .renderable_content
                .command_rows
                .native_row(position.row.0.max(0) as usize) as i32
                - display_offset as i32,
        );
        position
    }

    #[inline]
    pub fn touch_purpose(&mut self) -> &mut TouchPurpose {
        &mut self.touchpurpose
    }

    /// Binding-only publication must not resize panes, reload fonts or touch PTYs
    /// except for the existing cancellation of pre-registry sequence bytes.
    pub(crate) fn update_bindings(
        &mut self,
        config: &rio_backend::config::Config,
        binding_registry: Option<crate::bindings::registry::RegistrySnapshot>,
    ) {
        // Prefix state belongs to the registry generation. Flush retained
        // bytes to each original PTY before the immutable snapshot swap.
        let mut states = std::mem::take(&mut self.binding_states);
        for (route_id, state) in &mut states {
            let bytes =
                state.cancel(automexia_keybindings::CancellationReason::RegistryReplaced);
            if !bytes.is_empty() {
                if let Some(context) = self.context_manager.get_by_route_id(*route_id) {
                    context.messenger.send_write(bytes);
                }
            }
        }
        self.binding_registry = binding_registry;
        self.last_compatibility_bindings.clear();
        self.bindings = crate::bindings::default_key_bindings(config);
        let legacy_unbinds = self
            .binding_registry
            .as_ref()
            .map_or_else(Vec::new, |snapshot| snapshot.legacy_unbind_labels());
        self.renderer.command_palette.set_binding_registry(
            self.binding_registry
                .as_ref()
                .map(|snapshot| snapshot.registry.as_ref()),
            config.keyboard.binding_profile,
            &legacy_unbinds,
        );
        self.renderer
            .command_palette
            .set_effective_bindings(&self.bindings, self.binding_registry.as_ref());
    }

    /// update_config is triggered in any configuration file update
    #[inline]
    pub fn update_config(
        &mut self,
        config: &rio_backend::config::Config,
        font_library: &rio_backend::sugarloaf::font::FontLibrary,
        should_update_font_library: bool,
        binding_registry: Option<crate::bindings::registry::RegistrySnapshot>,
        should_update_bindings: bool,
    ) {
        self.profile_base_config = config.clone();
        self.profile_theme_route = None;
        let window_size = self.sugarloaf.window_size();
        let scale = self.sugarloaf.scale_factor();
        let padding_y_top = padding_top_from_config(
            &config.navigation,
            config.presentation.interface.header,
            config.margin.top,
            config.window.macos_use_unified_titlebar,
            window_size.width,
            window_size.height,
            scale,
        );
        let padding_y_bottom = config.margin.bottom;
        let margin_left = config.margin.left
            + tab_sidebar::width_for(&config.navigation, window_size.width, scale);

        if should_update_font_library {
            self.sugarloaf.update_font(font_library);
            // Caches keyed by font_id would serve the old font's data.
            self.grid_rasterizer.clear_font_caches();
            for grid in self.grids.values_mut() {
                grid.clear_atlas();
            }
        }
        let s = self.sugarloaf.style_mut();
        s.font_size = config.fonts.size;
        s.line_height = config.line_height;

        #[cfg(any(feature = "wgpu", windows, target_arch = "wasm32"))]
        self.sugarloaf
            .update_filters(config.renderer.filters.as_slice());

        if should_update_bindings {
            self.update_bindings(config, binding_registry);
        }

        // Apply configuration in-place. Replacing the renderer here used to
        // discard transient UI state (command palette, search, diagnostics,
        // quit confirmation, scrollbar animation, VI mode, etc.) whenever the
        // filesystem watcher reloaded configuration.
        self.renderer.update_config(config);
        self.sync_color_scheme();
        #[cfg(target_os = "macos")]
        {
            self.allow_manual_dragging = config.navigation.is_enabled();
        }

        let scale = self.sugarloaf.scale_factor();
        self.context_manager.config.panel = config.panel;
        self.context_manager.config.footer_appearance =
            config.presentation.interface.footer;
        self.context_manager.config.split_color = config.colors.split;
        self.context_manager.config.split_active_color = config.colors.split_active;
        for context_grid in self.context_manager.contexts_mut() {
            context_grid.update_appearance(config);
            context_grid.update_line_height(config.line_height);

            context_grid.update_scaled_margin(Margin::new(
                padding_y_top * scale,
                config.margin.right * scale,
                padding_y_bottom * scale,
                margin_left * scale,
            ));

            // Update per-panel font size and line height BEFORE
            // update_dimensions — the recompute reads from these
            // fields. `rebaseline_font_size` also re-anchors the
            // "reset" target so the next change_font_size(Reset)
            // returns to the new config size.
            for current_context in context_grid.contexts_mut().values_mut() {
                settings::rebaseline_preference_item(
                    current_context,
                    config.fonts.size,
                    config.line_height,
                );
            }

            context_grid.update_dimensions(&mut self.sugarloaf);

            for current_context in context_grid.contexts_mut().values_mut() {
                let current_context = current_context.context_mut();
                let mut terminal = current_context.terminal.lock();
                current_context
                    .renderable_content
                    .update_cursor_config(&config.cursor);
                // The cursor on screen takes the new default only while no
                // program chose a style: a reload must not undo the
                // insert-mode beam of an editor that is running.
                terminal.set_default_cursor_style(
                    config.cursor.shape,
                    config.cursor.blinking,
                );
                drop(terminal);
            }
        }

        self.mouse
            .set_multiplier_and_divider(config.scroll.multiplier, config.scroll.divider);

        // Publish future-session defaults without changing existing PTYs/history.
        self.context_manager.update_core_preferences(config, false);
        self.fit_settings_view();
        self.last_ime_cursor_pos = None;

        // Re-evaluate the opaque flag — toggling `window.opacity` /
        // `window.blur` at runtime should flip the compositor mode.
        self.sugarloaf
            .set_window_opaque(window_should_be_opaque(config));

        self.sugarloaf
            .set_background_color(Some(self.renderer.dynamic_background.1));

        if let Some(image) = &config.window.background_image {
            if let Err(message) = self.sugarloaf.set_background_image(image) {
                self.renderer.assistant.set_error(RioError {
                    level: RioErrorLevel::Warning,
                    report: RioErrorType::BackgroundImageLoadFailure(message),
                });
            }
        } else {
            self.sugarloaf.clear_background_image();
        }

        self.resize_all_contexts();
    }

    #[inline]
    pub fn change_font_size(&mut self, action: FontSizeAction) {
        use rio_backend::event::FontSizeRequest;

        let current = self.context_manager.current().dimension.font_size;
        let request = match action {
            FontSizeAction::Increase if current < 100.0 => {
                FontSizeRequest::Set((current + 1.0).min(100.0))
            }
            FontSizeAction::Decrease if current > 6.0 => {
                FontSizeRequest::Set((current - 1.0).max(6.0))
            }
            FontSizeAction::Reset => FontSizeRequest::Reset,
            FontSizeAction::Increase | FontSizeAction::Decrease => return,
        };
        self.context_manager.update_font_size(request);
    }

    #[inline]
    pub fn resize(&mut self, new_size: rio_window::dpi::PhysicalSize<u32>) -> &mut Self {
        if self
            .context_manager
            .current()
            .renderable_content
            .selection_range
            .is_some()
        {
            self.clear_selection();
        }
        self.renderer.trail_cursor.snap_after_geometry_change();
        self.sugarloaf.resize(new_size.width, new_size.height);
        self.resize_top_or_bottom_line();
        let width = new_size.width as f32;
        let height = new_size.height as f32;

        self.context_manager
            .resize_all_grids(width, height, &mut self.sugarloaf);
        self.fit_settings_view();
        self.last_ime_cursor_pos = None;

        self
    }

    /// Re-read the window's live scale factor and re-run the rescale path
    /// when it diverged from the one being rendered with. Display
    /// reconfiguration during sleep/wake can change the backing scale
    /// without a `ScaleFactorChanged` ever being delivered (the macOS
    /// producer de-dupes on the numeric value and wake notifications
    /// coalesce), so cheap checkpoints call this instead of trusting
    /// event delivery. Returns whether a rescale ran.
    pub fn reconcile_scale(&mut self, winit_window: &rio_window::window::Window) -> bool {
        let live_scale = winit_window.scale_factor() as f32;
        if live_scale > 0.0
            && (live_scale - self.sugarloaf.scale_factor()).abs() > f32::EPSILON
        {
            self.set_scale(live_scale, winit_window.inner_size());
            return true;
        }
        false
    }

    #[inline]
    pub fn set_scale(
        &mut self,
        new_scale: f32,
        new_size: rio_window::dpi::PhysicalSize<u32>,
    ) -> &mut Self {
        self.renderer.trail_cursor.snap_after_geometry_change();
        self.sugarloaf.rescale(new_scale);
        self.sugarloaf.resize(new_size.width, new_size.height);

        for context_grid in self.context_manager.contexts_mut() {
            let old_scale = context_grid.current().dimension.dimension.scale.max(1.0);
            let scaled_margin = context_grid.scaled_margin;
            let unscaled_margin = Margin::new(
                scaled_margin.top / old_scale,
                scaled_margin.right / old_scale,
                scaled_margin.bottom / old_scale,
                scaled_margin.left / old_scale,
            );

            context_grid.update_scaled_margin(Margin::new(
                unscaled_margin.top * new_scale,
                unscaled_margin.right * new_scale,
                unscaled_margin.bottom * new_scale,
                unscaled_margin.left * new_scale,
            ));
            context_grid.update_scale(new_scale);

            for context in context_grid.contexts_mut().values_mut() {
                let ctx = context.context_mut();
                ctx.dimension.update_scale(new_scale);
                // Resident GPU cell buffers hold glyphs shaped at the old
                // scale; a scale change that preserves cols/rows produces
                // no terminal damage on its own, so without this the grid
                // geometry updates while the sprites stay stale.
                ctx.renderable_content
                    .pending_update
                    .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
            }

            context_grid.update_dimensions(&mut self.sugarloaf);
        }

        // Density can change independently of DPI. Recompute the logical top
        // reservation from the new viewport instead of preserving a stale
        // regular-height margin on a compact display.
        self.resize_top_or_bottom_line();

        let width = new_size.width as f32;
        let height = new_size.height as f32;

        self.context_manager
            .resize_all_grids(width, height, &mut self.sugarloaf);
        self.fit_settings_view();
        self.last_ime_cursor_pos = None;
        self.mark_dirty();

        self
    }

    #[inline]
    pub fn resize_all_contexts(&mut self) {
        // whenever a resize update happens: it will stored in
        // the next layout, so once the messenger.send_resize triggers
        // the wakeup from pty it will also trigger a sugarloaf.render()
        // and then eventually a render with the new layout computation.
        for context_grid in self.context_manager.contexts_mut() {
            for item in context_grid.contexts_mut().values_mut() {
                for ctx in item.contexts_mut() {
                    let mut terminal = ctx.terminal.lock();
                    terminal.resize::<ContextDimension>(ctx.dimension);
                    drop(terminal);
                    let winsize =
                        crate::renderer::utils::terminal_dimensions(&ctx.dimension);
                    let _ = ctx.messenger.send_resize(winsize);
                }
            }
        }
    }

    #[inline]
    pub fn scroll_bottom_when_cursor_not_visible(&mut self) {
        self.ctx_mut()
            .current_mut()
            .renderable_content
            .command_rows
            .follow();
        let mut terminal = self.ctx_mut().current_mut().terminal.lock();
        if !terminal.following_active_cursor() {
            terminal.scroll_display(Scroll::Bottom);
        }
        drop(terminal);
    }

    #[inline]
    pub fn mouse_mode(&self) -> bool {
        let mode = self.get_mode();
        mode.intersects(Mode::MOUSE_MODE) && !mode.contains(Mode::VI)
    }

    #[inline]
    pub fn display_offset(&self) -> usize {
        let terminal = self.ctx().current().terminal.lock();
        let display_offset = terminal.display_offset();
        drop(terminal);
        display_offset
    }

    /// Move the selected pane to an adjacent shell command marker without
    /// writing bytes to its PTY or disturbing any other pane.
    fn scroll_to_command(&mut self, forward: bool) -> bool {
        let current = self.context_manager.current_mut();
        let rich_text_id = current.rich_text_id;
        let moved = current.terminal.lock().scroll_to_prompt(forward);
        if moved {
            current.renderable_content.command_rows.follow();
            self.renderer.scrollbar.notify_scroll(rich_text_id);
            self.mark_dirty();
        }
        moved
    }

    #[inline]
    pub fn get_mode(&self) -> Mode {
        let terminal = self.ctx().current().terminal.lock();
        let mode = terminal.mode();
        drop(terminal);
        mode
    }

    #[inline]
    pub fn process_key_event(
        &mut self,
        key: &rio_window::event::KeyEvent,
        clipboard: &mut Clipboard,
    ) {
        #[cfg(windows)]
        if self.handle_wsl_setup_key(key) {
            return;
        }
        if self.handle_decision_card_key(key) {
            return;
        }
        if self.handle_paste_preview_key(key) {
            return;
        }
        // Native Edit menu hooks and physical keys share the same modal owner.
        if self.handle_settings_key(key, clipboard) {
            return;
        }
        if self.process_hint_key(key, clipboard) {
            return;
        }
        if self.table_view.is_open() {
            let effect = self.table_key(key);
            if effect == crate::table_view::Effect::Dismiss {
                self.close_table_view();
            } else {
                self.finish_table_key(key, effect, clipboard);
                return;
            }
        }
        if self.process_compatibility_inspector_key(key) {
            return;
        }
        if self.handle_image_preview_key(key) {
            return;
        }
        if self.process_suggestion_host_key(key) {
            return;
        }
        if key.state == ElementState::Pressed {
            let _ = self.dismiss_image_preview();
        }
        if self.context_manager.current().ime.preedit().is_some() {
            self.dismiss_suggestions(
                crate::automexia::suggestions::SuggestionInvalidation::ImeStarted,
            );
            return;
        }

        let mode = self.get_mode();
        let mods = self.modifiers.state();

        if key.state == ElementState::Released {
            #[cfg(windows)]
            if self
                .consumed_win32_key_releases
                .take_release(&key.physical_key)
            {
                return;
            }

            if !self.search_active()
                && !self.hint_state.is_active()
                && should_copy_selection_on_ctrl_c(
                    &key.logical_key,
                    mods,
                    self.has_nonempty_selection(),
                )
            {
                return;
            }

            #[cfg(windows)]
            if mode.contains(Mode::WIN32_INPUT)
                && !mode.contains(Mode::VI)
                && !self.search_active()
                && !self.hint_state.is_active()
            {
                if let Some(bytes) = build_win32_key_sequence(key) {
                    self.ctx_mut().current_mut().messenger.send_write(bytes);
                }
                return;
            }

            if !mode.contains(Mode::REPORT_EVENT_TYPES)
                || mode.contains(Mode::VI)
                || self.search_active()
                || self.hint_state.is_active()
            {
                return;
            }

            // Mask `Alt` modifier from input when we won't send esc.
            let text = key.text_with_all_modifiers().unwrap_or_default();
            let mods = if self.alt_send_esc(key, text) {
                mods
            } else {
                mods & !ModifiersState::ALT
            };

            let bytes = match key.logical_key.as_ref() {
                Key::Named(NamedKey::Enter)
                | Key::Named(NamedKey::Tab)
                | Key::Named(NamedKey::Backspace)
                    if !mode.contains(Mode::REPORT_ALL_KEYS_AS_ESC) =>
                {
                    return
                }
                _ => build_key_sequence(key, mods, mode),
            };

            self.ctx_mut().current_mut().messenger.send_write(bytes);

            return;
        }

        if self.handle_search_control_key(key, mods) {
            return;
        }

        if self.process_compatibility_key_binding(key, mode, mods, clipboard) {
            #[cfg(windows)]
            if mode.contains(Mode::WIN32_INPUT) {
                self.consumed_win32_key_releases
                    .record_press(key.physical_key);
            }
            return;
        }

        let ignore_chars = self.process_key_bindings(key, &mode, mods, clipboard);
        if ignore_chars {
            #[cfg(windows)]
            if mode.contains(Mode::WIN32_INPUT) {
                self.consumed_win32_key_releases
                    .record_press(key.physical_key);
            }
            return;
        }

        if !self.search_active()
            && should_copy_selection_on_ctrl_c(
                &key.logical_key,
                mods,
                self.has_nonempty_selection(),
            )
        {
            self.copy_selection(ClipboardType::Clipboard, clipboard);
            return;
        }

        let text = key.text_with_all_modifiers().unwrap_or_default();

        if self.search_active() {
            for character in text.chars() {
                self.search_input(character);
            }

            self.mark_dirty();
            return;
        }

        // Vi mode on its own doesn't have any input, the search input was done before.
        if mode.contains(Mode::VI) {
            return;
        }

        #[cfg(windows)]
        if mode.contains(Mode::WIN32_INPUT) {
            if let Some(bytes) = build_win32_key_sequence(key) {
                self.forward_pressed_key(key, mods, bytes);
            }
            return;
        }

        let bytes = self.encode_pressed_key_event(key, text, mode, mods);

        if !bytes.is_empty() {
            self.forward_pressed_key(key, mods, bytes);
        }
    }

    fn forward_pressed_key(
        &mut self,
        key: &rio_window::event::KeyEvent,
        mods: ModifiersState,
        bytes: Vec<u8>,
    ) {
        // A held pane has no program to type into. Enter closes it; other keys
        // leave its text and selection as they are.
        if self.ctx().current().held {
            if matches!(key.logical_key, Key::Named(NamedKey::Enter))
                && !key.repeat
                && self.context_manager.dismiss_held()
            {
                // Keeps the key's release away from the pane that gets focus.
                self.retain_overlay_key(key);
            }
            return;
        }
        self.ctx_mut().current_mut().received_input = true;
        self.scroll_bottom_when_cursor_not_visible();
        self.clear_selection();
        let current = self.ctx().current();

        #[cfg(windows)]
        if matches!(key.logical_key, Key::Named(NamedKey::Enter))
            && matches!(
                key.physical_key,
                PhysicalKey::Code(
                    rio_window::keyboard::KeyCode::Enter
                        | rio_window::keyboard::KeyCode::NumpadEnter
                )
            )
            && !key.repeat
            && mods.is_empty()
            && !current.renderable_content.remote_session.active()
            && current.launch_descriptor.program().is_some_and(|program| {
                let executable = program.rsplit(['/', '\\']).next().unwrap_or(program);
                [
                    "cmd",
                    "cmd.exe",
                    "powershell",
                    "powershell.exe",
                    "pwsh",
                    "pwsh.exe",
                ]
                .iter()
                .any(|shell| executable.eq_ignore_ascii_case(shell))
            })
        {
            let _ = current
                .messenger
                .channel
                .send(crate::event::Msg::HostEnter(bytes.into()));
            return;
        }
        #[cfg(not(windows))]
        let _ = (key, mods);
        current.messenger.send_write(bytes);
    }

    /// Encode one pressed key exactly as the current PTY would receive it.
    /// Compatibility sequences retain this representation and never replay a
    /// normalized or reconstructed substitute.
    pub(super) fn encode_pressed_key_event(
        &self,
        key: &rio_window::event::KeyEvent,
        text: &str,
        mode: Mode,
        mods: ModifiersState,
    ) -> Vec<u8> {
        #[cfg(windows)]
        if mode.contains(Mode::WIN32_INPUT) {
            return build_win32_key_sequence(key).unwrap_or_default();
        }

        let mods = if self.alt_send_esc(key, text) {
            mods
        } else {
            mods & !ModifiersState::ALT
        };
        let build_key_sequence = Self::should_build_sequence(key, text, mode, mods);
        let kitty_seq = mode.intersects(
            Mode::REPORT_ALL_KEYS_AS_ESC
                | Mode::DISAMBIGUATE_ESC_CODES
                | Mode::REPORT_EVENT_TYPES,
        );
        let ctrl_c0 = if kitty_seq {
            None
        } else {
            crate::bindings::ctrl_seq(&key.logical_key, text, mods)
        };

        if let Some(c0) = ctrl_c0 {
            if mods.alt_key() {
                vec![b'\x1b', c0]
            } else {
                vec![c0]
            }
        } else if build_key_sequence {
            crate::bindings::kitty_keyboard::build_key_sequence(key, mods, mode)
        } else {
            let mut bytes = Vec::with_capacity(text.len() + 1);
            if mods.alt_key() {
                bytes.push(b'\x1b');
            }
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
    }

    /// Check whether we should try to build escape sequence for the [`KeyEvent`].
    fn should_build_sequence(
        key: &rio_window::event::KeyEvent,
        text: &str,
        mode: Mode,
        mods: ModifiersState,
    ) -> bool {
        if mode.contains(Mode::REPORT_ALL_KEYS_AS_ESC) {
            return true;
        }

        let disambiguate = mode.contains(Mode::DISAMBIGUATE_ESC_CODES)
            && (key.logical_key == Key::Named(NamedKey::Escape)
                || key.location == KeyLocation::Numpad
                || (!mods.is_empty()
                    && (mods != ModifiersState::SHIFT
                        || matches!(
                            key.logical_key,
                            Key::Named(NamedKey::Tab)
                                | Key::Named(NamedKey::Enter)
                                | Key::Named(NamedKey::Backspace)
                        ))));

        match key.logical_key {
            _ if disambiguate => true,
            // Exclude all the named keys unless they have textual representation.
            Key::Named(named) => named.to_text().is_none(),
            _ => text.is_empty(),
        }
    }

    #[inline]
    pub fn process_mouse_bindings(
        &mut self,
        button: MouseButton,
        clipboard: &mut Clipboard,
    ) {
        let mode = self.get_mode();
        let binding_mode = BindingMode::new(&mode, self.search_active());
        let mouse_mode = self.mouse_mode();
        let mods = self.modifiers.state();

        for i in 0..self.mouse_bindings.len() {
            let mut binding = self.mouse_bindings[i].clone();

            // Require shift for all modifiers when mouse mode is active.
            if mouse_mode {
                binding.mods |= ModifiersState::SHIFT;
            }

            if binding.is_triggered_by(binding_mode.to_owned(), mods, &button) {
                match binding.action {
                    Act::PasteSelection => {
                        self.paste_from_clipboard(clipboard, ClipboardType::Selection);
                    }
                    Act::Paste if button == MouseButton::Right => {
                        match secondary_click_clipboard_action(
                            self.has_nonempty_selection(),
                        ) {
                            SecondaryClickClipboardAction::CopySelectionAndClear => {
                                self.copy_selection(ClipboardType::Clipboard, clipboard);
                                self.clear_selection();
                            }
                            SecondaryClickClipboardAction::PasteClipboard => {
                                self.paste_from_clipboard(
                                    clipboard,
                                    ClipboardType::Clipboard,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn process_key_bindings(
        &mut self,
        key: &rio_window::event::KeyEvent,
        mode: &Mode,
        mods: ModifiersState,
        clipboard: &mut Clipboard,
    ) -> bool {
        let search_active = self.search_active();
        let binding_mode = BindingMode::new(mode, search_active);
        let mut ignore_chars = None;

        // Normalize once per event, not once per configured candidate.
        let (logical_match, physical_match) = binding_keys(key, mods);

        for i in 0..self.bindings.len() {
            let binding = &self.bindings[i];
            let key_match = match &binding.trigger {
                BindingKey::Scancode(_) => &physical_match,
                BindingKey::Keycode { .. } => &logical_match,
            };

            if binding.is_triggered_by(binding_mode.clone(), mods, key_match) {
                // Only matched actions need ownership across mutable dispatch.
                let action = binding.action.clone();
                *ignore_chars.get_or_insert(true) &= action != Act::ReceiveChar;

                match &action {
                    Act::Run(program) => self.exec(program.program(), program.args()),
                    Act::Esc(s) => {
                        self.paste(s, false);
                    }
                    Act::ShellClearScreen => {
                        let native_cmd = {
                            let current = self.context_manager.current();
                            cfg!(windows)
                                && cmd_host_clear_allowed(*mode, self.search_active())
                                && current
                                    .launch_descriptor
                                    .is_native_command_prompt_active(
                                        current.renderable_content.shell_name.as_deref(),
                                    )
                        };
                        let host_cleared = native_cmd && {
                            let current = self.context_manager.current_mut();
                            let mut terminal = current.terminal.lock();
                            if terminal.host_clear_input_prompt_active() {
                                let first = terminal.clear_window_preserving_input();
                                drop(terminal);
                                current.renderable_content.command_rows.follow();
                                current
                                    .renderable_content
                                    .command_rows
                                    .clear_before(first);
                                current
                                    .renderable_content
                                    .pending_update
                                    .set_terminal_damage(
                                        rio_backend::event::TerminalDamage::Full,
                                    );
                                current.set_selection(None);
                                true
                            } else {
                                false
                            }
                        };
                        if host_cleared {
                            self.mark_dirty();
                        } else {
                            // Other shells and foreground programs retain
                            // ownership of their normal form-feed input.
                            // The shell may erase and repaint the live prompt.
                            // Suppress only stale prompt restoration during
                            // that bounded repaint; the shell still receives
                            // the ordinary control byte.
                            if cmd_host_clear_allowed(*mode, self.search_active()) {
                                let current = self.context_manager.current_mut();
                                current.terminal.lock().begin_shell_clear();
                            }
                            // Preserve the original key record (including Win32
                            // modifiers and release). Pasting a control byte can
                            // insert ^L in a native console editor instead.
                            ignore_chars = Some(false);
                        }
                    }
                    Act::ShellWordDelete { forward } => {
                        let current = self.context_manager.current_mut();
                        let terminal = current.terminal.lock();
                        if let Some(sequence) =
                            terminal.shell_word_delete_sequence(*forward)
                        {
                            current.messenger.send_write(sequence.as_bytes());
                        } else if cfg!(windows)
                            && *forward
                            && current.launch_descriptor.is_native_command_prompt_active(
                                current.renderable_content.shell_name.as_deref(),
                            )
                        {
                            if let Some(receipt) = terminal.cmd_word_delete_receipt() {
                                let _ = current.messenger.channel.send(
                                    rio_backend::event::Msg::CmdWordDelete(receipt),
                                );
                            } else {
                                ignore_chars = Some(false);
                            }
                        } else {
                            // Preserve the original Win32/Kitty key, modifiers
                            // and release for native editors and applications.
                            ignore_chars = Some(false);
                        }
                    }
                    Act::Paste => {
                        self.paste_from_clipboard(clipboard, ClipboardType::Clipboard);
                    }
                    Act::ClearSelection => {
                        self.clear_selection();
                    }
                    Act::PasteSelection => {
                        self.paste_from_clipboard(clipboard, ClipboardType::Selection);
                    }
                    Act::Copy => {
                        self.copy_selection(ClipboardType::Clipboard, clipboard);
                    }
                    Act::SelectAll => {
                        self.select_all();
                    }
                    Act::ExtendSelection(motion) => {
                        self.extend_selection(*motion);
                    }
                    Act::Hint(hint_config) => {
                        if !key.repeat {
                            self.start_hint_mode(hint_config.clone());
                            self.remember_hint_key(key);
                        }
                    }
                    Act::SearchForward => {
                        self.start_search(Direction::Right);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SearchBackward => {
                        self.start_search(Direction::Left);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SearchGlobalForward => {
                        self.start_workspace_search(Direction::Right);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SearchGlobalBackward => {
                        self.start_workspace_search(Direction::Left);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchConfirm) => {
                        self.confirm_search(clipboard);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchCancel) => {
                        self.cancel_search(clipboard);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchClear) => {
                        let direction = self.search_state.direction;
                        let scope = self.search_scope;
                        self.cancel_search(clipboard);
                        self.start_search_in_scope(direction, scope);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchFocusNext) => {
                        self.advance_search_origin(self.search_state.direction);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchFocusPrevious) => {
                        let direction = self.search_state.direction.opposite();
                        self.advance_search_origin(direction);
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchDeleteWord) => {
                        self.search_pop_word();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchHistoryPrevious) => {
                        self.search_history_previous();
                        self.mark_dirty();
                    }
                    Act::Search(SearchAction::SearchHistoryNext) => {
                        self.search_history_next();
                        self.mark_dirty();
                    }
                    Act::ToggleViMode => {
                        let context = self.context_manager.current_mut();
                        let mut terminal = context.terminal.lock();
                        terminal.toggle_vi_mode();
                        drop(terminal);
                        context
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::ViMotion(motion) => {
                        let context = self.context_manager.current_mut();
                        let mut terminal = context.terminal.lock();
                        if terminal.mode().contains(Mode::VI) {
                            terminal.vi_motion(*motion);
                        }

                        if let Some(selection) = &terminal.selection {
                            context.renderable_content.selection_range =
                                selection.to_range(&terminal);
                        };
                        drop(terminal);
                        context
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::Vi(ViAction::CenterAroundViCursor) => {
                        let context = self.context_manager.current_mut();
                        let mut terminal = context.terminal.lock();
                        let display_offset = terminal.display_offset() as i32;
                        let target =
                            -display_offset + terminal.grid.screen_lines() as i32 / 2 - 1;
                        let line = terminal.vi_mode_cursor.pos.row;
                        let scroll_lines = target - line.0;

                        terminal.scroll_display(Scroll::Delta(scroll_lines));
                        drop(terminal);
                        context
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::Vi(ViAction::ToggleNormalSelection) => {
                        self.toggle_selection(
                            SelectionType::Simple,
                            Side::Left,
                            clipboard,
                        );
                        self.context_manager
                            .current_mut()
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::Vi(ViAction::ToggleLineSelection) => {
                        self.toggle_selection(
                            SelectionType::Lines,
                            Side::Left,
                            clipboard,
                        );
                        self.context_manager
                            .current_mut()
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::Vi(ViAction::ToggleBlockSelection) => {
                        self.toggle_selection(
                            SelectionType::Block,
                            Side::Left,
                            clipboard,
                        );
                        self.context_manager
                            .current_mut()
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::Vi(ViAction::ToggleSemanticSelection) => {
                        self.toggle_selection(
                            SelectionType::Semantic,
                            Side::Left,
                            clipboard,
                        );
                        self.context_manager
                            .current_mut()
                            .renderable_content
                            .pending_update
                            .set_terminal_damage(
                                rio_backend::event::TerminalDamage::Full,
                            );
                        self.mark_dirty();
                    }
                    Act::SplitRight => {
                        self.split_right();
                    }
                    Act::SplitDown => {
                        self.split_down();
                    }
                    Act::CloneSplitRight => {
                        self.clone_split_right();
                    }
                    Act::CloneSplitDown => {
                        self.clone_split_down();
                    }
                    Act::MoveDividerUp => {
                        self.move_divider_up();
                    }
                    Act::MoveDividerDown => {
                        self.move_divider_down();
                    }
                    Act::MoveDividerLeft => {
                        self.move_divider_left();
                    }
                    Act::MoveDividerRight => {
                        self.move_divider_right();
                    }
                    Act::OpenSettings => self.context_manager.open_settings(),
                    Act::OpenCustomizations => self.context_manager.open_customizations(),
                    Act::OpenTerminalAppearance => {
                        self.context_manager.open_terminal_appearance()
                    }
                    Act::RestorePreviousSession => {
                        self.context_manager.restore_previous_session()
                    }
                    Act::OpenThemeGallery => self.context_manager.open_theme_gallery(),
                    Act::SetTabColor => self.open_current_tab_menu(),
                    Act::RenameTab => self.open_current_tab_rename(),
                    Act::ReopenClosedTab => self.reopen_closed_tab(clipboard),
                    Act::ToggleSplitZoom => self.toggle_split_zoom(),
                    Act::EqualizeSplits => self.equalize_splits(),
                    Act::OpenProfiles => self.context_manager.open_profiles(),
                    Act::CheckForUpdates => {
                        if crate::automexia::update_background::switched_on() {
                            self.context_manager.check_for_updates();
                        } else {
                            // The terminal program keeps the key.
                            ignore_chars = Some(false);
                        }
                    }
                    Act::ReportProblem => self.report_problem(),
                    Act::OpenAsAdministrator => {
                        if crate::automexia::elevation::SUPPORTED {
                            self.open_as_administrator(clipboard);
                        } else {
                            // The terminal program keeps the key.
                            ignore_chars = Some(false);
                        }
                    }
                    Act::SetDefaultTerminal | Act::RestoreDefaultTerminal => {
                        if crate::automexia::default_terminal::SUPPORTED {
                            self.context_manager.set_default_terminal(matches!(
                                action,
                                Act::SetDefaultTerminal
                            ));
                        } else {
                            // The terminal program keeps the key.
                            ignore_chars = Some(false);
                        }
                    }
                    Act::ConfigEditor => {
                        self.context_manager.switch_to_settings();
                        self.resize_top_or_bottom_line();
                    }
                    Act::WindowCreateNew => {
                        self.context_manager.create_new_window();
                    }
                    Act::WindowClose => {
                        self.context_manager.close_window();
                    }
                    Act::ReloadConfig => {
                        self.context_manager.reload_config();
                    }
                    Act::ToggleQuake => {
                        self.context_manager.toggle_quake();
                    }
                    Act::CloseCurrentSplitOrTab => {
                        self.request_close(CloseRequest::PaneOrTab, clipboard);
                    }
                    Act::TabCreateNew => {
                        self.create_tab(clipboard);
                    }
                    Act::LocalTabCreateNew => {
                        self.create_local_tab(clipboard);
                    }
                    Act::TabCloseCurrent => {
                        self.request_close(CloseRequest::Tab, clipboard);
                    }
                    Act::TabCloseUnfocused => {
                        if self.ctx().len() <= 1 {
                            self.clear_selection();
                            self.cancel_search(clipboard);
                            return true;
                        }
                        self.request_close(CloseRequest::OtherTabs, clipboard);
                    }
                    Act::Quit => {
                        self.context_manager.quit();
                    }
                    Act::IncreaseFontSize => {
                        self.change_font_size(FontSizeAction::Increase);
                    }
                    Act::DecreaseFontSize => {
                        self.change_font_size(FontSizeAction::Decrease);
                    }
                    Act::ResetFontSize => {
                        self.change_font_size(FontSizeAction::Reset);
                    }
                    Act::ScrollToPrevPrompt => {
                        self.scroll_to_command(false);
                    }
                    Act::ScrollToNextPrompt => {
                        self.scroll_to_command(true);
                    }
                    Act::ScrollPageUp => {
                        // Move vi mode cursor.
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        let scroll_lines = terminal.grid.screen_lines() as i32;
                        terminal.vi_mode_cursor =
                            terminal.vi_mode_cursor.scroll(&terminal, scroll_lines);
                        current
                            .renderable_content
                            .scroll_lines(&mut terminal, scroll_lines);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::ScrollPageDown => {
                        // Move vi mode cursor.
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        let scroll_lines = -(terminal.grid.screen_lines() as i32);

                        terminal.vi_mode_cursor =
                            terminal.vi_mode_cursor.scroll(&terminal, scroll_lines);

                        current
                            .renderable_content
                            .scroll_lines(&mut terminal, scroll_lines);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::ScrollHalfPageUp => {
                        // Move vi mode cursor.
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        let scroll_lines = terminal.grid.screen_lines() as i32 / 2;

                        terminal.vi_mode_cursor =
                            terminal.vi_mode_cursor.scroll(&terminal, scroll_lines);

                        current
                            .renderable_content
                            .scroll_lines(&mut terminal, scroll_lines);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::ScrollHalfPageDown => {
                        // Move vi mode cursor.
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        let scroll_lines = -(terminal.grid.screen_lines() as i32 / 2);

                        terminal.vi_mode_cursor =
                            terminal.vi_mode_cursor.scroll(&terminal, scroll_lines);

                        current
                            .renderable_content
                            .scroll_lines(&mut terminal, scroll_lines);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::ScrollToTop => {
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        current
                            .renderable_content
                            .scroll_lines(&mut terminal, i32::MAX);

                        let topmost_line = terminal.grid.topmost_line();
                        terminal.vi_mode_cursor.pos.row = topmost_line;
                        terminal.vi_motion(ViMotion::FirstOccupied);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::ScrollToBottom => {
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        current.renderable_content.command_rows.follow();
                        terminal.scroll_display(Scroll::Bottom);

                        // Move vi mode cursor.
                        terminal.vi_mode_cursor.pos.row = terminal.grid.bottommost_line();

                        // Move to beginning twice, to always jump across linewraps.
                        terminal.vi_motion(ViMotion::FirstOccupied);
                        terminal.vi_motion(ViMotion::FirstOccupied);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::Scroll(delta) => {
                        let current = self.context_manager.current_mut();
                        let rtid = current.rich_text_id;
                        let mut terminal = current.terminal.lock();
                        current
                            .renderable_content
                            .scroll_lines(&mut terminal, *delta);
                        drop(terminal);
                        self.renderer.scrollbar.notify_scroll(rtid);
                        self.mark_dirty();
                    }
                    Act::ClearHistory => {
                        let mut terminal =
                            self.context_manager.current_mut().terminal.lock();
                        terminal.clear_saved_history();
                        drop(terminal);
                        self.mark_dirty();
                    }
                    Act::ClearScreen => {
                        let mut terminal =
                            self.context_manager.current_mut().terminal.lock();
                        terminal.clear_screen_and_history();
                        drop(terminal);
                        self.mark_dirty();
                    }
                    Act::ToggleFullscreen => self.context_manager.toggle_full_screen(),
                    Act::ToggleAppearanceTheme => {
                        self.context_manager.toggle_appearance_theme();
                    }
                    Act::PreviewSelectedImage => {
                        self.preview_selected_image();
                    }
                    Act::OpenCommandPalette => {
                        // One-way "open": the action never closes an
                        // already-visible palette. Users close it via
                        // Esc (handled inside the palette's own key
                        // dispatcher in `router::mod`). Idempotent —
                        // re-firing while the palette is already open
                        // must NOT wipe the user's in-progress query.
                        if !self.renderer.command_palette.is_enabled() {
                            self.renderer.command_palette.set_enabled(true);
                            self.mark_dirty();
                        }
                    }
                    Act::OpenConnectionHub => self.open_connection_hub(),
                    Act::OpenSshPicker => self.open_ssh_picker(),
                    Act::OpenGitScreen => self.open_git_screen(),
                    Act::OpenReviews => self.open_reviews(),
                    Act::ReviewApproval => self.focus_decision_card(),
                    Act::ViewTableOutput => {
                        if !key.repeat {
                            self.open_table_view(true);
                            self.remember_hint_key(key);
                        }
                    }
                    Act::CopyTableOutput => self.copy_table_output(clipboard),
                    Act::LastCommandActions => self.open_last_command_actions(),
                    Act::SaveLastCommand => {
                        if !key.repeat {
                            self.save_last_command();
                        }
                    }
                    Act::OpenActionCenter => self.open_action_center(),
                    Act::OpenExtensionMarketplace => self.open_extension_marketplace(),
                    Act::OpenFontBrowser => self.open_font_browser(),
                    Act::Minimize => {
                        self.context_manager.minimize();
                    }
                    Act::Hide => {
                        self.context_manager.hide();
                    }
                    Act::HideOtherApplications => {
                        #[cfg(target_os = "macos")]
                        self.context_manager.hide_other_apps();
                    }
                    Act::SelectNextSplit => {
                        self.cancel_search(clipboard);
                        self.context_manager.select_next_split();
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SelectPrevSplit => {
                        self.cancel_search(clipboard);
                        self.context_manager.select_prev_split();
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SelectPaneLeft
                    | Act::SelectPaneRight
                    | Act::SelectPaneUp
                    | Act::SelectPaneDown => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        let direction = match &action {
                            Act::SelectPaneLeft => crate::layout::PaneDirection::Left,
                            Act::SelectPaneRight => crate::layout::PaneDirection::Right,
                            Act::SelectPaneUp => crate::layout::PaneDirection::Up,
                            Act::SelectPaneDown => crate::layout::PaneDirection::Down,
                            _ => unreachable!(),
                        };
                        if self.context_manager.select_split_direction(direction) {
                            self.resize_top_or_bottom_line();
                            self.mark_dirty();
                        }
                    }
                    Act::JumpToWaitingPane => {
                        self.cancel_search(clipboard);
                        self.jump_to_waiting_pane();
                    }
                    Act::SelectNextSplitOrTab => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        let old_index = self.context_manager.current_index();
                        self.context_manager.switch_to_next_split_or_tab();
                        let new_index = self.context_manager.current_index();
                        self.context_manager.switch_context_visibility(
                            &mut self.sugarloaf,
                            old_index,
                            new_index,
                        );
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SelectPrevSplitOrTab => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        let old_index = self.context_manager.current_index();
                        self.context_manager.switch_to_prev_split_or_tab();
                        let new_index = self.context_manager.current_index();
                        self.context_manager.switch_context_visibility(
                            &mut self.sugarloaf,
                            old_index,
                            new_index,
                        );
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SelectTab(tab_index) => {
                        let old_index = self.context_manager.current_index();
                        self.context_manager.select_tab(*tab_index);
                        let new_index = self.context_manager.current_index();
                        self.context_manager.switch_context_visibility(
                            &mut self.sugarloaf,
                            old_index,
                            new_index,
                        );
                        self.resize_top_or_bottom_line();
                        self.cancel_search(clipboard);
                        self.mark_dirty();
                    }
                    Act::SelectLastTab => {
                        self.cancel_search(clipboard);
                        let old_index = self.context_manager.current_index();
                        self.context_manager.select_last_tab();
                        let new_index = self.context_manager.current_index();
                        self.context_manager.switch_context_visibility(
                            &mut self.sugarloaf,
                            old_index,
                            new_index,
                        );
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SelectNextTab => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        let old_index = self.context_manager.current_index();
                        self.context_manager.switch_to_next();
                        let new_index = self.context_manager.current_index();
                        self.context_manager.switch_context_visibility(
                            &mut self.sugarloaf,
                            old_index,
                            new_index,
                        );
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::SelectNextLocalTab => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        if self
                            .context_manager
                            .select_next_local_tab(&mut self.sugarloaf)
                        {
                            self.resize_top_or_bottom_line();
                            self.mark_dirty();
                        }
                    }
                    Act::SelectPrevLocalTab => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        if self
                            .context_manager
                            .select_prev_local_tab(&mut self.sugarloaf)
                        {
                            self.resize_top_or_bottom_line();
                            self.mark_dirty();
                        }
                    }
                    Act::MoveCurrentTabToPrev => self.move_current_tab(false, clipboard),
                    Act::MoveCurrentTabToNext => self.move_current_tab(true, clipboard),
                    Act::SelectPrevTab => {
                        self.cancel_search(clipboard);
                        self.clear_selection();
                        let old_index = self.context_manager.current_index();
                        self.context_manager.switch_to_prev();
                        let new_index = self.context_manager.current_index();
                        self.context_manager.switch_context_visibility(
                            &mut self.sugarloaf,
                            old_index,
                            new_index,
                        );
                        self.resize_top_or_bottom_line();
                        self.mark_dirty();
                    }
                    Act::ReceiveChar | Act::None => (),
                    _ => (),
                }
            }
        }

        ignore_chars.unwrap_or(false)
    }

    pub fn split_right_with_config(&mut self, config: rio_backend::config::Config) {
        let previous_len = self.context_manager.current_grid_len();
        // Allocate panel id; position lands on `ContextDimension`
        // through the Taffy layout pass (`apply_taffy_layout`).
        let _ = config.margin.left;
        let rich_text_id = next_rich_text_id();
        self.context_manager.split_from_config(
            rich_text_id,
            false,
            config,
            &mut self.sugarloaf,
        );
        if self.context_manager.current_grid_len() > previous_len {
            self.context_manager.invalidate_topology_redo();
        }

        self.resize_top_or_bottom_line();
        self.mark_dirty();
    }

    pub fn split_right(&mut self) {
        let previous_len = self.context_manager.current_grid_len();
        let rich_text_id = next_rich_text_id();
        self.context_manager
            .split(rich_text_id, false, &mut self.sugarloaf);
        if self.context_manager.current_grid_len() > previous_len {
            self.context_manager.invalidate_topology_redo();
        }

        self.resize_top_or_bottom_line();
        self.mark_dirty();
    }

    pub fn split_down(&mut self) {
        let previous_len = self.context_manager.current_grid_len();
        let rich_text_id = next_rich_text_id();
        self.context_manager
            .split(rich_text_id, true, &mut self.sugarloaf);
        if self.context_manager.current_grid_len() > previous_len {
            self.context_manager.invalidate_topology_redo();
        }

        self.resize_top_or_bottom_line();
        self.mark_dirty();
    }

    pub fn clone_split_right(&mut self) {
        let rich_text_id = next_rich_text_id();
        if self
            .context_manager
            .clone_split(rich_text_id, false, &mut self.sugarloaf)
        {
            self.context_manager.invalidate_topology_redo();
            self.resize_top_or_bottom_line();
            self.mark_dirty();
        }
    }

    pub fn clone_split_down(&mut self) {
        let rich_text_id = next_rich_text_id();
        if self
            .context_manager
            .clone_split(rich_text_id, true, &mut self.sugarloaf)
        {
            self.context_manager.invalidate_topology_redo();
            self.resize_top_or_bottom_line();
            self.mark_dirty();
        }
    }

    pub fn move_divider_up(&mut self) {
        let amount = 20.0; // Default movement amount
        if self
            .context_manager
            .move_divider_up(amount, &mut self.sugarloaf)
        {
            self.mark_dirty();
        }
    }

    pub fn move_divider_down(&mut self) {
        let amount = 20.0; // Default movement amount
        if self
            .context_manager
            .move_divider_down(amount, &mut self.sugarloaf)
        {
            self.mark_dirty();
        }
    }

    pub fn move_divider_left(&mut self) {
        let amount = 40.0; // Default movement amount
        if self
            .context_manager
            .move_divider_left(amount, &mut self.sugarloaf)
        {
            self.mark_dirty();
        }
    }

    pub fn move_divider_right(&mut self) {
        let amount = 40.0; // Default movement amount
        if self
            .context_manager
            .move_divider_right(amount, &mut self.sugarloaf)
        {
            self.mark_dirty();
        }
    }

    /// "Open as Administrator". A window that already has the rights opens a
    /// tab; otherwise Windows asks before starting an administrator window.
    pub fn open_as_administrator(&mut self, clipboard: &mut Clipboard) {
        if crate::automexia::elevation::has_administrator_rights() {
            self.create_tab(clipboard);
        } else {
            self.context_manager.open_as_administrator();
        }
    }

    pub fn create_tab(&mut self, clipboard: &mut Clipboard) {
        if !self.create_tab_context() {
            return;
        }
        self.cancel_search(clipboard);
        self.mark_dirty();
    }

    /// Create and select a top-level tab whose first layout generation already
    /// matches the current window viewport.
    fn create_tab_context(&mut self) -> bool {
        let redirect = true;

        // We resize the current tab ahead to prepare the
        // dimensions to be copied to next tab.
        let old_index = self.context_manager.current_index();
        self.resize_top_or_bottom_line();

        // Update the old tab's rich text positions to reflect the new margin
        // (on Linux/Windows when hide_if_single transitions from hidden to visible)
        #[cfg(not(target_os = "macos"))]
        self.context_manager.contexts_mut()[old_index]
            .update_dimensions(&mut self.sugarloaf);

        // Allocate panel id; the layout pass handles positioning via
        // `ContextDimension` once the new tab's grid is built.
        let _ = self.context_manager.current_grid().scaled_margin.left;
        let rich_text_id = next_rich_text_id();
        let previous_len = self.context_manager.len();
        self.context_manager.add_context(redirect, rich_text_id);
        if self.context_manager.len() == previous_len {
            return false;
        }
        self.context_manager.invalidate_topology_redo();
        let new_index = self.context_manager.current_index();
        self.context_manager.switch_context_visibility(
            &mut self.sugarloaf,
            old_index,
            new_index,
        );
        // Reconcile global header margins for the new workspace tab. Pane
        // rails are reserved independently inside their owning panes.
        self.resize_top_or_bottom_line();
        true
    }

    fn relayout_current_grid(&mut self) {
        self.reconcile_grid_renderers();
        let current_dim = self.context_manager.current().dimension;
        if current_dim.font_size <= 0.0 {
            return;
        }
        let style = self.sugarloaf.style_mut();
        style.font_size = current_dim.font_size;
        style.line_height = current_dim.line_height;
        self.context_manager
            .current_grid_mut()
            .update_dimensions(&mut self.sugarloaf);
    }

    pub fn create_local_tab(&mut self, clipboard: &mut Clipboard) {
        let rich_text_id = next_rich_text_id();
        if self
            .context_manager
            .clone_local_tab(rich_text_id, &mut self.sugarloaf)
        {
            self.context_manager.invalidate_topology_redo();
            self.relayout_current_grid();
            self.clear_selection();
            self.cancel_search(clipboard);
            self.mark_dirty();
        }
    }

    pub fn close_split_or_tab(&mut self, clipboard: &mut Clipboard) {
        if self
            .context_manager
            .close_current_local_tab(&mut self.sugarloaf)
        {
            self.context_manager.invalidate_topology_redo();
            self.relayout_current_grid();
            self.clear_selection();
            self.cancel_search(clipboard);
            self.mark_dirty();
        } else if self.context_manager.current_grid_len() > 1 {
            self.clear_selection();
            self.context_manager.invalidate_topology_redo();
            self.context_manager
                .remove_current_grid(&mut self.sugarloaf);
            self.resize_top_or_bottom_line();
            self.mark_dirty();
        } else {
            self.close_window_tab(clipboard);
        }
    }

    pub fn close_tab(&mut self, clipboard: &mut Clipboard) {
        if self
            .context_manager
            .close_current_local_tab(&mut self.sugarloaf)
        {
            self.context_manager.invalidate_topology_redo();
            self.relayout_current_grid();
            self.clear_selection();
            self.cancel_search(clipboard);
            self.mark_dirty();
            return;
        }
        self.close_window_tab(clipboard);
    }

    /// Close a top-level tab in the current OS window. This is intentionally
    /// separate from pane-local tab closure so chrome hit-testing can never
    /// close the wrong scope.
    pub fn close_window_tab(&mut self, clipboard: &mut Clipboard) {
        self.clear_selection();
        self.context_manager
            .close_current_context(&mut self.sugarloaf);
        self.reconcile_grid_renderers();
        if let Some(ref mut island) = self.renderer.island {
            island.dismiss_color_picker();
        }

        self.cancel_search(clipboard);
        if self.ctx().len() <= 1 {
            // Update the remaining tab's margin and position
            // (on Linux/Windows when hide_if_single transitions to hidden)
            #[cfg(not(target_os = "macos"))]
            {
                self.resize_top_or_bottom_line();
                self.context_manager
                    .current_grid_mut()
                    .update_dimensions(&mut self.sugarloaf);
                self.mark_dirty();
            }
            return;
        }
        self.resize_top_or_bottom_line();
        self.mark_dirty();
    }

    pub fn resize_top_or_bottom_line(&mut self) {
        self.reconcile_grid_renderers();
        // Every focus change ends here, also one to a pane behind a zoom.
        self.context_manager
            .unzoom_if_focus_hidden(&mut self.sugarloaf);
        let padding_y_top = padding_top_from_config(
            &self.renderer.navigation,
            self.renderer.presentation.interface.header,
            self.renderer.margin.top,
            self.renderer.macos_use_unified_titlebar,
            self.sugarloaf.window_size().width,
            self.sugarloaf.window_size().height,
            self.sugarloaf.scale_factor(),
        );
        let padding_y_bottom = self.renderer.margin.bottom;

        let scale = self.sugarloaf.scale_factor();
        let scaled_top = padding_y_top * scale;
        let scaled_bottom = padding_y_bottom * scale;
        // The list of tabs down the side comes and goes with the window width.
        let scaled_left = (self.renderer.margin.left
            + tab_sidebar::width_for(
                &self.renderer.navigation,
                self.sugarloaf.window_size().width,
                scale,
            ))
            * scale;

        // Compare against the grid's scaled margin, the value the
        // layout actually uses. The per panel dimension margin is
        // zeroed by the taffy pass so it cannot be used as a guard.
        let current_margin = self.context_manager.current_grid().scaled_margin;
        if current_margin.top == scaled_top
            && current_margin.bottom == scaled_bottom
            && current_margin.left == scaled_left
        {
            return;
        }

        let current_dim = self.context_manager.current().dimension;
        if current_dim.font_size <= 0.0 {
            return;
        }

        let s = self.sugarloaf.style_mut();
        s.font_size = current_dim.font_size;
        s.line_height = current_dim.line_height;

        // Every tab shares the window, so every grid needs the new
        // margin and a layout pass, not just the current one.
        for context_grid in self.context_manager.contexts_mut() {
            let margin = context_grid.scaled_margin;
            context_grid.update_scaled_margin(Margin::new(
                scaled_top,
                margin.right,
                scaled_bottom,
                scaled_left,
            ));
            context_grid.update_dimensions(&mut self.sugarloaf);
        }
    }

    #[inline]
    fn search_pop_word(&mut self) {
        if let Some(regex) = self.search_state.regex_mut() {
            *regex = regex.trim_end().to_owned();
            regex.truncate(regex.rfind(' ').map_or(0, |i| i + 1));
            self.update_search();
        }
    }

    /// Go to the previous regex in the search history.
    #[inline]
    fn search_history_previous(&mut self) {
        let index = match &mut self.search_state.history_index {
            None => return,
            Some(index) if *index + 1 >= self.search_state.history.len() => return,
            Some(index) => index,
        };

        *index += 1;
        self.update_search();
    }

    /// Go to the previous regex in the search history.
    #[inline]
    fn search_history_next(&mut self) {
        let index = match &mut self.search_state.history_index {
            Some(0) | None => return,
            Some(index) => index,
        };

        *index -= 1;
        self.update_search();
    }

    #[inline]
    fn advance_search_origin(&mut self, direction: Direction) {
        // Use focused match as new search origin if available.
        if let Some(focused_match) = &self.search_state.focused_match {
            let mut terminal = self.context_manager.current_mut().terminal.lock();
            let new_origin = match direction {
                Direction::Right => {
                    focused_match.end().add(&*terminal, Boundary::None, 1)
                }
                Direction::Left => {
                    focused_match.start().sub(&*terminal, Boundary::None, 1)
                }
            };

            terminal.scroll_to_pos(new_origin);
            drop(terminal);

            self.search_state.display_offset_delta = 0;
            self.search_state.origin = new_origin;
        }

        // Search for the next match using the supplied direction.
        let search_direction =
            std::mem::replace(&mut self.search_state.direction, direction);
        self.goto_match(None);
        self.search_state.direction = search_direction;

        // If we found a match, we set the search origin right in front of it to make sure that
        // after modifications to the regex the search is started without moving the focused match
        // around.
        let focused_match = match &self.search_state.focused_match {
            Some(focused_match) => focused_match,
            None => {
                self.search_results = self.recalculate_visible_search_results();
                return;
            }
        };

        // Set new origin to the left/right of the match, depending on search direction.
        let new_origin = match self.search_state.direction {
            Direction::Right => *focused_match.start(),
            Direction::Left => *focused_match.end(),
        };

        let mut terminal = self.context_manager.current_mut().terminal.lock();

        // Store the search origin with display offset by checking how far we need to scroll to it.
        let old_display_offset = terminal.display_offset() as i32;
        terminal.scroll_to_pos(new_origin);
        let new_display_offset = terminal.display_offset() as i32;
        self.search_state.display_offset_delta = new_display_offset - old_display_offset;

        // Store origin and scroll back to the match.
        terminal.scroll_display(Scroll::Delta(-self.search_state.display_offset_delta));
        drop(terminal);
        self.search_state.origin = new_origin;
        self.search_results = self.recalculate_visible_search_results();
    }

    /// Whether we should send `ESC` due to `Alt` being pressed.
    fn alt_send_esc(&self, key: &rio_window::event::KeyEvent, text: &str) -> bool {
        #[cfg(not(target_os = "macos"))]
        let alt_send_esc = self.modifiers.state().alt_key();

        #[cfg(target_os = "macos")]
        let alt_send_esc = {
            let option_as_alt = &self.renderer.option_as_alt;
            self.modifiers.state().alt_key()
                && (option_as_alt == "both"
                    || (option_as_alt == "left"
                        && self.modifiers.lalt_state() == ModifiersKeyState::Pressed)
                    || (option_as_alt == "right"
                        && self.modifiers.ralt_state() == ModifiersKeyState::Pressed))
        };

        match key.logical_key {
            Key::Named(named) => {
                if named.to_text().is_some() {
                    alt_send_esc
                } else {
                    // Treat `Alt` as modifier for named keys without text, like ArrowUp.
                    self.modifiers.state().alt_key()
                }
            }
            _ => alt_send_esc && text.chars().count() == 1,
        }
    }

    pub fn copy_selection(&mut self, ty: ClipboardType, clipboard: &mut Clipboard) {
        let terminal = self.context_manager.current_mut().terminal.lock();
        let text = match terminal.selection_to_string().filter(|s| !s.is_empty()) {
            Some(text) => text,
            None => return,
        };
        drop(terminal);

        clipboard.set(ty, text);
    }

    /// Copy what a finished pointer gesture selected: to the primary selection,
    /// where a middle click reads it (only Linux has one), and with
    /// `copy-on-select` to the clipboard too.
    pub fn copy_finished_selection(
        &mut self,
        copy_on_select: bool,
        clipboard: &mut Clipboard,
    ) {
        self.copy_selection(ClipboardType::Selection, clipboard);
        if copy_on_select {
            self.copy_selection(ClipboardType::Clipboard, clipboard);
        }
    }

    #[inline]
    pub fn select_all(&mut self) {
        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        let start = Pos::new(terminal.grid.topmost_line(), Column(0));
        let end = Pos::new(terminal.grid.bottommost_line(), terminal.grid.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        let selection_range = selection.to_range(&terminal);
        terminal.selection = Some(selection);
        drop(terminal);

        current.set_selection(selection_range);
        self.context_manager.request_render();
    }

    #[inline]
    pub fn extend_selection(&mut self, motion: SelectionMotion) {
        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        let (anchor, had_selection) = keyboard_selection_origin(
            terminal.selection.as_ref(),
            terminal.grid.cursor.pos,
        );
        let target = terminal.selection_motion_target(anchor, motion);

        // A plain pointer click leaves an empty selection at the mouse cell.
        // It is not a keyboard anchor: discard it so Shift+Arrow always starts
        // at the terminal insertion cursor.
        if !had_selection {
            terminal.selection.take();
        }

        // A clamped motion at a grid boundary should not create an empty
        // selection or change clipboard semantics.
        if !had_selection && target == anchor {
            drop(terminal);
            current.set_selection(None);
            return;
        }

        let mut selection = terminal.selection.take().unwrap_or_else(|| {
            Selection::new(SelectionType::Simple, anchor.point, anchor.side())
        });
        selection.update(target.point, target.side());
        let selection_range = selection.to_range(&terminal);
        terminal.selection = Some(selection);
        drop(terminal);

        current.set_selection(selection_range);
        self.context_manager.request_render();
    }

    #[inline]
    pub fn clear_selection(&mut self) {
        // Clear the selection on the terminal.
        let mut terminal = self.context_manager.current_mut().terminal.lock();
        terminal.selection.take();
        drop(terminal);
        self.context_manager.current_mut().set_selection(None);
    }

    #[inline]
    fn start_selection(&mut self, ty: SelectionType, point: Pos, side: Side) {
        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        let selection = Selection::new(ty, point, side);
        let selection_range = selection.to_range(&terminal);
        terminal.selection = Some(selection);
        drop(terminal);

        // Use set_selection to trigger render
        current.set_selection(selection_range);

        // Request render to ensure it shows immediately
        self.context_manager.request_render();
    }

    #[inline]
    fn toggle_selection(
        &mut self,
        ty: SelectionType,
        side: Side,
        clipboard: &mut Clipboard,
    ) {
        let mut terminal = self.context_manager.current().terminal.lock();
        match &mut terminal.selection {
            Some(selection) if selection.ty == ty && !selection.is_empty() => {
                drop(terminal);
                self.clear_selection();
            }
            Some(selection) if !selection.is_empty() => {
                selection.ty = ty;
                drop(terminal);
                self.copy_selection(ClipboardType::Selection, clipboard);
            }
            _ => {
                let pos = terminal.vi_mode_cursor.pos;
                drop(terminal);
                self.start_selection(ty, pos, side)
            }
        }

        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        let mut selection = match terminal.selection.take() {
            Some(selection) => {
                // Make sure initial selection is not empty.
                selection
            }
            None => return,
        };

        selection.include_all();
        current.renderable_content.selection_range = selection.to_range(&terminal);
        terminal.selection = Some(selection);
        drop(terminal);
    }

    #[inline]
    pub fn update_selection(&mut self, mut pos: Pos, side: Side) {
        let is_search_active = self.search_active();
        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        let mut selection = match terminal.selection.take() {
            Some(selection) => selection,
            None => return,
        };

        // Treat motion over message bar like motion over the last line.
        pos.row = std::cmp::min(pos.row, terminal.bottommost_line());

        // Update selection.
        selection.update(pos, side);

        // Move vi cursor and expand selection.
        if terminal.mode().contains(Mode::VI) && !is_search_active {
            terminal.vi_mode_cursor.pos = pos;
            selection.include_all();
        }

        let selection_range = selection.to_range(&terminal);
        terminal.selection = Some(selection);
        drop(terminal);

        // Use set_selection to trigger render
        current.set_selection(selection_range);

        // Request render to ensure it shows immediately
        self.context_manager.request_render();
    }

    #[inline]
    /// Update hint highlighting based on mouse position and modifiers
    pub fn update_highlighted_hints(&mut self) -> bool {
        // Check if any hint configuration has matching modifiers
        let should_highlight = self.hints_config.iter().any(|hint_config| {
            hint_config.mouse.enabled && self.modifiers_match(&hint_config.mouse.mods)
        });

        let had_highlight = self
            .context_manager
            .current()
            .renderable_content
            .highlighted_hint
            .is_some();

        if !should_highlight {
            return self.clear_highlighted_hint();
        }

        let terminal = self.context_manager.current().terminal.lock();
        let display_offset = terminal.display_offset();
        let mouse_point = self.mouse_position(display_offset);

        // Find hint at mouse position
        let highlighted_hint =
            self.find_hint_at_point(&terminal, mouse_point, self.modifiers.state());
        drop(terminal);

        let current = self.context_manager.current_mut();

        if let Some(hint_match) = highlighted_hint {
            // Mark the hint range as damaged so it gets re-rendered.
            //
            // Two damage signals are required:
            // * Terminal-side: `update_selection_damage` marks the affected
            // lines so the partial render path knows what to redraw.
            // * Renderer-side: `pending_update.set_terminal_damage(Full)`
            // ensures the render loop doesn't early-exit on
            // `!pending_update.is_dirty()`
            {
                let mut terminal = current.terminal.lock();
                let display_offset = terminal.display_offset();

                let hint_range = rio_backend::selection::SelectionRange::new(
                    hint_match.start,
                    hint_match.end,
                    false,
                );
                terminal.update_selection_damage(Some(hint_range), display_offset);
            }

            current
                .renderable_content
                .pending_update
                .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
            current.renderable_content.highlighted_hint = Some(hint_match);
            true
        } else {
            if current.renderable_content.highlighted_hint.is_some() {
                let mut terminal = current.terminal.lock();
                let display_offset = terminal.display_offset();
                terminal.update_selection_damage(None, display_offset);
            }

            // Force a render so the previously-highlighted line clears.
            if had_highlight {
                current
                    .renderable_content
                    .pending_update
                    .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
            }
            current.renderable_content.highlighted_hint = None;
            had_highlight
        }
    }

    pub fn highlighted_hint(&self) -> Option<&crate::hints::HintMatch> {
        self.context_manager
            .current()
            .renderable_content
            .highlighted_hint
            .as_ref()
    }

    /// Clear a hover highlight and explicitly damage its row so actions
    /// such as Copy, which do not steal focus, repaint immediately.
    pub fn clear_highlighted_hint(&mut self) -> bool {
        let current = self.context_manager.current_mut();
        let had_highlight = current.renderable_content.highlighted_hint.is_some();
        if had_highlight {
            let mut terminal = current.terminal.lock();
            let display_offset = terminal.display_offset();
            terminal.update_selection_damage(None, display_offset);
            current
                .renderable_content
                .pending_update
                .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
        }
        current.renderable_content.highlighted_hint = None;
        had_highlight
    }

    pub fn latched_hint_still_highlighted(
        &self,
        latched: &crate::hints::HintMatch,
    ) -> bool {
        self.highlighted_hint()
            .is_some_and(|current| current.same_visible_match(latched))
    }

    pub fn open_latched_hint(
        &mut self,
        latched: crate::hints::HintMatch,
        clipboard: &mut Clipboard,
    ) {
        self.clear_highlighted_hint();
        self.execute_hint_action(&latched, clipboard);
    }

    /// Check if current modifiers match the required modifiers
    fn modifiers_match(&self, required_mods: &[String]) -> bool {
        if required_mods.is_empty() {
            return true;
        }

        let current_mods = self.modifiers.state();

        for required_mod in required_mods {
            let matches = match required_mod.as_str() {
                "Shift" => current_mods.shift_key(),
                "Control" | "Ctrl" => current_mods.control_key(),
                "Alt" => current_mods.alt_key(),
                "Super" | "Cmd" | "Command" => current_mods.super_key(),
                _ => false,
            };

            if !matches {
                return false;
            }
        }

        true
    }

    /// Find hint at the specified point
    fn find_hint_at_point(
        &self,
        terminal: &rio_backend::crosswords::Crosswords<EventProxy>,
        point: rio_backend::crosswords::pos::Pos,
        _modifiers: rio_window::keyboard::ModifiersState,
    ) -> Option<crate::hints::HintMatch> {
        // Check each enabled hint configuration
        for hint_config in &self.hints_config {
            // Check if mouse highlighting is enabled for this hint
            if !hint_config.mouse.enabled {
                continue;
            }

            // Check if current modifiers match the required modifiers for this hint
            if !self.modifiers_match(&hint_config.mouse.mods) {
                continue;
            }

            // Check hyperlinks if enabled
            if hint_config.hyperlinks {
                if let Some(hyperlink_match) =
                    self.find_hyperlink_at_point(terminal, point)
                {
                    return Some(crate::hints::HintMatch {
                        hint: hint_config.clone(),
                        ..hyperlink_match
                    });
                }
            }

            // Check regex patterns if specified
            if let Some(regex_match) =
                crate::hints::match_at(terminal, hint_config.clone(), point)
            {
                return Some(regex_match);
            }
        }

        None
    }

    /// Find hyperlink at the specified point
    fn find_hyperlink_at_point(
        &self,
        terminal: &rio_backend::crosswords::Crosswords<EventProxy>,
        point: rio_backend::crosswords::pos::Pos,
    ) -> Option<crate::hints::HintMatch> {
        let grid = &terminal.grid;

        // Check if the point is within grid bounds
        if point.row < grid.topmost_line()
            || point.row > grid.bottommost_line()
            || point.col.0 >= grid.columns()
        {
            return None;
        }

        // Look up the cell's hyperlink via the per-grid extras table.
        // Cells in the same OSC 8 span share an `extras_id`, so we
        // walk left/right comparing ids (cheap u16 compare) to find
        // the span boundaries, then look up the URI once.
        let id = terminal.cell_hyperlink_id(point.row, point.col)?;

        let mut start_col = point.col;
        let mut end_col = point.col;

        while start_col > rio_backend::crosswords::pos::Column(0) {
            let prev_col = start_col - 1;
            if terminal.cell_hyperlink_id(point.row, prev_col) == Some(id) {
                start_col = prev_col;
            } else {
                break;
            }
        }
        while end_col < grid.columns() - 1 {
            let next_col = end_col + 1;
            if terminal.cell_hyperlink_id(point.row, next_col) == Some(id) {
                end_col = next_col;
            } else {
                break;
            }
        }

        let hyperlink = terminal.cell_hyperlink(point.row, point.col)?;

        // Build a synthetic hint config so the rest of the hint
        // pipeline (highlighting, click action) treats this just like
        // a regex/url match.
        let hint_config = std::rc::Rc::new(rio_backend::config::hints::Hint {
            regex: None,
            hyperlinks: true,
            post_processing: true,
            persist: false,
            action: rio_backend::config::hints::HintAction::Action {
                action: rio_backend::config::hints::HintInternalAction::Open,
            },
            mouse: rio_backend::config::hints::HintMouse::default(),
            binding: None,
        });

        let uri = hyperlink.uri().to_string();

        Some(crate::hints::HintMatch {
            text: uri,
            start: rio_backend::crosswords::pos::Pos::new(point.row, start_col),
            end: rio_backend::crosswords::pos::Pos::new(point.row, end_col),
            hint: hint_config,
        })
    }

    /// Hand `target` to the platform's default handler.
    ///
    /// `target` comes from terminal output, so it is attacker-controlled and
    /// must never reach a shell: `cmd /c start` would treat `&` in a URL as a
    /// command separator, and on Unix a launcher gets it as a single argv
    /// entry rather than a command line.
    fn open_with_default_handler(&self, target: &str) {
        #[cfg(not(any(target_os = "macos", windows)))]
        self.exec("xdg-open", [target]);

        #[cfg(target_os = "macos")]
        self.exec("open", [target]);

        #[cfg(windows)]
        shell_execute_open(target);
    }

    pub fn exec<I, S>(&self, program: &str, args: I)
    where
        I: IntoIterator<Item = S> + Debug + Copy,
        S: AsRef<OsStr>,
    {
        #[cfg(unix)]
        {
            let main_fd = *self.ctx().current().main_fd;
            let shell_pid = &self.ctx().current().shell_pid;
            match teletypewriter::spawn_daemon(program, args, main_fd, *shell_pid) {
                Ok(_) => tracing::debug!("Configured process launched"),
                Err(_) => {
                    tracing::warn!("Unable to launch configured process")
                }
            }
        }

        #[cfg(windows)]
        {
            match teletypewriter::spawn_daemon(program, args) {
                Ok(_) => tracing::debug!("Configured process launched"),
                Err(_) => {
                    tracing::warn!("Unable to launch configured process")
                }
            }
        }
    }

    #[inline]
    /// Compute the selection scroll delta for the given mouse Y position.
    /// Returns 0 if the mouse is within the viewport, ±1 at the edges.
    /// `mouse_y` is in physical pixels (from CursorMoved position.y).
    pub fn selection_scroll_delta(&self, mouse_y: f64) -> i32 {
        let current_grid = self.context_manager.current_grid();
        let (context, margin) = current_grid.current_context_with_computed_dimension();
        let layout = context.dimension;
        // Canonical integer cell stride. line_height is already
        // baked into `cell.cell_height`; the previous code
        // multiplied by line_height again, breaking the
        // edge-of-viewport detection at line_height ≠ 1.0.
        let cell_height = layout.cell.cell_height as f64;
        let text_area_top = margin.top as f64;
        let text_area_bottom = text_area_top + layout.lines as f64 * cell_height;
        let window_height = self.sugarloaf.window_size().height as f64;

        if mouse_y < text_area_top {
            1 // scroll up (into history)
        } else if mouse_y >= window_height - cell_height && mouse_y >= text_area_bottom {
            -1 // scroll down (toward present)
        } else {
            0
        }
    }

    /// Perform one tick of selection auto-scroll.
    /// Reads mouse.raw_y to compute scroll direction.
    /// Scrolls 1 line per tick.
    pub fn selection_scroll_tick(&mut self) {
        if self.mouse.left_button_state != rio_window::event::ElementState::Pressed {
            return;
        }

        let delta = self.selection_scroll_delta(self.mouse.raw_y);
        if delta == 0 {
            return;
        }

        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        current
            .renderable_content
            .scroll_lines(&mut terminal, delta);
        drop(terminal);

        if current.renderable_content.command_rows.expanded() {
            // The new native snapshot may reveal differently wrapped headers.
            // Resolve drag coordinates after that frame publishes its map.
            self.context_manager.request_render();
            return;
        }
        // Update selection to match the new scroll position.
        let display_offset = self.display_offset();
        let point = self.mouse_position(display_offset);
        let side = self.mouse.square_side;
        self.update_selection(point, side);
    }

    #[inline]
    pub fn contains_point(&self, x: f64, y: f64) -> bool {
        let current_grid = self.context_manager.current_grid();
        let (context, margin) = current_grid.current_context_with_computed_dimension();
        let layout = context.dimension;
        // Canonical integer stride — same as the GPU paints with.
        // line_height is already baked into `cell.cell_height`; do
        // NOT multiply again here.
        let cell_w = layout.cell.cell_width as f64;
        let cell_h = layout.cell.cell_height as f64;
        let left = margin.left as f64;
        let top = margin.top as f64;
        x > left
            && x <= left + layout.columns as f64 * cell_w
            && y > top
            && y <= top + layout.lines as f64 * cell_h
    }

    #[inline]
    pub fn side_by_pos(&self, x: f64) -> Side {
        let current_grid = self.context_manager.current_grid();
        let (_, margin) = current_grid.current_context_with_computed_dimension();
        let current_context = self.context_manager.current();
        let layout = current_context.dimension;

        crate::mouse::calculate_side_by_pos(
            x,
            margin.left,
            layout.cell.cell_width,
            layout.width,
        )
    }

    #[inline]
    fn has_nonempty_selection(&self) -> bool {
        let terminal = self.context_manager.current().terminal.lock();
        terminal
            .selection_to_string()
            .is_some_and(|text| !text.is_empty())
    }

    #[inline]
    pub fn selection_is_empty(&self) -> bool {
        self.context_manager
            .current()
            .renderable_content
            .selection_range
            .is_none()
    }

    /// Chooses the highlighted row: what Enter and a click do.
    pub fn choose_palette_row(&mut self, clipboard: &mut Clipboard) {
        self.activate_palette_selection(clipboard);
        self.finish_action_copy(clipboard);
    }

    /// One activation owner for pointer and keyboard. Navigation and empty
    /// results cannot fall through into command execution or PTY input.
    pub fn activate_palette_selection(&mut self, clipboard: &mut Clipboard) {
        use crate::renderer::command_palette::PaletteAction;
        use automexia_ui_model::quick_save::ACCEPT_TEXT_CONTROL_ID;
        if self.renderer.command_palette.activate_navigation() {
            return;
        }
        if self.renderer.command_palette.is_action_text() {
            match self.renderer.command_palette.selected_action_control() {
                Some(control) if control != ACCEPT_TEXT_CONTROL_ID => {
                    self.quick_action_control(&control);
                }
                _ => {
                    self.submit_action_field(self.renderer.command_palette.query.clone())
                }
            }
            return;
        }
        if let Some(control) = self.renderer.command_palette.selected_action_control() {
            self.quick_action_control(&control);
            return;
        }
        if let Some((target, action)) =
            self.renderer.command_palette.selected_last_command_action()
        {
            self.apply_last_command_action(target, action, clipboard);
        } else if self.renderer.command_palette.is_action_placeholder() {
            self.submit_action_placeholder(self.renderer.command_palette.query.clone());
        } else if let Some(id) =
            self.renderer.command_palette.get_selected_action_item_id()
        {
            self.use_action(&id, automexia_ui_model::quick_use::ActionUse::Insert);
        } else if let Some(id) = self.renderer.command_palette.get_review_manage() {
            self.manage_reviewed_action(&id);
        } else if let Some(choice) = self.renderer.command_palette.get_review_choice() {
            self.apply_reviewed_action(choice, clipboard);
        } else if self.renderer.command_palette.is_whats_new() {
            self.renderer.command_palette.set_enabled(false);
        } else if let Some(font) = self.renderer.command_palette.get_selected_font() {
            clipboard.set(rio_backend::clipboard::ClipboardType::Clipboard, font);
            self.renderer.command_palette.set_enabled(false);
        } else if let Some(id) = self.renderer.command_palette.get_selected_market_id() {
            match crate::automexia::runtime::toggle(&id) {
                Ok(_) => {
                    self.renderer
                        .command_palette
                        .enter_market_mode(crate::automexia::runtime::market_items());
                    self.context_manager.extension_inventory_changed();
                }
                Err(_) => tracing::warn!("extension activation change failed"),
            }
        } else {
            let action = self.renderer.command_palette.get_selected_action();
            let parent = action
                .and_then(|action| self.renderer.command_palette.menu_origin(action));
            match action {
                Some(PaletteAction::OpenMarket) => self.open_extension_marketplace(),
                Some(PaletteAction::OpenActions) => self.open_action_center(),
                Some(PaletteAction::ListFonts) => self.open_font_browser(),
                Some(action) => {
                    self.renderer.command_palette.set_enabled(false);
                    self.execute_palette_action(action, clipboard);
                }
                None => {}
            }
            if action.is_some() {
                self.renderer.command_palette.remember_menu_origin(parent);
            }
        }
    }

    // return true if the click was handled by the island
    #[inline]
    pub fn handle_palette_click(&mut self, clipboard: &mut Clipboard) -> bool {
        if !self.renderer.command_palette.is_enabled() {
            return false;
        }

        let scale_factor = self.sugarloaf.scale_factor();
        let window_size = self.sugarloaf.window_size();
        let window_width = window_size.width;
        let mouse_x = self.mouse.x as f32 / scale_factor;
        let mouse_y = self.mouse.y as f32 / scale_factor;

        let dimensions = (window_width, window_size.height, scale_factor);
        if self
            .renderer
            .command_palette
            .shortcut_editor_click(mouse_x, mouse_y, dimensions)
        {
            if self.renderer.command_palette.has_shortcut_change() {
                self.context_manager.request_shortcut_edit();
            }
            self.mark_dirty();
            return true;
        }
        if self.renderer.command_palette.shortcut_badge_click(
            &mut self.sugarloaf,
            mouse_x,
            mouse_y,
            dimensions,
            matches!(self.mouse.click_state, ClickState::DoubleClick),
        ) {
            self.mark_dirty();
            return true;
        }
        if self.renderer.command_palette.back_click_hit(
            mouse_x,
            mouse_y,
            (window_width, window_size.height, scale_factor),
        ) {
            self.back_from_palette();
            self.mark_dirty();
            return true;
        }
        // The ESC badge does what the key does.
        if self
            .renderer
            .command_palette
            .esc_click_hit(mouse_x, mouse_y, dimensions)
        {
            if !self.leave_action_detail() {
                self.renderer.command_palette.set_enabled(false);
            }
            self.mark_dirty();
            return true;
        }

        match self.renderer.command_palette.hit_test(
            mouse_x,
            mouse_y,
            window_width,
            window_size.height,
            scale_factor,
        ) {
            Ok(Some(index)) => {
                self.renderer.command_palette.selected_index = index;
                // A click in something to read must not take it away.
                let on_mark = self
                    .renderer
                    .command_palette
                    .details_mark_hit(mouse_x, dimensions);
                if on_mark && self.show_highlighted_action() {
                    // The `›` of an action opens its page; the row uses it.
                } else if !self.renderer.command_palette.is_whats_new() {
                    self.choose_palette_row(clipboard);
                }
                self.mark_dirty();
                true
            }
            Ok(None) => {
                // Clicked inside palette but not on a result (e.g. input area)
                true
            }
            Err(()) => {
                // Clicked outside — close palette
                self.renderer.command_palette.set_enabled(false);
                self.mark_dirty();
                true
            }
        }
    }

    #[inline]
    pub fn handle_search_click(&mut self, clipboard: &mut Clipboard) -> bool {
        if !self.renderer.search.is_active() {
            return false;
        }

        let scale_factor = self.sugarloaf.scale_factor();
        let mouse_x = self.mouse.x as f32 / scale_factor;
        let mouse_y = self.mouse.y as f32 / scale_factor;

        match self.renderer.search.hit_test(mouse_x, mouse_y) {
            Ok(Some(action)) => {
                use crate::renderer::search::SearchOverlayAction;
                match action {
                    SearchOverlayAction::SelectScope(kind) => {
                        self.switch_active_search_scope(
                            self.search_scope_for_kind(kind),
                            SearchFocusTarget::Query,
                        );
                    }
                    SearchOverlayAction::Toggle(toggle) => {
                        self.renderer.search.refocus_query();
                        self.toggle_search_option(toggle);
                    }
                    SearchOverlayAction::Next => {
                        self.advance_search_origin(self.search_state.direction);
                    }
                    SearchOverlayAction::Previous => {
                        let direction = self.search_state.direction.opposite();
                        self.advance_search_origin(direction);
                    }
                    SearchOverlayAction::Close => {
                        self.cancel_search(clipboard);
                        self.resize_top_or_bottom_line();
                    }
                }
                self.mark_dirty();
                true
            }
            Ok(None) => {
                // Clicked inside overlay but not on a button (input area)
                true
            }
            Err(()) => {
                // Clicked outside — don't close search, just pass through
                false
            }
        }
    }

    #[inline]
    pub fn handle_assistant_click(&mut self) -> bool {
        if !self.renderer.assistant.is_active() {
            return false;
        }

        let scale_factor = self.sugarloaf.scale_factor();
        let window_size = self.sugarloaf.window_size();
        let window_width = window_size.width;
        let mouse_x = self.mouse.x as f32 / scale_factor;
        let mouse_y = self.mouse.y as f32 / scale_factor;

        match self.renderer.assistant.hit_test(
            mouse_x,
            mouse_y,
            (window_width, window_size.height, scale_factor),
        ) {
            Ok(Some(action)) => {
                use crate::renderer::assistant::AssistantOverlayAction;
                match action {
                    AssistantOverlayAction::Close => {
                        self.renderer.assistant.clear();
                    }
                    AssistantOverlayAction::OpenDocs => {
                        Self::open_docs_url();
                    }
                }
                self.mark_dirty();
                true
            }
            Ok(None) => {
                // Clicked inside overlay but not on a button
                true
            }
            Err(()) => {
                // Clicked outside — close the assistant overlay
                self.renderer.assistant.clear();
                self.mark_dirty();
                true
            }
        }
    }

    pub fn handle_compatibility_inspector_click(&mut self) -> bool {
        if !self.renderer.compatibility_inspector.is_active() {
            return false;
        }

        let scale = self.sugarloaf.scale_factor();
        let size = self.sugarloaf.window_size();
        let dimensions = (size.width, size.height, scale);
        let mouse_x = self.mouse.x as f32 / scale;
        let mouse_y = self.mouse.y as f32 / scale;
        match self
            .renderer
            .compatibility_inspector
            .hit_test(mouse_x, mouse_y, dimensions)
        {
            Ok(Some(action)) => {
                use crate::renderer::compatibility_inspector::CompatibilityInspectorAction;
                match action {
                    CompatibilityInspectorAction::Close => {
                        self.renderer.compatibility_inspector.set_visibility("hide");
                    }
                    CompatibilityInspectorAction::RestoreNewest => {
                        if self.context_manager.undo_topology(&mut self.sugarloaf) {
                            self.resize_top_or_bottom_line();
                        }
                        self.publish_compatibility_inspector();
                    }
                    CompatibilityInspectorAction::ClearParked => {
                        self.renderer
                            .compatibility_inspector
                            .request_clear_confirmation();
                    }
                    CompatibilityInspectorAction::ConfirmClearParked => {
                        self.context_manager.clear_parked_topologies();
                        self.renderer
                            .compatibility_inspector
                            .cancel_clear_confirmation();
                        self.publish_compatibility_inspector();
                    }
                }
                self.mark_dirty();
                true
            }
            Ok(None) => true,
            Err(()) => {
                self.renderer.compatibility_inspector.set_visibility("hide");
                self.mark_dirty();
                true
            }
        }
    }

    pub(crate) fn open_docs_url() {
        let url = "https://github.com/AmjedAllaya/automexia/tree/main/docs";
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("open").arg(url).spawn();
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = std::process::Command::new("xdg-open").arg(url).spawn();
        }
        #[cfg(windows)]
        shell_execute_open(url);
    }

    pub fn handle_scrollbar_click(&mut self) -> bool {
        let scale_factor = self.sugarloaf.scale_factor();
        let mouse_x = self.mouse.x as f32 / scale_factor;
        let mouse_y = self.mouse.y as f32 / scale_factor;

        let grid = self.context_manager.current_grid_mut();
        let grid_margin = (grid.scaled_margin.left, grid.scaled_margin.top);

        let item = match grid.current_item() {
            Some(item) => item,
            None => return false,
        };

        let panel_rect = crate::layout::pane_terminal_rect_with_footer(
            item.layout_rect,
            scale_factor,
            item.tab_count(),
            self.renderer.presentation.interface.footer,
        );
        let rich_text_id = item.context().rich_text_id;

        let terminal = item.context().terminal.lock();
        let (display_offset, history_size) = item
            .context()
            .renderable_content
            .command_rows
            .scrollbar(terminal.display_offset(), terminal.history_size());
        let screen_lines = terminal.screen_lines();
        drop(terminal);

        if let Some((grab_offset, geom)) = self.renderer.scrollbar.hit_test(
            mouse_x,
            mouse_y,
            panel_rect,
            scale_factor,
            display_offset,
            history_size,
            screen_lines,
            grid_margin,
        ) {
            self.renderer.scrollbar.start_drag(
                rich_text_id,
                grab_offset,
                &geom,
                history_size,
            );

            // If clicked on track (not on thumb), jump-scroll to that position
            if grab_offset.is_none() {
                if let Some(new_offset) = self.renderer.scrollbar.drag_update(mouse_y) {
                    self.scrollbar_to_offset(new_offset);
                }
            }
            self.mark_dirty();
            true
        } else {
            false
        }
    }

    pub fn handle_scrollbar_drag(&mut self, mouse_y: f32) -> bool {
        if !self.renderer.scrollbar.is_dragging() {
            return false;
        }

        if let Some(new_offset) = self.renderer.scrollbar.drag_update(mouse_y) {
            self.scrollbar_to_offset(new_offset);
            self.mark_dirty();
        }
        true
    }

    fn scrollbar_to_offset(&mut self, offset: usize) {
        let current = self.context_manager.current_mut();
        let mut terminal = current.terminal.lock();
        let previous = current
            .renderable_content
            .command_rows
            .scrollbar(terminal.display_offset(), terminal.history_size())
            .0;
        let delta = (offset as i64 - previous as i64)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        current
            .renderable_content
            .scroll_lines(&mut terminal, delta);
    }

    pub fn handle_scrollbar_release(&mut self) {
        self.renderer.scrollbar.end_drag();
    }

    pub fn is_hovering_scrollbar(&self) -> bool {
        if !self.renderer.scrollbar.is_enabled() {
            return false;
        }
        let scale_factor = self.sugarloaf.scale_factor();
        let mouse_x = self.mouse.x as f32 / scale_factor;
        let mouse_y = self.mouse.y as f32 / scale_factor;

        let grid = self.context_manager.current_grid();
        let grid_margin = (grid.scaled_margin.left, grid.scaled_margin.top);

        let item = match grid.current_item() {
            Some(item) => item,
            None => return false,
        };

        let panel_rect = crate::layout::pane_terminal_rect_with_footer(
            item.layout_rect,
            scale_factor,
            item.tab_count(),
            self.renderer.presentation.interface.footer,
        );

        let terminal = item.context().terminal.lock();
        let (display_offset, history_size) = item
            .context()
            .renderable_content
            .command_rows
            .scrollbar(terminal.display_offset(), terminal.history_size());
        let screen_lines = terminal.screen_lines();
        drop(terminal);

        self.renderer
            .scrollbar
            .hit_test(
                mouse_x,
                mouse_y,
                panel_rect,
                scale_factor,
                display_offset,
                history_size,
                screen_lines,
                grid_margin,
            )
            .is_some()
    }

    #[inline]
    fn island_tab_layout(&self, num_tabs: usize) -> TabStripLayout {
        let max_tab_width = self
            .renderer
            .island
            .as_ref()
            .map(|island| island.max_tab_width)
            .unwrap_or_else(rio_backend::config::navigation::default_max_tab_width);
        let window_size = self.sugarloaf.window_size();
        if let Some(island) = self.renderer.island.as_ref() {
            return island.tab_strip_layout(
                window_size.width,
                window_size.height,
                self.sugarloaf.scale_factor(),
                num_tabs,
                max_tab_width,
            );
        }
        island::tab_strip_layout_for_viewport(
            window_size.width,
            window_size.height,
            self.sugarloaf.scale_factor(),
            num_tabs,
            max_tab_width,
        )
    }

    #[inline]
    pub fn chrome_header_height_px(&self) -> f64 {
        let size = self.sugarloaf.window_size();
        let scale = self.sugarloaf.scale_factor();
        (island::chrome_metrics(
            size.width,
            size.height,
            scale,
            self.renderer.presentation.interface.header,
        )
        .header_height
            * scale) as f64
    }

    #[cfg(target_os = "macos")]
    pub fn start_window_drag(&mut self, window: &rio_window::window::Window) {
        self.mouse.left_button_state = ElementState::Released;
        let _ = window.drag_window();
    }

    fn on_chrome_press(
        &mut self,
        window: &rio_window::window::Window,
        prev: Option<ChromePress>,
    ) {
        let window_origin = window.outer_position().ok();
        let double = matches!(self.mouse.click_state, ClickState::DoubleClick)
            && prev.is_some_and(|p| p.validates_double_click(window_origin));
        if double {
            let is_maximized = window.is_maximized();
            window.set_maximized(!is_maximized);
            return;
        }

        self.last_chrome_press = Some(ChromePress {
            window_origin,
            at: std::time::Instant::now(),
        });
        #[cfg(target_os = "macos")]
        if self.allow_manual_dragging {
            self.start_window_drag(window);
        }
        #[cfg(not(target_os = "macos"))]
        if self.custom_chrome {
            self.mouse.left_button_state = ElementState::Released;
            let _ = window.drag_window();
        }
    }

    #[inline]
    pub fn take_chrome_press(&mut self) -> Option<ChromePress> {
        self.last_chrome_press.take()
    }

    /// Update search hover using physical pointer coordinates. The first return
    /// value means the pointer is over the complete search surface and all
    /// underlying pane/chrome handling must stop; the second reports repaint.
    pub fn update_search_hover(&mut self, mouse_x: f64, mouse_y: f64) -> (bool, bool) {
        let scale = self.sugarloaf.scale_factor().max(f32::EPSILON);
        let logical_x = mouse_x as f32 / scale;
        let logical_y = mouse_y as f32 / scale;
        let changed = self.renderer.search.hover(logical_x, logical_y);
        let over_surface = self
            .renderer
            .search
            .pointer_is_over_surface(logical_x, logical_y);
        (over_surface, changed)
    }

    fn is_close_press_tail(&self, x_unscaled: f32) -> bool {
        const CLOSE_TAIL_SLOP: f32 = 16.0;
        self.last_close_press.is_some_and(|(at, press_x)| {
            at.elapsed() <= crate::constants::MULTI_CLICK_THRESHOLD
                && (x_unscaled - press_x).abs() <= CLOSE_TAIL_SLOP
        })
    }

    fn apply_close_hover(&mut self, hover: bool) -> bool {
        let changed = self
            .renderer
            .island
            .as_mut()
            .is_some_and(|island| island.set_close_hover(hover));
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub fn update_close_button_hover(&mut self, mouse_x: f64, mouse_y: f64) -> bool {
        let num_tabs = self.context_manager.len();
        let scale_factor = self.sugarloaf.scale_factor();

        let hovering = num_tabs > 1
            && self.tab_list_width() == 0.0
            && self.renderer.island_visible(num_tabs)
            && mouse_y <= self.chrome_header_height_px()
            && island::close_button_hit(
                &self.island_tab_layout(num_tabs),
                self.context_manager.current_index(),
                mouse_x as f32 / scale_factor,
            );

        self.apply_close_hover(hovering)
    }

    #[inline]
    pub fn clear_close_button_hover(&mut self) -> bool {
        self.apply_close_hover(false)
    }

    fn local_tab_action_at_pointer(
        &self,
        mouse_x: f32,
        mouse_y: f32,
    ) -> Option<LocalTabAction> {
        let scale = self.sugarloaf.scale_factor();
        let grid = self.context_manager.current_grid();
        let key = grid.find_context_at_position(mouse_x, mouse_y)?;
        let item = grid.contexts().get(&key)?;
        self.renderer.island.as_ref()?.local_tab_action_at(
            item.layout_rect,
            [grid.scaled_margin.left, grid.scaled_margin.top],
            scale,
            item.tab_count(),
            mouse_x,
            mouse_y,
        )
    }

    pub fn is_hovering_local_tab_rail(&self, mouse_x: f64, mouse_y: f64) -> bool {
        let scale = self.sugarloaf.scale_factor();
        let grid = self.context_manager.current_grid();
        let Some(key) = grid.find_context_at_position(mouse_x as f32, mouse_y as f32)
        else {
            return false;
        };
        let Some(item) = grid.contexts().get(&key) else {
            return false;
        };
        self.renderer.island.as_ref().is_some_and(|island| {
            island.local_tab_rail_contains(
                item.layout_rect,
                [grid.scaled_margin.left, grid.scaled_margin.top],
                scale,
                item.tab_count(),
                mouse_x as f32,
                mouse_y as f32,
            )
        })
    }

    pub fn update_chrome_action_hover(&mut self, mouse_x: f64, mouse_y: f64) -> bool {
        let scale_factor = self.sugarloaf.scale_factor();
        let window_size = self.sugarloaf.window_size();
        let window_width = window_size.width;
        let num_tabs = self.context_manager.len();
        let over_local_rail = self.is_hovering_local_tab_rail(mouse_x, mouse_y);
        let action = if over_local_rail {
            None
        } else {
            self.renderer.island.as_ref().and_then(|island| {
                island.chrome_action_at(
                    window_width,
                    window_size.height,
                    scale_factor,
                    num_tabs,
                    mouse_x as f32 / scale_factor,
                    mouse_y as f32 / scale_factor,
                )
            })
        };
        let changed = self
            .renderer
            .island
            .as_mut()
            .is_some_and(|island| island.set_chrome_hover(action));
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub fn clear_chrome_action_hover(&mut self) -> bool {
        let changed = self
            .renderer
            .island
            .as_mut()
            .is_some_and(|island| island.set_chrome_hover(None));
        if changed {
            self.mark_dirty();
        }
        changed
    }

    /// Whether anything on screen is decided by the clock at draw time and has
    /// no schedule of its own: a progress bar that expires when its source goes
    /// quiet, and the timed quit notice. The footer clock, DevOps refresh and
    /// animations schedule their own frames. The periodic tick keeps a safety
    /// repaint for any surface that is not listed here.
    pub fn has_time_driven_surface(&self) -> bool {
        self.renderer
            .island
            .as_ref()
            .is_some_and(|island| island.has_progress())
            || self.renderer.confirm_quit.is_active()
            || self.renderer.confirm_quit.has_notice()
    }

    #[inline]
    pub fn is_hovering_session_footer(&self, mouse_x: f64, mouse_y: f64) -> bool {
        let scale = self.sugarloaf.scale_factor().max(f32::EPSILON);
        session_footer::hit_test(
            &self.context_manager,
            mouse_x as f32 / scale,
            mouse_y as f32 / scale,
            scale,
        )
        .is_some()
    }

    /// A footer is passive session status. Clicking it only focuses its pane
    /// and never triggers search, scrolling, or another terminal command.
    pub fn handle_session_footer_click(&mut self) -> bool {
        let scale = self.sugarloaf.scale_factor().max(f32::EPSILON);
        let Some(hit) = session_footer::hit_test(
            &self.context_manager,
            self.mouse.x as f32 / scale,
            self.mouse.y as f32 / scale,
            scale,
        ) else {
            return false;
        };

        if self.context_manager.current_route() != hit.route_id {
            let _ = self.select_current_based_on_mouse();
            self.context_manager.select_route_from_current_grid();
        }

        self.mark_dirty();
        true
    }

    pub fn handle_tab_appearance_picker_click(&mut self) -> bool {
        if !self.renderer.navigation.is_enabled() {
            return false;
        }
        let scale = self.sugarloaf.scale_factor();
        let size = self.sugarloaf.window_size();
        let num_tabs = self.context_manager.len();
        let Some(island) = self.renderer.island.as_mut() else {
            return false;
        };
        if !island.is_color_picker_open() {
            return false;
        }
        let consumed = island.handle_color_picker_click(
            self.mouse.x as f32,
            self.mouse.y as f32,
            (size.width, size.height, scale),
            num_tabs,
            &mut self.context_manager,
        );
        if consumed {
            self.open_requested_tab_color();
            self.mark_dirty();
        }
        consumed
    }

    /// "Set Tab Color": the current tab's menu, or the full color editor where
    /// there is no tab strip or no room for the menu.
    pub(crate) fn open_current_tab_menu(&mut self) {
        if !self.open_menu_on_current_tab() {
            self.open_tab_color_editor(self.context_manager.current_index());
        }
        self.mark_dirty();
    }

    /// "Rename Tab": the same menu, where typing edits the name. The tab strip
    /// shows the name, so without the strip there is nothing to rename.
    pub(crate) fn open_current_tab_rename(&mut self) {
        if self.open_menu_on_current_tab() {
            self.mark_dirty();
        }
    }

    /// False when the current tab has no visible strip to anchor its menu to,
    /// or the window cannot show the whole menu.
    fn open_menu_on_current_tab(&mut self) -> bool {
        let index = self.context_manager.current_index();
        let scale = self.sugarloaf.scale_factor();
        let size = self.sugarloaf.window_size();
        let shown = self.renderer.navigation.is_enabled()
            && self.renderer.island_visible(self.context_manager.len())
            && self.renderer.island.as_ref().is_some_and(|island| {
                island.tab_menu_fits((size.width, size.height, scale))
            });
        if !shown {
            return false;
        }
        if let Some(island) = self.renderer.island.as_mut() {
            island.open_color_picker(index, &mut self.context_manager);
        }
        true
    }

    /// Move the current window tab one place along the strip, wrapping at
    /// either end.
    pub(crate) fn move_current_tab(&mut self, forward: bool, clipboard: &mut Clipboard) {
        self.cancel_search(clipboard);
        self.clear_selection();
        let old_index = self.context_manager.current_index();
        if forward {
            self.context_manager.move_current_to_next();
        } else {
            self.context_manager.move_current_to_prev();
        }
        let new_index = self.context_manager.current_index();
        self.context_manager.switch_context_visibility(
            &mut self.sugarloaf,
            old_index,
            new_index,
        );
        let tab_width = self.island_tab_layout(self.context_manager.len()).tab_width;
        if let Some(ref mut island) = self.renderer.island {
            island.remap_tab_swap(old_index, new_index, tab_width);
        }
        self.mark_dirty();
    }

    /// Bring back the most recently closed window tab while it is retained.
    pub(crate) fn reopen_closed_tab(&mut self, clipboard: &mut Clipboard) {
        self.cancel_search(clipboard);
        self.clear_selection();
        if let Some(ref mut island) = self.renderer.island {
            island.dismiss_color_picker();
        }
        if self.context_manager.undo_topology(&mut self.sugarloaf) {
            self.resize_top_or_bottom_line();
        } else {
            self.reconcile_grid_renderers();
        }
        self.mark_dirty();
    }

    /// Fill the tab with the selected pane, or show every pane again.
    pub(crate) fn toggle_split_zoom(&mut self) {
        if self.context_manager.toggle_split_zoom(&mut self.sugarloaf) {
            self.resize_top_or_bottom_line();
            self.mark_dirty();
        }
    }

    /// Give the panes of the current tab equal sizes.
    pub(crate) fn equalize_splits(&mut self) {
        if self.context_manager.equalize_splits(&mut self.sugarloaf) {
            self.resize_top_or_bottom_line();
            self.mark_dirty();
        }
    }

    pub fn handle_island_click(
        &mut self,
        window: &rio_window::window::Window,
        clipboard: &mut Clipboard,
        is_right_click: bool,
        chrome_press: Option<ChromePress>,
    ) -> bool {
        // Only handle if navigation is enabled
        if !self.renderer.navigation.is_enabled() {
            return false;
        }

        let mouse_x = self.mouse.x;
        let mouse_y = self.mouse.y;

        let scale_factor = self.sugarloaf.scale_factor();
        let island_height_px = self.chrome_header_height_px();

        let window_size = self.sugarloaf.window_size();
        let window_width = window_size.width;
        let num_tabs = self.context_manager.len();
        let island_visible = self.renderer.island_visible(num_tabs);
        let over_local_rail = self.is_hovering_local_tab_rail(mouse_x, mouse_y);

        if !is_right_click {
            let local_action =
                self.local_tab_action_at_pointer(mouse_x as f32, mouse_y as f32);
            if let Some(action) = local_action {
                // The action belongs to the pane under the pointer, not
                // necessarily the pane that was selected before this click.
                let _ = self.select_current_based_on_mouse();
                let changed = match action {
                    LocalTabAction::Select(index) => self
                        .context_manager
                        .select_local_tab(index, &mut self.sugarloaf),
                    LocalTabAction::Close(index) => {
                        let route = self
                            .context_manager
                            .current_grid()
                            .current_item()
                            .and_then(|item| item.context_at(index))
                            .map(|context| context.route_id);
                        if let Some(route) = route {
                            self.request_close(CloseRequest::LocalTab(route), clipboard);
                        }
                        false
                    }
                    LocalTabAction::New => {
                        self.create_local_tab(clipboard);
                        true
                    }
                };
                if changed {
                    self.clear_selection();
                    self.cancel_search(clipboard);
                    self.mark_dirty();
                }
                return true;
            }
            let logical_y = mouse_y as f32 / scale_factor;
            let action = (!over_local_rail)
                .then(|| {
                    self.renderer.island.as_ref().and_then(|island| {
                        island.chrome_action_at(
                            window_width,
                            window_size.height,
                            scale_factor,
                            num_tabs,
                            mouse_x as f32 / scale_factor,
                            logical_y,
                        )
                    })
                })
                .flatten();
            if let Some(action) = action {
                match action {
                    ChromeAction::NewTab => self.create_tab(clipboard),
                    ChromeAction::OpenPalette => {
                        self.renderer.command_palette.set_enabled(true)
                    }
                    ChromeAction::Minimize
                    | ChromeAction::Maximize
                    | ChromeAction::CloseWindow => {
                        if let Some(island) = self.renderer.island.as_mut() {
                            island.set_chrome_pressed(Some(action));
                        }
                    }
                }
                self.mark_dirty();
                return true;
            }
        }

        // Empty space inside a pane tab rail is pane chrome, never terminal
        // input or a window-drag target.
        if over_local_rail {
            return true;
        }

        if let Some(ref mut island) = self.renderer.island {
            if island.is_color_picker_open() {
                let consumed = island.handle_color_picker_click(
                    mouse_x as f32,
                    mouse_y as f32,
                    (window_width, window_size.height, scale_factor),
                    num_tabs,
                    &mut self.context_manager,
                );
                if consumed {
                    self.open_requested_tab_color();
                    self.mark_dirty();
                    return true;
                }
            }
        }

        // Everything in the list of tabs down the side ends there.
        if self.over_tab_sidebar() {
            self.click_tab_sidebar(clipboard, is_right_click);
            return true;
        }

        // Check if click is within island height
        if mouse_y > island_height_px {
            // Close picker if clicking outside
            if let Some(ref mut island) = self.renderer.island {
                if island.is_color_picker_open() {
                    island.close_color_picker(&mut self.context_manager);
                    self.mark_dirty();
                }
            }
            return false;
        }

        let mouse_x_unscaled = mouse_x as f32 / scale_factor;

        // Native controls can hide the single-tab strip; application
        // controls retain the same painted and interactive header.
        // Nothing to click on, so let the caller route the event to the
        // grid for selection / double-click maximize at the OS title bar.
        if !island_visible {
            // …unless a ×-close just hid the strip (2 tabs → 1 with
            // hide-if-single): the tail press of a double-click on the
            // × would otherwise leak into the terminal as a selection,
            // or start a window drag via the band fallback.
            if self.is_close_press_tail(mouse_x_unscaled) {
                return true;
            }
            return false;
        }

        // With the tabs down the side, the rest of the header only moves the
        // window.
        if self.tab_list_width() > 0.0 {
            if !is_right_click {
                self.on_chrome_press(window, chrome_press);
            }
            return true;
        }

        let layout = self.island_tab_layout(num_tabs);
        let x_in_tabs = mouse_x_unscaled - layout.left_margin;

        if !is_right_click
            && self.is_close_press_tail(mouse_x_unscaled)
            && !island::close_button_hit(
                &layout,
                self.context_manager.current_index(),
                mouse_x_unscaled,
            )
        {
            return true;
        }

        // A lone tab is drawn as a title centred across the strip rather than
        // an island in the first slot, so the whole strip belongs to it and a
        // right-click anywhere on it should reach that tab. The left margin
        // (traffic lights on macOS) stays outside either way.
        let past_last_tab = num_tabs > 1 && x_in_tabs >= layout.tabs_width;
        if x_in_tabs < 0.0 || past_last_tab {
            if !is_right_click {
                self.on_chrome_press(window, chrome_press);
            }
            return true;
        }

        // `.min` guards the float edge where x_in_tabs / tab_width
        // lands exactly on num_tabs despite x_in_tabs < tabs_width.
        let clicked_tab = ((x_in_tabs / layout.tab_width) as usize).min(num_tabs - 1);

        #[cfg(target_os = "macos")]
        if !is_right_click && self.modifiers.state().super_key() {
            if self.allow_manual_dragging {
                self.start_window_drag(window);
            }
            return true;
        }

        // Right-click or Control + left-click → toggle color picker for that tab
        if is_right_click || self.modifiers.state().control_key() {
            if let Some(ref mut island) = self.renderer.island {
                island.toggle_color_picker(clicked_tab, &mut self.context_manager);
                self.mark_dirty();
            }
            return true;
        }

        if num_tabs == 1 {
            self.on_chrome_press(window, chrome_press);
            return true;
        }

        if clicked_tab == self.context_manager.current_index()
            && island::close_button_hit(&layout, clicked_tab, mouse_x_unscaled)
        {
            self.stop_hint_mode_if_active();
            self.last_close_press = Some((std::time::Instant::now(), mouse_x_unscaled));
            self.request_close(CloseRequest::WindowTab, clipboard);
            return true;
        }

        if clicked_tab != self.context_manager.current_index() {
            self.stop_hint_mode_if_active();
            self.cancel_search(clipboard);
            self.clear_selection();
            let old_index = self.context_manager.current_index();
            self.context_manager.set_current(clicked_tab);
            let new_index = self.context_manager.current_index();
            self.context_manager.switch_context_visibility(
                &mut self.sugarloaf,
                old_index,
                new_index,
            );
            self.resize_top_or_bottom_line();

            self.mark_dirty();
        }

        if let Some(ref mut island) = self.renderer.island {
            if island.is_color_picker_open() {
                island.close_color_picker(&mut self.context_manager);
                self.mark_dirty();
            }
        }

        #[cfg(target_os = "macos")]
        let can_reorder = self.allow_manual_dragging;
        #[cfg(not(target_os = "macos"))]
        let can_reorder = true;
        if num_tabs > 1 && can_reorder {
            if let Some(ref mut island) = self.renderer.island {
                let tab_left = layout.left_margin + clicked_tab as f32 * layout.tab_width;
                island.start_drag(
                    clicked_tab,
                    mouse_x_unscaled - tab_left,
                    mouse_x_unscaled,
                );
            }
        }

        true
    }

    pub fn handle_window_control_release(
        &mut self,
        window: &rio_window::window::Window,
    ) -> bool {
        let Some(pressed) = self
            .renderer
            .island
            .as_mut()
            .and_then(|island| island.take_chrome_pressed())
        else {
            return false;
        };

        let scale = self.sugarloaf.scale_factor();
        let size = self.sugarloaf.window_size();
        let num_tabs = self.context_manager.len();
        let released_over = self.renderer.island.as_ref().and_then(|island| {
            island.chrome_action_at(
                size.width,
                size.height,
                scale,
                num_tabs,
                self.mouse.x as f32 / scale,
                self.mouse.y as f32 / scale,
            )
        });

        if island::window_control_release_matches(pressed, released_over) {
            self.activate_window_control(pressed, window);
        }
        self.mark_dirty();
        true
    }

    pub(crate) fn activate_window_control(
        &mut self,
        action: ChromeAction,
        window: &rio_window::window::Window,
    ) {
        match action {
            ChromeAction::Minimize => window.set_minimized(true),
            ChromeAction::Maximize => window.set_maximized(!window.is_maximized()),
            // The normal event owner preserves confirmation and recovery rules.
            ChromeAction::CloseWindow => self.context_manager.close_window(),
            ChromeAction::NewTab | ChromeAction::OpenPalette => return,
        }
        self.mark_dirty();
    }

    pub fn handle_tab_drag_move(&mut self, x_unscaled: f32) {
        let num_tabs = self.context_manager.len();

        // A tab closed mid-drag invalidates the armed indices.
        if num_tabs < 2 {
            if let Some(ref mut island) = self.renderer.island {
                island.cancel_drag();
            }
            return;
        }

        let layout = self.island_tab_layout(num_tabs);

        let (drag_idx, center) = match self.renderer.island.as_mut() {
            Some(island) => {
                if !island.update_drag(x_unscaled) {
                    // armed but still below the drag threshold
                    return;
                }
                match (island.drag_index(), island.drag_center(&layout)) {
                    (Some(idx), Some(center)) => (idx, center),
                    _ => return,
                }
            }
            None => return,
        };

        let old_index = self.context_manager.current_index();
        if drag_idx != old_index {
            if let Some(ref mut island) = self.renderer.island {
                island.cancel_drag();
            }
            self.mark_dirty();
            return;
        }

        let target = (((center - layout.left_margin) / layout.tab_width) as usize)
            .min(num_tabs - 1);
        if target != old_index {
            self.context_manager.move_current_tab_to(target);
            let new_index = self.context_manager.current_index();
            self.context_manager.switch_context_visibility(
                &mut self.sugarloaf,
                old_index,
                new_index,
            );
            if let Some(ref mut island) = self.renderer.island {
                island.remap_tab_move(old_index, new_index, layout.tab_width);
            }
        }
        self.mark_dirty();
    }

    pub fn handle_tab_drag_release(&mut self) -> bool {
        let num_tabs = self.context_manager.len();
        let layout = self.island_tab_layout(num_tabs);

        if let Some(ref mut island) = self.renderer.island {
            let started = island.drag_index().is_some();
            island.end_drag(&layout);
            if started {
                self.mark_dirty();
            }
            return started;
        }
        false
    }

    #[inline]
    pub fn on_left_click(&mut self, point: Pos) {
        let side = self.mouse.square_side;
        self.mouse.selection_gesture = self.mouse.click_state != ClickState::None;

        match self.mouse.click_state {
            ClickState::Click => {
                // If Shift is pressed and there's an existing selection, expand it
                if self.modifiers.state().shift_key() && !self.selection_is_empty() {
                    self.update_selection(point, side);
                } else {
                    self.clear_selection();

                    // Start new empty selection.
                    if self.modifiers.state().control_key() {
                        self.start_selection(SelectionType::Block, point, side);
                    } else {
                        self.start_selection(SelectionType::Simple, point, side);
                    }
                }
            }
            ClickState::DoubleClick => {
                self.start_selection(SelectionType::Semantic, point, side);
            }
            ClickState::TripleClick => {
                self.start_selection(SelectionType::Lines, point, side);
            }
            ClickState::None => (),
        };

        // Move vi mode cursor to mouse click position.
        let mut terminal = self.context_manager.current_mut().terminal.lock();
        if terminal.mode().contains(Mode::VI) {
            terminal.vi_mode_cursor.pos = point;
        }
        drop(terminal);
    }

    #[inline]
    fn search_scope_for_kind(&self, kind: SearchScopeKind) -> SearchScope {
        match kind {
            SearchScopeKind::Pane => SearchScope::Pane {
                route_id: self.context_manager.current_route(),
            },
            SearchScopeKind::Workspace => SearchScope::Workspace,
        }
    }

    #[inline]
    fn normalized_search_scope(&self, requested: SearchScope) -> SearchScope {
        if self.get_mode().contains(Mode::VI) {
            SearchScope::Pane {
                route_id: self.context_manager.current_route(),
            }
        } else {
            requested
        }
    }

    #[inline]
    fn start_search(&mut self, direction: Direction) {
        let scope = SearchScope::Pane {
            route_id: self.context_manager.current_route(),
        };
        self.start_search_in_scope(direction, scope);
    }

    #[inline]
    fn start_workspace_search(&mut self, direction: Direction) {
        self.start_search_in_scope(direction, SearchScope::Workspace);
    }

    fn start_search_in_scope(&mut self, direction: Direction, requested: SearchScope) {
        let requested = self.normalized_search_scope(requested);
        if self.search_active() {
            match transition_active_search_scope(
                &mut self.search_state,
                self.search_scope,
                requested,
            ) {
                ActiveSearchScopeTransition::Refocused => {}
                ActiveSearchScopeTransition::Switched(scope) => {
                    self.search_scope = scope;
                    self.search_state.direction = direction;
                    self.reset_search_origin(direction);
                    self.update_search();
                }
            }
            self.renderer.search.refocus_query();
            self.sync_search_overlay();
            self.mark_dirty();
            return;
        }

        self.search_scope = requested;

        // Only create a new history entry if the previous regex wasn't empty.
        if self
            .search_state
            .history
            .front()
            .is_none_or(|regex| !regex.is_empty())
        {
            self.search_state.history.push_front(String::new());
            self.search_state.history.truncate(MAX_SEARCH_HISTORY_SIZE);
        }

        self.search_state.history_index = Some(0);
        self.search_state.direction = direction;
        self.search_state.focused_match = None;
        self.search_results = SearchResultSummary::EmptyQuery;
        self.reset_search_origin(direction);
        self.renderer.search.refocus_query();
        self.sync_search_overlay();
        self.mark_dirty();
    }

    fn reset_search_origin(&mut self, direction: Direction) {
        // Searching owns the displayed source range, including an already
        // visible match. Retire automatic prompt follow without moving it.
        self.context_manager
            .current()
            .terminal
            .lock()
            .scroll_display(Scroll::Delta(0));
        if self.get_mode().contains(Mode::VI) {
            let terminal = self.context_manager.current().terminal.lock();
            self.search_state.origin = terminal.vi_mode_cursor.pos;
            self.search_state.display_offset_delta = 0;

            if terminal.grid.cursor.pos.row + 1 == terminal.screen_lines() {
                self.search_state.origin.row -= 1;
            }
            drop(terminal);
            return;
        }

        let terminal = self.context_manager.current().terminal.lock();
        let viewport_top = Line(-(terminal.grid.display_offset() as i32)) - 1;
        let viewport_bottom = viewport_top + terminal.bottommost_line();
        let last_column = terminal.last_column();
        self.search_state.origin = match direction {
            Direction::Right => Pos::new(viewport_top, Column(0)),
            Direction::Left => Pos::new(viewport_bottom, last_column),
        };
        self.search_state.display_offset_delta = 0;
        drop(terminal);
    }

    fn switch_active_search_scope(
        &mut self,
        requested: SearchScope,
        focus: SearchFocusTarget,
    ) {
        let requested = self.normalized_search_scope(requested);
        if let ActiveSearchScopeTransition::Switched(scope) =
            transition_active_search_scope(
                &mut self.search_state,
                self.search_scope,
                requested,
            )
        {
            self.search_scope = scope;
            self.reset_search_origin(self.search_state.direction);
            self.update_search();
        }

        self.renderer.search.focus(focus);
        self.sync_search_overlay();
        self.mark_dirty();
    }

    fn sync_search_overlay(&mut self) {
        let query = self
            .search_state
            .history_index
            .and_then(|index| self.search_state.history.get(index))
            .cloned();
        self.renderer
            .set_active_search(query, self.search_scope, self.search_results);
        self.renderer.search.set_options(self.search_state.options);
    }

    #[inline]
    fn confirm_search(&mut self, clipboard: &mut Clipboard) {
        // Just cancel search when not in vi mode.
        if !self.get_mode().contains(Mode::VI) {
            self.cancel_search(clipboard);
            return;
        }

        // Force unlimited search if the previous one was interrupted.
        // let timer_id = TimerId::new(Topic::DelayedSearch, self.display.window.id());
        // if self.scheduler.scheduled(timer_id) {
        // self.goto_match(None);
        // }

        self.exit_search();
    }

    #[inline]
    fn cancel_search(&mut self, clipboard: &mut Clipboard) {
        if self.get_mode().contains(Mode::VI) {
            // Recover pre-search state in vi mode.
            self.search_reset_state();
        } else if let Some(focused_match) = &self.search_state.focused_match {
            // Create a selection for the focused match.
            let start = *focused_match.start();
            let end = *focused_match.end();
            self.start_selection(SelectionType::Simple, start, Side::Left);
            self.update_selection(end, Side::Right);
            self.copy_selection(ClipboardType::Selection, clipboard);
        }

        self.search_state.dfas = None;
        self.exit_search();
        self.update_hint_state();
    }

    /// Cleanup the search state.
    fn exit_search(&mut self) {
        // let vi_mode = self.get_mode().contains(Mode::VI);
        // self.window().set_ime_allowed(!vi_mode);

        self.search_state.history_index = None;
        self.search_results = SearchResultSummary::EmptyQuery;

        // Clear focused match.
        self.search_state.focused_match = None;

        self.mark_dirty();
    }

    #[inline]
    fn search_input(&mut self, c: char) {
        match self.search_state.history_index {
            Some(0) => (),
            // When currently in history, replace active regex with history on change.
            Some(index) => {
                self.search_state.history[0] = self.search_state.history[index].clone();
                self.search_state.history_index = Some(0);
            }
            None => return,
        }
        let regex = &mut self.search_state.history[0];

        match c {
            // Handle backspace/ctrl+h.
            '\x08' | '\x7f' => {
                let _ = regex.pop();
            }
            // Add bounded ASCII and Unicode text. Regex compilation treats this
            // as untrusted input, so oversized queries fail closed.
            ' '..='~' | '\u{a0}'..='\u{10ffff}'
                if search_query_accepts_char(regex.len(), c) =>
            {
                regex.push(c);
            }
            ' '..='~' | '\u{a0}'..='\u{10ffff}' => return,
            // Ignore non-printable characters.
            _ => return,
        }

        let mode = self.get_mode();
        if !mode.contains(Mode::VI) {
            // Clear selection so we do not obstruct any matches.
            self.context_manager.current_mut().set_selection(None);
        }

        self.update_search();
        self.mark_dirty();
    }

    fn update_search(&mut self) {
        #[cfg(feature = "application-benchmarks")]
        let _benchmark_search =
            crate::application_benchmarks::SearchSpan::new(self.benchmark_window);
        let Some(regex) = self.search_state.regex() else {
            self.search_results = SearchResultSummary::EmptyQuery;
            return;
        };

        if regex.is_empty() {
            self.search_reset_state();
            self.search_state.dfas = None;
            self.search_results = SearchResultSummary::EmptyQuery;
            return;
        }

        self.search_state.dfas =
            RegexSearch::with_options(regex, self.search_state.options).ok();
        if self.search_state.dfas.is_none() {
            self.search_state.focused_match = None;
            self.search_results = SearchResultSummary::InvalidPattern;
            return;
        }

        self.goto_match(MAX_SEARCH_WHILE_TYPING);
        self.search_results = self.recalculate_visible_search_results();
    }

    fn recalculate_visible_search_results(&mut self) -> SearchResultSummary {
        let Some(base_dfas) = self.search_state.dfas.as_ref() else {
            return if self
                .search_state
                .regex()
                .is_some_and(|query| !query.is_empty())
            {
                SearchResultSummary::InvalidPattern
            } else {
                SearchResultSummary::EmptyQuery
            };
        };

        let routes = match self.search_scope {
            SearchScope::Pane { route_id } => vec![route_id],
            SearchScope::Workspace => {
                self.context_manager.visible_route_ids_in_search_order()
            }
        };
        let mut visible = 0_usize;
        for route_id in routes {
            let Some(context) = self.context_manager.get_by_route_id(route_id) else {
                continue;
            };
            let terminal = context.terminal.lock();
            let mut route_dfas = base_dfas.clone();
            let remaining = MAX_VISIBLE_SEARCH_RESULT_COUNT.saturating_sub(visible);
            let route_count = visible_regex_match_iter(&terminal, &mut route_dfas)
                .take(remaining.saturating_add(1))
                .count();
            drop(terminal);

            if route_count > remaining {
                return SearchResultSummary::Matches {
                    visible: MAX_VISIBLE_SEARCH_RESULT_COUNT,
                    limited: true,
                };
            }
            visible = visible.saturating_add(route_count);
        }

        SearchResultSummary::Matches {
            visible,
            limited: false,
        }
    }
    /// Reset terminal to the state before search was started.
    fn search_reset_state(&mut self) {
        // Unschedule pending timers.
        // let timer_id = TimerId::new(Topic::DelayedSearch, self.display.window.id());
        // self.scheduler.unschedule(timer_id);

        // Clear focused match.
        self.search_state.focused_match = None;

        // The viewport reset logic is only needed for vi mode, since without it our origin is
        // always at the current display offset instead of at the vi cursor position which we need
        // to recover to.
        let mode = self.get_mode();
        if !mode.contains(Mode::VI) {
            return;
        }

        // Reset display offset and cursor position.
        {
            let mut terminal = self.context_manager.current_mut().terminal.lock();
            terminal.vi_mode_cursor.pos = self.search_state.origin;
            terminal
                .scroll_display(Scroll::Delta(self.search_state.display_offset_delta));
            drop(terminal);
        }
        self.search_state.display_offset_delta = 0;
    }

    /// Jump to the first regex match from the search origin.
    fn goto_match(&mut self, mut limit: Option<usize>) {
        if self.search_scope == SearchScope::Workspace
            && !self.get_mode().contains(Mode::VI)
        {
            self.goto_workspace_match(limit);
            return;
        }

        let dfas = match &mut self.search_state.dfas {
            Some(dfas) => dfas,
            None => return,
        };

        let mut should_reset_search_state = false;

        // Jump to the next match.
        {
            let mut terminal = self.context_manager.current_mut().terminal.lock();
            // Limit search only when enough lines are available to run into the limit.
            limit = limit.filter(|&limit| limit <= terminal.total_lines());

            let direction = self.search_state.direction;
            let clamped_origin = self
                .search_state
                .origin
                .grid_clamp(&*terminal, Boundary::Grid);
            match terminal.search_next(dfas, clamped_origin, direction, Side::Left, limit)
            {
                Some(regex_match) => {
                    let old_offset = terminal.display_offset() as i32;
                    if terminal.mode().contains(Mode::VI) {
                        // Move vi cursor to the start of the match.
                        terminal.vi_goto_pos(*regex_match.start());
                    } else {
                        // Select the match when vi mode is not active.
                        terminal.scroll_to_pos(*regex_match.start());
                    }

                    // Update the focused match.
                    self.search_state.focused_match = Some(regex_match);

                    // Store number of lines the viewport had to be moved.
                    let display_offset = terminal.display_offset();
                    self.search_state.display_offset_delta +=
                        old_offset - display_offset as i32;

                    // Since we found a result, we require no delayed re-search.
                    // let timer_id = TimerId::new(Topic::DelayedSearch, self.display.window.id());
                    // self.scheduler.unschedule(timer_id);
                }
                // Reset viewport only when we know there is no match, to prevent unnecessary jumping.
                None if limit.is_none() => {
                    should_reset_search_state = true;
                }
                None => {
                    // Schedule delayed search if we ran into our search limit.
                    // let timer_id = TimerId::new(Topic::DelayedSearch, self.display.window.id());
                    // if !self.scheduler.scheduled(timer_id) {
                    // let event = Event::new(EventType::SearchNext, self.display.window.id());
                    // self.scheduler.schedule(event, TYPING_SEARCH_DELAY, false, timer_id);
                    // }

                    // Clear focused match.
                    self.search_state.focused_match = None;
                }
            }
            drop(terminal);
        }

        if should_reset_search_state {
            self.search_reset_state();
        }
    }

    /// Search the active local tab of every visible pane. The existing terminal
    /// regex engine remains authoritative; this method only supplies a bounded,
    /// deterministic route order and publishes the pane containing the result.
    fn goto_workspace_match(&mut self, limit: Option<usize>) {
        let current_route = self.context_manager.current_route();
        let routes = visible_search_route_order(
            self.context_manager.visible_route_ids_in_search_order(),
            current_route,
        );
        let direction = self.search_state.direction;
        let current_origin = self.search_state.origin;
        let mut wrapped_current = None;
        let mut found = None;

        {
            let Some(dfas) = self.search_state.dfas.as_mut() else {
                return;
            };
            for route_id in routes {
                let Some(context) = self.context_manager.get_by_route_id(route_id) else {
                    continue;
                };
                let terminal = context.terminal.lock();
                let origin = if route_id == current_route {
                    current_origin.grid_clamp(&*terminal, Boundary::Grid)
                } else {
                    match direction {
                        Direction::Right => Pos::new(terminal.topmost_line(), Column(0)),
                        Direction::Left => {
                            Pos::new(terminal.bottommost_line(), terminal.last_column())
                        }
                    }
                };
                let route_limit = limit.filter(|&value| value <= terminal.total_lines());
                let result = terminal.search_next(
                    dfas,
                    origin,
                    direction,
                    Side::Left,
                    route_limit,
                );
                drop(terminal);

                let Some(search_match) = result else {
                    continue;
                };
                if route_id == current_route
                    && search_match_wrapped(&search_match, origin, direction)
                {
                    wrapped_current = Some((route_id, search_match));
                    continue;
                }
                found = Some((route_id, search_match));
                break;
            }
        }

        let Some((route_id, search_match)) = found.or(wrapped_current) else {
            if limit.is_none() {
                self.search_reset_state();
            } else {
                self.search_state.focused_match = None;
            }
            return;
        };

        if route_id != current_route {
            let previous = self.context_manager.current_mut();
            previous.renderable_content.hint_matches = None;
            previous
                .renderable_content
                .pending_update
                .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
            if !self.context_manager.select_visible_route(route_id) {
                self.search_state.focused_match = None;
                return;
            }
            self.search_state.display_offset_delta = 0;
        }

        let mut terminal = self.context_manager.current_mut().terminal.lock();
        let old_offset = terminal.display_offset() as i32;
        terminal.scroll_to_pos(*search_match.start());
        let display_offset = terminal.display_offset();
        drop(terminal);

        self.search_state.display_offset_delta += old_offset - display_offset as i32;
        self.search_state.origin = match direction {
            Direction::Right => *search_match.start(),
            Direction::Left => *search_match.end(),
        };
        self.search_state.focused_match = Some(search_match);
    }

    fn sgr_mouse_report(&mut self, pos: Pos, button: u8, state: ElementState) {
        let c = match state {
            ElementState::Pressed => 'M',
            ElementState::Released => 'm',
        };

        let msg = format!("\x1b[<{};{};{}{}", button, pos.col + 1, pos.row + 1, c);
        self.ctx_mut()
            .current_mut()
            .messenger
            .send_write(msg.into_bytes());
    }

    #[inline]
    pub fn has_mouse_motion_and_drag(&mut self) -> bool {
        self.get_mode()
            .intersects(Mode::MOUSE_MOTION | Mode::MOUSE_DRAG)
    }

    #[inline]
    pub fn has_mouse_motion(&mut self) -> bool {
        self.get_mode().intersects(Mode::MOUSE_MOTION)
    }

    #[inline]
    pub fn mouse_report(&mut self, button: u8, state: ElementState) {
        let terminal = self.ctx().current().terminal.lock();
        let display_offset = terminal.display_offset();
        let mode = terminal.mode();
        drop(terminal);

        let pos = self.native_mouse_position(display_offset);

        // Assure the mouse pos is not in the scrollback.
        if pos.row < 0 {
            return;
        }

        // X10 reports presses of the left, middle and right buttons only, and
        // never carries modifiers. Motion never reaches here under X10 because
        // it is gated on MOUSE_MOTION and MOUSE_DRAG, but releases and the
        // wheel codes (64 and up) do, and neither is reportable. Both are
        // dropped rather than falling back to local scrolling, since the
        // protocol still owns the wheel while it is active.
        if mode.contains(Mode::MOUSE_REPORT_X10) {
            if state == ElementState::Pressed && button <= 2 {
                if mode.contains(Mode::SGR_MOUSE) {
                    self.sgr_mouse_report(pos, button, state);
                } else {
                    self.normal_mouse_report(pos, button);
                }
            }

            return;
        }

        // Calculate modifiers value.
        let mut mods = 0;
        let mod_state = self.modifiers.state();
        if mod_state.shift_key() {
            mods += 4;
        }
        if mod_state.alt_key() {
            mods += 8;
        }
        if mod_state.control_key() {
            mods += 16;
        }

        // Report mouse events.
        if mode.contains(Mode::SGR_MOUSE) {
            self.sgr_mouse_report(pos, button + mods, state);
        } else if let ElementState::Released = state {
            self.normal_mouse_report(pos, 3 + mods);
        } else {
            self.normal_mouse_report(pos, button + mods);
        }
    }

    #[inline]
    fn normal_mouse_report(&mut self, position: Pos, button: u8) {
        let Pos { row, col } = position;
        let utf8 = self.get_mode().contains(Mode::UTF8_MOUSE);

        let max_point = if utf8 { 2015 } else { 223 };

        if row >= max_point || col >= max_point {
            return;
        }

        let mut msg = vec![b'\x1b', b'[', b'M', 32 + button];

        let mouse_pos_encode = |pos: usize| -> Vec<u8> {
            let pos = 32 + 1 + pos;
            let first = 0xC0 + pos / 64;
            let second = 0x80 + (pos & 63);
            vec![first as u8, second as u8]
        };

        if utf8 && col >= Column(95) {
            msg.append(&mut mouse_pos_encode(col.0));
        } else {
            msg.push(32 + 1 + col.0 as u8);
        }

        if utf8 && row >= 95 {
            msg.append(&mut mouse_pos_encode(row.0 as usize));
        } else {
            msg.push(32 + 1 + row.0 as u8);
        }

        self.ctx_mut().current_mut().messenger.send_write(msg);
    }

    #[inline]
    pub fn on_focus_change(&mut self, is_focused: bool) {
        self.renderer.is_window_focused = is_focused;
        if is_focused {
            self.mark_dirty();
        }
        if !is_focused {
            self.cancel_terminal_composition();
            self.dismiss_suggestions(
                crate::automexia::suggestions::SuggestionInvalidation::FocusLost,
            );
            #[cfg(windows)]
            self.consumed_win32_key_releases.clear();

            let rc = &mut self.context_manager.current_mut().renderable_content;
            if !rc.is_blinking_cursor_visible {
                rc.is_blinking_cursor_visible = true;
            }
            rc.last_blink_toggle = None;
            rc.pending_update
                .set_terminal_damage(rio_backend::event::TerminalDamage::CursorOnly);

            let mut chrome_changed = false;
            if let Some(ref mut island) = self.renderer.island {
                if island.is_dragging() {
                    island.cancel_drag();
                    chrome_changed = true;
                }
                chrome_changed |= island.cancel_chrome_press();
            }
            if chrome_changed {
                self.mark_dirty();
            }
            self.mouse.left_button_state = ElementState::Released;
        }

        self.sync_terminal_focus();
    }

    /// Report the focused pane to programs that asked for focus reports.
    pub fn sync_terminal_focus(&mut self) {
        self.context_manager
            .sync_terminal_focus(self.renderer.is_window_focused);
    }

    #[inline]
    pub fn scroll(&mut self, new_scroll_x_px: f64, new_scroll_y_px: f64) {
        let dim = self.context_manager.current().dimension.dimension;
        let width = dim.width as f64;
        let height = dim.height as f64;
        let mode = self.get_mode();

        const MOUSE_WHEEL_UP: u8 = 64;
        const MOUSE_WHEEL_DOWN: u8 = 65;
        const MOUSE_WHEEL_LEFT: u8 = 66;
        const MOUSE_WHEEL_RIGHT: u8 = 67;

        if mode.intersects(Mode::MOUSE_MODE) && !mode.contains(Mode::VI) {
            self.mouse.accumulated_scroll.x += new_scroll_x_px;
            self.mouse.accumulated_scroll.y += new_scroll_y_px;

            let code = if new_scroll_y_px > 0. {
                MOUSE_WHEEL_UP
            } else {
                MOUSE_WHEEL_DOWN
            };
            let lines = (self.mouse.accumulated_scroll.y / height).abs() as usize;

            for _ in 0..lines {
                self.mouse_report(code, ElementState::Pressed);
            }

            let code = if new_scroll_x_px > 0. {
                MOUSE_WHEEL_LEFT
            } else {
                MOUSE_WHEEL_RIGHT
            };
            let columns = (self.mouse.accumulated_scroll.x / width).abs() as usize;

            for _ in 0..columns {
                self.mouse_report(code, ElementState::Pressed);
            }
        } else if mode.contains(Mode::ALT_SCREEN | Mode::ALTERNATE_SCROLL)
            && !self.modifiers.state().shift_key()
        {
            self.mouse.accumulated_scroll.x +=
                (new_scroll_x_px * self.mouse.multiplier) / self.mouse.divider;
            self.mouse.accumulated_scroll.y +=
                (new_scroll_y_px * self.mouse.multiplier) / self.mouse.divider;

            // The chars here are the same as for the respective arrow keys.
            let line_cmd = if new_scroll_y_px > 0. { b'A' } else { b'B' };
            let column_cmd = if new_scroll_x_px > 0. { b'D' } else { b'C' };

            let lines = (self.mouse.accumulated_scroll.y / height).abs() as usize;

            let columns = (self.mouse.accumulated_scroll.x / width).abs() as usize;

            let mut content = Vec::with_capacity(3 * (lines + columns));

            for _ in 0..lines {
                content.push(0x1b);
                content.push(b'O');
                content.push(line_cmd);
            }

            for _ in 0..columns {
                content.push(0x1b);
                content.push(b'O');
                content.push(column_cmd);
            }

            if !content.is_empty() {
                self.ctx_mut().current_mut().messenger.send_write(content);
            }
        } else {
            self.mouse.accumulated_scroll.y +=
                (new_scroll_y_px * self.mouse.multiplier) / self.mouse.divider;
            let lines = (self.mouse.accumulated_scroll.y / height) as i32;

            if lines != 0 {
                let current = self.context_manager.current_mut();
                let rich_text_id = current.rich_text_id;
                let mut terminal = current.terminal.lock();
                current
                    .renderable_content
                    .scroll_lines(&mut terminal, lines);
                drop(terminal);
                self.renderer.scrollbar.notify_scroll(rich_text_id);
            }
        }

        self.mouse.accumulated_scroll.x %= width;
        self.mouse.accumulated_scroll.y %= height;
    }

    pub(crate) fn paste_from_clipboard(
        &mut self,
        clipboard: &mut Clipboard,
        source: ClipboardType,
    ) -> bool {
        #[cfg(windows)]
        if self.wsl_setup_dialog_active() {
            return false;
        }
        if self.paste_preview.is_some() {
            return false;
        }
        if self.settings_view.is_open() {
            let content = clipboard.get(source);
            let changed = self.settings_view.paste(&content);
            self.mark_dirty();
            return changed;
        }
        if self.renderer.command_palette.is_enabled() {
            return false;
        }
        // Capture identity before asking the OS provider. No caller may derive
        // the destination from focus after a delayed clipboard read.
        let context = self.context_manager.current();
        let target = context.paste_target();
        let (destination, mode, shell) = {
            use rio_backend::crosswords::grid::row::PromptInputShell;
            let terminal = context.terminal.lock();
            let mode = terminal.mode();
            let native_cmd = mode.contains(Mode::WIN32_INPUT)
                && context.launch_descriptor.is_native_command_prompt_active(
                    terminal
                        .user_vars
                        .get("automexia_shell_name")
                        .map(String::as_str),
                );
            let shell = if native_cmd {
                PromptInputShell::Cmd
            } else {
                PromptInputShell::Posix
            };
            (terminal.paste_destination(), mode, shell)
        };
        let content = clipboard.get(source);
        if self.search_active() {
            self.paste(&content, true);
            return !content.is_empty();
        }
        if content.is_empty() && source == ClipboardType::Clipboard {
            return self.paste_clipboard_picture(target, destination);
        }
        let Some(paste) = crate::event::PasteRequest::from_clipboard(content) else {
            self.report_paste_rejected();
            return false;
        };
        if paste.text().contains('\n') {
            self.open_paste_preview(target, destination, paste, mode, shell);
            return true;
        }
        match self.context_manager.deliver_paste_request(target, paste) {
            Ok(sent) => sent,
            Err(_) => {
                self.report_paste_rejected();
                false
            }
        }
    }

    fn finish_paste(
        &mut self,
        target: context::paste::PasteTarget,
        text: &str,
        bracketed: bool,
    ) -> bool {
        match self.context_manager.deliver_paste(target, text, bracketed) {
            Ok(sent) => sent,
            Err(_) => {
                self.report_paste_rejected();
                false
            }
        }
    }

    fn report_paste_rejected(&mut self) {
        self.renderer.assistant.set_error(RioError {
            level: RioErrorLevel::Warning,
            report: RioErrorType::PasteRejected,
        });
        self.context_manager.request_render();
    }

    #[inline]
    pub fn paste(&mut self, text: &str, bracketed: bool) {
        #[cfg(windows)]
        if self.wsl_setup_dialog_active() {
            return;
        }
        if self.paste_preview.is_some() {
            return;
        }
        if self.settings_view.is_open() {
            self.settings_view.paste(text);
            self.mark_dirty();
            return;
        }
        if self.renderer.command_palette.is_enabled() {
            return;
        }
        let search_active = self.search_active();
        if search_active {
            for c in text.chars().take(MAX_SEARCH_QUERY_BYTES) {
                self.search_input(c);
            }
            return;
        }

        if !should_clear_selection_before_input(search_active, text) {
            return;
        }

        let target = self.context_manager.current().paste_target();
        self.finish_paste(target, text, bracketed);
    }

    pub(crate) fn render_welcome(&mut self, creating: bool) {
        crate::router::routes::welcome::screen(
            &mut self.sugarloaf,
            &self.renderer.named_colors,
            creating,
        );
        self.renderer.render_topmost_dialogs(&mut self.sugarloaf);
        self.sugarloaf.render();
    }

    pub fn execute_palette_action(
        &mut self,
        action: crate::renderer::command_palette::PaletteAction,
        clipboard: &mut Clipboard,
    ) {
        use crate::renderer::command_palette::PaletteAction;
        match action {
            PaletteAction::TabCreate => self.create_tab(clipboard),
            PaletteAction::LocalTabCreate => self.create_local_tab(clipboard),
            PaletteAction::TabClose => self.request_close(CloseRequest::Tab, clipboard),
            PaletteAction::TabCloseUnfocused => {
                if self.ctx().len() > 1 {
                    self.request_close(CloseRequest::OtherTabs, clipboard);
                }
            }
            PaletteAction::SelectNextTab => {
                self.clear_selection();
                let old = self.context_manager.current_index();
                self.context_manager.switch_to_next();
                let new = self.context_manager.current_index();
                self.context_manager.switch_context_visibility(
                    &mut self.sugarloaf,
                    old,
                    new,
                );
                self.resize_top_or_bottom_line();
            }
            PaletteAction::SelectPrevTab => {
                self.clear_selection();
                let old = self.context_manager.current_index();
                self.context_manager.switch_to_prev();
                let new = self.context_manager.current_index();
                self.context_manager.switch_context_visibility(
                    &mut self.sugarloaf,
                    old,
                    new,
                );
                self.resize_top_or_bottom_line();
            }
            PaletteAction::SelectNextLocalTab => {
                self.clear_selection();
                if self
                    .context_manager
                    .select_next_local_tab(&mut self.sugarloaf)
                {
                    self.resize_top_or_bottom_line();
                }
            }
            PaletteAction::SelectPrevLocalTab => {
                self.clear_selection();
                if self
                    .context_manager
                    .select_prev_local_tab(&mut self.sugarloaf)
                {
                    self.resize_top_or_bottom_line();
                }
            }
            PaletteAction::SplitRight => self.split_right(),
            PaletteAction::SplitDown => self.split_down(),
            PaletteAction::CloneSplitRight => self.clone_split_right(),
            PaletteAction::CloneSplitDown => self.clone_split_down(),
            PaletteAction::SelectNextSplit => {
                self.context_manager.select_next_split();
                self.resize_top_or_bottom_line();
            }
            PaletteAction::SelectPrevSplit => {
                self.context_manager.select_prev_split();
                self.resize_top_or_bottom_line();
            }
            PaletteAction::JumpToWaitingPane => self.jump_to_waiting_pane(),
            PaletteAction::SelectPaneLeft
            | PaletteAction::SelectPaneRight
            | PaletteAction::SelectPaneUp
            | PaletteAction::SelectPaneDown => {
                self.clear_selection();
                let direction = match action {
                    PaletteAction::SelectPaneLeft => crate::layout::PaneDirection::Left,
                    PaletteAction::SelectPaneRight => crate::layout::PaneDirection::Right,
                    PaletteAction::SelectPaneUp => crate::layout::PaneDirection::Up,
                    PaletteAction::SelectPaneDown => crate::layout::PaneDirection::Down,
                    _ => unreachable!(),
                };
                if self.context_manager.select_split_direction(direction) {
                    self.resize_top_or_bottom_line();
                }
            }
            PaletteAction::CloseCurrentSplitOrTab => {
                self.request_close(CloseRequest::PaneOrTab, clipboard)
            }
            PaletteAction::OpenSettings => self.context_manager.open_settings(),
            PaletteAction::RestorePreviousSession => {
                self.context_manager.restore_previous_session()
            }
            PaletteAction::OpenThemeGallery => self.context_manager.open_theme_gallery(),
            PaletteAction::OpenProfiles => self.context_manager.open_profiles(),
            PaletteAction::CheckForUpdates => self.context_manager.check_for_updates(),
            PaletteAction::ReportProblem => self.report_problem(),
            PaletteAction::OpenAsAdministrator => self.open_as_administrator(clipboard),
            PaletteAction::SetDefaultTerminal => {
                self.context_manager.set_default_terminal(true)
            }
            PaletteAction::RestoreDefaultTerminal => {
                self.context_manager.set_default_terminal(false)
            }
            PaletteAction::OpenTerminalAppearance => {
                self.context_manager.open_terminal_appearance()
            }
            PaletteAction::OpenCustomizations => {
                self.context_manager.open_customizations()
            }
            PaletteAction::ConfigEditor => {
                self.context_manager.switch_to_settings();
                self.resize_top_or_bottom_line();
            }
            PaletteAction::WindowCreateNew => {
                self.context_manager.create_new_window();
            }
            PaletteAction::IncreaseFontSize => {
                self.change_font_size(FontSizeAction::Increase);
            }
            PaletteAction::DecreaseFontSize => {
                self.change_font_size(FontSizeAction::Decrease);
            }
            PaletteAction::ResetFontSize => {
                self.change_font_size(FontSizeAction::Reset);
            }
            PaletteAction::ToggleViMode => {
                let context = self.context_manager.current_mut();
                let mut terminal = context.terminal.lock();
                terminal.toggle_vi_mode();
                drop(terminal);
                context
                    .renderable_content
                    .pending_update
                    .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
            }
            PaletteAction::ToggleFullscreen => {
                self.context_manager.toggle_full_screen();
            }
            PaletteAction::ToggleAppearanceTheme => {
                self.context_manager.toggle_appearance_theme();
            }
            PaletteAction::Copy => {
                self.copy_selection(ClipboardType::Clipboard, clipboard);
            }
            PaletteAction::Paste => {
                self.paste_from_clipboard(clipboard, ClipboardType::Clipboard);
            }
            PaletteAction::ScrollToPreviousCommand => {
                self.scroll_to_command(false);
            }
            PaletteAction::ScrollToNextCommand => {
                self.scroll_to_command(true);
            }
            PaletteAction::SearchForward => {
                self.start_search(Direction::Right);
            }
            PaletteAction::SearchBackward => {
                self.start_search(Direction::Left);
            }
            PaletteAction::SearchGlobalForward => {
                self.start_workspace_search(Direction::Right);
            }
            PaletteAction::SearchGlobalBackward => {
                self.start_workspace_search(Direction::Left);
            }
            PaletteAction::PreviewSelectedImage => {
                self.preview_selected_image();
            }
            PaletteAction::ViewTableOutput => self.open_table_view(true),
            PaletteAction::SetTabColor => self.open_current_tab_menu(),
            PaletteAction::RenameTab => self.open_current_tab_rename(),
            PaletteAction::MoveTabLeft => self.move_current_tab(false, clipboard),
            PaletteAction::MoveTabRight => self.move_current_tab(true, clipboard),
            PaletteAction::ReopenClosedTab => self.reopen_closed_tab(clipboard),
            PaletteAction::ToggleSplitZoom => self.toggle_split_zoom(),
            PaletteAction::EqualizeSplits => self.equalize_splits(),
            PaletteAction::CopyTableOutput => self.copy_table_output(clipboard),
            PaletteAction::LastCommandActions => self.open_last_command_actions(),
            PaletteAction::SaveLastCommand => self.save_last_command(),
            PaletteAction::ClearScreen => {
                let mut terminal = self.context_manager.current_mut().terminal.lock();
                terminal.clear_screen_and_history();
            }
            PaletteAction::OpenMarket => self.open_extension_marketplace(),
            PaletteAction::OpenActions => self.open_action_center(),
            PaletteAction::OpenSshPicker => self.open_ssh_picker(),
            PaletteAction::OpenGitScreen => self.open_git_screen(),
            PaletteAction::OpenReviews => self.open_reviews(),
            PaletteAction::ReviewApproval => self.focus_decision_card(),
            PaletteAction::OpenConnections => {
                self.open_connection_hub();
            }
            PaletteAction::ListFonts => self.open_font_browser(),
            PaletteAction::Quit => {
                self.context_manager.quit();
            }
        }
    }

    /// Enter table mode on the selected table, else the one under the pointer,
    /// else the newest one. `or_links` lets the labelled links and paths take
    /// over when the pane has no table and nothing is selected.
    fn open_table_view(&mut self, or_links: bool) {
        self.close_settings_view();
        self.stop_hint_mode_if_active();
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        self.dismiss_image_preview();
        self.renderer.command_palette.set_enabled(false);
        let geometry = self.table_geometry();
        let scale = self.sugarloaf.scale_factor().max(0.1);
        let pointer_inside = geometry.is_some_and(|geometry| {
            geometry
                .sanitized()
                .cell_at(self.mouse.x as f32 / scale, self.mouse.y as f32 / scale)
                .is_some()
        });
        let current = self.context_manager.current();
        let route = current.route_id;
        let display_offset = current.terminal.lock().display_offset();
        let pointer_row =
            pointer_inside.then(|| self.mouse_position(display_offset).row.0);
        let (located, screen, nothing_selected) = {
            let terminal = current.terminal.lock();
            (
                crate::automexia::table_output::locate(&*terminal, pointer_row),
                crate::table_view::ScreenRows {
                    display_offset: terminal.display_offset() as i32,
                    lines: terminal.screen_lines(),
                    projection: current.renderable_content.command_rows.clone(),
                },
                terminal.selection.is_none(),
            )
        };
        match located {
            Ok((scan, located)) => {
                self.table_view.open_located(route, scan, located, screen)
            }
            Err(automexia_ui_model::tables::TableError::NotTable)
                if or_links && nothing_selected && self.start_table_hints() =>
            {
                return;
            }
            Err(error) => self.table_view.open(route, Err(error)),
        }
        self.fit_table_view();
        self.mark_dirty();
    }

    /// Label the links and paths on screen with the configured hint rule.
    /// Says whether there was anything to label.
    fn start_table_hints(&mut self) -> bool {
        let hint = self
            .bindings
            .iter()
            .find_map(|binding| match &binding.action {
                Act::Hint(hint) => Some(hint.clone()),
                _ => None,
            });
        let Some(hint) = hint else {
            return false;
        };
        self.start_hint_mode(hint);
        if self.hint_state.matches().is_empty() {
            self.stop_hint_mode_if_active();
            return false;
        }
        true
    }

    /// The active pane's cell grid, in logical pixels.
    fn table_geometry(&self) -> Option<crate::table_view::Geometry> {
        let grid = self.context_manager.current_grid();
        let margin = grid.scaled_margin;
        let item = grid.current_item()?;
        let context = item.context();
        let scale = self.sugarloaf.scale_factor().max(0.1);
        let panel = crate::layout::pane_terminal_rect_with_footer(
            item.layout_rect,
            scale,
            item.tab_count(),
            self.renderer.presentation.interface.footer,
        );
        let cell = context.dimension.cell;
        Some(crate::table_view::Geometry {
            origin: [
                (panel[0] + margin.left).round() / scale,
                (panel[1] + margin.top).round() / scale,
            ],
            cell: [
                cell.cell_width as f32 / scale,
                cell.cell_height as f32 / scale,
            ],
            baseline: Some(cell.cell_baseline as f32 / scale),
            font: context.dimension.scaled_font_size / scale,
            columns: context.renderable_content.columns,
            rows: context.renderable_content.screen_lines,
        })
    }

    /// Copy the selected or most recent table as the terminal's original
    /// text, without opening table mode. When nothing can be copied it opens
    /// instead, because it states why (no table, or over the limits).
    fn copy_table_output(&mut self, clipboard: &mut Clipboard) {
        let copied = {
            let current = self.context_manager.current();
            let terminal = current.terminal.lock();
            crate::automexia::table_output::capture_plain_text(&*terminal)
        };
        match copied {
            Ok(text) => clipboard.set(ClipboardType::Clipboard, text),
            Err(_) => self.open_table_view(false),
        }
    }

    fn fit_table_view(&mut self) {
        if !self.table_view.is_open() {
            return;
        }
        self.table_view
            .retain_route(self.context_manager.current().route_id);
        let Some(geometry) = self.table_geometry() else {
            self.table_view.close();
            return;
        };
        self.table_view.fit(
            geometry,
            crate::automexia::inline_tables::layout_options(
                &self.renderer.presentation.tables,
            ),
        );
    }

    /// The shortcut that opens table mode closes it again.
    fn toggles_table_view(&self, key: &rio_window::event::KeyEvent) -> bool {
        if key.state != ElementState::Pressed || key.repeat {
            return false;
        }
        let mods = self.modifiers.state();
        let binding_mode = BindingMode::new(&self.get_mode(), self.search_active());
        let (logical, physical) = binding_keys(key, mods);
        self.bindings.iter().any(|binding| {
            let pressed = match &binding.trigger {
                BindingKey::Scancode(_) => &physical,
                BindingKey::Keycode { .. } => &logical,
            };
            binding.action == Act::ViewTableOutput
                && binding.is_triggered_by(binding_mode.clone(), mods, pressed)
        })
    }

    /// One key while table mode is open.
    fn table_key(
        &mut self,
        key: &rio_window::event::KeyEvent,
    ) -> crate::table_view::Effect {
        if self.toggles_table_view(key) {
            return crate::table_view::Effect::Close;
        }
        self.table_view.key(
            &key.logical_key,
            self.modifiers.state(),
            key.state == ElementState::Pressed,
        )
    }

    fn close_table_view(&mut self) {
        self.table_view.close();
        self.renderer.command_palette.resume_menu_parent();
        self.mark_dirty();
    }

    fn finish_table_effect(
        &mut self,
        effect: crate::table_view::Effect,
        clipboard: &mut Clipboard,
    ) {
        match effect {
            crate::table_view::Effect::Close | crate::table_view::Effect::Dismiss => {
                self.close_table_view();
            }
            crate::table_view::Effect::OpenLink => {
                if let Some(link) = self.table_view.link() {
                    self.open_with_default_handler(&link);
                    self.table_view
                        .set_notice("Opening the link in your browser");
                }
            }
            crate::table_view::Effect::Copy => {
                if let Some(text) = self.table_view.copy_text() {
                    // Say only what the clipboard reported, never the request.
                    let summary = self.table_view.copy_summary();
                    match clipboard.try_set(ClipboardType::Clipboard, text) {
                        Ok(()) => self.table_view.set_notice(summary),
                        Err(_) => self
                            .table_view
                            .set_notice("Clipboard unavailable. Nothing was copied."),
                    }
                }
            }
            crate::table_view::Effect::Insert => self.insert_table_text(),
            crate::table_view::Effect::RowActions => {
                if let Some(context) = self.table_view.row_context() {
                    // The list closes the viewer; the row is copied out first.
                    self.open_row_actions(context);
                }
            }
            _ => (),
        }
        if effect != crate::table_view::Effect::Pass {
            self.mark_dirty();
        }
    }

    /// Put the explorer's cell, or its marked cells, at the pane's input the
    /// way Quick Actions insert does: one reviewed line, bracketed, and never
    /// followed by Enter. The viewer closes only when the text was queued.
    fn insert_table_text(&mut self) {
        let Some(text) = self.table_view.insert_text() else {
            return;
        };
        let target = self.context_manager.current().paste_target();
        match self.context_manager.deliver_action_insert(target, &text) {
            Ok(true) => self.close_table_view(),
            Ok(false) => self.table_view.set_notice("Nothing to insert."),
            Err(context::paste::PasteError::TooLarge) => self.table_view.set_notice(
                "That text cannot be inserted: it is too long or holds control or direction characters.",
            ),
            Err(_) => self
                .table_view
                .set_notice("The terminal is no longer available. Nothing was inserted."),
        }
    }

    fn finish_table_key(
        &mut self,
        key: &rio_window::event::KeyEvent,
        effect: crate::table_view::Effect,
        clipboard: &mut Clipboard,
    ) {
        if effect == crate::table_view::Effect::Close {
            self.remember_menu_back_key(key);
        }
        // Retain ownership across view closure for Kitty as well as Win32.
        self.retain_overlay_key(key);
        // Retain ownership of key-up even when Escape just closed the view.
        #[cfg(windows)]
        if key.state == ElementState::Pressed {
            self.consumed_win32_key_releases
                .record_press(key.physical_key);
        } else {
            self.consumed_win32_key_releases
                .take_release(&key.physical_key);
        }
        #[cfg(not(windows))]
        let _ = key;
        self.finish_table_effect(effect, clipboard);
    }

    pub(crate) fn handle_table_window_event(
        &mut self,
        event: &rio_window::event::WindowEvent,
        clipboard: &mut Clipboard,
    ) -> bool {
        if self.renderer.confirm_quit.is_active() {
            return false;
        }
        if let rio_window::event::WindowEvent::KeyboardInput { event, .. } = event {
            if self.consume_overlay_key_release(event) {
                return true;
            }
        }
        if !self.table_view.is_open() {
            return false;
        }
        if let rio_window::event::WindowEvent::CursorMoved { position, .. } = event {
            // Keep the application-drawn cursor current without dispatching
            // hover, selection, paste or pane focus to the covered terminal.
            let size = self.sugarloaf.window_size();
            self.mouse.x = position.x.clamp(0.0, f64::from(size.width.max(1.0) - 1.0));
            self.mouse.y = position.y.clamp(0.0, f64::from(size.height.max(1.0) - 1.0));
        }
        // Recompute before hit-testing, including a click arriving before the
        // first frame after resize. No stale layout reaches underlying panes.
        self.fit_table_view();
        if let rio_window::event::WindowEvent::KeyboardInput { event, .. } = event {
            let effect = self.table_key(event);
            // A message has nothing to keep the key from: close it and let the
            // key reach the terminal.
            if effect == crate::table_view::Effect::Dismiss {
                self.close_table_view();
                return false;
            }
            self.finish_table_key(event, effect, clipboard);
            return effect != crate::table_view::Effect::Pass;
        }
        let effect = self.table_view.event(
            event,
            self.modifiers.state(),
            self.sugarloaf.scale_factor(),
        );
        self.finish_table_effect(effect, clipboard);
        effect != crate::table_view::Effect::Pass
    }

    fn consume_overlay_key_release(&mut self, key: &rio_window::event::KeyEvent) -> bool {
        if consume_menu_back_repeat(
            &mut self.overlay_back_key,
            key.physical_key,
            key.repeat,
        ) {
            return true;
        }
        if key.repeat
            && !self.settings_view.is_open()
            && !self.renderer.command_palette.is_enabled()
            && !self.connection_hub.is_active()
            && !self.table_view.is_open()
            && self.overlay_key_releases.contains(&key.physical_key)
        {
            return true;
        }
        if key.repeat {
            return false;
        }
        let Some(index) = self
            .overlay_key_releases
            .iter()
            .position(|pressed| *pressed == key.physical_key)
        else {
            return false;
        };
        // A fresh press also retires an old entry whose release was missed
        // while the window was unfocused. It still reaches the current owner.
        self.overlay_key_releases.swap_remove(index);
        #[cfg(windows)]
        self.consumed_win32_key_releases
            .take_release(&key.physical_key);
        key.state == ElementState::Released
    }

    pub fn open_extension_marketplace(&mut self) {
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        let items = crate::automexia::runtime::market_items();
        self.renderer.command_palette.set_enabled(true);
        self.renderer.command_palette.enter_market_mode(items);
        self.mark_dirty();
    }

    /// Show what an update brought.
    pub fn show_whats_new(&mut self, lines: Vec<crate::automexia::whats_new::NoteLine>) {
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        self.renderer.confirm_quit.clear_notice();
        self.renderer.command_palette.set_enabled(true);
        self.renderer.command_palette.enter_whats_new_mode(lines);
        self.mark_dirty();
    }

    pub fn open_font_browser(&mut self) {
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        let fonts = self.sugarloaf.font_family_names();
        self.renderer.command_palette.set_enabled(true);
        self.renderer.command_palette.enter_fonts_mode(fonts);
        self.mark_dirty();
    }

    pub(crate) fn render(&mut self) -> Option<crate::context::renderable::WindowUpdate> {
        self.sync_profile_theme();
        self.validate_hint_snapshot();
        let (over_search, _) = self.update_search_hover(self.mouse.x, self.mouse.y);
        if over_search {
            self.clear_close_button_hover();
            self.clear_chrome_action_hover();
        } else {
            self.update_close_button_hover(self.mouse.x, self.mouse.y);
        }
        self.sync_action_surface();
        self.sync_connection_hub();
        self.sync_suggestions();

        if self
            .context_manager
            .current()
            .terminal
            .lock()
            .integration_scope_active()
        {
            let _ = self.dismiss_image_preview();
        }
        let preview_route_id = self.context_manager.current().route_id;
        let completion = self
            .context_manager
            .devops_refresh_completion(preview_route_id);
        let preview_changed = self
            .image_preview
            .poll_and_submit(&mut self.sugarloaf, |_| completion);
        if let Some(delay) = self.image_preview.take_wake_in() {
            let millis = u64::try_from(delay.as_millis().max(1)).unwrap_or(u64::MAX);
            self.context_manager.schedule_render_on_route(millis);
        }

        let mut is_search_active = self.search_active();
        if is_search_active
            && matches!(
                self.search_scope,
                SearchScope::Pane { route_id }
                    if route_id != self.context_manager.current_route()
            )
        {
            // A pointer focus change ends pane-local search instead of silently
            // applying the query to a different PTY.
            self.search_state.dfas = None;
            self.exit_search();
            is_search_active = false;
        }
        if is_search_active {
            self.sync_search_overlay();
        } else {
            self.renderer.set_active_search(
                None,
                self.search_scope,
                SearchResultSummary::EmptyQuery,
            );
        }

        if is_search_active {
            // Update search hints in renderable content
            let terminal = self.context_manager.current().terminal.lock();
            let hints = self
                .search_state
                .dfas_mut()
                .map(|dfas| HintMatches::visible_regex_matches(&terminal, dfas));
            drop(terminal);

            self.context_manager
                .current_mut()
                .renderable_content
                .hint_matches = hints.map(|h| h.iter().cloned().collect());

            // Force invalidation for search with full damage
            {
                let current = self.context_manager.current_mut();
                current
                    .renderable_content
                    .pending_update
                    .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
            }
        }

        self.publish_compatibility_indicators();
        let update_scrolled_selection = self.mouse.left_button_state
            == rio_window::event::ElementState::Pressed
            && self
                .context_manager
                .current()
                .renderable_content
                .command_rows
                .pending_scroll();
        self.renderer.decision_cards_covered = !self.decision_cards_usable();
        let (window_update, any_panel_dirty) = self
            .renderer
            .run(&mut self.sugarloaf, &mut self.context_manager);
        // Compare the completed request against this frame's fresh shell
        // metadata. A clone changes topology, so draw it on the next frame
        // instead of mixing old layout data with the new active route.
        #[cfg(windows)]
        if self.context_manager.finish_wsl_clone(&mut self.sugarloaf) {
            self.context_manager.invalidate_topology_redo();
            // Search coordinates belong to the old terminal. Do not transfer
            // its match selection or vi cursor to the newly created process.
            self.search_state.dfas = None;
            self.exit_search();
            self.relayout_current_grid();
            self.resize_top_or_bottom_line();
            self.clear_selection();
            self.mark_dirty();
            self.context_manager.request_render();
            return None;
        }
        if update_scrolled_selection {
            let point = self.mouse_position(self.display_offset());
            self.update_selection(point, self.mouse.square_side);
        }
        #[cfg(feature = "native-gui-test-hooks")]
        let force_present_for_control = self.native_test_present_after_control;
        #[cfg(feature = "native-gui-test-hooks")]
        {
            // A test control is consumed after this frame's overlay model has
            // already been recorded. Defer both readiness publication and its
            // forced present to the next frame so state and pixels describe the
            // same generation instead of exposing a partially rasterized CPU
            // surface to the native driver.
            self.native_test_present_after_control = false;
            let previous_control = self.native_test_last_control.clone();
            self.process_native_test_control();
            let control_changed = self.native_test_last_control != previous_control;
            if control_changed {
                self.native_test_present_after_control = true;
            }
            let window_size = self.sugarloaf.window_size();
            let mut panels = self.context_manager.native_test_panel_snapshots();
            for panel in &mut panels {
                let Some(route_id) = panel
                    .get("route_id")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|route| usize::try_from(route).ok())
                else {
                    continue;
                };
                let Some((context_session_id, segments)) =
                    self.renderer.native_test_pane_context(route_id)
                else {
                    continue;
                };
                panel["context_session_id"] = serde_json::json!(context_session_id);
                panel["context_segments"] = serde_json::json!(segments);
            }
            let pointer = serde_json::json!({
                "x": self.mouse.x,
                "y": self.mouse.y,
                "raw_y": self.mouse.raw_y,
                "inside_text_area": self.mouse.inside_text_area,
                "last_cell": self.mouse.last_cell.as_ref().map(|point| {
                    serde_json::json!({
                        "column": point.col.0,
                        "row": point.row.0,
                    })
                }),
                "mouse_mode": self.mouse_mode(),
                "preview_pointer_allowed": self.image_preview_pointer_allowed(),
            });
            let search_accessibility = self.renderer.search.accessibility_snapshot();
            let search_focus =
                search_accessibility
                    .as_ref()
                    .map(|snapshot| match snapshot.focus {
                        SearchFocusTarget::Query => "query",
                        SearchFocusTarget::Scope => "scope",
                        SearchFocusTarget::Toggle(SearchToggle::MatchCase) => {
                            "match-case"
                        }
                        SearchFocusTarget::Toggle(SearchToggle::WholeWord) => {
                            "whole-word"
                        }
                        SearchFocusTarget::Toggle(SearchToggle::Regex) => "regex",
                    });
            let search_result_status = search_accessibility
                .as_ref()
                .map(|snapshot| snapshot.result_status.clone());
            let search_live_announcement = search_accessibility
                .as_ref()
                .and_then(|snapshot| snapshot.live_announcement.map(str::to_owned));
            let search_announcement_generation = search_accessibility
                .as_ref()
                .map(|snapshot| snapshot.announcement_generation);
            let command_result_visual =
                self.renderer.command_results.native_test_result_visual();
            let command_result_identity =
                self.renderer.command_results.native_test_result_identity();
            let command_result_style =
                self.renderer.command_results.native_test_result_style();
            let command_result_label = self
                .renderer
                .command_results
                .native_test_result_label()
                .map(str::to_owned);
            let command_result_paints = self
                .renderer
                .command_results
                .native_test_result_paints()
                .to_vec();
            let command_result_backgrounds = self
                .renderer
                .command_results
                .native_test_result_backgrounds()
                .to_vec();
            let prompt_context_paints =
                self.renderer.native_test_active_prompt_context_paints();
            let palette_scroll_state =
                self.renderer.command_palette.native_test_scroll_state();
            let owned_routes = self.context_manager.route_ids();
            let first_frame_ui_glyphs = *self
                .native_first_frame_ui_glyphs
                .get_or_insert_with(|| self.sugarloaf.text_mut().instance_count());
            self.pending_native_snapshot = (!control_changed)
                .then(|| {
                    write_native_resize_snapshot(
                &self.context_manager.current().renderable_content,
                panels,
                NativeWindowSnapshot {
                    appearance: serde_json::json!({
                        "window_alpha": self.renderer.window_bg_alpha,
                        "clear": self.sugarloaf.background_color.map(|c| [c.r, c.g, c.b, c.a]),
                    }),
                    chrome: self.renderer.island.as_ref().map_or(serde_json::Value::Null, |island| {
                        island.native_test_chrome(window_size.width, window_size.height, self.sugarloaf.scale_factor(), self.context_manager.len())
                    }),
                    window_width: window_size.width,
                    window_height: window_size.height,
                    scale_factor: self.sugarloaf.scale_factor(),
                    renderer_backend: self.sugarloaf.native_renderer_backend(),
                    first_frame_ui_glyphs,
                    renderer_grid_count: self.grids.len(),
                    owned_route_count: owned_routes.len(),
                    retired_renderer_grid_count: self
                        .grids
                        .keys()
                        .filter(|route_id| !owned_routes.contains(route_id))
                        .count(),
                    window_tab_count: self.context_manager.len(),
                    active_window_tab_index: self.context_manager.current_index(),
                    grid_width: self.context_manager.current_grid().width,
                    grid_height: self.context_manager.current_grid().height,
                    grid_margin: self.context_manager.current_grid().scaled_margin,
                    active_tab_profile: self
                        .context_manager
                        .tab_profile_identity(self.context_manager.current_index()),
                    tab_appearance_open: self.renderer.island.as_ref().is_some_and(|island| island.is_color_picker_open()),
                    window_tab_titles: self.renderer.island.as_ref().map_or_else(
                        Vec::new,
                        |island| island.native_test_tab_titles(&self.context_manager),
                    ),
                    palette_enabled: self.renderer.command_palette.is_enabled(),
                    palette_scroll_offset: palette_scroll_state.0,
                    palette_selected_index: palette_scroll_state.1,
                    palette_visible_results: palette_scroll_state.2,
                    palette_total_results: palette_scroll_state.3,
                    palette_accessibility_summary: self.renderer.command_palette.accessibility_summary(),
                    confirm_quit_active: self.renderer.confirm_quit.is_active(),
                    #[cfg(windows)]
                    wsl_setup: self.wsl_setup_snapshot(),
                    recovery_active: self.renderer.confirm_quit.is_recovery(),
                    recovery_ready: self.renderer.confirm_quit.recovery_ready(),
                    settings: self.settings_view.native_test_snapshot(),
                    font_primary: self.sugarloaf.font_library().inner.read().try_get(&0).and_then(|font| font.postscript_name()).map(str::to_owned),
                    connection_hub_active: self.connection_hub.is_active(),
                    connection_hub_ssh_picker: self.connection_hub.is_ssh_picker(),
                    connection_hub_route: self
                        .connection_hub
                        .is_active()
                        .then_some(match self.connection_hub.route() {
                        automexia_ui_model::connection_hub::HubRoute::Results => {
                            "results"
                        }
                        automexia_ui_model::connection_hub::HubRoute::Review => "review",
                        automexia_ui_model::connection_hub::HubRoute::RecipePlanner => {
                            "recipe-planner"
                        }
                        automexia_ui_model::connection_hub::HubRoute::Workspaces => {
                            "workspaces"
                        }
                        automexia_ui_model::connection_hub::HubRoute::WorkspaceReview => {
                            "workspace-review"
                        }
                        automexia_ui_model::connection_hub::HubRoute::Providers => {
                            "providers"
                        }
                        automexia_ui_model::connection_hub::HubRoute::ProviderReview => {
                            "provider-review"
                        }
                    }),
                    connection_hub_literal_entry: self
                        .connection_hub
                        .literal_destination_entry_is_active(),
                    connection_hub_credentials_active: self.connection_hub.credential_editor().is_some(),
                    connection_hub_credentials_editing: self.connection_hub.credential_editor().is_some_and(|editor| editor.draft.is_some()),
                    connection_hub_credentials_count: self.connection_hub.credential_editor().map_or(0, |editor| editor.sources.len()),
                    connection_hub_profiles_active: self.connection_hub.profile_editor().is_some(),
                    connection_hub_profiles_editing: self.connection_hub.profile_editor().is_some_and(|editor| editor.draft.is_some()),
                    connection_hub_profiles_count: self.connection_hub.profile_editor().map_or(0, |editor| editor.library.profiles.profiles.len()),
                    connection_hub_pointer_hit: self
                        .renderer
                        .connection_hub
                        .hit_test(
                            self.mouse.x as f32 / self.sugarloaf.scale_factor(),
                            self.mouse.y as f32 / self.sugarloaf.scale_factor(),
                            (
                                window_size.width,
                                window_size.height,
                                self.sugarloaf.scale_factor(),
                            ),
                        )
                        .map(|hit| format!("{hit:?}")),
                    connection_hub_last_hit:
                        connection_hub::native_connection_hub_last_hit(),
                    compatibility_inspector_active: self
                        .renderer
                        .compatibility_inspector
                        .is_active(),
                    compatibility_inspector_accessibility_summary: self
                        .renderer
                        .compatibility_inspector
                        .is_active()
                        .then(|| {
                            self.renderer
                                .compatibility_inspector
                                .accessibility_summary()
                        }),
                    compatibility_inspector_clear_confirmation: self
                        .renderer
                        .compatibility_inspector
                        .clear_confirmation(),
                    search_active: self.search_active(),
                    search_scope: self.search_active().then_some(
                        match self.search_scope {
                            SearchScope::Pane { .. } => "pane",
                            SearchScope::Workspace => "workspace",
                        },
                    ),
                    search_focus,
                    search_query_bytes: self.renderer.search.active_query().map(str::len),
                    search_result_status,
                    search_live_announcement,
                    search_announcement_generation,
                    search_surface: self.renderer.search.native_surface_rect(),
                    command_result_surface: command_result_visual.map(|visual| visual.0),
                    command_result_generation: command_result_identity
                        .and_then(|identity| identity.0),
                    command_result_key: command_result_identity
                        .map(|identity| identity.1),
                    command_result_exit_code: command_result_identity
                        .and_then(|identity| identity.2),
                    command_result_completed_at_unix_ms: command_result_identity
                        .and_then(|identity| identity.3),
                    command_result_label,
                    command_result_paints,
                    command_result_backgrounds,
                    prompt_context_paints,
                    command_result_divider: command_result_visual.map(|visual| visual.1),
                    command_result_opacity: command_result_style.map(|style| style.0),
                    command_result_pulse_duration_ms: command_result_style
                        .map(|style| style.1),
                    command_result_pulse_hold_fraction: command_result_style
                        .map(|style| style.2),
                    command_result_pulse_generation: command_result_visual
                        .map_or(0, |visual| visual.2),
                },
                &self.native_test_last_control,
                self.image_preview.native_test_state(&self.sugarloaf),
                pointer,
                )
                })
                .flatten();
            // The control file is intentionally not watched by product code.
            // Keep feature-gated automation responsive while the window is
            // otherwise idle so latency measurements cover PTY/shell/render
            // work instead of the normal three-second DevOps refresh cadence.
            if std::env::var_os("AUTOMEXIA_NATIVE_TEST_CONTROL").is_some() {
                self.context_manager.schedule_render_on_route(10);
            }
        }
        self.draw_terminal_composition();
        let preview_panel = {
            let current_grid = self.context_manager.current_grid();
            current_grid.current_item().map(|item| {
                (
                    item.val.route_id,
                    item.val.rich_text_id,
                    crate::layout::pane_terminal_rect_with_footer(
                        item.layout_rect,
                        self.sugarloaf.scale_factor(),
                        item.tab_count(),
                        self.renderer.presentation.interface.footer,
                    ),
                )
            })
        };
        if let Some((route_id, rich_text_id, pane)) = preview_panel {
            self.image_preview.draw(
                &mut self.sugarloaf,
                route_id,
                rich_text_id,
                pane,
                &self.renderer.named_colors,
            );
        }
        let preview_visible = self.image_preview.is_visible();
        self.fit_table_view();
        let table_theme =
            crate::renderer::ui_theme::UiTheme::from_colors(&self.renderer.named_colors);
        if self.table_view.is_open() {
            let presentation = &self.renderer.presentation;
            self.table_view.draw(
                &mut self.sugarloaf,
                &crate::table_view::PaintOptions {
                    colors: self.renderer.named_colors,
                    tables: presentation.tables,
                    highlight: presentation
                        .output_highlighting
                        .then_some(presentation.highlight),
                    kubernetes_highlight: presentation
                        .kubernetes_highlighting
                        .then_some(presentation.kubernetes),
                },
            );
        }
        crate::hints::preview::draw(&mut self.sugarloaf, &self.hint_state, table_theme);
        self.draw_link_address(table_theme);
        self.fit_settings_view();
        self.settings_view.draw(&mut self.sugarloaf, table_theme);
        let has_animation = self.renderer.needs_redraw();
        let card_changed = self.renderer.confirm_quit.appeared_or_left();
        let should_present = any_panel_dirty
            || has_animation
            || preview_changed
            || preview_visible
            || card_changed;
        #[cfg(feature = "native-gui-test-hooks")]
        let should_present = should_present || force_present_for_control;

        if self.renderer.custom_mouse_cursor && !self.settings_view.is_open() {
            let scale = self.sugarloaf.scale_factor();
            crate::renderer::custom_cursor::draw(
                &mut self.sugarloaf,
                self.mouse.x as f32,
                self.mouse.y as f32,
                scale,
            );
        }

        if self.renderer.trail_cursor_enabled {
            let current_grid = self.context_manager.current_grid();
            let scaled_margin = current_grid.get_scaled_margin();

            if let Some(current_item) = current_grid.current_item() {
                let layout = current_item.val.dimension;
                // Canonical integer stride — same value the GPU
                // shader uses; line_height is already baked in.
                let cell_width = layout.cell.cell_width as f32;
                let cell_height = layout.cell.cell_height as f32;
                let scale_factor = self.sugarloaf.scale_factor();

                let panel_rect = crate::layout::pane_terminal_rect_with_footer(
                    current_item.layout_rect,
                    scale_factor,
                    current_item.tab_count(),
                    self.renderer.presentation.interface.footer,
                );
                let origin_x = panel_rect[0] + scaled_margin.left;
                let origin_y = panel_rect[1] + scaled_margin.top;

                let current = self.context_manager.current();
                let cursor = &current.renderable_content.cursor;
                let cursor_row = current
                    .renderable_content
                    .command_rows
                    .visual_row(cursor.state.pos.row.0.max(0) as usize);
                let cursor_col = cursor.state.pos.col.0;

                // Cursor position in physical pixels.
                let cursor_px_x = origin_x + cursor_col as f32 * cell_width;
                let cursor_px_y = origin_y + cursor_row as f32 * cell_height;

                self.renderer.trail_cursor.set_route(current.route_id);
                self.renderer.trail_cursor.set_destination(
                    cursor_px_x,
                    cursor_px_y,
                    cell_width,
                    cell_height,
                );
                self.renderer.trail_cursor.animate(cell_width, cell_height);

                let cursor_color = self.renderer.cursor_color(
                    &current.renderable_content.term_colors,
                    current.renderable_content.is_vi_mode,
                );
                self.renderer.trail_cursor.draw(
                    &mut self.sugarloaf,
                    scale_factor,
                    cursor_color,
                );
            }
        }

        self.render_paste_preview();
        #[cfg(windows)]
        self.render_wsl_setup_dialog();
        self.renderer.render_topmost_dialogs(&mut self.sugarloaf);

        // Phase 2.2/2.3: per-panel CellBg + CellText emission with
        // per-row dirty gating. Iterates every panel in the active
        // grid. For each:
        // - `damage == Noop | CursorOnly` + grid not forcing full:
        // skip `write_row` entirely. Cursor state is carried
        // by `GridUniforms`, so a pure blink/move doesn't
        // touch the cell buffers.
        // - `damage == Full` | first-frame | resize:
        // rebuild every visible row.
        // - `damage == Partial(lines)`:
        // rebuild only those rows.
        // Unchanged rows keep their CellBg + CellText resident in
        // the grid's CPU state, which is re-uploaded verbatim.
        {
            struct PanelFrame {
                route_id: usize,
                layout_rect: [f32; 4],
                cols: u32,
                rows: u32,
                cell_w: f32,
                cell_h: f32,
                font_px: f32,
                visible_rows: Vec<
                    rio_backend::crosswords::grid::row::Row<
                        rio_backend::crosswords::square::Square,
                    >,
                >,
                style_table: Vec<rio_backend::crosswords::style::Style>,
                /// Snapshot of the grid's extras table — needed to hash
                /// per-cell zero-width combining codepoints into the run
                /// shape key so cells with the same base codepoint but
                /// different combining marks don't alias in the cache.
                extras:
                    rustc_hash::FxHashMap<u16, rio_backend::crosswords::square::Extras>,
                term_colors: rio_backend::config::colors::term::TermColors,
                cursor_col: u16,
                cursor_row: u16,
                command_rows: crate::automexia::ui::command_info::RowProjection,
                inline_tables: crate::automexia::inline_tables::InlineTables,
                output_classifications:
                    Vec<Option<crate::automexia::output_semantics::OutputClassification>>,
                output_accents: crate::output_structure::OutputAccents,
                input_accents:
                    Vec<Vec<Option<crate::renderer::command_input::CommandSpanKind>>>,
                cursor_visible: bool,
                /// Terminal-side cursor shape (block / underline /
                /// beam / hidden). Driven by DECSCUSR + the
                /// configured default. Mapped to a render style
                /// inside the rebuild loop.
                cursor_shape: rio_backend::ansi::CursorShape,
                /// `true` when the terminal has cursor blink
                /// enabled (DECTCEM blink mode or SGR cursor blink).
                cursor_blinking: bool,
                /// `true` for the visible half of the blink cycle.
                /// Always `true` when blink isn't enabled. Driven
                /// by `Renderer::run`'s blink toggler.
                cursor_blink_visible: bool,
                /// `true` while an IME pre-edit string is active —
                /// forces a block cursor regardless of the
                /// configured shape so the user can tell IME is
                /// taking input.
                cursor_preedit: bool,
                /// Resolved cursor color: OSC 12 wins, then config /
                /// theme `cursor`.
                /// `state.colors.cursor → config.cursor_color`
                /// resolution. Per-panel
                /// because each terminal can issue its own OSC 12.
                cursor_color: rio_backend::config::colors::ColorArray,
                is_active: bool,
                damage: rio_backend::event::TerminalDamage,
                /// Selection is per-context (`renderable_content`), not
                /// per-terminal. Grabbed alongside the grid snapshot so
                /// `build_row_bg`/`build_row_fg` can tint selected cells.
                selection: Option<rio_backend::selection::SelectionRange>,
                /// `i - display_offset = absolute Line` for the
                /// per-row selection interval check. Snapshotted at
                /// the same lock as `visible_rows` to stay consistent.
                display_offset: i32,
                /// Search-hint matches for this panel. `None` when
                /// search is inactive. Consumed alongside `selection`
                /// inside `build_row_bg` / `build_row_fg` to apply
                /// `search_match_background` / `_foreground`.
                hint_matches: Option<Vec<rio_backend::crosswords::search::Match>>,
                /// Currently-focused search match (↑/↓ navigation).
                /// Rendered with `search_focused_match_background` /
                /// `_foreground` — `.search_selected`
                /// highlight tag.
                focused_match: Option<rio_backend::crosswords::search::Match>,
                /// (start, end) of the currently-hovered hyperlink /
                /// regex hint. Only populated for the active panel.
                /// Triggers the forced underline in `emit_underlines`;
                /// no bg / fg color change.
                hovered_hyperlink: Option<(
                    rio_backend::crosswords::pos::Pos,
                    rio_backend::crosswords::pos::Pos,
                )>,
                hint_labels: Option<Vec<crate::context::renderable::HintLabel>>,
                label_style_base: Option<u16>,
            }

            let (active_key, scaled_margin) = {
                let grid = self.context_manager.current_grid();
                (grid.current, grid.scaled_margin)
            };
            // Snapshot the window's focused search match before the
            // per-context borrow below. `search_state` lives on
            // `Screen`, so we can't reach for it from inside the
            // `contexts_mut` iteration.
            let search_focused_match = self.search_state.focused_match.clone();
            let mut panels: Vec<PanelFrame> = Vec::new();
            #[cfg(feature = "application-benchmarks")]
            let mut benchmark_fixture_markers = 0u32;
            let zoomed = self.context_manager.current_grid().zoomed_pane();
            for (key, item) in self
                .context_manager
                .current_grid_mut()
                .contexts_mut()
                .iter_mut()
            {
                if zoomed.is_some_and(|shown| shown != *key) {
                    continue;
                }
                let terminal_rect = crate::layout::pane_terminal_rect_with_footer(
                    item.layout_rect,
                    item.val.dimension.dimension.scale,
                    item.tab_count(),
                    self.renderer.presentation.interface.footer,
                );
                let ctx = &mut item.val;
                let dim = ctx.dimension;
                // Canonical integer cell stride — single source of
                // truth for paint, layout, and mouse hit-test. The
                // bg fragment shader does
                // `floor((pixel - padding) / cell_size)` and the text
                // vertex multiplies `grid_pos * cell_size`, so both
                // sides must agree on the same integer stride or
                // adjacent columns drift to 7 vs 8 px wide and seams
                // show up.
                let cell_w = dim.cell.cell_width as f32;
                let cell_h = dim.cell.cell_height as f32;
                // Per-panel font size lives on `ContextDimension` since
                // the panel-state migration; sugarloaf is no longer
                // consulted. Per-panel zoom mutates
                // `dim.scaled_font_size` directly.
                let font_px = if dim.scaled_font_size > 0.0 {
                    dim.scaled_font_size
                } else {
                    let s = self.sugarloaf.style();
                    s.font_size * s.scale_factor
                };
                // The viewport snapshot was already taken by
                // `Renderer::run` for this context: visible rows,
                // per-cell styles, extras table, term colors, and
                // display offset all live on `ctx.renderable_content`.
                // No second terminal lock and no second materialize —
                // we take ownership of the buffers via `mem::take`
                // and put them back at the end of the render pass so
                // the next frame's `Renderer::run` resumes the same
                // allocations.
                let visible_rows =
                    std::mem::take(&mut ctx.renderable_content.visible_rows);
                #[cfg(feature = "application-benchmarks")]
                if crate::application_benchmarks::active() {
                    for row in visible_rows.iter().take(512) {
                        benchmark_fixture_markers |=
                            crate::application_benchmarks::fixture_marker(&row.inner);
                    }
                }
                let mut style_table =
                    std::mem::take(&mut ctx.renderable_content.style_table);
                let extras = std::mem::take(&mut ctx.renderable_content.extras);
                let term_colors = ctx.renderable_content.term_colors;
                let display_offset = ctx.renderable_content.display_offset as i32;
                let selection = ctx.renderable_content.selection_range;
                let cursor = &ctx.renderable_content.cursor;
                // Take + reset so next frame sees fresh damage only
                // from this frame's `Renderer::run`.
                let damage = std::mem::replace(
                    &mut ctx.renderable_content.frame_damage,
                    rio_backend::event::TerminalDamage::Noop,
                );
                let hint_matches = ctx.renderable_content.hint_matches.clone();
                let is_active = *key == active_key;
                // `focused_match` lives on `Screen::search_state` — it's
                // a per-window state tied to whichever panel has search
                // focus, which is the active one. Don't paint a focused
                // highlight on non-active panels even if they happen to
                // carry hint_matches.
                let focused_match = if is_active {
                    search_focused_match.clone()
                } else {
                    None
                };
                // Only the active panel can be under the mouse, so
                // hyperlink-hover state only makes sense there. Same
                // reasoning as `focused_match` above.
                let hovered_hyperlink = if is_active {
                    ctx.renderable_content
                        .highlighted_hint
                        .as_ref()
                        .map(|h| (h.start, h.end))
                } else {
                    None
                };
                let hint_labels = if is_active {
                    std::mem::take(&mut ctx.renderable_content.hint_labels)
                } else {
                    None
                };
                let label_style_base = hint_labels
                    .as_deref()
                    .filter(|labels| !labels.is_empty())
                    .map(|_| {
                        crate::grid_emit::push_hint_label_styles(
                            &mut style_table,
                            self.renderer.named_colors.hint_foreground,
                            self.renderer.named_colors.hint_background,
                        )
                    });
                let cursor_shape = cursor.state.content;
                let cursor_blinking = ctx.renderable_content.has_blinking_enabled;
                let cursor_blink_visible =
                    !cursor_blinking || ctx.renderable_content.is_blinking_cursor_visible;
                let cursor_preedit = ctx.ime.preedit().is_some();
                // Vi mode uses `vi-cursor`; otherwise OSC 12 wins over the
                // theme value (see `Renderer::cursor_color`).
                let cursor_color = self
                    .renderer
                    .cursor_color(&term_colors, ctx.renderable_content.is_vi_mode);
                let projected_cursor = ctx
                    .renderable_content
                    .command_rows
                    .visual_row(cursor.state.pos.row.0.max(0) as usize);
                let command_rows =
                    std::mem::take(&mut ctx.renderable_content.command_rows);
                panels.push(PanelFrame {
                    route_id: ctx.route_id,
                    layout_rect: terminal_rect,
                    cols: ctx.renderable_content.columns.max(1) as u32,
                    rows: ctx.renderable_content.screen_lines.max(1) as u32,
                    cell_w,
                    cell_h,
                    font_px,
                    visible_rows,
                    style_table,
                    extras,
                    term_colors,
                    cursor_col: cursor.state.pos.col.0 as u16,
                    cursor_row: projected_cursor.max(0) as u16,
                    cursor_visible: cursor.state.is_visible()
                        && projected_cursor >= 0
                        && projected_cursor
                            < ctx.renderable_content.screen_lines as isize,
                    command_rows,
                    inline_tables: std::mem::take(
                        &mut ctx.renderable_content.inline_tables,
                    ),
                    output_classifications: std::mem::take(
                        &mut ctx.renderable_content.output_classifications,
                    ),
                    output_accents: std::mem::take(
                        &mut ctx.renderable_content.output_accents,
                    ),
                    input_accents: std::mem::take(
                        &mut ctx.renderable_content.input_accents.rows,
                    ),
                    cursor_shape,
                    cursor_blinking,
                    cursor_blink_visible,
                    cursor_preedit,
                    cursor_color,
                    is_active,
                    damage,
                    selection,
                    display_offset,
                    hint_matches,
                    focused_match,
                    hovered_hyperlink,
                    hint_labels,
                    label_style_base,
                });
            }

            // --- ensure every panel has a matching GridRenderer ---
            for p in &panels {
                self.ensure_grid(p.route_id, p.cols, p.rows);
            }

            // --- emit cells + build uniforms per panel ---
            let window_size = self.sugarloaf.window_size();
            let font_library = self.sugarloaf.font_library().clone();
            let bg_col = self.renderer.named_colors.background.0;
            // Same `input_colorspace` value the Metal quad pipeline
            // feeds into `Globals` — the grid shader applies the
            // matching sRGB → DisplayP3 transform so cell bg, window
            // fill, and UI overlays produce identical framebuffer
            // colors. single `load_color` path.
            let input_colorspace = self.sugarloaf.input_colorspace();

            let mut frame_grids: Vec<(
                &mut rio_backend::sugarloaf::grid::GridRenderer,
                rio_backend::sugarloaf::grid::GridUniforms,
            )> = Vec::with_capacity(panels.len());

            let rasterizer = &mut self.grid_rasterizer;
            let row_scratch = &mut self.row_render_scratch;
            let renderer_ref = &self.renderer;
            let command_theme = std::cell::OnceCell::new();
            let pick = self.pending_cell_pick.take();
            let mut picked = None;
            // Resolved once per frame, only if a visible row carries
            // structure spans.
            let structure_ink = std::cell::OnceCell::new();
            for (route_id, grid) in self.grids.iter_mut() {
                let Some(p) = panels.iter_mut().find(|p| p.route_id == *route_id) else {
                    continue;
                };

                // Decide which rows to rebuild.
                //
                // `force_full` short-circuits damage to "rebuild all":
                // - grid was just created or resized (CPU buffers
                // are zeroed, so whatever damage says we have to
                // do a full fill).
                // - damage == Full (the terminal explicitly asked).
                //
                // `Noop` / `CursorOnly` → no row rebuilds, uniforms
                // alone carry the frame's state change.
                //
                // `Partial(lines)` → rebuild only those row indices.
                // A color pick reads its cell while that row is built.
                let force_full = grid.needs_full_rebuild()
                    || pick.is_some_and(|pick| pick.route_id == p.route_id)
                    || matches!(p.damage, rio_backend::event::TerminalDamage::Full);

                enum RowsToRebuild {
                    None,
                    All,
                    /// Per-row decision: walk `visible_rows` and
                    /// rebuild rows whose `dirty` bit is set.
                    Dirty,
                }
                let rows_to_rebuild = if force_full {
                    RowsToRebuild::All
                } else {
                    match p.damage {
                        rio_backend::event::TerminalDamage::Full => RowsToRebuild::All,
                        rio_backend::event::TerminalDamage::Partial => {
                            RowsToRebuild::Dirty
                        }
                        rio_backend::event::TerminalDamage::CursorOnly
                        | rio_backend::event::TerminalDamage::Noop => RowsToRebuild::None,
                    }
                };

                let cols = p.cols as usize;
                row_scratch.reserve_columns(cols);

                // Small helper: rebuild one row into the grid's
                // buffers. Closure-style to avoid duplicating the
                // body between the `All` and `Only` branches.
                //
                // Two passes now: `build_row_bg` emits `CellBg` per
                // cell (unconditional), `build_row_fg` does run-level
                // shaping + glyph emission (macOS only). The bg pass
                // never needs shaping so it runs on all platforms;
                // the fg path is macOS-specific pending the
                // wgpu+swash port.
                let mut rebuild_row =
                    |p: &PanelFrame,
                     y: usize,
                     grid: &mut rio_backend::sugarloaf::grid::GridRenderer,
                     rasterizer: &mut crate::grid_emit::GridGlyphRasterizer| {
                        let Some(source_y) = p.command_rows.source_row(y).filter(|row| !p.inline_tables.hides_native(*row)) else {
                            row_scratch.backgrounds.resize(cols, Default::default());
                            row_scratch.backgrounds.fill(Default::default());
                            grid.write_row(y as u32, &row_scratch.backgrounds, &[]);
                            return;
                        };
                        let Some(row) = p.visible_rows.get(source_y) else {
                            return;
                        };
                        let style_table = p.style_table.as_slice();
                        let row_sel = crate::grid_emit::row_selection_for(
                            p.selection,
                            source_y,
                            cols,
                            p.display_offset,
                        );
                        crate::grid_emit::row_hints_for(
                            p.hint_matches.as_deref(),
                            p.focused_match.as_ref(),
                            p.hovered_hyperlink,
                            source_y,
                            cols,
                            p.display_offset,
                            &mut row_scratch.hints,
                        );
                        let label_row;
                        let row = match (p.hint_labels.as_deref(), p.label_style_base) {
                            (Some(labels), Some(style_base)) => {
                                match crate::grid_emit::overlay_hint_labels(
                                    row,
                                    labels,
                                    source_y,
                                    p.display_offset,
                                    style_base,
                                    &mut row_scratch.hints,
                                ) {
                                    Some(overlaid) => {
                                        label_row = overlaid;
                                        &label_row
                                    }
                                    None => row,
                                }
                            }
                            _ => row,
                        };
                        // A credential prompt's icon is painted into a copy
                        // of the row; the terminal's own row never changes.
                        let icon_row;
                        let row = match crate::grid_emit::overlay_output_icon(
                            row,
                            p.output_accents.icon(source_y),
                        ) {
                            Some(overlaid) => {
                                icon_row = overlaid;
                                &icon_row
                            }
                            None => row,
                        };
                        let classification = p.output_classifications.get(source_y).copied().flatten();
                        crate::grid_emit::build_row_bg_classified(
                            row,
                            cols,
                            style_table,
                            renderer_ref,
                            &p.term_colors,
                            row_sel,
                            &row_scratch.hints,
                            rasterizer,
                            &mut row_scratch.backgrounds,
                            classification,
                        );
                        let cursor_col_for_row = if p.cursor_visible
                            && (y as u16) == p.cursor_row
                            && p.cursor_shape != rio_backend::ansi::CursorShape::Hidden
                        {
                            Some(p.cursor_col)
                        } else {
                            None
                        };
                        let mut probe = pick
                            .filter(|pick| pick.route_id == p.route_id && pick.row == y)
                            .filter(|pick| pick.column < cols.min(row.inner.len()))
                            .map(|pick| {
                                let (column, has_text) =
                                    crate::grid_emit::clicked_cell(row, pick.column);
                                (
                                    crate::grid_emit::CellProbe {
                                        column,
                                        foreground: None,
                                    },
                                    has_text,
                                )
                            });
                        let input_accents = p.input_accents.get(source_y)
                            .filter(|row| !row.is_empty())
                            .map(|row| (row.as_slice(), command_theme.get_or_init(|| {
                                crate::renderer::ui_theme::UiTheme::from_colors(&renderer_ref.named_colors)
                            })));
                        crate::grid_emit::build_row_fg_probed(
                            row,
                            cols,
                            y as u16,
                            style_table,
                            &p.extras,
                            renderer_ref,
                            &p.term_colors,
                            rasterizer,
                            grid,
                            p.font_px,
                            p.cell_w,
                            p.cell_h,
                            row_sel,
                            &row_scratch.hints,
                            &font_library,
                            p.route_id,
                            cursor_col_for_row,
                            &mut row_scratch.foregrounds,
                            classification,
                            input_accents,
                            crate::grid_emit::output_accents_at(&p.output_accents, source_y)
                                .map(|spans| crate::grid_emit::OutputPaint {
                                    spans,
                                    ink: structure_ink.get_or_init(|| {
                                        crate::output_structure::StructureInk::new(
                                            command_theme.get_or_init(|| {
                                                crate::renderer::ui_theme::UiTheme::from_colors(&renderer_ref.named_colors)
                                            }),
                                            &renderer_ref.presentation.structure,
                                        )
                                    }),
                                }),
                            probe.as_mut().map(|(probe, _)| probe),
                        );
                        if let Some((probe, has_text)) = probe {
                            if let Some(background) =
                                row_scratch.backgrounds.get(probe.column)
                            {
                                let terminal = renderer_ref.color(
                                    rio_backend::config::colors::NamedColor::Background
                                        as usize,
                                    &p.term_colors,
                                );
                                picked = Some(crate::grid_emit::seen_color(
                                    probe.foreground.filter(|_| has_text),
                                    background.rgba,
                                    crate::automexia::presentation::normalized_to_u8(
                                        terminal,
                                    ),
                                ));
                            }
                        }
                        grid.write_row(
                            y as u32,
                            &row_scratch.backgrounds,
                            &row_scratch.foregrounds,
                        );
                    };

                match rows_to_rebuild {
                    RowsToRebuild::None => {
                        // Nothing to rebuild — previous frame's
                        // CellBg/CellText stay resident. The GPU
                        // pass below still runs so updated uniforms
                        // (cursor_pos moved, etc.) take effect.
                    }
                    RowsToRebuild::All => {
                        // Clear the flag before rebuilding so an
                        // atlas-full clear inside `rebuild_row` can
                        // re-set it for the recovery pass below.
                        grid.mark_full_rebuild_done();
                        #[allow(clippy::needless_range_loop)]
                        for y in 0..p.visible_rows.len() {
                            rebuild_row(p, y, grid, rasterizer);
                        }
                    }
                    RowsToRebuild::Dirty => {
                        // Walk the snapshot rows; rebuild + clear the
                        // per-row dirty bit. Set by `snapshot_visible`
                        // for rows it copied this frame; cleared here
                        // so next frame starts clean.
                        #[allow(clippy::needless_range_loop)]
                        for y in 0..p.visible_rows.len() {
                            let Some(source_y) = p.command_rows.source_row(y) else {
                                continue;
                            };
                            if !p.visible_rows[source_y].dirty {
                                continue;
                            }
                            rebuild_row(p, y, grid, rasterizer);
                            p.visible_rows[source_y].dirty = false;
                        }
                    }
                }

                // Atlas-full recovery: the backend cleared the atlas
                // during the rebuild above, so rows written before the
                // clear reference stale slots. Re-emit everything.
                if grid.needs_full_rebuild() {
                    grid.mark_full_rebuild_done();
                    for y in 0..p.visible_rows.len() {
                        rebuild_row(p, y, grid, rasterizer);
                    }
                }

                // Cursor pipeline (`addCursor` /
                // `cursor.style()`):
                // 1. Decide render style with strict priority:
                // preedit > visible > focused > blink > shape.
                // 2. Some(style): build the sprite for the block
                // slot (drawn under text; the bg-tint uniforms
                // below make the bg fragment paint the block +
                // the text shader invert the underlying glyph)
                // or the tail slot (bar/underline, drawn over
                // text). None: both stay empty + zero uniforms.
                // 3. One `grid.set_cursor(block, tail)` call
                // replaces both slots. It diffs against last
                // frame and only dirties cursor buffers on
                // change — do NOT clear the slots beforehand,
                // that would dirty them every frame.
                let render_style = crate::grid_emit::cursor_render_style(
                    crate::grid_emit::CursorRenderInputs {
                        visible: p.cursor_visible,
                        focused: p.is_active && self.renderer.is_window_focused,
                        blink_visible: p.cursor_blink_visible,
                        blinking: p.cursor_blinking,
                        preedit: p.cursor_preedit,
                        shape: p.cursor_shape,
                    },
                );
                let mut block_cursor: Option<rio_backend::sugarloaf::grid::CellText> =
                    None;
                let mut tail_cursor: Option<rio_backend::sugarloaf::grid::CellText> =
                    None;
                if let Some(style) = render_style {
                    let cell_w = p.cell_w.round().clamp(1.0, u32::MAX as f32) as u32;
                    let cell_h = p.cell_h.round().clamp(1.0, u32::MAX as f32) as u32;
                    let cursor_color = [
                        (p.cursor_color[0].clamp(0.0, 1.0) * 255.0) as u8,
                        (p.cursor_color[1].clamp(0.0, 1.0) * 255.0) as u8,
                        (p.cursor_color[2].clamp(0.0, 1.0) * 255.0) as u8,
                        255,
                    ];
                    if let Some((is_block, cell)) = crate::grid_emit::cursor_sprite_cell(
                        grid,
                        style,
                        p.cursor_col,
                        p.cursor_row,
                        cursor_color,
                        cell_w,
                        cell_h,
                    ) {
                        if is_block {
                            block_cursor = Some(cell);
                        } else {
                            tail_cursor = Some(cell);
                        }
                    }
                }
                grid.set_cursor(block_cursor.as_slice(), tail_cursor.as_slice());

                // Panel's grid origin in drawable-pixel space =
                // window scaled_margin + the panel's layout rect
                // offset inside the root container. Snap to integer
                // pixels so `cell_size * grid_pos + grid_padding`
                // always lands on pixel boundaries. Without this, a
                // fractional margin (e.g. Taffy layout computing
                // 10.5px offsets) shifts the whole grid half a pixel
                // and the bg fragment's
                // `floor((pixel - padding) / cell_size)` disagrees
                // with the text vertex's `cell_size * grid_pos`
                // about where cell boundaries are → visible seams.
                let panel_left = (scaled_margin.left + p.layout_rect[0]).round();
                let panel_top = (scaled_margin.top + p.layout_rect[1]).round();

                // Bg-tint uniforms fire ONLY for the active block
                // style — the bg shader paints the cursor cell in
                // `cursor_bg_color` and the text shader swaps glyph
                // fg to `cursor_color` (so the character inverts on
                // top of the block). All other styles (bar /
                // underline / hollow) draw via the sprite emitted
                // above; their bg/text stays untouched. Same gate as
                // .
                let (cursor_pos, cursor_col_u, cursor_bg_u) = if matches!(
                    render_style,
                    Some(crate::grid_emit::CursorRenderStyle::Block)
                ) {
                    (
                        [p.cursor_col as u32, p.cursor_row as u32],
                        [bg_col[0], bg_col[1], bg_col[2], bg_col[3]],
                        [p.cursor_color[0], p.cursor_color[1], p.cursor_color[2], 1.0],
                    )
                } else {
                    ([u32::MAX; 2], [0.0; 4], [0.0; 4])
                };

                let uniforms = rio_backend::sugarloaf::grid::GridUniforms {
                    projection:
                        rio_backend::sugarloaf::components::core::orthographic_projection(
                            window_size.width,
                            window_size.height,
                        ),
                    // grid_padding = (top, right, bottom, left). The
                    // bg shader only reads `.w` (left) + `.x` (top)
                    // to anchor the grid, so right/bottom can stay
                    // 0. padding_extend is 0 too — each panel's
                    // grid must stay bounded to its own rect so
                    // sibling panels / the window margin aren't
                    // painted by this grid. The full-window bg fill
                    // (re-enabled in sugarloaf's render_metal) now
                    // handles the space outside all panels.
                    grid_padding: [panel_top, 0.0, 0.0, panel_left],
                    cursor_color: cursor_col_u,
                    cursor_bg_color: cursor_bg_u,
                    cell_size: [p.cell_w, p.cell_h],
                    grid_size: [p.cols, p.rows],
                    cursor_pos,
                    _pad_cursor: [0; 2],
                    min_contrast: 0.0,
                    flags: 0,
                    padding_extend: 0,
                    input_colorspace,
                };

                frame_grids.push((grid, uniforms));
            }

            // A pick whose pane was not drawn found nothing.
            let answered_pick = pick.is_some();
            if answered_pick {
                self.settings_view.finish_color_pick(picked);
            }

            if should_present {
                if frame_grids.is_empty() {
                    self.sugarloaf.render();
                } else {
                    self.sugarloaf.render_with_grids(&mut frame_grids);
                }
                // A dropped frame (no drawable, e.g. right after wake)
                // already consumed this frame's damage; without a retry
                // the content is lost until unrelated PTY traffic.
                let frame_dropped = self.sugarloaf.take_frame_dropped();
                #[cfg(feature = "application-benchmarks")]
                if !frame_dropped {
                    let size = self.sugarloaf.window_size();
                    crate::application_benchmarks::record(
                        self.benchmark_window,
                        crate::application_benchmarks::Kind::Present,
                        [panels.len() as u32, size.width as u32, size.height as u32],
                    );
                    if benchmark_fixture_markers != 0 {
                        let image_overlays = self
                            .sugarloaf
                            .image_overlays
                            .values()
                            .map(Vec::len)
                            .sum::<usize>();
                        if image_overlays == 0 || self.sugarloaf.image_data.is_empty() {
                            // A text sentinel alone cannot prove image decoding and
                            // composition have reached a submitted frame.
                            benchmark_fixture_markers &= 1;
                        }
                        crate::application_benchmarks::record(
                            self.benchmark_window,
                            crate::application_benchmarks::Kind::Fixture,
                            [benchmark_fixture_markers, image_overlays as u32, 0],
                        );
                    }
                }
                #[cfg(feature = "native-gui-test-hooks")]
                if let Some(pending) = self.pending_native_snapshot.take() {
                    if !frame_dropped {
                        if let Err(error) = pending.publish() {
                            tracing::warn!(
                                "could not publish presented native resize snapshot: {error}"
                            );
                        }
                    }
                }
                if frame_dropped {
                    self.mark_dirty();
                    self.context_manager.request_render();
                }
            } else {
                // Nothing to draw this frame, but `Renderer::run`
                // (plus overlays, borders, scrollbars, …) already
                // pushed into sugarloaf's per-frame queues. Drain
                // them so the next presented frame doesn't
                // composite them on top of their re-pushed selves.
                self.sugarloaf.discard_frame();
                #[cfg(feature = "native-gui-test-hooks")]
                {
                    self.pending_native_snapshot = None;
                }
            }

            // Return each panel's snapshot buffers to the matching
            // context's `renderable_content` so the next frame's
            // `Renderer::run` can reuse the existing allocations
            // (rows, per-cell styles, extras table). Closed routes
            // simply drop their PanelFrame; the context (and its
            // renderable_content) is gone too.
            for (_, item) in self
                .context_manager
                .current_grid_mut()
                .contexts_mut()
                .iter_mut()
            {
                let route_id = item.val.route_id;
                if let Some(idx) = panels.iter().position(|p| p.route_id == route_id) {
                    let p = panels.swap_remove(idx);
                    let mut style_table = p.style_table;
                    if let Some(base) = p.label_style_base {
                        style_table.truncate(base as usize);
                    }
                    item.val.renderable_content.visible_rows = p.visible_rows;
                    item.val.renderable_content.output_classifications =
                        p.output_classifications;
                    item.val.renderable_content.output_accents = p.output_accents;
                    item.val.renderable_content.input_accents.rows = p.input_accents;
                    item.val.renderable_content.command_rows = p.command_rows;
                    item.val.renderable_content.inline_tables = p.inline_tables;
                    item.val.renderable_content.style_table = style_table;
                    item.val.renderable_content.extras = p.extras;
                    item.val.renderable_content.hint_labels = p.hint_labels;
                }
            }
            panels.clear();
            // The frame that was just drawn still shows the picking hint.
            if answered_pick {
                self.mark_dirty();
                self.context_manager.request_render();
            }
        }

        // Mark as dirty if we need continuous rendering (e.g.,
        // indeterminate progress bar, trail cursor animation). UI-only
        // — terminal cells didn't change, but we want the next vsync
        // to fire a render so overlays/animations tick forward.
        if has_animation {
            self.context_manager
                .current_mut()
                .renderable_content
                .pending_update
                .set_dirty();
        }

        if let Some(wake_in) = self.renderer.scrollbar.next_wake_in() {
            self.context_manager
                .schedule_render_on_route(wake_in.as_millis() as u64);
        }

        // In case the configuration of blinking cursor is enabled
        // TODO: enable blinking for selection after adding debounce (https://github.com/raphamorim/rio/issues/437)
        if self.renderer.is_window_focused
            && self.renderer.config_has_blinking_enabled
            && self.selection_is_empty()
            && self
                .context_manager
                .current()
                .renderable_content
                .has_blinking_enabled
        {
            self.context_manager
                .blink_cursor(self.renderer.config_blinking_interval);
        }

        window_update
    }

    /// Renderer-neutral control surface for native GUI tests. It exists only
    /// in explicitly feature-gated test builds, performs no work without the
    /// environment opt-in, and avoids flaky OCR/focus-dependent automation.
    #[cfg(feature = "native-gui-test-hooks")]
    fn process_native_test_control(&mut self) {
        let Some(path) = std::env::var_os("AUTOMEXIA_NATIVE_TEST_CONTROL") else {
            return;
        };
        let Ok(control) = std::fs::read_to_string(path) else {
            return;
        };
        let control = control.trim().to_string();
        if control.is_empty() || control == self.native_test_last_control {
            return;
        }
        self.native_test_last_control.clone_from(&control);
        if !claim_native_test_control(&control) {
            return;
        }

        let mut fields = control.splitn(3, ':');
        let action = fields.next().unwrap_or_default();
        let _sequence = fields.next();
        match action {
            "open-customizations" => self.context_manager.open_customizations(),
            "open-terminal-appearance" => self.context_manager.open_terminal_appearance(),
            "open-quick-actions" => {
                self.renderer.confirm_quit.set_active(false);
                self.open_action_center();
            }
            "open-themes" => self.context_manager.open_theme_gallery(),
            "restore-previous" => self.context_manager.restore_previous_session(),
            "open-palette" => {
                self.renderer.confirm_quit.set_active(false);
                self.renderer.command_palette.set_enabled(true);
                self.mark_dirty();
            }
            "open-connection-hub" => {
                self.renderer.command_palette.set_enabled(false);
                self.renderer.confirm_quit.set_active(false);
                self.open_connection_hub();
                self.mark_dirty();
            }
            "open-pane-search" => {
                self.renderer.command_palette.set_enabled(false);
                self.renderer.confirm_quit.set_active(false);
                self.start_search(Direction::Right);
                self.mark_dirty();
            }
            "open-workspace-search" => {
                self.renderer.command_palette.set_enabled(false);
                self.renderer.confirm_quit.set_active(false);
                self.start_workspace_search(Direction::Right);
                self.mark_dirty();
            }
            "set-search-query-hex" => {
                let payload = fields.next().unwrap_or_default();
                if self.search_active()
                    && payload.len() <= MAX_SEARCH_QUERY_BYTES.saturating_mul(2)
                {
                    if let Some(bytes) = decode_native_test_hex(payload) {
                        if let Ok(query) = std::str::from_utf8(&bytes) {
                            for character in query.chars() {
                                self.search_input(character);
                            }
                            self.sync_search_overlay();
                            self.mark_dirty();
                        }
                    }
                }
            }
            "focus-search-scope" => {
                if self.search_active() {
                    self.renderer.search.focus_scope();
                    self.mark_dirty();
                }
            }
            "close-search" => {
                if self.search_active() {
                    self.search_state.dfas = None;
                    self.exit_search();
                }
            }
            "confirm-quit" => {
                self.renderer.command_palette.set_enabled(false);
                self.renderer.confirm_quit.set_active(true);
                self.mark_dirty();
            }
            "dismiss-modal" => {
                self.renderer.command_palette.set_enabled(false);
                self.renderer.confirm_quit.set_active(false);
                self.mark_dirty();
            }
            "toggle-fullscreen" => self.context_manager.toggle_full_screen(),
            "new-window" => {
                self.context_manager.create_new_window();
            }
            "window-tab" => {
                if self.create_tab_context() {
                    self.mark_dirty();
                }
            }
            "clear-parked-tabs" => {
                self.context_manager.clear_parked_topologies();
                self.mark_dirty();
            }
            "clone-right" => self.clone_split_right(),
            "clone-down" => self.clone_split_down(),
            "local-tab" => {
                let rich_text_id = next_rich_text_id();
                if self
                    .context_manager
                    .clone_local_tab(rich_text_id, &mut self.sugarloaf)
                {
                    self.relayout_current_grid();
                    self.mark_dirty();
                }
            }
            "select-local" => {
                let index = fields.next().and_then(|value| value.parse::<usize>().ok());
                if index.is_some_and(|index| {
                    self.context_manager
                        .select_local_tab(index, &mut self.sugarloaf)
                }) {
                    self.mark_dirty();
                }
            }
            "select-local-next" => {
                if self
                    .context_manager
                    .select_next_local_tab(&mut self.sugarloaf)
                {
                    self.resize_top_or_bottom_line();
                    self.mark_dirty();
                }
            }
            "select-local-prev" => {
                if self
                    .context_manager
                    .select_prev_local_tab(&mut self.sugarloaf)
                {
                    self.resize_top_or_bottom_line();
                    self.mark_dirty();
                }
            }
            "close-local" => {
                let index = fields.next().and_then(|value| value.parse::<usize>().ok());
                if index.is_some_and(|index| {
                    self.context_manager
                        .close_local_tab(index, &mut self.sugarloaf)
                }) {
                    self.relayout_current_grid();
                    self.mark_dirty();
                }
            }
            "select-prev" => {
                self.context_manager.select_prev_split();
                self.resize_top_or_bottom_line();
                self.mark_dirty();
            }
            "select-pane" => {
                let direction = match fields.next() {
                    Some("left") => Some(crate::layout::PaneDirection::Left),
                    Some("right") => Some(crate::layout::PaneDirection::Right),
                    Some("up") => Some(crate::layout::PaneDirection::Up),
                    Some("down") => Some(crate::layout::PaneDirection::Down),
                    _ => None,
                };
                if direction.is_some_and(|direction| {
                    self.context_manager.select_split_direction(direction)
                }) {
                    self.resize_top_or_bottom_line();
                    self.mark_dirty();
                }
            }
            "preview-image" => {
                let Some(path) = fields.next() else {
                    return;
                };
                let Some(candidate) =
                    crate::image_preview::PreviewCandidate::new(path, None, None)
                else {
                    tracing::warn!("ignored invalid native preview test path");
                    return;
                };
                let Some((route_id, pane)) = self
                    .context_manager
                    .current_grid()
                    .current_item()
                    .map(|item| {
                        (
                            item.val.route_id,
                            crate::layout::pane_terminal_rect_with_footer(
                                item.layout_rect,
                                self.sugarloaf.scale_factor(),
                                item.tab_count(),
                                self.renderer.presentation.interface.footer,
                            ),
                        )
                    })
                else {
                    return;
                };
                self.image_preview.show_selection(
                    candidate,
                    route_id,
                    crate::image_preview::PreviewAnchor {
                        x: pane[0] + pane[2] * 0.5,
                        y: pane[1] + pane[3] * 0.5,
                    },
                    &mut self.sugarloaf,
                );
                self.mark_dirty();
            }
            "dismiss-preview" => {
                if self.dismiss_image_preview() {
                    self.mark_dirty();
                }
            }
            "extend-selection" => {
                let motion = match fields.next() {
                    Some("left") => Some(SelectionMotion::Left),
                    Some("right") => Some(SelectionMotion::Right),
                    Some("up") => Some(SelectionMotion::Up),
                    Some("down") => Some(SelectionMotion::Down),
                    Some("word-left") => Some(SelectionMotion::WordLeft),
                    Some("word-right") => Some(SelectionMotion::WordRight),
                    _ => None,
                };
                if let Some(motion) = motion {
                    self.extend_selection(motion);
                } else {
                    tracing::warn!("ignored invalid native selection motion");
                }
            }
            "clear-selection" => {
                self.clear_selection();
                self.mark_dirty();
            }
            "write-line" => {
                let Some(line) = fields.next() else {
                    return;
                };
                let win32_input = self.get_mode().contains(Mode::WIN32_INPUT);
                let bytes = native_test_line_input(line, win32_input);
                self.context_manager
                    .current_mut()
                    .messenger
                    .send_write(bytes);
            }
            "write-text" => {
                let Some(text) = fields.next() else {
                    return;
                };
                let win32_input = self.get_mode().contains(Mode::WIN32_INPUT);
                let bytes = native_test_text_input(text, win32_input);
                self.context_manager
                    .current_mut()
                    .messenger
                    .send_write(bytes);
            }
            "input-text" => {
                let Some(text) = fields.next() else {
                    return;
                };
                self.paste(text, false);
            }
            "ime-preedit-hex" => {
                let Some(encoded) = fields.next().filter(|value| value.len() <= 8192)
                else {
                    return;
                };
                let Some(bytes) = decode_native_test_hex(encoded) else {
                    return;
                };
                let Ok(text) = String::from_utf8(bytes) else {
                    return;
                };
                let end = text.len();
                self.terminal_ime(rio_window::event::Ime::Enabled);
                self.terminal_ime(rio_window::event::Ime::Preedit(
                    text,
                    Some((end, end)),
                ));
            }
            "ime-cancel" => self.terminal_ime(rio_window::event::Ime::Disabled),
            "write-hex" => {
                let Some(encoded) = fields.next() else {
                    return;
                };
                let Some(bytes) = decode_native_test_hex(encoded) else {
                    tracing::warn!("ignored malformed native test hex input");
                    return;
                };
                self.context_manager
                    .current_mut()
                    .messenger
                    .send_write(bytes);
            }
            _ => tracing::warn!("ignored unknown native test control {action:?}"),
        }
    }

    /// Update IME cursor position based on terminal cursor position
    /// This should be called after rendering to ensure cursor position is current
    pub fn update_ime_cursor_position_if_needed(
        &mut self,
        window: &rio_window::window::Window,
    ) {
        // Settings is native text input; the terminal cursor workaround does
        // not disable placement for its search composition window.
        if self.settings_view.is_open() {
            self.update_settings_ime_cursor(window);
            return;
        }
        if !self.context_manager.config.keyboard.ime_cursor_positioning {
            return;
        }

        if let Some((x, y, height)) = self.composition_caret.filter(|_| {
            self.composition_owner.route() == Some(self.context_manager.current_route())
        }) {
            if self.last_ime_cursor_pos != Some((x, y)) {
                window.set_ime_cursor_area(
                    rio_window::dpi::PhysicalPosition::new(f64::from(x), f64::from(y)),
                    rio_window::dpi::PhysicalSize::new(1.0, f64::from(height)),
                );
                self.last_ime_cursor_pos = Some((x, y));
            }
            return;
        }

        let current_grid = self.context_manager.current_grid();
        let scaled_margin = current_grid.get_scaled_margin();

        let Some(current_item) = current_grid.current_item() else {
            return;
        };

        let layout = current_item.val.dimension;
        let cursor_pos = current_item.val.renderable_content.cursor.state.pos;

        // Calculate pixel position of cursor — canonical integer
        // stride (line_height already baked into cell_height).
        let cell_width = layout.cell.cell_width as f32;
        let cell_height = layout.cell.cell_height as f32;

        // Validate dimensions before calculation
        if cell_width <= 0.0 || cell_height <= 0.0 {
            tracing::warn!(
                "Invalid cell dimensions for IME cursor positioning: {}x{}",
                cell_width,
                cell_height
            );
            return;
        }

        // Panel origin: layout_rect is relative to root container,
        // add scaled_margin to get absolute screen position
        let panel_rect = crate::layout::pane_terminal_rect_with_footer(
            current_item.layout_rect,
            self.sugarloaf.scale_factor(),
            current_item.tab_count(),
            self.renderer.presentation.interface.footer,
        );
        let origin_x = panel_rect[0] + scaled_margin.left;
        let origin_y = panel_rect[1] + scaled_margin.top;

        // Convert grid position to pixel position
        let pixel_x =
            origin_x + (cursor_pos.col.0 as f32 * cell_width) + (cell_width * 0.5);
        let projected_row = current_item
            .val
            .renderable_content
            .command_rows
            .visual_row(cursor_pos.row.0.max(0) as usize);
        let pixel_y = origin_y + projected_row.max(0) as f32 * cell_height;

        // Validate final coordinates
        if pixel_x.is_nan() || pixel_y.is_nan() || pixel_x < 0.0 || pixel_y < 0.0 {
            tracing::warn!("Invalid IME cursor coordinates: ({}, {})", pixel_x, pixel_y);
            return;
        }

        // Check if position has changed significantly to avoid unnecessary updates
        if let Some((last_x, last_y)) = self.last_ime_cursor_pos {
            if (pixel_x - last_x).abs() < 1.0 && (pixel_y - last_y).abs() < 1.0 {
                return; // Position hasn't changed significantly
            }
        }

        // Update last position
        self.last_ime_cursor_pos = Some((pixel_x, pixel_y));

        // Set IME cursor area
        window.set_ime_cursor_area(
            rio_window::dpi::PhysicalPosition::new(pixel_x as f64, pixel_y as f64),
            rio_window::dpi::PhysicalSize::new(cell_width as f64, cell_height as f64),
        );
    }

    fn remember_hint_key(&mut self, key: &rio_window::event::KeyEvent) {
        self.retain_overlay_key(key);
    }

    /// An overlay that took this key keeps it until release, so that a repeat
    /// cannot reach the terminal after the overlay closes.
    fn retain_overlay_key(&mut self, key: &rio_window::event::KeyEvent) {
        if key.state == ElementState::Pressed
            && !self.overlay_key_releases.contains(&key.physical_key)
            && self.overlay_key_releases.len() < 512
        {
            self.overlay_key_releases.push(key.physical_key);
        }
    }

    fn validate_hint_snapshot(&mut self) -> bool {
        if !self.hint_state.is_active() {
            return false;
        }
        let current = self.context_manager.current();
        let valid = self.hint_route == Some(current.route_id)
            && self.hint_state.is_current(&*current.terminal.lock());
        if !valid {
            self.stop_hint_mode_if_active();
        }
        valid
    }

    fn process_hint_key(
        &mut self,
        key: &rio_window::event::KeyEvent,
        clipboard: &mut Clipboard,
    ) -> bool {
        if !self.hint_state.is_active() {
            return false;
        }
        self.remember_hint_key(key);
        if key.state != ElementState::Pressed || key.repeat {
            return true;
        }
        if !self.validate_hint_snapshot() {
            self.mark_dirty();
            return true;
        }
        use crate::hints::KeyIntent;
        let mods = self.modifiers.state();
        match crate::hints::key_intent(
            &key.logical_key,
            mods,
            key.state == ElementState::Pressed,
            key.repeat,
        ) {
            KeyIntent::Close => self.stop_hint_mode_if_active(),
            KeyIntent::Next(forward) => self.hint_state.cycle(forward),
            KeyIntent::Pan(forward) => self.hint_state.pan(forward),
            KeyIntent::Activate => {
                let selected = self.hint_state.focused().cloned();
                if let Some(selected) = selected {
                    let allowed = !matches!(
                        selected.hint.action,
                        rio_backend::config::hints::HintAction::Action {
                            action: rio_backend::config::hints::HintInternalAction::Open
                        }
                    ) || crate::hints::safe_open_target(&selected.text);
                    if allowed {
                        let selected = self.hint_state.activate().expect("focused match");
                        self.execute_hint_action(&selected, clipboard);
                        if !self.hint_state.is_active() {
                            self.hint_route = None;
                            self.context_manager.current_mut().set_hyperlink_range(None);
                        }
                    }
                }
            }
            KeyIntent::Copy => {
                if let Some(selected) = self.hint_state.focused() {
                    clipboard.set(ClipboardType::Clipboard, selected.text.clone());
                }
            }
            KeyIntent::Backspace => {
                let term = self.context_manager.current().terminal.lock();
                self.hint_state.keyboard_input(&*term, '\x08');
            }
            KeyIntent::Label(c) => {
                let term = self.context_manager.current().terminal.lock();
                self.hint_state.keyboard_input(&*term, c);
            }
            _ => (),
        }
        self.update_hint_state();
        self.mark_dirty();
        true
    }

    pub(crate) fn handle_hint_window_event(
        &mut self,
        event: &rio_window::event::WindowEvent,
        clipboard: &mut Clipboard,
    ) -> bool {
        use rio_window::event::WindowEvent;
        // Leave the covered hint state intact and let the same confirmation
        // owner receive the first key/click, including Escape and Y/N.
        if self.renderer.confirm_quit.is_active() {
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            if self.consume_overlay_key_release(event) {
                return true;
            }
            return self.process_hint_key(event, clipboard);
        }
        if !self.hint_state.is_active() {
            return false;
        }
        match event {
            WindowEvent::Ime(_) | WindowEvent::Touch(_) | WindowEvent::DroppedFile(_) => {
                true
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => {
                self.stop_hint_mode_if_active();
                self.mark_dirty();
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse.x = position.x.max(0.0);
                self.mouse.y = position.y.max(0.0);
                true
            }
            WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Focused(false) => {
                self.stop_hint_mode_if_active();
                self.mark_dirty();
                false
            }
            _ => false,
        }
    }

    fn stop_hint_mode_if_active(&mut self) {
        if self.hint_state.is_active() {
            self.hint_state.stop();
            let route = self.hint_route;
            for grid in self.context_manager.contexts_mut() {
                for context in grid.contexts_mut().values_mut() {
                    let ctx = context.context_mut();
                    if Some(ctx.route_id) == route {
                        ctx.set_hyperlink_range(None);
                        ctx.renderable_content.hint_labels = None;
                        ctx.renderable_content.hint_matches = None;
                        ctx.renderable_content.pending_update.set_terminal_damage(
                            rio_backend::event::TerminalDamage::Full,
                        );
                    }
                }
            }
            self.hint_route = None;
            self.context_manager.current_mut().set_hyperlink_range(None);
            self.update_hint_state();
        }
    }

    /// Start hint mode with the given hint configuration
    pub fn start_hint_mode(
        &mut self,
        hint: std::rc::Rc<rio_backend::config::hints::Hint>,
    ) {
        if self.search_active() || self.table_view.is_open() {
            return;
        }
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        self.dismiss_image_preview();
        self.renderer.command_palette.set_enabled(false);
        self.hint_route = Some(self.context_manager.current().route_id);
        self.hint_state.start(hint);
        let terminal = self.context_manager.current().terminal.lock();
        self.hint_state.update_matches(&*terminal);
        drop(terminal);

        // Update hint state and trigger damage tracking
        self.update_hint_state();

        self.mark_dirty();
    }

    /// What a hint should hand to a launcher: the match text, or the path it
    /// resolves to against the terminal's OSC 7 CWD when it names one that
    /// exists. URLs and non-existent paths come back unchanged.
    fn hint_open_target(&self, hint_match: &crate::hints::HintMatch) -> Option<String> {
        if self
            .context_manager
            .current()
            .terminal
            .lock()
            .integration_scope_active()
        {
            return remote_hint_can_open(&hint_match.text)
                .then(|| hint_match.text.clone());
        }
        // URI activation has no filesystem discovery. Preserve exact OSC 8
        // spelling, including uppercase schemes and meaningful punctuation.
        if url::Url::parse(&hint_match.text).is_ok()
            && !(cfg!(windows) && hint_match.text.as_bytes().get(1) == Some(&b':'))
        {
            return Some(hint_match.text.clone());
        }
        // Cloned so the terminal lock is released before resolving, which
        // goes to the filesystem.
        let cwd = self
            .context_manager
            .current()
            .terminal
            .lock()
            .current_directory
            .clone();
        match crate::hints::resolve_path_for_opening(&hint_match.text, cwd.as_deref()) {
            Some(resolved) => Some(resolved.to_string_lossy().into_owned()),
            None => Some(hint_match.text.clone()),
        }
    }

    /// Execute the action for a selected hint
    fn execute_hint_action(
        &mut self,
        hint_match: &crate::hints::HintMatch,
        clipboard: &mut Clipboard,
    ) {
        use rio_backend::config::hints::{HintAction, HintCommand, HintInternalAction};

        match &hint_match.hint.action {
            HintAction::Action { action } => match action {
                HintInternalAction::Copy => {
                    clipboard.set(ClipboardType::Clipboard, hint_match.text.clone());
                }
                HintInternalAction::Paste => {
                    self.paste(&hint_match.text, true);
                }
                HintInternalAction::Select => {
                    // Set selection to the hint match
                    let selection = rio_backend::selection::SelectionRange::new(
                        hint_match.start,
                        hint_match.end,
                        false, // not a block selection
                    );
                    self.context_manager
                        .current_mut()
                        .set_selection(Some(selection));
                    self.mark_dirty();
                }
                HintInternalAction::MoveViModeCursor => {
                    // Move vi mode cursor to hint position
                    let mut terminal = self.context_manager.current().terminal.lock();
                    terminal.vi_mode_cursor.pos = hint_match.start;
                    drop(terminal);
                    self.mark_dirty();
                }
                HintInternalAction::Open => {
                    if !crate::hints::safe_open_target(&hint_match.text) {
                        return;
                    }
                    self.open_link(&hint_match.text);
                }
            },
            HintAction::Command { command } => {
                let Some(arg_text) = self.hint_open_target(hint_match) else {
                    return;
                };

                match command {
                    HintCommand::Simple(program) => {
                        self.exec(program, [&arg_text]);
                    }
                    HintCommand::WithArgs { program, args } => {
                        let mut all_args = args.clone();
                        all_args.push(arg_text);
                        self.exec(program, &all_args);
                    }
                }
            }
        }
    }

    /// Update hint state and trigger appropriate damage tracking
    pub fn update_hint_state(&mut self) {
        use rio_backend::event::TerminalDamage;

        if self.hint_state.is_active() {
            let range = self.hint_state.focused().map(|hint| {
                rio_backend::selection::SelectionRange::new(hint.start, hint.end, false)
            });
            self.context_manager
                .current_mut()
                .set_hyperlink_range(range);
            // Update hint labels
            self.update_hint_labels();

            // Update hint matches in renderable content
            let matches: Vec<rio_backend::crosswords::search::Match> = self
                .hint_state
                .matches()
                .iter()
                .map(|hint_match| hint_match.start..=hint_match.end)
                .collect();
            self.context_manager
                .current_mut()
                .renderable_content
                .hint_matches = Some(matches);

            // Hint state changed (search input, label visibility,
            // match selection). The visualization changes per-cell —
            // hint highlights, label glyphs — without touching cell
            // content, so we mark each affected line dirty on the
            // live grid. The next snapshot picks them up via the
            // per-row dirty walk and sets `visible_rows[y].dirty` so
            // GPU emit re-emits those rows. Coarse fallback when we
            // can't compute affected lines: `Full`.
            {
                let current = self.context_manager.current_mut();
                let hint_labels = current.renderable_content.hint_labels.clone();
                let hint_matches = current.renderable_content.hint_matches.clone();
                let mut terminal = current.terminal.lock();
                let display_offset = terminal.display_offset();
                let screen_lines = terminal.screen_lines();

                let visible_grid_line = |line: i32| -> bool {
                    let viewport_row = line + display_offset as i32;
                    viewport_row >= 0 && (viewport_row as usize) < screen_lines
                };
                let mut dirty_lines: Vec<i32> = Vec::new();
                for label in hint_labels.iter().flatten() {
                    let line = label.position.row.0;
                    if visible_grid_line(line) {
                        dirty_lines.push(line);
                    }
                }
                if let Some(hint_matches) = &hint_matches {
                    for hint_match in hint_matches {
                        for line in hint_match.start().row.0..=hint_match.end().row.0 {
                            if visible_grid_line(line) {
                                dirty_lines.push(line);
                            }
                        }
                    }
                }
                let any = !dirty_lines.is_empty();
                for line in dirty_lines {
                    terminal.grid[rio_backend::crosswords::pos::Line(line)].dirty = true;
                }
                drop(terminal);

                current
                    .renderable_content
                    .pending_update
                    .set_terminal_damage(if any {
                        TerminalDamage::Partial
                    } else {
                        TerminalDamage::Full
                    });
            }
        } else if !self.search_active() {
            // Clear hint state only if search is not active,
            // since search also uses hint_matches for highlighting
            self.context_manager
                .current_mut()
                .renderable_content
                .hint_matches = None;
            self.context_manager
                .current_mut()
                .renderable_content
                .hint_labels = None;
            // Force full damage to clear all hint highlights
            let current = self.context_manager.current_mut();
            current
                .renderable_content
                .pending_update
                .set_terminal_damage(TerminalDamage::Full);
        }
    }

    fn update_hint_labels(&mut self) {
        use crate::context::renderable::HintLabel;

        let hint_labels = if self.hint_state.is_active() {
            Some(
                self.hint_state
                    .label_cells()
                    .into_iter()
                    .map(|(position, label, is_first)| HintLabel {
                        position,
                        label,
                        is_first,
                    })
                    .collect(),
            )
        } else {
            None
        };

        self.context_manager
            .current_mut()
            .renderable_content
            .hint_labels = hint_labels;
    }
}

/// Open `target` with whatever Windows has registered for it, without a
/// shell in the middle. `ShellExecuteW` takes the target as one string
/// rather than a command line, so metacharacters in it stay data.
#[cfg(windows)]
fn shell_execute_open(target: &str) {
    if let Err(error) = crate::automexia::desktop_open::open(target) {
        tracing::warn!("{error}");
    }
}

fn cmd_host_clear_allowed(mode: Mode, search_active: bool) -> bool {
    !search_active && !mode.intersects(Mode::ALT_SCREEN | Mode::VI | Mode::MOUSE_MODE)
}

#[cfg(test)]
use crate::hints::post_process_hyperlink_uri;

#[cfg(test)]
mod tests {
    #[test]
    fn menu_back_repeat_keeps_ownership_when_a_dialog_reveals_a_text_field() {
        let back = PhysicalKey::Code(rio_window::keyboard::KeyCode::Backspace);
        let other = PhysicalKey::Code(rio_window::keyboard::KeyCode::KeyA);
        let mut held = Some(back);
        assert!(!super::consume_menu_back_repeat(&mut held, other, false));
        for _ in 0..16 {
            assert!(super::consume_menu_back_repeat(&mut held, back, true));
        }
        assert!(!super::consume_menu_back_repeat(&mut held, back, false));
        assert!(held.is_none());
        assert!(!super::consume_menu_back_repeat(&mut held, back, true));
    }
    use super::*;

    #[test]
    fn cmd_host_clear_respects_search_vi_and_full_screen_ownership() {
        assert!(cmd_host_clear_allowed(Mode::empty(), false));
        assert!(cmd_host_clear_allowed(Mode::WIN32_INPUT, false));
        assert!(!cmd_host_clear_allowed(Mode::ALT_SCREEN, false));
        assert!(!cmd_host_clear_allowed(Mode::VI, false));
        assert!(!cmd_host_clear_allowed(Mode::MOUSE_MODE, false));
        assert!(!cmd_host_clear_allowed(Mode::empty(), true));
    }

    #[cfg(windows)]
    #[test]
    fn consumed_win32_releases_are_deduplicated_and_cleared_on_focus_loss() {
        use rio_window::keyboard::KeyCode;

        let key = PhysicalKey::Code(KeyCode::ArrowLeft);
        let mut releases = ConsumedWin32KeyReleases::default();
        releases.record_press(key);
        releases.record_press(key);
        assert!(releases.take_release(&key));
        assert!(!releases.take_release(&key));

        releases.record_press(key);
        releases.clear();
        assert!(!releases.take_release(&key));
    }

    #[test]
    fn workspace_search_starts_at_current_route_then_uses_visual_order() {
        assert_eq!(
            visible_search_route_order(vec![11, 22, 33, 44], 33),
            [33, 44, 11, 22]
        );
        assert_eq!(visible_search_route_order(vec![11, 22], 9_999), [11, 22]);
        assert!(visible_search_route_order(Vec::new(), 11).is_empty());
    }
    #[test]
    fn active_search_switches_both_directions_without_replacing_the_query() {
        let mut state = SearchState::default();
        state.history.push_front("retained query".to_string());
        state.history_index = Some(0);
        state.focused_match =
            Some(Pos::new(Line(2), Column(3))..=Pos::new(Line(2), Column(8)));

        let to_workspace = transition_active_search_scope(
            &mut state,
            SearchScope::Pane { route_id: 11 },
            SearchScope::Workspace,
        );
        assert_eq!(
            to_workspace,
            ActiveSearchScopeTransition::Switched(SearchScope::Workspace)
        );
        assert_eq!(state.regex().map(String::as_str), Some("retained query"));
        assert!(state.focused_match.is_none());

        let to_pane = transition_active_search_scope(
            &mut state,
            SearchScope::Workspace,
            SearchScope::Pane { route_id: 42 },
        );
        assert_eq!(
            to_pane,
            ActiveSearchScopeTransition::Switched(SearchScope::Pane { route_id: 42 })
        );
        assert_eq!(state.regex().map(String::as_str), Some("retained query"));
    }

    #[test]
    fn active_search_same_scope_only_refocuses_and_keeps_match_state() {
        let mut state = SearchState::default();
        state.history.push_front("needle".to_string());
        state.history_index = Some(0);
        state.focused_match =
            Some(Pos::new(Line(2), Column(3))..=Pos::new(Line(2), Column(8)));
        let scope = SearchScope::Pane { route_id: 7 };

        assert_eq!(
            transition_active_search_scope(&mut state, scope, scope),
            ActiveSearchScopeTransition::Refocused
        );
        assert_eq!(state.regex().map(String::as_str), Some("needle"));
        assert!(state.focused_match.is_some());
    }

    #[test]
    fn global_wrap_detection_defers_current_pane_until_other_panes() {
        let origin = Pos::new(Line(5), Column(4));
        let before = Pos::new(Line(2), Column(1))..=Pos::new(Line(2), Column(3));
        let after = Pos::new(Line(8), Column(1))..=Pos::new(Line(8), Column(3));

        assert!(search_match_wrapped(&before, origin, Direction::Right));
        assert!(!search_match_wrapped(&after, origin, Direction::Right));
        assert!(search_match_wrapped(&after, origin, Direction::Left));
        assert!(!search_match_wrapped(&before, origin, Direction::Left));
    }

    #[test]
    fn terminal_search_query_byte_limit_handles_multibyte_boundaries() {
        assert!(search_query_accepts_char(MAX_SEARCH_QUERY_BYTES - 1, 'a'));
        assert!(!search_query_accepts_char(MAX_SEARCH_QUERY_BYTES, 'a'));
        assert!(search_query_accepts_char(MAX_SEARCH_QUERY_BYTES - 4, '🦀'));
        assert!(!search_query_accepts_char(MAX_SEARCH_QUERY_BYTES - 3, '🦀'));
    }

    #[test]
    fn compatibility_inspector_key_policy_is_modal_idempotent_and_confirmed() {
        let none = ModifiersState::empty();
        let pressed = ElementState::Pressed;
        let released = ElementState::Released;
        let escape = Key::Named(NamedKey::Escape);
        let enter = Key::Named(NamedKey::Enter);
        let restore = Key::Character("r".into());
        let clear = Key::Character("C".into());
        let ordinary = Key::Character("x".into());

        assert_eq!(
            compatibility_inspector_key_action(&escape, pressed, none, false),
            CompatibilityInspectorKeyAction::Close
        );
        assert_eq!(
            compatibility_inspector_key_action(&escape, pressed, none, true),
            CompatibilityInspectorKeyAction::CancelClear
        );
        assert_eq!(
            compatibility_inspector_key_action(&restore, pressed, none, false),
            CompatibilityInspectorKeyAction::RestoreNewest
        );
        assert_eq!(
            compatibility_inspector_key_action(&clear, pressed, none, false),
            CompatibilityInspectorKeyAction::RequestClear
        );
        assert_eq!(
            compatibility_inspector_key_action(&clear, pressed, none, true),
            CompatibilityInspectorKeyAction::ConfirmClear
        );
        assert_eq!(
            compatibility_inspector_key_action(&enter, pressed, none, true),
            CompatibilityInspectorKeyAction::ConfirmClear
        );
        assert_eq!(
            compatibility_inspector_key_action(&ordinary, pressed, none, false),
            CompatibilityInspectorKeyAction::Consume
        );
        assert_eq!(
            compatibility_inspector_key_action(
                &restore,
                pressed,
                ModifiersState::CONTROL,
                false,
            ),
            CompatibilityInspectorKeyAction::Consume
        );
        assert_eq!(
            compatibility_inspector_key_action(&clear, released, none, false),
            CompatibilityInspectorKeyAction::Consume
        );
    }

    #[test]
    fn ctrl_c_copies_only_a_nonempty_selection_and_otherwise_remains_interrupt() {
        let ctrl = ModifiersState::CONTROL;
        let c = Key::Character("c".into());
        let uppercase_c = Key::Character("C".into());

        assert!(should_copy_selection_on_ctrl_c(&c, ctrl, true));
        assert!(should_copy_selection_on_ctrl_c(&uppercase_c, ctrl, true));
        assert!(!should_copy_selection_on_ctrl_c(&c, ctrl, false));
        assert!(!should_copy_selection_on_ctrl_c(
            &c,
            ctrl | ModifiersState::SHIFT,
            true,
        ));
        assert!(!should_copy_selection_on_ctrl_c(
            &c,
            ctrl | ModifiersState::ALT,
            true,
        ));
        assert!(!should_copy_selection_on_ctrl_c(
            &Key::Character("v".into()),
            ctrl,
            true,
        ));
        assert_eq!(crate::bindings::ctrl_seq(&c, "", ctrl), Some(0x03));
    }

    #[test]
    fn secondary_click_copies_and_clears_selection_or_pastes_clipboard_exclusively() {
        assert_eq!(
            secondary_click_clipboard_action(true),
            SecondaryClickClipboardAction::CopySelectionAndClear
        );
        assert_eq!(
            secondary_click_clipboard_action(false),
            SecondaryClickClipboardAction::PasteClipboard
        );
    }

    #[test]
    fn wheel_focus_preserves_selection_while_click_focus_clears_it() {
        assert!(PointerPaneFocusReason::Click.clears_target_selection());
        assert!(!PointerPaneFocusReason::Wheel.clears_target_selection());
        assert!(!PointerPaneFocusReason::ClipboardClick.clears_target_selection());
    }

    #[test]
    fn keyboard_selection_ignores_an_empty_mouse_anchor_and_starts_at_the_cursor() {
        let pointer = Pos::new(Line(2), Column(3));
        let cursor = Pos::new(Line(7), Column(11));
        let empty_pointer_selection =
            Selection::new(SelectionType::Simple, pointer, Side::Left);

        let (anchor, extends_existing) =
            keyboard_selection_origin(Some(&empty_pointer_selection), cursor);

        assert_eq!(anchor, Anchor::new(cursor, Side::Left));
        assert!(!extends_existing);
    }

    #[test]
    fn keyboard_selection_keeps_the_active_edge_of_a_real_selection() {
        let cursor = Pos::new(Line(7), Column(11));
        let start = Pos::new(Line(2), Column(3));
        let end = Pos::new(Line(2), Column(8));
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);

        let (anchor, extends_existing) =
            keyboard_selection_origin(Some(&selection), cursor);

        assert_eq!(anchor, Anchor::new(end, Side::Right));
        assert!(extends_existing);
    }

    #[test]
    fn forwarded_input_exits_selection_but_search_and_empty_input_do_not() {
        assert!(should_clear_selection_before_input(false, "\u{1b}[D"));
        assert!(should_clear_selection_before_input(false, "typed text"));
        assert!(should_clear_selection_before_input(false, "pasted text"));
        assert!(!should_clear_selection_before_input(true, "query"));
        assert!(!should_clear_selection_before_input(false, ""));
    }

    #[test]
    fn image_preview_navigation_wraps_and_handles_missing_current_target() {
        assert_eq!(adjacent_preview_index(3, Some(0), -1), 2);
        assert_eq!(adjacent_preview_index(3, Some(2), 1), 0);
        assert_eq!(adjacent_preview_index(3, Some(1), 1), 2);
        assert_eq!(adjacent_preview_index(3, None, 1), 0);
        assert_eq!(adjacent_preview_index(3, None, -1), 2);
    }

    #[test]
    fn native_test_hex_decoder_preserves_history_control_sequences() {
        assert_eq!(decode_native_test_hex("1b5b41"), Some(b"\x1b[A".to_vec()));
        assert_eq!(decode_native_test_hex("12"), Some(vec![0x12]));
        assert_eq!(decode_native_test_hex("03"), Some(vec![0x03]));
        assert_eq!(decode_native_test_hex("0"), None);
        assert_eq!(decode_native_test_hex("zz"), None);
    }

    #[test]
    fn native_test_line_input_uses_the_active_terminal_protocol() {
        assert_eq!(native_test_text_input("echo ok", false), b"echo ok");
        assert_eq!(native_test_line_input("echo ok", false), b"echo ok\r");
        #[cfg(windows)]
        {
            let text = native_test_text_input("echo ok", true);
            let native = native_test_line_input("echo ok", true);
            assert!(native.starts_with(b"\x1b["));
            assert!(native.starts_with(&text));
            assert!(!text.ends_with(b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_"));
            assert!(native
                .windows(b";101;1;".len())
                .any(|part| part == b";101;1;"));
            assert!(native.ends_with(b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_"));
            assert_eq!(
                native_test_line_input("", true),
                b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_"
            );
        }
    }

    #[test]
    fn native_snapshot_generation_rejects_stale_and_failed_publications() {
        let path = std::path::PathBuf::from("renderer.json");
        let mut ledger = NativeSnapshotPublicationLedger::default();

        assert!(ledger.publish_with(&path, 2, || Ok(())).unwrap());
        let stale_writer_called = std::cell::Cell::new(false);
        assert!(!ledger
            .publish_with(&path, 1, || {
                stale_writer_called.set(true);
                Ok(())
            })
            .unwrap());
        assert!(!stale_writer_called.get());

        let injected = ledger.publish_with(&path, 3, || {
            Err(std::io::Error::other("injected publication failure"))
        });
        assert_eq!(injected.unwrap_err().kind(), std::io::ErrorKind::Other);
        assert!(ledger.publish_with(&path, 3, || Ok(())).unwrap());
        assert!(!ledger.publish_with(&path, 3, || Ok(())).unwrap());
    }

    #[test]
    fn native_snapshot_generation_bounds_distinct_targets() {
        let mut ledger = NativeSnapshotPublicationLedger::default();
        for index in 0..MAX_NATIVE_SNAPSHOT_PATHS {
            let path = std::path::PathBuf::from(format!("snapshot-{index}.json"));
            assert!(ledger.publish_with(&path, 1, || Ok(())).unwrap());
        }

        let error = ledger
            .publish_with(std::path::Path::new("overflow.json"), 1, || Ok(()))
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Other);
    }

    #[cfg(feature = "native-gui-test-hooks")]
    #[test]
    fn native_resize_snapshot_publication_replaces_only_complete_payloads() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("renderer.json");

        publish_native_resize_snapshot(&path, br#"{"sequence":1}"#).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"sequence":1}"#);

        publish_native_resize_snapshot(&path, br#"{"sequence":279,"ready":true}"#)
            .unwrap();
        let payload = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&payload).unwrap(),
            serde_json::json!({"sequence": 279, "ready": true})
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_input_encoder_preserves_native_key_record_fields() {
        use rio_window::platform::windows::Win32KeyEvent;

        let up = Win32KeyEvent {
            virtual_key: 38,
            scan_code: 0xe048,
            control_key_state: 0x0100,
        };
        assert_eq!(
            encode_win32_key_sequence(up, 0, 1),
            b"\x1b[38;72;0;1;256;1_"
        );

        let ctrl_r = Win32KeyEvent {
            virtual_key: 82,
            scan_code: 19,
            control_key_state: 0x0008,
        };
        assert_eq!(
            encode_win32_key_sequence(ctrl_r, 0x12, 1),
            b"\x1b[82;19;18;1;8;1_"
        );
    }

    #[test]
    fn row_render_scratch_reuses_widest_panel_capacity() {
        let mut scratch = RowRenderScratch::default();
        scratch.reserve_columns(256);
        let background_ptr = scratch.backgrounds.as_ptr();
        let foreground_ptr = scratch.foregrounds.as_ptr();
        let background_capacity = scratch.backgrounds.capacity();
        let foreground_capacity = scratch.foregrounds.capacity();

        scratch.reserve_columns(80);

        assert_eq!(scratch.backgrounds.as_ptr(), background_ptr);
        assert_eq!(scratch.foregrounds.as_ptr(), foreground_ptr);
        assert_eq!(scratch.backgrounds.capacity(), background_capacity);
        assert_eq!(scratch.foregrounds.capacity(), foreground_capacity);
    }

    #[test]
    fn chrome_press_validates_double_click() {
        use rio_window::dpi::PhysicalPosition;
        let origin = Some(PhysicalPosition::new(10, 20));

        // Same origin, fresh → a chrome double-click.
        let fresh = ChromePress {
            window_origin: origin,
            at: std::time::Instant::now(),
        };
        assert!(fresh.validates_double_click(origin));

        // Window moved between the presses (a re-grab after a window
        // drag) → keep dragging, don't maximize.
        assert!(!fresh.validates_double_click(Some(PhysicalPosition::new(110, 20))));

        // Unreported origin on both presses (Wayland) → time guard
        // alone decides; a reported-vs-unreported mix never validates.
        let unknown = ChromePress {
            window_origin: None,
            at: std::time::Instant::now(),
        };
        assert!(unknown.validates_double_click(None));
        assert!(!unknown.validates_double_click(origin));

        // Stale press → expired even at the same origin.
        let stale = ChromePress {
            window_origin: origin,
            at: std::time::Instant::now() - crate::constants::MULTI_CLICK_THRESHOLD * 2,
        };
        assert!(!stale.validates_double_click(origin));
    }

    #[test]
    fn test_post_process_hyperlink_uri() {
        // Test removing trailing parenthesis
        assert_eq!(
            post_process_hyperlink_uri("https://example.com)"),
            "https://example.com"
        );

        // Test removing trailing comma
        assert_eq!(
            post_process_hyperlink_uri("https://example.com,"),
            "https://example.com"
        );

        // Test removing trailing period
        assert_eq!(
            post_process_hyperlink_uri("https://example.com."),
            "https://example.com"
        );

        // Test handling balanced parentheses (should keep them)
        assert_eq!(
            post_process_hyperlink_uri("https://example.com/path(with)parens"),
            "https://example.com/path(with)parens"
        );

        // Test handling unbalanced parentheses
        assert_eq!(
            post_process_hyperlink_uri("https://example.com/path)"),
            "https://example.com/path"
        );

        // Test handling multiple trailing delimiters
        assert_eq!(
            post_process_hyperlink_uri("https://example.com.'),"),
            "https://example.com"
        );

        // Test markdown-style URLs
        assert_eq!(
            post_process_hyperlink_uri("https://example.com)"),
            "https://example.com"
        );

        // Test handling unbalanced brackets
        assert_eq!(
            post_process_hyperlink_uri("https://example.com/path]"),
            "https://example.com/path"
        );

        // Test balanced brackets (should keep them)
        assert_eq!(
            post_process_hyperlink_uri("https://example.com/path[with]brackets"),
            "https://example.com/path[with]brackets"
        );
    }

    #[test]
    fn ssh_scope_remote_hints_keep_web_links_and_reject_host_file_authority() {
        for value in [
            "https://example.com/docs",
            "HTTP://example.com",
            "mailto:help@example.com",
        ] {
            assert!(remote_hint_can_open(value));
        }
        for value in [
            "/fixture/remote.png",
            "./remote.png",
            "C:\\fixture\\image.png",
            "file:///fixture/remote",
            "file://remote.example/fixture",
            "vscode://file/fixture",
            "shell:fixture",
            "../fixture",
        ] {
            assert!(!remote_hint_can_open(value));
        }
    }
}
