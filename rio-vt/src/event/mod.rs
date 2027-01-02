pub mod sync;

/// Encode literal input with the active Windows keyboard layout. Reused by
/// reviewed command input and native fixtures; ordinary paste is unchanged.
/// https://github.com/microsoft/terminal/blob/main/src/terminal/input/terminalInput.cpp
#[cfg(windows)]
pub fn win32_text_input(text: &str) -> Vec<u8> {
    use std::fmt::Write;
    use windows_sys::Win32::System::Console::{
        LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, SHIFT_PRESSED,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, VkKeyScanW, MAPVK_VK_TO_VSC,
    };
    let mut bytes = String::with_capacity(text.len().saturating_mul(36));
    for unicode in text.encode_utf16() {
        // SAFETY: Scalar layout lookup; no pointers or retained resources.
        // Unmappable Unicode (including surrogate halves) uses VK=0.
        let mapped = unsafe { VkKeyScanW(unicode) };
        let (key, state) = if mapped == -1 {
            (0_u16, 0_u32)
        } else {
            let mapped = mapped as u16;
            let modifiers = (mapped >> 8) as u8;
            let state = if modifiers & 1 != 0 { SHIFT_PRESSED } else { 0 }
                | if modifiers & 2 != 0 {
                    LEFT_CTRL_PRESSED
                } else {
                    0
                }
                | if modifiers & 4 != 0 {
                    LEFT_ALT_PRESSED
                } else {
                    0
                };
            (mapped & 0xff, state)
        };
        // SAFETY: Scalar virtual-key lookup; no memory or handle ownership.
        let scan = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC) } & 0xff;
        let _ = write!(
            bytes,
            "\x1b[{key};{scan};{unicode};1;{state};1_\x1b[{key};{scan};0;0;{state};1_"
        );
    }
    bytes.into_bytes()
}

use crate::ansi::graphics::UpdateQueues;
use crate::clipboard::ClipboardType;
use crate::config::colors::ColorRgb;
use crate::crosswords::grid::Scroll;
use crate::crosswords::pos::{Direction, Pos};
use crate::crosswords::search::{Match, RegexSearch, SearchOptions};
use crate::error::RioError;
#[cfg(feature = "rio-window")]
use rio_window::event::Event as RioWindowEvent;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::sync::Arc;

#[cfg(feature = "rio-window")]
use rio_window::event_loop::EventLoopProxy;

/// The core's own window identifier. `rio-vt` never aliases this to a
/// windowing crate's type: it is always a plain id, so the terminal core
/// stays independent of `rio-window`. With the `rio-window` feature,
/// `From` conversions bridge to/from `rio_window::window::WindowId` at the
/// frontend boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(u64);

impl From<u64> for WindowId {
    fn from(id: u64) -> Self {
        WindowId(id)
    }
}

impl From<WindowId> for u64 {
    fn from(id: WindowId) -> Self {
        id.0
    }
}

#[cfg(feature = "rio-window")]
impl From<WindowId> for rio_window::window::WindowId {
    fn from(id: WindowId) -> Self {
        rio_window::window::WindowId::from(id.0)
    }
}

#[cfg(feature = "rio-window")]
impl From<rio_window::window::WindowId> for WindowId {
    fn from(id: rio_window::window::WindowId) -> Self {
        WindowId(u64::from(id))
    }
}

/// Terminal viewport size, in cells and in pixels.
///
/// Owned by the core so the event model does not name the PTY layer's type
/// for four integers; the PTY driver converts at its own boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowSize {
    pub rows: u16,
    pub cols: u16,
    pub width: u16,
    pub height: u16,
}

#[cfg(feature = "pty")]
impl From<WindowSize> for teletypewriter::WinsizeBuilder {
    fn from(size: WindowSize) -> Self {
        Self {
            rows: size.rows,
            cols: size.cols,
            width: size.width,
            height: size.height,
        }
    }
}

#[derive(Debug, Clone)]
pub enum RioEventType {
    Rio(RioEvent),
    Frame,
    // Message(Message),
}

#[derive(Debug)]
pub enum Msg {
    /// Data that should be written to the PTY.
    Input(Cow<'static, [u8]>),

    /// What the terminal answers a program's query with, or reports by itself.
    /// Written like input, but nobody typed it.
    Reply(Cow<'static, [u8]>),

    /// Physical Enter on a Windows host shell, eligible for an advisory WSL check.
    #[cfg(windows)]
    HostEnter(Cow<'static, [u8]>),

    /// Paste text whose terminal-mode-dependent encoding belongs to this PTY worker.
    Paste(PasteRequest),

    /// A local CMD edit, validated by the grid owner immediately before delivery.
    CmdWordDelete(crate::crosswords::command_actions::CmdWordDeleteReceipt),

    Shutdown,

    Resize(WindowSize),
}

/// One bounded, route-owned paste. It is consumed by the receiving PTY worker.
#[derive(Debug)]
pub struct PasteRequest {
    pub(crate) text: String,
    pub(crate) bracketed: bool,
    #[cfg_attr(
        not(windows),
        allow(dead_code, reason = "only the Windows back end reads this")
    )]
    pub(crate) reviewed_command: bool,
    // Only explicit workflow submissions need a receipt. Keep it out of line
    // so ordinary PTY messages and their send errors stay compact.
    pub(crate) reviewed_submission:
        Option<Box<crate::crosswords::command_actions::WorkflowPrompt>>,
    pub(crate) review_destination: Option<crate::crosswords::PasteDestination>,
}

impl PasteRequest {
    pub const MAX_BYTES: usize = 1024 * 1024;

    pub fn new(text: &str, bracketed: bool) -> Option<Self> {
        (text.len() <= Self::MAX_BYTES)
            .then(|| Self::from_text(text.to_owned(), bracketed))
    }

    /// Share normalized line endings and filtered text between clipboard
    /// review and PTY delivery. Tabs and line breaks remain available to paste.
    pub fn from_clipboard(text: String) -> Option<Self> {
        if text.len() > Self::MAX_BYTES {
            return None;
        }
        // Retain the clipboard allocation when the text is already canonical.
        if !text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
        {
            return Some(Self::from_text(text, true));
        }

        let mut normalized = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\r' => {
                    let _ = chars.next_if_eq(&'\n');
                    normalized.push('\n');
                }
                '\n' | '\t' => normalized.push(ch),
                ch if !ch.is_control() => normalized.push(ch),
                _ => {}
            }
        }
        Some(Self::from_text(normalized, true))
    }

    fn from_text(text: String, bracketed: bool) -> Self {
        Self {
            text,
            bracketed,
            reviewed_command: false,
            reviewed_submission: None,
            review_destination: None,
        }
    }

    /// Record the input surface shown in a clipboard review. No text or
    /// shell-provided identifiers are retained by this guard.
    pub fn guard_clipboard_review(
        &mut self,
        destination: crate::crosswords::PasteDestination,
    ) {
        self.review_destination = Some(destination);
    }

    pub fn is_for_terminal(
        &self,
        terminal: &crate::crosswords::Crosswords<impl EventListener>,
    ) -> bool {
        self.review_destination
            .is_none_or(|expected| expected == terminal.paste_destination())
    }

    /// Reviewed one-line command insertion, without Enter. Unlike clipboard
    /// paste, this command may be encoded as literal Windows key records.
    pub fn reviewed_action_insert(text: &str) -> Option<Self> {
        if text.len() > 65_536 || text.chars().any(|c| c.is_control()
            || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) { return None; }
        Some(Self {
            text: text.to_owned(),
            bracketed: true,
            reviewed_command: true,
            reviewed_submission: None,
            review_destination: None,
        })
    }

    /// Explicit Run only. Ordinary paste and insertion can never acquire this
    /// submission flag. The PTY worker revalidates the one-use input receipt.
    pub fn reviewed_workflow_command(
        text: &str,
        prompt: crate::crosswords::command_actions::WorkflowPrompt,
    ) -> Option<Self> {
        if text.trim().is_empty() || text.len() > 4096 || text.chars().any(|c| c.is_control()
            || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
            return None;
        }
        Some(Self {
            text: text.to_owned(),
            bracketed: true,
            reviewed_command: true,
            reviewed_submission: Some(Box::new(prompt)),
            review_destination: None,
        })
    }

    /// The same text for one more pane, when what is typed goes to several. What
    /// belongs to one exact pane is not repeated: a reviewed destination is left
    /// behind, and a command approved for one prompt has no copy at all.
    pub fn for_another_pane(&self) -> Option<Self> {
        self.reviewed_submission.is_none().then(|| Self {
            reviewed_command: self.reviewed_command,
            ..Self::from_text(self.text.clone(), self.bracketed)
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_bracketed_request(&self) -> bool {
        self.bracketed
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum ClickState {
    None,
    Click,
    DoubleClick,
    TripleClick,
}

/// Terminal damage hint — coarse signal for the renderer's update path.
/// The actual per-row decision lives on the snapshot's `Row::dirty`
/// (post-`snapshot_visible`); this enum just gates `update` itself
/// (skip vs incremental vs full rebuild). Variants:
/// - `Noop` — no terminal-side change worth rendering for
/// - `Full` — global state changed (resize, palette, mode flip),
///   force a full rebuild even if no individual row is dirty
/// - `Partial` — at least one row's content changed; the snapshot's
///   per-row dirty bits identify which rows
/// - `CursorOnly` — cursor moved/blinked, no cell content changed
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TerminalDamage {
    /// Nothing changed — skip rendering entirely
    #[default]
    Noop,
    /// The entire terminal needs to be redrawn
    Full,
    /// At least one row changed; consult per-row dirty bits
    Partial,
    /// Only the cursor position has changed
    CursorOnly,
}

/// Application-level font preference request. The core carries the typed
/// request but never performs filesystem work or chooses persistence policy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontSizeRequest {
    Set(f32),
    Reset,
}

/// Explicit selection made in the Windows WSL setup dialog.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WslSetupChoice {
    #[default]
    Dismiss,
    InstallBash,
    InstallEza,
}

#[derive(Clone)]
pub enum RioEvent {
    PrepareRender(u64),
    PrepareRenderOnRoute(u64, usize),
    PrepareUpdateConfig,
    /// New terminal content available.
    Render,
    /// New terminal content available per route.
    RenderRoute(usize),
    /// Terminal content changed — lightweight notification (no damage payload).
    /// Damage stays in the terminal; renderer extracts it when it locks.
    TerminalDamaged(usize),
    /// Graphics update available from terminal.
    UpdateGraphics {
        route_id: usize,
        queues: UpdateQueues,
    },
    /// A pane's Glyph Protocol registry just became live (first
    /// `register` after session start, or first register following
    /// a clear-all). Frontend installs it into the font library so
    /// subsequent renders consult it. Fires at most once per
    /// (route_id × registry-arc) pair; the registry is Arc-shared,
    /// so further `register`/`clear` mutations made through the
    /// existing handle are visible without re-firing.
    #[cfg(feature = "graphics")]
    GlyphProtocolInstalled {
        route_id: usize,
        registry: rio_graphics::glyph::glyph_registry::GlyphRegistry,
    },
    /// A `q` (query) request arrived from the PTY in `route_id`. The
    /// frontend computes the four-state status — System and/or
    /// Glossary coverage — by consulting both `FontLibrary` (system
    /// fonts) and the per-route glyph registry, then writes the
    /// formatted reply back to the same pane's PTY. Asynchronous
    /// because the dispatcher (in rio-backend) doesn't have access
    /// to the FontLibrary; the frontend does.
    GlyphProtocolQuery {
        route_id: usize,
        cp: u32,
    },
    Paste,
    /// A worker finished saving the clipboard picture a pane asked to paste.
    /// Carries nothing: the window holds the result.
    ClipboardPictureSaved,
    Copy(String),
    UpdateFontSize(FontSizeRequest),
    /// Notification only: the application retains the bounded edit request.
    ApplyShortcutEdit,
    OpenSettings,
    OpenCustomizations,
    OpenTerminalAppearance,
    OpenThemeGallery,
    RestorePreviousSession,
    OpenProfiles,
    /// A host Enter submitted the visible bare WSL command on this route.
    /// Contains no terminal data and grants no installation authority.
    #[cfg(windows)]
    WslSetupHint {
        route: usize,
        receipt: crate::crosswords::command_actions::WslSetupReceipt,
    },
    #[cfg(windows)]
    WslSetupResponse {
        route: usize,
        choice: WslSetupChoice,
    },
    /// A host Enter submitted exactly `wsl --shutdown` at an integrated
    /// Windows prompt. Contains no terminal data; it only lets the application
    /// release what it keeps running in WSL before the command stops it.
    #[cfg(any(windows, test))]
    WslShutdown,
    ExtensionInventoryChanged,
    /// The questions extensions ask changed. Carries nothing: the application
    /// reads them from its worker.
    DecisionsChanged,
    /// The person answered a question shown in this window.
    DecisionAnswered {
        provider: usize,
        card: u64,
        allow: bool,
    },
    PreferencesWritten,
    Scroll(Scroll),
    ToggleFullScreen,
    ToggleAppearanceTheme,
    Minimize(bool),
    Hide,
    HideOtherApplications,
    UpdateConfig,
    CreateWindow,
    ToggleQuake,
    CloseWindow,
    CreateNativeTab(Option<String>),
    CreateConfigEditor,
    SelectNativeTabByIndex(usize),
    SelectNativeTabLast,
    SelectNativeTabNext,
    SelectNativeTabPrev,

    ReportToAssistant(RioError),

    /// Grid has changed possibly requiring a mouse cursor shape change.
    MouseCursorDirty,

    /// Window title change.
    Title(String),

    /// Window title change.
    TitleWithSubtitle(String, String),

    /// Reset to the default window title.
    ResetTitle,

    /// A program in the panel identified by `route_id` asked to replace the
    /// clipboard with OSC 52. Sent only while the user allows such writes.
    ClipboardStore(usize, ClipboardType, String),

    /// Request to write the contents of the clipboard to the PTY.
    ///
    /// `route_id` identifies the panel that emitted the request so
    /// the bytes land on the originating PTY rather than whichever
    /// panel happens to be focused. The attached function is a
    /// formatter which transforms the clipboard content into the
    /// expected escape-sequence form.
    ClipboardLoad(
        usize,
        ClipboardType,
        Arc<dyn Fn(&str) -> String + Sync + Send + 'static>,
    ),

    /// Request to write the RGB value of a color to the PTY.
    ///
    /// `route_id` identifies the panel that emitted the request so
    /// the reply lands on the originating PTY. The attached function
    /// is a formatter which transforms the RGB color into the
    /// expected escape-sequence form.
    ColorRequest(
        usize,
        usize,
        Arc<dyn Fn(ColorRgb) -> String + Sync + Send + 'static>,
    ),

    /// Write some text to the PTY identified by `route_id`. Routing
    /// by panel (rather than the focused context) is required so
    /// CSI / OSC reply bytes land on the shell that asked for them
    /// even if the user focuses a different split mid-flight.
    PtyWrite(usize, String),

    /// Request to write the text area size to the PTY of `route_id`.
    TextAreaSizeRequest(
        usize,
        Arc<dyn Fn(WindowSize) -> String + Sync + Send + 'static>,
    ),

    /// A program asked which colour scheme the terminal uses (`CSI ? 996 n`).
    /// The host answers with `ColorScheme::report` on the PTY of `route_id`.
    ColorSchemeRequest(usize),

    /// Cursor blinking state has changed.
    CursorBlinkingChange,

    CursorBlinkingChangeOnRoute(usize),

    /// Progress bar report from OSC 9;4 sequence
    ProgressReport(ProgressReport),

    /// Terminal bell ring from the pane with this route.
    Bell(usize),

    /// A shell-integrated command that ran for at least a second ended.
    CommandFinished {
        route_id: usize,
        elapsed_ms: u64,
        exit_code: Option<i32>,
    },

    /// What the pane of `route_id` shows for OSC 7501 may have changed. Read
    /// it with `Crosswords::take_program_status`, which arms the next event.
    ProgramStatus(usize),

    /// Desktop notification from OSC 9 or OSC 777.
    DesktopNotification {
        title: String,
        body: String,
    },

    /// The update check's timer ticked.
    UpdateCheckTick,

    /// The person asked to look for an update now.
    CheckForUpdates,

    /// The person asked for a window with administrator rights.
    OpenAsAdministrator,

    /// Make Automexia the system's default terminal, or put the earlier one back.
    SetDefaultTerminal(bool),

    /// Whether to ask the person to make Automexia their default terminal,
    /// once a worker has looked.
    DefaultTerminalQuestion(bool),

    /// Say one short line to the person in this window.
    Notice(String),

    /// Shutdown request.
    Exit,

    /// Quit request.
    Quit,

    /// Leave current terminal.
    CloseTerminal(usize),

    /// The PTY's child process exited, with the raw wait status when the
    /// platform makes it available (interpret with
    /// `std::process::ExitStatus::from_raw` / `ExitStatusExt`).
    ChildExited(usize, Option<i32>),

    BlinkCursor(u64, usize),

    /// Selection scroll tick — auto-scroll while dragging outside viewport.
    SelectionScrollTick,

    /// Update window titles.
    UpdateTitles,

    /// Update terminal screen colors.
    ///
    /// The first usize is the route_id, the second is the color index to change.
    /// Color index: 0 for foreground, 1 for background, 2 for cursor color.
    ColorChange(usize, usize, Option<ColorRgb>),

    // No operation
    Noop,
}

impl Debug for RioEvent {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            // The text is clipboard content, so only its size is printed.
            RioEvent::ClipboardStore(route_id, ty, text) => {
                write!(
                    f,
                    "ClipboardStore(route={route_id}, {ty:?}, {} bytes)",
                    text.len()
                )
            }
            RioEvent::ClipboardLoad(route_id, ty, _) => {
                write!(f, "ClipboardLoad(route={route_id}, {ty:?})")
            }
            RioEvent::TextAreaSizeRequest(route_id, _) => {
                write!(f, "TextAreaSizeRequest(route={route_id})")
            }
            RioEvent::ColorSchemeRequest(route_id) => {
                write!(f, "ColorSchemeRequest(route={route_id})")
            }
            RioEvent::ColorRequest(route_id, index, _) => {
                write!(f, "ColorRequest(route={route_id}, idx={index})")
            }
            RioEvent::PtyWrite(route_id, text) => {
                write!(f, "PtyWrite(route={route_id}, {text})")
            }
            RioEvent::Title(title) => write!(f, "Title({title})"),
            RioEvent::TitleWithSubtitle(title, subtitle) => {
                write!(f, "TitleWithSubtitle({title}, {subtitle})")
            }
            RioEvent::Minimize(cond) => write!(f, "Minimize({cond})"),
            RioEvent::Hide => write!(f, "Hide)"),
            RioEvent::HideOtherApplications => write!(f, "HideOtherApplications)"),
            RioEvent::CursorBlinkingChange => write!(f, "CursorBlinkingChange"),
            RioEvent::CursorBlinkingChangeOnRoute(route_id) => {
                write!(f, "CursorBlinkingChangeOnRoute {route_id}")
            }
            RioEvent::ProgressReport(report) => {
                write!(f, "ProgressReport({:?})", report)
            }
            RioEvent::MouseCursorDirty => write!(f, "MouseCursorDirty"),
            RioEvent::ResetTitle => write!(f, "ResetTitle"),
            RioEvent::PrepareUpdateConfig => write!(f, "PrepareUpdateConfig"),
            RioEvent::PrepareRender(millis) => write!(f, "PrepareRender({millis})"),
            RioEvent::PrepareRenderOnRoute(millis, route) => {
                write!(f, "PrepareRender({millis} on route {route})")
            }
            RioEvent::Render => write!(f, "Render"),
            RioEvent::RenderRoute(route) => write!(f, "Render route {route}"),
            RioEvent::TerminalDamaged(route_id) => {
                write!(f, "TerminalDamaged route {route_id}")
            }
            #[cfg(feature = "graphics")]
            RioEvent::GlyphProtocolInstalled { route_id, .. } => {
                write!(f, "GlyphProtocolInstalled route {route_id}")
            }
            RioEvent::GlyphProtocolQuery { route_id, cp } => {
                write!(f, "GlyphProtocolQuery route {route_id} cp {cp:#x}")
            }
            RioEvent::Scroll(scroll) => write!(f, "Scroll {scroll:?}"),
            RioEvent::Bell(route_id) => write!(f, "Bell {route_id}"),
            RioEvent::CommandFinished {
                route_id,
                elapsed_ms,
                exit_code,
            } => write!(f, "CommandFinished {route_id} {elapsed_ms} {exit_code:?}"),
            RioEvent::ProgramStatus(route_id) => {
                write!(f, "ProgramStatus(route={route_id})")
            }
            RioEvent::DesktopNotification { title, body } => {
                write!(f, "DesktopNotification({title}, {body})")
            }
            RioEvent::UpdateCheckTick => write!(f, "UpdateCheckTick"),
            RioEvent::CheckForUpdates => write!(f, "CheckForUpdates"),
            RioEvent::OpenAsAdministrator => write!(f, "OpenAsAdministrator"),
            RioEvent::SetDefaultTerminal(set) => write!(f, "SetDefaultTerminal({set})"),
            RioEvent::DefaultTerminalQuestion(ask) => {
                write!(f, "DefaultTerminalQuestion({ask})")
            }
            RioEvent::Notice(_) => write!(f, "Notice"),
            RioEvent::Exit => write!(f, "Exit"),
            RioEvent::Quit => write!(f, "Quit"),
            RioEvent::CloseTerminal(route) => write!(f, "CloseTerminal {route}"),
            RioEvent::ChildExited(route, status) => {
                write!(f, "ChildExited(route={route}, status={status:?})")
            }
            RioEvent::CreateWindow => write!(f, "CreateWindow"),
            RioEvent::ToggleQuake => write!(f, "ToggleQuake"),
            RioEvent::CloseWindow => write!(f, "CloseWindow"),
            RioEvent::CreateNativeTab(_) => write!(f, "CreateNativeTab"),
            RioEvent::SelectNativeTabByIndex(tab_index) => {
                write!(f, "SelectNativeTabByIndex({tab_index})")
            }
            RioEvent::SelectNativeTabLast => write!(f, "SelectNativeTabLast"),
            RioEvent::SelectNativeTabNext => write!(f, "SelectNativeTabNext"),
            RioEvent::SelectNativeTabPrev => write!(f, "SelectNativeTabPrev"),
            RioEvent::CreateConfigEditor => write!(f, "CreateConfigEditor"),
            RioEvent::UpdateConfig => write!(f, "ReloadConfiguration"),
            RioEvent::ReportToAssistant(error_report) => {
                write!(f, "ReportToAssistant({})", error_report.report)
            }
            RioEvent::ToggleFullScreen => write!(f, "FullScreen"),
            RioEvent::ToggleAppearanceTheme => write!(f, "ToggleAppearanceTheme"),
            RioEvent::BlinkCursor(timeout, route_id) => {
                write!(f, "BlinkCursor {timeout} {route_id}")
            }
            RioEvent::SelectionScrollTick => write!(f, "SelectionScrollTick"),
            RioEvent::UpdateTitles => write!(f, "UpdateTitles"),
            RioEvent::ApplyShortcutEdit => write!(f, "ApplyShortcutEdit"),
            RioEvent::OpenSettings => write!(f, "OpenSettings"),
            RioEvent::OpenCustomizations => write!(f, "OpenCustomizations"),
            RioEvent::OpenTerminalAppearance => write!(f, "OpenTerminalAppearance"),
            RioEvent::RestorePreviousSession => write!(f, "RestorePreviousSession"),
            RioEvent::OpenProfiles => write!(f, "OpenProfiles"),
            #[cfg(windows)]
            RioEvent::WslSetupHint { route, .. } => {
                write!(f, "WslSetupHint route {route}")
            }
            #[cfg(windows)]
            RioEvent::WslSetupResponse { route, choice } => {
                write!(f, "WslSetupResponse route {route} {choice:?}")
            }
            #[cfg(any(windows, test))]
            RioEvent::WslShutdown => write!(f, "WslShutdown"),
            RioEvent::OpenThemeGallery => write!(f, "OpenThemeGallery"),
            RioEvent::ExtensionInventoryChanged => write!(f, "ExtensionInventoryChanged"),
            RioEvent::PreferencesWritten => write!(f, "PreferencesWritten"),
            RioEvent::Noop => write!(f, "Noop"),
            RioEvent::Copy(_) => write!(f, "Copy"),
            RioEvent::Paste => write!(f, "Paste"),
            RioEvent::DecisionsChanged => write!(f, "DecisionsChanged"),
            RioEvent::DecisionAnswered { allow, .. } => {
                write!(f, "DecisionAnswered(allow: {allow})")
            }
            RioEvent::ClipboardPictureSaved => write!(f, "ClipboardPictureSaved"),
            RioEvent::UpdateFontSize(action) => write!(f, "UpdateFontSize({action:?})"),
            RioEvent::UpdateGraphics { route_id, .. } => {
                write!(f, "UpdateGraphics({route_id})")
            }
            RioEvent::ColorChange(route_id, color, rgb) => {
                write!(f, "ColorChange({route_id}, {color:?}, {rgb:?})")
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct EventPayload {
    /// Event payload.
    pub payload: RioEventType,
    pub window_id: WindowId,
}

impl EventPayload {
    pub fn new(payload: RioEventType, window_id: WindowId) -> Self {
        Self { payload, window_id }
    }
}

#[cfg(feature = "rio-window")]
impl From<EventPayload> for RioWindowEvent<EventPayload> {
    fn from(event: EventPayload) -> Self {
        RioWindowEvent::UserEvent(event)
    }
}

pub trait OnResize {
    fn on_resize(&mut self, window_size: WindowSize);
}

/// Event Loop for notifying the renderer about terminal events.
pub trait EventListener {
    fn send_event(&self, _event: RioEvent, _id: WindowId) {}

    fn send_event_with_high_priority(&self, _event: RioEvent, _id: WindowId) {}

    fn send_redraw(&self, _id: WindowId) {}

    fn send_global_event(&self, _event: RioEvent) {}
}

#[derive(Clone)]
pub struct VoidListener;

impl From<RioEvent> for RioEventType {
    fn from(rio_event: RioEvent) -> Self {
        Self::Rio(rio_event)
    }
}

impl EventListener for VoidListener {}

#[derive(Debug, Clone)]
#[cfg(feature = "rio-window")]
pub struct EventProxy {
    proxy: EventLoopProxy<EventPayload>,
}

#[cfg(feature = "rio-window")]
impl EventProxy {
    pub fn new(proxy: EventLoopProxy<EventPayload>) -> Self {
        Self { proxy }
    }

    pub fn send_event(&self, event: RioEventType, id: WindowId) {
        let _ = self.proxy.send_event(EventPayload::new(event, id));
    }
}

#[cfg(feature = "rio-window")]
impl EventListener for EventProxy {
    fn send_event(&self, event: RioEvent, id: WindowId) {
        let _ = self.proxy.send_event(EventPayload::new(event.into(), id));
    }
}

/// Regex search state.
pub struct SearchState {
    /// Search direction.
    pub direction: Direction,

    /// Current position in the search history.
    pub history_index: Option<usize>,

    /// Change in display offset since the beginning of the search.
    pub display_offset_delta: i32,

    /// Search origin in viewport coordinates relative to original display offset.
    pub origin: Pos,

    /// Focused match during active search.
    pub focused_match: Option<Match>,

    /// Search regex and history.
    ///
    /// During an active search, the first element is the user's current input.
    ///
    /// While going through history, the [`SearchState::history_index`] will point to the element
    /// in history which is currently being previewed.
    pub history: VecDeque<String>,

    /// Compiled search automatons.
    pub dfas: Option<RegexSearch>,

    /// How the query is read. Kept between searches.
    pub options: SearchOptions,
}

impl SearchState {
    /// Search regex text if a search is active.
    pub fn regex(&self) -> Option<&String> {
        self.history_index.and_then(|index| self.history.get(index))
    }

    /// Direction of the search from the search origin.
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// Focused match during vi-less search.
    pub fn focused_match(&self) -> Option<&Match> {
        self.focused_match.as_ref()
    }

    /// Clear the focused match.
    pub fn clear_focused_match(&mut self) {
        self.focused_match = None;
    }

    /// Active search dfas.
    pub fn dfas_mut(&mut self) -> Option<&mut RegexSearch> {
        self.dfas.as_mut()
    }

    /// Active search dfas.
    pub fn dfas(&self) -> Option<&RegexSearch> {
        self.dfas.as_ref()
    }

    /// Search regex text if a search is active.
    pub fn regex_mut(&mut self) -> Option<&mut String> {
        self.history_index
            .and_then(move |index| self.history.get_mut(index))
    }
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            direction: Direction::Right,
            display_offset_delta: Default::default(),
            focused_match: Default::default(),
            history_index: Default::default(),
            history: Default::default(),
            origin: Default::default(),
            dfas: Default::default(),
            options: Default::default(),
        }
    }
}

/// Progress bar state for OSC 9;4 ConEmu/Windows Terminal progress reporting
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressState {
    /// Remove/hide the progress bar (state 0)
    Remove,
    /// Set progress with a specific percentage (state 1)
    Set,
    /// Show error state (state 2)
    Error,
    /// Indeterminate/pulsing progress (state 3)
    Indeterminate,
    /// Paused progress (state 4)
    Pause,
}

/// Progress report from OSC 9;4 sequence
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressReport {
    /// The progress bar state
    pub state: ProgressState,
    /// Optional progress percentage (0-100), only used with Set, Error, and Pause states
    pub progress: Option<u8>,
}
