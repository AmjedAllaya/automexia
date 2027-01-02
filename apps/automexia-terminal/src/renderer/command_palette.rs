// Copyright (c) 2023-present, Raphael Amorim.
//
// This source code is licensed under the MIT license found in the
// LICENSE file in the root directory of this source tree.

use crate::automexia::marketplace::MarketItem;
use crate::automexia::whats_new::NoteLine;
pub use crate::bindings::shortcut::PaletteAction;
use crate::bindings::shortcut::{legacy_binding_target, palette_binding_target};
use crate::renderer::responsive::{elide_end, elide_start, Viewport};
use crate::renderer::scrollbar;
use crate::renderer::ui_theme::{
    color_u8, UiAccent, UiTheme, BODY_FONT_SIZE, CAPTION_FONT_SIZE, CARD_RADIUS,
    CONTROL_RADIUS, KEYCAP_RADIUS, TITLE_FONT_SIZE,
};
use automexia_ui_model::quick_actions::{
    risk_label, QuickActionListItem, QuickActionReviewView, QuickActionRisk, RowStyle,
};
use automexia_ui_model::{ensure_contrast, MIN_TEXT_CONTRAST};
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::Sugarloaf;
use std::time::Instant;

mod last_command;
mod navigation;
use crate::context::command_actions::CommandTarget;
pub(crate) use last_command::LastCommandAction;
mod shortcut_editor;
pub(crate) use shortcut_editor::ShortcutChange;
use shortcut_editor::ShortcutEditor;
#[cfg(test)]
mod navigation_tests;
use navigation::Category;

// Headerless command palette: search is the visual anchor and every action
// shares one crisp, DPI-independent icon grid.
const PALETTE_WIDTH: f32 = 600.0;
const PALETTE_CORNER_RADIUS: f32 = CARD_RADIUS;
const PALETTE_MARGIN_TOP: f32 = 76.0;
const PALETTE_PADDING: f32 = 12.0;

const INPUT_HEIGHT: f32 = 52.0;
const INPUT_FONT_SIZE: f32 = TITLE_FONT_SIZE;
const INPUT_PADDING_X: f32 = 16.0;
const INPUT_ICON_WELL: f32 = 32.0;
const ESC_BADGE_WIDTH: f32 = 42.0;

const RESULT_ITEM_HEIGHT: f32 = 44.0;
const RESULT_FONT_SIZE: f32 = BODY_FONT_SIZE;
const RESULT_ICON_SIZE: f32 = 22.0;
const SHORTCUT_FONT_SIZE: f32 = CAPTION_FONT_SIZE;
const MAX_VISIBLE_RESULTS: usize = 10;
const MAX_PALETTE_QUERY_BYTES: usize = 4 * 1024;
const PALETTE_SCROLLBAR_IDLE_OPACITY: f32 = 0.55;
const MAX_WHEEL_ROWS_PER_EVENT: f64 = 1_024.0;

// Copy icon (two overlapping page outlines with rounded corners,
// drawn by layering filled + cutout rounded rects). Sized to fit
// comfortably inside RESULT_ITEM_HEIGHT.
const COPY_ICON_PAGE_W: f32 = 10.0;
const COPY_ICON_PAGE_H: f32 = 12.0;
const COPY_ICON_OFFSET: f32 = 3.0;
const COPY_ICON_STROKE: f32 = 1.0;
const COPY_ICON_RADIUS: f32 = 2.0;
const COPY_ICON_W: f32 = COPY_ICON_PAGE_W + COPY_ICON_OFFSET; // 13
const COPY_ICON_H: f32 = COPY_ICON_PAGE_H + COPY_ICON_OFFSET; // 15

const SEPARATOR_HEIGHT: f32 = 1.0;
const RESULTS_MARGIN_TOP: f32 = 8.0;
const CARET_WIDTH: f32 = 1.5;
const CARET_BLINK_MS: u128 = 500;

fn trailing_label_max_width(input_width: f32) -> f32 {
    if !input_width.is_finite() {
        return 0.0;
    }
    (input_width * 0.42).clamp(0.0, 220.0)
}

#[inline]
fn bounded_scroll_offset(total: usize, visible: usize, requested: usize) -> usize {
    requested.min(total.saturating_sub(visible.max(1)))
}

// Depth / order
const DEPTH_BG: f32 = 0.1;
const DEPTH_ELEMENT: f32 = 0.2;
const ORDER: u8 = 20;

#[cfg(target_os = "macos")]
const SHORTCUT_NEW_TAB: &str = "Cmd+T";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_NEW_TAB: &str = "Ctrl+T";
#[cfg(target_os = "macos")]
const SHORTCUT_NEW_LOCAL_TAB: &str = "Cmd+Shift+T";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_NEW_LOCAL_TAB: &str = "Ctrl+Shift+T";
// Only the Windows defaults bind tab moves.
const SHORTCUT_MOVE_TAB_LEFT: &str = match crate::bindings::registry::platform_family() {
    automexia_keybindings::PlatformFamily::Windows => "Ctrl+Shift+PageUp",
    _ => "Enter",
};
const SHORTCUT_MOVE_TAB_RIGHT: &str = match crate::bindings::registry::platform_family() {
    automexia_keybindings::PlatformFamily::Windows => "Ctrl+Shift+PageDown",
    _ => "Enter",
};
const SHORTCUT_TAB_COLOR: &str = match crate::bindings::registry::platform_family() {
    automexia_keybindings::PlatformFamily::Macos => "Cmd+Shift+F11",
    _ => "Ctrl+Shift+F11",
};
#[cfg(target_os = "macos")]
const SHORTCUT_CLOSE_TAB: &str = "Cmd+Shift+W";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CLOSE_TAB: &str = "Ctrl+F4";
#[cfg(target_os = "macos")]
const SHORTCUT_CLOSE_OTHER_TABS: &str = "Cmd+Alt+W";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CLOSE_OTHER_TABS: &str = "Ctrl+Shift+F4";
#[cfg(target_os = "macos")]
const SHORTCUT_CLOSE_SURFACE: &str = "Cmd+W";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CLOSE_SURFACE: &str = "Ctrl+Shift+W";
#[cfg(target_os = "macos")]
const SHORTCUT_SPLIT_RIGHT: &str = "Cmd+D";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SPLIT_RIGHT: &str = "Alt+Shift+J";
#[cfg(target_os = "macos")]
const SHORTCUT_SPLIT_DOWN: &str = "Cmd+Shift+D";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SPLIT_DOWN: &str = "Alt+Shift+D";
#[cfg(target_os = "macos")]
const SHORTCUT_CLONE_RIGHT: &str = "Cmd+Alt+Shift+R";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CLONE_RIGHT: &str = "Alt+J";
#[cfg(target_os = "macos")]
const SHORTCUT_CLONE_DOWN: &str = "Cmd+Alt+Shift+D";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CLONE_DOWN: &str = "Alt+D";
#[cfg(target_os = "macos")]
const SHORTCUT_PREV_LOCAL_TAB: &str = "Cmd+Alt+[";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PREV_LOCAL_TAB: &str = "Alt+PageUp";
#[cfg(target_os = "macos")]
const SHORTCUT_NEXT_LOCAL_TAB: &str = "Cmd+Alt+]";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_NEXT_LOCAL_TAB: &str = "Alt+PageDown";
#[cfg(target_os = "macos")]
const SHORTCUT_PANE_LEFT: &str = "Cmd+Alt+Left";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PANE_LEFT: &str = "Alt+Left";
#[cfg(target_os = "macos")]
const SHORTCUT_PANE_RIGHT: &str = "Cmd+Alt+Right";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PANE_RIGHT: &str = "Alt+Right";
#[cfg(target_os = "macos")]
const SHORTCUT_PANE_UP: &str = "Cmd+Alt+Up";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PANE_UP: &str = "Alt+Up";
#[cfg(target_os = "macos")]
const SHORTCUT_PANE_DOWN: &str = "Cmd+Alt+Down";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PANE_DOWN: &str = "Alt+Down";
#[cfg(target_os = "macos")]
const SHORTCUT_NEXT_PANE: &str = "Cmd+]";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_NEXT_PANE: &str = "F6";
#[cfg(target_os = "macos")]
const SHORTCUT_PREV_PANE: &str = "Cmd+[";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PREV_PANE: &str = "Shift+F6";
#[cfg(target_os = "macos")]
const SHORTCUT_FULL_SETTINGS: &str = "Cmd+Shift+S";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_FULL_SETTINGS: &str = "Ctrl+Shift+S";

#[cfg(target_os = "macos")]
const SHORTCUT_SETTINGS: &str = "Cmd+,";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SETTINGS: &str = "Ctrl+,";
#[cfg(target_os = "macos")]
const SHORTCUT_NEW_WINDOW: &str = "Cmd+N";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_NEW_WINDOW: &str = "Ctrl+Shift+N";
#[cfg(target_os = "macos")]
const SHORTCUT_COPY: &str = "Cmd+C";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_COPY: &str = "Ctrl+Shift+C";
#[cfg(target_os = "macos")]
const SHORTCUT_PASTE: &str = "Cmd+V";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PASTE: &str = "Ctrl+Shift+V";
#[cfg(target_os = "macos")]
const SHORTCUT_PREVIOUS_COMMAND: &str = "Cmd+Shift+Up";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PREVIOUS_COMMAND: &str = "Ctrl+Shift+Up";
#[cfg(target_os = "macos")]
const SHORTCUT_NEXT_COMMAND: &str = "Cmd+Shift+Down";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_NEXT_COMMAND: &str = "Ctrl+Shift+Down";
#[cfg(target_os = "macos")]
const SHORTCUT_SEARCH: &str = "Cmd+F";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SEARCH: &str = "Ctrl+F";
#[cfg(target_os = "macos")]
const SHORTCUT_SEARCH_BACKWARD: &str = "Cmd+B";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SEARCH_BACKWARD: &str = "Alt+Shift+B";
#[cfg(target_os = "macos")]
const SHORTCUT_SEARCH_GLOBAL: &str = "Cmd+Shift+F";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SEARCH_GLOBAL: &str = "Ctrl+Shift+F";
#[cfg(target_os = "macos")]
const SHORTCUT_SEARCH_GLOBAL_BACKWARD: &str = "Cmd+Shift+B";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SEARCH_GLOBAL_BACKWARD: &str = "Ctrl+Shift+B";
#[cfg(target_os = "macos")]
const SHORTCUT_FONT_UP: &str = "Cmd++";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_FONT_UP: &str = "Ctrl++";
#[cfg(target_os = "macos")]
const SHORTCUT_FONT_DOWN: &str = "Cmd+-";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_FONT_DOWN: &str = "Ctrl+-";
#[cfg(target_os = "macos")]
const SHORTCUT_FONT_RESET: &str = "Cmd+0";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_FONT_RESET: &str = "Ctrl+0";
#[cfg(target_os = "macos")]
const SHORTCUT_VI_MODE: &str = "Alt+Shift+Space";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_VI_MODE: &str = "Ctrl+Shift+Space";
#[cfg(target_os = "macos")]
const SHORTCUT_FULLSCREEN: &str = "Ctrl+Cmd+F";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_FULLSCREEN: &str = "F11";
#[cfg(target_os = "macos")]
const SHORTCUT_APPEARANCE: &str = "Cmd+Alt+Shift+T";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_APPEARANCE: &str = "Alt+Shift+T";
#[cfg(target_os = "macos")]
const SHORTCUT_CONNECTION_HUB: &str = "Cmd+Shift+H";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CONNECTION_HUB: &str = "Ctrl+Shift+H";
/// The keys for what waits for the user: the approval card, then the jump to
/// a waiting pane.
const WAITING_SHORTCUTS: [&str; 2] = if cfg!(target_os = "macos") {
    ["Cmd+Shift+Y", "Cmd+Shift+I"]
} else {
    ["Ctrl+Shift+Y", "Ctrl+Shift+I"]
};
const SHORTCUT_EVERY_PANE: &str = if cfg!(target_os = "macos") {
    "Cmd+Alt+Shift+I"
} else {
    "Ctrl+Alt+Shift+I"
};
/// The keys of the screens that open in a tab: the Git screen, then Reviews.
const SCREEN_SHORTCUTS: [&str; 2] = if cfg!(target_os = "macos") {
    ["Cmd+Shift+G", "Cmd+Shift+R"]
} else {
    ["Ctrl+Shift+G", "Ctrl+Shift+R"]
};
#[cfg(target_os = "macos")]
const SHORTCUT_SSH_PICKER: &str = "Cmd+Shift+J";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SSH_PICKER: &str = "Ctrl+Shift+J";
#[cfg(target_os = "macos")]
const SHORTCUT_QUICK_ACTIONS: &str = "Cmd+Shift+O";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_QUICK_ACTIONS: &str = "Ctrl+Shift+O";
/// How much of the end of an action's row opens its page.
const DETAILS_MARK_WIDTH: f32 = 36.0;
/// What the keys do on an action in the list.
const ACTION_KEYS_HINT: &str = match crate::bindings::registry::platform_family() {
    automexia_keybindings::PlatformFamily::Macos => {
        "Enter: insert | Right: open | Cmd+E: edit | Cmd+C: copy | Cmd+P: pin | Esc: back"
    }
    _ => "Enter: insert | Right: open | Ctrl+E: edit | Ctrl+C: copy | Ctrl+P: pin | Esc: back",
};
const SHORTCUT_SAVE_LAST_COMMAND: &str =
    match crate::bindings::registry::platform_family() {
        automexia_keybindings::PlatformFamily::Macos => "Cmd+Shift+E",
        _ => "Ctrl+Shift+E",
    };
#[cfg(target_os = "macos")]
const SHORTCUT_EXTENSIONS: &str = "Cmd+Shift+M";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_EXTENSIONS: &str = "Ctrl+Shift+M";
#[cfg(target_os = "macos")]
const SHORTCUT_FONT_BROWSER: &str = "Cmd+Shift+L";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_FONT_BROWSER: &str = "Ctrl+Shift+L";
#[cfg(target_os = "macos")]
const SHORTCUT_PREVIEW_IMAGE: &str = "Cmd+Alt+I";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PREVIEW_IMAGE: &str = "Ctrl+Alt+I";
#[cfg(target_os = "macos")]
const SHORTCUT_CLEAR_SCREEN: &str = "Cmd+Alt+K";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CLEAR_SCREEN: &str = "Ctrl+Alt+K";
#[cfg(target_os = "macos")]
const SHORTCUT_QUIT: &str = "Cmd+Q";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_QUIT: &str = "Ctrl+Shift+Q";

/// Actions that can be triggered from the command palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandIcon {
    Back,
    TabAdd,
    LocalTabAdd,
    TabClose,
    TabsClose,
    TabNext,
    TabPrevious,
    LocalTabNext,
    LocalTabPrevious,
    SplitRight,
    SplitDown,
    CloneSplitRight,
    CloneSplitDown,
    PaneNext,
    PanePrevious,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    Attention,
    Close,
    Settings,
    Profiles,
    Customizations,
    TerminalAppearance,
    Toolbox,
    ConfigFile,
    WindowAdd,
    Shield,
    DefaultTerminal,
    RestoreDefaultTerminal,
    FontIncrease,
    FontDecrease,
    FontReset,
    Code,
    Fullscreen,
    Theme,
    ThemeGallery,
    Copy,
    Paste,
    Search,
    SearchBackward,
    SearchGlobalForward,
    SearchGlobalBackward,
    Image,
    History,
    WorkspaceRestore,
    Update,
    HistoryNext,
    CommandActions,
    ClearScreen,
    Table,
    CopyTable,
    QuickActions,
    Connections,
    SshConnect,
    GitBranch,
    Review,
    Approval,
    Extension,
    Font,
    TabColor,
    TabMoveLeft,
    TabMoveRight,
    TabReopen,
    PaneZoom,
    PaneEqualize,
    PaneTyping,
    Power,
    Plus,
    Pencil,
    Check,
    Trash,
    Help,
    Pin,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RowPresentation {
    icon: CommandIcon,
    accent: UiAccent,
}

/// The picture that tells what a Quick Actions row does, so rows are told apart
/// without reading them.
fn control_presentation(id: &str, style: RowStyle) -> RowPresentation {
    use automexia_ui_model::quick_action_manager as manager;
    use automexia_ui_model::quick_actions as actions;
    use automexia_ui_model::quick_save;
    use automexia_ui_model::quick_use::{COPY_CONTROL_ID, USE_CONTROL_ID};
    let icon = match id {
        "new-action"
        | "add-step"
        | "add-argument"
        | quick_save::SAVE_SEARCH_CONTROL_ID => CommandIcon::Plus,
        quick_save::SAVE_LAST_CONTROL_ID => CommandIcon::CommandActions,
        quick_save::AS_WRITTEN_CONTROL_ID => CommandIcon::Code,
        actions::STARTERS_CONTROL_ID => CommandIcon::Toolbox,
        actions::HELP_CONTROL_ID => CommandIcon::Help,
        actions::SHARE_CONTROL_ID
        | actions::SHARE_EXPORT_CONTROL_ID
        | actions::SHARE_IMPORT_CONTROL_ID => CommandIcon::ConfigFile,
        actions::SHARE_APPLY_CONTROL_ID
        | actions::SHARE_REPLACE_CONTROL_ID
        | quick_save::ACCEPT_TEXT_CONTROL_ID
        | "save"
        | manager::MANAGER_BULK_ON_CONTROL_ID => CommandIcon::Check,
        actions::PREVIEW_CONTROL_ID | manager::MANAGER_FILTER_CONTROL_ID => {
            CommandIcon::Search
        }
        "duplicate" | manager::MANAGER_DUPLICATE_CONTROL_ID | COPY_CONTROL_ID => {
            CommandIcon::Copy
        }
        USE_CONTROL_ID => CommandIcon::Paste,
        manager::MANAGER_PIN_CONTROL_ID => CommandIcon::Pin,
        id if id.starts_with("remove-argument:") => CommandIcon::Trash,
        "delete"
        | "confirm-delete"
        | "discard"
        | "remove-step"
        | "cancel-workflow"
        | manager::MANAGER_DELETE_CONTROL_ID
        | manager::MANAGER_CONFIRM_DELETE_CONTROL_ID
        | manager::MANAGER_BULK_DELETE_CONTROL_ID
        | manager::MANAGER_BULK_CONFIRM_DELETE_CONTROL_ID => CommandIcon::Trash,
        actions::BACK_TO_LIST_CONTROL_ID
        | actions::STARTER_UP_CONTROL_ID
        | actions::SHARE_MENU_CONTROL_ID
        | manager::MANAGER_BACK_CONTROL_ID
        | "editor"
        | "cancel-edit"
        | "review-workflow" => CommandIcon::Back,
        "progress"
        | "pause-workflow"
        | "resume-workflow"
        | manager::MANAGER_UNDO_CONTROL_ID => CommandIcon::History,
        actions::CREATE_STEPS_CONTROL_ID | "new-workflow" | "run-workflow" => {
            CommandIcon::CommandActions
        }
        actions::CREATE_SSH_CONTROL_ID
        | actions::SSH_HOST_CONTROL_ID
        | actions::SSH_HOST_ASK_CONTROL_ID => CommandIcon::Connections,
        id if id.starts_with(actions::STARTER_PACK_PREFIX) => CommandIcon::Toolbox,
        id if id.starts_with(actions::SSH_HOST_PICK_PREFIX)
            || id.starts_with(actions::SSH_HOST_USE_PREFIX) =>
        {
            CommandIcon::Connections
        }
        id if id.starts_with(manager::MANAGER_OPEN_PREFIX)
            || id.starts_with(actions::STARTER_ACTION_PREFIX)
            || id.starts_with("inspect-workflow:")
            || id.starts_with("step:") =>
        {
            CommandIcon::Code
        }
        id if id.starts_with(actions::STARTER_ADD_PREFIX) => CommandIcon::Plus,
        _ => CommandIcon::Pencil,
    };
    let accent = if style == RowStyle::Danger {
        UiAccent::Danger
    } else {
        UiAccent::Cyan
    };
    RowPresentation { icon, accent }
}

/// Whether choosing the row moves to another page, shown with a `›`.
fn opens_a_page(id: &str) -> bool {
    use automexia_ui_model::quick_action_manager as manager;
    use automexia_ui_model::quick_actions as actions;
    use automexia_ui_model::quick_save;
    matches!(
        id,
        "new-action"
            | "manage"
            | "progress"
            | "delete"
            | "name"
            | "description"
            | "command"
            | "executable"
            | "timeout"
            | "add-argument"
            | actions::STARTERS_CONTROL_ID
            | actions::SHARE_CONTROL_ID
            | actions::HELP_CONTROL_ID
            | actions::PREVIEW_CONTROL_ID
            | actions::TABLE_ROW_CONTROL_ID
            | actions::SSH_HOST_CONTROL_ID
            | quick_save::SAVE_LAST_CONTROL_ID
            | quick_save::SAVE_SEARCH_CONTROL_ID
            | quick_save::CHANGE_COMMAND_CONTROL_ID
            | quick_save::MORE_OPTIONS_CONTROL_ID
            | actions::CREATE_STEPS_CONTROL_ID
            | actions::CREATE_SSH_CONTROL_ID
            | manager::MANAGER_EDIT_CONTROL_ID
            | manager::MANAGER_BULK_CONTROL_ID
            | manager::MANAGER_DELETE_CONTROL_ID
            | manager::MANAGER_BULK_DELETE_CONTROL_ID
    ) || [
        actions::STARTER_PACK_PREFIX,
        actions::STARTER_ACTION_PREFIX,
        actions::BLANK_QUESTION_PREFIX,
        actions::TABLE_COLUMN_PREFIX,
        manager::MANAGER_OPEN_PREFIX,
        "argument:",
        "step:",
    ]
    .iter()
    .any(|prefix| id.starts_with(prefix))
}

/// Whether a trailing label names a key, which is drawn as a keycap. Every other
/// trailing label is a value or a note, drawn as plain text so it never looks
/// like something to press.
fn is_key_label(label: &str) -> bool {
    label == "Esc"
        || label == "Enter"
        || label.split_once('+').is_some_and(|(first, _)| {
            ["ctrl", "cmd", "super", "alt", "shift"]
                .iter()
                .any(|modifier| first.eq_ignore_ascii_case(modifier))
        })
}

/// Keys as they are written on a keyboard. Configured keys come as they are
/// written in the configuration, such as `ctrl+shift+e`.
fn readable_keys(label: &str) -> String {
    label
        .split('+')
        .map(|key| {
            let command_key = crate::bindings::registry::platform_family()
                == automexia_keybindings::PlatformFamily::Macos;
            if key.eq_ignore_ascii_case("super") && command_key {
                return "Cmd".to_owned();
            }
            let mut letters = key.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// A label for configured keys, in this system's words.
fn keys_label(keys: String) -> String {
    if crate::bindings::registry::platform_family()
        == automexia_keybindings::PlatformFamily::Macos
    {
        keys.replace("super+", "cmd+")
    } else {
        keys
    }
}

fn command_presentation(action: PaletteAction) -> RowPresentation {
    use PaletteAction::*;
    match action {
        TabCreate => RowPresentation {
            icon: CommandIcon::TabAdd,
            accent: UiAccent::Cyan,
        },
        LocalTabCreate => RowPresentation {
            icon: CommandIcon::LocalTabAdd,
            accent: UiAccent::Success,
        },
        TabClose => RowPresentation {
            icon: CommandIcon::TabClose,
            accent: UiAccent::Danger,
        },
        TabCloseUnfocused => RowPresentation {
            icon: CommandIcon::TabsClose,
            accent: UiAccent::Danger,
        },
        CloseCurrentSplitOrTab => RowPresentation {
            icon: CommandIcon::Close,
            accent: UiAccent::Danger,
        },
        SelectNextTab => RowPresentation {
            icon: CommandIcon::TabNext,
            accent: UiAccent::Blue,
        },
        SelectPrevTab => RowPresentation {
            icon: CommandIcon::TabPrevious,
            accent: UiAccent::Blue,
        },
        SelectNextLocalTab => RowPresentation {
            icon: CommandIcon::LocalTabNext,
            accent: UiAccent::Success,
        },
        SelectPrevLocalTab => RowPresentation {
            icon: CommandIcon::LocalTabPrevious,
            accent: UiAccent::Success,
        },
        SplitRight => RowPresentation {
            icon: CommandIcon::SplitRight,
            accent: UiAccent::Purple,
        },
        SplitDown => RowPresentation {
            icon: CommandIcon::SplitDown,
            accent: UiAccent::Purple,
        },
        CloneSplitRight => RowPresentation {
            icon: CommandIcon::CloneSplitRight,
            accent: UiAccent::Cyan,
        },
        CloneSplitDown => RowPresentation {
            icon: CommandIcon::CloneSplitDown,
            accent: UiAccent::Cyan,
        },
        SelectNextSplit => RowPresentation {
            icon: CommandIcon::PaneNext,
            accent: UiAccent::Purple,
        },
        SelectPrevSplit => RowPresentation {
            icon: CommandIcon::PanePrevious,
            accent: UiAccent::Purple,
        },
        SelectPaneLeft => RowPresentation {
            icon: CommandIcon::FocusLeft,
            accent: UiAccent::Cyan,
        },
        SelectPaneRight => RowPresentation {
            icon: CommandIcon::FocusRight,
            accent: UiAccent::Cyan,
        },
        SelectPaneUp => RowPresentation {
            icon: CommandIcon::FocusUp,
            accent: UiAccent::Cyan,
        },
        SelectPaneDown => RowPresentation {
            icon: CommandIcon::FocusDown,
            accent: UiAccent::Cyan,
        },
        JumpToWaitingPane => RowPresentation {
            icon: CommandIcon::Attention,
            accent: UiAccent::Warning,
        },
        OpenProfiles => RowPresentation {
            icon: CommandIcon::Profiles,
            accent: UiAccent::Warning,
        },
        OpenSettings => RowPresentation {
            icon: CommandIcon::Settings,
            accent: UiAccent::Warning,
        },
        OpenTerminalAppearance => RowPresentation {
            icon: CommandIcon::TerminalAppearance,
            accent: UiAccent::Blue,
        },
        OpenCustomizations => RowPresentation {
            icon: CommandIcon::Customizations,
            accent: UiAccent::Cyan,
        },
        ConfigEditor => RowPresentation {
            icon: CommandIcon::ConfigFile,
            accent: UiAccent::Warning,
        },
        RestorePreviousSession => RowPresentation {
            icon: CommandIcon::WorkspaceRestore,
            accent: UiAccent::Cyan,
        },
        WindowCreateNew => RowPresentation {
            icon: CommandIcon::WindowAdd,
            accent: UiAccent::Cyan,
        },
        OpenAsAdministrator => RowPresentation {
            icon: CommandIcon::Shield,
            accent: UiAccent::Warning,
        },
        SetDefaultTerminal => RowPresentation {
            icon: CommandIcon::DefaultTerminal,
            accent: UiAccent::Success,
        },
        RestoreDefaultTerminal => RowPresentation {
            icon: CommandIcon::RestoreDefaultTerminal,
            accent: UiAccent::Blue,
        },
        IncreaseFontSize => RowPresentation {
            icon: CommandIcon::FontIncrease,
            accent: UiAccent::Purple,
        },
        DecreaseFontSize => RowPresentation {
            icon: CommandIcon::FontDecrease,
            accent: UiAccent::Purple,
        },
        ResetFontSize => RowPresentation {
            icon: CommandIcon::FontReset,
            accent: UiAccent::Purple,
        },
        ListFonts => RowPresentation {
            icon: CommandIcon::Font,
            accent: UiAccent::Purple,
        },
        ToggleViMode => RowPresentation {
            icon: CommandIcon::Code,
            accent: UiAccent::Success,
        },
        ToggleFullscreen => RowPresentation {
            icon: CommandIcon::Fullscreen,
            accent: UiAccent::Blue,
        },
        CheckForUpdates => RowPresentation {
            icon: CommandIcon::Update,
            accent: UiAccent::Success,
        },
        ReportProblem => RowPresentation {
            icon: CommandIcon::Help,
            accent: UiAccent::Blue,
        },
        OpenThemeGallery => RowPresentation {
            icon: CommandIcon::ThemeGallery,
            accent: UiAccent::Purple,
        },
        SetTabColor => RowPresentation {
            icon: CommandIcon::TabColor,
            accent: UiAccent::Purple,
        },
        RenameTab => RowPresentation {
            icon: CommandIcon::Pencil,
            accent: UiAccent::Purple,
        },
        MoveTabLeft => RowPresentation {
            icon: CommandIcon::TabMoveLeft,
            accent: UiAccent::Blue,
        },
        MoveTabRight => RowPresentation {
            icon: CommandIcon::TabMoveRight,
            accent: UiAccent::Blue,
        },
        ReopenClosedTab => RowPresentation {
            icon: CommandIcon::TabReopen,
            accent: UiAccent::Success,
        },
        ToggleSplitZoom => RowPresentation {
            icon: CommandIcon::PaneZoom,
            accent: UiAccent::Purple,
        },
        EqualizeSplits => RowPresentation {
            icon: CommandIcon::PaneEqualize,
            accent: UiAccent::Purple,
        },
        TypeIntoEveryPane => RowPresentation {
            icon: CommandIcon::PaneTyping,
            accent: UiAccent::Warning,
        },
        ToggleAppearanceTheme => RowPresentation {
            icon: CommandIcon::Theme,
            accent: UiAccent::Warning,
        },
        Copy => RowPresentation {
            icon: CommandIcon::Copy,
            accent: UiAccent::Cyan,
        },
        Paste => RowPresentation {
            icon: CommandIcon::Paste,
            accent: UiAccent::Cyan,
        },
        ScrollToPreviousCommand => RowPresentation {
            icon: CommandIcon::History,
            accent: UiAccent::Cyan,
        },
        ScrollToNextCommand => RowPresentation {
            icon: CommandIcon::HistoryNext,
            accent: UiAccent::Purple,
        },
        SearchForward => RowPresentation {
            icon: CommandIcon::Search,
            accent: UiAccent::Blue,
        },
        SearchBackward => RowPresentation {
            icon: CommandIcon::SearchBackward,
            accent: UiAccent::Blue,
        },
        SearchGlobalForward => RowPresentation {
            icon: CommandIcon::SearchGlobalForward,
            accent: UiAccent::Purple,
        },
        SearchGlobalBackward => RowPresentation {
            icon: CommandIcon::SearchGlobalBackward,
            accent: UiAccent::Purple,
        },
        LastCommandActions => RowPresentation {
            icon: CommandIcon::CommandActions,
            accent: UiAccent::Cyan,
        },
        SaveLastCommand => RowPresentation {
            icon: CommandIcon::Plus,
            accent: UiAccent::Warning,
        },
        ViewTableOutput => RowPresentation {
            icon: CommandIcon::Table,
            accent: UiAccent::Cyan,
        },
        CopyTableOutput => RowPresentation {
            icon: CommandIcon::CopyTable,
            accent: UiAccent::Cyan,
        },
        PreviewSelectedImage => RowPresentation {
            icon: CommandIcon::Image,
            accent: UiAccent::Cyan,
        },
        ClearScreen => RowPresentation {
            icon: CommandIcon::ClearScreen,
            accent: UiAccent::Warning,
        },
        OpenMarket => RowPresentation {
            icon: CommandIcon::Extension,
            accent: UiAccent::Success,
        },
        OpenSshPicker => RowPresentation {
            icon: CommandIcon::SshConnect,
            accent: UiAccent::Cyan,
        },
        OpenGitScreen => RowPresentation {
            icon: CommandIcon::GitBranch,
            accent: UiAccent::Cyan,
        },
        OpenReviews => RowPresentation {
            icon: CommandIcon::Review,
            accent: UiAccent::Cyan,
        },
        ReviewApproval => RowPresentation {
            icon: CommandIcon::Approval,
            accent: UiAccent::Warning,
        },
        OpenConnections => RowPresentation {
            icon: CommandIcon::Connections,
            accent: UiAccent::Blue,
        },
        OpenActions => RowPresentation {
            icon: CommandIcon::QuickActions,
            accent: UiAccent::Cyan,
        },
        Quit => RowPresentation {
            icon: CommandIcon::Power,
            accent: UiAccent::Danger,
        },
    }
}

struct Command {
    title: &'static str,
    shortcut: &'static str,
    action: PaletteAction,
}

fn registry_binding_for_command(
    registry: &automexia_keybindings::CompiledRegistry,
    action: PaletteAction,
) -> Option<&automexia_keybindings::CompiledBinding> {
    palette_binding_target(action).and_then(|(id, parameter)| {
        registry.bindings_for_action(id).find(|binding| {
            binding.table == "default"
                && binding.sequence.len() == 1
                && binding
                    .predicate
                    .matches(automexia_keybindings::ModeFlags::empty())
                && binding.scope == automexia_keybindings::BindingScope::FocusedSurface
                && binding.actions.len() == 1
                && parameter.is_none_or(|expected| {
                    binding.actions.iter().any(|action| {
                        action.id.as_str() == id
                            && action.parameter.as_deref() == Some(expected)
                    })
                })
        })
    })
}

const COMMANDS: &[Command] = &[
    Command {
        title: "New Window Tab",
        shortcut: SHORTCUT_NEW_TAB,
        action: PaletteAction::TabCreate,
    },
    Command {
        title: "New Tab in Selected Session",
        shortcut: SHORTCUT_NEW_LOCAL_TAB,
        action: PaletteAction::LocalTabCreate,
    },
    Command {
        title: "Close Tab",
        shortcut: SHORTCUT_CLOSE_TAB,
        action: PaletteAction::TabClose,
    },
    Command {
        title: "Close Other Tabs",
        shortcut: SHORTCUT_CLOSE_OTHER_TABS,
        action: PaletteAction::TabCloseUnfocused,
    },
    Command {
        title: "Reopen Closed Tab",
        shortcut: "Enter",
        action: PaletteAction::ReopenClosedTab,
    },
    Command {
        title: "Set Tab Color",
        shortcut: SHORTCUT_TAB_COLOR,
        action: PaletteAction::SetTabColor,
    },
    Command {
        title: "Rename Tab",
        shortcut: "Enter",
        action: PaletteAction::RenameTab,
    },
    Command {
        title: "Move Tab Left",
        shortcut: SHORTCUT_MOVE_TAB_LEFT,
        action: PaletteAction::MoveTabLeft,
    },
    Command {
        title: "Move Tab Right",
        shortcut: SHORTCUT_MOVE_TAB_RIGHT,
        action: PaletteAction::MoveTabRight,
    },
    Command {
        title: "Next Tab",
        shortcut: "Ctrl+Tab",
        action: PaletteAction::SelectNextTab,
    },
    Command {
        title: "Previous Tab",
        shortcut: "Ctrl+Shift+Tab",
        action: PaletteAction::SelectPrevTab,
    },
    Command {
        title: "Next Tab in Selected Pane",
        shortcut: SHORTCUT_NEXT_LOCAL_TAB,
        action: PaletteAction::SelectNextLocalTab,
    },
    Command {
        title: "Previous Tab in Selected Pane",
        shortcut: SHORTCUT_PREV_LOCAL_TAB,
        action: PaletteAction::SelectPrevLocalTab,
    },
    Command {
        title: "Split Right",
        shortcut: SHORTCUT_SPLIT_RIGHT,
        action: PaletteAction::SplitRight,
    },
    Command {
        title: "Split Down",
        shortcut: SHORTCUT_SPLIT_DOWN,
        action: PaletteAction::SplitDown,
    },
    Command {
        title: "Clone Active Session Right",
        shortcut: SHORTCUT_CLONE_RIGHT,
        action: PaletteAction::CloneSplitRight,
    },
    Command {
        title: "Clone Active Session Down",
        shortcut: SHORTCUT_CLONE_DOWN,
        action: PaletteAction::CloneSplitDown,
    },
    Command {
        title: "Next Split",
        shortcut: SHORTCUT_NEXT_PANE,
        action: PaletteAction::SelectNextSplit,
    },
    Command {
        title: "Previous Split",
        shortcut: SHORTCUT_PREV_PANE,
        action: PaletteAction::SelectPrevSplit,
    },
    Command {
        title: "Focus Pane Left",
        shortcut: SHORTCUT_PANE_LEFT,
        action: PaletteAction::SelectPaneLeft,
    },
    Command {
        title: "Focus Pane Right",
        shortcut: SHORTCUT_PANE_RIGHT,
        action: PaletteAction::SelectPaneRight,
    },
    Command {
        title: "Focus Pane Up",
        shortcut: SHORTCUT_PANE_UP,
        action: PaletteAction::SelectPaneUp,
    },
    Command {
        title: "Focus Pane Down",
        shortcut: SHORTCUT_PANE_DOWN,
        action: PaletteAction::SelectPaneDown,
    },
    Command {
        title: "Jump to Waiting Pane",
        shortcut: WAITING_SHORTCUTS[1],
        action: PaletteAction::JumpToWaitingPane,
    },
    Command {
        title: "Toggle Pane Zoom",
        shortcut: "Enter",
        action: PaletteAction::ToggleSplitZoom,
    },
    Command {
        title: "Equalize Panes",
        shortcut: "Enter",
        action: PaletteAction::EqualizeSplits,
    },
    Command {
        title: "Type Into Every Pane",
        shortcut: SHORTCUT_EVERY_PANE,
        action: PaletteAction::TypeIntoEveryPane,
    },
    Command {
        title: "Close Split or Tab",
        shortcut: SHORTCUT_CLOSE_SURFACE,
        action: PaletteAction::CloseCurrentSplitOrTab,
    },
    Command {
        title: "Restore previous session",
        shortcut: "Enter",
        action: PaletteAction::RestorePreviousSession,
    },
    Command {
        title: "New Terminal with Profile",
        shortcut: "Enter",
        action: PaletteAction::OpenProfiles,
    },
    Command {
        title: "Theme Gallery",
        shortcut: "Enter",
        action: PaletteAction::OpenThemeGallery,
    },
    Command {
        title: "Workflow & Output",
        shortcut: "Enter",
        action: PaletteAction::OpenCustomizations,
    },
    Command {
        title: "Terminal Appearance",
        shortcut: "Enter",
        action: PaletteAction::OpenTerminalAppearance,
    },
    Command {
        title: "Settings",
        shortcut: SHORTCUT_FULL_SETTINGS,
        action: PaletteAction::OpenSettings,
    },
    Command {
        title: "Update Automexia",
        shortcut: "Enter",
        action: PaletteAction::CheckForUpdates,
    },
    Command {
        title: "Report a Problem",
        shortcut: "Enter",
        action: PaletteAction::ReportProblem,
    },
    Command {
        title: "Edit Configuration File",
        shortcut: SHORTCUT_SETTINGS,
        action: PaletteAction::ConfigEditor,
    },
    Command {
        title: "New Window",
        shortcut: SHORTCUT_NEW_WINDOW,
        action: PaletteAction::WindowCreateNew,
    },
    Command {
        title: "Open as Administrator",
        shortcut: "Enter",
        action: PaletteAction::OpenAsAdministrator,
    },
    Command {
        title: "Set as Default Terminal",
        shortcut: "Enter",
        action: PaletteAction::SetDefaultTerminal,
    },
    Command {
        title: "Restore Previous Default Terminal",
        shortcut: "Enter",
        action: PaletteAction::RestoreDefaultTerminal,
    },
    Command {
        title: "Increase Font Size",
        shortcut: SHORTCUT_FONT_UP,
        action: PaletteAction::IncreaseFontSize,
    },
    Command {
        title: "Decrease Font Size",
        shortcut: SHORTCUT_FONT_DOWN,
        action: PaletteAction::DecreaseFontSize,
    },
    Command {
        title: "Reset Font Size",
        shortcut: SHORTCUT_FONT_RESET,
        action: PaletteAction::ResetFontSize,
    },
    Command {
        title: "Toggle Vi Mode",
        shortcut: SHORTCUT_VI_MODE,
        action: PaletteAction::ToggleViMode,
    },
    Command {
        title: "Toggle Fullscreen",
        shortcut: SHORTCUT_FULLSCREEN,
        action: PaletteAction::ToggleFullscreen,
    },
    Command {
        title: "Toggle Appearance Theme",
        shortcut: SHORTCUT_APPEARANCE,
        action: PaletteAction::ToggleAppearanceTheme,
    },
    Command {
        title: "Copy",
        shortcut: SHORTCUT_COPY,
        action: PaletteAction::Copy,
    },
    Command {
        title: "Paste",
        shortcut: SHORTCUT_PASTE,
        action: PaletteAction::Paste,
    },
    Command {
        title: "Jump to Previous Command",
        shortcut: SHORTCUT_PREVIOUS_COMMAND,
        action: PaletteAction::ScrollToPreviousCommand,
    },
    Command {
        title: "Jump to Next Command",
        shortcut: SHORTCUT_NEXT_COMMAND,
        action: PaletteAction::ScrollToNextCommand,
    },
    Command {
        title: "Find in Pane",
        shortcut: SHORTCUT_SEARCH,
        action: PaletteAction::SearchForward,
    },
    Command {
        title: "Find Previous in Pane",
        shortcut: SHORTCUT_SEARCH_BACKWARD,
        action: PaletteAction::SearchBackward,
    },
    Command {
        title: "Search All Visible Panes",
        shortcut: SHORTCUT_SEARCH_GLOBAL,
        action: PaletteAction::SearchGlobalForward,
    },
    Command {
        title: "Search All Visible Panes Backward",
        shortcut: SHORTCUT_SEARCH_GLOBAL_BACKWARD,
        action: PaletteAction::SearchGlobalBackward,
    },
    Command {
        title: "Preview Selected Image",
        shortcut: SHORTCUT_PREVIEW_IMAGE,
        action: PaletteAction::PreviewSelectedImage,
    },
    Command {
        title: "Table Mode",
        shortcut: "Ctrl+Shift+F7",
        action: PaletteAction::ViewTableOutput,
    },
    Command {
        title: "Copy Table Output",
        shortcut: "Ctrl+Shift+F9",
        action: PaletteAction::CopyTableOutput,
    },
    Command {
        title: "Last-command actions",
        shortcut: "Ctrl+Shift+F8",
        action: PaletteAction::LastCommandActions,
    },
    Command {
        title: "Save Last Command as Quick Action",
        shortcut: SHORTCUT_SAVE_LAST_COMMAND,
        action: PaletteAction::SaveLastCommand,
    },
    Command {
        title: "Clear Screen and History",
        shortcut: SHORTCUT_CLEAR_SCREEN,
        action: PaletteAction::ClearScreen,
    },
    Command {
        title: "Connect… (SSH)",
        shortcut: SHORTCUT_SSH_PICKER,
        action: PaletteAction::OpenSshPicker,
    },
    Command {
        title: "Git screen",
        shortcut: SCREEN_SHORTCUTS[0],
        action: PaletteAction::OpenGitScreen,
    },
    Command {
        title: "Reviews",
        shortcut: SCREEN_SHORTCUTS[1],
        action: PaletteAction::OpenReviews,
    },
    Command {
        title: "Answer a waiting approval",
        shortcut: WAITING_SHORTCUTS[0],
        action: PaletteAction::ReviewApproval,
    },
    Command {
        title: "Connection Hub",
        shortcut: SHORTCUT_CONNECTION_HUB,
        action: PaletteAction::OpenConnections,
    },
    Command {
        title: "Quick Actions",
        shortcut: SHORTCUT_QUICK_ACTIONS,
        action: PaletteAction::OpenActions,
    },
    Command {
        title: "Extensions",
        shortcut: SHORTCUT_EXTENSIONS,
        action: PaletteAction::OpenMarket,
    },
    Command {
        title: "List Fonts",
        shortcut: SHORTCUT_FONT_BROWSER,
        action: PaletteAction::ListFonts,
    },
    Command {
        title: "Quit",
        shortcut: SHORTCUT_QUIT,
        action: PaletteAction::Quit,
    },
];

/// What the Quick Actions list knows besides the actions it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeState {
    /// Whether any action is saved, even one that this terminal does not offer.
    pub has_saved: bool,
    /// Whether a workflow has been started, so its progress can be opened.
    pub has_run: bool,
    /// Whether a command finished in this terminal, so it can be saved.
    pub has_last_command: bool,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            has_saved: true,
            has_run: false,
            has_last_command: false,
        }
    }
}

/// The choices below the saved actions on the Quick Actions list, as
/// `(identifier, label, trailing note)`. Searching offers every choice; the
/// list at rest offers only the ones that can do something now. `save_keys` are
/// the keys that save the last command from the terminal.
fn home_controls(
    home: HomeState,
    searching: bool,
    save_keys: &str,
) -> impl Iterator<Item = (&'static str, &'static str, &str)> {
    use automexia_ui_model::quick_actions as actions;
    [
        (
            automexia_ui_model::quick_save::SAVE_LAST_CONTROL_ID,
            "Save the last command",
            save_keys,
            home.has_last_command,
        ),
        ("new-action", "New Quick Action", "Ctrl+N", true),
        (
            actions::STARTERS_CONTROL_ID,
            "Add ready-made actions",
            "Git, Docker…",
            true,
        ),
        ("new-workflow", "New workflow", "Ctrl+Shift+N", searching),
        (
            "manage",
            "Edit or delete actions",
            "",
            home.has_saved || searching,
        ),
        (
            actions::SHARE_CONTROL_ID,
            actions::SHARE_PAGE_TITLE,
            "",
            true,
        ),
        (actions::HELP_CONTROL_ID, actions::HELP_PAGE_TITLE, "", true),
        (
            "progress",
            "Workflow progress",
            "",
            home.has_run || searching,
        ),
    ]
    .into_iter()
    .filter(|(_, _, _, shown)| *shown)
    .map(|(id, title, detail, _)| (id, title, detail))
}

/// What the palette is currently browsing and filtering over.
///
/// `Commands` is the default — fuzzy-matches against the static
/// `COMMANDS` list and dispatches a `PaletteAction` on Enter.
///
/// `Fonts` is entered via the `ListFonts` command. The palette stays
/// open, its content is replaced with the owned list of font family
/// names, and Enter closes the palette (no font-switching action yet).
/// The list is owned so the filter pass doesn't keep a borrow on the
/// sugarloaf FontLibrary.
enum PaletteMode {
    QuickActionPage {
        title: String,
        controls: Vec<automexia_ui_model::quick_actions::QuickActionControl>,
    },
    QuickActionText {
        prompt: String,
        /// Rows under the field. Without any, one row takes the text.
        controls: Vec<automexia_ui_model::quick_actions::QuickActionControl>,
    },
    Commands,
    LastCommandActions {
        target: Option<CommandTarget>,
        notice: &'static str,
    },
    Fonts(Vec<String>),
    /// What changed, one row per line. There is nothing to choose.
    WhatsNew(Vec<NoteLine>),
    Market(Vec<MarketItem>),
    QuickActions {
        items: Vec<QuickActionListItem>,
        notice: String,
        home: HomeState,
    },
    QuickActionPlaceholder {
        prompt: String,
    },
    QuickActionReview(QuickActionReviewView),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickActionReviewChoice {
    Insert,
    Copy,
}

/// One row in the filtered result list. Variants carry exactly the
/// data the render pass needs — no `&'static Command` vs `&str`
/// lifetime mixing.
enum PaletteRow<'a> {
    ActionControl {
        id: &'a str,
        title: &'a str,
        detail: &'a str,
        style: RowStyle,
    },
    LastCommand(LastCommandAction),
    Navigation(Option<Category>),
    Command {
        title: &'a str,
        shortcut: &'a str,
        action: PaletteAction,
    },
    Font {
        family: &'a str,
    },
    Note {
        text: &'a str,
        heading: bool,
    },
    Market {
        id: &'a str,
        name: &'a str,
        installed: bool,
    },
    QuickAction {
        item: &'a QuickActionListItem,
    },
    QuickActionNotice {
        message: &'a str,
    },
    /// Accepts the text typed so far; the label says where that leads.
    PlaceholderContinue(&'a str),
    ReviewCommand {
        command: &'a str,
        context: &'a str,
    },
    ReviewInsert {
        label: &'a str,
        risk: QuickActionRisk,
    },
    ReviewCopy {
        risk: QuickActionRisk,
        /// Copy is the only operation, so it is the main one.
        primary: bool,
    },
    /// Opens the saved action being reviewed, to change or delete it.
    ReviewManage,
}

/// How a row is drawn. `Classic` is the command menu's look; the others belong
/// to Quick Actions, where a row has to say by itself whether it can be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowLook {
    Classic,
    Heading,
    Text,
    Code,
    Button,
    Primary,
    Danger,
}

impl<'a> PaletteRow<'a> {
    /// Whether choosing the row does anything. A row that does nothing is drawn
    /// as text, never highlighted, and never takes the keyboard focus.
    fn is_interactive(&self) -> bool {
        match *self {
            PaletteRow::ActionControl { id, .. } => !id.is_empty(),
            PaletteRow::QuickActionNotice { .. } | PaletteRow::ReviewCommand { .. } => {
                false
            }
            _ => true,
        }
    }

    /// What the row stands for, so assistive technology can follow it as the
    /// list changes.
    fn identity(&self) -> Option<String> {
        match self {
            PaletteRow::ActionControl { id, .. } => Some(format!("control:{id}")),
            PaletteRow::Command { title, .. } => Some(format!("command:{title}")),
            PaletteRow::Navigation(category) => Some(format!("navigation:{category:?}")),
            PaletteRow::Font { family } => Some(format!("font:{family}")),
            PaletteRow::Market { id, .. } => Some(format!("extension:{id}")),
            PaletteRow::QuickAction { item } => Some(format!("quick-action:{}", item.id)),
            PaletteRow::LastCommand(action) => {
                Some(format!("last-command:{}", action.label()))
            }
            _ => None,
        }
    }

    fn look(&self) -> RowLook {
        match *self {
            PaletteRow::ActionControl { style, .. } => match style {
                RowStyle::Button => RowLook::Button,
                RowStyle::Primary => RowLook::Primary,
                RowStyle::Danger => RowLook::Danger,
                RowStyle::Heading => RowLook::Heading,
                RowStyle::Text => RowLook::Text,
                RowStyle::Code => RowLook::Code,
            },
            PaletteRow::QuickAction { .. } | PaletteRow::ReviewManage => RowLook::Button,
            PaletteRow::QuickActionNotice { .. } => RowLook::Text,
            PaletteRow::ReviewCommand { .. } => RowLook::Code,
            PaletteRow::ReviewInsert { .. }
            | PaletteRow::PlaceholderContinue(_)
            | PaletteRow::ReviewCopy { primary: true, .. } => RowLook::Primary,
            PaletteRow::ReviewCopy { .. } => RowLook::Button,
            _ => RowLook::Classic,
        }
    }

    fn title(&self) -> &'a str {
        match *self {
            PaletteRow::ActionControl { title, .. } => title,
            PaletteRow::Navigation(Some(category)) => category.title(),
            PaletteRow::Navigation(None) => "Back to categories",
            PaletteRow::Command { title, .. } => title,
            PaletteRow::Font { family } => family,
            PaletteRow::Note { text, .. } => text,
            PaletteRow::Market { name, .. } => name,
            PaletteRow::QuickAction { item } => &item.name,
            PaletteRow::QuickActionNotice { message } => message,
            PaletteRow::LastCommand(action) => action.label(),
            PaletteRow::PlaceholderContinue(label) => label,
            PaletteRow::ReviewCommand { command, .. } => command,
            PaletteRow::ReviewInsert { label, .. } => label,
            PaletteRow::ReviewCopy { .. } => "Copy command",
            PaletteRow::ReviewManage => "Edit or delete this action",
        }
    }

    fn shortcut(&self) -> &'a str {
        match *self {
            PaletteRow::ActionControl { detail, .. } => detail,
            PaletteRow::Navigation(Some(_)) => "Enter ›",
            PaletteRow::Navigation(None) => "Alt+Left",
            PaletteRow::Command { shortcut, .. } => shortcut,
            PaletteRow::Font { .. } | PaletteRow::Note { .. } => "",
            PaletteRow::Market {
                installed: true, ..
            } => "Remove",
            PaletteRow::Market {
                installed: false, ..
            } => "Install",
            PaletteRow::QuickAction { item } => item.metadata_label.as_str(),
            PaletteRow::QuickActionNotice { .. } => "",
            PaletteRow::LastCommand(_) => "Enter",
            PaletteRow::PlaceholderContinue(_) => "Enter",
            PaletteRow::ReviewCommand { context, .. } => context,
            PaletteRow::ReviewManage => "",
            PaletteRow::ReviewInsert { risk, .. } => risk_label(risk),
            // Copying changes nothing, so it carries no warning.
            PaletteRow::ReviewCopy { .. } => "",
        }
    }

    fn action(&self) -> Option<PaletteAction> {
        match *self {
            PaletteRow::ActionControl { .. } => None,
            PaletteRow::Navigation(_) => None,
            PaletteRow::Command { action, .. } => Some(action),
            PaletteRow::Font { .. }
            | PaletteRow::Note { .. }
            | PaletteRow::Market { .. }
            | PaletteRow::QuickAction { .. }
            | PaletteRow::QuickActionNotice { .. }
            | PaletteRow::PlaceholderContinue(_)
            | PaletteRow::ReviewCommand { .. }
            | PaletteRow::ReviewInsert { .. }
            | PaletteRow::LastCommand(_)
            | PaletteRow::ReviewCopy { .. }
            | PaletteRow::ReviewManage => None,
        }
    }

    fn presentation(&self) -> RowPresentation {
        match *self {
            PaletteRow::ActionControl { id, style, .. } => {
                control_presentation(id, style)
            }
            PaletteRow::ReviewManage => RowPresentation {
                icon: CommandIcon::Pencil,
                accent: UiAccent::Cyan,
            },
            PaletteRow::Navigation(Some(category)) => category.presentation(),
            PaletteRow::Navigation(None) => RowPresentation {
                icon: CommandIcon::Back,
                accent: UiAccent::Cyan,
            },
            PaletteRow::Command { action, .. } => command_presentation(action),
            PaletteRow::Font { .. } => RowPresentation {
                icon: CommandIcon::Font,
                accent: UiAccent::Purple,
            },
            // Only a heading draws it.
            PaletteRow::Note { .. } => RowPresentation {
                icon: CommandIcon::Update,
                accent: UiAccent::Success,
            },
            PaletteRow::Market {
                installed: true, ..
            } => RowPresentation {
                icon: CommandIcon::Extension,
                accent: UiAccent::Success,
            },
            PaletteRow::Market {
                installed: false, ..
            } => RowPresentation {
                icon: CommandIcon::Extension,
                accent: UiAccent::Cyan,
            },
            PaletteRow::QuickAction { item } => {
                let (icon, accent) = if item.provider_context || item.ssh_host {
                    (CommandIcon::Connections, UiAccent::Cyan)
                } else {
                    (CommandIcon::Code, risk_accent(item.risk))
                };
                // Also what tells a pinned one apart in a search.
                let icon = if item.pinned { CommandIcon::Pin } else { icon };
                RowPresentation { icon, accent }
            }
            PaletteRow::QuickActionNotice { .. } => RowPresentation {
                icon: CommandIcon::History,
                accent: UiAccent::Blue,
            },
            PaletteRow::PlaceholderContinue(_) => RowPresentation {
                icon: CommandIcon::TabNext,
                accent: UiAccent::Cyan,
            },
            PaletteRow::LastCommand(action) => action.presentation(),
            PaletteRow::ReviewCommand { .. } => RowPresentation {
                icon: CommandIcon::Code,
                accent: UiAccent::Blue,
            },
            PaletteRow::ReviewInsert { risk, .. } => RowPresentation {
                icon: CommandIcon::Paste,
                accent: risk_accent(risk),
            },
            PaletteRow::ReviewCopy { risk, .. } => RowPresentation {
                icon: CommandIcon::Copy,
                accent: risk_accent(risk),
            },
        }
    }
}

const fn risk_accent(risk: QuickActionRisk) -> UiAccent {
    match risk {
        QuickActionRisk::ReadOnly => UiAccent::Success,
        QuickActionRisk::Mutating => UiAccent::Warning,
        QuickActionRisk::Destructive | QuickActionRisk::Privileged => UiAccent::Danger,
    }
}

/// Where one Quick Actions row is drawn.
struct RowFrame {
    x: f32,
    y: f32,
    width: f32,
    selected: bool,
}

/// A small label that names the group of rows below it.
fn draw_heading_row(
    sugarloaf: &mut Sugarloaf,
    frame: &RowFrame,
    title: &str,
    note: &str,
    theme: &UiTheme,
) {
    let y = frame.y + RESULT_ITEM_HEIGHT - 19.0;
    let note_options = DrawOpts {
        font_size: SHORTCUT_FONT_SIZE,
        color: color_u8(theme.muted_text),
        ..DrawOpts::default()
    };
    let note = elide_end(
        sugarloaf,
        note,
        trailing_label_max_width(frame.width),
        &note_options,
    );
    let note_width = if note.is_empty() {
        0.0
    } else {
        let width = sugarloaf.text_mut().measure(&note, &note_options);
        sugarloaf.text_mut().draw(
            frame.x + frame.width - width - 12.0,
            y,
            &note,
            &note_options,
        );
        width + 12.0
    };
    let options = DrawOpts {
        font_size: SHORTCUT_FONT_SIZE,
        color: color_u8(ensure_contrast(
            theme.accent,
            theme.background,
            MIN_TEXT_CONTRAST + 0.1,
        )),
        bold: true,
        ..DrawOpts::default()
    };
    let title = title.to_uppercase();
    let label = elide_end(
        sugarloaf,
        &title,
        (frame.width - 24.0 - note_width).max(0.0),
        &options,
    );
    sugarloaf
        .text_mut()
        .draw(frame.x + 12.0, y, &label, &options);
}

/// An explanation. It is plain text so that nothing suggests pressing it.
fn draw_text_row(
    sugarloaf: &mut Sugarloaf,
    frame: &RowFrame,
    message: &str,
    note: &str,
    theme: &UiTheme,
) {
    let options = DrawOpts {
        font_size: RESULT_FONT_SIZE - 1.0,
        color: color_u8(theme.muted_text),
        ..DrawOpts::default()
    };
    let note_options = DrawOpts {
        font_size: SHORTCUT_FONT_SIZE,
        color: color_u8(theme.muted_text),
        ..DrawOpts::default()
    };
    let note = elide_end(
        sugarloaf,
        note,
        trailing_label_max_width(frame.width),
        &note_options,
    );
    let note_width = if note.is_empty() {
        0.0
    } else {
        let width = sugarloaf.text_mut().measure(&note, &note_options);
        sugarloaf.text_mut().draw(
            frame.x + frame.width - width - 12.0,
            frame.y + (RESULT_ITEM_HEIGHT - RESULT_FONT_SIZE) / 2.0 + 1.0,
            &note,
            &note_options,
        );
        width + 12.0
    };
    let message = elide_end(
        sugarloaf,
        message,
        (frame.width - 24.0 - note_width).max(0.0),
        &options,
    );
    sugarloaf.text_mut().draw(
        frame.x + 12.0,
        frame.y + (RESULT_ITEM_HEIGHT - RESULT_FONT_SIZE) / 2.0,
        &message,
        &options,
    );
}

/// One line of a command, to read. Consecutive lines join into one block;
/// `[first, last]` say whether this line starts or ends it.
fn draw_code_row(
    sugarloaf: &mut Sugarloaf,
    frame: &RowFrame,
    command: &str,
    context: &str,
    [first, last]: [bool; 2],
    theme: &UiTheme,
) {
    let top = frame.y + if first { 4.0 } else { 0.0 };
    let bottom = frame.y + RESULT_ITEM_HEIGHT - if last { 4.0 } else { 0.0 };
    sugarloaf.rect(
        None,
        frame.x,
        top,
        frame.width,
        bottom - top,
        theme.surface,
        DEPTH_ELEMENT,
        ORDER,
    );
    sugarloaf.rect(
        None,
        frame.x,
        top,
        3.0,
        bottom - top,
        theme.blue,
        DEPTH_ELEMENT + 0.02,
        ORDER,
    );
    let text_y = frame.y + (RESULT_ITEM_HEIGHT - RESULT_FONT_SIZE) / 2.0 - 1.0;
    let context_options = DrawOpts {
        font_size: SHORTCUT_FONT_SIZE,
        color: color_u8(theme.muted_text),
        ..DrawOpts::default()
    };
    let context = elide_end(
        sugarloaf,
        context,
        trailing_label_max_width(frame.width),
        &context_options,
    );
    let context_width = if context.is_empty() {
        0.0
    } else {
        let width = sugarloaf.text_mut().measure(&context, &context_options);
        sugarloaf.text_mut().draw(
            frame.x + frame.width - width - 12.0,
            text_y + 2.0,
            &context,
            &context_options,
        );
        width + 12.0
    };
    let options = DrawOpts {
        font_size: RESULT_FONT_SIZE,
        color: color_u8(theme.text),
        ..DrawOpts::default()
    };
    let command = elide_end(
        sugarloaf,
        command,
        (frame.width - 28.0 - context_width).max(0.0),
        &options,
    );
    sugarloaf
        .text_mut()
        .draw(frame.x + 16.0, text_y, &command, &options);
}

/// The colours of a button row: its card and the text on it.
struct ButtonColors {
    fill: [f32; 4],
    border: [f32; 4],
    text: [f32; 4],
    note: [f32; 4],
}

impl ButtonColors {
    fn new(look: RowLook, selected: bool, theme: &UiTheme) -> Self {
        let (fill, border) = match look {
            RowLook::Primary => (
                theme.accent,
                if selected { theme.text } else { theme.accent },
            ),
            _ => (
                if selected {
                    theme.raised
                } else {
                    theme.surface
                },
                match look {
                    RowLook::Danger => theme.danger,
                    _ if selected => theme.accent,
                    _ => theme.border,
                },
            ),
        };
        let text = match look {
            RowLook::Primary => theme.background,
            RowLook::Danger => theme.danger,
            _ => theme.text,
        };
        let text = ensure_contrast(text, fill, MIN_TEXT_CONTRAST + 0.1);
        Self {
            fill,
            border,
            text,
            note: if look == RowLook::Primary {
                text
            } else {
                theme.muted_text
            },
        }
    }
}

/// A row that does something: a card with an icon, a label, an optional note,
/// and `›` when it opens another page.
fn draw_button_row(
    sugarloaf: &mut Sugarloaf,
    frame: &RowFrame,
    row: &PaletteRow<'_>,
    look: RowLook,
    presentation: RowPresentation,
    theme: &UiTheme,
) {
    let colors = ButtonColors::new(look, frame.selected, theme);
    stroke_rounded_rect(
        sugarloaf,
        frame.x,
        frame.y + 2.0,
        frame.width,
        RESULT_ITEM_HEIGHT - 4.0,
        if frame.selected { 2.0 } else { 1.0 },
        CONTROL_RADIUS,
        colors.border,
        colors.fill,
        DEPTH_ELEMENT,
        ORDER,
    );

    let icon_x = frame.x + 12.0;
    draw_command_icon(
        sugarloaf,
        presentation.icon,
        icon_x,
        frame.y + (RESULT_ITEM_HEIGHT - RESULT_ICON_SIZE) / 2.0 - 1.0,
        if look == RowLook::Button {
            presentation.accent.color(theme)
        } else {
            colors.text
        },
        colors.fill,
    );

    let mut right = frame.x + frame.width - 12.0;
    let opens = match *row {
        PaletteRow::ActionControl { id, .. } => opens_a_page(id),
        PaletteRow::QuickAction { .. } | PaletteRow::ReviewManage => true,
        _ => false,
    };
    let text_y = frame.y + (RESULT_ITEM_HEIGHT - RESULT_FONT_SIZE) / 2.0 - 1.0;
    if opens {
        let options = DrawOpts {
            font_size: RESULT_FONT_SIZE + 3.0,
            color: color_u8(colors.note),
            ..DrawOpts::default()
        };
        let width = sugarloaf.text_mut().measure("›", &options);
        right -= width;
        sugarloaf
            .text_mut()
            .draw(right, text_y - 2.0, "›", &options);
        right -= 10.0;
    }

    let note = row.shortcut();
    if !note.is_empty() {
        // A keycap sits on the canvas colour, except on the filled button.
        let keycap = if look == RowLook::Primary {
            colors.fill
        } else {
            theme.background
        };
        right = draw_button_note(sugarloaf, frame, note, right, colors.note, keycap);
    }

    let title_x = icon_x + RESULT_ICON_SIZE + 12.0;
    let options = DrawOpts {
        font_size: RESULT_FONT_SIZE,
        color: color_u8(colors.text),
        bold: look == RowLook::Primary,
        ..DrawOpts::default()
    };
    let title = elide_end(sugarloaf, row.title(), (right - title_x).max(0.0), &options);
    sugarloaf.text_mut().draw(title_x, text_y, &title, &options);
}

/// The note that ends at `right`, drawn as a keycap when it names a key.
/// Returns where the room left for the title ends.
fn draw_button_note(
    sugarloaf: &mut Sugarloaf,
    frame: &RowFrame,
    note: &str,
    right: f32,
    color: [f32; 4],
    keycap: [f32; 4],
) -> f32 {
    let options = DrawOpts {
        font_size: SHORTCUT_FONT_SIZE,
        color: color_u8(color),
        ..DrawOpts::default()
    };
    let keys = is_key_label(note).then(|| readable_keys(note));
    let display = elide_end(
        sugarloaf,
        keys.as_deref().unwrap_or(note),
        trailing_label_max_width(frame.width),
        &options,
    );
    let width = sugarloaf.text_mut().measure(&display, &options);
    if keys.is_some() {
        let left = right - width - 18.0;
        sugarloaf.rounded_rect(
            None,
            left,
            frame.y + 10.0,
            width + 18.0,
            24.0,
            keycap,
            DEPTH_ELEMENT + 0.01,
            KEYCAP_RADIUS,
            ORDER,
        );
        sugarloaf
            .text_mut()
            .draw(left + 9.0, frame.y + 16.0, &display, &options);
        left - 12.0
    } else {
        let left = right - width;
        let text_y = frame.y + (RESULT_ITEM_HEIGHT - RESULT_FONT_SIZE) / 2.0 - 1.0;
        sugarloaf
            .text_mut()
            .draw(left, text_y + 2.0, &display, &options);
        left - 12.0
    }
}

/// Paint a rounded-rect outline by layering two filled rounded rects:
/// the outer one in `stroke_color`, then a smaller one in `fill_color`
/// inset by `stroke` on all sides to carve out the interior. Sugarloaf
/// has no stroked-rect primitive, so this is how we get a 1px border
/// effect. Nine params is the irreducible minimum here — grouping them
/// into a struct would just shuffle the same fields.
#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    stroke: f32,
    radius: f32,
    stroke_color: [f32; 4],
    fill_color: [f32; 4],
    depth: f32,
    order: u8,
) {
    sugarloaf.rounded_rect(
        None,
        x,
        y,
        width,
        height,
        stroke_color,
        depth,
        radius,
        order,
    );
    let inner_radius = (radius - stroke).max(0.0);
    // Inset fill carves out the interior. Painted slightly deeper so
    // it lands on top of the outer rect.
    sugarloaf.rounded_rect(
        None,
        x + stroke,
        y + stroke,
        (width - stroke * 2.0).max(0.0),
        (height - stroke * 2.0).max(0.0),
        fill_color,
        depth + 0.001,
        inner_radius,
        order,
    );
}

/// Paint a "copy" icon (two overlapping rounded page outlines)
/// anchored at `(x, y)`. Drawn from rects only — no font glyph
/// dependency — so it renders consistently regardless of what the
/// user's font stack can produce for ⎘ / 📋 / similar.
///
/// `row_fill_color` is the background behind the icon (palette BG when
/// the row is idle, selection highlight when hovered/selected); it's
/// used to cut out the page interiors so the outlines read as a
/// proper border rather than two solid blobs. Back page painted
/// slightly below the front via depth so the front's cutout
/// correctly hides the overlapping portion of the back's stroke.
#[allow(clippy::too_many_arguments)]
fn draw_copy_icon(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    stroke_color: [f32; 4],
    row_fill_color: [f32; 4],
    depth: f32,
    order: u8,
) {
    // Back page (upper-left).
    stroke_rounded_rect(
        sugarloaf,
        x,
        y,
        COPY_ICON_PAGE_W,
        COPY_ICON_PAGE_H,
        COPY_ICON_STROKE,
        COPY_ICON_RADIUS,
        stroke_color,
        row_fill_color,
        depth,
        order,
    );
    // Front page (offset down-right), painted above the back so its
    // cutout hides the back's overlapping interior.
    stroke_rounded_rect(
        sugarloaf,
        x + COPY_ICON_OFFSET,
        y + COPY_ICON_OFFSET,
        COPY_ICON_PAGE_W,
        COPY_ICON_PAGE_H,
        COPY_ICON_STROKE,
        COPY_ICON_RADIUS,
        stroke_color,
        row_fill_color,
        depth + 0.01,
        order,
    );
}

/// Small vector canvas shared by every palette icon. Keeping all actions on a
/// 22 px grid with the same stroke weight avoids font fallback, baseline drift,
/// and the mismatched optical sizes of icon-font glyphs.
struct IconCanvas<'a, 'font> {
    sugarloaf: &'a mut Sugarloaf<'font>,
    x: f32,
    y: f32,
    color: [f32; 4],
    fill: [f32; 4],
    depth: f32,
    order: u8,
}

impl IconCanvas<'_, '_> {
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.sugarloaf.line(
            self.x + x1,
            self.y + y1,
            self.x + x2,
            self.y + y2,
            1.45,
            self.depth,
            self.color,
            self.order,
        );
    }

    fn outline(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32) {
        stroke_rounded_rect(
            self.sugarloaf,
            self.x + x,
            self.y + y,
            width,
            height,
            1.25,
            radius,
            self.color,
            self.fill,
            self.depth,
            self.order,
        );
    }

    fn dot(&mut self, x: f32, y: f32, size: f32) {
        self.sugarloaf.rounded_rect(
            None,
            self.x + x,
            self.y + y,
            size,
            size,
            self.color,
            self.depth + 0.01,
            size / 2.0,
            self.order,
        );
    }

    fn plus(&mut self, x: f32, y: f32, radius: f32) {
        self.line(x - radius, y, x + radius, y);
        self.line(x, y - radius, x, y + radius);
    }

    fn chevron_right(&mut self, x: f32, y: f32, radius: f32) {
        self.line(x - radius, y - radius, x, y);
        self.line(x, y, x - radius, y + radius);
    }

    fn chevron_left(&mut self, x: f32, y: f32, radius: f32) {
        self.line(x + radius, y - radius, x, y);
        self.line(x, y, x + radius, y + radius);
    }

    fn tab_frame(&mut self) {
        self.outline(1.5, 3.0, 19.0, 16.0, 3.5);
        self.line(5.0, 6.0, 11.0, 6.0);
    }

    fn font_mark(&mut self) {
        self.line(3.5, 18.5, 9.0, 4.0);
        self.line(9.0, 4.0, 14.5, 18.5);
        self.line(5.8, 12.5, 12.2, 12.5);
    }
}

// The same three strokes serve the fixed header and the navigable Back row.
const BACK_ARROW_STROKES: [[f32; 4]; 3] = [
    [4.0, 11.0, 18.0, 11.0],
    [4.0, 11.0, 10.0, 5.0],
    [4.0, 11.0, 10.0, 17.0],
];

fn draw_command_icon(
    sugarloaf: &mut Sugarloaf,
    icon: CommandIcon,
    x: f32,
    y: f32,
    color: [f32; 4],
    fill: [f32; 4],
) {
    let mut canvas = IconCanvas {
        sugarloaf,
        x,
        y,
        color,
        fill,
        depth: DEPTH_ELEMENT + 0.035,
        order: ORDER,
    };

    match icon {
        CommandIcon::Plus => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.plus(11.0, 11.0, 4.5);
        }
        CommandIcon::Pencil => {
            canvas.line(5.0, 17.0, 15.0, 7.0);
            canvas.line(7.5, 19.5, 17.5, 9.5);
            canvas.line(5.0, 17.0, 3.5, 20.5);
            canvas.line(3.5, 20.5, 7.5, 19.5);
            canvas.line(15.0, 7.0, 17.5, 9.5);
        }
        CommandIcon::Check => {
            canvas.line(3.5, 12.0, 8.5, 17.0);
            canvas.line(8.5, 17.0, 18.5, 6.0);
        }
        CommandIcon::Trash => {
            canvas.line(3.5, 6.0, 18.5, 6.0);
            canvas.line(8.5, 3.0, 13.5, 3.0);
            canvas.outline(5.5, 7.5, 11.0, 12.0, 2.0);
            canvas.line(9.0, 10.5, 9.0, 16.5);
            canvas.line(13.0, 10.5, 13.0, 16.5);
        }
        CommandIcon::Help => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.line(8.0, 8.5, 9.5, 6.8);
            canvas.line(9.5, 6.8, 12.5, 6.8);
            canvas.line(12.5, 6.8, 14.0, 8.5);
            canvas.line(14.0, 8.5, 11.0, 11.5);
            canvas.line(11.0, 11.5, 11.0, 13.0);
            canvas.dot(10.0, 15.0, 2.2);
        }
        CommandIcon::Pin => {
            canvas.line(6.5, 3.0, 15.5, 3.0);
            canvas.line(8.5, 3.0, 8.0, 9.5);
            canvas.line(13.5, 3.0, 14.0, 9.5);
            canvas.line(8.0, 9.5, 4.5, 13.0);
            canvas.line(14.0, 9.5, 17.5, 13.0);
            canvas.line(4.5, 13.0, 17.5, 13.0);
            canvas.line(11.0, 13.0, 11.0, 20.0);
        }
        CommandIcon::Attention => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.line(11.0, 6.0, 11.0, 12.5);
            canvas.dot(10.0, 14.5, 2.2);
        }
        CommandIcon::Back => {
            for [x1, y1, x2, y2] in BACK_ARROW_STROKES {
                canvas.line(x1, y1, x2, y2);
            }
        }
        CommandIcon::TabAdd => {
            canvas.tab_frame();
            canvas.plus(15.5, 12.5, 2.7);
        }
        CommandIcon::LocalTabAdd => {
            canvas.outline(1.5, 3.0, 19.0, 16.0, 3.5);
            canvas.line(8.5, 3.5, 8.5, 18.5);
            canvas.plus(15.0, 11.0, 2.8);
        }
        CommandIcon::TabClose => {
            canvas.tab_frame();
            canvas.line(12.5, 12.5, 18.5, 12.5);
        }
        CommandIcon::TabsClose => {
            canvas.outline(4.0, 1.5, 16.5, 14.0, 3.0);
            canvas.outline(1.5, 5.0, 16.5, 14.0, 3.0);
            canvas.line(10.0, 13.5, 16.0, 13.5);
        }
        CommandIcon::TabNext => {
            canvas.tab_frame();
            canvas.chevron_right(15.5, 12.5, 3.0);
        }
        CommandIcon::TabPrevious => {
            canvas.tab_frame();
            canvas.chevron_left(7.0, 12.5, 3.0);
        }
        CommandIcon::LocalTabNext => {
            canvas.tab_frame();
            canvas.line(8.5, 6.5, 8.5, 18.0);
            canvas.chevron_right(17.0, 12.5, 2.5);
        }
        CommandIcon::LocalTabPrevious => {
            canvas.tab_frame();
            canvas.line(13.5, 6.5, 13.5, 18.0);
            canvas.chevron_left(5.5, 12.5, 2.5);
        }
        CommandIcon::SplitRight => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.line(11.0, 2.5, 11.0, 19.5);
            canvas.chevron_right(16.0, 11.0, 2.5);
        }
        CommandIcon::TabMoveLeft => {
            canvas.tab_frame();
            canvas.line(6.5, 12.5, 16.0, 12.5);
            canvas.chevron_left(6.5, 12.5, 3.0);
        }
        CommandIcon::TabMoveRight => {
            canvas.tab_frame();
            canvas.line(6.0, 12.5, 15.5, 12.5);
            canvas.chevron_right(15.5, 12.5, 3.0);
        }
        CommandIcon::TabReopen => {
            canvas.tab_frame();
            canvas.chevron_left(6.5, 11.0, 2.5);
            canvas.line(6.5, 11.0, 13.0, 11.0);
            canvas.line(13.0, 11.0, 15.0, 13.0);
            canvas.line(15.0, 13.0, 15.0, 16.0);
        }
        CommandIcon::PaneZoom => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.outline(5.5, 6.0, 11.0, 10.0, 2.0);
        }
        CommandIcon::PaneEqualize => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.line(7.8, 2.5, 7.8, 19.5);
            canvas.line(14.2, 2.5, 14.2, 19.5);
        }
        CommandIcon::PaneTyping => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.line(11.0, 2.5, 11.0, 19.5);
            // A text cursor in each half.
            canvas.line(6.2, 7.5, 6.2, 14.5);
            canvas.line(15.8, 7.5, 15.8, 14.5);
        }
        CommandIcon::SplitDown => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.line(2.0, 11.0, 20.0, 11.0);
            canvas.line(8.5, 15.0, 11.0, 17.5);
            canvas.line(11.0, 17.5, 13.5, 15.0);
        }
        CommandIcon::CloneSplitRight => {
            canvas.outline(1.5, 1.5, 15.0, 14.0, 3.0);
            canvas.outline(5.5, 6.5, 15.0, 14.0, 3.0);
            canvas.line(13.0, 7.0, 13.0, 20.0);
            canvas.chevron_right(17.0, 13.5, 2.2);
        }
        CommandIcon::CloneSplitDown => {
            canvas.outline(1.5, 1.5, 15.0, 14.0, 3.0);
            canvas.outline(5.5, 6.5, 15.0, 14.0, 3.0);
            canvas.line(6.0, 13.5, 20.0, 13.5);
            canvas.line(10.5, 16.0, 13.0, 18.5);
            canvas.line(13.0, 18.5, 15.5, 16.0);
        }
        CommandIcon::PaneNext => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.line(11.0, 2.5, 11.0, 19.5);
            canvas.chevron_right(17.0, 11.0, 2.5);
        }
        CommandIcon::PanePrevious => {
            canvas.outline(1.5, 2.0, 19.0, 18.0, 3.5);
            canvas.line(11.0, 2.5, 11.0, 19.5);
            canvas.chevron_left(5.0, 11.0, 2.5);
        }
        CommandIcon::FocusLeft => {
            canvas.outline(8.0, 8.0, 6.0, 6.0, 3.0);
            canvas.line(2.5, 11.0, 8.0, 11.0);
            canvas.chevron_left(2.5, 11.0, 2.0);
        }
        CommandIcon::FocusRight => {
            canvas.outline(8.0, 8.0, 6.0, 6.0, 3.0);
            canvas.line(14.0, 11.0, 19.5, 11.0);
            canvas.chevron_right(19.5, 11.0, 2.0);
        }
        CommandIcon::FocusUp => {
            canvas.outline(8.0, 8.0, 6.0, 6.0, 3.0);
            canvas.line(11.0, 2.5, 11.0, 8.0);
            canvas.line(9.0, 4.5, 11.0, 2.5);
            canvas.line(11.0, 2.5, 13.0, 4.5);
        }
        CommandIcon::FocusDown => {
            canvas.outline(8.0, 8.0, 6.0, 6.0, 3.0);
            canvas.line(11.0, 14.0, 11.0, 19.5);
            canvas.line(9.0, 17.5, 11.0, 19.5);
            canvas.line(11.0, 19.5, 13.0, 17.5);
        }
        CommandIcon::Close => {
            canvas.outline(3.5, 3.5, 15.0, 15.0, 7.5);
            canvas.line(7.0, 11.0, 15.0, 11.0);
        }
        CommandIcon::Profiles => {
            canvas.outline(2.0, 3.0, 18.0, 16.0, 2.0);
            canvas.outline(5.0, 6.0, 5.0, 5.0, 2.5);
            canvas.line(4.0, 15.0, 11.0, 15.0);
            canvas.line(13.0, 7.0, 17.0, 7.0);
            canvas.line(13.0, 11.0, 17.0, 11.0);
        }
        CommandIcon::Settings => {
            canvas.line(2.5, 5.0, 19.5, 5.0);
            canvas.line(2.5, 11.0, 19.5, 11.0);
            canvas.line(2.5, 17.0, 19.5, 17.0);
            canvas.dot(6.0, 3.25, 3.5);
            canvas.dot(13.0, 9.25, 3.5);
            canvas.dot(8.5, 15.25, 3.5);
        }
        CommandIcon::TerminalAppearance => {
            canvas.outline(2.0, 3.0, 18.0, 16.0, 2.0);
            canvas.line(2.5, 7.0, 19.5, 7.0);
            canvas.line(2.5, 16.0, 19.5, 16.0);
            canvas.line(11.0, 8.0, 11.0, 15.0);
            canvas.dot(5.0, 4.0, 1.5);
        }
        CommandIcon::Customizations => {
            canvas.outline(2.0, 2.5, 18.0, 17.0, 7.0);
            canvas.dot(5.0, 6.0, 2.5);
            canvas.dot(10.0, 4.5, 2.5);
            canvas.dot(15.0, 6.0, 2.5);
            canvas.line(8.0, 17.0, 16.0, 9.0);
            canvas.line(13.5, 8.5, 17.0, 12.0);
        }
        CommandIcon::Toolbox => {
            canvas.outline(2.0, 7.0, 18.0, 13.0, 3.0);
            canvas.outline(8.0, 2.5, 6.0, 4.5, 1.5);
            canvas.line(2.5, 12.0, 19.5, 12.0);
            canvas.line(10.0, 11.0, 12.0, 11.0);
        }
        CommandIcon::ConfigFile => {
            canvas.outline(4.0, 2.0, 14.0, 18.0, 2.0);
            canvas.line(13.0, 2.5, 13.0, 7.0);
            canvas.line(13.0, 7.0, 17.5, 7.0);
            canvas.line(7.0, 11.0, 15.0, 11.0);
            canvas.line(7.0, 15.0, 13.0, 15.0);
        }
        CommandIcon::DefaultTerminal => {
            canvas.outline(1.5, 2.5, 19.0, 17.0, 3.5);
            canvas.line(5.0, 8.0, 8.0, 11.0);
            canvas.line(8.0, 11.0, 5.0, 14.0);
            canvas.line(10.0, 12.0, 12.5, 15.0);
            canvas.line(12.5, 15.0, 17.5, 8.0);
        }
        CommandIcon::RestoreDefaultTerminal => {
            canvas.outline(1.5, 2.5, 19.0, 17.0, 3.5);
            canvas.line(6.0, 10.0, 16.0, 10.0);
            canvas.line(6.0, 10.0, 9.0, 7.0);
            canvas.line(6.0, 10.0, 9.0, 13.0);
            canvas.line(16.0, 10.0, 16.0, 15.0);
        }
        CommandIcon::Shield => {
            canvas.line(11.0, 2.0, 3.5, 5.0);
            canvas.line(11.0, 2.0, 18.5, 5.0);
            canvas.line(3.5, 5.0, 3.5, 11.0);
            canvas.line(18.5, 5.0, 18.5, 11.0);
            canvas.line(3.5, 11.0, 6.0, 16.0);
            canvas.line(18.5, 11.0, 16.0, 16.0);
            canvas.line(6.0, 16.0, 11.0, 20.0);
            canvas.line(16.0, 16.0, 11.0, 20.0);
        }
        CommandIcon::WindowAdd => {
            canvas.outline(1.5, 2.5, 19.0, 17.0, 3.5);
            canvas.line(2.5, 6.5, 19.5, 6.5);
            canvas.plus(15.0, 13.0, 3.0);
        }
        CommandIcon::FontIncrease => {
            canvas.font_mark();
            canvas.plus(18.0, 6.0, 2.8);
        }
        CommandIcon::FontDecrease => {
            canvas.font_mark();
            canvas.line(15.2, 6.0, 20.8, 6.0);
        }
        CommandIcon::FontReset => {
            canvas.font_mark();
            canvas.line(15.0, 5.0, 20.0, 5.0);
            canvas.line(15.0, 5.0, 17.0, 3.0);
            canvas.line(15.0, 5.0, 17.0, 7.0);
        }
        CommandIcon::Code => {
            canvas.line(8.0, 5.0, 3.0, 11.0);
            canvas.line(3.0, 11.0, 8.0, 17.0);
            canvas.line(14.0, 5.0, 19.0, 11.0);
            canvas.line(19.0, 11.0, 14.0, 17.0);
        }
        CommandIcon::Fullscreen => {
            canvas.line(2.5, 8.0, 2.5, 2.5);
            canvas.line(2.5, 2.5, 8.0, 2.5);
            canvas.line(14.0, 2.5, 19.5, 2.5);
            canvas.line(19.5, 2.5, 19.5, 8.0);
            canvas.line(19.5, 14.0, 19.5, 19.5);
            canvas.line(19.5, 19.5, 14.0, 19.5);
            canvas.line(8.0, 19.5, 2.5, 19.5);
            canvas.line(2.5, 19.5, 2.5, 14.0);
        }
        CommandIcon::TabColor => {
            canvas.outline(2.0, 4.0, 18.0, 14.0, 3.0);
            canvas.line(2.5, 9.0, 19.5, 9.0);
            canvas.dot(8.0, 10.75, 6.0);
        }
        CommandIcon::ThemeGallery => {
            for (x, y) in [(2.0, 2.0), (12.0, 2.0), (2.0, 12.0), (12.0, 12.0)] {
                canvas.outline(x, y, 8.0, 8.0, 2.0);
            }
        }
        CommandIcon::Theme => {
            canvas.outline(7.0, 7.0, 8.0, 8.0, 4.0);
            for (x1, y1, x2, y2) in [
                (11.0, 1.5, 11.0, 4.0),
                (11.0, 18.0, 11.0, 20.5),
                (1.5, 11.0, 4.0, 11.0),
                (18.0, 11.0, 20.5, 11.0),
                (4.2, 4.2, 6.0, 6.0),
                (16.0, 16.0, 17.8, 17.8),
                (16.0, 6.0, 17.8, 4.2),
                (4.2, 17.8, 6.0, 16.0),
            ] {
                canvas.line(x1, y1, x2, y2);
            }
        }
        CommandIcon::Copy => draw_copy_icon(
            canvas.sugarloaf,
            x + 3.0,
            y + 3.0,
            color,
            fill,
            DEPTH_ELEMENT + 0.035,
            ORDER,
        ),
        CommandIcon::Paste => {
            canvas.outline(3.5, 3.5, 15.0, 17.0, 3.0);
            canvas.outline(7.0, 1.5, 8.0, 4.5, 2.0);
            canvas.line(7.0, 10.0, 15.0, 10.0);
            canvas.line(7.0, 14.0, 13.0, 14.0);
        }
        CommandIcon::Search => {
            canvas.outline(2.5, 2.5, 12.5, 12.5, 6.25);
            canvas.line(14.0, 14.0, 20.0, 20.0);
        }
        CommandIcon::SearchBackward => {
            canvas.outline(2.5, 2.5, 12.5, 12.5, 6.25);
            canvas.line(14.0, 14.0, 20.0, 20.0);
            canvas.chevron_left(7.0, 8.5, 2.2);
        }
        CommandIcon::SearchGlobalForward => {
            canvas.outline(1.5, 2.0, 13.0, 12.0, 2.0);
            canvas.outline(6.0, 7.0, 13.0, 12.0, 2.0);
            canvas.chevron_right(16.0, 13.0, 2.5);
        }
        CommandIcon::SearchGlobalBackward => {
            canvas.outline(1.5, 2.0, 13.0, 12.0, 2.0);
            canvas.outline(6.0, 7.0, 13.0, 12.0, 2.0);
            canvas.chevron_left(9.0, 13.0, 2.5);
        }
        CommandIcon::Image => {
            canvas.outline(2.0, 3.0, 18.0, 16.0, 3.0);
            canvas.dot(14.5, 6.0, 2.0);
            canvas.line(4.5, 16.0, 9.0, 11.0);
            canvas.line(9.0, 11.0, 12.0, 14.0);
            canvas.line(12.0, 14.0, 15.0, 10.5);
            canvas.line(15.0, 10.5, 19.0, 15.0);
        }
        CommandIcon::History => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.line(11.0, 6.0, 11.0, 11.0);
            canvas.line(11.0, 11.0, 15.0, 13.5);
            canvas.chevron_left(2.5, 6.0, 2.0);
        }
        CommandIcon::CommandActions => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 2.0);
            canvas.chevron_right(6.0, 7.0, 2.5);
            canvas.line(11.0, 9.5, 16.0, 9.5);
            canvas.line(6.0, 14.0, 16.0, 14.0);
            canvas.line(6.0, 17.0, 12.0, 17.0);
        }
        CommandIcon::HistoryNext => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.line(11.0, 6.0, 11.0, 11.0);
            canvas.line(11.0, 11.0, 15.0, 13.5);
            canvas.chevron_right(19.5, 6.0, 2.0);
        }
        CommandIcon::WorkspaceRestore => {
            canvas.outline(3.0, 3.0, 16.0, 16.0, 2.5);
            canvas.line(3.5, 8.0, 18.5, 8.0);
            canvas.line(11.0, 8.0, 11.0, 18.5);
            canvas.line(1.0, 12.0, 7.0, 12.0);
            canvas.chevron_left(1.0, 12.0, 2.0);
        }
        CommandIcon::Update => {
            canvas.line(11.0, 2.5, 11.0, 13.0);
            canvas.line(7.0, 9.5, 11.0, 13.5);
            canvas.line(15.0, 9.5, 11.0, 13.5);
            canvas.line(3.0, 13.0, 3.0, 19.0);
            canvas.line(3.0, 19.0, 19.0, 19.0);
            canvas.line(19.0, 13.0, 19.0, 19.0);
        }
        CommandIcon::ClearScreen => {
            canvas.outline(2.0, 3.0, 18.0, 14.0, 2.5);
            canvas.line(7.0, 19.5, 15.0, 19.5);
            canvas.line(11.0, 17.0, 11.0, 19.5);
            canvas.line(7.0, 7.0, 15.0, 13.0);
            canvas.line(15.0, 7.0, 7.0, 13.0);
        }
        CommandIcon::Table => {
            canvas.outline(2.0, 2.5, 18.0, 17.0, 2.0);
            canvas.line(2.5, 8.0, 19.5, 8.0);
            canvas.line(2.5, 14.0, 19.5, 14.0);
            canvas.line(9.0, 8.5, 9.0, 19.0);
            canvas.line(15.0, 8.5, 15.0, 19.0);
        }
        CommandIcon::CopyTable => {
            canvas.outline(2.0, 2.5, 18.0, 11.0, 2.0);
            canvas.line(2.5, 7.0, 19.5, 7.0);
            canvas.line(9.0, 7.5, 9.0, 12.5);
            canvas.line(15.0, 7.5, 15.0, 12.5);
            canvas.line(11.0, 15.0, 11.0, 20.0);
            canvas.line(7.5, 17.0, 11.0, 20.0);
            canvas.line(14.5, 17.0, 11.0, 20.0);
        }
        CommandIcon::QuickActions => {
            canvas.line(12.0, 2.0, 5.0, 12.0);
            canvas.line(5.0, 12.0, 11.0, 12.0);
            canvas.line(11.0, 12.0, 9.0, 20.0);
            canvas.line(9.0, 20.0, 18.0, 9.0);
            canvas.line(18.0, 9.0, 12.0, 9.0);
            canvas.line(12.0, 9.0, 12.0, 2.0);
        }
        CommandIcon::SshConnect => {
            canvas.outline(2.0, 3.0, 18.0, 16.0, 2.5);
            canvas.line(6.0, 7.0, 10.0, 11.0);
            canvas.line(10.0, 11.0, 6.0, 15.0);
            canvas.line(12.0, 15.0, 17.0, 15.0);
        }
        CommandIcon::GitBranch => {
            canvas.outline(4.0, 2.0, 6.0, 6.0, 3.0);
            canvas.outline(4.0, 14.0, 6.0, 6.0, 3.0);
            canvas.outline(13.0, 4.0, 6.0, 6.0, 3.0);
            canvas.line(7.0, 8.0, 7.0, 14.0);
            canvas.line(16.0, 10.0, 16.0, 11.0);
            canvas.line(16.0, 11.0, 7.0, 14.0);
        }
        // A remark with a tick: what is waiting to be read and answered.
        CommandIcon::Review => {
            canvas.outline(2.0, 3.0, 18.0, 13.0, 3.0);
            canvas.line(6.0, 16.0, 6.0, 20.0);
            canvas.line(6.0, 20.0, 11.0, 16.0);
            canvas.line(7.0, 9.5, 10.0, 12.5);
            canvas.line(10.0, 12.5, 15.0, 6.5);
        }
        // A shield with a tick: something that waits to be allowed.
        CommandIcon::Approval => {
            canvas.line(11.0, 2.0, 18.5, 5.0);
            canvas.line(18.5, 5.0, 18.5, 11.0);
            canvas.line(18.5, 11.0, 11.0, 20.0);
            canvas.line(11.0, 20.0, 3.5, 11.0);
            canvas.line(3.5, 11.0, 3.5, 5.0);
            canvas.line(3.5, 5.0, 11.0, 2.0);
            canvas.line(7.5, 10.0, 10.0, 12.5);
            canvas.line(10.0, 12.5, 14.5, 7.5);
        }
        CommandIcon::Connections => {
            canvas.outline(2.0, 3.0, 18.0, 6.0, 2.5);
            canvas.dot(5.0, 5.0, 2.0);
            canvas.line(9.0, 6.0, 17.0, 6.0);
            canvas.outline(2.0, 13.0, 18.0, 6.0, 2.5);
            canvas.dot(5.0, 15.0, 2.0);
            canvas.line(9.0, 16.0, 17.0, 16.0);
            canvas.line(11.0, 9.0, 11.0, 13.0);
        }
        CommandIcon::Extension => {
            canvas.outline(5.0, 5.0, 12.0, 12.0, 3.0);
            canvas.line(8.0, 2.0, 8.0, 5.0);
            canvas.line(14.0, 2.0, 14.0, 5.0);
            canvas.line(8.0, 17.0, 8.0, 20.0);
            canvas.line(14.0, 17.0, 14.0, 20.0);
            canvas.line(2.0, 8.0, 5.0, 8.0);
            canvas.line(17.0, 14.0, 20.0, 14.0);
        }
        CommandIcon::Font => canvas.font_mark(),
        CommandIcon::Power => {
            canvas.outline(2.5, 2.5, 17.0, 17.0, 8.5);
            canvas.line(11.0, 1.0, 11.0, 10.5);
        }
    }
}

/// Whether every word of `query_lower` is in `title`. Scattered letters would offer
/// unrelated choices under the actions that were found.
fn has_every_word(title: &str, query_lower: &str) -> bool {
    let title = title.to_lowercase();
    query_lower
        .split_whitespace()
        .all(|word| title.contains(word))
}

/// Fuzzy match: checks if all query chars appear in order in the target.
/// Returns a score (higher = better match), or None if no match.
#[cfg(test)]
fn fuzzy_score(query: &str, target: &str) -> Option<i32> {
    fuzzy_score_lowered(&query.to_lowercase(), target)
}

fn fuzzy_score_lowered(query_lower: &str, target: &str) -> Option<i32> {
    if query_lower.is_empty() {
        return Some(0);
    }

    // Empty browsing allocates nothing. ASCII catalogs need no target copy;
    // Unicode retains str::to_lowercase's contextual casing (e.g. final sigma).
    let target_lower = if target.is_ascii() {
        std::borrow::Cow::Borrowed(target)
    } else {
        std::borrow::Cow::Owned(target.to_lowercase())
    };
    let mut query = query_lower.chars().peekable();
    let mut score: i32 = 0;
    let mut prev_match = false;
    let mut first_match_pos = None;
    let mut previous = None;

    for (ti, tc) in target_lower
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .enumerate()
    {
        if query.peek() == Some(&tc) {
            if first_match_pos.is_none() {
                first_match_pos = Some(ti);
            }
            // Consecutive match bonus
            if prev_match {
                score += 5;
            }
            // Word boundary bonus (start of string or after space/punctuation)
            if previous.is_none_or(|c: char| !c.is_alphanumeric()) {
                score += 10;
            }
            prev_match = true;
            query.next();
        } else {
            prev_match = false;
        }
        previous = Some(tc);
    }

    if query.peek().is_some() {
        return None; // Not all query chars matched
    }

    // Bonus for matching near the start
    if let Some(pos) = first_match_pos {
        score += (20_i32).saturating_sub(pos as i32);
    }

    Some(score)
}

/// Command palette UI component (Raycast-style)
pub(crate) struct MenuParent {
    category: Option<Category>,
    query: String,
    selected: usize,
    scroll: usize,
}

pub struct CommandPalette {
    enabled: bool,
    /// Text the input method is still composing, shown after the query.
    composing: String,
    menu_parent: Option<MenuParent>,
    pub query: String,
    query_selected: bool,
    pub selected_index: usize,
    /// Where the palette itself last put the highlight, so a person's own move is
    /// told from a list that changed under it.
    settled_index: usize,
    scroll_offset: usize,
    pub has_adaptive_theme: bool,
    /// Whether this run can update at all.
    pub offers_updates: bool,
    /// Whether this system asks before giving administrator rights.
    pub offers_administrator: bool,
    /// Whether this system has a default terminal Automexia can set.
    pub offers_default_terminal: bool,
    /// Effective labels built at construction/reload, never on the input path.
    /// The immutable typed registry and legacy adapter remain the only owners.
    registry_shortcuts: Vec<(PaletteAction, String)>,
    shortcut_editor: Option<ShortcutEditor>,
    shortcut_change: Option<ShortcutChange>,
    shortcut_click: Option<(PaletteAction, f32, f32)>,
    edit_bindings: Vec<crate::bindings::KeyBinding>,
    edit_registry: Option<crate::bindings::registry::RegistrySnapshot>,
    /// Which list the palette is showing (commands or fonts).
    mode: PaletteMode,
    category: Option<Category>,
    /// Timestamp for caret blinking
    caret_blink_start: Instant,
    /// Timestamp of the last event that actually changed `scroll_offset`.
    /// Drives the scrollbar's active-to-idle fade while overflow remains
    /// discoverable at a subdued baseline opacity.
    last_scroll_time: Option<Instant>,
    /// Fractional vertical wheel/trackpad motion in logical pixels. A
    /// palette owns this independently from terminal and pane scroll state.
    wheel_accumulated_y: f64,
    /// Number of rows that fit the most recently rendered viewport.
    visible_results: usize,
}

impl Default for CommandPalette {
    fn default() -> Self {
        Self {
            enabled: false,
            composing: String::new(),
            menu_parent: None,
            query: String::new(),
            query_selected: false,
            selected_index: 0,
            settled_index: 0,
            scroll_offset: 0,
            has_adaptive_theme: false,
            offers_updates: crate::automexia::update_background::switched_on(),
            offers_administrator: crate::automexia::elevation::SUPPORTED,
            offers_default_terminal: crate::automexia::default_terminal::SUPPORTED,
            registry_shortcuts: Vec::new(),
            shortcut_editor: None,
            shortcut_change: None,
            shortcut_click: None,
            edit_bindings: Vec::new(),
            edit_registry: None,
            mode: PaletteMode::Commands,
            category: None,
            caret_blink_start: Instant::now(),
            last_scroll_time: None,
            wheel_accumulated_y: 0.0,
            visible_results: MAX_VISIBLE_RESULTS,
        }
    }
}

impl CommandPalette {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_binding_registry(
        &mut self,
        registry: Option<&automexia_keybindings::CompiledRegistry>,
        profile: automexia_keybindings::ProfileId,
        legacy_unbinds: &[String],
    ) {
        self.registry_shortcuts.clear();
        let Some(registry) = registry else {
            return;
        };
        let strict_profile = profile != automexia_keybindings::ProfileId::Automexia;
        for command in COMMANDS {
            let binding = registry_binding_for_command(registry, command.action);
            let label = if let Some(binding) = binding {
                keys_label(binding.trigger_label())
            } else if strict_profile
                || legacy_unbinds
                    .iter()
                    .any(|trigger| trigger.eq_ignore_ascii_case(command.shortcut))
            {
                "Unbound".to_string()
            } else {
                continue;
            };
            self.registry_shortcuts.push((command.action, label));
        }
    }

    /// The keys that run `action` now, if any do.
    pub(crate) fn effective_shortcut(&self, action: PaletteAction) -> Option<&str> {
        let command = COMMANDS.iter().find(|command| command.action == action)?;
        Some(self.command_shortcut(command)).filter(|shortcut| *shortcut != "Enter")
    }

    /// What the bindings say about `command`, before the palette words a
    /// command that has no single chord.
    fn bound_shortcut<'a>(&'a self, command: &'a Command) -> &'a str {
        self.registry_shortcuts
            .iter()
            .find_map(|(action, shortcut)| {
                (*action == command.action).then_some(shortcut.as_str())
            })
            .unwrap_or(command.shortcut)
    }

    fn command_shortcut<'a>(&'a self, command: &'a Command) -> &'a str {
        // These actions remain selectable in the palette. Enter describes that
        // local activation, not a fabricated global chord or a restored unbind.
        match self.bound_shortcut(command) {
            "Unbound" | "Conditional binding" | "Custom binding" => "Enter",
            shortcut => shortcut,
        }
    }

    /// The keys that run `action`, as the palette shows them, or empty when no
    /// single chord does.
    pub(crate) fn shortcut_label(&self, action: PaletteAction) -> String {
        self.palette_shortcut(action).to_owned()
    }

    fn palette_shortcut(&self, action: PaletteAction) -> &str {
        COMMANDS
            .iter()
            .find(|command| command.action == action)
            .map(|command| self.command_shortcut(command))
            .filter(|&shortcut| shortcut != "Enter")
            .unwrap_or_default()
    }

    /// Follow `set_binding_registry` with all effective legacy mappings, so
    /// disabled defaults and tombstones cannot leave guessed shortcut labels.
    pub fn set_effective_bindings(
        &mut self,
        bindings: &[crate::bindings::KeyBinding],
        snapshot: Option<&crate::bindings::registry::RegistrySnapshot>,
    ) {
        use crate::bindings::BindingMode;
        use automexia_keybindings::{ModeFlags, SequenceResolution, SurfaceBindingState};
        if self.shortcut_change.take().is_some() {
            self.shortcut_save_failed(
                "Bindings changed before Save was applied; record the shortcut again",
            );
        }
        self.interrupt_shortcut_capture();
        self.edit_bindings = bindings.to_vec();
        self.edit_registry = snapshot.cloned();
        for command in COMMANDS {
            let action = command.action;
            let legacy_action = legacy_binding_target(action);
            // Typed profile/user labels already came from the same registry
            // lookup. Legacy fallbacks must not replace that authority.
            if snapshot.is_some_and(|snapshot| {
                registry_binding_for_command(&snapshot.registry, action).is_some()
            }) {
                continue;
            }
            let mut label = "Unbound".to_string();
            for binding in bindings.iter().filter(|binding| {
                binding.action == legacy_action && binding.mode.is_empty()
            }) {
                if !binding.is_triggered_by(
                    BindingMode::empty(),
                    binding.mods,
                    &binding.trigger,
                ) {
                    continue;
                }
                let Some(trigger) = crate::bindings::registry::legacy_trigger(binding)
                else {
                    label = "Custom binding".into();
                    continue;
                };
                if let Some(snapshot) = snapshot {
                    if snapshot.suppresses_legacy_trigger(&trigger, ModeFlags::empty()) {
                        continue;
                    }
                    let mut state = SurfaceBindingState::default();
                    if state.resolve(
                        &snapshot.registry,
                        &trigger,
                        &[],
                        ModeFlags::empty(),
                    ) != SequenceResolution::NoMatch
                    {
                        // Whether a typed action performs can depend on live
                        // selection/topology; do not advertise a shadowed chord.
                        label = "Conditional binding".into();
                        continue;
                    }
                }
                label = keys_label(trigger.to_string());
                // Dedicated Copy/Paste keys are rare. Prefer an ordinary chord
                // when available, but retain the hardware key as a fallback.
                if matches!(
                    trigger.key,
                    automexia_keybindings::KeyAtom::Named(
                        automexia_keybindings::NamedKey::Copy
                            | automexia_keybindings::NamedKey::Paste
                    )
                ) {
                    continue;
                }
                break;
            }
            self.registry_shortcuts
                .retain(|(candidate, _)| *candidate != action);
            self.registry_shortcuts.push((action, label));
        }
        self.refresh_shortcut_current();
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled || self.enabled {
            self.menu_parent = None;
        }
        self.enabled = enabled;
        self.composing.clear();
        self.shortcut_editor = None;
        self.shortcut_change = None;
        self.shortcut_click = None;
        if enabled {
            self.query.clear();
            self.selected_index = 0;
            self.scroll_offset = 0;
            self.caret_blink_start = Instant::now();
            // Clear scrollbar history so reopening the palette never
            // flashes a leftover scrollbar from the previous session.
            self.last_scroll_time = None;
            self.wheel_accumulated_y = 0.0;
            // Always re-open into Commands mode — a stale Fonts list
            // from a previous session would be misleading (fonts may
            // have changed) and surprising (user toggles palette and
            // finds themselves on the font list).
            self.mode = PaletteMode::Commands;
            self.category = None;
        }
    }

    pub(crate) fn set_composing(&mut self, text: &str) {
        self.composing = crate::ime::field_composition(text, MAX_PALETTE_QUERY_BYTES);
    }

    pub(crate) fn is_composing(&self) -> bool {
        !self.composing.is_empty()
    }

    /// What the input row shows: the typed text, then the text being composed.
    fn input_line(&self) -> std::borrow::Cow<'_, str> {
        if self.composing.is_empty() {
            std::borrow::Cow::Borrowed(&self.query)
        } else {
            std::borrow::Cow::Owned(self.action_query_prefix() + self.composing.as_str())
        }
    }

    /// Keep one command-menu origin, never a toggle between the last two pages.
    /// The snapshot contains only bounded UI selection/search state.
    pub(crate) fn menu_origin(&self, action: PaletteAction) -> Option<MenuParent> {
        (self.enabled
            && matches!(self.mode, PaletteMode::Commands)
            && matches!(
                action,
                PaletteAction::OpenSettings
                    | PaletteAction::OpenCustomizations
                    | PaletteAction::OpenTerminalAppearance
                    | PaletteAction::OpenThemeGallery
                    | PaletteAction::OpenProfiles
                    | PaletteAction::OpenConnections
                    | PaletteAction::OpenSshPicker
                    | PaletteAction::OpenActions
                    | PaletteAction::SaveLastCommand
                    | PaletteAction::OpenMarket
                    | PaletteAction::ListFonts
                    | PaletteAction::LastCommandActions
                    | PaletteAction::ViewTableOutput
            ))
        .then(|| MenuParent {
            category: self.category,
            query: self.query.clone(),
            selected: self.selected_index,
            scroll: self.scroll_offset,
        })
    }

    pub(crate) fn remember_menu_origin(&mut self, parent: Option<MenuParent>) {
        self.menu_parent = parent;
    }
    pub(crate) fn take_menu_origin(&mut self) -> Option<MenuParent> {
        self.menu_parent.take()
    }

    pub(crate) fn resume_menu_parent(&mut self) -> bool {
        let Some(parent) = self.menu_parent.take() else {
            return false;
        };
        self.set_enabled(true);
        self.category = parent.category;
        self.set_query(parent.query);
        self.selected_index = parent
            .selected
            .min(self.filtered_rows().len().saturating_sub(1));
        self.scroll_offset = parent.scroll.min(self.selected_index);
        true
    }

    /// Swap the palette into font-browsing mode with the given family
    /// list. Clears the query so the full list is visible, keeps the
    /// palette open. Called by the router after the user picks the
    /// `List Fonts` command.
    pub fn enter_fonts_mode(&mut self, fonts: Vec<String>) {
        self.mode = PaletteMode::Fonts(fonts);
        self.query.clear();
        self.selected_index = 0;
        self.scroll_offset = 0;
        self.caret_blink_start = Instant::now();
        self.last_scroll_time = None;
        self.wheel_accumulated_y = 0.0;
    }

    /// Show what changed in place of the commands. Escape and Enter close it.
    pub fn enter_whats_new_mode(&mut self, lines: Vec<NoteLine>) {
        self.enter_fonts_mode(Vec::new());
        self.mode = PaletteMode::WhatsNew(lines);
    }

    pub fn is_whats_new(&self) -> bool {
        matches!(self.mode, PaletteMode::WhatsNew(_))
    }

    pub fn enter_market_mode(&mut self, items: Vec<MarketItem>) {
        self.mode = PaletteMode::Market(items);
        self.query.clear();
        self.selected_index = 0;
        self.scroll_offset = 0;
        self.caret_blink_start = Instant::now();
        self.last_scroll_time = None;
        self.wheel_accumulated_y = 0.0;
    }

    pub fn enter_action_search(
        &mut self,
        items: Vec<QuickActionListItem>,
        query: String,
    ) {
        self.mode = PaletteMode::QuickActions {
            items,
            notice: "Loading Quick Actions…".into(),
            home: HomeState::default(),
        };
        self.query = query;
        self.selected_index = 0;
        self.settled_index = 0;
        self.scroll_offset = 0;
        self.caret_blink_start = Instant::now();
        self.last_scroll_time = None;
        self.wheel_accumulated_y = 0.0;
    }

    pub fn enter_action_page(
        &mut self,
        title: String,
        controls: Vec<automexia_ui_model::quick_actions::QuickActionControl>,
    ) {
        let parent = if self.enabled {
            self.take_menu_origin()
        } else {
            None
        };
        self.set_enabled(true);
        self.remember_menu_origin(parent);
        self.mode = PaletteMode::QuickActionPage { title, controls };
        // The visible-row count is measured while drawing and capped by the row
        // count of the previous mode. A one-row text field would otherwise leave
        // a page that follows it scrolled past its first rows.
        self.visible_results = MAX_VISIBLE_RESULTS;
        self.set_query(String::new());
    }

    /// A page with more to read than fits before its first choice opens at its
    /// first line, with nothing highlighted, not scrolled past what it says.
    fn keep_start_in_view(&mut self) {
        let below_the_fold = self
            .interactive_rows()
            .iter()
            .position(|interactive| *interactive)
            .is_some_and(|first| first >= self.visible_results.max(1));
        if below_the_fold {
            self.selected_index = 0;
            self.scroll_offset = 0;
        }
    }

    pub fn enter_action_text(&mut self, prompt: String, value: String) {
        self.enter_action_form(prompt, value, Vec::new());
    }

    /// A text field with its own rows below it. The value is filled in and
    /// selected, so typing replaces it and Enter keeps it.
    pub fn enter_action_form(
        &mut self,
        prompt: String,
        value: String,
        controls: Vec<automexia_ui_model::quick_actions::QuickActionControl>,
    ) {
        let parent = if self.enabled {
            self.take_menu_origin()
        } else {
            None
        };
        let fills_in = !controls.is_empty() && !value.is_empty();
        self.set_enabled(true);
        self.remember_menu_origin(parent);
        self.mode = PaletteMode::QuickActionText { prompt, controls };
        // See `enter_action_page`: the row count of the last mode must not
        // leave this one scrolled past its first rows.
        self.visible_results = MAX_VISIBLE_RESULTS;
        self.set_query(value);
        self.query_selected = fills_in;
    }

    pub fn is_action_page(&self) -> bool {
        matches!(self.mode, PaletteMode::QuickActionPage { .. })
    }
    pub fn is_action_text(&self) -> bool {
        matches!(self.mode, PaletteMode::QuickActionText { .. })
    }
    pub fn selected_action_control(&self) -> Option<String> {
        self.filtered_rows()
            .get(self.selected_index)
            .and_then(|(_, row)| match row {
                PaletteRow::ActionControl { id, .. } if !id.is_empty() => {
                    Some((*id).to_owned())
                }
                _ => None,
            })
    }

    /// Highlights the saved action with `id`, if the list shows it.
    pub fn focus_action_item(&mut self, id: &str) {
        let index = self.filtered_rows().iter().position(
            |(_, row)| matches!(row, PaletteRow::QuickAction { item } if item.id == id),
        );
        if let Some(index) = index {
            let interactive = self.interactive_rows();
            self.select_row(index, &interactive);
        }
    }

    /// Highlights the control with `id` (or the first actionable control when
    /// `id` is absent or missing) so a freshly drawn page never starts on an
    /// explanatory row, and a toggled control keeps the highlight.
    pub fn focus_action_control(&mut self, id: Option<&str>) {
        let index = {
            let rows = self.filtered_rows();
            let position = |wanted: Option<&str>| {
                rows.iter().position(|(_, row)| match row {
                    PaletteRow::ActionControl { id: row_id, .. } => match wanted {
                        Some(wanted) => *row_id == wanted,
                        None => !row_id.is_empty(),
                    },
                    _ => false,
                })
            };
            id.and_then(|wanted| position(Some(wanted)))
                .map(|index| (index, true))
                .or_else(|| position(None).map(|index| (index, false)))
        };
        let Some((index, asked_for)) = index else {
            return;
        };
        let visible = self.visible_results.max(1);
        if !asked_for && index >= visible {
            self.keep_start_in_view();
            return;
        }
        self.selected_index = index;
        if index < self.scroll_offset {
            self.scroll_offset = index;
        } else if index >= self.scroll_offset + visible {
            self.scroll_offset = index + 1 - visible;
        }
    }

    pub fn update_action_items(
        &mut self,
        items: Vec<QuickActionListItem>,
        notice: String,
    ) {
        let PaletteMode::QuickActions { home, .. } = self.mode else {
            return;
        };
        self.mode = PaletteMode::QuickActions {
            items,
            notice,
            home,
        };
        // The answer to a search starts at its first row, so Enter takes the best
        // match, but never move a person who has already picked another one.
        let picked = self.person_moved();
        self.selected_index = if picked {
            self.selected_index
                .min(self.filtered_rows().len().saturating_sub(1))
        } else {
            0
        };
        self.scroll_offset = self.scroll_offset.min(self.selected_index);
        self.wheel_accumulated_y = 0.0;
        self.settle_after_change(picked);
    }

    /// Whether the highlight is somewhere the palette did not put it itself.
    fn person_moved(&self) -> bool {
        self.selected_index != self.settled_index
    }

    /// Moves the highlight off a heading or a line of guidance, and remembers
    /// where it is unless the person had `picked` a row themselves.
    fn settle_after_change(&mut self, picked: bool) {
        self.settle_selection();
        if !picked {
            self.settled_index = self.selected_index;
        }
    }

    fn is_titled_page(&self) -> bool {
        matches!(
            self.mode,
            PaletteMode::QuickActionPage { .. } | PaletteMode::QuickActionReview(_)
        )
    }

    fn is_quick_action_mode(&self) -> bool {
        matches!(
            self.mode,
            PaletteMode::QuickActions { .. }
                | PaletteMode::QuickActionPage { .. }
                | PaletteMode::QuickActionReview(_)
        )
    }

    /// Says what the Quick Actions list can offer besides its actions. Only the
    /// list takes it; other pages ignore it.
    pub fn set_home_state(&mut self, state: HomeState) {
        if let PaletteMode::QuickActions { home, .. } = &mut self.mode {
            if *home != state {
                *home = state;
                let picked = self.person_moved();
                self.settle_after_change(picked);
            }
        }
    }

    /// Which rows can be chosen, in the order they are listed.
    fn interactive_rows(&self) -> Vec<bool> {
        self.filtered_rows()
            .iter()
            .map(|(_, row)| row.is_interactive())
            .collect()
    }

    /// Selects `index` and scrolls just enough to show it. The text above the
    /// first choice stays in view when there is room for both.
    fn select_row(&mut self, index: usize, interactive: &[bool]) {
        let visible = self.visible_results.max(1);
        self.selected_index = index;
        let first = interactive.iter().position(|interactive| *interactive);
        if first == Some(index) && index < visible {
            self.scroll_offset = 0;
        } else if index < self.scroll_offset {
            self.scroll_offset = index;
        } else if index >= self.scroll_offset + visible {
            self.scroll_offset = index + 1 - visible;
        }
    }

    /// Moves the highlight off a row that does nothing: to the next choice, or
    /// the previous one when nothing follows.
    fn settle_selection(&mut self) {
        let interactive = self.interactive_rows();
        if interactive.get(self.selected_index) == Some(&true) {
            return;
        }
        let start = self.selected_index.min(interactive.len().saturating_sub(1));
        let next = (start..interactive.len())
            .find(|index| interactive[*index])
            .or_else(|| (0..start).rev().find(|index| interactive[*index]));
        if let Some(index) = next {
            self.select_row(index, &interactive);
        }
    }

    pub fn enter_action_placeholder(&mut self, prompt: String) {
        self.mode = PaletteMode::QuickActionPlaceholder { prompt };
        self.query.clear();
        self.selected_index = 0;
        self.scroll_offset = 0;
        self.caret_blink_start = Instant::now();
        self.last_scroll_time = None;
        self.wheel_accumulated_y = 0.0;
    }

    pub fn enter_action_review(&mut self, view: QuickActionReviewView) {
        // The first rows are the exact, non-actionable command, one row per piece.
        // Focus the primary insert/copy operation right below it, and scroll only
        // as far as that needs so the start of the command stays in view.
        self.mode = PaletteMode::QuickActionReview(view);
        self.query.clear();
        self.selected_index = 0;
        self.scroll_offset = 0;
        self.settle_selection();
        self.caret_blink_start = Instant::now();
        self.last_scroll_time = None;
        self.wheel_accumulated_y = 0.0;
    }

    pub fn is_action_search(&self) -> bool {
        matches!(self.mode, PaletteMode::QuickActions { .. })
    }

    pub fn is_action_placeholder(&self) -> bool {
        matches!(self.mode, PaletteMode::QuickActionPlaceholder { .. })
    }

    pub fn is_action_review(&self) -> bool {
        matches!(self.mode, PaletteMode::QuickActionReview(_))
    }

    pub fn set_query(&mut self, query: String) {
        self.shortcut_click = None;
        if query.len() > MAX_PALETTE_QUERY_BYTES || query.chars().any(char::is_control) {
            return;
        }
        self.query = query;
        self.query_selected = false;
        self.selected_index = 0;
        self.scroll_offset = 0;
        self.caret_blink_start = Instant::now();
        // Typing reshapes the list entirely — drop any scrollbar
        // fade state so the next scroll starts with a clean timer.
        self.last_scroll_time = None;
        self.wheel_accumulated_y = 0.0;
        self.settle_after_change(false);
        if matches!(self.mode, PaletteMode::QuickActionPage { .. }) {
            self.keep_start_in_view();
        }
    }

    pub fn action_query_prefix(&self) -> String {
        if self.is_action_text() && self.query_selected {
            String::new()
        } else {
            self.query.clone()
        }
    }
    pub fn select_action_query(&mut self) {
        if self.is_action_text() {
            self.query_selected = true;
        }
    }
    pub fn action_query_selected(&self) -> bool {
        self.is_action_text() && self.query_selected
    }

    /// Reset fractional motion at native gesture boundaries. This never
    /// changes the list position and therefore never wakes the renderer.
    pub fn reset_scroll_gesture(&mut self) {
        self.shortcut_click = None;
        self.wheel_accumulated_y = 0.0;
    }

    /// Apply a mouse-wheel delta measured in rows. Positive values move
    /// toward the top, matching winit and terminal scrollback direction.
    pub fn scroll_line_delta(&mut self, lines_y: f32) -> bool {
        if self.is_editing_shortcut() {
            return false;
        }
        if !lines_y.is_finite() {
            return false;
        }
        self.scroll_pixel_delta(
            (lines_y as f64).clamp(-MAX_WHEEL_ROWS_PER_EVENT, MAX_WHEEL_ROWS_PER_EVENT)
                * RESULT_ITEM_HEIGHT as f64,
        )
    }

    /// Apply smooth trackpad motion measured in logical pixels. Partial rows
    /// accumulate deterministically; reversing direction starts fresh so the
    /// user never has to cancel stale momentum before movement is visible.
    pub fn scroll_pixel_delta(&mut self, pixels_y: f64) -> bool {
        self.shortcut_click = None;
        if self.is_editing_shortcut() {
            return false;
        }
        if !pixels_y.is_finite() || pixels_y == 0.0 {
            return false;
        }
        let max_pixels = MAX_WHEEL_ROWS_PER_EVENT * RESULT_ITEM_HEIGHT as f64;
        let pixels_y = pixels_y.clamp(-max_pixels, max_pixels);
        if self.wheel_accumulated_y != 0.0
            && self.wheel_accumulated_y.signum() != pixels_y.signum()
        {
            self.wheel_accumulated_y = 0.0;
        }
        self.wheel_accumulated_y =
            (self.wheel_accumulated_y + pixels_y).clamp(-max_pixels, max_pixels);

        let rows_toward_top =
            (self.wheel_accumulated_y / RESULT_ITEM_HEIGHT as f64).trunc() as isize;
        if rows_toward_top == 0 {
            return false;
        }
        self.wheel_accumulated_y %= RESULT_ITEM_HEIGHT as f64;
        self.scroll_rows(rows_toward_top.saturating_neg())
    }

    /// Move the visible window by signed rows (`+` toward the end). The
    /// keyboard selection is clamped into the resulting viewport so Enter
    /// can never activate an invisible command.
    fn scroll_rows(&mut self, rows_toward_end: isize) -> bool {
        let total = self.filtered_rows().len();
        let visible = self.visible_results.max(1);
        let max_offset = total.saturating_sub(visible);
        if max_offset == 0 {
            self.scroll_offset = 0;
            self.selected_index = self.selected_index.min(total.saturating_sub(1));
            self.wheel_accumulated_y = 0.0;
            return false;
        }

        let target = (self.scroll_offset as i128 + rows_toward_end as i128)
            .clamp(0, max_offset as i128) as usize;
        if target == self.scroll_offset {
            self.wheel_accumulated_y = 0.0;
            return false;
        }

        self.scroll_offset = target;
        let last_visible = (target + visible - 1).min(total - 1);
        let clamped = self.selected_index.clamp(target, last_visible);
        // Prefer a row that can be chosen among those now in view.
        let interactive = self.interactive_rows();
        let nearest = (target..=last_visible)
            .filter(|index| interactive[*index])
            .min_by_key(|index| index.abs_diff(clamped));
        self.selected_index = nearest.unwrap_or(clamped);
        self.last_scroll_time = Some(Instant::now());
        true
    }

    fn scrollbar_opacity(&self) -> f32 {
        scrollbar::opacity_from_last_scroll(self.last_scroll_time, false)
            .max(PALETTE_SCROLLBAR_IDLE_OPACITY)
    }

    /// Privacy-safe native evidence: positions and counts only, never query or
    /// command text. Available solely in feature-gated GUI test builds.
    #[cfg(feature = "native-gui-test-hooks")]
    pub fn native_test_scroll_state(&self) -> (usize, usize, usize, usize) {
        (
            self.scroll_offset,
            self.selected_index,
            self.visible_results,
            self.filtered_rows().len(),
        )
    }

    /// Opt-in native fixture semantics. Quick Action pages include selected
    /// labels/details (possibly command text); keep this evidence private.
    /// Queries and unrelated font/extension/provider rows are not exported.
    pub fn accessibility_summary(&self) -> Option<String> {
        self.enabled.then(|| {
            if let Some(editor) = &self.shortcut_editor {
                return format!("Edit shortcut dialog; {}; current {}; {}; focus {}; Enter saves; Escape cancels; Tab moves",editor.title,editor.current,editor.error.as_deref().unwrap_or(editor.message),editor.focus);
            }
            let scope = if matches!(self.mode, PaletteMode::Commands) {
                if !self.query.is_empty() { "All commands" }
                else { self.category.map_or("Command categories", Category::title) }
            } else { match &self.mode {
                PaletteMode::QuickActionPage { title, .. } => title.as_str(),
                PaletteMode::QuickActionText { prompt, .. } => prompt.as_str(),
                PaletteMode::QuickActions { .. } => "Quick Actions",
                PaletteMode::QuickActionReview(_) => "Review Quick Action",
                PaletteMode::QuickActionPlaceholder { prompt } => prompt.as_str(),
                PaletteMode::WhatsNew(_) => "What's new",
                _ => "Items",
            } };
            let count = self.filtered_rows().len();
            let selected = if matches!(self.mode, PaletteMode::Commands | PaletteMode::QuickActions { .. } | PaletteMode::QuickActionPage { .. } | PaletteMode::QuickActionText { .. } | PaletteMode::WhatsNew(_)) {
                self.filtered_rows().get(self.selected_index).filter(|(_, row)| row.is_interactive()).map(|(_, row)| format!("{}; {}", row.title(), row.shortcut())).unwrap_or_default()
            } else { String::new() };
            // An action page's status line, such as a workflow's progress.
            let status = match &self.mode {
                PaletteMode::QuickActionPage { controls, .. } => controls
                    .iter()
                    .find(|control| !control.is_interactive())
                    .map(|control| format!("status {}; ", control.label))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            format!("{scope}; {count} results; selected {}; {selected}; {status}query focused; Enter opens; Alt+Left or empty-query Backspace back; Escape back or closes root", if count == 0 { 0 } else { self.selected_index.min(count - 1) + 1 })
        })
    }

    pub(crate) fn accessibility_surface(
        &self,
        dimensions: (f32, f32, f32),
    ) -> automexia_ui_model::accessibility::Surface {
        use accesskit::{Node, Rect, Role};
        use automexia_ui_model::accessibility::{
            physical_bounds, sanitize_accessible_text, Surface,
        };
        let (width, height, scale) = dimensions;
        let viewport = Rect::new(0.0, 0.0, width as f64, height as f64);
        let rows = self.filtered_rows();
        let (x, y, w, h, count) =
            self.palette_rect_for_count(width, height, scale, rows.len());
        let mut surface = Surface::dialog(
            u64::MAX - 7,
            "Command palette",
            physical_bounds([x, y, w, h], scale, viewport).unwrap_or(viewport),
        );
        if self.shortcut_editor.is_some() {
            let mut node = Node::new(Role::Label);
            node.set_label(sanitize_accessible_text(
                &self.accessibility_summary().unwrap_or_default(),
            ));
            surface.push(1, node, true);
            return surface;
        }
        let mut input = Node::new(Role::SearchInput);
        let (label, description) = if self.is_whats_new() {
            (
                "Search what's new",
                "Type to search. Arrows scroll; Enter or Escape closes.",
            )
        } else {
            (
                "Search commands",
                "Type to search. Arrows choose; Enter opens; Escape goes back.",
            )
        };
        input.set_label(label);
        input.set_value(sanitize_accessible_text(&self.query));
        input.set_description(description);
        if let Some(bounds) = physical_bounds(
            [
                x + PALETTE_PADDING,
                y + PALETTE_PADDING,
                w - 2.0 * PALETTE_PADDING,
                INPUT_HEIGHT,
            ],
            scale,
            viewport,
        ) {
            input.set_bounds(bounds);
        }
        surface.push(1, input, rows.is_empty());
        let start = bounded_scroll_offset(rows.len(), count, self.scroll_offset);
        let results_y =
            y + PALETTE_PADDING + INPUT_HEIGHT + SEPARATOR_HEIGHT + RESULTS_MARGIN_TOP;
        for (display, (_, row)) in rows.iter().skip(start).take(count).enumerate() {
            let index = start + display;
            let Some(bounds) = physical_bounds(
                [
                    x + PALETTE_PADDING,
                    results_y + display as f32 * RESULT_ITEM_HEIGHT,
                    w - 2.0 * PALETTE_PADDING,
                    RESULT_ITEM_HEIGHT - 2.0,
                ],
                scale,
                viewport,
            ) else {
                continue;
            };
            let mut node = Node::new(match row.look() {
                RowLook::Heading => Role::Heading,
                RowLook::Text | RowLook::Code => Role::Label,
                _ => Role::ListBoxOption,
            });
            if let Some(identity) = row.identity() {
                node.set_author_id(identity);
            }
            node.set_label(sanitize_accessible_text(row.title()));
            node.set_description(sanitize_accessible_text(row.shortcut()));
            node.set_bounds(bounds);
            let selected = index == self.selected_index && row.is_interactive();
            if row.is_interactive() {
                node.set_selected(selected);
            }
            surface.push(100 + index as u64, node, selected);
        }
        surface
    }

    /// Moves to the choice above. Text between choices is passed over, but a
    /// long block of it, such as a command, is scrolled through a row at a time
    /// so all of it can be read; nothing is highlighted on the way.
    pub fn move_selection_up(&mut self) {
        self.shortcut_click = None;
        self.wheel_accumulated_y = 0.0;
        let interactive = self.interactive_rows();
        let visible = self.visible_results.max(1);
        let before = self.scroll_offset;
        let above = self.selected_index.min(interactive.len());
        match (0..above).rev().find(|index| interactive[*index]) {
            Some(index) if index + 1 >= before => self.select_row(index, &interactive),
            _ if before > 0 => {
                self.scroll_offset = before - 1;
                self.selected_index = self
                    .selected_index
                    .clamp(self.scroll_offset, self.scroll_offset + visible - 1);
                if interactive.get(self.selected_index) != Some(&true) {
                    self.selected_index = self.scroll_offset;
                }
            }
            Some(index) => self.select_row(index, &interactive),
            None => {}
        }
        if self.scroll_offset != before {
            self.last_scroll_time = Some(Instant::now());
        }
    }

    /// The counterpart of [`Self::move_selection_up`].
    pub fn move_selection_down(&mut self) {
        self.shortcut_click = None;
        self.wheel_accumulated_y = 0.0;
        let interactive = self.interactive_rows();
        let visible = self.visible_results.max(1);
        let before = self.scroll_offset;
        let below = self.selected_index + 1..interactive.len();
        match below.clone().find(|index| interactive[*index]) {
            Some(index) if index <= before + visible => {
                self.select_row(index, &interactive)
            }
            _ if before + visible < interactive.len() => {
                self.scroll_offset = before + 1;
                self.selected_index = self
                    .selected_index
                    .clamp(self.scroll_offset, self.scroll_offset + visible - 1);
                if interactive.get(self.selected_index) != Some(&true) {
                    self.selected_index = self.scroll_offset + visible - 1;
                }
            }
            Some(index) => self.select_row(index, &interactive),
            None => {}
        }
        if self.scroll_offset != before {
            self.last_scroll_time = Some(Instant::now());
        }
    }

    pub fn get_selected_action(&self) -> Option<PaletteAction> {
        if self.is_editing_shortcut() {
            return None;
        }
        self.filtered_rows()
            .get(self.selected_index)
            .and_then(|(_, row)| row.action())
    }

    /// Navigate without producing an executable action. Both pointer and key
    /// activation call this before inspecting the selected command.
    pub fn activate_navigation(&mut self) -> bool {
        if self.is_editing_shortcut() {
            return true;
        }
        let target =
            self.filtered_rows()
                .get(self.selected_index)
                .and_then(|(_, row)| {
                    if let PaletteRow::Navigation(category) = row {
                        Some(*category)
                    } else {
                        None
                    }
                });
        match target {
            Some(Some(category)) => {
                self.category = Some(category);
                self.set_query(String::new());
                self.selected_index = 1; // First command; Back remains one Up away.
                true
            }
            Some(None) => self.go_back(),
            None => false,
        }
    }

    pub fn go_back(&mut self) -> bool {
        let child_action = match self.mode {
            PaletteMode::LastCommandActions { .. } => {
                Some(PaletteAction::LastCommandActions)
            }
            PaletteMode::Fonts(_) => Some(PaletteAction::ListFonts),
            PaletteMode::Market(_) => Some(PaletteAction::OpenMarket),
            _ => None,
        };
        if let Some(action) = child_action {
            if self.resume_menu_parent() {
                return true;
            }
            self.mode = PaletteMode::Commands;
            self.category = Some(Category::for_action(action));
            self.set_query(String::new());
            self.selected_index = self
                .filtered_rows()
                .iter()
                .position(|(_, row)| row.action() == Some(action))
                .unwrap_or(0);
            return true;
        }
        if !matches!(
            self.mode,
            PaletteMode::Commands | PaletteMode::Fonts(_) | PaletteMode::Market(_)
        ) {
            return false;
        }
        if self.category.is_none() && matches!(self.mode, PaletteMode::Commands) {
            return false;
        }
        let parent = self.category.unwrap_or(Category::Tools);
        self.mode = PaletteMode::Commands;
        self.category = None;
        self.set_query(String::new());
        self.selected_index = Category::ALL
            .iter()
            .position(|category| *category == parent)
            .unwrap_or(0);
        true
    }

    fn can_go_back(&self) -> bool {
        self.enabled
            && match self.mode {
                PaletteMode::Commands => self.category.is_some(),
                PaletteMode::WhatsNew(_) => false,
                _ => true,
            }
    }

    /// Fixed header geometry shared by drawing and pointer activation. The
    /// compact variant retains the arrow when a narrow viewport cannot fit text.
    fn back_button_rect(&self, dimensions: (f32, f32, f32)) -> Option<[f32; 4]> {
        if !self.can_go_back() {
            return None;
        }
        let (x, y, width, _, _) =
            self.palette_rect_for_count(dimensions.0, dimensions.1, dimensions.2, 1);
        Some([
            x + PALETTE_PADDING + 8.0,
            y + PALETTE_PADDING + 9.0,
            if width >= 360.0 { 76.0 } else { 28.0 },
            28.0,
        ])
    }

    pub fn back_click_hit(&self, x: f32, y: f32, dimensions: (f32, f32, f32)) -> bool {
        let Some([left, top, width, height]) = self.back_button_rect(dimensions) else {
            return false;
        };
        x >= left && x < left + width && y >= top && y < top + height
    }

    /// Modal navigation is pure UI state: it cannot access a session or PTY.
    pub fn handle_navigation_key(
        &mut self,
        key: &rio_window::keyboard::Key,
        modifiers: rio_window::keyboard::ModifiersState,
        repeat: bool,
    ) -> bool {
        use rio_window::keyboard::{Key, ModifiersState, NamedKey};
        if self.is_editing_shortcut() {
            return self.edit_shortcut_key(key, modifiers, repeat);
        }
        if crate::bindings::menu_back_shortcut(
            key,
            modifiers,
            self.query.is_empty()
                && !self.is_action_text()
                && !self.is_action_placeholder(),
        ) {
            if self.is_composing() {
                return true;
            }
            if self.is_action_search()
                || self.is_action_page()
                || self.is_action_text()
                || self.is_action_placeholder()
                || self.is_action_review()
            {
                // The Screen workflow owner must cancel drafts/reviews first.
                return false;
            }
            if !repeat && !self.go_back() {
                self.set_enabled(false);
            }
            return true;
        }
        if *key == Key::Named(NamedKey::F2) && modifiers.is_empty() {
            if !repeat {
                self.begin_shortcut_edit();
            }
            return true;
        }
        // A held Enter is consumed across category changes, never turned into
        // activation of the newly selected first command.
        if repeat && *key == Key::Named(NamedKey::Enter) {
            return true;
        }
        match key {
            Key::Named(NamedKey::Enter) if modifiers.is_empty() => {
                self.activate_navigation()
            }
            Key::Named(NamedKey::ArrowRight) if modifiers.is_empty() => {
                if matches!(
                    self.filtered_rows().get(self.selected_index),
                    Some((_, PaletteRow::Navigation(Some(_))))
                ) {
                    self.activate_navigation()
                } else {
                    false
                }
            }
            Key::Named(NamedKey::Tab) if modifiers == ModifiersState::SHIFT => {
                self.move_selection_up();
                true
            }
            Key::Named(
                NamedKey::Home | NamedKey::End | NamedKey::PageUp | NamedKey::PageDown,
            ) if modifiers.is_empty() => {
                let total = self.filtered_rows().len();
                self.selected_index = match key {
                    Key::Named(NamedKey::Home) => 0,
                    Key::Named(NamedKey::End) => total.saturating_sub(1),
                    Key::Named(NamedKey::PageUp) => self
                        .selected_index
                        .saturating_sub(self.visible_results.max(1)),
                    _ => self
                        .selected_index
                        .saturating_add(self.visible_results.max(1))
                        .min(total.saturating_sub(1)),
                };
                self.wheel_accumulated_y = 0.0;
                self.scroll_offset = self.scroll_offset.min(self.selected_index);
                if self.selected_index >= self.scroll_offset + self.visible_results.max(1)
                {
                    self.scroll_offset =
                        self.selected_index + 1 - self.visible_results.max(1);
                }
                self.settle_selection();
                self.last_scroll_time = Some(Instant::now());
                true
            }
            _ => false,
        }
    }

    /// Selected family name if (and only if) the palette is in fonts
    /// mode and the selection points at a valid row. Owned `String`
    /// so the caller can mutate the palette state (`set_enabled`) in
    /// the same statement without fighting the borrow checker.
    pub fn get_selected_font(&self) -> Option<String> {
        self.filtered_rows()
            .get(self.selected_index)
            .and_then(|(_, row)| match row {
                PaletteRow::Font { family } => Some((*family).to_owned()),
                PaletteRow::ActionControl { .. } => None,
                PaletteRow::Navigation(_) => None,
                PaletteRow::Command { .. }
                | PaletteRow::Note { .. }
                | PaletteRow::Market { .. }
                | PaletteRow::QuickAction { .. }
                | PaletteRow::QuickActionNotice { .. }
                | PaletteRow::PlaceholderContinue(_)
                | PaletteRow::ReviewCommand { .. }
                | PaletteRow::ReviewInsert { .. }
                | PaletteRow::LastCommand(_)
                | PaletteRow::ReviewCopy { .. }
                | PaletteRow::ReviewManage => None,
            })
    }

    pub fn get_selected_market_id(&self) -> Option<String> {
        self.filtered_rows()
            .get(self.selected_index)
            .and_then(|(_, row)| match row {
                PaletteRow::Market { id, .. } => Some((*id).to_owned()),
                PaletteRow::ActionControl { .. } => None,
                PaletteRow::Navigation(_) => None,
                PaletteRow::Command { .. }
                | PaletteRow::Font { .. }
                | PaletteRow::Note { .. }
                | PaletteRow::QuickAction { .. }
                | PaletteRow::QuickActionNotice { .. }
                | PaletteRow::PlaceholderContinue(_)
                | PaletteRow::ReviewCommand { .. }
                | PaletteRow::ReviewInsert { .. }
                | PaletteRow::LastCommand(_)
                | PaletteRow::ReviewCopy { .. }
                | PaletteRow::ReviewManage => None,
            })
    }

    pub fn get_selected_action_item_id(&self) -> Option<String> {
        self.filtered_rows()
            .get(self.selected_index)
            .and_then(|(_, row)| match row {
                PaletteRow::QuickAction { item } => Some(item.id.clone()),
                _ => None,
            })
    }

    pub fn get_review_choice(&self) -> Option<QuickActionReviewChoice> {
        self.filtered_rows()
            .get(self.selected_index)
            .and_then(|(_, row)| match row {
                PaletteRow::ReviewInsert { .. } => Some(QuickActionReviewChoice::Insert),
                PaletteRow::ReviewCopy { .. } => Some(QuickActionReviewChoice::Copy),
                _ => None,
            })
    }

    /// The action under review, when the highlighted row asks to manage it.
    pub fn get_review_manage(&self) -> Option<String> {
        let rows = self.filtered_rows();
        let PaletteMode::QuickActionReview(view) = &self.mode else {
            return None;
        };
        matches!(
            rows.get(self.selected_index),
            Some((_, PaletteRow::ReviewManage))
        )
        .then(|| view.action_id.clone())
    }

    /// Filtered list of rows for the current mode. Both modes share
    /// the same fuzzy-score + sort pipeline so typing behaves
    /// identically in either view.
    fn filtered_rows(&self) -> Vec<(i32, PaletteRow<'_>)> {
        let query = self.query.to_lowercase();
        let score = |target: &str| fuzzy_score_lowered(&query, target);
        let mut results: Vec<(i32, PaletteRow<'_>)> = match &self.mode {
            PaletteMode::QuickActionPage { controls, .. } => controls
                .iter()
                .filter(|control| {
                    // While searching, only choices are listed; section labels
                    // and explanations would only get in the way.
                    query.is_empty() || control.is_interactive()
                })
                .filter_map(|control| {
                    Some((
                        score(&control.label)?,
                        PaletteRow::ActionControl {
                            id: &control.id,
                            title: &control.label,
                            detail: &control.detail,
                            style: control.style,
                        },
                    ))
                })
                .collect(),
            PaletteMode::QuickActionText { controls, .. } if controls.is_empty() => {
                vec![(1, PaletteRow::PlaceholderContinue("Use this value"))]
            }
            PaletteMode::QuickActionText { controls, .. } => controls
                .iter()
                .map(|control| {
                    (
                        1,
                        PaletteRow::ActionControl {
                            id: &control.id,
                            title: &control.label,
                            detail: &control.detail,
                            style: control.style,
                        },
                    )
                })
                .collect(),
            PaletteMode::Commands => {
                if self.query.is_empty() && self.category.is_none() {
                    return Category::ALL
                        .into_iter()
                        .map(|category| (0, PaletteRow::Navigation(Some(category))))
                        .collect();
                }
                let has_adaptive = self.has_adaptive_theme;
                let updates = self.offers_updates;
                let administrator = self.offers_administrator;
                let default_terminal = self.offers_default_terminal;
                COMMANDS
                    .iter()
                    .filter(|cmd| {
                        if self.query.is_empty()
                            && self.category.is_some_and(|category| {
                                Category::for_action(cmd.action) != category
                            })
                        {
                            return false;
                        }
                        if cmd.action == PaletteAction::ToggleAppearanceTheme {
                            return has_adaptive;
                        }
                        if cmd.action == PaletteAction::CheckForUpdates {
                            return updates;
                        }
                        if cmd.action == PaletteAction::OpenAsAdministrator {
                            return administrator;
                        }
                        if matches!(
                            cmd.action,
                            PaletteAction::SetDefaultTerminal
                                | PaletteAction::RestoreDefaultTerminal
                        ) {
                            return default_terminal;
                        }
                        true
                    })
                    .filter_map(|cmd| {
                        let score = score(cmd.title).or_else(|| {
                            score(Category::for_action(cmd.action).title())
                                .map(|score| score - 100)
                        })?;
                        Some((
                            score,
                            PaletteRow::Command {
                                title: cmd.title,
                                shortcut: self.command_shortcut(cmd),
                                action: cmd.action,
                            },
                        ))
                    })
                    .collect()
            }
            PaletteMode::Fonts(fonts) => fonts
                .iter()
                .filter_map(|family| {
                    let score = score(family)?;
                    Some((score, PaletteRow::Font { family }))
                })
                .collect(),
            PaletteMode::WhatsNew(lines) => lines
                .iter()
                .filter_map(|line| {
                    // A search keeps the lines in the order they are read.
                    score(&line.text)?;
                    Some((
                        0,
                        PaletteRow::Note {
                            text: &line.text,
                            heading: line.heading,
                        },
                    ))
                })
                .collect(),
            PaletteMode::Market(items) => items
                .iter()
                .filter_map(|item| {
                    let score = [
                        item.name.as_str(),
                        item.id.as_str(),
                        item.description.as_str(),
                    ]
                    .into_iter()
                    .filter_map(score)
                    .max()?;
                    Some((
                        score,
                        PaletteRow::Market {
                            id: &item.id,
                            name: &item.name,
                            installed: item.installed,
                        },
                    ))
                })
                .collect(),
            PaletteMode::LastCommandActions { target, notice } => {
                let mut rows = Vec::new();
                if query.is_empty() || target.is_none() {
                    rows.push((
                        i32::MAX,
                        PaletteRow::QuickActionNotice { message: notice },
                    ));
                }
                if target.is_some() {
                    rows.extend(LastCommandAction::ALL.into_iter().filter_map(
                        |action| {
                            Some((
                                score(action.label())?,
                                PaletteRow::LastCommand(action),
                            ))
                        },
                    ));
                }
                rows
            }
            PaletteMode::QuickActions {
                items,
                notice,
                home,
            } => {
                let searching = !query.is_empty();
                let heading = |title: &'static str| {
                    (
                        0,
                        PaletteRow::ActionControl {
                            id: "",
                            title,
                            detail: "",
                            style: RowStyle::Heading,
                        },
                    )
                };
                let mut rows: Vec<(i32, PaletteRow<'_>)> = if items.is_empty() {
                    // A notice may carry several short lines (first-run guidance);
                    // each becomes its own single-line, non-actionable row, in order.
                    let lines: Vec<&str> = notice
                        .lines()
                        .filter(|line| !line.trim().is_empty())
                        .collect();
                    if lines.is_empty() {
                        vec![(1, PaletteRow::QuickActionNotice { message: notice })]
                    } else {
                        let total = lines.len();
                        lines
                            .into_iter()
                            .enumerate()
                            .map(|(index, message)| {
                                (
                                    i32::try_from(total - index).unwrap_or(1),
                                    PaletteRow::QuickActionNotice { message },
                                )
                            })
                            .collect()
                    }
                } else {
                    let mut rows = Vec::with_capacity(items.len() + 2);
                    // The list has the pinned ones first. A search mixes them, by
                    // how well they match.
                    let pinned = items.iter().take_while(|item| item.pinned).count();
                    for (index, item) in items.iter().enumerate() {
                        if !searching && index == 0 && pinned > 0 {
                            rows.push(heading("Pinned"));
                        }
                        if !searching && index == pinned {
                            rows.push(heading("Your actions"));
                        }
                        rows.push((
                            i32::try_from(items.len().saturating_sub(index))
                                .unwrap_or(i32::MAX),
                            PaletteRow::QuickAction { item },
                        ));
                    }
                    rows
                };
                let save_keys = self.palette_shortcut(PaletteAction::SaveLastCommand);
                let matching: Vec<(i32, PaletteRow<'_>)> =
                    home_controls(*home, searching, save_keys)
                        .filter(|(_, title, _)| has_every_word(title, &query))
                        .map(|(id, title, detail)| {
                            (
                                0,
                                PaletteRow::ActionControl {
                                    id,
                                    title,
                                    detail,
                                    style: RowStyle::Button,
                                },
                            )
                        })
                        .collect();
                if searching && !matching.is_empty() {
                    rows.retain(|(_, row)| {
                        !matches!(row, PaletteRow::QuickActionNotice { .. })
                    });
                }
                if !searching {
                    rows.push(heading(if items.is_empty() {
                        "Start here"
                    } else {
                        "More"
                    }));
                }
                rows.extend(matching);
                if searching {
                    // Something new to keep: what was typed is already the command.
                    rows.push((
                        0,
                        PaletteRow::ActionControl {
                            id: automexia_ui_model::quick_save::SAVE_SEARCH_CONTROL_ID,
                            title: "Save this as a Quick Action",
                            detail: self.query.trim(),
                            style: RowStyle::Button,
                        },
                    ));
                }
                rows
            }
            PaletteMode::QuickActionPlaceholder { .. } => {
                vec![(1, PaletteRow::PlaceholderContinue("Use this value"))]
            }
            PaletteMode::QuickActionReview(view) => {
                if !view.copy_allowed {
                    // The reason an action cannot be used is an explanation, not a
                    // command: every line is shown, one per row, so none is elided.
                    let total = view.command_lines.len() + 1;
                    let mut rows: Vec<(i32, PaletteRow<'_>)> = view
                        .command_lines
                        .iter()
                        .enumerate()
                        .map(|(index, line)| {
                            (
                                i32::try_from(total - index).unwrap_or(1),
                                PaletteRow::QuickActionNotice { message: line },
                            )
                        })
                        .collect();
                    if view.manageable {
                        rows.push((0, PaletteRow::ReviewManage));
                    }
                    return rows;
                }
                // The whole exact command is shown, one row per piece, so a person
                // never approves text they could not read to its end.
                let shared = review_context_shares_first_row(view);
                let lead = usize::from(!shared);
                let total = view.command_lines.len() + lead;
                let mut rows: Vec<_> = Vec::new();
                if !shared {
                    // The label would cut the first piece of a long command, so it
                    // gets its own row and every piece keeps the full row width.
                    rows.push((
                        i32::try_from(total + 3).unwrap_or(4),
                        PaletteRow::ReviewCommand {
                            command: &view.command_context_label,
                            context: "",
                        },
                    ));
                }
                rows.extend(view.command_lines.iter().enumerate().map(
                    |(index, line)| {
                        (
                            i32::try_from(total + 3 - index - lead).unwrap_or(4),
                            PaletteRow::ReviewCommand {
                                command: line,
                                context: if index == 0 && shared {
                                    &view.command_context_label
                                } else {
                                    ""
                                },
                            },
                        )
                    },
                ));
                rows.push((
                    3,
                    PaletteRow::QuickActionNotice {
                        message: view.guidance(),
                    },
                ));
                if view.primary_label == "Copy command" {
                    rows.push((
                        2,
                        PaletteRow::ReviewCopy {
                            risk: view.risk,
                            primary: true,
                        },
                    ));
                } else {
                    rows.push((
                        2,
                        PaletteRow::ReviewInsert {
                            label: view.primary_label,
                            risk: view.risk,
                        },
                    ));
                    rows.push((
                        1,
                        PaletteRow::ReviewCopy {
                            risk: view.risk,
                            primary: false,
                        },
                    ));
                }
                if view.manageable {
                    rows.push((0, PaletteRow::ReviewManage));
                }
                rows
            }
        };

        if !query.is_empty() {
            results.sort_by_key(|r| std::cmp::Reverse(r.0));
        }
        if self.category.is_some()
            && self.query.is_empty()
            && matches!(self.mode, PaletteMode::Commands)
        {
            results.insert(0, (i32::MAX, PaletteRow::Navigation(None)));
        }
        results
    }

    /// Returns the palette geometry for drawing and hit-testing. Width and row
    /// count contract before either edge can leave the live viewport.
    #[cfg(test)]
    fn palette_rect(
        &self,
        window_width: f32,
        window_height: f32,
        scale_factor: f32,
    ) -> (f32, f32, f32, f32, usize) {
        self.palette_rect_for_count(
            window_width,
            window_height,
            scale_factor,
            self.filtered_rows().len(),
        )
    }

    fn palette_rect_for_count(
        &self,
        window_width: f32,
        window_height: f32,
        scale_factor: f32,
        count: usize,
    ) -> (f32, f32, f32, f32, usize) {
        let viewport = Viewport::from_physical(window_width, window_height, scale_factor);
        let pw = viewport.fitted_surface(PALETTE_WIDTH, 8.0);
        let px = ((viewport.width - pw) / 2.0).max(0.0);
        let py = PALETTE_MARGIN_TOP.min((viewport.height * 0.12).max(8.0));
        let fixed_height = PALETTE_PADDING * 2.0
            + INPUT_HEIGHT
            + SEPARATOR_HEIGHT
            + RESULTS_MARGIN_TOP
            + 36.0;
        let available_height = (viewport.height - py - 8.0).max(0.0);
        let visible_results = (((available_height - fixed_height) / RESULT_ITEM_HEIGHT)
            .floor() as usize)
            .clamp(1, MAX_VISIBLE_RESULTS)
            .min(count.max(1));
        let h = PALETTE_PADDING
            + INPUT_HEIGHT
            + SEPARATOR_HEIGHT
            + RESULTS_MARGIN_TOP
            + RESULT_ITEM_HEIGHT * visible_results as f32
            + PALETTE_PADDING
            + 36.0;
        (px, py, pw, h, visible_results)
    }

    /// Hit-test a mouse click. Returns Some(index) if a result row was clicked,
    /// or None if clicked outside the palette or on the input area.
    /// Returns Err(()) if clicked outside the palette entirely (should close).
    pub fn hit_test(
        &self,
        mouse_x: f32,
        mouse_y: f32,
        window_width: f32,
        window_height: f32,
        scale_factor: f32,
    ) -> Result<Option<usize>, ()> {
        let rows = self.filtered_rows();
        let filtered_count = rows.len();
        let (px, py, pw, ph, visible_results) = self.palette_rect_for_count(
            window_width,
            window_height,
            scale_factor,
            filtered_count,
        );

        // Outside palette bounds
        if mouse_x < px || mouse_x > px + pw || mouse_y < py || mouse_y > py + ph {
            return Err(()); // Close palette
        }

        // Results area starts after input + separator
        let results_y =
            py + PALETTE_PADDING + INPUT_HEIGHT + SEPARATOR_HEIGHT + RESULTS_MARGIN_TOP;
        if mouse_y < results_y {
            return Ok(None); // Clicked on input area
        }

        let relative_y = mouse_y - results_y;
        let row = (relative_y / RESULT_ITEM_HEIGHT) as usize;
        if row >= visible_results {
            return Ok(None);
        }
        let actual_index =
            bounded_scroll_offset(filtered_count, visible_results, self.scroll_offset)
                + row;

        // A heading or a line of text is not a choice.
        if rows
            .get(actual_index)
            .is_some_and(|(_, row)| row.is_interactive())
        {
            Ok(Some(actual_index))
        } else {
            Ok(None)
        }
    }

    /// Whether the pointer is over the `›` at the end of a row of the action
    /// list. It opens the action's page, while the rest of the row uses it.
    pub fn details_mark_hit(&self, mouse_x: f32, dimensions: (f32, f32, f32)) -> bool {
        let (width, height, scale) = dimensions;
        let count = self.filtered_rows().len();
        let (x, _, palette_width, _, _) =
            self.palette_rect_for_count(width, height, scale, count);
        let right = x + palette_width - PALETTE_PADDING;
        self.is_action_search() && (right - DETAILS_MARK_WIDTH..=right).contains(&mouse_x)
    }

    /// Whether the pointer is over something that can be clicked, so it can be
    /// shown as a hand.
    pub fn is_pointer_target(
        &self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
    ) -> bool {
        if self.is_editing_shortcut() {
            return false;
        }
        // Leave early as hovering does: pointer movement over the terminal must
        // not score the whole command list.
        let (px, py, width, height, _) = self.palette_rect_for_count(
            dimensions.0,
            dimensions.1,
            dimensions.2,
            MAX_VISIBLE_RESULTS,
        );
        if mouse_x < px || mouse_x > px + width || mouse_y < py || mouse_y > py + height {
            return false;
        }
        // The lines of "What's new" are only for reading.
        self.back_click_hit(mouse_x, mouse_y, dimensions)
            || self.esc_click_hit(mouse_x, mouse_y, dimensions)
            || (!self.is_whats_new()
                && matches!(
                    self.hit_test(
                        mouse_x,
                        mouse_y,
                        dimensions.0,
                        dimensions.1,
                        dimensions.2
                    ),
                    Ok(Some(_))
                ))
    }

    /// The `ESC` badge in the header does what the key does.
    pub fn esc_click_hit(&self, x: f32, y: f32, dimensions: (f32, f32, f32)) -> bool {
        if !self.enabled || self.is_editing_shortcut() {
            return false;
        }
        let (px, py, width, _, _) =
            self.palette_rect_for_count(dimensions.0, dimensions.1, dimensions.2, 1);
        let left = px + width - PALETTE_PADDING - ESC_BADGE_WIDTH - 10.0;
        let top = py + PALETTE_PADDING + 11.0;
        x >= left && x < left + ESC_BADGE_WIDTH && y >= top && y < top + 25.0
    }

    /// Update selection based on mouse position. Returns true if selection changed.
    pub fn hover(
        &mut self,
        mouse_x: f32,
        mouse_y: f32,
        window_width: f32,
        window_height: f32,
        scale_factor: f32,
    ) -> bool {
        if self.is_editing_shortcut() {
            return false;
        }
        // The panel with the most visible rows bounds every real panel, so a
        // pointer outside it cannot select a row. Skip scoring the whole command
        // list for pointer movement over the terminal.
        let (px, py, pw, ph, _) = self.palette_rect_for_count(
            window_width,
            window_height,
            scale_factor,
            MAX_VISIBLE_RESULTS,
        );
        if mouse_x < px || mouse_x > px + pw || mouse_y < py || mouse_y > py + ph {
            return false;
        }
        if let Ok(Some(index)) =
            self.hit_test(mouse_x, mouse_y, window_width, window_height, scale_factor)
        {
            if self.selected_index != index {
                self.selected_index = index;
                return true;
            }
        }
        false
    }

    pub(crate) fn render(
        &mut self,
        sugarloaf: &mut Sugarloaf,
        dimensions: (f32, f32, f32),
        theme: &UiTheme,
    ) {
        if !self.enabled {
            // Immediate mode: not drawing == not visible.
            return;
        }

        if self.is_editing_shortcut() {
            self.render_shortcut_editor(sugarloaf, dimensions, theme);
            return;
        }

        sugarloaf.begin_modal_layer();

        let (window_width, window_height, scale_factor) = dimensions;

        let filtered = self.filtered_rows();
        let (palette_x, palette_y, palette_width, palette_height, visible_results) = self
            .palette_rect_for_count(
                window_width,
                window_height,
                scale_factor,
                filtered.len(),
            );
        let scroll_offset = if self.selected_index < self.scroll_offset {
            self.selected_index
        } else if self.selected_index >= self.scroll_offset + visible_results {
            self.selected_index + 1 - visible_results
        } else {
            self.scroll_offset
        };

        // Quiet card edges separate the overlay; cyan belongs to input/selection.
        sugarloaf.rounded_rect(
            None,
            palette_x - 8.0,
            palette_y + 5.0,
            palette_width + 16.0,
            palette_height + 12.0,
            theme.modal_shadow(),
            DEPTH_BG,
            PALETTE_CORNER_RADIUS + 7.0,
            ORDER,
        );
        stroke_rounded_rect(
            sugarloaf,
            palette_x,
            palette_y,
            palette_width,
            palette_height,
            1.0,
            PALETTE_CORNER_RADIUS,
            theme.border,
            theme.background,
            DEPTH_BG + 0.01,
            ORDER,
        );

        let input_x = palette_x + PALETTE_PADDING;
        let input_y = palette_y + PALETTE_PADDING;
        let input_width = palette_width - PALETTE_PADDING * 2.0;

        stroke_rounded_rect(
            sugarloaf,
            input_x,
            input_y,
            input_width,
            INPUT_HEIGHT - 4.0,
            1.0,
            CONTROL_RADIUS,
            // A page with a title is not a search box, so it does not look
            // like one. Typing in it turns it into one.
            if self.is_titled_page() && self.query.is_empty() {
                theme.border
            } else {
                theme.accent
            },
            theme.surface,
            DEPTH_ELEMENT,
            ORDER,
        );
        let input_icon_well =
            if let Some([x, y, width, height]) = self.back_button_rect(dimensions) {
                stroke_rounded_rect(
                    sugarloaf,
                    x,
                    y,
                    width,
                    height,
                    1.0,
                    KEYCAP_RADIUS,
                    theme.border,
                    theme.surface,
                    DEPTH_ELEMENT + 0.02,
                    ORDER,
                );
                draw_command_icon(
                    sugarloaf,
                    CommandIcon::Back,
                    x + 4.0,
                    y + 4.0,
                    theme.accent,
                    theme.surface,
                );
                if width > 28.0 {
                    let opts = DrawOpts {
                        font_size: SHORTCUT_FONT_SIZE,
                        color: color_u8(theme.text),
                        ..DrawOpts::default()
                    };
                    sugarloaf.text_mut().draw(x + 30.0, y + 7.0, "Back", &opts);
                }
                width + 8.0
            } else {
                draw_command_icon(
                    sugarloaf,
                    CommandIcon::Search,
                    input_x + 13.0,
                    input_y + 11.0,
                    theme.accent,
                    theme.surface,
                );
                INPUT_ICON_WELL
            };

        let esc_x = input_x + input_width - ESC_BADGE_WIDTH - 10.0;
        stroke_rounded_rect(
            sugarloaf,
            esc_x,
            input_y + 11.0,
            ESC_BADGE_WIDTH,
            25.0,
            1.0,
            KEYCAP_RADIUS,
            theme.border,
            theme.surface,
            DEPTH_ELEMENT + 0.01,
            ORDER,
        );
        let esc_opts = DrawOpts {
            font_size: SHORTCUT_FONT_SIZE,
            color: color_u8(theme.muted_text),
            ..DrawOpts::default()
        };
        sugarloaf
            .text_mut()
            .draw(esc_x + 9.0, input_y + 18.0, "ESC", &esc_opts);

        let placeholder = match self.mode {
            PaletteMode::QuickActionPage { ref title, .. } => title,
            PaletteMode::QuickActionText { ref prompt, .. } => prompt,
            PaletteMode::Commands => self
                .category
                .map_or("Search all commands…", Category::title),
            PaletteMode::LastCommandActions { .. } => "Last-command actions",
            PaletteMode::Fonts(_) => "Type a font name...",
            PaletteMode::WhatsNew(_) => "Search what's new...",
            PaletteMode::Market(_) => "Search extensions...",
            PaletteMode::QuickActions { .. } => "Search Quick Actions...",
            PaletteMode::QuickActionPlaceholder { ref prompt } => prompt,
            PaletteMode::QuickActionReview(ref view) => &view.title,
        };
        let input_text_width = (input_width
            - INPUT_PADDING_X * 2.0
            - input_icon_well
            - ESC_BADGE_WIDTH
            - 18.0)
            .max(0.0);
        let input_line = self.input_line();
        let titled = self.is_titled_page() && input_line.is_empty();
        let text_color = if self.action_query_selected() && !self.is_composing() {
            theme.accent
        } else if input_line.is_empty() && !titled {
            theme.muted_text
        } else {
            theme.text
        };

        let text_x = input_x + INPUT_PADDING_X + input_icon_well;
        let text_y = input_y + (INPUT_HEIGHT - INPUT_FONT_SIZE) / 2.0;
        let input_opts = DrawOpts {
            font_size: INPUT_FONT_SIZE,
            color: color_u8(text_color),
            ..DrawOpts::default()
        };
        let display_text = if input_line.is_empty() {
            elide_end(sugarloaf, placeholder, input_text_width, &input_opts)
        } else {
            elide_start(sugarloaf, &input_line, input_text_width, &input_opts)
        };
        let input_rendered_width =
            sugarloaf
                .text_mut()
                .draw(text_x, text_y, &display_text, &input_opts);
        if self.is_composing() {
            // The underline marks text that is not yet typed.
            let width = sugarloaf
                .text_mut()
                .measure(&self.composing, &input_opts)
                .min(input_rendered_width);
            sugarloaf.rect(
                None,
                text_x + input_rendered_width - width,
                text_y + INPUT_FONT_SIZE + 2.0,
                width,
                1.0,
                theme.accent,
                DEPTH_ELEMENT,
                ORDER,
            );
        }

        let elapsed_ms = self.caret_blink_start.elapsed().as_millis();
        let caret_visible = (elapsed_ms / CARET_BLINK_MS).is_multiple_of(2);

        if caret_visible && !titled {
            let text_width = if input_line.is_empty() {
                0.0
            } else {
                input_rendered_width
            };

            let caret_x = text_x + text_width;
            let caret_height = INPUT_FONT_SIZE + 4.0;
            let caret_y = input_y + (INPUT_HEIGHT - caret_height) / 2.0 + 2.0;

            sugarloaf.rect(
                None,
                caret_x,
                caret_y,
                CARET_WIDTH,
                caret_height,
                theme.text,
                DEPTH_ELEMENT,
                ORDER,
            );
        }

        let sep_y = input_y + INPUT_HEIGHT;
        sugarloaf.rect(
            None,
            palette_x + PALETTE_PADDING,
            sep_y,
            palette_width - PALETTE_PADDING * 2.0,
            SEPARATOR_HEIGHT,
            theme.border,
            DEPTH_ELEMENT,
            ORDER,
        );

        let results_y = sep_y + SEPARATOR_HEIGHT + RESULTS_MARGIN_TOP;
        let effective_scroll_offset =
            bounded_scroll_offset(filtered.len(), visible_results, scroll_offset);

        for (display_i, (_, row)) in filtered
            .iter()
            .skip(effective_scroll_offset)
            .take(visible_results)
            .enumerate()
        {
            let actual_index = effective_scroll_offset + display_i;
            let item_y = results_y + RESULT_ITEM_HEIGHT * display_i as f32;
            let is_selected = actual_index == self.selected_index && row.is_interactive();
            let presentation = row.presentation();

            let look = row.look();
            if look != RowLook::Classic {
                let overflowing = filtered.len() > visible_results;
                let frame = RowFrame {
                    x: input_x,
                    y: item_y,
                    // Keep the scrollbar clear of the row.
                    width: input_width - if overflowing { 10.0 } else { 0.0 },
                    selected: is_selected,
                };
                match look {
                    RowLook::Heading => draw_heading_row(
                        sugarloaf,
                        &frame,
                        row.title(),
                        row.shortcut(),
                        theme,
                    ),
                    RowLook::Text => draw_text_row(
                        sugarloaf,
                        &frame,
                        row.title(),
                        row.shortcut(),
                        theme,
                    ),
                    RowLook::Code => {
                        let is_code = |index: usize| {
                            filtered
                                .get(index)
                                .is_some_and(|(_, row)| row.look() == RowLook::Code)
                        };
                        draw_code_row(
                            sugarloaf,
                            &frame,
                            row.title(),
                            row.shortcut(),
                            [
                                display_i == 0 || !is_code(actual_index.wrapping_sub(1)),
                                display_i + 1 == visible_results
                                    || !is_code(actual_index + 1),
                            ],
                            theme,
                        );
                    }
                    _ => {
                        draw_button_row(sugarloaf, &frame, row, look, presentation, theme)
                    }
                }
                continue;
            }

            if is_selected {
                sugarloaf.rounded_rect(
                    None,
                    input_x,
                    item_y,
                    input_width,
                    RESULT_ITEM_HEIGHT - 2.0,
                    theme.raised,
                    DEPTH_ELEMENT,
                    CONTROL_RADIUS,
                    ORDER,
                );
                sugarloaf.rounded_rect(
                    None,
                    input_x + 4.0,
                    item_y + 11.0,
                    2.0,
                    RESULT_ITEM_HEIGHT - 24.0,
                    theme.accent,
                    DEPTH_ELEMENT + 0.02,
                    1.0,
                    ORDER,
                );
            }

            let icon_x = input_x + 14.0;
            let icon_y = item_y + (RESULT_ITEM_HEIGHT - RESULT_ICON_SIZE) / 2.0 - 1.0;
            let row_fill_color = if is_selected {
                theme.raised
            } else {
                theme.background
            };
            let heading = matches!(row, PaletteRow::Note { heading: true, .. });
            if heading || !matches!(row, PaletteRow::Note { .. }) {
                draw_command_icon(
                    sugarloaf,
                    presentation.icon,
                    icon_x,
                    icon_y,
                    presentation.accent.color(theme),
                    row_fill_color,
                );
            }

            let result_opts = DrawOpts {
                font_size: RESULT_FONT_SIZE,
                color: color_u8(if is_selected || heading {
                    theme.text
                } else {
                    theme.muted_text
                }),
                ..DrawOpts::default()
            };
            let row_text_x = icon_x + RESULT_ICON_SIZE + 14.0;
            let row_text_y = item_y + (RESULT_ITEM_HEIGHT - RESULT_FONT_SIZE) / 2.0 - 1.0;
            let shortcut = row.shortcut();
            let shortcut_opts = DrawOpts {
                font_size: SHORTCUT_FONT_SIZE,
                color: color_u8(if is_selected {
                    theme.text
                } else {
                    theme.muted_text
                }),
                ..DrawOpts::default()
            };
            // Larger key labels must not crowd titles in narrow viewports.
            // Full shortcuts remain in the action/accessible model.
            let shortcut_display = elide_end(
                sugarloaf,
                shortcut,
                trailing_label_max_width(input_width),
                &shortcut_opts,
            );
            let is_font_row = matches!(row, PaletteRow::Font { .. });
            let trailing_width = if !shortcut.is_empty() {
                sugarloaf
                    .text_mut()
                    .measure(&shortcut_display, &shortcut_opts)
                    + 30.0
            } else if is_font_row {
                COPY_ICON_W + 24.0
            } else {
                10.0
            };
            let row_title = elide_end(
                sugarloaf,
                row.title(),
                (input_x + input_width - row_text_x - trailing_width).max(0.0),
                &result_opts,
            );
            sugarloaf
                .text_mut()
                .draw(row_text_x, row_text_y, &row_title, &result_opts);

            if !shortcut.is_empty() {
                let [shortcut_x, shortcut_y, keycap_width, _] =
                    shortcut_editor::shortcut_badge_rect(
                        sugarloaf,
                        shortcut,
                        input_x,
                        input_width,
                        item_y,
                    );
                sugarloaf.rounded_rect(
                    None,
                    shortcut_x,
                    shortcut_y,
                    keycap_width,
                    24.0,
                    theme.surface,
                    DEPTH_ELEMENT + 0.01,
                    KEYCAP_RADIUS,
                    ORDER,
                );
                sugarloaf.text_mut().draw(
                    shortcut_x + 9.0,
                    shortcut_y + 6.0,
                    &shortcut_display,
                    &shortcut_opts,
                );
            }

            if is_font_row {
                let stroke_color = if is_selected {
                    theme.text
                } else {
                    theme.muted_text
                };
                // Cutout inside each page uses the row's own background
                // so the border reads as a clean outline on either
                // palette-bg (idle) or selection-highlight-bg (hovered).
                let row_fill_color = if is_selected {
                    theme.raised
                } else {
                    theme.background
                };
                let icon_x = input_x + input_width - 15.0 - COPY_ICON_W;
                let icon_y = item_y + (RESULT_ITEM_HEIGHT - COPY_ICON_H) / 2.0 - 1.0;
                draw_copy_icon(
                    sugarloaf,
                    icon_x,
                    icon_y,
                    stroke_color,
                    row_fill_color,
                    DEPTH_ELEMENT,
                    ORDER,
                );
            }
        }

        if filtered.is_empty() {
            let empty_opts = DrawOpts {
                font_size: RESULT_FONT_SIZE,
                color: color_u8(theme.muted_text),
                ..DrawOpts::default()
            };
            let empty = "No matching Automexia actions";
            let width = sugarloaf.text_mut().measure(empty, &empty_opts);
            sugarloaf.text_mut().draw(
                palette_x + (palette_width - width) / 2.0,
                results_y + 15.0,
                empty,
                &empty_opts,
            );
        }

        // Scrollbar: shares the terminal scrollbar's branded 6 px thumb and
        // fade envelope. Overflow always keeps a subdued indicator visible;
        // wheel, trackpad, or keyboard scrolling brightens it immediately.
        let total = filtered.len();
        self.visible_results = visible_results;
        if effective_scroll_offset != self.scroll_offset {
            self.wheel_accumulated_y = 0.0;
            self.scroll_offset = effective_scroll_offset;
        }
        let track_height = visible_results as f32 * RESULT_ITEM_HEIGHT;
        let normalized = if total > visible_results {
            effective_scroll_offset as f32 / (total - visible_results) as f32
        } else {
            0.0
        };
        if let Some((thumb_y, thumb_height)) = scrollbar::compute_thumb(
            visible_results,
            total,
            results_y,
            track_height,
            normalized,
        ) {
            let opacity = self.scrollbar_opacity();
            let bar_x = input_x + input_width
                - scrollbar::SCROLLBAR_WIDTH
                - scrollbar::SCROLLBAR_MARGIN;
            // Palette card rects use ORDER=20; the terminal
            // scrollbar's default ORDER=5 would land *under* them and
            // be invisible. Piggy-back on the palette's own order, at
            // a depth slightly above the selection highlight so a
            // hovered row doesn't mask the thumb.
            scrollbar::draw_thumb(
                sugarloaf,
                bar_x,
                thumb_y,
                thumb_height,
                opacity,
                false,
                DEPTH_ELEMENT + 0.05,
                ORDER,
                theme,
            );
        }
        super::ui_theme::draw_shortcut_hint(
            sugarloaf.text_mut(),
            [
                palette_x + PALETTE_PADDING,
                palette_y + palette_height - 38.0,
                (palette_width - PALETTE_PADDING * 2.0).max(0.0),
                34.0,
            ],
            if matches!(self.mode, PaletteMode::Commands) {
                "Tab / Arrows: choose | Enter: open | F2: shortcut | Esc / Backspace / Alt+Left: back"
            } else if matches!(&self.mode, PaletteMode::QuickActionText { controls, .. } if !controls.is_empty())
            {
                "Type, then Enter | Tab / Arrows: other choices | Esc: back"
            } else if self.is_action_text() || self.is_action_placeholder() {
                "Enter: continue | Esc / Alt+Left: back"
            } else if self.is_action_search()
                && self.get_selected_action_item_id().is_some()
            {
                ACTION_KEYS_HINT
            } else if self.is_quick_action_mode() {
                "Click or Enter: choose | Esc: back"
            } else if self.is_whats_new() {
                "Arrows: scroll | Enter / Esc: close"
            } else {
                "Tab / Arrows: choose | Enter: select | Esc / Backspace / Alt+Left: back"
            },
            10.0,
            *theme,
        );
        sugarloaf.end_modal_layer();
    }
}

/// Widest first piece of a command that can still share its row with the
/// context label (for example "Exact command"). A longer piece would be cut by
/// the label, so the label then takes a row of its own.
const REVIEW_SHARED_ROW_CHARS: usize = 54;

fn review_context_shares_first_row(view: &QuickActionReviewView) -> bool {
    view.command_lines.first().is_none_or(|line| {
        line.chars().count() + view.command_context_label.chars().count()
            <= REVIEW_SHARED_ROW_CHARS
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_semantics_track_palette_navigation_and_physical_row_bounds() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let dimensions = (1280.0 * scale, 800.0 * scale, scale);
            let before = palette.accessibility_surface(dimensions);
            assert!(before
                .elements
                .iter()
                .any(|item| item.node.role() == accesskit::Role::SearchInput));
            let selected = before
                .elements
                .iter()
                .find(|item| item.key == before.focus)
                .unwrap();
            assert_eq!(selected.node.is_selected(), Some(true));
            let bounds = selected.node.bounds().unwrap();
            let hit = palette
                .hit_test(
                    ((bounds.x0 + bounds.x1) / (2.0 * scale as f64)) as f32,
                    ((bounds.y0 + bounds.y1) / (2.0 * scale as f64)) as f32,
                    dimensions.0,
                    dimensions.1,
                    scale,
                )
                .unwrap();
            assert_eq!(hit, Some(palette.selected_index));
            palette.move_selection_down();
            let after = palette.accessibility_surface(dimensions);
            assert_ne!(before.focus, after.focus);
            assert_eq!(
                after
                    .elements
                    .iter()
                    .filter(|item| item.node.is_selected() == Some(true))
                    .count(),
                1
            );
            palette.move_selection_up();
        }
        palette.set_query("no_matching_command_123456789".into());
        let surface = palette.accessibility_surface((1280.0, 800.0, 1.0));
        assert_eq!(
            surface
                .elements
                .iter()
                .find(|item| item.key == surface.focus)
                .unwrap()
                .node
                .role(),
            accesskit::Role::SearchInput
        );
    }

    #[test]
    fn test_set_enabled_resets_state() {
        let mut palette = CommandPalette::new();
        palette.set_query("test".to_string());
        palette.selected_index = 3;
        palette.scroll_offset = 2;

        palette.set_enabled(true);

        assert!(palette.query.is_empty());
        assert_eq!(palette.selected_index, 0);
        assert_eq!(palette.scroll_offset, 0);
    }

    #[test]
    fn test_filtered_commands_empty_query() {
        let mut palette = CommandPalette::new();
        palette.category = Some(Category::Appearance);
        let filtered = palette.filtered_rows();
        assert!(!filtered
            .iter()
            .any(|(_, row)| row.action() == Some(PaletteAction::ToggleAppearanceTheme)));
        palette.has_adaptive_theme = true;
        assert!(palette
            .filtered_rows()
            .iter()
            .any(|(_, row)| row.action() == Some(PaletteAction::ToggleAppearanceTheme)));
    }

    #[test]
    fn connect_query_selects_the_dedicated_ssh_picker() {
        let mut palette = CommandPalette::default();
        palette.set_query("Connect".into());
        assert_eq!(
            palette.get_selected_action(),
            Some(PaletteAction::OpenSshPicker)
        );
    }

    #[test]
    fn test_filtered_commands_by_title() {
        let mut palette = CommandPalette::new();
        palette.query = "split".to_string();
        let filtered = palette.filtered_rows();
        assert!(filtered.len() >= 2);
        for (_, row) in &filtered {
            assert!(row.title().to_lowercase().contains("split"));
        }
    }

    #[test]
    fn test_filtered_commands_case_insensitive() {
        let mut palette = CommandPalette::new();
        palette.query = "QUIT".to_string();
        let filtered = palette.filtered_rows();
        assert!(filtered.iter().any(|(_, row)| row.title() == "Quit"));
    }

    #[test]
    fn market_command_uses_plain_label() {
        let market = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::OpenMarket)
            .expect("market command");
        assert_eq!(market.title, "Extensions");
        assert!(!market.title.starts_with('/'));
    }

    #[test]
    fn every_command_has_a_vector_icon_and_opaque_accent() {
        for command in COMMANDS {
            let presentation = command_presentation(command.action);
            assert_eq!(
                presentation.accent.color(&UiTheme::from_colors(
                    &rio_backend::config::colors::Colors::default()
                ))[3],
                1.0,
                "accent: {}",
                command.title
            );
            assert!(
                presentation.accent.color(&UiTheme::from_colors(
                    &rio_backend::config::colors::Colors::default()
                ))[..3]
                    .iter()
                    .all(|channel| channel.is_finite()),
                "non-finite icon accent: {}",
                command.title
            );
        }
    }

    #[test]
    fn browsable_categories_and_commands_have_distinct_icons() {
        let categories = Category::ALL
            .map(|category| (category.title(), category.presentation().icon));
        for (index, (title, icon)) in categories.iter().enumerate() {
            assert!(
                !categories
                    .iter()
                    .skip(index + 1)
                    .any(|(_, other)| other == icon),
                "category icon reused by another root menu row: {title} ({icon:?})"
            );
        }

        for (index, command) in COMMANDS.iter().enumerate() {
            let icon = command_presentation(command.action).icon;
            assert!(
                !COMMANDS
                    .iter()
                    .skip(index + 1)
                    .any(|other| { command_presentation(other.action).icon == icon }),
                "command icon reused by another searchable row: {} ({icon:?})",
                command.title
            );
        }
    }

    #[test]
    fn full_settings_and_visual_customizations_are_discoverable_with_one_action_each() {
        assert_eq!(
            COMMANDS
                .iter()
                .filter(|command| command.action == PaletteAction::OpenSettings)
                .count(),
            1
        );
        assert_eq!(
            COMMANDS
                .iter()
                .find(|command| command.action == PaletteAction::OpenSettings)
                .unwrap()
                .title,
            "Settings"
        );
        assert!(COMMANDS
            .iter()
            .any(|command| command.action == PaletteAction::OpenCustomizations));
        let editor = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::ConfigEditor)
            .unwrap();
        assert_eq!(editor.title, "Edit Configuration File");
    }

    #[test]
    fn primary_actions_have_distinct_icons_on_one_optical_grid() {
        assert_eq!(RESULT_ICON_SIZE, 22.0);
        let icons = [
            PaletteAction::TabCreate,
            PaletteAction::LocalTabCreate,
            PaletteAction::TabClose,
            PaletteAction::TabCloseUnfocused,
            PaletteAction::SelectNextTab,
            PaletteAction::SelectPrevTab,
            PaletteAction::SplitRight,
            PaletteAction::SplitDown,
            PaletteAction::CloneSplitRight,
            PaletteAction::CloneSplitDown,
            PaletteAction::SelectNextSplit,
            PaletteAction::SelectPrevSplit,
            PaletteAction::ConfigEditor,
            PaletteAction::WindowCreateNew,
            PaletteAction::OpenAsAdministrator,
            PaletteAction::SetDefaultTerminal,
            PaletteAction::RestoreDefaultTerminal,
            PaletteAction::ToggleFullscreen,
            PaletteAction::ToggleAppearanceTheme,
            PaletteAction::OpenConnections,
            PaletteAction::OpenMarket,
            PaletteAction::Quit,
        ]
        .map(|action| command_presentation(action).icon);

        for (index, icon) in icons.iter().enumerate() {
            assert!(
                !icons
                    .iter()
                    .skip(index + 1)
                    .any(|candidate| candidate == icon),
                "primary command icons must remain visually distinct: {icon:?}"
            );
        }
    }

    #[test]
    fn destructive_automexia_and_pane_commands_have_distinct_roles() {
        assert_eq!(
            command_presentation(PaletteAction::Quit).accent,
            UiAccent::Danger
        );
        assert_eq!(
            command_presentation(PaletteAction::OpenMarket).accent,
            UiAccent::Success
        );
        assert_eq!(
            command_presentation(PaletteAction::SplitRight).accent,
            UiAccent::Purple
        );
        assert_ne!(
            command_presentation(PaletteAction::OpenMarket).icon,
            command_presentation(PaletteAction::SplitRight).icon
        );
    }

    #[test]
    fn test_fuzzy_matching() {
        let mut palette = CommandPalette::new();
        palette.query = "nt".to_string(); // Should match tab commands.
        let filtered = palette.filtered_rows();
        assert!(!filtered.is_empty());
    }

    #[test]
    fn opening_palette_browses_categories_without_executing_a_command() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        let titles: Vec<_> = palette
            .filtered_rows()
            .iter()
            .map(|(_, row)| row.title())
            .collect();
        assert_eq!(
            titles,
            [
                "Tabs & Windows",
                "Panes & Sessions",
                "Search & History",
                "Clipboard & Input",
                "Appearance",
                "Customizations",
                "Tools"
            ]
        );
        assert_eq!(palette.get_selected_action(), None);
    }

    #[test]
    fn test_set_query_resets_selection_and_scroll() {
        let mut palette = CommandPalette::new();
        palette.selected_index = 5;
        palette.scroll_offset = 3;
        palette.set_query("test".to_string());
        assert_eq!(palette.selected_index, 0);
        assert_eq!(palette.scroll_offset, 0);
    }

    #[test]
    fn test_move_selection_down() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        assert_eq!(palette.selected_index, 0);
        palette.move_selection_down();
        assert_eq!(palette.selected_index, 1);
        palette.move_selection_down();
        assert_eq!(palette.selected_index, 2);
    }

    #[test]
    fn test_move_selection_down_boundary() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        let count = palette.filtered_rows().len();
        palette.selected_index = count - 1;
        palette.move_selection_down();
        assert_eq!(palette.selected_index, count - 1);
    }

    #[test]
    fn test_move_selection_up() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.selected_index = 3;
        palette.move_selection_up();
        assert_eq!(palette.selected_index, 2);
    }

    #[test]
    fn test_move_selection_up_boundary() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.move_selection_up();
        assert_eq!(palette.selected_index, 0);
    }

    #[test]
    fn test_get_selected_action() {
        let mut palette = CommandPalette::new();
        assert!(palette.activate_navigation());
        let action = palette.get_selected_action();
        assert!(action.is_some());
        // First command is the current-window tab action.
        assert_eq!(action.unwrap(), PaletteAction::TabCreate);
    }

    #[test]
    fn window_window_tab_and_session_tab_are_distinct_commands() {
        let new_window = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::WindowCreateNew)
            .expect("new-window command should be present");
        let window_tab = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::TabCreate)
            .expect("window-tab command should be present");
        let local_tab = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::LocalTabCreate)
            .expect("session-tab command should be present");

        assert_eq!(new_window.title, "New Window");
        assert_eq!(window_tab.title, "New Window Tab");
        assert_eq!(local_tab.title, "New Tab in Selected Session");
        assert_ne!(new_window.action, window_tab.action);
        assert_ne!(window_tab.action, local_tab.action);
        assert_ne!(new_window.shortcut, window_tab.shortcut);
        assert_ne!(window_tab.shortcut, local_tab.shortcut);

        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(new_window.shortcut, "Ctrl+Shift+N");
            assert_eq!(window_tab.shortcut, "Ctrl+T");
            assert_eq!(local_tab.shortcut, "Ctrl+Shift+T");
        }
    }

    #[test]
    fn clone_and_default_split_commands_are_distinct_and_discoverable() {
        let clone_right = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::CloneSplitRight)
            .expect("clone-right command should be present");
        let clone_down = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::CloneSplitDown)
            .expect("clone-down command should be present");
        let split_right = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::SplitRight)
            .expect("fresh split-right command should be present");
        let split_down = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::SplitDown)
            .expect("fresh split-down command should be present");

        assert_eq!(clone_right.shortcut, SHORTCUT_CLONE_RIGHT);
        assert_eq!(clone_down.shortcut, SHORTCUT_CLONE_DOWN);
        assert_ne!(clone_right.action, split_right.action);
        assert_ne!(clone_down.action, split_down.action);
        assert_ne!(
            command_presentation(clone_right.action).icon,
            command_presentation(split_right.action).icon
        );
        assert_ne!(
            command_presentation(clone_down.action).icon,
            command_presentation(split_down.action).icon
        );
    }

    #[test]
    fn image_preview_command_is_discoverable() {
        let preview = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::PreviewSelectedImage)
            .expect("image preview command should be present");
        assert_eq!(preview.title, "Preview Selected Image");
        #[cfg(target_os = "macos")]
        assert_eq!(preview.shortcut, "Cmd+Alt+I");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(preview.shortcut, "Ctrl+Alt+I");
        assert_eq!(
            command_presentation(preview.action).icon,
            CommandIcon::Image
        );
    }

    #[test]
    fn command_jump_actions_are_directional_and_discoverable() {
        let command = |action| {
            COMMANDS
                .iter()
                .find(|command| command.action == action)
                .expect("command navigation action")
        };
        let previous = command(PaletteAction::ScrollToPreviousCommand);
        let next = command(PaletteAction::ScrollToNextCommand);

        assert_eq!(previous.title, "Jump to Previous Command");
        assert_eq!(next.title, "Jump to Next Command");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(previous.shortcut, "Cmd+Shift+Up");
            assert_eq!(next.shortcut, "Cmd+Shift+Down");
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(previous.shortcut, "Ctrl+Shift+Up");
            assert_eq!(next.shortcut, "Ctrl+Shift+Down");
        }
        assert_ne!(
            command_presentation(previous.action).accent,
            command_presentation(next.action).accent
        );
    }
    #[test]
    fn strict_profile_palette_labels_come_from_the_compiled_registry() {
        let bindings = automexia_keybindings::bundled_profile(
            automexia_keybindings::ProfileId::Ghostty13,
            automexia_keybindings::PlatformFamily::LinuxBsd,
        )
        .unwrap();
        let registry = automexia_keybindings::compile(&bindings).registry.unwrap();
        let mut palette = CommandPalette::new();
        palette.set_binding_registry(
            Some(&registry),
            automexia_keybindings::ProfileId::Ghostty13,
            &[],
        );
        let shortcut = |action| {
            let command = COMMANDS
                .iter()
                .find(|command| command.action == action)
                .unwrap();
            palette.command_shortcut(command).to_string()
        };
        assert_eq!(shortcut(PaletteAction::TabCreate), "ctrl+shift+t");
        assert_eq!(shortcut(PaletteAction::SplitRight), "ctrl+shift+o");
        assert_eq!(shortcut(PaletteAction::LocalTabCreate), "Enter");
        assert_eq!(
            shortcut(PaletteAction::ScrollToPreviousCommand),
            "ctrl+shift+page_up"
        );
        assert_eq!(
            shortcut(PaletteAction::ScrollToNextCommand),
            "ctrl+shift+page_down"
        );
    }

    #[test]
    fn automexia_typed_unbind_offers_palette_enter() {
        let registry = automexia_keybindings::compile(&[]).registry.unwrap();
        let mut palette = CommandPalette::new();
        let command = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::TabCreate)
            .unwrap();
        // The new tab keys differ by system, so unbind this system's own.
        palette.set_binding_registry(
            Some(&registry),
            automexia_keybindings::ProfileId::Automexia,
            &[command.shortcut.to_lowercase()],
        );
        assert_eq!(palette.command_shortcut(command), "Enter");
    }

    #[test]
    fn what_is_new_is_a_list_to_read_that_escape_closes() {
        use rio_window::keyboard::{Key, ModifiersState, NamedKey};
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        let line = |text: &str, heading| NoteLine {
            text: text.to_owned(),
            heading,
        };
        palette.enter_whats_new_mode(vec![
            line("Automexia 1.2.3", true),
            line("Quicker starts.", false),
            line("• Adds two themes.", false),
        ]);
        let titles = |palette: &CommandPalette| -> Vec<String> {
            palette
                .filtered_rows()
                .iter()
                .map(|(_, row)| row.title().to_owned())
                .collect()
        };
        assert_eq!(
            titles(&palette),
            ["Automexia 1.2.3", "Quicker starts.", "• Adds two themes."]
        );
        assert!(palette
            .filtered_rows()
            .iter()
            .all(|(_, row)| { row.action().is_none() && row.shortcut().is_empty() }));
        // A search keeps what matches in the order it is read.
        palette.set_query("s".into());
        assert_eq!(titles(&palette), ["Quicker starts.", "• Adds two themes."]);
        palette.set_query(String::new());
        // Nothing is above it: going back closes it, as Escape does.
        assert!(!palette.can_go_back());
        assert!(palette.handle_navigation_key(
            &Key::Named(NamedKey::Backspace),
            ModifiersState::empty(),
            false
        ));
        assert!(!palette.is_enabled());
        palette.set_enabled(true);
        assert!(!palette.is_whats_new());
    }

    #[test]
    fn the_update_command_is_listed_only_when_this_run_can_update() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        for offered in [false, true] {
            palette.offers_updates = offered;
            palette.set_query("Update Automexia".into());
            let listed = palette
                .filtered_rows()
                .iter()
                .any(|(_, row)| row.action() == Some(PaletteAction::CheckForUpdates));
            assert_eq!(listed, offered);
        }
    }

    #[test]
    fn the_administrator_command_is_listed_only_where_windows_asks_for_rights() {
        let mut palette = CommandPalette::new();
        assert_eq!(
            palette.offers_administrator,
            crate::automexia::elevation::SUPPORTED
        );
        palette.set_enabled(true);
        for offered in [false, true] {
            palette.offers_administrator = offered;
            palette.set_query("administrator".into());
            let listed = palette
                .filtered_rows()
                .iter()
                .any(|(_, row)| row.action() == Some(PaletteAction::OpenAsAdministrator));
            assert_eq!(listed, offered);
        }
    }

    #[test]
    fn default_terminal_commands_follow_whether_the_system_has_a_choice() {
        let mut palette = CommandPalette::new();
        assert_eq!(
            palette.offers_default_terminal,
            crate::automexia::default_terminal::SUPPORTED
        );
        palette.set_enabled(true);
        for offered in [false, true] {
            palette.offers_default_terminal = offered;
            palette.set_query("default terminal".into());
            let listed = palette
                .filtered_rows()
                .iter()
                .filter(|(_, row)| {
                    matches!(
                        row.action(),
                        Some(
                            PaletteAction::SetDefaultTerminal
                                | PaletteAction::RestoreDefaultTerminal
                        )
                    )
                })
                .count();
            assert_eq!(listed, if offered { 2 } else { 0 });
        }
    }

    #[test]
    fn tab_and_pane_commands_are_offered_and_keep_their_own_names() {
        use PaletteAction::*;
        let palette = CommandPalette::new();
        for (action, title) in [
            (ReopenClosedTab, "Reopen Closed Tab"),
            (RenameTab, "Rename Tab"),
            (MoveTabLeft, "Move Tab Left"),
            (MoveTabRight, "Move Tab Right"),
            (ToggleSplitZoom, "Toggle Pane Zoom"),
            (EqualizeSplits, "Equalize Panes"),
        ] {
            let command = COMMANDS
                .iter()
                .find(|command| command.action == action)
                .unwrap();
            assert_eq!(command.title, title);
            let id = serde_json::to_value(action).unwrap();
            assert_eq!(
                crate::automexia::shortcut_preferences::action_from_id(
                    id.as_str().unwrap()
                ),
                Some(action)
            );
        }
        // Only the Windows defaults bind tab moves; elsewhere no chord is claimed.
        let moves =
            [MoveTabLeft, MoveTabRight].map(|action| palette.shortcut_label(action));
        if cfg!(windows) {
            assert_eq!(moves, ["Ctrl+Shift+PageUp", "Ctrl+Shift+PageDown"]);
        } else {
            assert_eq!(moves, ["", ""]);
        }
    }

    #[test]
    fn palette_shortcuts_are_complete_and_unique() {
        let mut shortcuts = std::collections::HashMap::new();
        for command in COMMANDS {
            assert!(
                !command.shortcut.is_empty(),
                "missing palette shortcut for {}",
                command.title
            );
            // Gallery, Profiles and Customizations are picker entries, and some
            // tab and pane commands have no default chord: Enter activates the
            // selected row, rather than claiming a global key binding.
            if command.shortcut == "Enter" {
                assert!(matches!(
                    command.action,
                    PaletteAction::OpenCustomizations
                        | PaletteAction::OpenTerminalAppearance
                        | PaletteAction::OpenThemeGallery
                        | PaletteAction::RestorePreviousSession
                        | PaletteAction::OpenProfiles
                        | PaletteAction::CheckForUpdates
                        | PaletteAction::ReportProblem
                        | PaletteAction::OpenAsAdministrator
                        | PaletteAction::SetDefaultTerminal
                        | PaletteAction::RestoreDefaultTerminal
                        | PaletteAction::ReopenClosedTab
                        | PaletteAction::RenameTab
                        | PaletteAction::MoveTabLeft
                        | PaletteAction::MoveTabRight
                        | PaletteAction::ToggleSplitZoom
                        | PaletteAction::EqualizeSplits
                ));
                continue;
            }
            assert!(
                shortcuts.insert(command.shortcut, command.title).is_none(),
                "duplicate palette shortcut {}",
                command.shortcut
            );
        }
    }

    #[test]
    fn clone_labels_follow_user_bindings_typed_overrides_and_reset() {
        use crate::bindings::{config_key_bindings, registry};
        use rio_backend::config::bindings::KeyBinding;
        let mut palette = CommandPalette::new();
        let command = COMMANDS
            .iter()
            .find(|command| command.action == PaletteAction::CloneSplitRight)
            .unwrap();
        let bindings = config_key_bindings(
            vec![KeyBinding {
                key: "r".into(),
                action: "CloneSplitRight".into(),
                with: "control".into(),
                esc: String::new(),
                mode: String::new(),
            }],
            vec![],
        );
        for (typed, expected) in [
            (vec![], "ctrl+r"),
            (vec!["ctrl+r=unbind"], "Enter"),
            (vec!["ctrl+r=quit"], "Enter"),
            (vec!["ctrl+r>ctrl+x=quit"], "Enter"),
            (vec!["ctrl+d=unbind"], "ctrl+r"),
        ] {
            let mut config = rio_backend::config::Config::default();
            config.bindings.keybinds = typed.into_iter().map(str::to_string).collect();
            let snapshot = registry::build(&config).unwrap();
            palette.set_effective_bindings(&bindings, snapshot.as_ref());
            assert_eq!(palette.command_shortcut(command), expected);
        }
        palette.set_effective_bindings(&[], None);
        assert_eq!(palette.command_shortcut(command), "Enter");
    }

    #[test]
    fn pane_and_local_tab_navigation_are_scoped_and_discoverable() {
        let command = |action| {
            COMMANDS
                .iter()
                .find(|command| command.action == action)
                .expect("navigation command")
        };
        assert_eq!(
            command(PaletteAction::SelectNextLocalTab).title,
            "Next Tab in Selected Pane"
        );
        assert_eq!(
            command(PaletteAction::SelectPrevLocalTab).title,
            "Previous Tab in Selected Pane"
        );
        assert!(!command(PaletteAction::SelectPaneLeft).shortcut.is_empty());
        assert!(!command(PaletteAction::SelectPaneRight).shortcut.is_empty());
        assert!(!command(PaletteAction::SelectPaneUp).shortcut.is_empty());
        assert!(!command(PaletteAction::SelectPaneDown).shortcut.is_empty());
        assert_eq!(
            command(PaletteAction::SelectNextSplit).shortcut,
            SHORTCUT_NEXT_PANE
        );
        assert_eq!(
            command(PaletteAction::SelectPrevSplit).shortcut,
            SHORTCUT_PREV_PANE
        );
    }

    #[test]
    fn test_get_selected_action_with_filter() {
        let mut palette = CommandPalette::new();
        palette.set_query("quit".to_string());
        let action = palette.get_selected_action();
        assert_eq!(action, Some(PaletteAction::Quit));
    }

    #[test]
    fn test_scroll_offset_on_move_down() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.selected_index = 1;
        assert!(palette.activate_navigation());
        for _ in 0..MAX_VISIBLE_RESULTS {
            palette.move_selection_down();
        }
        assert!(palette.scroll_offset > 0);
    }

    #[test]
    fn test_hit_test_outside() {
        let palette = CommandPalette::new();
        assert!(palette.hit_test(0.0, 0.0, 1200.0, 760.0, 1.0).is_err());
    }

    #[test]
    fn palette_contracts_to_minimum_window() {
        let palette = CommandPalette::new();
        let (x, y, width, height, rows) = palette.palette_rect(300.0, 200.0, 1.0);
        assert!(x >= 0.0 && y >= 0.0);
        assert!(x + width <= 300.0);
        assert!(y + height <= 200.0);
        assert!((1..MAX_VISIBLE_RESULTS).contains(&rows));
    }

    #[test]
    fn palette_geometry_uses_logical_hidpi_size() {
        let palette = CommandPalette::new();
        let logical = palette.palette_rect(600.0, 400.0, 1.0);
        let hidpi = palette.palette_rect(1_200.0, 800.0, 2.0);
        assert_eq!(logical, hidpi);
    }

    #[test]
    fn headerless_search_surface_is_not_a_result_hit_target() {
        let palette = CommandPalette::new();
        let (x, y, width, height, rows) = palette.palette_rect(1_280.0, 760.0, 1.0);
        assert_eq!(
            height,
            PALETTE_PADDING
                + INPUT_HEIGHT
                + SEPARATOR_HEIGHT
                + RESULTS_MARGIN_TOP
                + RESULT_ITEM_HEIGHT * rows as f32
                + PALETTE_PADDING
                + 36.0
        );
        assert_eq!(
            palette.hit_test(x + width / 2.0, y + 20.0, 1_280.0, 760.0, 1.0),
            Ok(None)
        );
        assert_eq!(
            palette.hit_test(x + 40.0, y + PALETTE_PADDING + 20.0, 1_280.0, 760.0, 1.0),
            Ok(None)
        );
    }

    #[test]
    fn test_fuzzy_score_basic() {
        assert!(fuzzy_score("nt", "New Global Tab").is_some());
        assert!(fuzzy_score("xyz", "New Global Tab").is_none());
        assert!(fuzzy_score("", "New Global Tab").is_some());
    }

    #[test]
    fn test_fuzzy_score_ordering() {
        // The creation command and navigation command should both remain searchable.
        let score_new = fuzzy_score("net", "New Global Tab").unwrap_or(-100);
        let score_next = fuzzy_score("net", "Next Tab").unwrap_or(-100);
        // Both should match
        assert!(score_new > -100);
        assert!(score_next > -100);
    }

    #[test]
    fn enter_fonts_mode_switches_to_font_list() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.set_query("ab".to_string());
        palette.selected_index = 2;

        let fonts = vec![
            "JetBrains Mono".to_string(),
            "Fira Code".to_string(),
            "Cascadia Code".to_string(),
        ];
        palette.enter_fonts_mode(fonts);

        // Query cleared, selection reset, full list visible.
        assert!(palette.query.is_empty());
        assert_eq!(palette.selected_index, 0);
        assert_eq!(palette.filtered_rows().len(), 3);
        // Every row is a Font row, so no executable action.
        assert!(palette.get_selected_action().is_none());
    }

    #[test]
    fn fonts_mode_filters_by_fuzzy_score() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode(vec![
            "JetBrains Mono".to_string(),
            "Fira Code".to_string(),
            "Cascadia Code".to_string(),
        ]);
        palette.set_query("cas".to_string());
        let filtered = palette.filtered_rows();
        assert!(filtered.iter().any(|(_, r)| r.title() == "Cascadia Code"));
        assert!(filtered.iter().all(|(_, r)| {
            r.title().to_lowercase().contains('c')
                && r.title().to_lowercase().contains('a')
                && r.title().to_lowercase().contains('s')
        }));
    }

    #[test]
    fn fonts_mode_row_has_no_shortcut_column() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode(vec!["Fira Code".to_string()]);
        let filtered = palette.filtered_rows();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].1.shortcut(), "");
    }

    #[test]
    fn set_enabled_resets_fonts_mode_to_commands() {
        // Re-opening the palette with the keyboard must drop any stale
        // font list — reopening otherwise would land the user on fonts
        // they saw yesterday, which is surprising.
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode(vec!["Fira Code".to_string()]);
        palette.enabled = true;
        palette.set_enabled(false);
        palette.set_enabled(true);
        assert!(matches!(palette.mode, PaletteMode::Commands));
        // Commands list is back (non-empty modulo adaptive-theme filter).
        assert!(!palette.filtered_rows().is_empty());
    }

    #[test]
    fn get_selected_font_returns_family_in_fonts_mode() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode(vec![
            "JetBrains Mono".to_string(),
            "Fira Code".to_string(),
        ]);
        // First row (sorted alphabetically by fuzzy_score tie-break:
        // both score 0 with empty query, so first-inserted wins).
        let selected = palette.get_selected_font();
        assert!(selected.is_some());
        // The returned name must be one of the inputs, irrespective
        // of fuzzy-sort ordering.
        let s = selected.unwrap();
        assert!(s == "JetBrains Mono" || s == "Fira Code");
    }

    #[test]
    fn get_selected_font_none_in_commands_mode() {
        let palette = CommandPalette::new();
        // Default mode is Commands; no font to copy.
        assert!(palette.get_selected_font().is_none());
    }

    #[test]
    fn get_selected_font_none_when_empty_filter() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode(vec!["Fira Code".to_string()]);
        palette.set_query("zzzz".to_string());
        // Query doesn't match anything → no selected font.
        assert!(palette.get_selected_font().is_none());
    }

    // Scrollbar geometry + fade math live in `renderer::scrollbar` and
    // are tested there. The tests below cover the palette's own contract:
    // overflowing lists expose an idle indicator, scrolling brightens it,
    // and gesture state resets when the list reshapes.

    #[test]
    fn scrollbar_activity_starts_idle_until_first_scroll() {
        // Long list, palette just opened — no scroll activity has happened,
        // so the persistent overflow indicator remains at idle opacity.
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        assert!(palette.last_scroll_time.is_none());
        assert_eq!(palette.scrollbar_opacity(), PALETTE_SCROLLBAR_IDLE_OPACITY);
    }

    #[test]
    fn mouse_wheel_scrolls_long_palette_both_directions_and_keeps_selection_visible() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        palette.visible_results = 6;

        assert!(palette.scroll_line_delta(-3.0));
        assert_eq!(palette.scroll_offset, 3);
        assert!((3..9).contains(&palette.selected_index));
        assert!(palette.last_scroll_time.is_some());

        assert!(palette.scroll_line_delta(2.0));
        assert_eq!(palette.scroll_offset, 1);
        assert!((1..7).contains(&palette.selected_index));
    }

    #[test]
    fn trackpad_pixels_accumulate_without_losing_direction_or_overscrolling() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        palette.visible_results = 5;

        assert!(!palette.scroll_pixel_delta(-20.0));
        assert_eq!(palette.scroll_offset, 0);
        assert!(palette.scroll_pixel_delta(-25.0));
        assert_eq!(palette.scroll_offset, 1);

        // Reversing direction starts a fresh gesture instead of making the
        // user cancel a stale fractional delta first.
        assert!(!palette.scroll_pixel_delta(22.0));
        assert!(palette.scroll_pixel_delta(22.0));
        assert_eq!(palette.scroll_offset, 0);

        // Boundary motion is consumed but cannot leave latent momentum that
        // delays the next gesture in the opposite direction.
        assert!(!palette.scroll_line_delta(100.0));
        assert!(palette.scroll_line_delta(-100.0));
        assert_eq!(palette.scroll_offset, 45);
        assert_eq!(palette.selected_index, 45);
    }

    #[test]
    fn resize_and_keyboard_transitions_drop_stale_fractional_motion() {
        assert_eq!(bounded_scroll_offset(50, 5, 45), 45);
        assert_eq!(bounded_scroll_offset(50, 10, 45), 40);
        assert_eq!(bounded_scroll_offset(4, 10, 3), 0);

        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        palette.visible_results = 5;
        assert!(!palette.scroll_pixel_delta(-20.0));
        palette.move_selection_down();
        assert_eq!(palette.wheel_accumulated_y, 0.0);
        assert!(!palette.scroll_pixel_delta(-24.0));
        assert_eq!(palette.scroll_offset, 0);
    }

    #[test]
    fn wheel_is_bounded_for_short_empty_and_reshaped_lists() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode(vec!["Fira Code".into(), "JetBrains Mono".into()]);
        palette.visible_results = 10;
        assert!(!palette.scroll_line_delta(-3.0));
        assert_eq!(palette.scroll_offset, 0);

        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        palette.visible_results = 4;
        assert!(palette.scroll_line_delta(-8.0));
        palette.set_query("Family 00".into());
        assert_eq!(palette.scroll_offset, 0);
        assert!(!palette.scroll_line_delta(-1.0));

        palette.enter_fonts_mode(Vec::new());
        assert!(!palette.scroll_line_delta(-1.0));
        assert_eq!(palette.selected_index, 0);

        assert!(!palette.scroll_line_delta(f32::INFINITY));
        assert!(!palette.scroll_pixel_delta(f64::NAN));

        palette.enter_fonts_mode((0..3_000).map(|i| format!("Family {i:04}")).collect());
        palette.visible_results = 4;
        assert!(palette.scroll_line_delta(-f32::MAX));
        assert_eq!(palette.scroll_offset, MAX_WHEEL_ROWS_PER_EVENT as usize);
        assert!(palette.scroll_pixel_delta(-f64::MAX));
        assert_eq!(palette.scroll_offset, 2 * MAX_WHEEL_ROWS_PER_EVENT as usize);
    }

    #[test]
    fn overflowing_palette_exposes_an_idle_indicator_and_brightens_on_scroll() {
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        palette.visible_results = 6;

        assert_eq!(palette.scrollbar_opacity(), PALETTE_SCROLLBAR_IDLE_OPACITY);
        assert!(palette.scroll_line_delta(-1.0));
        assert_eq!(palette.scrollbar_opacity(), 1.0);
    }

    #[test]
    fn scrollbar_triggered_only_when_offset_actually_changes() {
        // The first few `move_selection_down` calls don't change
        // `scroll_offset` (selection walks within the visible window).
        // Only when selection crosses the window boundary does
        // `scroll_offset` bump, and only then does the scrollbar wake.
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        for _ in 0..MAX_VISIBLE_RESULTS {
            palette.move_selection_down();
        }
        // At this point selection has just crossed into scroll territory.
        assert!(palette.last_scroll_time.is_some());
    }

    #[test]
    fn scrollbar_timer_reset_on_query_change() {
        // Typing re-filters the list, which can shrink it below the
        // visible window. Any stale scrollbar timer must clear so a
        // leftover thumb doesn't linger over the new short list.
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        for _ in 0..MAX_VISIBLE_RESULTS {
            palette.move_selection_down();
        }
        assert!(palette.last_scroll_time.is_some());
        palette.set_query("Family 00".to_string());
        assert!(palette.last_scroll_time.is_none());
    }

    #[test]
    fn scrollbar_timer_reset_on_palette_reopen() {
        // Closing and re-opening the palette must drop any lingering
        // scrollbar state so the user doesn't see a fading thumb on a
        // fresh palette.
        let mut palette = CommandPalette::new();
        palette.enter_fonts_mode((0..50).map(|i| format!("Family {i:02}")).collect());
        for _ in 0..MAX_VISIBLE_RESULTS {
            palette.move_selection_down();
        }
        palette.set_enabled(false);
        palette.set_enabled(true);
        assert!(palette.last_scroll_time.is_none());
    }

    #[test]
    fn list_fonts_command_is_present_and_actionable() {
        // Confirms `List Fonts` shows up in the command list and
        // reports the correct action when selected.
        let mut palette = CommandPalette::new();
        palette.set_query("list fonts".to_string());
        let filtered = palette.filtered_rows();
        assert!(!filtered.is_empty());
        assert_eq!(filtered[0].1.title(), "List Fonts");
        palette.selected_index = 0;
        assert_eq!(
            palette.get_selected_action(),
            Some(PaletteAction::ListFonts)
        );
    }

    #[test]
    fn menu_back_origin_survives_quick_action_editor_and_confirmation_pages() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.set_query("Quick Actions".into());
        let origin = palette.menu_origin(PaletteAction::OpenActions);
        palette.enter_action_search(Vec::new(), String::new());
        palette.remember_menu_origin(origin);
        palette.enter_action_page("Edit Quick Action".into(), Vec::new());
        palette.enter_action_text("Name".into(), "Example".into());
        palette.enter_action_page("Edit Quick Action".into(), Vec::new());
        palette.enter_action_page("Discard this draft?".into(), Vec::new());
        palette.enter_action_search(Vec::new(), String::new());
        assert!(palette.resume_menu_parent());
        assert_eq!(palette.query, "Quick Actions");
        assert!(!palette.resume_menu_parent());
    }

    #[test]
    fn quick_action_results_keep_worker_order_and_stable_ids() {
        let mut palette = CommandPalette::new();
        palette.enter_action_search(
            vec![
                QuickActionListItem::new(
                    "git.status".into(),
                    "Git status".into(),
                    "Inspect worktree".into(),
                    "Session".into(),
                    QuickActionRisk::ReadOnly,
                    0,
                ),
                QuickActionListItem::new(
                    "cluster.delete".into(),
                    "Delete pod".into(),
                    "Destructive operation".into(),
                    "User".into(),
                    QuickActionRisk::Destructive,
                    1,
                ),
            ],
            "git".into(),
        );
        assert_eq!(
            palette.get_selected_action_item_id().as_deref(),
            Some("git.status")
        );
        assert_eq!(
            palette.filtered_rows()[0].1.shortcut(),
            "Read-only · Session"
        );
        palette.move_selection_down();
        assert_eq!(
            palette.get_selected_action_item_id().as_deref(),
            Some("cluster.delete")
        );
    }

    #[test]
    fn quick_action_management_and_progress_are_searchable_without_a_saved_match() {
        let mut palette = CommandPalette::new();
        palette.enter_action_search(Vec::new(), String::new());
        palette.set_query("Workflow progress".into());
        palette.update_action_items(Vec::new(), "No matching Quick Actions".into());
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("progress")
        );
        palette.enter_action_text("Name".into(), "Previous".into());
        palette.select_action_query();
        assert_eq!(palette.action_query_prefix(), "");
        palette.set_query("New value".into());
        assert_eq!(palette.action_query_prefix(), "New value");
    }

    #[test]
    fn provider_actions_use_connection_visuals_and_show_context_in_review() {
        let mut ordinary = CommandPalette::new();
        ordinary.enter_action_review(QuickActionReviewView::new(
            "ordinary.action".into(),
            "Ordinary action".into(),
            "git status".into(),
            QuickActionRisk::ReadOnly,
            automexia_ui_model::quick_actions::QuickActionMode::Insert,
        ));
        assert_eq!(ordinary.filtered_rows()[0].1.shortcut(), "Exact command");

        let item = QuickActionListItem::new(
            "provider.aws.identity".into(),
            "Show AWS identity".into(),
            "Inspect identity".into(),
            "Environment capsule".into(),
            QuickActionRisk::ReadOnly,
            0,
        )
        .with_provider_context(
            "AWS · Account 123456789012 · Current · Production".into(),
        );
        let row = PaletteRow::QuickAction { item: &item };
        assert_eq!(row.presentation().icon, CommandIcon::Connections);
        assert_eq!(row.presentation().accent, UiAccent::Cyan);
        assert_eq!(row.shortcut(), item.metadata_label);

        let mut palette = CommandPalette::new();
        palette.enter_action_review(
            QuickActionReviewView::new(
                item.id,
                item.name,
                "aws 'sts' 'get-caller-identity'".into(),
                QuickActionRisk::ReadOnly,
                automexia_ui_model::quick_actions::QuickActionMode::Insert,
            )
            .with_provider_context(item.metadata_label.clone(), true),
        );
        // A long provider context would leave the command no room beside it, so
        // it leads on a row of its own, in full, above the exact command.
        let rows = palette.filtered_rows();
        assert_eq!(rows[0].1.title(), item.metadata_label);
        assert_eq!(rows[1].1.title(), "aws 'sts' 'get-caller-identity'");
    }

    #[test]
    fn quick_action_loading_and_empty_notices_are_visible_but_not_actionable() {
        let mut palette = CommandPalette::new();
        palette.enter_action_search(Vec::new(), String::new());
        assert_eq!(
            palette.filtered_rows()[0].1.title(),
            "Loading Quick Actions…"
        );
        assert!(palette.get_selected_action_item_id().is_none());
        assert!(palette.get_selected_action().is_none());

        palette.update_action_items(Vec::new(), "No matching Quick Actions".into());
        assert_eq!(
            palette.filtered_rows()[0].1.title(),
            "No matching Quick Actions"
        );
        assert!(palette.get_selected_action_item_id().is_none());
    }

    #[test]
    fn first_run_guidance_is_one_row_per_line_and_never_actionable() {
        use automexia_ui_model::quick_actions::{empty_list_notice, EmptyListReason};
        let mut palette = CommandPalette::new();
        palette.enter_action_search(Vec::new(), String::new());
        palette.update_action_items(
            Vec::new(),
            empty_list_notice(EmptyListReason::NothingSaved),
        );
        let rows = palette.filtered_rows();
        let notices: Vec<&str> = rows
            .iter()
            .filter(|(_, row)| matches!(row, PaletteRow::QuickActionNotice { .. }))
            .map(|(_, row)| row.title())
            .collect();
        assert_eq!(notices.len(), 2);
        assert!(notices[0].contains("Save a command"), "{notices:?}");
        assert!(notices[1].contains("Nothing runs"), "{notices:?}");
        // Guidance precedes every control and is never an activation target...
        assert!(matches!(rows[0].1, PaletteRow::QuickActionNotice { .. }));
        assert!(!rows[0].1.is_interactive());
        assert!(palette.get_selected_action_item_id().is_none());
        // ...so the highlight starts on the first choice.
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("new-action")
        );
        // A user who moved to another control keeps their place on refresh.
        palette.move_selection_down();
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("starters")
        );
        palette.update_action_items(
            Vec::new(),
            empty_list_notice(EmptyListReason::NothingSaved),
        );
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("starters")
        );
    }

    #[test]
    fn the_list_offers_what_can_be_done_now_and_search_offers_everything() {
        let mut palette = CommandPalette::new();
        palette.enter_action_search(Vec::new(), String::new());
        palette.update_action_items(Vec::new(), "No matching Quick Actions".into());
        let controls = |palette: &CommandPalette| -> Vec<String> {
            palette
                .filtered_rows()
                .iter()
                .filter_map(|(_, row)| match row {
                    PaletteRow::ActionControl { id, .. } if !id.is_empty() => {
                        Some((*id).to_owned())
                    }
                    _ => None,
                })
                .collect()
        };
        palette.set_home_state(HomeState {
            has_saved: false,
            has_run: false,
            has_last_command: false,
        });
        assert_eq!(
            controls(&palette),
            ["new-action", "starters", "share", "help"]
        );
        palette.set_home_state(HomeState {
            has_saved: true,
            has_run: true,
            has_last_command: true,
        });
        assert_eq!(
            controls(&palette),
            [
                "save-last",
                "new-action",
                "starters",
                "manage",
                "share",
                "help",
                "progress"
            ]
        );

        for (query, id) in [
            ("how quick", "help"),
            ("new workflow", "new-workflow"),
            ("edit or delete", "manage"),
        ] {
            palette.set_query(query.into());
            assert_eq!(
                palette.selected_action_control().as_deref(),
                Some(id),
                "{query}"
            );
        }
    }

    #[test]
    fn a_search_always_ends_with_an_offer_to_save_what_was_typed() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_search(Vec::new(), String::new());
        palette.update_action_items(Vec::new(), "No matching Quick Actions".into());
        palette.set_query("docker compose logs -f".into());
        // Nothing matches, so the offer is what Enter takes.
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("save-search")
        );
        let rows = palette.filtered_rows();
        assert_eq!(
            rows.last().map(|(_, row)| row.shortcut()),
            Some("docker compose logs -f")
        );
        drop(rows);

        // With a match, the match comes first and the offer stays last.
        palette.update_action_items(
            vec![QuickActionListItem::new(
                "docker.logs".into(),
                "Docker logs".into(),
                String::new(),
                "Global user".into(),
                QuickActionRisk::ReadOnly,
                0,
            )],
            String::new(),
        );
        palette.set_query("docker logs".into());
        assert_eq!(
            palette.get_selected_action_item_id().as_deref(),
            Some("docker.logs")
        );
        palette.set_query(String::new());
        assert!(!palette.filtered_rows().iter().any(|(_, row)| matches!(
            row,
            PaletteRow::ActionControl {
                id: "save-search",
                ..
            }
        )));
    }

    #[test]
    fn keys_are_written_as_on_a_keyboard_however_they_were_configured() {
        assert!(is_key_label("ctrl+shift+e") && is_key_label("Ctrl+N"));
        assert!(is_key_label("Esc") && !is_key_label("git status"));
        assert!(!is_key_label("c++ --version") && !is_key_label(""));
        assert_eq!(readable_keys("ctrl+shift+e"), "Ctrl+Shift+E");
        assert_eq!(readable_keys("Ctrl+N"), "Ctrl+N");
        assert_eq!(readable_keys("Enter"), "Enter");
    }

    #[test]
    fn the_list_opens_on_the_first_action_unless_the_person_moved() {
        let item = |id: &str| {
            QuickActionListItem::new(
                id.into(),
                id.into(),
                String::new(),
                "Global user".into(),
                QuickActionRisk::Mutating,
                0,
            )
        };
        let items = || vec![item("a"), item("b"), item("c")];
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_search(Vec::new(), String::new());
        let home = HomeState {
            has_last_command: true,
            ..HomeState::default()
        };
        // The choices below the list are there first, while actions are loading.
        palette.set_home_state(home);
        palette.update_action_items(items(), String::new());
        assert_eq!(palette.get_selected_action_item_id().as_deref(), Some("a"));

        // A search starts again at its best match.
        palette.set_query("b".into());
        palette.update_action_items(vec![item("b"), item("a")], String::new());
        assert_eq!(palette.get_selected_action_item_id().as_deref(), Some("b"));

        // A row the person went to is kept when the same list arrives again.
        palette.move_selection_down();
        palette.update_action_items(vec![item("b"), item("a")], String::new());
        palette.update_action_items(vec![item("b"), item("a")], String::new());
        assert_eq!(palette.get_selected_action_item_id().as_deref(), Some("a"));
    }

    #[test]
    fn a_search_offers_only_the_choices_that_have_its_words() {
        assert!(has_every_word("Import and export", ""));
        assert!(has_every_word("Import and export", "export imp"));
        assert!(!has_every_word("Import and export", "pod"));
        assert!(!has_every_word("Import and export", "import pod"));
    }

    #[test]
    fn pinned_actions_have_their_own_group_until_a_search_mixes_them() {
        let item = |id: &str, pinned| {
            QuickActionListItem::new(
                id.into(),
                id.into(),
                String::new(),
                "Global user".into(),
                QuickActionRisk::Mutating,
                0,
            )
            .with_pin(pinned)
        };
        let titles = |items: Vec<QuickActionListItem>, query: &str| {
            let mut palette = CommandPalette::new();
            palette.set_enabled(true);
            palette.enter_action_search(Vec::new(), query.into());
            palette.update_action_items(items, String::new());
            let rows = palette.filtered_rows();
            let titles = rows.iter().map(|(_, row)| row.title().to_owned());
            titles.take(5).collect::<Vec<_>>()
        };
        let mixed = || vec![item("a", true), item("b", false), item("c", false)];
        assert_eq!(
            titles(mixed(), ""),
            ["Pinned", "a", "Your actions", "b", "c"]
        );
        assert_eq!(titles(mixed(), "x")[..3], ["a", "b", "c"]);
        let all = vec![item("a", true), item("b", true)];
        assert_eq!(titles(all, "")[..3], ["Pinned", "a", "b"]);
        let none = vec![item("a", false), item("b", false)];
        assert_eq!(titles(none, "")[..3], ["Your actions", "a", "b"]);
    }

    #[test]
    fn only_the_mark_at_the_end_of_an_action_row_opens_its_page() {
        let size = (1100.0, 720.0, 1.0);
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_search(Vec::new(), String::new());
        let (x, _, width, _, _) = palette.palette_rect_for_count(
            size.0,
            size.1,
            size.2,
            palette.filtered_rows().len(),
        );
        let end = x + width - PALETTE_PADDING;
        assert!(palette.details_mark_hit(end - 1.0, size));
        assert!(palette.details_mark_hit(end - DETAILS_MARK_WIDTH + 1.0, size));
        assert!(!palette.details_mark_hit(end - DETAILS_MARK_WIDTH - 1.0, size));
        assert!(!palette.details_mark_hit(x + width / 2.0, size));
        // Everywhere else the whole row does one thing.
        palette.enter_action_page("Page".into(), Vec::new());
        assert!(!palette.details_mark_hit(end - 1.0, size));
    }

    #[test]
    fn a_page_says_why_a_command_is_shown_before_it_is_used() {
        use automexia_ui_model::quick_use::ReviewReason;
        let page = |reason| {
            let mut palette = CommandPalette::new();
            palette.set_enabled(true);
            palette.enter_action_review(
                QuickActionReviewView::new(
                    "act".into(),
                    "Logs".into(),
                    "kubectl logs web".into(),
                    QuickActionRisk::ReadOnly,
                    automexia_ui_model::quick_actions::QuickActionMode::Insert,
                )
                .with_reason(reason),
            );
            let rows = palette.filtered_rows();
            let titles = rows.iter().map(|(_, row)| row.title().to_owned());
            titles.collect::<Vec<_>>()
        };
        let full_screen = page(Some(ReviewReason::FullScreen));
        assert!(full_screen
            .iter()
            .any(|title| title == "A full-screen program is open. This types into it."));
        assert!(page(None)
            .iter()
            .any(|title| title == "Nothing runs until you press Enter yourself."));
    }

    #[test]
    fn a_saved_action_is_highlighted_once_the_list_shows_it() {
        let item = |id: &str| {
            QuickActionListItem::new(
                id.into(),
                id.into(),
                String::new(),
                "Global user".into(),
                QuickActionRisk::Mutating,
                0,
            )
        };
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_search(Vec::new(), String::new());
        let items: Vec<_> = (0..40).map(|index| item(&format!("a{index}"))).collect();
        palette.update_action_items(items, String::new());
        palette.focus_action_item("a30");
        assert_eq!(
            palette.get_selected_action_item_id().as_deref(),
            Some("a30")
        );
        let visible =
            palette.scroll_offset..palette.scroll_offset + palette.visible_results;
        assert!(visible.contains(&palette.selected_index));
        palette.focus_action_item("gone");
        assert_eq!(
            palette.get_selected_action_item_id().as_deref(),
            Some("a30")
        );
    }

    #[test]
    fn a_form_keeps_its_value_on_enter_and_replaces_it_on_typing() {
        use automexia_ui_model::quick_save;
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_form(
            "Name this Quick Action".into(),
            "git status".into(),
            quick_save::name_entry_controls(&quick_save::NameEntry {
                command: "git status",
                only_shell: Some("Bash"),
                ..quick_save::NameEntry::default()
            }),
        );
        assert!(palette.is_action_text());
        assert_eq!(palette.query, "git status");
        // Typing starts a new name; the command stays listed, unfiltered.
        assert_eq!(palette.action_query_prefix(), "");
        palette.set_query("Status".into());
        assert_eq!(palette.action_query_prefix(), "Status");
        let titles: Vec<&str> = palette
            .filtered_rows()
            .iter()
            .map(|(_, row)| row.title())
            .collect();
        assert!(titles.contains(&"git status"));
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some(quick_save::ACCEPT_TEXT_CONTROL_ID)
        );
        palette.move_selection_down();
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some(quick_save::CHANGE_COMMAND_CONTROL_ID)
        );
        // An empty field is not "selected", and a plain field has its one row.
        palette.enter_action_form(
            "Type the command to save".into(),
            String::new(),
            quick_save::command_entry_controls(&quick_save::CommandEntry::default()),
        );
        assert!(!palette.action_query_selected());
        palette.enter_action_text("Name".into(), "Example".into());
        assert!(!palette.action_query_selected());
        assert_eq!(palette.filtered_rows().len(), 1);
    }

    #[test]
    fn headings_and_text_are_never_highlighted_clicked_or_announced_as_choices() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_search(Vec::new(), String::new());
        palette.update_action_items(
            vec![QuickActionListItem::new(
                "git.status".into(),
                "Git status".into(),
                String::new(),
                "Global user".into(),
                QuickActionRisk::ReadOnly,
                0,
            )
            .with_command("git status")],
            String::new(),
        );
        let rows = palette.filtered_rows();
        assert_eq!(rows[0].1.look(), RowLook::Heading);
        assert_eq!(rows[1].1.look(), RowLook::Button);
        assert_eq!(rows[1].1.shortcut(), "git status");
        assert_eq!(palette.selected_index, 1);

        let dimensions = (1280.0, 800.0, 1.0);
        let (px, py, width, _, _) = palette.palette_rect(1280.0, 800.0, 1.0);
        let row_y = |index: usize| {
            py + PALETTE_PADDING
                + INPUT_HEIGHT
                + SEPARATOR_HEIGHT
                + RESULTS_MARGIN_TOP
                + RESULT_ITEM_HEIGHT * (index as f32 + 0.5)
        };
        let x = px + width / 2.0;
        assert_eq!(palette.hit_test(x, row_y(0), 1280.0, 800.0, 1.0), Ok(None));
        assert_eq!(
            palette.hit_test(x, row_y(1), 1280.0, 800.0, 1.0),
            Ok(Some(1))
        );
        assert!(!palette.is_pointer_target(x, row_y(0), dimensions));
        assert!(palette.is_pointer_target(x, row_y(1), dimensions));
        // Release notes are read, not clicked, so they never show a hand.
        let mut notes = CommandPalette::new();
        notes.set_enabled(true);
        notes.enter_whats_new_mode(vec![NoteLine {
            text: "Quicker starts.".to_owned(),
            heading: false,
        }]);
        assert!(!notes.is_pointer_target(x, row_y(0), dimensions));
        // Pointing at a heading leaves the highlight where it was.
        assert!(!palette.hover(x, row_y(0), 1280.0, 800.0, 1.0));
        assert_eq!(palette.selected_index, 1);
        // Up from the first action has nowhere to go.
        palette.move_selection_up();
        assert_eq!(palette.selected_index, 1);
        // Down passes over the next heading to the next choice.
        palette.move_selection_down();
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("new-action")
        );

        let surface = palette.accessibility_surface(dimensions);
        let selected: Vec<_> = surface
            .elements
            .iter()
            .filter(|item| item.node.is_selected() == Some(true))
            .collect();
        assert_eq!(selected.len(), 1);
        assert!(surface
            .elements
            .iter()
            .any(|item| item.node.role() == accesskit::Role::Heading
                && item.node.is_selected().is_none()));
    }

    #[test]
    fn the_escape_badge_is_a_click_target() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        for scale in [1.0, 1.5, 2.0] {
            let dimensions = (1280.0 * scale, 800.0 * scale, scale);
            let (px, py, width, _, _) =
                palette.palette_rect(dimensions.0, dimensions.1, scale);
            let x = px + width - PALETTE_PADDING - 10.0 - ESC_BADGE_WIDTH / 2.0;
            let y = py + PALETTE_PADDING + 22.0;
            assert!(palette.esc_click_hit(x, y, dimensions), "{scale}");
            assert!(!palette.esc_click_hit(x - ESC_BADGE_WIDTH, y, dimensions));
            assert!(!palette.esc_click_hit(x, y + INPUT_HEIGHT, dimensions));
        }
        palette.set_enabled(false);
        assert!(!palette.esc_click_hit(0.0, 0.0, (1280.0, 800.0, 1.0)));
    }

    #[test]
    fn a_page_of_text_opens_at_its_first_line_and_can_be_read_to_the_end() {
        use automexia_ui_model::quick_actions::help_controls;
        let mut palette = CommandPalette::new();
        let rows = help_controls();
        assert!(rows.len() > MAX_VISIBLE_RESULTS, "the page needs scrolling");
        palette.enter_action_page("How Quick Actions work".into(), rows);
        palette.focus_action_control(None);
        assert_eq!(palette.scroll_offset, 0);
        assert!(palette.selected_action_control().is_none());
        // Searching the page and clearing the search leaves it at its start.
        palette.set_query("back".into());
        palette.set_query(String::new());
        assert_eq!(palette.scroll_offset, 0);
        for _ in 0..20 {
            palette.move_selection_down();
        }
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("back-to-list")
        );
        for _ in 0..20 {
            palette.move_selection_up();
        }
        assert_eq!(palette.scroll_offset, 0);
    }

    #[test]
    fn a_very_long_command_can_be_read_from_the_keyboard_before_it_is_used() {
        let command = format!("kubectl 'logs' '{}'", "pod-".repeat(200));
        let mut palette = CommandPalette::new();
        palette.enter_action_review(QuickActionReviewView::new(
            "k.logs".into(),
            "Show logs".into(),
            command,
            QuickActionRisk::ReadOnly,
            automexia_ui_model::quick_actions::QuickActionMode::Insert,
        ));
        // The operation is in view and highlighted, the start of the command is not.
        assert_eq!(
            palette.get_review_choice(),
            Some(QuickActionReviewChoice::Insert)
        );
        assert!(palette.scroll_offset > 0);
        for _ in 0..40 {
            palette.move_selection_up();
        }
        assert_eq!(palette.scroll_offset, 0);
        assert!(
            palette.get_review_choice().is_none(),
            "reading, not choosing"
        );
        for _ in 0..40 {
            palette.move_selection_down();
        }
        assert!(palette.get_review_choice().is_some());
    }

    #[test]
    fn action_page_semantics_name_its_status_line() {
        use automexia_ui_model::quick_actions::QuickActionControl as Control;
        let mut palette = CommandPalette::new();
        palette.enter_action_page(
            "Workflow: fixture".into(),
            vec![Control::new("", "Workflow complete.", "")],
        );
        let summary = palette.accessibility_summary().unwrap();
        assert!(summary.contains("; status Workflow complete.; query focused"));
    }

    #[test]
    fn focus_skips_explanatory_rows_and_keeps_a_toggled_control_selected() {
        use automexia_ui_model::quick_actions::QuickActionControl as Control;
        let mut palette = CommandPalette::new();
        palette.enter_action_page(
            "Edit Quick Action".into(),
            vec![
                Control::new("", "Name it, add the command, then Save.", ""),
                Control::new("name", "Name", "Required"),
                Control::new("risk", "Risk level", "Mutating"),
                Control::new("save", "Save", "Ctrl+S"),
            ],
        );
        // A page opens past its explanation, on the first choice.
        assert_eq!(palette.selected_action_control().as_deref(), Some("name"));
        palette.focus_action_control(None);
        assert_eq!(palette.selected_action_control().as_deref(), Some("name"));
        palette.focus_action_control(Some("risk"));
        assert_eq!(palette.selected_action_control().as_deref(), Some("risk"));
        // A control that no longer exists falls back to the first actionable one.
        palette.focus_action_control(Some("gone"));
        assert_eq!(palette.selected_action_control().as_deref(), Some("name"));
    }

    #[test]
    fn a_page_after_a_text_field_still_starts_at_its_first_row() {
        use automexia_ui_model::quick_actions::QuickActionControl as Control;
        let mut palette = CommandPalette::new();
        // Drawing a one-row text field caps the measured row count at one.
        palette.enter_action_text("Action name".into(), String::new());
        palette.visible_results = 1;
        let mut controls = vec![Control::new("", "Name it, then Save.", "")];
        controls.extend(
            (0..10).map(|i| Control::new(format!("c{i}"), format!("Row {i}"), "")),
        );
        palette.enter_action_page("Edit Quick Action".into(), controls);
        palette.focus_action_control(Some("c0"));
        assert_eq!(palette.selected_action_control().as_deref(), Some("c0"));
        assert_eq!(
            palette.scroll_offset, 0,
            "the explanation above the highlighted row must stay visible"
        );
    }

    #[test]
    fn trailing_label_budget_is_proportional_and_bounded() {
        assert_eq!(trailing_label_max_width(100.0), 42.0);
        assert!((trailing_label_max_width(300.0) - 126.0).abs() < 0.001);
        assert_eq!(trailing_label_max_width(1_000.0), 220.0);
        for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(trailing_label_max_width(invalid), 0.0);
        }
    }

    #[test]
    fn readable_key_labels_keep_action_space_at_fractional_scales() {
        use rio_backend::sugarloaf::{
            font::{constants, FontData, FontLibrary, FontLibraryData},
            text::Text,
        };
        use std::sync::Arc;
        let mut data = FontLibraryData::default();
        data.insert(
            FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap(),
        );
        let fonts = FontLibrary {
            inner: Arc::new(parking_lot::RwLock::new(data)),
        };
        let mut text = Text::new(&fonts);
        text.init_cpu();
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0, 4.0] {
            text.set_scale_factor(scale);
            let options = DrawOpts {
                font_size: SHORTCUT_FONT_SIZE,
                ..Default::default()
            };
            for width in [200.0, 280.0, 576.0, 7680.0] {
                for label in [
                    "Enter",
                    "Alt+Shift+J",
                    "Ctrl+Shift+PageDown",
                    "Read-only · Example context",
                    "⌘⇧ → e\u{301}",
                ] {
                    let before = label.to_owned();
                    let budget = trailing_label_max_width(width);
                    let fitted = crate::renderer::text_fit::fit_end(
                        label,
                        budget,
                        "…",
                        |candidate, _| text.measure(candidate, &options),
                    );
                    let advance = text.measure(&fitted.display, &options);
                    assert!(advance <= budget);
                    assert!(
                        advance + 30.0 + 50.0 < width,
                        "retain room for the action label"
                    );
                    assert_eq!(
                        label, before,
                        "display fitting cannot change accessible shortcut text"
                    );
                }
            }
        }
    }

    #[test]
    fn review_requires_an_explicit_operation_and_keeps_exact_command_visible() {
        let mut palette = CommandPalette::new();
        palette.enter_action_review(QuickActionReviewView::new(
            "git.status".into(),
            "Git status".into(),
            "git 'status'".into(),
            QuickActionRisk::ReadOnly,
            automexia_ui_model::quick_actions::QuickActionMode::Insert,
        ));
        assert_eq!(
            palette.get_review_choice(),
            Some(QuickActionReviewChoice::Insert)
        );
        // The command above is text: Up leaves the highlight on the operation.
        palette.move_selection_up();
        assert_eq!(
            palette.get_review_choice(),
            Some(QuickActionReviewChoice::Insert)
        );
        assert_eq!(palette.filtered_rows()[0].1.title(), "git 'status'");
    }

    #[test]
    fn unavailable_review_has_no_insert_or_copy_choice() {
        let mut palette = CommandPalette::new();
        palette.enter_action_review(QuickActionReviewView::new(
            "blocked".into(),
            "Blocked".into(),
            "exact launch remains disabled".into(),
            QuickActionRisk::Privileged,
            automexia_ui_model::quick_actions::QuickActionMode::Unavailable,
        ));
        assert_eq!(palette.filtered_rows().len(), 1);
        assert!(palette.get_review_choice().is_none());
    }

    #[test]
    fn a_long_command_is_shown_whole_and_the_operation_stays_focused() {
        let command = format!("kubectl 'logs' '{}'", "pod-".repeat(60));
        let mut palette = CommandPalette::new();
        palette.enter_action_review(QuickActionReviewView::new(
            "k.logs".into(),
            "Show logs".into(),
            command.clone(),
            QuickActionRisk::ReadOnly,
            automexia_ui_model::quick_actions::QuickActionMode::Insert,
        ));
        let rows = palette.filtered_rows();
        // The context label would cut the first piece, so it leads on its own row.
        assert_eq!(rows[0].1.title(), "Exact command");
        let shown: String = rows
            .iter()
            .skip(1)
            .filter_map(|(_, row)| match row {
                PaletteRow::ReviewCommand { command, context } => {
                    assert!(context.is_empty(), "a piece shares its row with no label");
                    Some(*command)
                }
                _ => None,
            })
            .collect();
        assert_eq!(shown, command, "no part of the command may be cut off");
        // The command is several rows, yet the highlighted row is still the
        // choice to insert it, never one of the lines of text above.
        assert!(rows.len() > 3);
        assert_eq!(
            palette.get_review_choice(),
            Some(QuickActionReviewChoice::Insert)
        );
        palette.move_selection_up();
        assert_eq!(
            palette.get_review_choice(),
            Some(QuickActionReviewChoice::Insert)
        );
    }

    #[test]
    fn an_unavailable_reason_is_shown_in_full_one_line_per_row() {
        let reason = "This action needs another folder. Change folder in the shell, or use an action that runs where you are.";
        let mut palette = CommandPalette::new();
        palette.enter_action_review(QuickActionReviewView::new(
            "blocked".into(),
            "Blocked".into(),
            reason.into(),
            QuickActionRisk::Mutating,
            automexia_ui_model::quick_actions::QuickActionMode::Unavailable,
        ));
        let rows = palette.filtered_rows();
        assert!(rows.len() >= 2);
        let words: Vec<&str> = rows
            .iter()
            .filter_map(|(_, row)| match row {
                PaletteRow::QuickActionNotice { message } => Some(*message),
                _ => None,
            })
            .collect();
        assert_eq!(words.join(" "), reason);
        assert!(palette.get_review_choice().is_none());
    }

    #[test]
    fn palette_query_is_bounded_and_rejects_controls() {
        let mut palette = CommandPalette::new();
        palette.set_query("safe".into());
        palette.set_query("x".repeat(MAX_PALETTE_QUERY_BYTES + 1));
        assert_eq!(palette.query, "safe");
        palette.set_query("unsafe\nquery".into());
        assert_eq!(palette.query, "safe");
    }
}
