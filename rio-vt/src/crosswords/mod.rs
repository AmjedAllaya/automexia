/*
    Crosswords -> Rio's grid manager

    |----------------------------------|
    |-$-bash:-echo-1-------------------|
    |-1--------------------------------|
    |----------------------------------|
    |----------------------------------|
    |----------------------------------|
    |----------------------------------|
    |----------------------------------|

// Crosswords (mod.rs) was originally taken from https://github.com/alacritty/alacritty/blob/e35e5ad14fce8456afdd89f2b392b9924bb27471/alacritty_terminal/src/term/mod.rs
// which is licensed under Apache 2.0 license.
*/

pub mod archive;
pub mod attr;
pub mod command_actions;
pub mod formatter;
pub mod grid;
pub mod pos;
pub mod search;
pub mod square;
pub mod style;
pub mod vi_mode;

mod integration_scope;
mod program_status;
pub use integration_scope::IntegrationScopeInfo;

#[cfg(test)]
mod alt_screen_tests;
#[cfg(test)]
mod device_report_tests;
#[cfg(test)]
mod reply_echo_tests;
#[cfg(test)]
mod report_queries_tests;
#[cfg(test)]
mod user_var_chronology_tests;
#[cfg(test)]
mod user_vars_tests;

use crate::ansi::device_status;
use crate::ansi::graphics::Graphics;
use crate::ansi::graphics::KittyPlacement;
use crate::ansi::graphics::UpdateQueues;
use crate::ansi::mode::NamedMode;
use crate::ansi::mode::NamedPrivateMode;
use crate::ansi::mode::PrivateMode;
use crate::ansi::sixel;
use crate::ansi::{
    mode::Mode as AnsiMode, ClearMode, CursorShape, KeyboardModes,
    KeyboardModesApplyBehavior, LineClearMode, TabulationClearMode,
};
use crate::clipboard::ClipboardType;
use crate::config::colors::{self, ColorRgb};
use crate::crosswords::colors::term::TermColors;
use crate::crosswords::grid::{Dimensions, Grid, Scroll};
use crate::crosswords::square::{CellFlags, ContentTag, Wide};
use crate::event::WindowId;
use crate::event::{EventListener, RioEvent, TerminalDamage};
use crate::performer::handler::{
    Handler, MAX_USER_VARS, MAX_USER_VAR_NAME_BYTES, MAX_USER_VAR_TOTAL_BYTES,
    MAX_USER_VAR_VALUE_BYTES,
};
use crate::performer::parser::Params;
use crate::selection::{Selection, SelectionRange, SelectionType};
use crate::simd_base64;
use attr::*;
use bitflags::bitflags;
use grid::row::Row;
use pos::{
    Boundary, CharsetIndex, Column, Cursor, CursorState, Direction, Line, Pos, Side,
};
use rio_graphics::{GraphicData, MAX_GRAPHIC_DIMENSIONS};
use square::{Hyperlink, LineLength, Square};
use std::mem;
use std::num::NonZeroU64;
use std::ops::{Index, IndexMut, Range};
use std::option::Option;
use std::ptr;
use std::sync::Arc;
use tracing::{debug, info, trace, warn};
use vi_mode::{ViModeCursor, ViMotion};

pub type NamedColor = colors::NamedColor;

pub const MIN_COLUMNS: usize = 2;
pub const MIN_LINES: usize = 1;

/// Shortest gap between two bell events from one terminal. BEL is a single
/// output byte, so without coalescing a program can queue one UI event (and
/// one audible bell) per byte.
const MIN_BELL_INTERVAL: crate::time::Duration = crate::time::Duration::from_millis(200);

/// Commands shorter than this are not reported as finished. It also bounds how
/// often output that imitates shell marks can raise the event.
const COMMAND_FINISHED_FLOOR_MS: u64 = 1_000;

/// Whether a bell at `now` is far enough from the last emitted one.
#[inline]
fn bell_due(last: Option<crate::time::Instant>, now: crate::time::Instant) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= MIN_BELL_INTERVAL)
}

fn unix_millis_from_system_time(time: std::time::SystemTime) -> Option<u64> {
    time.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
}

fn checked_semantic_command_timestamp(
    unix_ms: u64,
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
) -> Option<crate::crosswords::grid::row::SemanticCommandTimestamp> {
    let leap_year = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let maximum_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year => 29,
        2 => 28,
        _ => 0,
    };
    if !(1_969..=u16::MAX as i32).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=maximum_day).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    Some(crate::crosswords::grid::row::SemanticCommandTimestamp {
        unix_ms,
        year: year as u16,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
    })
}

#[cfg(target_os = "windows")]
fn semantic_command_timestamp_at(
    time: std::time::SystemTime,
) -> Option<crate::crosswords::grid::row::SemanticCommandTimestamp> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx,
    };

    const WINDOWS_EPOCH_OFFSET_100NS: u64 = 116_444_736_000_000_000;
    let unix_ms = unix_millis_from_system_time(time)?;
    let windows_ticks = unix_ms
        .checked_mul(10_000)?
        .checked_add(WINDOWS_EPOCH_OFFSET_100NS)?;
    let file_time = FILETIME {
        dwLowDateTime: windows_ticks as u32,
        dwHighDateTime: (windows_ticks >> 32) as u32,
    };
    // SAFETY: SYSTEMTIME is a plain Windows ABI structure and an all-zero
    // value is valid before the APIs initialize every output field.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers reference valid, non-overlapping values for the
    // duration of the call.
    if unsafe { FileTimeToSystemTime(&file_time, &mut utc) } == 0 {
        return None;
    }
    // SAFETY: same initialization and exclusive-output guarantees as `utc`.
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // A null timezone asks Windows to use the current dynamic timezone rules,
    // including the rules for the timestamp's year.
    // SAFETY: `utc` and `local` are valid and non-overlapping; the optional
    // timezone pointer is null as documented by the Windows API.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut local) }
        == 0
    {
        return None;
    }
    checked_semantic_command_timestamp(
        unix_ms,
        i32::from(local.wYear),
        i32::from(local.wMonth),
        i32::from(local.wDay),
        i32::from(local.wHour),
        i32::from(local.wMinute),
        i32::from(local.wSecond),
    )
}

#[cfg(all(not(target_os = "windows"), not(target_arch = "wasm32")))]
fn semantic_command_timestamp_at(
    time: std::time::SystemTime,
) -> Option<crate::crosswords::grid::row::SemanticCommandTimestamp> {
    let unix_ms = unix_millis_from_system_time(time)?;
    let seconds: libc::time_t = (unix_ms / 1_000).try_into().ok()?;
    // SAFETY: libc::tm is a C ABI structure and an all-zero value is valid
    // before `localtime_r` initializes the caller-owned output buffer.
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers remain valid and non-overlapping for this call.
    if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
        return None;
    }
    checked_semantic_command_timestamp(
        unix_ms,
        local.tm_year.saturating_add(1_900),
        local.tm_mon.saturating_add(1),
        local.tm_mday,
        local.tm_hour,
        local.tm_min,
        local.tm_sec,
    )
}

#[cfg(target_arch = "wasm32")]
fn semantic_command_timestamp_at(
    _time: std::time::SystemTime,
) -> Option<crate::crosswords::grid::row::SemanticCommandTimestamp> {
    // The desktop product owns shell integration. The embeddable WASM VT core
    // has no authoritative local-time adapter and must not fabricate one.
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn semantic_command_timestamp_now(
) -> Option<crate::crosswords::grid::row::SemanticCommandTimestamp> {
    semantic_command_timestamp_at(std::time::SystemTime::now())
}

#[cfg(target_arch = "wasm32")]
fn semantic_command_timestamp_now(
) -> Option<crate::crosswords::grid::row::SemanticCommandTimestamp> {
    None
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionTextError {
    CapacityExceeded,
}

// Max. number of graphics stored in a single cell.
// const MAX_GRAPHICS_PER_CELL: usize = 20;

bitflags! {
     #[derive(Debug, Copy, Clone)]
     pub struct Mode: u32 {
        const NONE                    = 0;
        const SHOW_CURSOR             = 1;
        const APP_CURSOR              = 1 << 1;
        const APP_KEYPAD              = 1 << 2;
        const MOUSE_REPORT_CLICK      = 1 << 3;
        const BRACKETED_PASTE         = 1 << 4;
        const SGR_MOUSE               = 1 << 5;
        const MOUSE_MOTION            = 1 << 6;
        const LINE_WRAP               = 1 << 7;
        const LINE_FEED_NEW_LINE      = 1 << 8;
        const ORIGIN                  = 1 << 9;
        const INSERT                  = 1 << 10;
        const FOCUS_IN_OUT            = 1 << 11;
        const ALT_SCREEN              = 1 << 12;
        const MOUSE_DRAG              = 1 << 13;
        const UTF8_MOUSE              = 1 << 14;
        const ALTERNATE_SCROLL        = 1 << 15;
        const VI                      = 1 << 16;
        const URGENCY_HINTS           = 1 << 17;
        const DISAMBIGUATE_ESC_CODES  = 1 << 18;
        const REPORT_EVENT_TYPES      = 1 << 19;
        const REPORT_ALTERNATE_KEYS   = 1 << 20;
        const REPORT_ALL_KEYS_AS_ESC  = 1 << 21;
        const REPORT_ASSOCIATED_TEXT  = 1 << 22;
        const MOUSE_REPORT_X10        = 1 << 23;
        const WIN32_INPUT             = 1 << 24;
        const REPORT_COLOR_SCHEME     = 1 << 25;
        const BACKARROW_KEY           = 1 << 26;
        const MOUSE_MODE = Self::MOUSE_REPORT_CLICK.bits() | Self::MOUSE_MOTION.bits() | Self::MOUSE_DRAG.bits() | Self::MOUSE_REPORT_X10.bits();
        const KITTY_KEYBOARD_PROTOCOL = Self::DISAMBIGUATE_ESC_CODES.bits()
                                      | Self::REPORT_EVENT_TYPES.bits()
                                      | Self::REPORT_ALTERNATE_KEYS.bits()
                                      | Self::REPORT_ALL_KEYS_AS_ESC.bits()
                                      | Self::REPORT_ASSOCIATED_TEXT.bits();
        const ANY                    = u32::MAX;

        const SIXEL_DISPLAY             = 1 << 28;
        const SIXEL_PRIV_PALETTE        = 1 << 29;
        const IN_BAND_SIZE_REPORTS      = 1 << 30;
        const SIXEL_CURSOR_TO_THE_RIGHT = 1 << 31;
    }
}

/// How a switch between the primary and alternate screens treats the alternate
/// screen's contents and the cursor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ScreenSwitch {
    /// Mode 1049: the alternate screen starts blank at the current cursor.
    Fresh,
    /// Modes 47 and 1047: the alternate screen keeps its contents and the cursor
    /// travels with the switch in both directions.
    Keep,
}

/// The state of the [`Mode`] and [`PrivateMode`].
#[repr(u8)]
#[derive(Debug, Clone, Copy)]
enum ModeState {
    /// The mode is not supported.
    NotSupported = 0,
    /// The mode is currently set.
    Set = 1,
    /// The mode is currently not set.
    Reset = 2,
}

impl From<bool> for ModeState {
    fn from(value: bool) -> Self {
        if value {
            Self::Set
        } else {
            Self::Reset
        }
    }
}

impl Default for Mode {
    fn default() -> Mode {
        Mode::SHOW_CURSOR
            | Mode::LINE_WRAP
            | Mode::ALTERNATE_SCROLL
            | Mode::URGENCY_HINTS
            | Mode::SIXEL_PRIV_PALETTE
    }
}

impl From<KeyboardModes> for Mode {
    fn from(value: KeyboardModes) -> Self {
        let mut mode = Self::empty();
        mode.set(
            Mode::DISAMBIGUATE_ESC_CODES,
            value.contains(KeyboardModes::DISAMBIGUATE_ESC_CODES),
        );
        mode.set(
            Mode::REPORT_EVENT_TYPES,
            value.contains(KeyboardModes::REPORT_EVENT_TYPES),
        );
        mode.set(
            Mode::REPORT_ALTERNATE_KEYS,
            value.contains(KeyboardModes::REPORT_ALTERNATE_KEYS),
        );
        mode.set(
            Mode::REPORT_ALL_KEYS_AS_ESC,
            value.contains(KeyboardModes::REPORT_ALL_KEYS_AS_ESC),
        );
        mode.set(
            Mode::REPORT_ASSOCIATED_TEXT,
            value.contains(KeyboardModes::REPORT_ASSOCIATED_TEXT),
        );
        mode
    }
}

/// Terminal damage information collected since the last [`Term::reset_damage`] call.
#[derive(Debug)]
pub enum TermDamage<'a> {
    /// The entire terminal is damaged.
    Full,

    /// Iterator over damaged lines in the terminal.
    Partial(TermDamageIterator<'a>),
}

/// Iterator over the terminal's viewport damaged lines.
#[derive(Clone, Debug)]
pub struct TermDamageIterator<'a> {
    line_damage: std::slice::Iter<'a, LineDamage>,
    display_offset: usize,
}

impl<'a> TermDamageIterator<'a> {
    pub fn new(line_damage: &'a [LineDamage], display_offset: usize) -> Self {
        let num_lines = line_damage.len();
        // Filter out invisible damage.
        let line_damage = &line_damage[..num_lines.saturating_sub(display_offset)];
        Self {
            display_offset,
            line_damage: line_damage.iter(),
        }
    }
}

impl Iterator for TermDamageIterator<'_> {
    type Item = LineDamage;

    fn next(&mut self) -> Option<Self::Item> {
        self.line_damage.find_map(|line| {
            line.is_damaged()
                .then_some(LineDamage::new(line.line + self.display_offset, true))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineDamage {
    /// Line number.
    pub line: usize,
    /// Whether this line is damaged.
    pub damaged: bool,
}

impl LineDamage {
    #[inline]
    pub fn new(line: usize, damaged: bool) -> Self {
        Self { line, damaged }
    }

    #[inline]
    pub fn undamaged(line: usize) -> Self {
        Self {
            line,
            damaged: false,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.damaged = false;
    }

    #[inline]
    pub fn is_damaged(&self) -> bool {
        self.damaged
    }

    #[inline]
    pub fn mark_damaged(&mut self) {
        self.damaged = true;
    }
}

#[derive(Debug, Clone)]
struct TermDamageState {
    /// Hint whether terminal should be damaged entirely regardless of the actual damage changes.
    full: bool,

    /// Information about damage on terminal lines.
    lines: Vec<LineDamage>,

    /// Old terminal cursor point.
    last_cursor: Pos,

    /// Last Vi cursor point.
    last_vi_cursor_point: Option<Pos>,
    // Old selection range.
    last_selection: Option<SelectionRange>,
}

impl TermDamageState {
    fn new(num_lines: usize) -> Self {
        let lines = (0..num_lines).map(LineDamage::undamaged).collect();

        Self {
            full: true,
            lines,
            last_cursor: Default::default(),
            last_vi_cursor_point: Default::default(),
            last_selection: Default::default(),
        }
    }

    #[inline]
    fn resize(&mut self, num_lines: usize) {
        // Reset point, so old cursor won't end up outside of the viewport.
        self.last_cursor = Default::default();
        self.last_vi_cursor_point = None;
        self.last_selection = None;
        self.full = true;

        self.lines.clear();
        self.lines.reserve(num_lines);
        for line in 0..num_lines {
            self.lines.push(LineDamage::undamaged(line));
        }
    }

    /// Damage a line
    #[inline]
    fn damage_line(&mut self, line: usize) {
        self.lines[line].mark_damaged();
    }

    fn damage_selection(&mut self, selection: SelectionRange, display_offset: usize) {
        let display_offset = display_offset as i32;
        let last_visible_line = self.lines.len() as i32 - 1;

        // Don't damage invisible selection.
        if selection.end.row.0 + display_offset < 0
            || selection.start.row.0.abs() < display_offset - last_visible_line
        {
            return;
        };

        let start = std::cmp::max(selection.start.row.0 + display_offset, 0);
        let end = (selection.end.row.0 + display_offset).clamp(0, last_visible_line);
        for line in start as usize..=end as usize {
            self.damage_line(line);
        }
    }

    /// Reset information about terminal damage.
    fn reset(&mut self) {
        self.full = false;
        self.lines.iter_mut().for_each(|line| line.reset());
    }
}

#[derive(Debug, Clone)]
struct TabStops {
    tabs: Vec<bool>,
}

/// Default tab interval, corresponding to terminfo `it` value.
const INITIAL_TABSTOPS: usize = 8;

impl TabStops {
    #[inline]
    fn new(columns: usize) -> TabStops {
        TabStops {
            tabs: (0..columns).map(|i| i % INITIAL_TABSTOPS == 0).collect(),
        }
    }

    /// Remove all tabstops.
    #[inline]
    fn clear_all(&mut self) {
        unsafe {
            ptr::write_bytes(self.tabs.as_mut_ptr(), 0, self.tabs.len());
        }
    }

    /// Increase tabstop capacity.
    #[inline]
    fn resize(&mut self, columns: usize) {
        let mut index = self.tabs.len();
        self.tabs.resize_with(columns, || {
            let is_tabstop = index.is_multiple_of(INITIAL_TABSTOPS);
            index += 1;
            is_tabstop
        });
    }
}

impl Index<Column> for TabStops {
    type Output = bool;

    fn index(&self, index: Column) -> &bool {
        &self.tabs[index.0]
    }
}

impl IndexMut<Column> for TabStops {
    fn index_mut(&mut self, index: Column) -> &mut bool {
        self.tabs.index_mut(index.0)
    }
}

/// Terminal version for escape sequence reports.
///
/// This returns the current terminal version as a unique number based on rio's
/// semver version. The different versions are padded to ensure that a higher semver version will
/// always report a higher version number.
fn version_number(mut version: &str) -> usize {
    if let Some(separator) = version.rfind('-') {
        version = &version[..separator];
    }

    let mut version_number = 0;

    let semver_versions = version.split('.');
    for (i, semver_version) in semver_versions.rev().enumerate() {
        let semver_number = semver_version.parse::<usize>().unwrap_or(0);
        version_number += usize::pow(100, i as u32) * semver_number;
    }

    version_number
}

/// True when (`base`, `vs`) appears in Unicode's `emoji-variation-sequences.txt`,
/// i.e. `vs` (U+FE0F or U+FE0E) is defined to have an effect on this base.
/// Equivalent to kitty's `is_emoji_presentation_base` guard and ghostty's
/// `emoji_vs_base` property — the actual widen/narrow decision is then
/// gated on the current cell's `Wide` state by the callers.
fn vs_is_valid_base(base: char, vs: char) -> bool {
    use rio_grapheme_width::emoji::Presentation;
    let mut buf = [0u8; 8];
    let n1 = base.encode_utf8(&mut buf).len();
    let n2 = vs.encode_utf8(&mut buf[n1..]).len();
    // SAFETY: two valid chars written consecutively remain valid UTF-8.
    let s = unsafe { core::str::from_utf8_unchecked(&buf[..n1 + n2]) };
    // `for_grapheme` returns `Some(explicit)` iff the sequence is in
    // VARIATION_MAP (forked from wezterm's emoji-variation-sequences.txt).
    Presentation::for_grapheme(s).1.is_some()
}

/// Whether a codepoint is an emoji base in the Unicode data available to the
/// retained v0.4 terminal engine. This accepts both default emoji codepoints
/// and text-default codepoints with an explicit emoji variation sequence.
fn is_emoji_base(base: char) -> bool {
    use rio_grapheme_width::emoji::Presentation;

    Presentation::for_char(base) == Presentation::Emoji
        || vs_is_valid_base(base, '\u{FE0F}')
        || vs_is_valid_base(base, '\u{FE0E}')
}

// Max size of the window title stack.
const TITLE_STACK_MAX_DEPTH: usize = 4096;

/// Longest window title kept, in characters. Programs choose titles, and the
/// terminal stores, draws and hands them to the window system. Windows Terminal
/// uses the same limit.
pub const TITLE_MAX_CHARS: usize = 1000;

/// Cut a title after [`TITLE_MAX_CHARS`] characters.
pub fn limit_title(title: &mut String) {
    if let Some((end, _)) = title.char_indices().nth(TITLE_MAX_CHARS) {
        title.truncate(end);
        title.shrink_to_fit();
    }
}

// Max size of the keyboard modes.
const KEYBOARD_MODE_STACK_MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivePromptPhase {
    Context,
    Input,
}

/// Text-free identity of the input surface shown during clipboard review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasteDestination {
    scope: u64,
    generation: u64,
    input_revision: u64,
    shell_stamp: Option<NonZeroU64>,
    prompt: Option<(Option<u64>, ActivePromptPhase)>,
    mode_bits: u32,
}

/// Lifecycle for the prompt currently being edited. Physical rows are still
/// owned by `Grid`; this state prevents a repeated shell repaint from leaving
/// two blocks carrying the same stable OSC 133 identity.
#[derive(Debug, Clone)]
struct ActivePromptSnapshot {
    /// A complete OSC-7 path captured before B during an in-flight resize.
    /// B upgrades it with the shell-owned editor prefix.
    provisional_context: bool,
    columns: usize,
    rows: Vec<Row<Square>>,
    /// Number of leading rows owned by Automexia: spacer plus complete path.
    /// Shell-editor rows after this boundary are never restored from a stale
    /// snapshot; live repaint cells come from the current PTY batch.
    context_rows: usize,
    /// Renderer-neutral text of those terminal-owned context rows. OSC 7 is
    /// preferred when available; this snapshot fallback keeps malformed or
    /// missing working-directory metadata resize-safe as well.
    context_text: String,
    /// Shell-owned prompt prefix present when OSC 133 B began input (for
    /// Automexia integration this is the styled lambda plus spacer). It is used
    /// only to distinguish the newest editor repaint from archived copies.
    editor_prefix_text: String,
}

#[derive(Debug)]
struct ActiveSemanticPrompt {
    id: Option<u64>,
    phase: ActivePromptPhase,
    /// Context bytes may claim an unmarked destination only while the latest
    /// OSC 133 A/P row is open. A hard newline closes that row, preventing
    /// command output from inheriting an aid when a legacy stream omits B/C.
    context_row_open: bool,
    snapshot: Option<ActivePromptSnapshot>,
    /// Set only when terminal-owned prompt cells were explicitly erased.
    /// A resize or harmless ConPTY repaint batch must never trigger repair:
    /// the prompt can be logically complete while part of it is in history.
    repair_pending: bool,
    /// A destructive erase touched the terminal-owned prompt start/context.
    /// In that case a merely visible path is insufficient: the shell repaint
    /// may have written its input at the homed context row.
    force_repair: bool,
    /// Whether printable shell-editor cells arrived after the most recent
    /// destructive erase. Archived rows from before that erase are never live.
    repair_input_written: bool,
    /// A full erase can be followed by home + EL in a later read, with resize
    /// in between. Only that explicit sequence may rebuild an unowned row.
    full_erase_pending: bool,
    view_follow_allowed: bool,
    /// Explicit clear redraw: context may live above native row zero, but
    /// the shell's input coordinates must remain unchanged on every platform.
    clear_redraw: bool,
}

/// Native adapter contract, never selected by untrusted terminal output.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ResizePolicy {
    #[default]
    Reflow,
    /// Keep the mutable viewport aligned with ConPTY's history-free buffer.
    Conpty,
}

/// The observed ConPTY resize repaint is bracketed by hide, home, show cursor.
/// Keep only this small parser state; retained rows remain owned by the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeRepaint {
    Idle,
    AwaitingHide,
    AwaitingHome,
    Active,
}

impl NativeRepaint {
    #[inline]
    fn preserves_blank_wrap(self, old: Square, replacement: char) -> bool {
        self == Self::Active
            && replacement == ' '
            && old.wrapline()
            && matches!(old.c(), '\0' | ' ')
    }
}

/// Successful writes to one user-variable name, ordered only within its terminal.
/// Equal and empty writes advance these stamps; rejected writes never do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserVarWriteStamp {
    pub latest: NonZeroU64,
    pub previous: Option<NonZeroU64>,
}

/// Compact previous-value evidence for boolean transaction delimiters. The
/// public stamp remains two serials; no previous arbitrary string is retained.
#[derive(Debug, Clone, Copy)]
struct UserVarWriteRecord {
    stamp: UserVarWriteStamp,
    previous_was_one: bool,
}

/// Content-free terminal-lifetime counters. No command text, output or remote
/// identity is retained. Consumers decide how to use this bounded evidence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionActivity {
    pub age_ms: u64,
    pub completed_commands: u64,
    pub execution_ms: u64,
    pub longest_command_ms: u64,
    pub running_ms: u64,
    pub remote_used: bool,
}

/// Most combining marks one cell keeps; later ones are dropped. Every mark is
/// stored in the cell's extras slot, so an unbounded run (`e` U+0301 repeated
/// with `ESC[65535b`) would grow one cell, and the work to shape and copy it,
/// without limit. No script stacks anywhere near this many marks on one base.
const MAX_ZEROWIDTH_PER_CELL: usize = 64;

/// Which way a scroll command moved the rows it shifted.
#[derive(Clone, Copy)]
enum ShiftedRows {
    /// Toward the top of the screen (DL, SU): blank rows enter at the bottom.
    Up,
    /// Toward the bottom of the screen (IL, SD, RI): blank rows enter at the top.
    Down,
}

#[derive(Debug)]
pub struct Crosswords<U>
where
    U: EventListener,
{
    active_charset: CharsetIndex,
    mode: Mode,
    pub vi_mode_cursor: ViModeCursor,
    semantic_escape_chars: String,
    pub grid: Grid<Square>,
    inactive_grid: Grid<Square>,
    scroll_region: Range<Line>,
    tabs: TabStops,
    event_proxy: U,
    pub selection: Option<Selection>,
    pub colors: TermColors,
    pub title: String,
    damage: TermDamageState,
    resize_policy: ResizePolicy,
    native_repaint: NativeRepaint,
    /// Nonzero display offset owned by live prompt presentation, not user scrollback.
    active_prompt_follow: bool,
    /// A bounded hint from Automexia's own clear shortcut. The shell still
    /// owns the form feed and repaint; only prompt repair is deferred.
    shell_clear_deadline: Option<std::time::Instant>,
    /// ConPTY may repaint a blank viewport to its bottom before asking the
    /// shell for a new prompt. Rehome that prompt once, after a confirmed erase.
    shell_clear_rehome_deadline: Option<std::time::Instant>,
    /// A program erased the scrollback (`CSI 3 J`) and has not printed since.
    history_just_erased: bool,
    worker_resize_metrics: Option<(f32, f32)>,
    pub graphics: Graphics,
    /// Per-session registry of glyphs registered over Glyph Protocol
    /// (APC `25a1`). `None` until a program in this session actually
    /// uses the protocol, so terminals that never see a Glyph
    /// Protocol message pay zero cost — no Arc allocation, no
    /// per-frame attach call. Lazily initialised by `glyph_register`.
    /// Two tabs can register conflicting glyphs for the same
    /// codepoint; each `Crosswords` owns its own registry once
    /// initialised.
    #[cfg(feature = "graphics")]
    pub glyph_registry: Option<rio_graphics::glyph::glyph_registry::GlyphRegistry>,
    pub cursor_shape: CursorShape,
    pub default_cursor_shape: CursorShape,
    pub blinking_cursor: bool,
    /// Whether the cursor blinks by default: what `CSI 0 SP q` and a reset go
    /// back to, together with `default_cursor_shape`.
    pub default_blinking_cursor: bool,
    /// No program chose a style since the last `CSI 0 SP q` or reset, so the
    /// cursor on screen still follows the defaults. Only then does a new
    /// default (a configuration reload) change it, which keeps a reload from
    /// undoing the insert-mode beam of an editor that is running.
    cursor_is_default: bool,
    /// The user's permission for output to replace the clipboard with OSC 52.
    /// Host configuration, never terminal state: no sequence or reset changes it.
    program_clipboard_write: bool,
    pub window_id: WindowId,
    pub route_id: usize,
    title_stack: Vec<String>,
    pub current_directory: Option<std::path::PathBuf>,
    /// Shell state from `OSC 1337 ; SetUserVar` (iTerm2 style).
    pub user_vars: rustc_hash::FxHashMap<String, String>,
    // At most MAX_USER_VARS bounded names, two serials and one previous-value
    // bit per retained name. The public stamp remains content-free.
    // Direct trusted map edits do not acquire accepted-write provenance.
    user_var_write_stamps: rustc_hash::FxHashMap<String, UserVarWriteRecord>,
    user_var_clock: u64,
    user_var_chronology_valid: bool,
    last_user_var_rejection: Option<NonZeroU64>,
    integration_scopes: integration_scope::Scopes,

    /// Latest prompt identity, B-marked compatibility candidate, and in-flight
    /// command timer from OSC 133. The nested candidate option distinguishes
    /// an untagged legacy prompt from no candidate at all. This allows a bare
    /// `D` to close stock CMD's preceding `A/B` region without inventing status
    /// or timing, while `C/D` integrations keep precise measured ownership.
    semantic_prompt_id: Option<u64>,
    active_semantic_prompt: Option<ActiveSemanticPrompt>,
    semantic_command_candidate: Option<Option<u64>>,
    semantic_command_started: Option<(Option<u64>, std::time::Instant)>,
    /// Set only by visible text/newline activity after OSC 133 C. This keeps
    /// output detection truthful even when the source prompt leaves the
    /// bounded scrollback ring before OSC 133 D arrives.
    semantic_command_output_observed: bool,
    /// Set while a WSL start has printed nothing yet. A cold start boots the
    /// distribution first, and Windows shows nothing meanwhile.
    wsl_start: Option<std::time::Instant>,
    /// Pane-local identity for completed commands. It is independent from
    /// physical rows so renderer pulses remain stable through reflow.
    semantic_command_result_sequence: u64,
    /// Process-unique identity of this terminal for [`archive::ContentStamp`].
    instance_id: u64,
    /// Advances whenever archived display content may have changed. See
    /// [`archive::ContentStamp`] for the soundness contract.
    display_generation: u64,
    command_action_generation: u64,
    command_action_last: Option<command_actions::CommandHandle>,
    workflow_input: command_actions::WorkflowInputState,
    session_started: std::time::Instant,
    session_activity: SessionActivity,
    /// Output boundary awaiting the next semantic prompt. This is populated
    /// only for a proven nonempty output region.
    pending_semantic_command_boundary:
        Option<crate::crosswords::grid::row::SemanticCommandBoundary>,

    /// Whether a `TerminalDamaged` event is already in flight to the renderer.
    /// Set by PTY thread before sending; cleared by renderer after extracting damage.
    pub damage_event_in_flight: bool,
    /// When the last bell event was emitted; see [`MIN_BELL_INTERVAL`].
    last_bell: Option<crate::time::Instant>,

    /// OSC 7501 records of the programs running here.
    program_status: program_status::ProgramStatusState,

    /// Whether DECRQCRA is answered. Off unless the host opts in, because
    /// checksumming one cell at a time reads the screen back to the program.
    checksum_reports: bool,
    /// The checksum flags a full reset restores, and the ones in effect.
    checksum_default: crate::ansi::checksum::ChecksumFlags,
    checksum_flags: crate::ansi::checksum::ChecksumFlags,

    // The stack for the keyboard modes.
    modify_other_keys: u8,
    keyboard_mode_stack: [u8; KEYBOARD_MODE_STACK_MAX_DEPTH],
    keyboard_mode_idx: usize,
    inactive_keyboard_mode_stack: [u8; KEYBOARD_MODE_STACK_MAX_DEPTH],
    inactive_keyboard_mode_idx: usize,
}

impl<U: EventListener> Crosswords<U> {
    /// Record that archived display content may have changed. This is a plain
    /// counter bump: callers that cannot prove a change is impossible must
    /// call it, and extra calls only cost a redundant capture.
    #[inline]
    pub(crate) fn touch_display(&mut self) {
        self.display_generation = self.display_generation.wrapping_add(1);
    }

    /// Cheap identity of this terminal's archived display at this instant.
    /// See [`archive::ContentStamp`] for what equality proves.
    #[inline]
    pub fn content_stamp(&self) -> archive::ContentStamp {
        archive::ContentStamp::new(self.instance_id, self.display_generation)
    }

    /// A WSL session is starting here. Call after any saved history is back on
    /// screen, so that only what the distribution prints ends the wait.
    pub fn expect_wsl_start(&mut self) {
        self.wsl_start = Some(std::time::Instant::now());
        self.damage_cursor_line();
    }

    /// When the WSL start that has printed nothing yet began.
    pub fn wsl_start(&self) -> Option<std::time::Instant> {
        self.wsl_start
    }

    /// The first visible character ends the wait. Blank cells are only Windows
    /// clearing its console.
    #[inline]
    fn end_wsl_start_wait(&mut self, mut printed: impl Iterator<Item = char>) {
        if self.wsl_start.is_some() && printed.any(|c| c != ' ') {
            self.wsl_start = None;
        }
    }

    /// Whether a shell integration mark says a command is still running. A
    /// prompt drawn since then means it has ended.
    pub fn command_running(&self) -> bool {
        self.semantic_command_started.is_some() && self.active_semantic_prompt.is_none()
    }

    pub fn session_activity(&self) -> SessionActivity {
        let millis = |elapsed: std::time::Duration| {
            elapsed.as_millis().min(u64::MAX as u128) as u64
        };
        SessionActivity {
            age_ms: millis(self.session_started.elapsed()),
            running_ms: self
                .semantic_command_started
                .map_or(0, |(_, started)| millis(started.elapsed())),
            ..self.session_activity
        }
    }
    pub fn new<D: Dimensions>(
        dimensions: D,
        cursor_shape: CursorShape,
        event_proxy: U,
        window_id: WindowId,
        route_id: usize,
        scrollback_history_limit: usize,
    ) -> Crosswords<U> {
        let cols = dimensions.columns();
        let rows = dimensions.screen_lines();
        let grid = Grid::new(rows, cols, scrollback_history_limit);
        let alt = Grid::new(rows, cols, 0);

        let scroll_region = Line(0)..Line(rows as i32);
        let semantic_escape_chars = String::from(",│`|:\"' ()[]{}<>\t\0");
        let term_colors = TermColors::default();
        // Regex used for the default URL hint.
        let _url_regex: &str = "(ipfs:|ipns:|magnet:|mailto:|gemini://|gopher://|https://|http://|news:|file:|git://|ssh:|ftp://)\
                         [^\u{0000}-\u{001F}\u{007F}-\u{009F}<>\"\\s{-}\\^⟨⟩`\\\\]+";

        Crosswords {
            vi_mode_cursor: ViModeCursor::new(grid.cursor.pos),
            semantic_escape_chars,
            selection: None,
            grid,
            inactive_grid: alt,
            active_charset: CharsetIndex::default(),
            scroll_region,
            event_proxy,
            colors: term_colors,
            title: String::from(""),
            tabs: TabStops::new(cols),
            mode: Mode::SHOW_CURSOR
                | Mode::LINE_WRAP
                | Mode::ALTERNATE_SCROLL
                | Mode::URGENCY_HINTS,
            damage: TermDamageState::new(rows),
            resize_policy: ResizePolicy::Reflow,
            native_repaint: NativeRepaint::Idle,
            active_prompt_follow: false,
            shell_clear_deadline: None,
            shell_clear_rehome_deadline: None,
            history_just_erased: false,
            worker_resize_metrics: None,
            graphics: Graphics::new(&dimensions),
            #[cfg(feature = "graphics")]
            glyph_registry: None,
            default_cursor_shape: cursor_shape,
            cursor_shape,
            blinking_cursor: false,
            default_blinking_cursor: false,
            cursor_is_default: true,
            program_clipboard_write: false,
            window_id,
            route_id,
            title_stack: Default::default(),
            current_directory: None,
            user_vars: rustc_hash::FxHashMap::default(),
            user_var_write_stamps: rustc_hash::FxHashMap::default(),
            user_var_clock: 0,
            user_var_chronology_valid: true,
            last_user_var_rejection: None,
            integration_scopes: Default::default(),
            semantic_prompt_id: None,
            active_semantic_prompt: None,
            semantic_command_candidate: None,
            semantic_command_started: None,
            semantic_command_output_observed: false,
            wsl_start: None,
            semantic_command_result_sequence: 0,
            instance_id: archive::next_instance_id(),
            display_generation: 0,
            command_action_generation: 0,
            command_action_last: None,
            workflow_input: command_actions::WorkflowInputState::default(),
            session_started: std::time::Instant::now(),
            session_activity: SessionActivity::default(),
            pending_semantic_command_boundary: None,
            damage_event_in_flight: false,
            last_bell: None,
            program_status: Default::default(),
            checksum_reports: false,
            checksum_default: crate::ansi::checksum::ChecksumFlags::empty(),
            checksum_flags: crate::ansi::checksum::ChecksumFlags::empty(),
            modify_other_keys: 0,
            keyboard_mode_stack: Default::default(),
            keyboard_mode_idx: 0,
            inactive_keyboard_mode_stack: Default::default(),
            inactive_keyboard_mode_idx: 0,
        }
    }

    fn next_user_var_serial(&mut self) -> Option<NonZeroU64> {
        if !self.user_var_chronology_valid {
            return None;
        }
        let Some(serial) = self.user_var_clock.checked_add(1).and_then(NonZeroU64::new)
        else {
            // Never reuse a serial or mutate metadata without representable
            // provenance. Existing values remain unavailable for framed use.
            self.user_var_chronology_valid = false;
            self.damage_cursor_line();
            return None;
        };
        self.user_var_clock = serial.get();
        self.user_var_write_stamps
            .retain(|name, _| self.user_vars.contains_key(name));
        Some(serial)
    }

    /// Copy successful-write chronology without allocating or mutating state.
    /// Trusted direct map mutation is not accepted-write provenance. In
    /// particular, embedders must not remove/reinsert the same name behind
    /// this owner and then treat its old stamp as provenance of the new value.
    pub fn user_var_write_stamp(&self, name: &str) -> Option<UserVarWriteStamp> {
        if !self.user_var_chronology_valid || !self.user_vars.contains_key(name) {
            return None;
        }
        self.user_var_write_stamps
            .get(name)
            .map(|record| record.stamp)
    }

    pub fn paste_destination(&self) -> PasteDestination {
        PasteDestination {
            scope: self.integration_scope_revision(),
            generation: self.workflow_generation(),
            input_revision: self.workflow_input_revision(),
            shell_stamp: self
                .user_var_write_stamp("automexia_shell_name")
                .map(|stamp| stamp.latest),
            prompt: self
                .active_semantic_prompt
                .as_ref()
                .map(|prompt| (prompt.id, prompt.phase)),
            mode_bits: (self.mode
                & (Mode::BRACKETED_PASTE
                    | Mode::WIN32_INPUT
                    | Mode::ALT_SCREEN
                    | Mode::VI))
                .bits(),
        }
    }

    /// Whether the preceding accepted write to this name was exactly "1".
    /// This supplements write order when a begin/end pair arrives between
    /// renderer snapshots; arbitrary previous values are not retained.
    pub fn user_var_previous_was_one(&self, name: &str) -> bool {
        self.user_var_chronology_valid
            && self.user_vars.contains_key(name)
            && self
                .user_var_write_stamps
                .get(name)
                .is_some_and(|record| record.previous_was_one)
    }

    /// False after the per-terminal event counter is exhausted. A new terminal
    /// is required to establish a fresh chronology; resetting cells does not.
    pub fn user_var_chronology_valid(&self) -> bool {
        self.user_var_chronology_valid
    }

    /// Last representable rejected attempt. Check chronology validity before
    /// comparing this serial; serials from different terminals are unrelated.
    pub fn last_user_var_rejection(&self) -> Option<NonZeroU64> {
        self.last_user_var_rejection
    }

    pub fn mark_fully_damaged(&mut self) {
        // Only emit event if we weren't already fully damaged
        let was_damaged = self.damage.full;
        self.damage.full = true;

        // Request a render to display the damage
        if !was_damaged {
            self.event_proxy
                .send_event(RioEvent::RenderRoute(self.route_id), self.window_id);
        }
    }

    #[inline]
    pub fn is_fully_damaged(&self) -> bool {
        self.damage.full
    }

    /// Update selection damage tracking.
    /// This should be called when the selection changes to damage only the affected lines.
    pub fn update_selection_damage(
        &mut self,
        new_selection: Option<SelectionRange>,
        display_offset: usize,
    ) {
        // Damage old selection lines if they exist
        if let Some(old_selection) = self.damage.last_selection {
            self.damage.damage_selection(old_selection, display_offset);
        }

        // Damage new selection lines if they exist
        if let Some(new_selection) = new_selection {
            self.damage.damage_selection(new_selection, display_offset);
        }

        // Update the stored selection
        self.damage.last_selection = new_selection;
    }
    #[must_use]
    pub fn damage(&mut self) -> TermDamage<'_> {
        // Ensure the entire terminal is damaged after entering insert mode.
        // Leaving is handled in the ansi handler.
        if self.mode.contains(Mode::INSERT) {
            self.mark_fully_damaged();
        }

        let previous_cursor =
            mem::replace(&mut self.damage.last_cursor, self.grid.cursor.pos);

        if self.damage.full {
            return TermDamage::Full;
        }

        // Add information about old cursor position and new one if they are not the same, so we
        // cover everything that was produced by `Term::input`.
        if self.damage.last_cursor != previous_cursor {
            // Damage the entire line where the previous cursor was
            let previous_line = previous_cursor.row.0 as usize;
            self.damage.damage_line(previous_line);
        }

        // Always damage current cursor.
        // self.damage_cursor();

        // NOTE: damage which changes all the content when the display offset is non-zero (e.g.
        // scrolling) is handled via full damage.
        let display_offset = self.grid.display_offset();
        TermDamage::Partial(TermDamageIterator::new(&self.damage.lines, display_offset))
    }

    /// Peek damage event based on current damage state
    pub fn peek_damage_event(&self) -> Option<TerminalDamage> {
        if self.damage.full {
            Some(TerminalDamage::Full)
        } else if self.damage.lines.iter().any(|line| line.is_damaged()) {
            Some(TerminalDamage::Partial)
        } else if self.damage.last_cursor != self.grid.cursor.pos {
            Some(TerminalDamage::CursorOnly)
        } else {
            None
        }
    }

    #[inline]
    pub fn reset_damage(&mut self) {
        self.damage.reset();
        // A consumed frame includes the cursor snapshot. Record it here
        // so quiet PTY drains do not emit CursorOnly forever.
        self.damage.last_cursor = self.grid.cursor.pos;
    }

    #[inline]
    pub fn display_offset(&self) -> usize {
        self.grid.display_offset()
    }

    pub fn following_active_cursor(&self) -> bool {
        self.grid.display_offset() == 0 || self.active_prompt_follow
    }

    pub fn active_prompt_follow(&self) -> bool {
        self.active_prompt_follow
    }

    fn release_active_prompt_follow(&mut self) {
        if self.active_prompt_follow {
            self.active_prompt_follow = false;
            self.set_display_scroll(Scroll::Bottom);
        }
    }

    fn suspend_active_prompt_follow(&mut self) {
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            active.view_follow_allowed = false;
        }
        self.release_active_prompt_follow();
    }

    /// Examine at most one viewport of real current-generation source rows.
    /// Called only after geometry or PTY state changes, never during rendering.
    fn refresh_active_prompt_follow(&mut self) {
        if !self.following_active_cursor() {
            return;
        }
        let previous_reason = self.active_prompt_follow;
        let offset = self.active_prompt_follow_offset();
        self.active_prompt_follow = offset != 0;
        let delta = offset as i32 - self.grid.display_offset() as i32;
        if delta != 0 {
            self.set_display_scroll(Scroll::Delta(delta));
        } else if previous_reason != self.active_prompt_follow {
            self.mark_fully_damaged();
        }
    }

    fn active_prompt_follow_offset(&self) -> usize {
        use crate::crosswords::grid::row::SemanticPrompt;
        const MAX_FOLLOW_ROWS: i32 = 512;
        const MAX_FOLLOW_CELLS: usize = 16 * 1024;
        if self
            .mode
            .intersects(Mode::ALT_SCREEN | Mode::VI | Mode::MOUSE_MODE)
        {
            return 0;
        }
        let Some(active) = self.active_semantic_prompt.as_ref().filter(|active| {
            active.phase == ActivePromptPhase::Input && active.view_follow_allowed
        }) else {
            return 0;
        };
        // Reflow can retain an in-flight Unix prompt in history too. Use the
        // same bounded presentation-only follow as ConPTY when the entire
        // current context and cursor fit, without changing native coordinates.
        let Some((id, snapshot)) = active.id.zip(active.snapshot.as_ref()) else {
            return 0;
        };
        if snapshot.context_text.len() > MAX_FOLLOW_CELLS {
            return 0;
        }
        let cursor = self.grid.cursor.pos.row.0;
        let rows = self.grid.screen_lines() as i32;
        if !(0..rows).contains(&cursor) {
            return 0;
        }
        let expected = snapshot.context_text.trim_matches(['\0', ' ', '\r', '\n']);
        if expected.len() > MAX_FOLLOW_CELLS {
            return 0;
        }
        let oldest = (cursor + 1 - rows.min(MAX_FOLLOW_ROWS))
            .max(-(self.grid.history_size() as i32));
        let mut first = cursor;
        let mut cells = 0usize;
        for row in (oldest..=cursor).rev() {
            let source = &self.grid[Line(row)];
            if source.semantic_prompt_id != Some(id) {
                return 0;
            }
            cells = cells.saturating_add(source.occ.min(self.grid.columns()));
            if cells > MAX_FOLLOW_CELLS {
                return 0;
            }
            first = row;
            if source.semantic_prompt == SemanticPrompt::Prompt {
                break;
            }
        }
        if first >= 0 || self.grid[Line(first)].semantic_prompt != SemanticPrompt::Prompt
        {
            return 0;
        }
        // Keep both source cell inspection and expanded combining-character
        // bytes bounded. Compare once per physical row; never search for a
        // matching suffix or repeatedly scan an accumulating context string.
        let mut text = String::new();
        for row in first..=cursor {
            let source = &self.grid[Line(row)];
            for column in 0..source.occ.min(self.grid.columns()) {
                let position = Pos::new(Line(row), Column(column));
                if matches!(
                    self.grid[position].wide(),
                    Wide::Spacer | Wide::LeadingSpacer
                ) {
                    continue;
                }
                for character in self.grid.cell_text(position) {
                    if text.len() + character.len_utf8() > MAX_FOLLOW_CELLS {
                        return 0;
                    }
                    text.push(character);
                }
            }
            let context = text.trim_matches(['\0', ' ', '\r', '\n']);
            if context == expected {
                return first.unsigned_abs() as usize;
            }
            if context.len() > expected.len() {
                return 0;
            }
        }
        0
    }

    /// Clear the visible viewport without discarding saved scrollback.
    #[inline]
    pub fn clear_visible_screen(&mut self) {
        self.touch_display();
        self.clear_screen(ClearMode::All);
    }

    #[inline]
    pub fn clear_saved_history(&mut self) {
        self.touch_display();
        self.clear_screen(ClearMode::Saved);
        self.history_just_erased = false;
    }

    /// Clear the visible screen and all scrollback as one terminal action.
    #[inline]
    pub fn clear_screen_and_history(&mut self) {
        self.touch_display();
        self.clear_screen(ClearMode::All);
        self.clear_screen(ClearMode::Saved);
        self.history_just_erased = false;
    }

    /// Tell the terminal that Automexia forwarded its built-in clear shortcut
    /// to the shell. An ensuing full erase belongs to that shell redraw, so
    /// restoring the previous prompt mid-stream would duplicate it. This hint
    /// is pane-local, short-lived, and never changes the bytes sent to the PTY.
    pub fn begin_shell_clear(&mut self) {
        self.suspend_active_prompt_follow();
        self.shell_clear_rehome_deadline = None;
        self.shell_clear_deadline = self
            .active_semantic_prompt
            .as_ref()
            .filter(|active| {
                active.phase == ActivePromptPhase::Input
                    && !self.mode.contains(Mode::ALT_SCREEN)
            })
            .map(|_| std::time::Instant::now() + std::time::Duration::from_secs(2));
    }

    /// Whether the shell integration left the person's own prompt in place.
    /// The shell alone draws and redraws such a prompt, so the terminal keeps
    /// no context rows of its own for it.
    pub fn shell_owns_prompt(&self) -> bool {
        self.user_vars
            .get("semantic_prompt_style")
            .is_some_and(|style| style == "own")
    }

    /// A person's own prompt may span several rows, while `A` marks only the
    /// first one. Claim the rest, up to the row that takes input, so they are
    /// not read as command output.
    fn claim_own_prompt_rows(&mut self) {
        use crate::crosswords::grid::row::SemanticPrompt;
        const MAX_ROWS: i32 = 32;

        let Some(prompt_id) = self.active_semantic_prompt.as_ref().map(|a| a.id) else {
            return;
        };
        let cursor = self.grid.cursor.pos.row;
        let top = self.grid.topmost_line().0.max(cursor.0 - MAX_ROWS);
        // An earlier input row belongs to an earlier prompt: never cross it.
        let owner = (top..=cursor.0)
            .rev()
            .map(Line)
            .take_while(|line| {
                *line == cursor || self.grid[*line].semantic_input.is_none()
            })
            .find(|line| self.grid[*line].semantic_prompt == SemanticPrompt::Prompt)
            .filter(|line| self.grid[*line].semantic_prompt_id == prompt_id);
        match owner {
            Some(owner) => {
                for line in (owner.0 + 1..=cursor.0).map(Line) {
                    if self.grid[line].semantic_prompt == SemanticPrompt::None {
                        self.grid[line].set_semantic_prompt(
                            SemanticPrompt::PromptContinuation,
                            prompt_id,
                        );
                        if line.0 >= 0 {
                            self.damage.damage_line(line.0 as usize);
                        }
                    }
                }
            }
            // Without its first row, the shell redrew only the input line, for
            // example after a screen clear. That row is the whole prompt now.
            None => {
                self.grid[cursor].set_semantic_prompt(SemanticPrompt::Prompt, prompt_id);
            }
        }
    }

    /// Whether CMD's integrated line editor owns the current cursor row.
    /// A foreground child may stay on the primary screen, so the launch
    /// executable and screen mode alone cannot authorize a host-side clear.
    pub fn host_clear_input_prompt_active(&self) -> bool {
        use crate::crosswords::grid::row::SemanticPrompt;

        // A locally launched CMD can be hosting SSH. Remote prompt markers
        // cannot authorize CMD's local-only display clear behavior.
        if self.integration_scope_active() {
            return false;
        }
        if self
            .user_vars
            .get("automexia_env_pending")
            .map(String::as_str)
            == Some("1")
        {
            return false;
        }
        if self
            .user_vars
            .get("automexia_prompt_active")
            .map(String::as_str)
            != Some("1")
        {
            return false;
        }
        let Some(active) = self.active_semantic_prompt.as_ref() else {
            return false;
        };
        if active.phase != ActivePromptPhase::Input {
            return false;
        }
        let row = self.grid.cursor.pos.row.0;
        if row < 0 || row as usize >= self.grid.screen_lines() {
            return false;
        }
        let current = &self.grid[Line(row)];
        current.semantic_prompt != SemanticPrompt::None
            && current.semantic_prompt_id == active.id
    }

    /// Clear a native line editor's surrounding window without changing its
    /// input buffer or the cursor position known to the child console. CMD
    /// does not interpret form feed as a clear request, so the host owns only
    /// the display here. Wrapped rows immediately before the cursor remain
    /// part of the same edit line; no bytes are written to the PTY.
    pub fn clear_window_preserving_input(&mut self) -> usize {
        self.touch_display();
        self.grid.scroll_display(Scroll::Bottom);
        let lines = self.grid.screen_lines();
        if lines == 0 || self.grid.columns() == 0 {
            return 0;
        }
        let cursor_row = self.grid.cursor.pos.row.0.clamp(0, lines as i32 - 1);
        let mut first_input_row = cursor_row;
        let final_column = Column(self.grid.columns() - 1);
        while first_input_row > 0
            && self.grid[Line(first_input_row - 1)][final_column].wrapline()
        {
            first_input_row -= 1;
        }
        let mut last_input_row = cursor_row;
        while (last_input_row as usize) + 1 < lines
            && self.grid[Line(last_input_row)][final_column].wrapline()
        {
            last_input_row += 1;
        }
        // Automexia's CMD prompt can occupy separate semantic spacer, path,
        // and input rows. Keep that active context with the edit line so a
        // host-only clear does not leave a bare input caret without its path.
        if self.host_clear_input_prompt_active() {
            if let Some(prompt_id) = self
                .active_semantic_prompt
                .as_ref()
                .and_then(|active| active.id)
            {
                let active_rows = self.active_prompt_rows(prompt_id, true);
                if let (Some(first), Some(last)) =
                    (active_rows.first(), active_rows.last())
                {
                    first_input_row = first_input_row.min(first.0);
                    last_input_row = last_input_row.max(last.0);
                }
            } else {
                // Stock CMD's OSC 133 marks carry no aid. Walk back only to
                // this contiguous prompt's A marker, never into an earlier
                // adjacent prompt or completed command output.
                use crate::crosswords::grid::row::SemanticPrompt;
                let mut row = cursor_row;
                while row > 0
                    && self.grid[Line(row)].semantic_prompt != SemanticPrompt::Prompt
                {
                    let previous = &self.grid[Line(row - 1)];
                    if previous.semantic_prompt == SemanticPrompt::None
                        || previous.semantic_prompt_id.is_some()
                    {
                        break;
                    }
                    row -= 1;
                }
                if self.grid[Line(row)].semantic_prompt == SemanticPrompt::Prompt {
                    first_input_row = first_input_row.min(row);
                }
            }
        }

        self.grid.sync_template_style();
        if first_input_row > 0 {
            self.grid.reset_region(..Line(first_input_row));
            self.clip_atlas_placements(0, first_input_row, 0, self.grid.columns());
        }
        if (last_input_row as usize) + 1 < lines {
            self.grid.reset_region(Line(last_input_row + 1)..);
            self.clip_atlas_placements(
                last_input_row + 1,
                lines as i32,
                0,
                self.grid.columns(),
            );
        }
        self.grid.clear_history();
        self.expire_atlas_placements();
        self.selection = None;
        self.mark_fully_damaged();
        if !self.graphics.kitty_placements.is_empty() {
            self.graphics.kitty_graphics_dirty = true;
        }
        first_input_row.max(0) as usize
    }

    /// Scroll so the previous (`forward = false`) or next prompt row
    /// starts at the top of the viewport. Prompts come from OSC 133
    /// marks; a run of consecutive prompt rows counts as one prompt.
    #[must_use]
    pub fn scroll_to_prompt(&mut self, forward: bool) -> bool {
        use crate::crosswords::grid::row::SemanticPrompt;

        let display_offset = self.grid.display_offset() as i32;
        let history = self.grid.history_size() as i32;
        let screen_lines = self.grid.screen_lines() as i32;
        let top = -display_offset;

        // OSC 133 `A` marks a real prompt start, while wrapped/reflowed rows
        // use `PromptContinuation`. Distinct prompts may be adjacent (for
        // example after a silent command), so merely checking whether the row
        // above is marked would incorrectly merge and skip one command. A
        // retained continuation at the oldest history edge remains a valid
        // degraded target after its original start row has been evicted.
        let is_prompt_start = |line: i32| {
            let row = &self.grid[Line(line)];
            if row.semantic_prompt == SemanticPrompt::None {
                return false;
            }
            if row.semantic_prompt == SemanticPrompt::Prompt || line == -history {
                return true;
            }

            let previous = &self.grid[Line(line - 1)];
            previous.semantic_prompt == SemanticPrompt::None
                || row.semantic_prompt_id.is_some()
                    && row.semantic_prompt_id != previous.semantic_prompt_id
        };

        let target = if forward {
            (top + 1..screen_lines).find(|line| is_prompt_start(*line))
        } else {
            (-history..top).rev().find(|line| is_prompt_start(*line))
        };

        let Some(line) = target else {
            return false;
        };
        let new_offset = (-line).max(0);
        if new_offset == display_offset {
            return false;
        }
        self.scroll_display(Scroll::Delta(new_offset - display_offset));
        self.grid.display_offset() as i32 != display_offset
    }

    #[inline]
    pub fn scroll_display(&mut self, scroll: Scroll) {
        let was_following_prompt = self.active_prompt_follow;
        self.active_prompt_follow = false;
        self.set_display_scroll(scroll);
        if matches!(scroll, Scroll::Bottom) {
            self.refresh_active_prompt_follow();
        }
        if was_following_prompt != self.active_prompt_follow {
            // A zero-distance manual scroll still changes live chrome/cursor.
            self.mark_fully_damaged();
        }
    }

    fn set_display_scroll(&mut self, scroll: Scroll) {
        let old_display_offset = self.grid.display_offset();
        self.grid.scroll_display(scroll);
        self.event_proxy
            .send_event(RioEvent::MouseCursorDirty, self.window_id);

        // Clamp vi mode cursor to the viewport.
        let viewport_start = -(self.grid.display_offset() as i32);
        let viewport_end = viewport_start + self.grid.bottommost_line().0;
        let vi_cursor_line = &mut self.vi_mode_cursor.pos.row.0;
        *vi_cursor_line =
            std::cmp::min(viewport_end, std::cmp::max(viewport_start, *vi_cursor_line));
        self.vi_mode_recompute_selection();

        // Damage everything if display offset changed.
        if old_display_offset != self.grid.display_offset() {
            self.mark_fully_damaged();
            // Scrolling changes image positions on screen
            if !self.graphics.kitty_placements.is_empty() {
                self.graphics.kitty_graphics_dirty = true;
            }
        }
    }

    /// Lines ever evicted off the scrollback ring (see
    /// `Grid::lines_evicted`).
    #[inline]
    pub fn lines_evicted(&self) -> u64 {
        self.grid.lines_evicted()
    }

    #[inline]
    pub fn bottommost_line(&self) -> Line {
        self.grid.bottommost_line()
    }

    #[inline]
    pub fn colors(&self) -> &TermColors {
        &self.colors
    }

    /// Get queues to update graphic data. If both queues are empty, it returns
    /// `None`.
    #[inline]
    pub fn graphics_take_queues(&mut self) -> Option<UpdateQueues> {
        self.graphics.take_queues()
    }

    #[inline]
    pub fn send_graphics_updates(&mut self) {
        if self.graphics.has_pending_updates() {
            if let Some(queues) = self.graphics.take_queues() {
                self.event_proxy.send_event(
                    RioEvent::UpdateGraphics {
                        route_id: self.route_id,
                        queues,
                    },
                    self.window_id,
                );
            }
        }
    }

    #[inline]
    pub fn exit(&mut self)
    where
        U: EventListener,
    {
        self.event_proxy
            .send_event(RioEvent::CloseTerminal(self.route_id), self.window_id);
    }

    /// Select the native backend's resize contract before serving its output.
    pub fn set_resize_policy(&mut self, policy: ResizePolicy) {
        self.resize_policy = policy;
        self.native_repaint = NativeRepaint::Idle;
    }

    #[cfg(all(windows, feature = "pty"))]
    pub(crate) fn enable_worker_resize(&mut self) {
        self.worker_resize_metrics =
            Some((self.graphics.cell_width, self.graphics.cell_height));
    }

    #[cfg(feature = "pty")]
    pub(crate) fn commit_worker_resize(&mut self, columns: usize, rows: usize) {
        if let Some(metrics) = self.worker_resize_metrics {
            self.resize_grid(WorkerResizeDimensions {
                columns,
                rows,
                metrics,
            });
            self.event_proxy
                .send_event(RioEvent::TerminalDamaged(self.route_id), self.window_id);
        }
    }

    pub fn resize<S: Dimensions>(&mut self, size: S) {
        if self.worker_resize_metrics.is_some() {
            let metrics = (size.square_width(), size.square_height());
            self.worker_resize_metrics = Some(metrics);
            // Apply font/cell changes now, but only the PTY worker may reflow
            // managed ConPTY geometry after selecting the effective resize.
            self.resize_grid(WorkerResizeDimensions {
                columns: self.grid.columns(),
                rows: self.grid.screen_lines(),
                metrics,
            });
        } else {
            self.resize_grid(size);
        }
    }

    fn resize_grid<S: Dimensions>(&mut self, size: S) {
        self.touch_display();
        let old_cols = self.grid.columns();
        let old_lines = self.grid.screen_lines();
        let num_cols = size.columns();
        let num_lines = size.screen_lines();
        let was_following_active_cursor = self.following_active_cursor();

        if old_cols == num_cols && old_lines == num_lines {
            // Same grid, but the cell size may still have changed (a
            // font or DPI change that kept cols/rows constant). Keep
            // the graphics cell metrics and placements in sync so
            // cell-sized images keep tracking the grid.
            if self.graphics.cell_width != size.square_width()
                || self.graphics.cell_height != size.square_height()
            {
                self.graphics.resize(&size);
                let cell_w = self.graphics.cell_width.round() as usize;
                let cell_h = self.graphics.cell_height.round() as usize;
                if cell_w > 0 && cell_h > 0 {
                    for p in self.graphics.kitty_placements.values_mut() {
                        let (iw, ih) = self
                            .graphics
                            .kitty_images
                            .get(&p.image_id)
                            .map(|s| (s.data.width, s.data.height))
                            .unwrap_or((0, 0));
                        p.rescale(iw, ih, cell_w, cell_h);
                    }
                    for p in self
                        .graphics
                        .kitty_inactive_screen
                        .kitty_placements
                        .values_mut()
                    {
                        let (iw, ih) = self
                            .graphics
                            .kitty_inactive_screen
                            .kitty_images
                            .get(&p.image_id)
                            .map(|s| (s.data.width, s.data.height))
                            .unwrap_or((0, 0));
                        p.rescale(iw, ih, cell_w, cell_h);
                    }
                    if !self.graphics.kitty_placements.is_empty()
                        || !self
                            .graphics
                            .kitty_inactive_screen
                            .kitty_placements
                            .is_empty()
                    {
                        self.graphics.kitty_graphics_dirty = true;
                    }
                }
                // The pixel size of the text area changed with the cells.
                self.report_size_if_requested();
            }
            info!("Crosswords::resize dimensions unchanged");
            return;
        }
        self.native_repaint = if self.resize_policy == ResizePolicy::Conpty {
            NativeRepaint::AwaitingHide
        } else {
            NativeRepaint::Idle
        };
        self.capture_active_prompt_snapshot(true);
        let vi_follows_selection = self.mode.contains(Mode::VI)
            && self.selection.as_ref().is_some_and(|selection| {
                selection.active_anchor().point == self.vi_mode_cursor.pos
            });
        // Move vi mode cursor with the content.
        let history_size = self.history_size();
        let mut delta = num_lines as i32 - old_lines as i32;
        let min_delta =
            std::cmp::min(0, num_lines as i32 - self.grid.cursor.pos.row.0 - 1);

        delta = std::cmp::min(std::cmp::max(delta, min_delta), history_size as i32);
        if self.resize_policy == ResizePolicy::Conpty {
            delta = delta.min(0);
        }
        self.vi_mode_cursor.pos.row += delta;

        // Image placements (kitty and sixel/iTerm2) anchor at absolute
        // rows. A column reflow moves content to different rows, so ask
        // each grid to record an exact old-row to new-row mapping while
        // it reflows, but only when that grid's screen actually has
        // placements; tracking costs a Vec sized to the ring. Vertical
        // resizes never move content in absolute row space and produce
        // no remap.
        let active_has_placements = !self.graphics.kitty_placements.is_empty()
            || !self.graphics.atlas_placements.is_empty();
        let inactive_has_placements = !self
            .graphics
            .kitty_inactive_screen
            .kitty_placements
            .is_empty()
            || !self
                .graphics
                .kitty_inactive_screen
                .atlas_placements
                .is_empty();

        let is_alt = self.mode.contains(Mode::ALT_SCREEN);
        let mut selection_points = if old_cols != num_cols {
            self.selection
                .as_ref()
                .map_or([None; 2], Selection::reflow_points)
        } else {
            [None; 2]
        };
        self.grid.track_reflow_remap = active_has_placements;
        self.inactive_grid.track_reflow_remap = inactive_has_placements;
        let preserve_history = self.resize_policy == ResizePolicy::Conpty;
        self.grid.resize_with_policy(
            !is_alt,
            num_lines,
            num_cols,
            &mut selection_points,
            preserve_history,
        );
        self.inactive_grid.resize_with_policy(
            is_alt,
            num_lines,
            num_cols,
            &mut [None; 2],
            preserve_history,
        );
        self.grid.track_reflow_remap = false;
        self.inactive_grid.track_reflow_remap = false;
        let active_remap = self.grid.reflow_remap.take();
        let inactive_remap = self.inactive_grid.reflow_remap.take();

        // Invalidate selection and tabs only when necessary.
        if old_cols != num_cols {
            self.selection = self
                .selection
                .take()
                .and_then(|selection| selection.remap_reflow(selection_points));
            if vi_follows_selection {
                if let Some(selection) = &self.selection {
                    // Keep the next Vi motion attached to the same retained
                    // endpoint; the existing viewport clamp still applies.
                    self.vi_mode_cursor.pos = selection.active_anchor().point;
                }
            }

            // Recreate tabs list.
            self.tabs.resize(num_cols);
        } else if let Some(selection) = self.selection.take() {
            let max_lines = std::cmp::max(num_lines, old_lines) as i32;
            let range = Line(0)..Line(max_lines);
            self.selection = selection.rotate(&self.grid, &range, -delta);
        }

        // Clamp vi cursor to viewport.
        let vi_pos = self.vi_mode_cursor;
        let viewport_top = Line(-(self.grid.display_offset() as i32));
        let viewport_bottom = viewport_top + self.bottommost_line();
        self.vi_mode_cursor.pos.row =
            std::cmp::max(std::cmp::min(vi_pos.pos.row, viewport_bottom), viewport_top);
        self.vi_mode_cursor.pos.col =
            std::cmp::min(vi_pos.pos.col, self.grid.last_column());

        // Reset scrolling region.
        self.scroll_region = Line(0)..Line(self.grid.screen_lines() as i32);

        // Resize damage information.
        self.damage.resize(num_lines);

        // Update size information for graphics.
        self.graphics.resize(&size);

        // Rescale overlay placements for the new cell size (cell-sized
        // placements track the grid; native-size ones keep their pixel
        // dimensions). Active and inactive screens both get the
        // treatment so alt-screen images aren't stale on swap-back.
        let cell_w = self.graphics.cell_width.round() as usize;
        let cell_h = self.graphics.cell_height.round() as usize;
        if cell_w > 0 && cell_h > 0 {
            for p in self.graphics.kitty_placements.values_mut() {
                let (iw, ih) = self
                    .graphics
                    .kitty_images
                    .get(&p.image_id)
                    .map(|s| (s.data.width, s.data.height))
                    .unwrap_or((0, 0));
                p.rescale(iw, ih, cell_w, cell_h);
            }
            for p in self
                .graphics
                .kitty_inactive_screen
                .kitty_placements
                .values_mut()
            {
                let (iw, ih) = self
                    .graphics
                    .kitty_inactive_screen
                    .kitty_images
                    .get(&p.image_id)
                    .map(|s| (s.data.width, s.data.height))
                    .unwrap_or((0, 0));
                p.rescale(iw, ih, cell_w, cell_h);
            }
        }

        // Re-anchor placements through the exact reflow row mapping:
        // each one moves to wherever its anchor row's content landed.
        // Kitty placements on a dropped row stay put (they float and
        // get culled off screen); sixel/iTerm2 placements are grid
        // content and are destroyed, along with any that a truncation
        // pushed past the ring end.
        if let Some(remap) = &active_remap {
            let max_abs =
                self.grid.lines_evicted() as i64 + self.grid.total_lines() as i64;
            for p in self.graphics.kitty_placements.values_mut() {
                if let Some(abs) = remap.remap_abs(p.dest_row) {
                    p.dest_row = abs;
                }
            }
            let before = self.graphics.atlas_placements.len();
            self.graphics.atlas_placements.retain_mut(|p| {
                match remap.remap_abs(p.abs_row) {
                    Some(abs) if abs < max_abs => {
                        p.abs_row = abs;
                        true
                    }
                    _ => false,
                }
            });
            if self.graphics.atlas_placements.len() != before {
                self.graphics.recount_atlas_keys();
                self.send_graphics_updates();
            }
        }
        if let Some(remap) = &inactive_remap {
            let max_abs = self.inactive_grid.lines_evicted() as i64
                + self.inactive_grid.total_lines() as i64;
            let inactive = &mut self.graphics.kitty_inactive_screen;
            for p in inactive.kitty_placements.values_mut() {
                if let Some(abs) = remap.remap_abs(p.dest_row) {
                    p.dest_row = abs;
                }
            }
            let before = inactive.atlas_placements.len();
            inactive
                .atlas_placements
                .retain_mut(|p| match remap.remap_abs(p.abs_row) {
                    Some(abs) if abs < max_abs => {
                        p.abs_row = abs;
                        true
                    }
                    _ => false,
                });
            if inactive.atlas_placements.len() != before {
                self.graphics.recount_inactive_atlas_keys();
                self.send_graphics_updates();
            }
        }

        // The renderer only refreshes its placement snapshot when it
        // sees the dirty flag, and resize invalidates positions even
        // when no placement field changed (history and viewport moved).
        if active_has_placements || inactive_has_placements {
            self.graphics.kitty_graphics_dirty = true;
        }
        self.expire_atlas_placements();

        // Reflow preserves semantic prompt rows and their stable ids as one
        // transaction. Follow the active cursor only when the user was already
        // at the bottom; a user inspecting scrollback keeps their position.
        if was_following_active_cursor {
            self.grid.scroll_display(Scroll::Bottom);
        }

        // Do not reconcile a prompt merely because it is partially outside the
        // viewport. Repair only when the bounded logical block no longer owns
        // its context; this also handles a resize being the last event in a
        // fragmented shell-editor repaint without reintroducing blank bands.
        self.repair_active_prompt_after_resize_if_missing();
        if was_following_active_cursor {
            self.refresh_active_prompt_follow();
        }

        // Grid dimensions and every row position may have changed even when
        // no PTY bytes arrived. Force one complete renderer snapshot so a
        // resize frame cannot combine new overlays with stale row buffers.
        self.mark_fully_damaged();

        self.report_size_if_requested();
    }

    /// Tell a program that asked for in-band size reports (mode 2048) the new
    /// size. Nothing is sent unless the mode is set.
    fn report_size_if_requested(&self) {
        if self.mode.contains(Mode::IN_BAND_SIZE_REPORTS) {
            self.send_in_band_size_report();
        }
    }

    /// `CSI 48 ; rows ; columns ; height ; width t`: the size in cells, then the
    /// text area in pixels. The pixel sizes are zero while the cell size is not
    /// known yet, which the protocol allows.
    fn send_in_band_size_report(&self) {
        let rows = self.grid.screen_lines();
        let columns = self.grid.columns();
        let cell_width = self.graphics.cell_width.max(0.0).round() as usize;
        let cell_height = self.graphics.cell_height.max(0.0).round() as usize;
        let text = format!(
            "\x1b[48;{rows};{columns};{};{}t",
            rows * cell_height,
            columns * cell_width
        );
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    /// Toggle the vi mode.
    #[inline]
    pub fn toggle_vi_mode(&mut self)
    where
        U: EventListener,
    {
        self.mode ^= Mode::VI;
        // Entering VI makes the current source viewport manual. Preserve its
        // offset so both text and VI cursor remain where the user saw them.
        self.active_prompt_follow = false;

        if self.mode.contains(Mode::VI) {
            let display_offset = self.grid.display_offset() as i32;
            if self.grid.cursor.pos.row > self.grid.bottommost_line() - display_offset {
                // Move cursor to top-left if terminal cursor is not visible.
                let pos = Pos::new(Line(-display_offset), Column(0));
                self.vi_mode_cursor.pos = pos;
            } else {
                // Reset vi mode cursor position to match primary cursor.
                self.vi_mode_cursor.pos = self.grid.cursor.pos;
            }
        }

        // Update UI about cursor blinking state changes.
        self.event_proxy
            .send_event(RioEvent::CursorBlinkingChange, self.window_id);
    }

    /// Update the active selection to match the vi mode cursor position.
    #[inline]
    fn vi_mode_recompute_selection(&mut self) {
        // Require vi mode to be active.
        if !self.mode.contains(Mode::VI) {
            return;
        }

        // Update only if non-empty selection is present.
        if let Some(selection) = self.selection.as_mut().filter(|s| !s.is_empty()) {
            selection.update(self.vi_mode_cursor.pos, Side::Left);
            selection.include_all();
        }
    }

    #[inline]
    pub fn vi_motion(&mut self, motion: ViMotion)
    where
        U: EventListener,
    {
        // Require vi mode to be active.
        if !self.mode.contains(Mode::VI) {
            return;
        }

        // Move cursor.
        self.vi_mode_cursor = self.vi_mode_cursor.motion(self, motion);
        self.vi_mode_recompute_selection();
    }

    /// Move vi cursor to a point in the grid.
    #[inline]
    pub fn vi_goto_pos(&mut self, pos: Pos)
    where
        U: EventListener,
    {
        // Move viewport to make pos visible.
        self.scroll_to_pos(pos);

        // Move vi cursor to the pos.
        self.vi_mode_cursor.pos = pos;

        self.vi_mode_recompute_selection();
    }

    /// Scroll display to point if it is outside of viewport.
    #[inline]
    pub fn scroll_to_pos(&mut self, pos: Pos)
    where
        U: EventListener,
    {
        let display_offset = self.grid.display_offset() as i32;
        let screen_lines = self.grid.screen_lines() as i32;

        if pos.row < -display_offset {
            let lines = pos.row + display_offset;
            self.scroll_display(Scroll::Delta(-lines.0));
        } else if pos.row >= (screen_lines - display_offset) {
            let lines = pos.row + display_offset - screen_lines + 1i32;
            self.scroll_display(Scroll::Delta(-lines.0));
        }
    }

    /// Jump to the end of a wide cell.
    pub fn expand_wide(&self, mut pos: Pos, direction: Direction) -> Pos {
        use crate::crosswords::square::Wide;
        let wide = self.grid[pos.row][pos.col].wide();

        match direction {
            Direction::Right
                if matches!(wide, Wide::LeadingSpacer)
                    && pos.row < self.grid.bottommost_line() =>
            {
                pos.col = Column(1);
                pos.row += 1;
            }
            Direction::Right if matches!(wide, Wide::Wide) => {
                pos.col = std::cmp::min(pos.col + 1, self.grid.last_column());
            }
            Direction::Left if matches!(wide, Wide::Wide | Wide::Spacer) => {
                if matches!(wide, Wide::Spacer) && pos.col > Column(0) {
                    pos.col -= 1;
                }

                let prev = pos.sub(&self.grid, Boundary::Grid, 1);
                if matches!(self.grid[prev].wide(), Wide::LeadingSpacer) {
                    pos = prev;
                }
            }
            _ => (),
        }

        pos
    }

    #[inline]
    pub fn semantic_escape_chars(&self) -> &str {
        &self.semantic_escape_chars
    }

    /// Establish the semantic owner of a text destination row. During prompt
    /// editing this attaches reused rows to the active OSC 133 generation.
    /// Outside that phase, new terminal output retires stale prompt/result
    /// metadata before it can be copied into renderer snapshots.
    #[inline]
    fn prepare_text_destination_row(&mut self) {
        // Fish redraws its native prompt without invoking fish_prompt events.
        // Its explicit initial B freezes only our spacer, so the first text
        // after an acknowledged clear safely anchors that single context row.
        if self.shell_clear_rehome_deadline.is_some()
            && self
                .user_vars
                .get("automexia_shell_name")
                .map(String::as_str)
                == Some("fish")
        {
            self.arm_shell_clear_repair();
        }
        let row = self.grid.cursor.pos.row;
        let Some(active) = self.active_semantic_prompt.as_ref() else {
            self.grid[row].clear_semantic_metadata();
            return;
        };
        let Some(prompt_id) = active.id else {
            // Legacy integrations explicitly mark their prompt rows, but do
            // not provide a stable generation that can claim other rows.
            return;
        };
        // Native full-viewport repaints also arrive while the shell is editing.
        // They must not relabel completed output as the active prompt: repair
        // would subsequently erase those rows as stale prompt remnants.
        let continues_input = active.phase == ActivePromptPhase::Input
            && row > self.grid.topmost_line()
            && self.grid[row - 1i32].semantic_prompt_id == Some(prompt_id);
        let may_claim_row = continues_input
            || (active.phase == ActivePromptPhase::Context && active.context_row_open)
            || active.force_repair;
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            active.full_erase_pending = false;
            if active.repair_pending && active.force_repair {
                active.repair_input_written = true;
            }
        }
        if may_claim_row && self.grid[row].semantic_prompt_id != Some(prompt_id) {
            let input = continues_input
                .then(|| self.grid[row - 1i32].semantic_input)
                .flatten()
                .map(|input| crate::crosswords::grid::row::SemanticInput {
                    column: 0,
                    continuation: true,
                    ..input
                });
            self.grid[row].set_semantic_prompt(
                crate::crosswords::grid::row::SemanticPrompt::PromptContinuation,
                Some(prompt_id),
            );
            self.grid[row].semantic_input = input;
        }
    }

    #[inline]
    pub fn wrapline(&mut self) {
        if !self.mode.contains(Mode::LINE_WRAP) {
            return;
        }

        let prompt_id = self.grid[self.grid.cursor.pos.row].semantic_prompt_id;
        let input = self.grid[self.grid.cursor.pos.row]
            .semantic_input
            .map(|input| input.after_prefix(self.grid.columns()));
        let continues_prompt = self.grid[self.grid.cursor.pos.row].semantic_prompt
            != crate::crosswords::grid::row::SemanticPrompt::None;
        self.grid.cursor_cell().set_wrapline(true);

        if self.grid.cursor.pos.row + 1 >= self.scroll_region.end {
            self.linefeed_inner();
        } else {
            self.damage_cursor();
            self.grid.cursor.pos.row += 1;
        }

        self.grid.cursor.pos.col = Column(0);
        self.grid.cursor.should_wrap = false;
        if continues_prompt {
            let row = self.grid.cursor.pos.row;
            self.grid[row].set_semantic_prompt(
                crate::crosswords::grid::row::SemanticPrompt::PromptContinuation,
                prompt_id,
            );
            self.grid[row].semantic_input = input;
        }
        self.damage_cursor();
    }

    #[inline]
    fn linefeed_inner(&mut self) {
        let next = self.grid.cursor.pos.row + 1;
        if next == self.scroll_region.end {
            self.scroll_up_relative(self.scroll_region.start, 1);
        } else if next < self.grid.screen_lines() {
            self.damage_cursor();
            self.grid.cursor.pos.row += 1;
            self.damage_cursor();
        }
    }

    pub fn history_size(&self) -> usize {
        self.grid
            .total_lines()
            .saturating_sub(self.grid.screen_lines())
    }

    /// The cursor position as a program addresses it: 1-based, and relative to
    /// the top margin while origin mode is set, so a position read back with
    /// CPR can be fed straight into CUP.
    fn reported_cursor_position(&self) -> (usize, usize) {
        let pos = self.grid.cursor.pos;
        let top = if self.mode.contains(Mode::ORIGIN) {
            self.scroll_region.start.0
        } else {
            0
        };
        // The cursor can sit above the margin after the region was changed
        // under it; never report a position before the first row.
        let row = (pos.row.0 - top).max(0) as usize + 1;
        (row, pos.col.0 + 1)
    }

    /// The row `goto` counts from: the top margin while origin mode is set,
    /// the top of the screen otherwise.
    #[inline]
    fn origin_row_offset(&self) -> Line {
        if self.mode.contains(Mode::ORIGIN) {
            self.scroll_region.start
        } else {
            Line(0)
        }
    }

    /// `goto` for a row that is already absolute, such as the cursor's own.
    #[inline]
    fn goto_absolute_row(&mut self, row: Line, col: Column) {
        let relative = row - self.origin_row_offset();
        self.goto(relative, col);
    }

    /// The row CUU moves to. The cursor stops at the top margin when it is in
    /// or below the scrolling region, and at the top of the screen when it is
    /// above the region.
    #[inline]
    fn cursor_row_after_up(&self, rows: usize) -> Line {
        let row = self.grid.cursor.pos.row;
        let top = if row >= self.scroll_region.start {
            self.scroll_region.start
        } else {
            Line(0)
        };
        std::cmp::max(row - rows, top)
    }

    /// The row CUD moves to. The cursor stops at the bottom margin when it is
    /// in or above the scrolling region, and at the bottom of the screen when
    /// it is below the region.
    #[inline]
    fn cursor_row_after_down(&self, rows: usize) -> Line {
        let row = self.grid.cursor.pos.row;
        let bottom = if row < self.scroll_region.end {
            self.scroll_region.end - 1
        } else {
            self.grid.bottommost_line()
        };
        std::cmp::min(row + rows, bottom)
    }

    /// Before an edit that starts or ends at `column`, erase the wide character
    /// that it would cut in two, as xterm and Ghostty do: `column` is then the
    /// second half, and both cells become blanks. Half a character cannot be
    /// drawn, copied or searched.
    fn erase_split_wide(&mut self, line: Line, column: usize) {
        if column == 0 || column >= self.grid.columns() {
            return;
        }
        // Read first: a mutable index would grow the row's occupied length.
        if !matches!(self.grid[line][Column(column)].wide(), Wide::Spacer) {
            return;
        }
        let bg = self.grid.template_style().bg;
        let blank = self.grid.blank_with_bg(bg);
        for cell in &mut self.grid[line][Column(column - 1)..Column(column + 1)] {
            let wraps = cell.wrapline();
            *cell = blank;
            cell.set_wrapline(wraps);
        }
    }

    /// A wide character that did not fit at the end of a row starts the next
    /// one and leaves a leading spacer behind. Call this after an edit of
    /// `line`: once the character is gone from the first column, the spacer is
    /// an ordinary blank.
    fn drop_stale_leading_spacer(&mut self, line: Line) {
        if line <= self.grid.topmost_line()
            || matches!(self.grid[line][Column(0)].wide(), Wide::Wide)
        {
            return;
        }
        let above = line - 1i32;
        let last_column = self.grid.last_column();
        if !matches!(self.grid[above][last_column].wide(), Wide::LeadingSpacer) {
            return;
        }
        self.grid[above][last_column].set_wide(Wide::Narrow);
        if above.0 >= 0 {
            self.damage.damage_line(above.0 as usize);
        }
    }

    /// Move the cells of `line` from `column` on `count` places to the right and
    /// blank the gap, for `ICH` and insert mode. Cells pushed past the last
    /// column are lost, and so is any character that only half fits.
    fn shift_cells_right(&mut self, line: Line, column: usize, count: usize) {
        let columns = self.grid.columns();
        let count = std::cmp::min(count, columns.saturating_sub(column));
        self.erase_split_wide(line, column);
        self.erase_split_wide(line, columns - count);

        let bg = self.grid.template_style().bg;
        let blank = self.grid.blank_with_bg(bg);
        let row = &mut self.grid[line][..];
        for offset in (0..columns - column - count).rev() {
            row.swap(column + count + offset, column + offset);
        }
        for cell in &mut row[column..column + count] {
            *cell = blank;
        }
    }

    /// End the soft wrap of `line`: its last cell no longer says the text
    /// continues on the next row.
    fn end_soft_wrap(&mut self, line: Line) {
        let last_column = self.grid.last_column();
        // Read first: a mutable index would grow the row's occupied length for
        // every row this looks at, wrapped or not.
        if !self.grid[line][last_column].wrapline() {
            return;
        }
        let cell = &mut self.grid[line][last_column];
        cell.set_wrapline(false);
        // A wide character that did not fit leaves a spacer here, and only
        // while it continues on the next row.
        if matches!(cell.wide(), Wide::LeadingSpacer) {
            cell.set_wide(Wide::Narrow);
        }
    }

    /// A prompt that starts at the first column is on a line of its own, so a
    /// soft wrap from the row above ends there. Otherwise a wider window joins
    /// the prompt onto output that did not end in a newline, as happens after
    /// zsh's `PROMPT_SP` padding.
    fn end_soft_wrap_into_cursor_line(&mut self) {
        let cursor = self.grid.cursor.pos;
        if cursor.col != Column(0) || (cursor.row.0 == 0 && self.history_size() == 0) {
            return;
        }
        self.end_soft_wrap(cursor.row - 1);
    }

    /// Keep soft wraps honest after IL, DL, SU, SD or RI moved the rows of
    /// `origin..scroll_region.end` by `lines`.
    ///
    /// Rows that moved together stay joined, so their wraps are kept. A wrap
    /// only breaks where the row below changed: above the shifted rows, whose
    /// next row now is a different one, and on the last row that kept its text
    /// when the rows below it were shifted out. Left alone, a later resize
    /// would reflow those rows into one line that never was one.
    fn end_soft_wraps_around_scroll(
        &mut self,
        origin: Line,
        lines: usize,
        direction: ShiftedRows,
    ) {
        let end = self.scroll_region.end;
        let height = (end.0 - origin.0).max(0) as usize;
        let moved = std::cmp::min(lines, height);
        if moved == 0 {
            return;
        }
        if origin.0 > 0 {
            self.end_soft_wrap(Line(origin.0 - 1));
        } else if matches!(direction, ShiftedRows::Down) && self.history_size() > 0 {
            // The last history row continued into the row that moved down.
            self.end_soft_wrap(Line(-1));
        }
        if moved < height {
            let last_kept = match direction {
                ShiftedRows::Up => Line(end.0 - moved as i32 - 1),
                ShiftedRows::Down => Line(end.0 - 1),
            };
            self.end_soft_wrap(last_kept);
        }
    }

    /// Damage the entire line at the cursor position
    #[inline]
    pub fn damage_cursor_line(&mut self) {
        let cursor_line = self.grid.cursor.pos.row.0 as usize;
        self.damage_line(cursor_line);
    }

    /// Damage an entire line
    #[inline]
    pub fn damage_line(&mut self, line: usize) {
        self.damage.damage_line(line);
    }

    /// The cursor changed how it looks without moving: DECTCEM showed or hid
    /// it, or DECSCUSR, OSC 50 or the blinking mode changed its shape or
    /// blinking. A burst that does nothing else still has to wake the renderer
    /// of the terminal that sent it. `CursorBlinkingChange` only redraws the
    /// focused route and marks nothing to draw, and OSC 50 and DECTCEM sent no
    /// event at all, so an editor switching to a beam in a split pane, or a
    /// program hiding the cursor, left the old cursor on screen until output
    /// arrived. The cursor row is the one damaged: no cell on it changed.
    #[inline]
    fn damage_cursor_appearance(&mut self) {
        self.damage_cursor_line();
    }

    /// Show the cursor as `shape`, blinking or not, and damage it only when
    /// that is a change: repeating the current style is not news.
    fn show_cursor_style(&mut self, shape: CursorShape, blinking: bool) {
        if shape != self.cursor_shape || blinking != self.blinking_cursor {
            self.cursor_shape = shape;
            self.blinking_cursor = blinking;
            self.damage_cursor_appearance();
        }
    }

    /// Set the default cursor style from the configuration. The cursor on
    /// screen takes it only while it still follows the defaults: a style a
    /// program chose stays until the program selects the default again
    /// (`CSI 0 SP q`), which is then the new one.
    pub fn set_default_cursor_style(&mut self, shape: CursorShape, blinking: bool) {
        self.default_cursor_shape = shape;
        self.default_blinking_cursor = blinking;
        if self.cursor_is_default {
            self.show_cursor_style(shape, blinking);
        }
    }

    /// Let programs replace the clipboard with OSC 52, or stop them. Off until
    /// the host turns it on. Reading the clipboard is never offered.
    pub fn set_program_clipboard_write(&mut self, allowed: bool) {
        self.program_clipboard_write = allowed;
    }

    pub fn program_clipboard_write(&self) -> bool {
        self.program_clipboard_write
    }

    #[inline]
    pub fn damage_cursor(&mut self) {
        self.damage_cursor_line();

        // self.event_proxy.send_event(
        // RioEvent::TerminalDamaged {
        // route_id: self.route_id,
        // damage: TerminalDamage::CursorOnly(self.grid.cursor.pos.line, None),
        // },
        // self.window_id,
        // );
    }

    #[inline]
    pub fn damage_cursor_blink(&mut self) {
        // Only damage cursor for blink if cursor is visible and blinking is enabled
        let cursor_state = self.cursor();
        if cursor_state.is_visible() {
            // Use line-based damage for cursor blinking
            self.damage_cursor_line();

            // self.event_proxy.send_event(
            // RioEvent::TerminalDamaged {
            // route_id: self.route_id,
            // damage: TerminalDamage::CursorOnly,
            // },
            // self.window_id,
            // );
        }
    }

    /// Check if any rendering is actually needed
    #[inline]
    pub fn needs_render(&self) -> bool {
        // Always render if fully damaged
        if self.is_fully_damaged() {
            return true;
        }

        // Check if there's any partial damage
        if self.damage.lines.iter().any(|line| line.is_damaged()) {
            return true;
        }

        // No rendering needed if no damage
        false
    }

    #[inline]
    fn scroll_down_relative(&mut self, origin: Line, mut lines: usize) {
        debug!(
            "Scrolling down relative: origin={}, lines={}",
            origin, lines
        );

        lines = std::cmp::min(
            lines,
            (self.scroll_region.end - self.scroll_region.start).0 as usize,
        );
        lines = std::cmp::min(lines, (self.scroll_region.end - origin).0 as usize);

        let region = origin..self.scroll_region.end;

        // Scroll selection.
        self.selection = self
            .selection
            .take()
            .and_then(|s| s.rotate(&self.grid, &region, -(lines as i32)));

        // Scroll vi mode cursor.
        let line = &mut self.vi_mode_cursor.pos.row;
        if region.start <= *line && region.end > *line {
            *line = std::cmp::min(*line + lines, region.end - 1);
        }

        // Scroll between origin and bottom
        self.grid.sync_template_style();
        self.grid.scroll_down(&region, lines);
        // A reverse index inside a scroll region moves only the region's rows,
        // so only they are damaged; the full screen coalesces into full
        // damage, like `scroll_up_relative`. The grid marked the rows itself.
        if region.start.0 == 0 && region.end.0 as usize == self.grid.screen_lines() {
            self.mark_fully_damaged();
        } else {
            for line in region.start.0..region.end.0 {
                self.damage.damage_line(line as usize);
            }
        }
        // Partial-region scrolls move grid-plane images with their
        // content (kitty placements float and are not adjusted).
        self.shift_atlas_placements_in_region(&region, lines as i64);
        if !self.graphics.kitty_placements.is_empty() {
            self.graphics.kitty_graphics_dirty = true;
        }
    }

    #[inline]
    pub fn scroll_up_relative(&mut self, origin: Line, mut lines: usize) {
        lines = std::cmp::min(
            lines,
            (self.scroll_region.end - self.scroll_region.start).0 as usize,
        );

        let region = origin..self.scroll_region.end;

        // Scroll selection.
        if self.selection.is_some() {
            self.selection = self
                .selection
                .take()
                .and_then(|s| s.rotate(&self.grid, &region, lines as i32));
        }

        self.grid.sync_template_style();
        let pinned_offset = self.grid.display_offset();
        self.grid.scroll_up(&region, lines);

        // At the history cap a pinned viewport cannot absorb a new row;
        // the entire historical view slides and therefore needs a full
        // repaint, not only active scroll-region damage. The same holds when
        // the region ends above the bottom and a fixed row below it is on
        // screen: the offset grew, but the fixed rows kept their grid index,
        // so they moved down the viewport without changing, which the
        // region's damage does not cover.
        let offset = self.grid.display_offset();
        if region.start == 0
            && pinned_offset != 0
            && (offset != pinned_offset.saturating_add(lines)
                || region.end.0 as usize + offset < self.grid.screen_lines())
        {
            self.mark_fully_damaged();
        }

        // Scroll vi mode cursor.
        let viewport_top = Line(-(self.grid.display_offset() as i32));
        let top = if region.start == 0 {
            viewport_top
        } else {
            region.start
        };
        let line = &mut self.vi_mode_cursor.pos.row;
        if (top <= *line) && region.end > *line {
            *line = std::cmp::max(*line - lines, top);
        }
        // Mark the scroll region as damaged; a full-screen region
        // coalesces into full damage, like scroll_down_relative.
        if region.start.0 == 0 && region.end.0 as usize == self.grid.screen_lines() {
            self.mark_fully_damaged();
        } else {
            for line in region.start.0..region.end.0 {
                self.damage.damage_line(line as usize);
            }
        }
        self.expire_kitty_placements();
        // Grid-plane images follow their content through region
        // scrolls; kitty placements float and are not adjusted.
        if region.start.0 == 0 {
            if (region.end.0 as usize) < self.grid.screen_lines() {
                // History grew under the fixed bottom rows.
                self.shift_atlas_placements_below(region.end, lines as i64);
            }
            // In-region content keeps its absolute rows (they moved
            // into history), so nothing else to do.
        } else {
            self.shift_atlas_placements_in_region(&region, -(lines as i64));
        }
        self.expire_atlas_placements();
    }

    /// Placements whose rows all left the history expire, as in kitty. A named
    /// image stays stored for later placements; an anonymous one is freed with
    /// its last placement.
    fn expire_kitty_placements(&mut self) {
        if self.graphics.kitty_placements.is_empty() {
            return;
        }
        let base = self.grid.lines_evicted() as i64;
        let before = self.graphics.kitty_placements.len();
        self.graphics
            .kitty_placements
            .retain(|_, p| p.dest_row + p.rows as i64 > base);
        self.graphics.kitty_graphics_dirty = true;
        if self.graphics.kitty_placements.len() != before
            && self.graphics.drop_unplaced_anonymous_images()
        {
            self.send_graphics_updates();
        }
    }

    /// Drop sixel/iTerm2 placements whose rows all scrolled off the
    /// ring; the key recount frees images that lost their last
    /// placement (pixel store and GPU texture).
    fn expire_atlas_placements(&mut self) {
        if self.graphics.atlas_placements.is_empty() {
            return;
        }
        let base = self.grid.lines_evicted() as i64;
        let before = self.graphics.atlas_placements.len();
        self.graphics
            .atlas_placements
            .retain(|p| p.abs_row + p.rows as i64 > base);
        if self.graphics.atlas_placements.len() != before {
            self.graphics.recount_atlas_keys();
            self.graphics.kitty_graphics_dirty = true;
            self.send_graphics_updates();
        }
    }

    /// Clip sixel/iTerm2 placements against a cell-aligned hole in
    /// visible screen coordinates (DEC semantics: text and erasure
    /// remove exactly the covered image cells; the surviving pieces
    /// keep referencing the same texture with adjusted crops).
    pub fn clip_atlas_placements(
        &mut self,
        screen_row_start: i32,
        screen_row_end: i32,
        col_start: usize,
        col_end: usize,
    ) {
        if self.graphics.atlas_placements.is_empty() {
            return;
        }
        let base = self.grid.lines_evicted() as i64 + self.history_size() as i64;
        let hr0 = base + screen_row_start as i64;
        let hr1 = base + screen_row_end as i64;

        let old = std::mem::take(&mut self.graphics.atlas_placements);
        let mut next: Vec<crate::ansi::graphics::AtlasPlacement> =
            Vec::with_capacity(old.len());
        let mut changed = false;
        for placement in old {
            match placement.subtract_rect(hr0, hr1, col_start, col_end, &mut next) {
                None => next.push(placement),
                Some(()) => changed = true,
            }
        }
        self.graphics.atlas_placements = next;
        if changed {
            self.graphics.recount_atlas_keys();
            self.graphics.kitty_graphics_dirty = true;
            self.send_graphics_updates();
        }
    }

    /// Shift sixel/iTerm2 placements with a partial scroll region
    /// (DECSTBM): content inside the region moves by `delta` rows and
    /// clips at the region boundary, exactly like text; content
    /// outside is untouched. Full-screen scrolls never come here;
    /// absolute anchoring already handles them.
    fn shift_atlas_placements_in_region(
        &mut self,
        region: &std::ops::Range<Line>,
        delta: i64,
    ) {
        if self.graphics.atlas_placements.is_empty() {
            return;
        }
        let base = self.grid.lines_evicted() as i64 + self.history_size() as i64;
        let r0 = base + region.start.0 as i64;
        let r1 = base + region.end.0 as i64;

        let old = std::mem::take(&mut self.graphics.atlas_placements);
        let mut next: Vec<crate::ansi::graphics::AtlasPlacement> =
            Vec::with_capacity(old.len());
        let mut changed = false;
        for placement in old {
            let p_r0 = placement.abs_row;
            let p_r1 = placement.abs_row + placement.rows as i64;
            if p_r1 <= r0 || p_r0 >= r1 {
                next.push(placement);
                continue;
            }
            changed = true;
            // Pieces outside the region stay put.
            placement.subtract_rect(r0, r1, 0, usize::MAX, &mut next);
            // The piece inside shifts, then clips at the region bounds.
            let ir0 = p_r0.max(r0);
            let ir1 = p_r1.min(r1);
            let inside = placement.slice(
                ir0,
                ir1,
                placement.col,
                placement.col + placement.columns,
            );
            let shifted_r0 = (inside.abs_row + delta).max(r0);
            let shifted_r1 = (inside.abs_row + delta + inside.rows as i64).min(r1);
            if shifted_r1 > shifted_r0 {
                // Clip in the pre-shift frame, then translate.
                let mut clipped = inside.slice(
                    shifted_r0 - delta,
                    shifted_r1 - delta,
                    inside.col,
                    inside.col + inside.columns,
                );
                clipped.abs_row += delta;
                next.push(clipped);
            }
        }
        self.graphics.atlas_placements = next;
        if changed {
            self.graphics.recount_atlas_keys();
            self.graphics.kitty_graphics_dirty = true;
            self.send_graphics_updates();
        }
    }

    /// A top-anchored partial scroll region grows history while the
    /// rows below the region stay visually fixed, which advances
    /// their absolute coordinates. Shift placements on those rows
    /// (splitting any placement straddling the boundary) so they stay
    /// glued to their fixed content.
    fn shift_atlas_placements_below(&mut self, boundary: Line, delta: i64) {
        if self.graphics.atlas_placements.is_empty() {
            return;
        }
        // The boundary in the space placements were anchored in,
        // BEFORE this scroll grew history by `delta`.
        let base = self.grid.lines_evicted() as i64 + self.history_size() as i64 - delta;
        let b = base + boundary.0 as i64;

        let old = std::mem::take(&mut self.graphics.atlas_placements);
        let mut next: Vec<crate::ansi::graphics::AtlasPlacement> =
            Vec::with_capacity(old.len());
        let mut changed = false;
        for placement in old {
            let p_r0 = placement.abs_row;
            let p_r1 = placement.abs_row + placement.rows as i64;
            if p_r1 <= b {
                next.push(placement);
                continue;
            }
            changed = true;
            if p_r0 < b {
                next.push(placement.slice(
                    p_r0,
                    b,
                    placement.col,
                    placement.col + placement.columns,
                ));
            }
            let mut below = placement.slice(
                p_r0.max(b),
                p_r1,
                placement.col,
                placement.col + placement.columns,
            );
            below.abs_row += delta;
            next.push(below);
        }
        self.graphics.atlas_placements = next;
        if changed {
            self.graphics.recount_atlas_keys();
            self.graphics.kitty_graphics_dirty = true;
        }
    }

    #[inline(always)]
    pub fn write_at_cursor(&mut self, c: char) {
        let c = self.grid.cursor.charsets[self.active_charset].map(c);
        self.grid.sync_template_style();
        let template = self.cell_template();
        self.write_cell(c, template);
    }

    /// Write an already-charset-mapped `c` into the cursor cell, taking a
    /// prebuilt `template` (a `Square` carrying the cursor's style / extras /
    /// flags with a zero codepoint). Split out of `write_at_cursor` so a
    /// print run (`input_str`) hoists the charset map and template build out
    /// of its per-cell loop; the write is then a single packed store, and the
    /// cursor cell is resolved once (not twice) in the common narrow case.
    #[inline]
    fn write_cell(&mut self, c: char, template: crate::crosswords::square::Square) {
        use crate::crosswords::square::{Square, Wide};

        // DEC semantics: printing into a cell covered by a sixel or iTerm2
        // image clips exactly that cell out of the placement. One branch
        // when no images exist.
        if !self.graphics.atlas_placements.is_empty() {
            let pos = self.grid.cursor.pos;
            self.clip_atlas_placements(
                pos.row.0,
                pos.row.0 + 1,
                pos.col.0,
                pos.col.0 + 1,
            );
        }

        let has_extras = template.extras_id().is_some();
        self.cancel_native_repaint_candidate();
        let cursor_square = self.grid.cursor_square();

        // Fast path: overwriting a narrow cell. One resolve, one packed store.
        if !matches!(cursor_square.wide(), Wide::Wide | Wide::Spacer) {
            // ConPTY repaints reflowed physical rows with printed fill spaces.
            // Replacing the last erased cell of an existing soft wrap with a
            // visually identical space must not turn its continuation into a
            // hard line. An actual erase or nonblank overwrite still resets it.
            let preserve_native_wrap =
                self.native_repaint.preserves_blank_wrap(*cursor_square, c);
            *cursor_square = Square::from_template(template, c);
            if preserve_native_wrap {
                cursor_square.set_wrapline(true);
            }
            if has_extras {
                let row = self.grid.cursor.pos.row;
                self.grid[row].has_extras = true;
            }
            return;
        }

        // Slow path: overwriting a wide char / spacer needs neighbour cleanup.
        let wide = matches!(cursor_square.wide(), Wide::Wide);
        let point = self.grid.cursor.pos;
        if wide && point.col < self.grid.last_column() {
            self.grid[point.row][point.col + 1].set_wide(Wide::Narrow);
        } else if !wide && point.col > 0 {
            self.grid[point.row][point.col - 1].clear();
        }
        // Remove leading spacers.
        if point.col <= 1 && point.row != self.grid.topmost_line() {
            let column = self.grid.last_column();
            let prev = &mut self.grid[point.row - 1i32][column];
            if matches!(prev.wide(), Wide::LeadingSpacer) {
                prev.set_wide(Wide::Narrow);
            }
        }

        *self.grid.cursor_cell() = Square::from_template(template, c);
        if has_extras {
            let row = self.grid.cursor.pos.row;
            self.grid[row].has_extras = true;
        }
    }

    #[inline]
    fn cancel_native_repaint_candidate(&mut self) {
        if matches!(
            self.native_repaint,
            NativeRepaint::AwaitingHide | NativeRepaint::AwaitingHome
        ) {
            // Ordinary output before a repaint preamble ends the candidate.
            self.native_repaint = NativeRepaint::Idle;
        }
    }

    /// Write one non-zero-width codepoint at the cursor with scalar wrap,
    /// placeholder and wide-pair handling; fallback for the run writers.
    fn write_codepoint_cell(&mut self, cp: u32, c: char, width: u8) {
        if self.grid.cursor.should_wrap {
            self.wrapline();
        }
        self.prepare_text_destination_row();

        let columns = self.grid.columns();

        // Kitty placeholder bookkeeping: cp can't be ASCII here (parser
        // routes ASCII through `input_str`) but the placeholder lives at
        // U+10EEEE, so the check is still needed.
        if cp == crate::ansi::kitty_virtual::PLACEHOLDER as u32 {
            let row = self.grid.cursor.pos.row;
            self.grid[row].kitty_virtual_placeholder = true;
        }

        // A one-column grid can never hold a wide pair, and the wrap-for-room
        // branch below cannot create room on it: wrapping lands back on
        // column 0, which is still the last column. Drop the glyph and leave
        // a blank narrow cell, as ghostty does for the same degenerate size
        // (`Terminal.zig`, the else branch of the `width == 2` arm), rather
        // than running the Spacer off the end of the row. Embedders are
        // entitled to such a grid: drag-resize and tiling layouts produce
        // them transiently.
        let (c, width) = if width == 2 && columns < 2 {
            (' ', 1)
        } else {
            (c, width)
        };

        if width == 2 {
            if self.grid.cursor.pos.col + 1 >= columns {
                if self.mode.contains(Mode::LINE_WRAP) {
                    self.write_at_cursor(' ');
                    self.grid
                        .cursor_cell()
                        .set_wide(crate::crosswords::square::Wide::LeadingSpacer);
                    self.wrapline();
                } else {
                    self.grid.cursor.should_wrap = true;
                    return;
                }
            }

            self.write_at_cursor(c);
            self.grid
                .cursor_cell()
                .set_wide(crate::crosswords::square::Wide::Wide);
            self.grid.cursor.pos.col += 1;
            self.write_at_cursor(' ');
            self.grid
                .cursor_cell()
                .set_wide(crate::crosswords::square::Wide::Spacer);
        } else {
            self.write_at_cursor(c);
        }

        let cursor_line = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(cursor_line);

        if self.grid.cursor.pos.col + 1 < columns {
            self.grid.cursor.pos.col += 1;
        } else {
            self.grid.cursor.should_wrap = true;
        }
    }

    /// Bulk-write a run of width-1 codepoints, mirroring the ASCII bulk
    /// path in `input_ascii_str`: one destination scan, packed stores,
    /// cursor and damage updated per row chunk instead of per codepoint.
    fn write_narrow_run(
        &mut self,
        template: crate::crosswords::square::Square,
        template_has_extras: bool,
        cps: &[u32],
    ) {
        let mut idx = 0;
        while idx < cps.len() {
            if self.grid.cursor.should_wrap {
                self.wrapline();
            }
            self.prepare_text_destination_row();

            let columns = self.grid.columns();
            let cursor_col = self.grid.cursor.pos.col.0;
            let remaining = columns.saturating_sub(cursor_col);
            if remaining == 0 {
                for &cp in &cps[idx..] {
                    let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                    self.write_codepoint_cell(cp, c, 1);
                }
                return;
            }

            let take = (cps.len() - idx).min(remaining);
            let mut wrote_bulk = false;
            {
                let line = self.grid.cursor.pos.row;
                let row = &mut self.grid[line];
                let cells = &mut row[Column(cursor_col)..Column(cursor_col + take)];
                let needs_cleanup = cells
                    .iter()
                    .fold(false, |acc, c| acc | c.needs_wide_cleanup());
                if !needs_cleanup {
                    let preserve_native_wrap = cursor_col + take == columns
                        && cells.last().is_some_and(|cell| {
                            self.native_repaint.preserves_blank_wrap(
                                *cell,
                                char::from_u32(cps[idx + take - 1]).unwrap_or('\u{FFFD}'),
                            )
                        });
                    for (cell, &cp) in cells.iter_mut().zip(&cps[idx..idx + take]) {
                        let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                        *cell =
                            crate::crosswords::square::Square::from_template(template, c);
                    }
                    if preserve_native_wrap {
                        if let Some(cell) = cells.last_mut() {
                            cell.set_wrapline(true);
                        }
                    }
                    if template_has_extras {
                        row.has_extras = true;
                    }
                    wrote_bulk = true;
                }
            }

            if wrote_bulk {
                let end = cursor_col + take;
                if end < columns {
                    self.grid.cursor.pos.col = Column(end);
                } else {
                    self.grid.cursor.pos.col = Column(columns - 1);
                    self.grid.cursor.should_wrap = true;
                }
                let row = self.grid.cursor.pos.row;
                self.damage.damage_line(row.0 as usize);
            } else {
                for &cp in &cps[idx..idx + take] {
                    let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                    self.write_codepoint_cell(cp, c, 1);
                }
            }
            idx += take;
        }
    }

    /// Bulk-write a run of width-2 codepoints as (wide, spacer) cell pairs.
    /// Pairs never split across rows; the end-of-row leading-spacer case
    /// defers to the scalar writer.
    fn write_wide_run(
        &mut self,
        template: crate::crosswords::square::Square,
        template_has_extras: bool,
        cps: &[u32],
    ) {
        use crate::crosswords::square::{Square, Wide};

        let mut spacer = Square::from_template(template, ' ');
        spacer.set_wide(Wide::Spacer);

        let mut idx = 0;
        while idx < cps.len() {
            if self.grid.cursor.should_wrap {
                self.wrapline();
            }
            self.prepare_text_destination_row();

            let columns = self.grid.columns();
            let cursor_col = self.grid.cursor.pos.col.0;
            let remaining = columns.saturating_sub(cursor_col);
            if remaining < 2 {
                let cp = cps[idx];
                let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                self.write_codepoint_cell(cp, c, 2);
                idx += 1;
                continue;
            }

            let take = (cps.len() - idx).min(remaining / 2);
            let mut wrote_bulk = false;
            {
                let line = self.grid.cursor.pos.row;
                let row = &mut self.grid[line];
                let cells = &mut row[Column(cursor_col)..Column(cursor_col + take * 2)];
                let needs_cleanup = cells
                    .iter()
                    .fold(false, |acc, c| acc | c.needs_wide_cleanup());
                if !needs_cleanup {
                    for (pair, &cp) in
                        cells.chunks_exact_mut(2).zip(&cps[idx..idx + take])
                    {
                        let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                        let mut wide = Square::from_template(template, c);
                        wide.set_wide(Wide::Wide);
                        pair[0] = wide;
                        pair[1] = spacer;
                    }
                    if template_has_extras {
                        row.has_extras = true;
                    }
                    wrote_bulk = true;
                }
            }

            if wrote_bulk {
                let end = cursor_col + take * 2;
                if end < columns {
                    self.grid.cursor.pos.col = Column(end);
                } else {
                    self.grid.cursor.pos.col = Column(columns - 1);
                    self.grid.cursor.should_wrap = true;
                }
                let row = self.grid.cursor.pos.row;
                self.damage.damage_line(row.0 as usize);
                idx += take;
            } else {
                for &cp in &cps[idx..idx + take] {
                    let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                    self.write_codepoint_cell(cp, c, 2);
                }
                idx += take;
            }
        }
    }

    /// Build the cursor's current style/extras/flags into a zero-codepoint
    /// `Square` template for `write_cell`.
    #[inline]
    fn cell_template(&self) -> crate::crosswords::square::Square {
        let mut t = crate::crosswords::square::Square::default();
        t.set_style_id(self.grid.cursor.template.style_id());
        t.set_extras_id(self.grid.cursor.template.extras_id());
        t.set_cell_flags(self.grid.cursor.template.cell_flags());
        t
    }

    /// Read the hyperlink (if any) for the cell at `(line, col)`.
    /// Looks up the cell's `extras_id` in the per-grid extras table.
    /// Used by hint matching (`find_hyperlink_matches`) to locate
    /// clickable OSC 8 link spans on screen.
    #[inline]
    pub fn cell_hyperlink(&self, line: Line, col: Column) -> Option<Hyperlink> {
        let cell = &self.grid[line][col];
        if !cell.has_hyperlink() {
            return None;
        }
        let extras_id = cell.extras_id()?;
        self.grid
            .extras_table
            .get(extras_id)
            .and_then(|e| e.hyperlink.clone())
    }

    /// Read the cell's `extras_id` if it carries a hyperlink. Cheaper
    /// than `cell_hyperlink` for span scans because it returns just the
    /// 16-bit id; matching consecutive cells is then a u16 compare.
    #[inline]
    pub fn cell_hyperlink_id(&self, line: Line, col: Column) -> Option<u16> {
        let cell = &self.grid[line][col];
        if !cell.has_hyperlink() {
            return None;
        }
        cell.extras_id()
    }

    #[inline]
    pub fn visible_rows(&self) -> Vec<Row<Square>> {
        let mut buf = Vec::with_capacity(self.grid.screen_lines());
        self.fill_visible_rows(&mut buf);
        buf
    }

    pub fn snapshot_visible(
        &mut self,
        damage: &crate::event::TerminalDamage,
        cols: usize,
        dst: &mut Vec<Row<Square>>,
        style_table: &mut Vec<crate::crosswords::style::Style>,
        extras: &mut rustc_hash::FxHashMap<u16, crate::crosswords::square::Extras>,
    ) {
        use crate::event::TerminalDamage;
        let (start, end) = self.visible_line_bounds();
        let count = (end - start) as usize;

        let _ = cols;
        let needs_full = matches!(damage, TerminalDamage::Full) || dst.len() != count;

        // Cursor-only and UI-only frames normally reuse the resident row and
        // style snapshots verbatim. Check the grid's dirty bits before
        // copying the style table: cursor blink, shortcut and overlay frames
        // are extremely common, while a newly interned style cannot affect a
        // visible row until that row is dirtied as well.
        if !needs_full
            && matches!(damage, TerminalDamage::Noop | TerminalDamage::CursorOnly)
            && !(0..count as i32).any(|y| self.grid[Line(start + y)].dirty)
        {
            return;
        }

        style_table.clear();
        style_table.extend_from_slice(self.grid.style_set.styles());

        if needs_full {
            dst.clear();
            dst.reserve(count);
            extras.clear();
            for row_idx in start..end {
                let src = &self.grid[Line(row_idx)];
                let mut copied = src.clone();
                copied.dirty = true;
                dst.push(copied);
                self.refresh_row_extras(src, extras);
            }
            for row_idx in start..end {
                self.grid[Line(row_idx)].dirty = false;
            }
            return;
        }

        #[allow(clippy::needless_range_loop)]
        for y in 0..count {
            let row_idx = start + y as i32;
            if !self.grid[Line(row_idx)].dirty {
                continue;
            }
            let src = &self.grid[Line(row_idx)];
            dst[y].copy_from(src);
            dst[y].dirty = true;
            self.refresh_row_extras(src, extras);
        }
        for row_idx in start..end {
            self.grid[Line(row_idx)].dirty = false;
        }
    }

    /// Insert (overwriting) every extras id referenced by `row`'s
    /// cells into `extras`. Overwrite semantics are deliberate — when
    /// extras data is mutated in place on the live grid (e.g., a
    /// zerowidth combining codepoint appended to an existing cell),
    /// the cell's row is marked dirty by the surrounding `IndexMut`
    /// write, so any other rows referencing the same id pick up the
    /// fresh data on this row's refresh.
    fn refresh_row_extras(
        &self,
        row: &Row<Square>,
        extras: &mut rustc_hash::FxHashMap<u16, crate::crosswords::square::Extras>,
    ) {
        if !row.has_extras {
            return;
        }
        for sq in &row.inner {
            // Bg-only cells reuse the extras_id bits for the bg color;
            // reading them would insert junk map entries.
            if sq.is_bg_only() {
                continue;
            }
            if let Some(id) = sq.extras_id() {
                if let Some(live) = self.grid.extras_table.get(id) {
                    extras.insert(id, live.clone());
                }
            }
        }
    }

    /// Half-open grid line range currently on screen, as `(start, end)`.
    ///
    /// This is the full screen height offset by the scrollback position, and
    /// deliberately has nothing to do with `scroll_region`: DECSTBM bounds
    /// where scrolling happens, not what is displayed. Both were once read
    /// from `scroll_region`, so an app that narrowed it (vim, less, htop,
    /// tmux, man) lost rows off the snapshot.
    #[inline]
    fn visible_line_bounds(&self) -> (i32, i32) {
        let scroll = self.display_offset() as i32;
        (-scroll, self.grid.screen_lines() as i32 - scroll)
    }

    /// Copy the visible viewport into `dst` in place. Reuses both the
    /// outer `Vec`'s capacity and each inner `Row`'s `Vec<Square>`
    /// allocation (via [`Row::copy_from`]) so the renderer's frame
    /// buffer doesn't reallocate every frame at steady state.
    #[inline]
    pub fn fill_visible_rows(&self, dst: &mut Vec<Row<Square>>) {
        let (start, end) = self.visible_line_bounds();
        let count = (end - start) as usize;

        // Copy each visible row into the matching slot. Excess slots
        // get truncated; missing ones get pushed (with a fresh `Row`
        // each — first-frame allocation only).
        for (i, row_idx) in (start..end).enumerate() {
            let src = &self.grid[Line(row_idx)];
            if let Some(dst_row) = dst.get_mut(i) {
                dst_row.copy_from(src);
            } else {
                dst.push(src.clone());
            }
        }
        if dst.len() > count {
            dst.truncate(count);
        }
    }

    /// Get terminal dimensions
    #[inline]
    pub fn columns(&self) -> usize {
        self.grid.columns()
    }

    /// Get terminal screen lines
    #[inline]
    pub fn screen_lines(&self) -> usize {
        self.grid.screen_lines()
    }

    fn deccolm(&mut self)
    where
        U: EventListener,
    {
        // Setting 132 column font makes no sense, but run the other side effects.
        // Clear scrolling region.
        self.set_scrolling_region(1, None);

        // Clear grid.
        self.grid.sync_template_style();
        self.grid.reset_region(..);
        self.mark_fully_damaged();
    }

    /// Answer DECRQCRA (`CSI Pi ; Pg ; Pt ; Pl ; Pb ; Pr * y`) and honour
    /// XTCHECKSUM (`CSI Ps # y`), starting from `default_flags`.
    ///
    /// Programs can checksum the screen one cell at a time, which reads back
    /// text they did not write, so the terminal ignores both until the host calls
    /// this. It exists for conformance suites; an application should not enable
    /// it for the programs a user runs.
    pub fn enable_checksum_reports(
        &mut self,
        default_flags: crate::ansi::checksum::ChecksumFlags,
    ) {
        self.checksum_reports = true;
        self.checksum_default = default_flags;
        self.checksum_flags = default_flags;
    }

    /// The checksum of a rectangle of the active screen. Coordinates are
    /// 1-based and zero means omitted. In origin mode they are relative to the
    /// top margin. They are clamped to the screen, and an empty rectangle sums
    /// to zero.
    fn rectangle_checksum(&self, top: u16, left: u16, bottom: u16, right: u16) -> u16 {
        use crate::ansi::checksum::Checksum;
        use crate::crosswords::style::StyleFlags;

        let rows = self.grid.screen_lines();
        let columns = self.grid.columns();
        if rows == 0 || columns == 0 {
            return 0;
        }

        let top_margin = if self.mode.contains(Mode::ORIGIN) {
            self.scroll_region.start.0.max(0) as usize
        } else {
            0
        };
        let limit = |value: u16, default: usize, margin: usize, max: usize| {
            let value = if value == 0 {
                default
            } else {
                usize::from(value)
            };
            value.saturating_add(margin).clamp(1, max)
        };
        let top = limit(top, 1, top_margin, rows);
        let left = limit(left, 1, 0, columns);
        let bottom = limit(bottom, rows, top_margin, rows);
        let right = limit(right, columns, 0, columns);
        if top > bottom || left > right {
            return 0;
        }

        let mut sum = Checksum::new(self.checksum_flags);
        for line in top - 1..bottom {
            let row = &self.grid[Line(line as i32)];
            for column in left - 1..right {
                let square = &row[Column(column)];
                // A cell that only carries a background keeps colour bits where
                // the character would be, and has never held text.
                if square.content_tag() != ContentTag::Codepoint {
                    sum.add('\0', false, StyleFlags::empty());
                    continue;
                }
                sum.add(
                    square.c(),
                    square.wide() == Wide::Spacer,
                    self.grid.style_of(square).flags,
                );
            }
        }
        sum.finish()
    }

    /// The active xterm `modifyOtherKeys` level, or `None` when disabled.
    ///
    /// Set by `CSI > 4 ; n m`. An embedder that encodes key events needs this
    /// to know whether the application wants keys like ctrl+enter reported as
    /// `CSI 27 ; …` rather than as their legacy control bytes.
    #[inline]
    pub fn modify_other_keys(&self) -> Option<u8> {
        (self.modify_other_keys > 0).then_some(self.modify_other_keys)
    }

    /// The kitty keyboard protocol flags currently in effect, i.e. the top of
    /// the mode stack. This is the same value the terminal reports back to the
    /// application, so an embedder encoding key events itself does not have to
    /// rebuild the flag byte out of [`Mode`] bits and keep that bit order in
    /// sync by hand.
    #[inline]
    pub fn keyboard_mode(&self) -> KeyboardModes {
        KeyboardModes::from_bits_truncate(
            self.keyboard_mode_stack[self.keyboard_mode_idx],
        )
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    #[inline]
    pub fn cursor(&self) -> CursorState {
        let mut content = self.cursor_shape;
        let vi_mode = self.mode.contains(Mode::VI);
        let scroll = self.display_offset() as i32;
        let mut pos = if vi_mode {
            let mut vi_cursor_pos = self.vi_mode_cursor.pos;
            if scroll > 0 {
                vi_cursor_pos.row += scroll;
            }
            vi_cursor_pos
        } else {
            if scroll != 0 {
                content = CursorShape::Hidden;
            }
            self.grid.cursor.pos
        };
        if matches!(self.grid[pos].wide(), Wide::Spacer) {
            pos.col -= 1;
        }

        // If the cursor is hidden then set content as hidden
        if !vi_mode && !self.mode.contains(Mode::SHOW_CURSOR) {
            content = CursorShape::Hidden;
        }

        CursorState { pos, content }
    }

    /// Presentation cursor; the native `cursor()` and grid coordinates stay unchanged.
    pub fn viewport_cursor(&self) -> CursorState {
        let mut cursor = self.cursor();
        if self.active_prompt_follow {
            cursor.pos.row += self.display_offset();
            cursor.content = if self.mode.contains(Mode::SHOW_CURSOR) {
                self.cursor_shape
            } else {
                CursorShape::Hidden
            };
        }
        cursor
    }

    /// Switch between the primary and alternate screens the way DECSET 1049
    /// does: the alternate screen starts blank at the current cursor and the
    /// primary screen's saved cursor is replaced.
    pub fn swap_alt(&mut self) {
        self.switch_screen(ScreenSwitch::Fresh);
    }

    /// Blank the alternate screen and drop what it stashed. It must be the
    /// inactive screen, so call it while the primary screen is showing.
    fn discard_alternate_screen_contents(&mut self) {
        self.inactive_grid.sync_template_style();
        self.inactive_grid.reset_region(..);

        // The alt screen starts blank: sixel/iTerm2 placements
        // stashed from a previous alt session die with its
        // contents (DEC grid-plane semantics; kitty state
        // intentionally persists per screen).
        let stale = &mut self.graphics.kitty_inactive_screen;
        if !stale.atlas_placements.is_empty() {
            let keys: Vec<u64> = stale.atlas_key_refs.keys().copied().collect();
            {
                let mut removals = self.graphics.texture_operations.lock();
                removals.extend(keys.iter().copied());
            }
            stale.atlas_placements.clear();
            stale.atlas_key_refs.clear();
            self.graphics.untrack_atlas_keys(&keys);
            self.send_graphics_updates();
        }
    }

    fn switch_screen(&mut self, kind: ScreenSwitch) {
        self.touch_display();
        self.invalidate_command_actions();
        self.suspend_active_prompt_follow();
        self.shell_clear_deadline = None;
        self.shell_clear_rehome_deadline = None;
        if !self.mode.contains(Mode::ALT_SCREEN) {
            // Set alt screen cursor to the current primary screen cursor.
            self.inactive_grid.cursor = self.grid.cursor.clone();

            if kind == ScreenSwitch::Fresh {
                // Drop information about the primary screens saved cursor.
                self.grid.saved_cursor = self.grid.cursor.clone();
                // Origin mode is saved with it, so leaving puts it back: an
                // alternate-screen program's DECOM does not outlive the program.
                self.grid.saved_origin = self.mode.contains(Mode::ORIGIN);

                self.discard_alternate_screen_contents();
            }
        } else if kind == ScreenSwitch::Keep {
            // The legacy modes share one cursor between the screens, so leaving
            // takes it back to the primary screen. Mode 1049 instead returns to
            // the position the primary screen already holds.
            self.inactive_grid.cursor = self.grid.cursor.clone();
        }

        mem::swap(
            &mut self.keyboard_mode_stack,
            &mut self.inactive_keyboard_mode_stack,
        );
        mem::swap(
            &mut self.keyboard_mode_idx,
            &mut self.inactive_keyboard_mode_idx,
        );
        // Each screen has its own kitty keyboard stack, and `mode` mirrors the
        // active screen's top entry, which key encoding reads. Follow the swap,
        // or keys keep the other screen's encoding until the next push or pop.
        // Adapted from raphamorim/rio 1653514 (MIT).
        let active_flags = self.keyboard_mode_stack[self.keyboard_mode_idx];
        self.mode &= !Mode::KITTY_KEYBOARD_PROTOCOL;
        self.mode |= Mode::from(KeyboardModes::from_bits_truncate(active_flags));

        mem::swap(&mut self.grid, &mut self.inactive_grid);
        self.mode ^= Mode::ALT_SCREEN;
        if kind == ScreenSwitch::Fresh && !self.mode.contains(Mode::ALT_SCREEN) {
            // Mode 1049 returns to the cursor the primary screen held on entry;
            // its origin mode comes back with it.
            self.mode.set(Mode::ORIGIN, self.grid.saved_origin);
        }
        self.selection = None;

        // Swap kitty graphics state per screen so each screen owns its
        // own image cache, placements, number map, and virtual placements.
        // (Marks the overlay layer dirty as a side effect so the renderer
        // rebuilds against the new active screen.)
        if self.graphics.swap_kitty_screen_state() {
            // The other screen overwrote or freed the textures this screen's
            // placements draw from; the pixels are queued again.
            self.send_graphics_updates();
        }
        self.mark_fully_damaged();
    }

    #[inline]
    pub fn mark_line_damaged(&mut self, line: Line) {
        let line_idx = line.0 as usize;
        self.damage.damage_line(line_idx);
    }

    pub fn selection_to_string(&self) -> Option<String> {
        let selection_range = self.selection.as_ref().and_then(|s| s.to_range(self))?;
        let SelectionRange { start, end, .. } = selection_range;

        let mut res = String::new();

        match self.selection.as_ref() {
            Some(Selection {
                ty: SelectionType::Block,
                ..
            }) => {
                for line in (start.row.0..end.row.0).map(Line::from) {
                    res +=
                        &self.line_to_string(line, start.col..end.col, start.col.0 != 0);
                    res += "\n";
                }

                res += &self.line_to_string(end.row, start.col..end.col, true);
            }
            Some(Selection {
                ty: SelectionType::Lines,
                ..
            }) => {
                res = self.bounds_to_string(start, end) + "\n";
            }
            _ => {
                res = self.bounds_to_string(start, end);
            }
        }

        Some(res)
    }

    /// Serialize the active selection only when its maximum copied text fits.
    ///
    /// The preflight walks cell text, including combining marks, before
    /// allocating the result. The final length check protects this contract if
    /// selection serialization later gains another output source.
    pub fn selection_to_string_bounded(
        &self,
        max_bytes: usize,
    ) -> Result<Option<String>, SelectionTextError> {
        let Some(selection_range) =
            self.selection.as_ref().and_then(|s| s.to_range(self))
        else {
            return Ok(None);
        };
        if !self.selection_text_fits(selection_range, max_bytes) {
            return Err(SelectionTextError::CapacityExceeded);
        }
        let text = self.selection_to_string();
        if text.as_ref().is_some_and(|text| text.len() > max_bytes) {
            return Err(SelectionTextError::CapacityExceeded);
        }
        Ok(text)
    }

    fn selection_text_fits(&self, range: SelectionRange, max_bytes: usize) -> bool {
        let block = range.is_block;
        let last_col = self.grid.last_column();
        let mut bytes = 0usize;

        for line in (range.start.row.0..=range.end.row.0).map(Line::from) {
            let start_col = if block || line == range.start.row {
                range.start.col
            } else {
                Column(0)
            };
            let end_col = if block || line == range.end.row {
                range.end.col
            } else {
                last_col
            };
            let grid_line = &self.grid[line];
            let line_length = std::cmp::min(grid_line.line_length(), end_col + 1);
            let mut first_col = start_col;
            if first_col < self.grid.columns()
                && matches!(grid_line[first_col].wide(), Wide::Spacer)
            {
                first_col -= 1;
            }

            for column in (first_col.0..line_length.0).map(Column::from) {
                for character in self.grid.cell_text(Pos {
                    row: line,
                    col: column,
                }) {
                    bytes = bytes.saturating_add(character.len_utf8());
                    if bytes > max_bytes {
                        return false;
                    }
                }
            }

            // The wide character a leading spacer stands in for sits at the start
            // of the next row.
            if line_length == self.grid.columns()
                && line_length.0 >= 2
                && matches!(grid_line[line_length - 1].wide(), Wide::LeadingSpacer)
                && line < self.grid.bottommost_line()
            {
                for character in self.grid.cell_text(Pos {
                    row: line + 1i32,
                    col: Column(0),
                }) {
                    bytes = bytes.saturating_add(character.len_utf8());
                    if bytes > max_bytes {
                        return false;
                    }
                }
            }

            if line != range.end.row {
                bytes = bytes.saturating_add(1);
                if bytes > max_bytes {
                    return false;
                }
            }
        }

        true
    }
    /// Read a bounded range without temporarily replacing the user's selection.
    pub fn bounds_to_string_bounded(
        &self,
        start: Pos,
        end: Pos,
        max_bytes: usize,
    ) -> Result<String, SelectionTextError> {
        if start > end
            || start.row < self.grid.topmost_line()
            || end.row > self.grid.bottommost_line()
            || start.col >= self.grid.columns()
            || end.col >= self.grid.columns()
            || !self.selection_text_fits(
                SelectionRange {
                    start,
                    end,
                    is_block: false,
                },
                max_bytes,
            )
        {
            return Err(SelectionTextError::CapacityExceeded);
        }
        let text = self.bounds_to_string(start, end);
        if text.len() > max_bytes {
            return Err(SelectionTextError::CapacityExceeded);
        }
        Ok(text)
    }

    pub fn bounds_to_string(&self, start: Pos, end: Pos) -> String {
        self.bounds_to_string_impl(start, end, false)
    }

    /// Presentation-only text with tab cells expanded from the actual grid.
    /// Copying keeps its original tab semantics; this never changes selection.
    pub fn bounds_to_display_string_bounded(
        &self,
        start: Pos,
        end: Pos,
        max_bytes: usize,
    ) -> Result<String, SelectionTextError> {
        // Validate before indexing, including pathological public range input.
        if start > end
            || start.row < self.grid.topmost_line()
            || end.row > self.grid.bottommost_line()
            || start.col >= self.grid.columns()
            || end.col >= self.grid.columns()
        {
            return Err(SelectionTextError::CapacityExceeded);
        }
        let rows = (end.row.0 as i64 - start.row.0 as i64 + 1) as usize;
        if rows
            .checked_mul(self.columns())
            .is_none_or(|cells| cells > max_bytes)
        {
            return Err(SelectionTextError::CapacityExceeded);
        }
        fn append(
            text: &mut String,
            c: char,
            limit: usize,
        ) -> Result<(), SelectionTextError> {
            if c.len_utf8() > limit.saturating_sub(text.len()) {
                return Err(SelectionTextError::CapacityExceeded);
            }
            text.push(c);
            Ok(())
        }
        // One presentation serialization; do not allocate and discard the
        // ordinary clipboard representation first. Clipboard behavior is unchanged.
        let mut text = String::new();
        let mut spaces = 0usize;
        let mut newlines = 0usize;
        let last_col = self.grid.last_column();
        for r in start.row.0..=end.row.0 {
            let line = Line(r);
            let mut first_col = if line == start.row {
                start.col
            } else {
                Column(0)
            };
            let end_col = if line == end.row { end.col } else { last_col };
            if matches!(self.grid[line][first_col].wide(), Wide::Spacer) && first_col > 0
            {
                first_col -= 1;
            }
            // Inspect the selected physical span, not only nonblank occupancy.
            // In particular, all-blank soft-wrap segments still carry column
            // offsets. Buffer their spaces until actual content follows.
            for c in first_col.0..=end_col.0 {
                let pos = Pos::new(line, Column(c));
                let square = &self.grid[line][Column(c)];
                if matches!(square.wide(), Wide::Spacer | Wide::LeadingSpacer) {
                    continue;
                }
                // Compact backgrounds reuse extras-id bits for RGB channels;
                // those bits cannot turn a blank into text or combining marks.
                if square.is_bg_only()
                    || square.extras_id().is_none()
                        && matches!(square.c(), '\0' | ' ' | '\t')
                {
                    spaces += 1;
                    continue;
                }
                if newlines.saturating_add(spaces) > max_bytes.saturating_sub(text.len())
                {
                    return Err(SelectionTextError::CapacityExceeded);
                }
                for _ in 0..newlines {
                    text.push('\n');
                }
                newlines = 0;
                for _ in 0..spaces {
                    text.push(' ');
                }
                spaces = 0;
                for character in self.grid.cell_text(pos) {
                    // A tab is one occupied grid position plus its actual blank
                    // cells, not a guessed fixed-size substitution.
                    append(
                        &mut text,
                        if character == '\t' { ' ' } else { character },
                        max_bytes,
                    )?;
                }
            }
            if end_col >= last_col && !self.grid[line][last_col].wrapline() {
                spaces = 0;
                if line != end.row {
                    newlines += 1;
                }
            }
        }
        // Only trailing padding is discarded. Never synthesize joins at a hard
        // line boundary or alter terminal flags to obtain a successful table.
        Ok(text)
    }
    fn bounds_to_string_impl(&self, start: Pos, end: Pos, expand_tabs: bool) -> String {
        let mut text = String::new();
        let mut blank_rows: usize = 0;
        let mut blank_cells: usize = 0;
        let last_col = self.grid.last_column();

        for line in (start.row.0..=end.row.0).map(Line::from) {
            let start_col = if line == start.row {
                start.col
            } else {
                Column(0)
            };
            let end_col = if line == end.row { end.col } else { last_col };

            // Carry buffered blank cells across wrap continuations only.
            // Without this, `aaa \n aaa"` (where row N wraps into N+1) would
            // collapse the cross-row gap from two spaces to one.
            let is_wrap_continuation =
                line.0 > start.row.0 && self.grid[line - 1i32][last_col].wrapline();
            if !is_wrap_continuation {
                blank_cells = 0;
            }

            let mut row_text = String::new();
            let had_content = self.append_cells(
                &mut row_text,
                line,
                start_col..end_col,
                line == end.row,
                &mut blank_cells,
                expand_tabs,
            );

            if !had_content {
                // A blank soft-wrap fragment is still part of the current
                // logical line (for example a long inter-column gap). Only a
                // hard break contributes a newline; keep its cells buffered.
                if !self.grid[line][last_col].wrapline() {
                    blank_rows += 1;
                }
                continue;
            }

            for _ in 0..blank_rows {
                text.push('\n');
            }
            blank_rows = 0;

            text.push_str(&row_text);

            let cur_wraps = self.grid[line][last_col].wrapline();
            if end_col >= last_col && !cur_wraps {
                text.push('\n');
                blank_cells = 0;
            }
        }

        text.strip_suffix('\n').map(str::to_owned).unwrap_or(text)
    }

    /// Convert a single line in the grid to a String. Used by Block selection;
    /// trailing blank cells are dropped. No trailing newline is appended —
    /// the caller controls row separation.
    fn line_to_string(
        &self,
        line: Line,
        cols: Range<Column>,
        include_wrapped_wide: bool,
    ) -> String {
        let mut text = String::new();
        let mut blank_cells = 0;
        self.append_cells(
            &mut text,
            line,
            cols,
            include_wrapped_wide,
            &mut blank_cells,
            false,
        );
        text
    }

    /// Append cells from a single line to `text`, buffering blank cells
    /// (`\0` and trailing spaces) so that:
    /// - `\0` cells inside a run of content become real spaces
    /// - trailing blanks at end of the run are dropped (caller decides
    ///   whether to flush them via the `blank_cells` accumulator)
    ///
    /// Returns true if the line emitted any non-blank content.
    fn append_cells(
        &self,
        text: &mut String,
        line: Line,
        mut cols: Range<Column>,
        include_wrapped_wide: bool,
        blank_cells: &mut usize,
        expand_tabs: bool,
    ) -> bool {
        let mut had_content = false;
        let grid_line = &self.grid[line];
        let line_length = std::cmp::min(grid_line.line_length(), cols.end + 1);

        // Include wide char when trailing spacer is selected.
        if cols.start < self.grid.columns()
            && matches!(grid_line[cols.start].wide(), Wide::Spacer)
        {
            cols.start -= 1;
        }

        let mut tab_mode = false;
        for column in (cols.start.0..line_length.0).map(Column::from) {
            let cell = &grid_line[column];

            // Skip over cells until next tab-stop once a tab was found.
            if tab_mode {
                if self.tabs[column] || cell.c() != '\0' {
                    tab_mode = false;
                } else {
                    continue;
                }
            }

            if cell.c() == '\t' && !expand_tabs {
                tab_mode = true;
            }

            if matches!(cell.wide(), Wide::Spacer | Wide::LeadingSpacer) {
                continue;
            }

            let c = cell.c();
            let extras_id = cell.extras_id().filter(|_| !cell.is_bg_only());
            let has_extras = extras_id.is_some();

            // Buffer blank cells. They only get emitted as real spaces if a
            // non-blank cell follows (on this row or a wrap continuation).
            if !has_extras && (c == '\0' || c == ' ' || (expand_tabs && c == '\t')) {
                *blank_cells += 1;
                continue;
            }

            for _ in 0..*blank_cells {
                text.push(' ');
            }
            *blank_cells = 0;

            text.push(c);
            if let Some(extras_id) = extras_id {
                if let Some(extras) = self.grid.extras_table.get(extras_id) {
                    for c in &extras.zerowidth {
                        text.push(*c);
                    }
                }
            }
            had_content = true;
        }

        // If wide char is not part of the selection, but leading spacer is, include it.
        // The spacer fills the end of this row because the wide character did not
        // fit and went on to the start of the next one. Adapted from
        // raphamorim/rio 1653514 (MIT).
        if line_length == self.grid.columns()
            && line_length.0 >= 2
            && matches!(grid_line[line_length - 1].wide(), Wide::LeadingSpacer)
            && include_wrapped_wide
            && line < self.grid.bottommost_line()
        {
            for _ in 0..*blank_cells {
                text.push(' ');
            }
            *blank_cells = 0;
            text.push(self.grid[line + 1i32][Column(0)].c());
            had_content = true;
        }

        had_content
    }

    #[inline]
    fn set_keyboard_mode(&mut self, mode: u8, apply: KeyboardModesApplyBehavior) {
        // println!("{:?}", mode);
        let active_mode = self.keyboard_mode_stack[self.keyboard_mode_idx];
        let new_mode = match apply {
            KeyboardModesApplyBehavior::Replace => mode,
            KeyboardModesApplyBehavior::Union => active_mode | mode,
            KeyboardModesApplyBehavior::Difference => active_mode & !mode,
        };
        info!("Setting keyboard mode to {new_mode:?}");
        self.keyboard_mode_stack[self.keyboard_mode_idx] = new_mode;

        // Sync self.mode with keyboard_mode_stack
        self.mode &= !Mode::KITTY_KEYBOARD_PROTOCOL;
        self.mode |= Mode::from(KeyboardModes::from_bits_truncate(new_mode));
    }

    /// Find the beginning of the current line across linewraps.
    pub fn row_search_left(&self, mut point: Pos) -> Pos {
        while point.row > self.grid.topmost_line()
            && self.grid[point.row - 1i32][self.grid.last_column()].wrapline()
        {
            point.row -= 1;
        }

        point.col = Column(0);

        point
    }

    /// Find the end of the current line across linewraps.
    pub fn row_search_right(&self, mut point: Pos) -> Pos {
        while point.row + 1 < self.grid.screen_lines()
            && self.grid[point.row][self.grid.last_column()].wrapline()
        {
            point.row += 1;
        }

        point.col = self.grid.last_column();

        point
    }
}

impl<U: EventListener> Crosswords<U> {
    fn arm_shell_clear_repair(&mut self) {
        use crate::crosswords::grid::row::SemanticPrompt;
        if self
            .shell_clear_rehome_deadline
            .take()
            .is_some_and(|deadline| std::time::Instant::now() <= deadline)
        {
            // Fish's B precedes its native prompt, so the saved editor prefix
            // is empty. ED2 archived the previous editor; retire its input
            // before the first new text can be mistaken for its tail. Keep A
            // as the ownership boundary so an older shell's reused id cannot
            // enter the repair. Native screen rows stay intact.
            if self
                .user_vars
                .get("automexia_shell_name")
                .map(String::as_str)
                == Some("fish")
            {
                if let Some(id) = self
                    .active_semantic_prompt
                    .as_ref()
                    .and_then(|active| active.snapshot.as_ref().and(active.id))
                {
                    for line in self
                        .latest_prompt_rows(id)
                        .into_iter()
                        .filter(|line| line.0 < 0)
                    {
                        if self.grid[line].semantic_prompt != SemanticPrompt::Prompt {
                            self.grid[line].reset(&Square::default());
                        }
                    }
                }
            }
            if let Some(active) = self
                .active_semantic_prompt
                .as_mut()
                .filter(|active| active.snapshot.is_some())
            {
                active.clear_redraw = true;
                active.view_follow_allowed = true;
                active.repair_pending = true;
                active.force_repair = true;
                active.repair_input_written = true;
                let row = self.grid.cursor.pos.row;
                self.grid[row]
                    .set_semantic_prompt(SemanticPrompt::PromptContinuation, active.id);
            }
        }
    }
    /// Ids of graphics still displayed (atlas placements + kitty).
    fn collect_used_graphic_ids(&mut self) -> std::collections::HashSet<u64> {
        self.graphics.collect_active_graphic_ids()
    }

    fn cleanup_unused_kitty_images(&mut self) {
        // Collect all currently used graphic IDs from the grid
        let used_ids = self.collect_used_graphic_ids();

        // Convert to u32 for kitty_images map
        let used_kitty_ids: std::collections::HashSet<u32> =
            used_ids.iter().map(|&id| id as u32).collect();

        // Delete images not in use
        self.graphics
            .delete_kitty_images(|id, _| !used_kitty_ids.contains(id));
    }

    /// Remove an in-flight prompt repaint atomically. Repeating the currently
    /// active id replaces that prompt. Retire all remnants after its newest A;
    /// another shell can reuse an older id in completed history. This avoids
    /// leaving wrapped path/input fragments after a shorter repaint or resize.
    fn clear_active_prompt_block(
        &mut self,
        prompt_id: u64,
    ) -> Option<crate::crosswords::grid::row::SemanticCommandBoundary> {
        let lines = self.latest_prompt_rows(prompt_id);
        let prior_boundary = lines
            .iter()
            .find_map(|line| self.grid[*line].semantic_command_boundary);
        let mut first_visible = None;

        for line in lines {
            if line.0 >= 0 && first_visible.is_none() {
                first_visible = Some(line);
            }
            self.grid[line].reset(&crate::crosswords::square::Square::default());
        }

        if let Some(line) = first_visible {
            self.grid.cursor.pos = Pos::new(line, Column(0));
            self.grid.cursor.should_wrap = false;
        }
        self.mark_fully_damaged();
        prior_boundary
    }

    fn active_prompt_rows(&self, prompt_id: u64, visible_only: bool) -> Vec<Line> {
        self.active_prompt_row_lookup(prompt_id, visible_only).0
    }

    /// Enumerate every physical remnant of one active generation. This is used
    /// only by destructive atomic replacement/repair, never by ordinary input
    /// or history navigation, so stale fragments separated by a reflowed blank
    /// cannot survive without making the hot path proportional to scrollback.
    fn all_prompt_rows(&self, prompt_id: u64) -> Vec<Line> {
        let history = self.grid.history_size() as i32;
        let screen_lines = self.grid.screen_lines() as i32;
        (-history..screen_lines)
            .map(Line)
            .filter(|line| self.grid[*line].semantic_prompt_id == Some(prompt_id))
            .collect()
    }

    fn latest_prompt_rows(&self, prompt_id: u64) -> Vec<Line> {
        let mut lines = self.all_prompt_rows(prompt_id);
        if let Some(start) = lines.iter().rposition(|line| {
            self.grid[*line].semantic_prompt
                == crate::crosswords::grid::row::SemanticPrompt::Prompt
        }) {
            lines.drain(..start);
        }
        lines
    }

    /// Return the active block and the number of grid rows inspected. The
    /// count makes the latency contract deterministic in tests without using
    /// wall-clock thresholds that vary across CI machines.
    fn active_prompt_row_lookup(
        &self,
        prompt_id: u64,
        visible_only: bool,
    ) -> (Vec<Line>, usize) {
        let screen_lines = self.grid.screen_lines() as i32;
        let first_allowed = if visible_only {
            0
        } else {
            -(self.grid.history_size() as i32)
        };
        let last_allowed = screen_lines - 1;

        // An active prompt is the newest contiguous semantic block at the live
        // edge. Start from its cursor row when possible, then inspect only the
        // visible viewport to find an anchor. Walking all scrollback here made
        // every PSReadLine/Readline/ZLE clear-and-repaint proportional to the
        // configured history limit (and Ctrl+R emits several such repaints).
        let mut inspected = 0;
        let cursor = self.grid.cursor.pos.row;
        let anchor = if cursor.0 >= first_allowed && cursor.0 <= last_allowed {
            inspected += 1;
            (self.grid[cursor].semantic_prompt_id == Some(prompt_id)).then_some(cursor)
        } else {
            None
        };
        let anchor = anchor.or_else(|| {
            for row in (0..screen_lines).rev() {
                let line = Line(row);
                inspected += 1;
                if self.grid[line].semantic_prompt_id == Some(prompt_id) {
                    return Some(line);
                }
            }
            None
        });
        // `CSI 2 J` on the primary screen archives the non-empty viewport
        // before clearing it. If the editor erased the entire visible prompt,
        // its last row is therefore the newest history row (`-1`). Probe that
        // single row and then walk only the contiguous active block upward.
        let anchor = anchor.or_else(|| {
            if !visible_only && self.grid.history_size() > 0 {
                let line = Line(-1);
                inspected += 1;
                if self.grid[line].semantic_prompt_id == Some(prompt_id) {
                    return Some(line);
                }
            }
            None
        });
        let Some(anchor) = anchor else {
            return (Vec::new(), inspected);
        };

        let mut first = anchor.0;
        while first > first_allowed {
            inspected += 1;
            if self.grid[Line(first - 1)].semantic_prompt_id != Some(prompt_id) {
                break;
            }
            first -= 1;
        }
        let mut last = anchor.0;
        while last < last_allowed {
            inspected += 1;
            if self.grid[Line(last + 1)].semantic_prompt_id != Some(prompt_id) {
                break;
            }
            last += 1;
        }
        ((first..=last).map(Line).collect(), inspected)
    }

    fn prompt_text_end_row(&self, lines: &[Line], expected: &str) -> Option<usize> {
        if expected.is_empty() {
            return None;
        }
        let mut text = String::new();
        for (index, line) in lines.iter().enumerate() {
            let occupied = self.grid[*line].occ.min(self.grid.columns());
            for column in 0..occupied {
                let position = Pos::new(*line, Column(column));
                if matches!(
                    self.grid[position].wide(),
                    Wide::Spacer | Wide::LeadingSpacer
                ) {
                    continue;
                }
                text.extend(self.grid.cell_text(position));
            }
            if text.contains(expected) {
                return Some(index);
            }
        }
        None
    }

    fn prompt_lines_text(&self, lines: &[Line]) -> String {
        let mut text = String::new();
        for line in lines {
            let occupied = self.grid[*line].occ.min(self.grid.columns());
            for column in 0..occupied {
                let position = Pos::new(*line, Column(column));
                if matches!(
                    self.grid[position].wide(),
                    Wide::Spacer | Wide::LeadingSpacer
                ) {
                    continue;
                }
                text.extend(self.grid.cell_text(position));
            }
        }
        text
    }

    fn prompt_path_end_row(&self, lines: &[Line]) -> Option<usize> {
        let current_directory = self.current_directory.as_ref()?;
        let expected = current_directory.to_string_lossy().replace('\\', "/");
        if expected.is_empty() {
            return None;
        }
        let mut text = String::new();
        for (index, line) in lines.iter().enumerate() {
            text.push_str(&self.prompt_lines_text(std::slice::from_ref(line)));
            if text.replace('\\', "/").contains(&expected) {
                return Some(index);
            }
        }
        None
    }

    fn prompt_context_end_row(
        &self,
        lines: &[Line],
        snapshot: &ActivePromptSnapshot,
    ) -> Option<usize> {
        if snapshot.context_rows == 1
            && snapshot
                .context_text
                .trim_matches(['\0', ' ', '\r', '\n'])
                .is_empty()
        {
            return lines.iter().position(|line| {
                self.grid[*line].semantic_prompt
                    == crate::crosswords::grid::row::SemanticPrompt::Prompt
                    && self
                        .prompt_lines_text(&[*line])
                        .trim_matches(['\0', ' ', '\r', '\n'])
                        .is_empty()
            });
        }
        self.prompt_path_end_row(lines).or_else(|| {
            // Reflow is allowed to discard the synthetic leading spacer row;
            // match the owned path payload, not padding cells from its original
            // wide-screen presentation.
            let context = snapshot.context_text.trim_matches(['\0', ' ', '\r', '\n']);
            self.prompt_text_end_row(lines, context)
        })
    }

    /// Capture the complete active semantic block before grid reflow or a
    /// shell-editor erase. The compact row copy is the terminal's ownership
    /// boundary: completed history stays in the main grid, while only the few
    /// in-flight prompt rows are retained for an automatic repaint repair.
    fn capture_active_prompt_snapshot(&mut self, before_resize: bool) {
        // A person's own prompt is redrawn by the shell; restoring a saved copy
        // of it would draw it twice.
        if self.shell_owns_prompt() {
            return;
        }
        let Some(active) = self.active_semantic_prompt.as_ref() else {
            return;
        };
        let provisional_context = active.phase == ActivePromptPhase::Context;
        if (provisional_context && !before_resize)
            || active.snapshot.as_ref().is_some_and(|snapshot| {
                !snapshot.provisional_context || provisional_context
            })
        {
            return;
        }
        let Some(prompt_id) = active.id else {
            return;
        };
        if let Some(snapshot) = active.snapshot.as_ref() {
            // Do not replace a complete provisional path with a partial erase.
            if !self.active_prompt_is_complete(prompt_id, snapshot) {
                return;
            }
        }
        // Shell-local aid counters can restart after entering another shell.
        // Only this contiguous live block belongs to the current snapshot;
        // an older same-numbered prompt must never supply its path/input.
        let mut lines = self.active_prompt_rows(prompt_id, false);
        if !lines.iter().any(|line| {
            self.grid[*line].semantic_prompt
                == crate::crosswords::grid::row::SemanticPrompt::Prompt
        }) {
            // Fragmented startup can temporarily separate rows, so recover
            // only from the newest A marker, never an earlier prompt block.
            lines = self.latest_prompt_rows(prompt_id);
        }
        if lines.is_empty()
            || !lines.iter().any(|line| {
                self.grid[*line].semantic_prompt
                    == crate::crosswords::grid::row::SemanticPrompt::Prompt
            })
        {
            return;
        }

        // OSC 7 gives the precise path boundary. If a shell omitted it, OSC
        // 133 B still arrives after Automexia's context/path and shell-owned
        // lambda row, so the row immediately before the final editor row is
        // the stable protocol boundary at initial capture time.
        let Some(path_end) = self.prompt_path_end_row(&lines).or_else(|| {
            (!provisional_context)
                .then(|| lines.len().checked_sub(2))
                .flatten()
        }) else {
            return;
        };
        let context_rows = path_end + 1;
        let snapshot = ActivePromptSnapshot {
            provisional_context,
            columns: self.grid.columns(),
            rows: lines.iter().map(|line| self.grid[*line].clone()).collect(),
            context_rows,
            context_text: self.prompt_lines_text(&lines[..context_rows]),
            editor_prefix_text: self.prompt_lines_text(&lines[context_rows..]),
        };
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            if active.id == Some(prompt_id) {
                active.snapshot = Some(snapshot);
            }
        }
    }

    /// Remember that an explicit screen erase touched the terminal-owned
    /// prompt. Ordinary resize/reflow and cursor-only ConPTY updates do not set
    /// this flag, so a partially off-screen prompt is never mistaken for lost
    /// data.
    fn request_active_prompt_repair(&mut self, force: bool) {
        // A full-screen erase is commonly followed by cursor-home and EL in a
        // later PTY read. Once that destructive sequence starts, keep the last
        // complete pre-home snapshot; recapturing at the temporary home row
        // gives the restored prompt the wrong cursor anchor on the next reflow.
        let preserve_complete_snapshot = force
            && self
                .active_semantic_prompt
                .as_ref()
                .is_some_and(|active| active.snapshot.is_some());
        if !preserve_complete_snapshot {
            self.capture_active_prompt_snapshot(false);
        }
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            active.repair_pending = active.snapshot.is_some();
            if force && active.snapshot.is_some() {
                active.force_repair = true;
                active.repair_input_written = false;
            }
        }
    }

    fn active_prompt_is_complete(
        &self,
        prompt_id: u64,
        snapshot: &ActivePromptSnapshot,
    ) -> bool {
        let lines = self.active_prompt_rows(prompt_id, false);
        lines.iter().any(|line| {
            self.grid[*line].semantic_prompt
                == crate::crosswords::grid::row::SemanticPrompt::Prompt
        }) && self.prompt_context_end_row(&lines, snapshot).is_some()
    }

    /// An effective resize can be the final event in a ConPTY repaint burst.
    /// If reflow truly lost the active context from its logical prompt block,
    /// no later PTY bytes exist to trigger the ordinary batch-end repair. Check
    /// only the bounded block nearest the live edge and restore on absence;
    /// context that merely moved into scrollback is left untouched.
    fn repair_active_prompt_after_resize_if_missing(&mut self) {
        let Some((prompt_id, snapshot)) =
            self.active_semantic_prompt.as_ref().and_then(|active| {
                active
                    .id
                    .zip(active.snapshot.as_ref())
                    .map(|(id, snapshot)| (id, snapshot.clone()))
            })
        else {
            return;
        };
        let lines = self.active_prompt_rows(prompt_id, false);
        let owns_complete_context = |candidate: &[Line]| {
            candidate.iter().any(|line| {
                self.grid[*line].semantic_prompt
                    == crate::crosswords::grid::row::SemanticPrompt::Prompt
            }) && self.prompt_context_end_row(candidate, &snapshot).is_some()
        };
        if owns_complete_context(&lines) {
            return;
        }
        // Fragmented startup/repaint bytes may leave same-aid rows separated by
        // a temporary unmarked row. Pay for a full-ring scan only on this rare
        // slow path before deciding data was truly lost.
        let all_lines = self.all_prompt_rows(prompt_id);
        if all_lines != lines && owns_complete_context(&all_lines) {
            return;
        }

        if let Some(active) = self.active_semantic_prompt.as_mut() {
            if active.id == Some(prompt_id) {
                active.repair_pending = true;
                active.force_repair = true;
                // This is a post-reflow recovery, not a shell erase. Existing
                // editor rows ending at the cursor are still the live repaint.
                active.repair_input_written = true;
            }
        }
        self.reconcile_active_prompt();
    }

    /// Restore a terminal-owned active prompt after a delayed Readline/ZLE/
    /// PSReadLine erase. The saved mini-grid is reflowed with the same grid
    /// implementation as normal scrollback, so Unicode cells, styles, hard
    /// semantic rows, cursor offset, and the stable aid remain synchronized.
    fn reconcile_active_prompt(&mut self) {
        let clear_redraw = self
            .active_semantic_prompt
            .as_ref()
            .is_some_and(|active| active.clear_redraw);
        let Some((prompt_id, snapshot, force_repair, repair_input_written)) =
            self.active_semantic_prompt.as_ref().and_then(|active| {
                active.repair_pending.then(|| {
                    active
                        .id
                        .zip(active.snapshot.as_ref())
                        .map(|(id, snapshot)| {
                            (
                                id,
                                snapshot.clone(),
                                active.force_repair,
                                active.repair_input_written,
                            )
                        })
                })?
            })
        else {
            return;
        };
        if !force_repair && self.active_prompt_is_complete(prompt_id, &snapshot) {
            if let Some(active) = self.active_semantic_prompt.as_mut() {
                active.repair_pending = false;
                active.force_repair = false;
                active.repair_input_written = false;
            }
            return;
        }

        let active_lines = self.latest_prompt_rows(prompt_id);
        let path_end = self.prompt_context_end_row(&active_lines, &snapshot);

        let live_cursor = self.grid.cursor.pos;

        let mut editor_lines = path_end.map_or_else(Vec::new, |path_end| {
            active_lines
                .iter()
                .skip(path_end + 1)
                .copied()
                .filter(|line| !self.grid[*line].is_clear())
                .collect::<Vec<_>>()
        });
        if force_repair {
            if !repair_input_written {
                editor_lines.clear();
            } else if editor_lines.contains(&live_cursor.row) {
                let prefix = snapshot.editor_prefix_text.as_str();
                if !prefix.is_empty() {
                    let full_prefix_start = (0..editor_lines.len()).rev().find(|start| {
                        self.prompt_lines_text(&editor_lines[*start..])
                            .starts_with(prefix)
                    });
                    let partial_prefix_start = prefix.chars().next().and_then(|first| {
                        (0..editor_lines.len()).rev().find(|start| {
                            self.prompt_lines_text(&editor_lines[*start..])
                                .starts_with(first)
                        })
                    });
                    if let Some(start) = full_prefix_start.max(partial_prefix_start) {
                        editor_lines.drain(..start);
                    }
                }
            } else {
                // Only archived pre-erase editor cells survived. Restoring them
                // now would duplicate the repaint that arrives in the next PTY
                // fragment, so retain no shell-owned rows from this batch.
                editor_lines.clear();
            }
        }
        if editor_lines.is_empty() && !self.grid[live_cursor.row].is_clear() {
            // A legacy/unmarked repaint can still write the lambda outside the
            // semantic block. Use that cursor row only when no OSC-133-owned
            // editor rows survived; otherwise it is a stale duplicate cell
            // left by ConPTY after the real wrapped repaint entered scrollback.
            editor_lines.push(live_cursor.row);
        }
        let editor_cursor_index = editor_lines
            .iter()
            .position(|line| *line == live_cursor.row)
            .unwrap_or_else(|| editor_lines.len().saturating_sub(1));
        let mut editor_rows = editor_lines
            .iter()
            .map(|line| self.grid[*line].clone())
            .collect::<Vec<_>>();
        for row in &mut editor_rows {
            let input = row.semantic_input;
            row.set_semantic_prompt(
                crate::crosswords::grid::row::SemanticPrompt::PromptContinuation,
                Some(prompt_id),
            );
            row.semantic_input = input;
        }

        let context_rows = snapshot.context_rows.min(snapshot.rows.len()).max(1);
        let mut prompt_grid = Grid::new(context_rows, snapshot.columns.max(1), 10_000);
        for (index, row) in snapshot.rows.into_iter().take(context_rows).enumerate() {
            prompt_grid[Line(index as i32)] = row;
        }
        prompt_grid.cursor.pos = Pos::new(Line((context_rows - 1) as i32), Column(0));
        prompt_grid.cursor.should_wrap = false;
        prompt_grid.resize(true, context_rows, self.grid.columns());

        let mut restored_rows = (-(prompt_grid.history_size() as i32)
            ..prompt_grid.screen_lines() as i32)
            .map(Line)
            .filter(|line| prompt_grid[*line].semantic_prompt_id == Some(prompt_id))
            .map(|line| prompt_grid[line].clone())
            .collect::<Vec<_>>();
        if restored_rows.is_empty() {
            return;
        }
        let context_row_count = restored_rows.len();
        if editor_rows.is_empty() {
            let mut input_row = Row::new(self.grid.columns());
            input_row.set_semantic_prompt(
                crate::crosswords::grid::row::SemanticPrompt::PromptContinuation,
                Some(prompt_id),
            );
            editor_rows.push(input_row);
        }
        let cursor_index =
            context_row_count + editor_cursor_index.min(editor_rows.len() - 1);
        // Native coordinates are owned by ConPTY. A clamped top-of-screen
        // reconstruction would place context underneath its live input row;
        // retaining the native source is safer than moving or overwriting input.
        let missing_context =
            cursor_index.saturating_sub(live_cursor.row.0.max(0) as usize);
        if clear_redraw && missing_context > 0 {
            self.grid.increase_scroll_limit(
                missing_context.saturating_sub(self.grid.history_size()),
            );
        }
        if (self.resize_policy == ResizePolicy::Conpty || clear_redraw)
            && (live_cursor.row.0.max(0) as usize) < cursor_index
            && (!clear_redraw || missing_context > self.grid.history_size())
        {
            if let Some(active) = self.active_semantic_prompt.as_mut() {
                active.repair_pending = false;
                active.force_repair = false;
                active.repair_input_written = false;
            }
            return;
        }
        let restored_cursor_col = if editor_lines.is_empty() {
            Column(0)
        } else {
            live_cursor.col.min(self.grid.last_column())
        };
        let restored_cursor_should_wrap =
            !editor_lines.is_empty() && self.grid.cursor.should_wrap;
        restored_rows.extend(editor_rows);
        let screen_lines = self.grid.screen_lines();

        // Retire archived/repaint remnants without leaving holes next to the
        // live edge. History uses bottom-first storage; removing each stale
        // prompt row and recycling it as the oldest blank row compacts real
        // command output toward the active prompt while keeping the ring size
        // and its allocation stable.
        let old_prompt_lines = self.latest_prompt_rows(prompt_id);
        for line in editor_lines
            .iter()
            .copied()
            .filter(|line| line.0 >= 0 && !old_prompt_lines.contains(line))
        {
            self.grid[line].reset(&Square::default());
        }
        let mut history_indices = old_prompt_lines
            .iter()
            .filter(|line| line.0 < 0)
            .map(|line| screen_lines + (-line.0) as usize - 1)
            .collect::<Vec<_>>();
        history_indices.sort_unstable();
        history_indices.dedup();
        if !history_indices.is_empty() {
            let mut rows = self.grid.raw.take_all();
            for index in history_indices.into_iter().rev() {
                if index < rows.len() {
                    let mut row = rows.remove(index);
                    row.reset(&Square::default());
                    rows.push(row);
                }
            }
            self.grid.raw.replace_inner(rows);
        }
        for line in old_prompt_lines.into_iter().filter(|line| line.0 >= 0) {
            self.grid[line].reset(&Square::default());
        }

        // Anchor the restored block to the shell editor's current cursor.
        // Screen clears home the cursor, while line-editor repaints leave it
        // beside the editable command. In either case unrelated rows outside
        // the prompt range remain untouched.
        let cursor_row = self.grid.cursor.pos.row.0.max(0) as usize;
        let prompt_fits = restored_rows.len() <= screen_lines;
        let target_start = if clear_redraw {
            cursor_row as i32 - cursor_index as i32
        } else if prompt_fits {
            cursor_row
                .saturating_sub(cursor_index)
                .min(screen_lines - restored_rows.len()) as i32
        } else {
            0
        };
        let region = Line(0)..Line(screen_lines as i32);
        for (index, source) in restored_rows.iter().enumerate() {
            let target_index = target_start + index as i32;
            let target = if target_index < screen_lines as i32 {
                target_index
            } else {
                self.grid.scroll_up(&region, 1);
                screen_lines as i32 - 1
            };
            self.grid[Line(target)] = source.clone();
        }

        let history_rows = restored_rows.len().saturating_sub(screen_lines);
        let visible_cursor_index = if prompt_fits {
            target_start.max(0) as usize + cursor_index
        } else {
            cursor_index.saturating_sub(history_rows)
        };
        // ConPTY owns the protocol cursor, including between fragmented erase
        // and repaint reads. Restoring presentation context cannot move that
        // cursor: the next relative move (or DSR) still uses native coordinates.
        if self.resize_policy != ResizePolicy::Conpty && !clear_redraw {
            self.grid.cursor.pos = Pos::new(
                Line(visible_cursor_index.min(screen_lines - 1) as i32),
                restored_cursor_col,
            );
            self.grid.cursor.should_wrap = restored_cursor_should_wrap;
        }
        self.grid.scroll_display(Scroll::Bottom);
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            active.repair_pending = false;
            active.force_repair = false;
        }
        self.mark_fully_damaged();
    }
}

impl<U: EventListener> Handler for Crosswords<U> {
    #[inline]
    fn set_mode(&mut self, mode: AnsiMode) {
        let mode = match mode {
            AnsiMode::Named(mode) => mode,
            AnsiMode::Unknown(mode) => {
                debug!("Ignoring unknown mode {} in set_mode", mode);
                return;
            }
        };

        trace!("Setting public mode: {:?}", mode);
        match mode {
            NamedMode::Insert => self.mode.insert(Mode::INSERT),
            NamedMode::LineFeedNewLine => self.mode.insert(Mode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn unset_mode(&mut self, mode: AnsiMode) {
        let mode = match mode {
            AnsiMode::Named(mode) => mode,
            AnsiMode::Unknown(mode) => {
                debug!("Ignoring unknown mode {} in unset_mode", mode);
                return;
            }
        };

        trace!("Setting public mode: {:?}", mode);
        match mode {
            NamedMode::Insert => {
                self.mode.remove(Mode::INSERT);
                self.mark_fully_damaged();
            }
            NamedMode::LineFeedNewLine => self.mode.remove(Mode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn report_mode(&mut self, mode: AnsiMode) {
        trace!("Reporting mode {mode:?}");
        let state = match mode {
            AnsiMode::Named(mode) => match mode {
                NamedMode::Insert => self.mode.contains(Mode::INSERT).into(),
                NamedMode::LineFeedNewLine => {
                    self.mode.contains(Mode::LINE_FEED_NEW_LINE).into()
                }
            },
            AnsiMode::Unknown(_) => ModeState::NotSupported,
        };

        self.event_proxy.send_event(
            RioEvent::PtyWrite(
                self.route_id,
                format!("\x1b[{};{}$y", mode.raw(), state as u8,),
            ),
            self.window_id,
        );
    }

    #[inline]
    fn set_private_mode(&mut self, mode: PrivateMode) {
        let mode = match mode {
            PrivateMode::Named(mode) => mode,

            // SixelDisplay
            PrivateMode::Unknown(80) => {
                self.mode.insert(Mode::SIXEL_DISPLAY);
                return;
            }

            // SixelPrivateColorRegisters
            PrivateMode::Unknown(1070) => {
                self.mode.insert(Mode::SIXEL_PRIV_PALETTE);
                return;
            }

            // SixelCursorToTheRight
            PrivateMode::Unknown(8452) => {
                self.mode.insert(Mode::SIXEL_CURSOR_TO_THE_RIGHT);
                return;
            }

            PrivateMode::Unknown(mode) => {
                debug!("Ignoring unknown mode {} in set_private_mode", mode);
                return;
            }
        };

        trace!("Setting private mode: {:?}", mode);
        let had_mouse_reporting = self.mode.intersects(Mode::MOUSE_MODE);
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.insert(Mode::URGENCY_HINTS),
            NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if !self.mode.contains(Mode::ALT_SCREEN) {
                    self.swap_alt();
                }
            }
            NamedPrivateMode::SwapScreenLegacy
            | NamedPrivateMode::SwapScreenClearOnExit => {
                if !self.mode.contains(Mode::ALT_SCREEN) {
                    self.switch_screen(ScreenSwitch::Keep);
                }
            }
            NamedPrivateMode::SetRestoreCursor => self.save_cursor_position(),
            NamedPrivateMode::ShowCursor => {
                self.native_repaint = NativeRepaint::Idle;
                if !self.mode.contains(Mode::SHOW_CURSOR) {
                    self.mode.insert(Mode::SHOW_CURSOR);
                    self.damage_cursor_appearance();
                }
            }
            NamedPrivateMode::CursorKeys => self.mode.insert(Mode::APP_CURSOR),
            // Mouse protocols are mutually exclusive.
            NamedPrivateMode::ReportX10MouseClicks => {
                self.mode.remove(Mode::MOUSE_MODE);
                self.mode.insert(Mode::MOUSE_REPORT_X10);
                self.event_proxy
                    .send_event(RioEvent::MouseCursorDirty, self.window_id);
            }
            NamedPrivateMode::ReportMouseClicks => {
                self.mode.remove(Mode::MOUSE_MODE);
                self.mode.insert(Mode::MOUSE_REPORT_CLICK);
                self.event_proxy
                    .send_event(RioEvent::MouseCursorDirty, self.window_id);
            }
            NamedPrivateMode::ReportCellMouseMotion => {
                self.mode.remove(Mode::MOUSE_MODE);
                self.mode.insert(Mode::MOUSE_DRAG);
                self.event_proxy
                    .send_event(RioEvent::MouseCursorDirty, self.window_id);
            }
            NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(Mode::MOUSE_MODE);
                self.mode.insert(Mode::MOUSE_MOTION);
                self.event_proxy
                    .send_event(RioEvent::MouseCursorDirty, self.window_id);
            }
            NamedPrivateMode::ReportFocusInOut => self.mode.insert(Mode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.insert(Mode::BRACKETED_PASTE),
            // Mouse encodings are mutually exclusive.
            NamedPrivateMode::SgrMouse => {
                self.mode.remove(Mode::UTF8_MOUSE);
                self.mode.insert(Mode::SGR_MOUSE);
            }
            NamedPrivateMode::Utf8Mouse => {
                self.mode.remove(Mode::SGR_MOUSE);
                self.mode.insert(Mode::UTF8_MOUSE);
            }
            NamedPrivateMode::AlternateScroll => self.mode.insert(Mode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.insert(Mode::LINE_WRAP),
            NamedPrivateMode::Origin => {
                self.mode.insert(Mode::ORIGIN);
                // VT100 and xterm home the cursor when the mode changes, to
                // the top of the scrolling region while the mode is set.
                self.goto(Line(0), Column(0));
            }
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                if !self.blinking_cursor {
                    self.blinking_cursor = true;
                    self.damage_cursor_appearance();
                }
                self.event_proxy
                    .send_event(RioEvent::CursorBlinkingChange, self.window_id);
            }
            NamedPrivateMode::SyncUpdate => (),
            NamedPrivateMode::Win32Input => self.mode.insert(Mode::WIN32_INPUT),
            NamedPrivateMode::ReportColorScheme => {
                self.mode.insert(Mode::REPORT_COLOR_SCHEME)
            }
            NamedPrivateMode::BackarrowKey => self.mode.insert(Mode::BACKARROW_KEY),
            NamedPrivateMode::InBandSizeReports => {
                self.mode.insert(Mode::IN_BAND_SIZE_REPORTS);
                // Setting the mode asks for the size right away.
                self.send_in_band_size_report();
            }
        }
        if had_mouse_reporting != self.mode.intersects(Mode::MOUSE_MODE) {
            // Presentation eligibility belongs to this terminal, including an
            // inactive pane. Publish damage through its existing route rather
            // than turning pointer movement into a window-wide repaint.
            self.mark_fully_damaged();
        }
    }

    #[inline]
    fn unset_private_mode(&mut self, mode: PrivateMode) {
        let mode = match mode {
            PrivateMode::Named(mode) => mode,

            // SixelDisplay
            PrivateMode::Unknown(80) => {
                self.mode.remove(Mode::SIXEL_DISPLAY);
                return;
            }

            // SixelPrivateColorRegisters
            PrivateMode::Unknown(1070) => {
                self.graphics.sixel_shared_palette = None;
                self.mode.remove(Mode::SIXEL_PRIV_PALETTE);
                return;
            }

            // SixelCursorToTheRight
            PrivateMode::Unknown(8452) => {
                self.mode.remove(Mode::SIXEL_CURSOR_TO_THE_RIGHT);
                return;
            }

            PrivateMode::Unknown(mode) => {
                debug!("Ignoring unknown mode {} in unset_private_mode", mode);
                return;
            }
        };

        trace!("Unsetting private mode: {:?}", mode);
        let had_mouse_reporting = self.mode.intersects(Mode::MOUSE_MODE);
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.remove(Mode::URGENCY_HINTS),
            NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if self.mode.contains(Mode::ALT_SCREEN) {
                    self.swap_alt();
                }
            }
            NamedPrivateMode::SwapScreenLegacy => {
                if self.mode.contains(Mode::ALT_SCREEN) {
                    self.switch_screen(ScreenSwitch::Keep);
                }
            }
            NamedPrivateMode::SwapScreenClearOnExit => {
                if self.mode.contains(Mode::ALT_SCREEN) {
                    self.switch_screen(ScreenSwitch::Keep);
                    // Switching first leaves the alternate screen inactive, which
                    // is what the shared helper clears; the result is the same as
                    // clearing it before leaving.
                    self.discard_alternate_screen_contents();
                }
            }
            NamedPrivateMode::SetRestoreCursor => self.restore_cursor_position(),
            NamedPrivateMode::ShowCursor => {
                if self.native_repaint == NativeRepaint::AwaitingHide {
                    self.native_repaint = NativeRepaint::AwaitingHome;
                }
                if self.mode.contains(Mode::SHOW_CURSOR) {
                    self.mode.remove(Mode::SHOW_CURSOR);
                    self.damage_cursor_appearance();
                }
            }
            NamedPrivateMode::CursorKeys => self.mode.remove(Mode::APP_CURSOR),
            // The mouse protocols are one setting, so resetting any of them
            // turns reporting off. There is no protocol underneath to fall
            // back to: setting one already cleared the others.
            NamedPrivateMode::ReportX10MouseClicks
            | NamedPrivateMode::ReportMouseClicks
            | NamedPrivateMode::ReportCellMouseMotion
            | NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(Mode::MOUSE_MODE);
                self.event_proxy
                    .send_event(RioEvent::MouseCursorDirty, self.window_id);
            }
            NamedPrivateMode::ReportFocusInOut => self.mode.remove(Mode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.remove(Mode::BRACKETED_PASTE),
            NamedPrivateMode::SgrMouse => self.mode.remove(Mode::SGR_MOUSE),
            NamedPrivateMode::Utf8Mouse => self.mode.remove(Mode::UTF8_MOUSE),
            NamedPrivateMode::AlternateScroll => self.mode.remove(Mode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.remove(Mode::LINE_WRAP),
            NamedPrivateMode::Origin => {
                self.mode.remove(Mode::ORIGIN);
                self.goto(Line(0), Column(0));
            }
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                if self.blinking_cursor {
                    self.blinking_cursor = false;
                    self.damage_cursor_appearance();
                }
                self.event_proxy
                    .send_event(RioEvent::CursorBlinkingChange, self.window_id);
            }
            NamedPrivateMode::SyncUpdate => (),
            NamedPrivateMode::Win32Input => self.mode.remove(Mode::WIN32_INPUT),
            NamedPrivateMode::ReportColorScheme => {
                self.mode.remove(Mode::REPORT_COLOR_SCHEME)
            }
            NamedPrivateMode::BackarrowKey => self.mode.remove(Mode::BACKARROW_KEY),
            NamedPrivateMode::InBandSizeReports => {
                self.mode.remove(Mode::IN_BAND_SIZE_REPORTS)
            }
        }
        if had_mouse_reporting != self.mode.intersects(Mode::MOUSE_MODE) {
            self.mark_fully_damaged();
        }
    }

    #[inline]
    fn report_private_mode(&mut self, mode: PrivateMode) {
        info!("Reporting private mode {mode:?}");
        let state = match mode {
            PrivateMode::Named(mode) => match mode {
                NamedPrivateMode::CursorKeys => {
                    self.mode.contains(Mode::APP_CURSOR).into()
                }
                NamedPrivateMode::Origin => self.mode.contains(Mode::ORIGIN).into(),
                NamedPrivateMode::LineWrap => self.mode.contains(Mode::LINE_WRAP).into(),
                NamedPrivateMode::BlinkingCursor => self.blinking_cursor.into(),
                NamedPrivateMode::ShowCursor => {
                    self.mode.contains(Mode::SHOW_CURSOR).into()
                }
                NamedPrivateMode::ReportX10MouseClicks => {
                    self.mode.contains(Mode::MOUSE_REPORT_X10).into()
                }
                NamedPrivateMode::ReportMouseClicks => {
                    self.mode.contains(Mode::MOUSE_REPORT_CLICK).into()
                }
                NamedPrivateMode::ReportCellMouseMotion => {
                    self.mode.contains(Mode::MOUSE_DRAG).into()
                }
                NamedPrivateMode::ReportAllMouseMotion => {
                    self.mode.contains(Mode::MOUSE_MOTION).into()
                }
                NamedPrivateMode::ReportFocusInOut => {
                    self.mode.contains(Mode::FOCUS_IN_OUT).into()
                }
                NamedPrivateMode::Utf8Mouse => {
                    self.mode.contains(Mode::UTF8_MOUSE).into()
                }
                NamedPrivateMode::SgrMouse => self.mode.contains(Mode::SGR_MOUSE).into(),
                NamedPrivateMode::AlternateScroll => {
                    self.mode.contains(Mode::ALTERNATE_SCROLL).into()
                }
                NamedPrivateMode::UrgencyHints => {
                    self.mode.contains(Mode::URGENCY_HINTS).into()
                }
                NamedPrivateMode::SwapScreenAndSetRestoreCursor
                | NamedPrivateMode::SwapScreenLegacy
                | NamedPrivateMode::SwapScreenClearOnExit => {
                    self.mode.contains(Mode::ALT_SCREEN).into()
                }
                // An action, not a state: there is nothing to be set.
                NamedPrivateMode::SetRestoreCursor => ModeState::Reset,
                NamedPrivateMode::BracketedPaste => {
                    self.mode.contains(Mode::BRACKETED_PASTE).into()
                }
                NamedPrivateMode::SyncUpdate => ModeState::Reset,
                NamedPrivateMode::Win32Input => {
                    self.mode.contains(Mode::WIN32_INPUT).into()
                }
                NamedPrivateMode::ReportColorScheme => {
                    self.mode.contains(Mode::REPORT_COLOR_SCHEME).into()
                }
                NamedPrivateMode::BackarrowKey => {
                    self.mode.contains(Mode::BACKARROW_KEY).into()
                }
                NamedPrivateMode::InBandSizeReports => {
                    self.mode.contains(Mode::IN_BAND_SIZE_REPORTS).into()
                }
                NamedPrivateMode::ColumnMode => ModeState::NotSupported,
            },
            PrivateMode::Unknown(_) => ModeState::NotSupported,
        };

        self.event_proxy.send_event(
            RioEvent::PtyWrite(
                self.route_id,
                format!("\x1b[?{};{}$y", mode.raw(), state as u8,),
            ),
            self.window_id,
        );
    }

    #[inline]
    fn dynamic_color_sequence(&mut self, prefix: String, index: usize, terminator: &str) {
        debug!(
            "Requested write of escape sequence for color code {}: color[{}]",
            prefix, index
        );

        let terminator = terminator.to_owned();
        self.event_proxy.send_event(
            RioEvent::ColorRequest(
                self.route_id,
                index,
                Arc::new(move |color| {
                    format!(
                        "\x1b]{};rgb:{1:02x}{1:02x}/{2:02x}{2:02x}/{3:02x}{3:02x}{4}",
                        prefix, color.r, color.g, color.b, terminator
                    )
                }),
            ),
            self.window_id,
        );
    }

    #[inline]
    fn goto(&mut self, line: Line, col: Column) {
        trace!("Going to: line={}, col={}", line, col);
        if self.native_repaint == NativeRepaint::AwaitingHome
            && line == Line(0)
            && col == Column(0)
            && (!self.mode.contains(Mode::ORIGIN) || self.scroll_region.start == Line(0))
        {
            self.native_repaint = NativeRepaint::Active;
        }
        let (y_offset, max_y) = if self.mode.contains(Mode::ORIGIN) {
            (self.scroll_region.start, self.scroll_region.end - 1)
        } else {
            (Line(0), self.grid.bottommost_line())
        };

        self.damage_cursor();
        self.grid.cursor.pos.row =
            std::cmp::max(std::cmp::min(line + y_offset, max_y), Line(0));
        self.grid.cursor.pos.col = std::cmp::min(col, self.grid.last_column());
        self.damage_cursor();
        self.grid.cursor.should_wrap = false;
    }

    #[inline]
    fn set_active_charset(&mut self, index: CharsetIndex) {
        self.active_charset = index;
    }

    #[inline]
    fn move_forward(&mut self, cols: Column) {
        let last_column =
            std::cmp::min(self.grid.cursor.pos.col + cols, self.grid.last_column());

        let cursor_line = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(cursor_line);

        self.grid.cursor.pos.col = last_column;
        self.grid.cursor.should_wrap = false;
    }

    #[inline]
    fn move_backward(&mut self, cols: Column) {
        let column = self.grid.cursor.pos.col.saturating_sub(cols.0);

        let cursor_line = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(cursor_line);

        self.grid.cursor.pos.col = Column(column);
        self.grid.cursor.should_wrap = false;
    }

    #[inline]
    fn move_backward_tabs(&mut self, count: u16) {
        trace!("Moving backward {} tabs", count);

        // Any cursor move drops a pending wrap. Like xterm, the cursor goes to
        // the first column when no tab stop comes before it, instead of staying
        // where it was. Adapted from raphamorim/rio 1653514 (MIT).
        if count > 0 {
            self.grid.cursor.should_wrap = false;
        }
        for _ in 0..count {
            let col = self.grid.cursor.pos.col.0;

            if col == 0 {
                break;
            }

            let stop = (0..col).rev().find(|&i| self.tabs[Column(i)]).unwrap_or(0);
            self.grid.cursor.pos.col = Column(stop);
        }

        let line = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(line);
    }

    #[inline]
    fn goto_line(&mut self, line: Line) {
        self.goto(line, self.grid.cursor.pos.col)
    }

    #[inline]
    fn goto_col(&mut self, col: Column) {
        // `goto` takes a row relative to the top margin while origin mode is
        // set, and the cursor row is already absolute.
        self.goto_absolute_row(self.grid.cursor.pos.row, col)
    }

    #[inline]
    fn goto_row_relative(&mut self, rows: usize) {
        // VPR moves by whole rows in the frame CUP uses: the screen, or the
        // scrolling region in origin mode. It stops at the edge of that frame,
        // not at a margin the cursor sits inside of like CUD does.
        let relative = self.grid.cursor.pos.row - self.origin_row_offset();
        self.goto(relative + rows, self.grid.cursor.pos.col)
    }

    #[inline]
    fn decaln(&mut self) {
        for line in (0..self.grid.screen_lines()).map(Line::from) {
            for column in 0..self.grid.columns() {
                let cell = &mut self.grid[line][Column(column)];
                *cell = Square::default();
                cell.set_c('E');
            }
        }

        self.mark_fully_damaged();
    }

    #[inline]
    fn move_up(&mut self, rows: usize) {
        let row = self.cursor_row_after_up(rows);
        self.goto_absolute_row(row, self.grid.cursor.pos.col)
    }

    #[inline]
    fn move_down(&mut self, rows: usize) {
        let row = self.cursor_row_after_down(rows);
        self.goto_absolute_row(row, self.grid.cursor.pos.col)
    }

    #[inline]
    fn move_down_and_cr(&mut self, rows: usize) {
        let row = self.cursor_row_after_down(rows);
        self.goto_absolute_row(row, Column(0))
    }

    #[inline]
    fn move_up_and_cr(&mut self, lines: usize) {
        let row = self.cursor_row_after_up(lines);
        self.goto_absolute_row(row, Column(0))
    }

    #[inline]
    fn scroll_up(&mut self, lines: usize) {
        let origin = self.scroll_region.start;
        self.scroll_up_relative(origin, lines);
        self.end_soft_wraps_around_scroll(origin, lines, ShiftedRows::Up);
    }

    #[inline]
    fn delete_lines(&mut self, lines: usize) {
        let origin = self.grid.cursor.pos.row;
        let lines = std::cmp::min(self.grid.screen_lines() - origin.0 as usize, lines);

        if lines > 0 && self.scroll_region.contains(&origin) {
            self.grid.cursor.should_wrap = false;
            self.scroll_up_relative(origin, lines);
            self.end_soft_wraps_around_scroll(origin, lines, ShiftedRows::Up);
        }
    }

    #[inline]
    fn push_title(&mut self) {
        trace!("Pushing '{:?}' onto title stack", self.title);

        if self.title_stack.len() >= TITLE_STACK_MAX_DEPTH {
            let removed = self.title_stack.remove(0);
            trace!(
                "Removing '{:?}' from bottom of title stack that exceeds its maximum depth",
                removed
            );
        }

        self.title_stack.push(self.title.clone());
    }

    #[inline]
    fn pop_title(&mut self) {
        trace!("Attempting to pop title from stack...");

        if let Some(popped) = self.title_stack.pop() {
            trace!("Title '{:?}' popped from stack", popped);
            self.set_title(Some(popped));
        }
    }

    #[inline]
    fn erase_chars(&mut self, count: Column) {
        self.prepare_text_destination_row();
        self.grid.cursor.should_wrap = false;
        let start = self.grid.cursor.pos.col;
        let end = std::cmp::min(start + count, Column(self.grid.columns()));

        let line = self.grid.cursor.pos.row;
        self.damage.damage_line(line.0 as usize);
        self.erase_split_wide(line, start.0);
        self.erase_split_wide(line, end.0);
        // Cleared cells have current background color set.
        let bg = self.grid.template_style().bg;
        let blank = self.grid.blank_with_bg(bg);
        let row = &mut self.grid[line];
        for cell in &mut row[start..end] {
            *cell = blank;
        }
        self.drop_stale_leading_spacer(line);
        self.clip_atlas_placements(line.0, line.0 + 1, start.0, end.0);
        if !self.graphics.kitty_placements.is_empty() {
            self.graphics.kitty_graphics_dirty = true;
        }
    }

    #[inline]
    fn delete_chars(&mut self, count: usize) {
        self.prepare_text_destination_row();
        self.grid.cursor.should_wrap = false;
        // The row ends in blanks now, so it no longer runs into the next one.
        self.end_soft_wrap(self.grid.cursor.pos.row);
        let columns = self.grid.columns();
        let start = self.grid.cursor.pos.col.0;
        // Only the cells from the cursor on can be deleted. A larger count
        // must not reach the text left of the cursor.
        let count = std::cmp::min(count, columns.saturating_sub(start));
        let end = start + count;
        let num_cells = columns - end;

        let line = self.grid.cursor.pos.row;
        self.damage.damage_line(line.0 as usize);
        // Neither end of the deleted cells may cut a wide character.
        self.erase_split_wide(line, start);
        self.erase_split_wide(line, end);
        let bg = self.grid.template_style().bg;
        let blank = self.grid.blank_with_bg(bg);
        let row = &mut self.grid[line][..];

        for offset in 0..num_cells {
            row.swap(start + offset, end + offset);
        }

        // Clear last `count` cells in the row. If deleting 1 char, need to delete
        // 1 cell.
        let end = columns - count;
        for cell in &mut row[end..] {
            *cell = blank;
        }
        // Image cells in the shifted tail stop showing their slices
        // (placement-model approximation, like other placement-based
        // terminals).
        self.clip_atlas_placements(line.0, line.0 + 1, start, columns);
        self.drop_stale_leading_spacer(line);
    }

    #[inline]
    fn scroll_down(&mut self, lines: usize) {
        let origin = self.scroll_region.start;
        self.scroll_down_relative(origin, lines);
        self.end_soft_wraps_around_scroll(origin, lines, ShiftedRows::Down);
    }

    #[inline]
    fn insert_blank_lines(&mut self, lines: usize) {
        let origin = self.grid.cursor.pos.row;
        if self.scroll_region.contains(&origin) {
            self.grid.cursor.should_wrap = false;
            self.scroll_down_relative(origin, lines);
            self.end_soft_wraps_around_scroll(origin, lines, ShiftedRows::Down);
        }
    }

    #[inline]
    fn insert_blank(&mut self, count: usize) {
        self.prepare_text_destination_row();
        self.grid.cursor.should_wrap = false;

        let source = self.grid.cursor.pos.col;
        let line = self.grid.cursor.pos.row;
        self.damage.damage_line(line.0 as usize);
        self.shift_cells_right(line, source.0, count);
        self.drop_stale_leading_spacer(line);
        // Placement-model approximation: image cells from the insert
        // point onward stop showing their slices.
        let columns = self.grid.columns();
        self.clip_atlas_placements(line.0, line.0 + 1, source.0, columns);
    }

    #[inline]
    fn reverse_index(&mut self) {
        self.grid.cursor.should_wrap = false;
        // If cursor is at the top.
        if self.grid.cursor.pos.row == self.scroll_region.start {
            self.scroll_down(1);
        } else {
            self.damage_cursor();
            self.grid.cursor.pos.row =
                std::cmp::max(self.grid.cursor.pos.row - 1, Line(0));
            self.damage_cursor();
        }
    }

    #[inline]
    fn reset_state(&mut self) {
        self.history_just_erased = false;
        self.invalidate_command_actions();
        self.active_prompt_follow = false;
        if self.mode.contains(Mode::ALT_SCREEN) {
            std::mem::swap(&mut self.grid, &mut self.inactive_grid);
        }
        self.active_charset = Default::default();
        self.cursor_is_default = true;
        self.cursor_shape = self.default_cursor_shape;
        self.blinking_cursor = self.default_blinking_cursor;
        self.grid.reset();
        self.inactive_grid.reset();
        self.scroll_region = Line(0)..Line(self.grid.screen_lines() as i32);
        self.tabs = TabStops::new(self.grid.columns());
        self.title_stack = Vec::new();
        self.modify_other_keys = 0;
        self.checksum_flags = self.checksum_default;
        self.keyboard_mode_stack = [0; KEYBOARD_MODE_STACK_MAX_DEPTH];
        self.inactive_keyboard_mode_stack = [0; KEYBOARD_MODE_STACK_MAX_DEPTH];
        self.keyboard_mode_idx = 0;
        self.inactive_keyboard_mode_idx = 0;
        self.title = String::from("");
        self.selection = None;
        self.semantic_prompt_id = None;
        self.scope_prompt_identity(None, false);
        self.active_semantic_prompt = None;
        self.shell_clear_deadline = None;
        self.shell_clear_rehome_deadline = None;
        self.reset_program_status();
        self.semantic_command_candidate = None;
        self.semantic_command_started = None;
        #[cfg(any(windows, test))]
        self.clear_wsl_host_enter();
        self.semantic_command_output_observed = false;
        self.wsl_start = None;
        self.pending_semantic_command_boundary = None;
        self.vi_mode_cursor = Default::default();
        self.keyboard_mode_stack = Default::default();
        self.inactive_keyboard_mode_stack = Default::default();

        // Clear all graphics on full reset (both screens, kitty and
        // sixel/iTerm2) and dispatch the queued texture removals.
        self.graphics.clear_all_kitty_state();
        self.send_graphics_updates();

        // Preserve vi mode across resets.
        self.mode &= Mode::VI;
        self.mode.insert(Mode::default());

        self.event_proxy
            .send_event(RioEvent::CursorBlinkingChange, self.window_id);
        self.mark_fully_damaged();
    }

    /// DECSTR: undo the modes, margins and pen a program may have left behind
    /// without touching what is on screen, the cursor position, the tab stops,
    /// the title, the palette or Automexia's own prompt tracking.
    #[inline]
    fn soft_reset(&mut self) {
        // Reuse the handlers behind `CSI ... h/l` so damage and repaint
        // bookkeeping stay in one place. The reset values are the defaults:
        // replace (IRM), visible cursor (DECTCEM), absolute origin (DECOM),
        // autowrap on (DECAWM, as xterm does), normal cursor keys (DECCKM)
        // and numeric keypad (DECNKM). None of these moves the cursor, which
        // is why origin mode is cleared directly: `CSI ? 6 l` homes the cursor.
        self.unset_mode(AnsiMode::Named(NamedMode::Insert));
        self.set_private_mode(PrivateMode::Named(NamedPrivateMode::ShowCursor));
        self.mode.remove(Mode::ORIGIN);
        self.set_private_mode(PrivateMode::Named(NamedPrivateMode::LineWrap));
        self.unset_private_mode(PrivateMode::Named(NamedPrivateMode::CursorKeys));
        self.unset_keypad_application_mode();

        // Full-screen scrolling region.
        self.scroll_region = Line(0)..Line(self.grid.screen_lines() as i32);

        // Pen (SGR) back to the default, and the character sets with it.
        // Hyperlink state belongs to OSC 8, not to DECSTR.
        self.grid
            .set_template_style(crate::crosswords::style::Style::default());
        self.active_charset = Default::default();
        self.grid.cursor.charsets = Default::default();

        // A saved cursor now restores to the home position with the defaults,
        // in absolute addressing.
        self.grid.saved_cursor = Cursor::default();
        self.grid.saved_origin = false;

        // xterm also clears modifyOtherKeys and the cursor style, which goes
        // back to the default shape and blink, as `CSI 0 SP q` does.
        self.modify_other_keys = 0;
        self.cursor_is_default = true;
        self.cursor_shape = self.default_cursor_shape;
        self.blinking_cursor = self.default_blinking_cursor;
        self.event_proxy
            .send_event(RioEvent::CursorBlinkingChange, self.window_id);
        self.damage_cursor();
    }

    #[inline]
    fn terminal_attribute(&mut self, attr: Attr) {
        trace!("Setting attribute: {:?}", attr);
        use crate::crosswords::style::StyleFlags;
        match attr {
            Attr::Foreground(color) => self.grid.update_template_style(|s| s.fg = color),
            Attr::Background(color) => self.grid.update_template_style(|s| s.bg = color),
            Attr::UnderlineColor(color) => self
                .grid
                .update_template_style(|s| s.underline_color = color),
            Attr::Reset => self
                .grid
                .set_template_style(crate::crosswords::style::Style::default()),
            Attr::Reverse => self
                .grid
                .update_template_style(|s| s.flags.insert(StyleFlags::INVERSE)),
            Attr::CancelReverse => self
                .grid
                .update_template_style(|s| s.flags.remove(StyleFlags::INVERSE)),
            Attr::Bold => self
                .grid
                .update_template_style(|s| s.flags.insert(StyleFlags::BOLD)),
            Attr::CancelBold => self
                .grid
                .update_template_style(|s| s.flags.remove(StyleFlags::BOLD)),
            Attr::Dim => self
                .grid
                .update_template_style(|s| s.flags.insert(StyleFlags::DIM)),
            Attr::CancelBoldDim => self.grid.update_template_style(|s| {
                s.flags.remove(StyleFlags::BOLD | StyleFlags::DIM)
            }),
            Attr::Italic => self
                .grid
                .update_template_style(|s| s.flags.insert(StyleFlags::ITALIC)),
            Attr::CancelItalic => self
                .grid
                .update_template_style(|s| s.flags.remove(StyleFlags::ITALIC)),
            Attr::Underline => self.grid.update_template_style(|s| {
                s.flags.remove(StyleFlags::ALL_UNDERLINES);
                s.flags.insert(StyleFlags::UNDERLINE);
            }),
            Attr::DoubleUnderline => self.grid.update_template_style(|s| {
                s.flags.remove(StyleFlags::ALL_UNDERLINES);
                s.flags.insert(StyleFlags::DOUBLE_UNDERLINE);
            }),
            Attr::Undercurl => self.grid.update_template_style(|s| {
                s.flags.remove(StyleFlags::ALL_UNDERLINES);
                s.flags.insert(StyleFlags::UNDERCURL);
            }),
            Attr::DottedUnderline => self.grid.update_template_style(|s| {
                s.flags.remove(StyleFlags::ALL_UNDERLINES);
                s.flags.insert(StyleFlags::DOTTED_UNDERLINE);
            }),
            Attr::DashedUnderline => self.grid.update_template_style(|s| {
                s.flags.remove(StyleFlags::ALL_UNDERLINES);
                s.flags.insert(StyleFlags::DASHED_UNDERLINE);
            }),
            Attr::BlinkSlow | Attr::BlinkFast | Attr::CancelBlink => {
                info!("Term got unhandled attr: {:?}", attr);
            }
            Attr::CancelUnderline => self
                .grid
                .update_template_style(|s| s.flags.remove(StyleFlags::ALL_UNDERLINES)),
            Attr::Hidden => self
                .grid
                .update_template_style(|s| s.flags.insert(StyleFlags::HIDDEN)),
            Attr::CancelHidden => self
                .grid
                .update_template_style(|s| s.flags.remove(StyleFlags::HIDDEN)),
            Attr::Strike => self
                .grid
                .update_template_style(|s| s.flags.insert(StyleFlags::STRIKEOUT)),
            Attr::CancelStrike => self
                .grid
                .update_template_style(|s| s.flags.remove(StyleFlags::STRIKEOUT)),
            // _ => {
            // warn!("Term got unhandled attr: {:?}", attr);
            // }
        }
    }

    fn set_title(&mut self, title: Option<String>) {
        let mut title = title.unwrap_or_default();
        limit_title(&mut title);
        if title != self.title {
            self.title = title;
            self.event_proxy
                .send_event(RioEvent::Title(self.title.clone()), self.window_id);
        }
    }

    fn set_progress_report(&mut self, report: crate::event::ProgressReport) {
        self.event_proxy
            .send_event(RioEvent::ProgressReport(report), self.window_id);
    }

    fn program_status(
        &mut self,
        request: crate::ansi::program_status::ProgramStatusRequest,
        terminator: &str,
    ) {
        self.apply_program_status(request, terminator);
    }

    fn set_current_directory(&mut self, path: std::path::PathBuf) {
        if self.integration_scope_active() {
            return;
        }
        trace!("Setting working directory from OSC 7");
        self.current_directory = Some(path);
    }

    fn set_semantic_prompt(
        &mut self,
        mark: crate::crosswords::grid::row::SemanticPrompt,
        prompt_id: Option<u64>,
        starts_line: bool,
    ) {
        // Fish 4 also emits unnumbered A/B markers around its native prompt
        // and redisplays. Our identified spacer already owns this editing
        // generation; a native A must not replace it with an unowned anchor.
        // A command start retires the active owner, so nested/unintegrated
        // prompts and other shells retain the ordinary OSC 133 behavior.
        let fish_native_prompt = prompt_id.is_none()
            && mark == crate::crosswords::grid::row::SemanticPrompt::Prompt
            && self.active_semantic_prompt.as_ref().is_some_and(|active| {
                active.id.is_some() && active.phase == ActivePromptPhase::Input
            })
            && self
                .integration_scope()
                .map(|scope| scope.shell.as_str())
                .or_else(|| {
                    self.user_vars
                        .get("automexia_shell_name")
                        .map(String::as_str)
                })
                == Some("fish");
        if fish_native_prompt {
            return;
        }
        // Before anything below moves the cursor.
        if starts_line {
            self.end_soft_wrap_into_cursor_line();
        }
        if mark == crate::crosswords::grid::row::SemanticPrompt::Prompt {
            self.program_status_at_prompt();
        }
        let prompt_id = self.scope_prompt_identity(
            prompt_id,
            mark == crate::crosswords::grid::row::SemanticPrompt::Prompt,
        );
        let redraws_live_prompt = mark
            == crate::crosswords::grid::row::SemanticPrompt::Prompt
            && prompt_id.is_some()
            && self
                .active_semantic_prompt
                .as_ref()
                .is_some_and(|active| active.id == prompt_id);
        let redrawn_boundary = prompt_id
            .filter(|_| redraws_live_prompt)
            .and_then(|prompt_id| self.clear_active_prompt_block(prompt_id));

        if mark == crate::crosswords::grid::row::SemanticPrompt::Prompt
            && self
                .shell_clear_rehome_deadline
                .take()
                .is_some_and(|deadline| std::time::Instant::now() <= deadline)
            && self.resize_policy == ResizePolicy::Conpty
            && self.grid.cursor.pos.row == self.grid.bottommost_line()
        {
            // ConPTY's all-blank repaint can leave the cursor on the last
            // row. The shell emits A before PSReadLine's own cursor-home;
            // putting A at row zero would let that later repaint erase its
            // marker. Keep one compact prompt block above the editor home.
            if let Some(active) = self.active_semantic_prompt.as_ref() {
                if let Some(snapshot) = active.snapshot.as_ref() {
                    let anchor = snapshot
                        .context_rows
                        .saturating_add(1)
                        .min(self.grid.bottommost_line().0 as usize);
                    self.goto(Line(anchor as i32), Column(0));
                }
            }
        }

        let row = self.grid.cursor.pos.row;
        // ConPTY can forward a continuation OSC before flushing the cursor
        // movement for the blank context row. The explicit start still owns
        // that row while the same prompt is emitting its context. Never carry
        // this protection across command execution or another generation.
        let preserves_start = mark
            == crate::crosswords::grid::row::SemanticPrompt::PromptContinuation
            && prompt_id.is_some()
            && self.grid[row].semantic_prompt
                == crate::crosswords::grid::row::SemanticPrompt::Prompt
            && self.grid[row].semantic_prompt_id == prompt_id
            && self.active_semantic_prompt.as_ref().is_some_and(|active| {
                active.id == prompt_id && active.phase == ActivePromptPhase::Context
            });
        if !preserves_start {
            self.grid[row].set_semantic_prompt(mark, prompt_id);
        }
        if mark == crate::crosswords::grid::row::SemanticPrompt::Prompt {
            #[cfg(any(windows, test))]
            self.note_wsl_host_prompt(redraws_live_prompt);
            self.release_active_prompt_follow();
            self.shell_clear_deadline = None;
            if let Some(boundary) = self
                .pending_semantic_command_boundary
                .take()
                .or(redrawn_boundary)
            {
                self.grid[row].set_semantic_command_boundary(boundary);
            }
            self.semantic_command_candidate = None;
            self.semantic_prompt_id = prompt_id;
            self.active_semantic_prompt = Some(ActiveSemanticPrompt {
                id: prompt_id,
                phase: ActivePromptPhase::Context,
                context_row_open: true,
                snapshot: None,
                repair_pending: false,
                force_repair: false,
                repair_input_written: false,
                full_erase_pending: false,
                view_follow_allowed: true,
                clear_redraw: false,
            });
        } else if let Some(active) = self.active_semantic_prompt.as_mut() {
            if active.id == prompt_id {
                active.context_row_open = true;
            }
        }
        self.damage_cursor_line();
    }

    fn semantic_prompt_input(&mut self, _wsl_capability: bool) {
        use crate::crosswords::grid::row::{
            PromptInputShell, SemanticInput, SemanticPrompt,
        };

        // Set for the first B of an owned prompt, before its input was claimed.
        let first_input_id = self.active_semantic_prompt.as_ref().and_then(|active| {
            (active.phase == ActivePromptPhase::Context)
                .then_some(active.id)
                .flatten()
        });
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            active.phase = ActivePromptPhase::Input;
            active.context_row_open = false;
        }
        #[cfg(any(windows, test))]
        self.note_wsl_prompt_capability(_wsl_capability);
        if self.shell_owns_prompt() {
            self.claim_own_prompt_rows();
        }
        // Readline/ZLE replay B without A: their prompt contains only the
        // editor prefix, while Automexia owns the saved context. Wait for this
        // boundary, never restore from an intermediate ED/home/EL fragment.
        self.arm_shell_clear_repair();
        self.semantic_command_candidate =
            self.active_semantic_prompt.as_ref().map(|active| active.id);
        // Keep this exact boundary as renderer-neutral row metadata. Merely
        // resembling a prompt, or writing an OSC B without an owned A, cannot
        // classify output as editable input. Native highlighters remain owners.
        let shell = if self.integration_scope_active() {
            match self.integration_scope().map(|scope| scope.shell.as_str()) {
                Some("bash" | "zsh") => Some(PromptInputShell::Posix),
                // Fish and PowerShell retain their native input highlighters.
                _ => None,
            }
        } else if self.user_vars.get("automexia_shell").map(String::as_str) == Some("1")
            && self
                .user_vars
                .get("automexia_env_pending")
                .map(String::as_str)
                != Some("1")
        {
            match self
                .user_vars
                .get("automexia_shell_name")
                .map(String::as_str)
            {
                Some("bash" | "zsh") => Some(PromptInputShell::Posix),
                Some("CMD" | "cmd") => Some(PromptInputShell::Cmd),
                _ => None,
            }
        } else {
            None
        };
        // Fish's B freezes our context spacer before its native prompt is
        // painted. It is not an exact command-text boundary. Retain native
        // prompt/highlighter ownership and do not reconstruct that prefix.
        let precise_input = if self.integration_scope_active() {
            self.integration_scope().is_some_and(|scope| {
                matches!(scope.shell.as_str(), "bash" | "zsh" | "powershell" | "pwsh")
            })
        } else {
            self.user_vars
                .get("automexia_shell_name")
                .map(String::as_str)
                != Some("fish")
        };
        let row = self.grid.cursor.pos.row;
        // Input typed before the editor started is echoed below the context
        // rows, so the editor can draw its prompt on a row no mark has claimed.
        if let Some(id) = first_input_id.filter(|id| {
            precise_input
                && !self.mode.contains(Mode::ALT_SCREEN)
                && self.grid[row].semantic_prompt == SemanticPrompt::None
                && self
                    .active_prompt_rows(*id, false)
                    .iter()
                    .any(|owned| *owned < row)
        }) {
            self.grid[row]
                .set_semantic_prompt(SemanticPrompt::PromptContinuation, Some(id));
        }
        if precise_input
            && self.active_semantic_prompt.is_some()
            && !self.mode.contains(Mode::ALT_SCREEN)
            && self.grid[row].semantic_prompt != SemanticPrompt::None
        {
            self.grid[row].semantic_input = Some(SemanticInput {
                column: self.grid.cursor.pos.col.0,
                shell: shell.unwrap_or(PromptInputShell::Native),
                command_complete: false,
                continuation: false,
            });
        }
        self.capture_active_prompt_snapshot(false);
        self.damage_cursor_line();
    }

    fn semantic_command_start(&mut self, _accepted_bare_wsl: bool) {
        #[cfg(any(windows, test))]
        let _wsl_setup =
            self.accept_wsl_command_start(_accepted_bare_wsl, std::time::Instant::now);
        self.complete_command_input_boundary();
        self.program_status_at_command();
        self.release_active_prompt_follow();
        self.active_semantic_prompt = None;
        self.shell_clear_deadline = None;
        self.shell_clear_rehome_deadline = None;
        self.semantic_command_output_observed = false;
        let candidate = self.semantic_command_candidate;
        let prompt_id = self.semantic_prompt_id.or_else(|| candidate.flatten());
        if prompt_id.is_some() || candidate.is_some() {
            self.semantic_command_started = Some((prompt_id, std::time::Instant::now()));
        }
        #[cfg(windows)]
        if let Some(receipt) = _wsl_setup {
            self.notify_wsl_setup_hint(receipt);
        }
    }

    fn semantic_command_start_wsl_shutdown(&mut self) {
        // The same proof a bare `wsl` needs: a host Enter at the current
        // capable Windows prompt. Output alone cannot make the notification.
        #[cfg(any(windows, test))]
        let accepted = self
            .accept_wsl_command_start(true, std::time::Instant::now)
            .is_some();
        self.semantic_command_start(false);
        #[cfg(any(windows, test))]
        if accepted {
            self.notify_wsl_shutdown();
        }
    }

    fn semantic_command_end(&mut self, exit_code: Option<i32>) {
        #[cfg(any(windows, test))]
        self.clear_wsl_host_enter();
        self.release_active_prompt_follow();
        self.shell_clear_deadline = None;
        self.shell_clear_rehome_deadline = None;
        self.wsl_start = None;
        // OSC 133 B/C are optional in several integrations. A valid D can
        // therefore close the currently active prompt even when no explicit
        // command candidate or timer was established. Capture this bounded,
        // pane-local owner before clearing edit state; never search for a
        // stale prompt merely because an unowned D arrived.
        let active_candidate =
            self.active_semantic_prompt.as_ref().map(|active| active.id);
        self.active_semantic_prompt = None;
        self.pending_semantic_command_boundary = None;
        let output_observed = std::mem::take(&mut self.semantic_command_output_observed);
        let candidate = self.semantic_command_candidate.take().or(active_candidate);
        let (prompt_id, elapsed_ms) = match self.semantic_command_started.take() {
            Some((prompt_id, started)) => (
                prompt_id,
                Some(started.elapsed().as_millis().min(u64::MAX as u128) as u64),
            ),
            None => {
                let Some(prompt_id) = candidate else {
                    return;
                };
                (prompt_id, None)
            }
        };
        if let Some(elapsed_ms) =
            elapsed_ms.filter(|&elapsed| elapsed >= COMMAND_FINISHED_FLOOR_MS)
        {
            self.event_proxy.send_event(
                RioEvent::CommandFinished {
                    route_id: self.route_id,
                    elapsed_ms,
                    exit_code,
                },
                self.window_id,
            );
        }
        let history = self.grid.history_size() as i32;
        let screen_lines = self.grid.screen_lines() as i32;
        // The completed command belongs to the newest matching prompt. Search
        // backward from the live edge and stop as soon as its prompt-start row
        // is reached. Normal commands now inspect only their recent output
        // instead of traversing the entire scrollback ring after every Enter.
        let mut newest_nonempty_line = None;
        self.semantic_command_result_sequence =
            self.semantic_command_result_sequence.wrapping_add(1).max(1);
        let duration = elapsed_ms.unwrap_or(0);
        self.session_activity.completed_commands =
            self.session_activity.completed_commands.saturating_add(1);
        self.session_activity.execution_ms =
            self.session_activity.execution_ms.saturating_add(duration);
        self.session_activity.longest_command_ms =
            self.session_activity.longest_command_ms.max(duration);
        let result = crate::crosswords::grid::row::SemanticCommandResult {
            id: self.semantic_command_result_sequence,
            exit_code,
            elapsed_ms,
            completed_at: semantic_command_timestamp_now(),
        };
        self.record_command_action_result(result.id);
        self.workflow_input.completed = prompt_id.zip(exit_code);
        let mut discovered_output = false;
        for line in (-history..screen_lines).rev().map(Line) {
            if newest_nonempty_line.is_none() && !self.grid[line].is_clear() {
                newest_nonempty_line = Some(line);
            }
            if self.grid[line].semantic_prompt
                != crate::crosswords::grid::row::SemanticPrompt::Prompt
            {
                continue;
            }
            let owns_prompt = match prompt_id {
                Some(prompt_id) => self.grid[line].semantic_prompt_id == Some(prompt_id),
                None => self.grid[line].semantic_prompt_id.is_none(),
            };
            if owns_prompt {
                self.grid[line].set_semantic_command_result(result);

                // Locate the first row not owned by the prompt's editable
                // block. The reverse traversal already found the newest
                // nonempty row, so proving whether output exists is O(1)
                // after this short contiguous prompt walk.
                let mut output_start = line.0.saturating_add(1);
                while output_start < screen_lines {
                    let row = &self.grid[Line(output_start)];
                    if row.semantic_prompt
                        != crate::crosswords::grid::row::SemanticPrompt::PromptContinuation
                        || row.semantic_prompt_id != prompt_id
                    {
                        break;
                    }
                    output_start = output_start.saturating_add(1);
                }
                discovered_output =
                    newest_nonempty_line.is_some_and(|newest| newest.0 >= output_start);
                if line.0 >= 0 {
                    self.damage.damage_line(line.0 as usize);
                }
                break;
            }
        }
        if output_observed || discovered_output {
            self.pending_semantic_command_boundary =
                Some(crate::crosswords::grid::row::SemanticCommandBoundary {
                    source_prompt_id: prompt_id,
                    result,
                });
        }
    }

    fn reject_user_var(&mut self) {
        if let Some(serial) = self.next_user_var_serial() {
            self.last_user_var_rejection = Some(serial);
            // Publish rejection before waking metadata consumers. Without this,
            // stale labels survive until unrelated text or a resize arrives.
            // Damage is an invalidation signal; no grid cells are changed.
            self.damage_cursor_line();
        }
    }

    fn set_user_var(&mut self, name: String, value: String) {
        // Scope transitions must work even when the generic metadata dictionary
        // is full. This reserved control never consumes a dictionary entry.
        if name == "terminal_scope_v1" {
            self.apply_integration_scope(&value);
            return;
        }
        let Some(serial) = self.next_user_var_serial() else {
            return;
        };
        // Keep direct Handler callers under the same policy as OSC dispatch.
        // The public map can also be edited by a trusted embedder, so derive
        // accounting from at most MAX_USER_VARS entries instead of keeping a
        // counter that could become stale after such an edit.
        if name.is_empty()
            || name.len() > MAX_USER_VAR_NAME_BYTES
            || value.len() > MAX_USER_VAR_VALUE_BYTES
            || self.user_vars.len() > MAX_USER_VARS
            || (self.user_vars.len() == MAX_USER_VARS
                && !self.user_vars.contains_key(&name))
        {
            self.last_user_var_rejection = Some(serial);
            self.damage_cursor_line();
            return;
        }
        let other_bytes = self.user_vars.iter().try_fold(
            0usize,
            |total, (stored_name, stored_value)| {
                if stored_name == &name {
                    return Some(total);
                }
                let total = total
                    .checked_add(stored_name.len())?
                    .checked_add(stored_value.len())?;
                (total <= MAX_USER_VAR_TOTAL_BYTES).then_some(total)
            },
        );
        if other_bytes
            .and_then(|total| total.checked_add(name.len()))
            .and_then(|total| total.checked_add(value.len()))
            .is_none_or(|total| total > MAX_USER_VAR_TOTAL_BYTES)
        {
            self.last_user_var_rejection = Some(serial);
            self.damage_cursor_line();
            return;
        }
        // Publish value and provenance under the same terminal owner before
        // scheduling metadata damage. Existing-name updates allocate no key.
        let previous_was_one = self.user_vars.get(&name).is_some_and(|v| v == "1");
        if let Some(record) = self.user_var_write_stamps.get_mut(&name) {
            record.previous_was_one = previous_was_one;
            record.stamp.previous = Some(record.stamp.latest);
            record.stamp.latest = serial;
        } else {
            self.user_var_write_stamps.insert(
                name.clone(),
                UserVarWriteRecord {
                    stamp: UserVarWriteStamp {
                        latest: serial,
                        previous: None,
                    },
                    previous_was_one: false,
                },
            );
        }
        // Rejected metadata must neither end a prompt nor request a redraw.
        if name == "automexia_prompt_active" && value == "0" {
            self.release_active_prompt_follow();
            self.active_semantic_prompt = None;
            self.shell_clear_deadline = None;
            self.shell_clear_rehome_deadline = None;
        }
        if name == "automexia_ssh_revision" {
            self.record_discovery_revision(&value, serial);
        }
        self.user_vars.insert(name, value);
        // User variables feed application overlays even when the OSC itself
        // changes no terminal cell. Schedule/capture a metadata-only frame.
        self.damage_cursor_line();
    }

    fn finish_pty_batch(&mut self) {
        // Every parsed batch can change archived rows or their semantic
        // metadata, so the batch boundary is the one place that covers all of
        // the parser's mutators without taxing the per-character hot path.
        self.touch_display();
        self.reconcile_active_prompt();
        self.refresh_active_prompt_follow();
    }

    #[inline]
    fn set_cursor_style(&mut self, style: Option<CursorShape>, blinking: bool) {
        // `CSI 0 SP q` is the default style, blinking included. The blink the
        // parser derives from the parameter's parity says nothing for it, so a
        // configured blinking cursor used to come back steady.
        match style {
            None => {
                self.cursor_is_default = true;
                self.show_cursor_style(
                    self.default_cursor_shape,
                    self.default_blinking_cursor,
                );
            }
            Some(shape) => {
                self.cursor_is_default = false;
                self.show_cursor_style(shape, blinking);
            }
        }
        self.event_proxy
            .send_event(RioEvent::CursorBlinkingChange, self.window_id);
    }

    #[inline]
    fn set_cursor_shape(&mut self, shape: CursorShape) {
        // OSC 50 `CursorShape=` is a program's choice, like DECSCUSR.
        self.cursor_is_default = false;
        self.show_cursor_style(shape, self.blinking_cursor);
    }

    #[inline]
    fn set_keypad_application_mode(&mut self) {
        trace!("Setting keypad application mode");
        self.mode.insert(Mode::APP_KEYPAD);
    }

    #[inline]
    fn unset_keypad_application_mode(&mut self) {
        trace!("Unsetting keypad application mode");
        self.mode.remove(Mode::APP_KEYPAD);
    }

    // OSC 52 originates in untrusted terminal output, including remote jobs.
    // It reaches the host only after the user allowed writes, and nothing it
    // sends can clear the clipboard or be answered with its contents.
    #[inline]
    fn clipboard_store(&mut self, clipboard: u8, base64: &[u8]) {
        if !self.program_clipboard_write {
            return;
        }
        let kind = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };
        let Some(text) = simd_base64::decode(base64)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|text| !text.is_empty())
        else {
            return;
        };
        self.event_proxy.send_event(
            RioEvent::ClipboardStore(self.route_id, kind, text),
            self.window_id,
        );
    }

    #[inline]
    fn configure_charset(
        &mut self,
        index: pos::CharsetIndex,
        charset: pos::StandardCharset,
    ) {
        trace!("Configuring charset {:?} as {:?}", index, charset);
        self.grid.cursor.charsets[index] = charset;
    }

    #[inline(never)]
    fn input(&mut self, c: char) {
        // A Glyph Protocol registration does NOT change a codepoint's
        // logical width: the cell layout stays consistent with system
        // `wcwidth` so the cursor / selection / copy never desync with a
        // width-unaware consumer (a shell line editor, etc.). The
        // declared `width` is honoured purely at render time, where the
        // glyph overflows into the following cell(s) in pixels.
        let width = match crate::codepoint_width::codepoint_width(c as u32) {
            Some(w) => w as usize,
            None => return,
        };
        self.history_just_erased = false;
        if self.semantic_command_started.is_some() {
            self.semantic_command_output_observed = true;
        }
        self.end_wsl_start_wait(std::iter::once(c));

        // Handle zero-width characters.
        if width == 0 {
            self.prepare_text_destination_row();
            let mut column = self.grid.cursor.pos.col;
            if !self.grid.cursor.should_wrap {
                column.0 = column.saturating_sub(1);
            }

            let row = self.grid.cursor.pos.row;
            if matches!(self.grid[row][column].wide(), Wide::Spacer) {
                column.0 = column.saturating_sub(1);
            }

            // Legacy wcwidth semantics never let presentation selectors
            // change a cell's logical width. Shells, tmux, and line editors
            // position their cursors with per-codepoint widths; changing the
            // width here makes their redraw math diverge from the grid.
            // Selectors outside an emoji cluster are presentation noise and
            // are dropped instead of polluting copied/serialized extras.
            if matches!(c, '\u{FE0F}' | '\u{FE0E}') {
                let cell = self.grid[row][column];
                if !matches!(
                    cell.content_tag(),
                    crate::crosswords::square::ContentTag::Codepoint
                ) || !is_emoji_base(cell.c())
                {
                    return;
                }
            }

            // Extras slots are not reference-counted: every cell written under
            // one OSC 8 hyperlink shares the cursor template's slot, which holds
            // the link and no marks. Pushing a mark into that slot would attach
            // it to the whole link, and to every later cell written under the
            // template. Copy such a slot instead, so the marked cell gets its own
            // (marks + hyperlink) slot and its neighbors keep theirs. Any other
            // slot belongs to this cell alone and is extended in place.
            //
            // Adapted from raphamorim/rio aec5eb7 (MIT): a cell keeps a bounded
            // number of marks and drops the rest, so a run such as `e`, U+0301
            // and `ESC[65535b` cannot grow one cell without limit.
            let existing_id = self.grid[row][column].extras_id();
            let existing = existing_id.and_then(|id| self.grid.extras_table.get(id));
            if existing
                .is_some_and(|extras| extras.zerowidth.len() >= MAX_ZEROWIDTH_PER_CELL)
            {
                return;
            }
            let shared_link_slot = existing.is_some_and(|extras| {
                extras.hyperlink.is_some() && extras.zerowidth.is_empty()
            });
            match existing_id {
                Some(id) if !shared_link_slot => {
                    if let Some(extras) = self.grid.extras_table.get_mut(id) {
                        extras.zerowidth.push(c);
                    }
                    // The slot changed, not the cell, so no cell write marks
                    // the row. The snapshot refreshes the extras of dirty rows
                    // only: without this a mark that arrives after the last
                    // frame (the second one of a stack, a `REP` of one) stayed
                    // missing from the renderer's copy until the row was
                    // written again.
                    self.grid[row].dirty = true;
                }
                _ => {
                    let mut extras = existing.cloned().unwrap_or_default();
                    extras.zerowidth.push(c);
                    let id = self.grid.alloc_extras(extras);
                    if id == 0 {
                        // The slot table is full; keep the previous content.
                        return;
                    }
                    let cell = &mut self.grid[row][column];
                    cell.set_extras_id(Some(id));
                    cell.insert_cell_flag(CellFlags::GRAPHEME);
                    self.grid[row].has_extras = true;
                }
            }
            // This mutates a previously painted cell and returns before
            // the ordinary write-path damage bookkeeping. Repaint the
            // row immediately so late combining marks never stay stale.
            self.damage.damage_line(row.0 as usize);
            return;
        }

        if self.grid.cursor.should_wrap {
            self.wrapline();
        }

        // A prompt/context marker and its printable payload can be split around
        // a resize. Tag the actual post-wrap destination for both Context and
        // Input phases so neither path nor editor text becomes orphaned.
        self.prepare_text_destination_row();

        let columns = self.grid.columns();
        let mut inserted = false;
        if self.mode.contains(Mode::INSERT) && self.grid.cursor.pos.col + width < columns
        {
            let line = self.grid.cursor.pos.row;
            let col = self.grid.cursor.pos.col.0;
            self.shift_cells_right(line, col, width);
            inserted = true;
        }

        // Set the per-row kitty placeholder flag so the renderer can
        // skip the U+10EEEE scan on rows that don't have any. Mirrors
        // ghostty's `page.zig:1953-1958` approach.
        if c == crate::ansi::kitty_virtual::PLACEHOLDER {
            let line = self.grid.cursor.pos.row;
            self.grid[line].kitty_virtual_placeholder = true;
        }

        if width == 1 {
            self.write_at_cursor(c);
        } else {
            if self.grid.cursor.pos.col + 1 >= columns {
                if self.mode.contains(Mode::LINE_WRAP) {
                    // Insert placeholder before wide char if glyph does not
                    // fit in this row. Mark it as LeadingSpacer post-write.
                    self.write_at_cursor(' ');
                    self.grid.cursor_cell().set_wide(Wide::LeadingSpacer);
                    self.wrapline();
                } else {
                    // Prevent out of bounds crash when linewrapping is disabled.
                    self.grid.cursor.should_wrap = true;
                    return;
                }
            }

            // Wide character itself.
            self.write_at_cursor(c);
            self.grid.cursor_cell().set_wide(Wide::Wide);

            // Spacer cell after it.
            self.grid.cursor.pos.col += 1;
            self.write_at_cursor(' ');
            self.grid.cursor_cell().set_wide(Wide::Spacer);
        }

        if inserted {
            self.drop_stale_leading_spacer(self.grid.cursor.pos.row);
        }

        // Mark cursor line as damaged for partial rendering
        let cursor_line = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(cursor_line);

        if self.grid.cursor.pos.col + 1 < columns {
            self.grid.cursor.pos.col += 1;
        } else {
            self.grid.cursor.should_wrap = true;
        }
    }

    fn input_codepoints(&mut self, codepoints: &[u32]) {
        self.end_wsl_start_wait(codepoints.iter().filter_map(|&cp| char::from_u32(cp)));
        if !codepoints.is_empty() {
            self.history_just_erased = false;
            self.cancel_native_repaint_candidate();
        }
        // Insert mode falls back: cell-rotation is per-char and the cost of
        // bulk-handling it correctly outweighs the win. Non-ASCII charsets
        // fall back too: decode runs can carry ASCII that needs mapping.
        let active = self.grid.cursor.charsets[self.active_charset];
        if self.mode.contains(Mode::INSERT)
            || active != crate::crosswords::pos::StandardCharset::Ascii
        {
            for &cp in codepoints {
                let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                self.input(c);
            }
            return;
        }

        // Registered glyphs keep their system `wcwidth` here (see the
        // note in `input`); the declared width is a render-time hint
        // only, applied as pixel overflow in the renderer.
        let table = crate::codepoint_width::width_table();

        // Image placements can clip cells, which the scalar writer owns.
        if !self.graphics.atlas_placements.is_empty() {
            for &cp in codepoints {
                let width = match crate::codepoint_width::width_in(table, cp) {
                    Some(w) => w,
                    None => continue,
                };
                let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                if width == 0 {
                    self.input(c);
                } else {
                    self.write_codepoint_cell(cp, c, width);
                }
            }
            return;
        }

        self.grid.sync_template_style();
        let template = self.cell_template();
        let template_has_extras = template.extras_id().is_some();

        let mut i = 0;
        let n = codepoints.len();
        while i < n {
            let cp = codepoints[i];
            let width = match crate::codepoint_width::width_in(table, cp) {
                Some(w) => w,
                None => {
                    i += 1;
                    continue;
                }
            };

            if width == 0 {
                // Combining marks, VS15/VS16. Defer to scalar `input` which
                // owns the emoji-presentation flip and grapheme-extension
                // logic (attaches to preceding cell rather than writing a
                // new one).
                let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                self.input(c);
                i += 1;
                continue;
            }

            if cp == crate::ansi::kitty_virtual::PLACEHOLDER as u32 {
                let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
                self.write_codepoint_cell(cp, c, width);
                i += 1;
                continue;
            }

            // Maximal run of same-width codepoints, written in bulk.
            let mut j = i + 1;
            while j < n {
                let next = codepoints[j];
                if next == crate::ansi::kitty_virtual::PLACEHOLDER as u32
                    || crate::codepoint_width::width_in(table, next) != Some(width)
                {
                    break;
                }
                j += 1;
            }

            if width == 1 {
                self.write_narrow_run(template, template_has_extras, &codepoints[i..j]);
            } else {
                self.write_wide_run(template, template_has_extras, &codepoints[i..j]);
            }
            i = j;
        }
    }

    fn input_str(&mut self, s: &str) {
        if !s.is_ascii() {
            for c in s.chars() {
                self.input(c);
            }
            return;
        }
        self.input_ascii_str(s);
    }

    fn input_ascii_str(&mut self, s: &str) {
        // Fast path: ASCII printable runs are the common case (vim redraws,
        // log tails, prompt rendering). Side-step the per-char `input()`
        // dispatch which does width lookup, wide-char/zero-width checks,
        // kitty placeholder bookkeeping, and per-byte wrap branching.
        // The caller guarantees `s` is ASCII; charset mapping and insert
        // mode still defer to the scalar path.
        debug_assert!(s.is_ascii());
        self.end_wsl_start_wait(s.chars());
        if !s.is_empty() {
            self.history_just_erased = false;
            self.cancel_native_repaint_candidate();
        }
        let active = self.grid.cursor.charsets[self.active_charset];
        if active != crate::crosswords::pos::StandardCharset::Ascii
            || self.mode.contains(Mode::INSERT)
        {
            for c in s.chars() {
                self.input(c);
            }
            return;
        }

        // The cursor template (colors + flags) is constant across a printable
        // run, and ASCII needs no charset map — build the cell template once
        // and write each cell as a single packed store.
        self.grid.sync_template_style();
        let template = self.cell_template();
        // Two per-run invariants, hoisted out of the cell loop below: whether
        // any image placement could clip a cell, and whether the template
        // carries extras (so `has_extras` is set once for the whole run).
        let has_atlas = !self.graphics.atlas_placements.is_empty();
        let template_has_extras = template.extras_id().is_some();

        let bytes = s.as_bytes();
        let mut idx = 0;
        while idx < bytes.len() {
            if self.grid.cursor.should_wrap {
                if !self.mode.contains(Mode::LINE_WRAP) {
                    // LINE_WRAP off: cursor is parked on the last column and
                    // each new char overwrites that cell. Defer to scalar
                    // `input()` for those exact semantics.
                    for c in s[idx..].chars() {
                        self.input(c);
                    }
                    return;
                }
                self.wrapline();
            }
            self.prepare_text_destination_row();

            let columns = self.grid.columns();
            let cursor_col = self.grid.cursor.pos.col.0;
            let remaining_in_row = columns.saturating_sub(cursor_col);
            if remaining_in_row == 0 {
                for c in s[idx..].chars() {
                    self.input(c);
                }
                return;
            }

            let take = (bytes.len() - idx).min(remaining_in_row);

            // Bulk fill: when no image can clip this run, classify the target
            // cells and, if none needs wide-char cleanup, store the whole run
            // as `template | codepoint`. Splitting the scan from the fill lets
            // the compiler vectorize both, versus the branchy per-cell path.
            let mut wrote_bulk = false;
            if !has_atlas {
                let line = self.grid.cursor.pos.row;
                let row = &mut self.grid[line];
                let cells = &mut row[Column(cursor_col)..Column(cursor_col + take)];
                // Branchless fold; an early-exit any() does not vectorize.
                let needs_cleanup = cells
                    .iter()
                    .fold(false, |acc, c| acc | c.needs_wide_cleanup());
                if !needs_cleanup {
                    let src = &bytes[idx..idx + take];
                    let preserve_native_wrap = cursor_col + take == columns
                        && cells.last().is_some_and(|cell| {
                            self.native_repaint
                                .preserves_blank_wrap(*cell, src[take - 1] as char)
                        });
                    for (cell, &b) in cells.iter_mut().zip(src) {
                        *cell = crate::crosswords::square::Square::from_template(
                            template, b as char,
                        );
                    }
                    if preserve_native_wrap {
                        if let Some(cell) = cells.last_mut() {
                            cell.set_wrapline(true);
                        }
                    }
                    if template_has_extras {
                        row.has_extras = true;
                    }
                    wrote_bulk = true;
                }
            }

            if wrote_bulk {
                // The run wrote columns `cursor_col ..= cursor_col + take - 1`.
                // A full row means park on the last column with a pending wrap;
                // otherwise advance past the last written cell.
                let end = cursor_col + take;
                if end < columns {
                    self.grid.cursor.pos.col = Column(end);
                } else {
                    self.grid.cursor.pos.col = Column(columns - 1);
                    self.grid.cursor.should_wrap = true;
                }
            } else {
                for i in 0..take {
                    let c = bytes[idx + i] as char;
                    self.write_cell(c, template);
                    if self.grid.cursor.pos.col + 1 < columns {
                        self.grid.cursor.pos.col += 1;
                    } else {
                        self.grid.cursor.should_wrap = true;
                        break;
                    }
                }
            }

            let row = self.grid.cursor.pos.row;
            self.damage.damage_line(row.0 as usize);
            idx += take;
        }
    }

    #[inline]
    fn identify_terminal(&mut self, intermediate: Option<char>) {
        match intermediate {
            None => {
                trace!("Reporting primary device attributes");
                // 62: VT220, 4: sixel, 22: ANSI color. 52 tells programs such
                // as Neovim that OSC 52 copies work, so it is listed only while
                // the user allows them. Selective erase (6) is not implemented.
                let text = String::from(if self.program_clipboard_write {
                    "\x1b[?62;4;22;52c"
                } else {
                    "\x1b[?62;4;22c"
                });
                self.event_proxy
                    .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
            }
            Some('>') => {
                trace!("Reporting secondary device attributes");
                let version = version_number(env!("CARGO_PKG_VERSION"));
                let text = format!("\x1b[>0;{version};1c");
                self.event_proxy
                    .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
            }
            _ => debug!("Unsupported device attributes intermediate"),
        }
    }

    #[inline]
    fn report_version(&mut self) {
        trace!("Reporting terminal version (XTVERSION)");
        let version = env!("CARGO_PKG_VERSION");
        let text = format!("\x1bP>|Rio {version}\x1b\\");
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn set_modify_other_keys(&mut self, level: u8) {
        self.modify_other_keys = level;
    }

    #[inline]
    fn report_modify_other_keys(&mut self) {
        // The same shape as the command that sets the level, as xterm answers.
        let text = format!("\x1b[>4;{}m", self.modify_other_keys);
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn report_keyboard_mode(&mut self) {
        let current_mode = self.keyboard_mode_stack[self.keyboard_mode_idx];
        let text = format!("\x1b[?{current_mode}u");
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn push_keyboard_mode(&mut self, mode: KeyboardModes) {
        self.keyboard_mode_idx = self.keyboard_mode_idx.wrapping_add(1);
        if self.keyboard_mode_idx >= KEYBOARD_MODE_STACK_MAX_DEPTH {
            self.keyboard_mode_idx %= KEYBOARD_MODE_STACK_MAX_DEPTH;
        }
        self.keyboard_mode_stack[self.keyboard_mode_idx] = mode.bits();

        // Sync self.mode with keyboard_mode_stack
        self.mode &= !Mode::KITTY_KEYBOARD_PROTOCOL;
        self.mode |= Mode::from(mode);
    }

    #[inline]
    fn pop_keyboard_modes(&mut self, to_pop: u16) {
        // If popping more modes than we have, just clear the stack.
        if usize::from(to_pop) >= KEYBOARD_MODE_STACK_MAX_DEPTH {
            self.keyboard_mode_stack.fill(KeyboardModes::NO_MODE.bits());
            self.keyboard_mode_idx = 0;
            self.mode &= !Mode::KITTY_KEYBOARD_PROTOCOL;
            return;
        }
        for _ in 0..to_pop {
            self.keyboard_mode_stack[self.keyboard_mode_idx] =
                KeyboardModes::NO_MODE.bits();
            self.keyboard_mode_idx = self.keyboard_mode_idx.wrapping_sub(1);
            if self.keyboard_mode_idx >= KEYBOARD_MODE_STACK_MAX_DEPTH {
                self.keyboard_mode_idx %= KEYBOARD_MODE_STACK_MAX_DEPTH;
            }
        }

        // Sync self.mode with keyboard_mode_stack
        let current_mode = self.keyboard_mode_stack[self.keyboard_mode_idx];
        self.mode &= !Mode::KITTY_KEYBOARD_PROTOCOL;
        self.mode |= Mode::from(KeyboardModes::from_bits_truncate(current_mode));
    }

    #[inline]
    fn set_keyboard_mode(
        &mut self,
        mode: KeyboardModes,
        apply: KeyboardModesApplyBehavior,
    ) {
        self.set_keyboard_mode(mode.bits(), apply);
    }

    #[inline]
    fn device_status(&mut self, arg: usize) {
        trace!("Reporting device status: {}", arg);
        match arg {
            5 => {
                let text = String::from("\x1b[0n");
                self.event_proxy
                    .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
            }
            6 => {
                let (row, col) = self.reported_cursor_position();
                let text = format!("\x1b[{row};{col}R");
                self.event_proxy
                    .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
            }
            _ => debug!("unknown device status query: {}", arg),
        };
    }

    #[inline]
    fn extended_cursor_position(&mut self) {
        // DECXCPR adds the page number. The terminal has a single page.
        let (row, col) = self.reported_cursor_position();
        let text = format!("\x1b[?{row};{col};1R");
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn private_device_status(&mut self, request: usize, id: u16) {
        let text = if request == 63 {
            device_status::memory_checksum_report(id)
        } else if let Some(status) = device_status::FixedStatus::from_request(request) {
            status.report().to_owned()
        } else {
            debug!("unknown private device status query: {}", request);
            return;
        };
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn color_scheme_request(&mut self) {
        self.event_proxy
            .send_event(RioEvent::ColorSchemeRequest(self.route_id), self.window_id);
    }

    #[inline]
    fn newline(&mut self) {
        self.linefeed();

        if self.mode.contains(Mode::LINE_FEED_NEW_LINE) {
            self.carriage_return();
        }
    }

    #[inline]
    fn backspace(&mut self) {
        if self.grid.cursor.pos.col > Column(0) {
            let line = self.grid.cursor.pos.row.0 as usize;
            self.grid.cursor.pos.col -= 1;
            self.grid.cursor.should_wrap = false;
            self.damage.damage_line(line);
        }
    }

    #[inline]
    fn clear_screen(&mut self, mode: ClearMode) {
        if matches!(mode, ClearMode::All | ClearMode::Saved) {
            self.invalidate_command_actions();
            self.suspend_active_prompt_follow();
        }
        let now = std::time::Instant::now();
        let shell_clear = matches!(mode, ClearMode::All)
            && self
                .shell_clear_deadline
                .take()
                .is_some_and(|deadline| now <= deadline);
        if shell_clear {
            self.shell_clear_rehome_deadline =
                Some(now + std::time::Duration::from_secs(2));
        }
        // Some shells follow ED2 with ED3. Both are one clear transaction;
        // restoring the previous prompt during ED3 would undo the first erase.
        let shell_clear_history = matches!(mode, ClearMode::Saved)
            && self
                .shell_clear_rehome_deadline
                .is_some_and(|deadline| now <= deadline);
        if matches!(mode, ClearMode::All) {
            if let Some(active) = self.active_semantic_prompt.as_mut() {
                active.full_erase_pending = !shell_clear;
            }
        }
        if !shell_clear && !shell_clear_history {
            self.request_active_prompt_repair(matches!(
                mode,
                ClearMode::All | ClearMode::Saved
            ));
        }
        self.grid.sync_template_style();
        let bg = self.grid.template_style().bg;
        let blank = self.grid.blank_with_bg(bg);

        let screen_lines = self.grid.screen_lines();

        if matches!(mode, ClearMode::Saved) && !self.mode.contains(Mode::ALT_SCREEN) {
            self.history_just_erased = true;
        }

        match mode {
            ClearMode::Above => {
                let cursor = self.grid.cursor.pos;
                self.prepare_text_destination_row();

                // Fully clear every row above the cursor's.
                if cursor.row > 0 {
                    // Fully clear all lines before the current line.
                    self.grid.reset_region(..cursor.row);
                }

                // Clear up to the current column in the current line.
                let end = std::cmp::min(cursor.col + 1, Column(self.grid.columns()));
                self.erase_split_wide(cursor.row, end.0);
                for cell in &mut self.grid[cursor.row][..end] {
                    *cell = blank;
                }
                // The rows above the cursor's are blank by now.
                self.drop_stale_leading_spacer(Line(0));

                let range = Line(0)..=cursor.row;
                self.selection =
                    self.selection.take().filter(|s| !s.intersects_range(range));

                let columns = self.grid.columns();
                self.clip_atlas_placements(0, cursor.row.0, 0, columns);
                self.clip_atlas_placements(cursor.row.0, cursor.row.0 + 1, 0, end.0);
            }
            ClearMode::Below => {
                let cursor = self.grid.cursor.pos;
                self.prepare_text_destination_row();
                self.erase_split_wide(cursor.row, cursor.col.0);
                for cell in &mut self.grid[cursor.row][cursor.col..] {
                    *cell = blank;
                }
                self.drop_stale_leading_spacer(cursor.row);

                if (cursor.row.0 as usize) < screen_lines - 1 {
                    self.grid.reset_region((cursor.row + 1)..);
                }

                let range = cursor.row..Line(screen_lines as i32);
                self.selection =
                    self.selection.take().filter(|s| !s.intersects_range(range));

                let columns = self.grid.columns();
                self.clip_atlas_placements(
                    cursor.row.0,
                    cursor.row.0 + 1,
                    cursor.col.0,
                    columns,
                );
                self.clip_atlas_placements(
                    cursor.row.0 + 1,
                    screen_lines as i32,
                    0,
                    columns,
                );
            }
            ClearMode::All => {
                // macOS `clear` sends `CSI 3 J CSI H CSI 2 J`. Scrolling the
                // screen away here would put it straight back into the
                // history that was just erased, so erase it in place.
                let history_stays_empty = std::mem::take(&mut self.history_just_erased)
                    && self.history_size() == 0;
                if self.mode.contains(Mode::ALT_SCREEN) || history_stays_empty {
                    self.grid.reset_region(..);
                    let columns = self.grid.columns();
                    self.clip_atlas_placements(0, screen_lines as i32, 0, columns);
                } else {
                    // The viewport scrolls into history below; atlas
                    // placements are absolutely anchored and follow
                    // their content into scrollback untouched.
                    let old_offset = self.grid.display_offset();

                    self.grid.clear_viewport();

                    // Compute number of lines scrolled by clearing the viewport.
                    let lines = self.grid.display_offset().saturating_sub(old_offset);

                    self.vi_mode_cursor.pos.row = (self.vi_mode_cursor.pos.row - lines)
                        .grid_clamp(&self.grid, Boundary::Grid);
                }

                self.selection = None;
            }
            ClearMode::Saved if self.history_size() > 0 => {
                self.grid.clear_history();
                self.expire_atlas_placements();
                self.expire_kitty_placements();

                self.vi_mode_cursor.pos.row = self
                    .vi_mode_cursor
                    .pos
                    .row
                    .grid_clamp(&self.grid, Boundary::Cursor);

                self.selection = self
                    .selection
                    .take()
                    .filter(|s| !s.intersects_range(..Line(0)));
            }
            // We have no history to clear.
            ClearMode::Saved => (),
        }

        // Mark affected lines as damaged based on clear mode
        match mode {
            ClearMode::Above => {
                let cursor_row = self.grid.cursor.pos.row.0 as usize;
                for line in 0..=cursor_row {
                    self.damage.damage_line(line);
                }
            }
            ClearMode::Below => {
                let cursor_row = self.grid.cursor.pos.row.0 as usize;
                for line in cursor_row..screen_lines {
                    self.damage.damage_line(line);
                }
            }
            ClearMode::All | ClearMode::Saved => {
                self.mark_fully_damaged();
            }
        }
        if !self.graphics.kitty_placements.is_empty() {
            self.graphics.kitty_graphics_dirty = true;
        }
    }

    #[inline]
    fn clear_tabs(&mut self, mode: TabulationClearMode) {
        match mode {
            TabulationClearMode::Current => {
                self.tabs[self.grid.cursor.pos.col] = false;
            }
            TabulationClearMode::All => {
                self.tabs.clear_all();
            }
        }
    }

    #[inline]
    fn linefeed(&mut self) {
        // A PTY read can end between CR and LF while an owned context path
        // reflows. CR points at its first physical row; LF must finish the
        // same complete path, not let the next ZLE erase overwrite its tail.
        let pending_context = self.active_semantic_prompt.as_ref().and_then(|active| {
            (active.phase == ActivePromptPhase::Context
                && active.context_row_open
                && active
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.provisional_context))
            .then_some(active.id)
            .flatten()
        });
        if let Some(id) =
            pending_context.filter(|_| self.grid.cursor.pos.col == Column(0))
        {
            let lines = self.active_prompt_rows(id, false);
            if let Some(end) = self.prompt_path_end_row(&lines).map(|end| lines[end]) {
                if self.grid.cursor.pos.row < end {
                    self.damage_cursor();
                    self.grid.cursor.pos.row = end;
                    self.grid.cursor.should_wrap = false;
                }
            }
        }
        if self.semantic_command_started.is_some() {
            self.semantic_command_output_observed = true;
        }
        if let Some(active) = self.active_semantic_prompt.as_mut() {
            if active.phase == ActivePromptPhase::Context {
                active.context_row_open = false;
            }
        }
        // A wrap left pending by the last column does not follow the cursor to
        // the next row, or the next character would skip one more.
        self.grid.cursor.should_wrap = false;
        self.linefeed_inner();
    }

    #[inline]
    fn set_horizontal_tabstop(&mut self) {
        self.tabs[self.grid.cursor.pos.col] = true;
    }

    #[inline]
    fn set_hyperlink(&mut self, hyperlink: Option<Hyperlink>) {
        // OSC 8 hyperlinks live in `Grid::extras_table` after the cell
        // repack. Setting one allocates a side-table slot holding the
        // Hyperlink and stores its id on the cursor template, so every
        // subsequent cell write picks up the id via
        // `write_at_cursor`'s `template_extras_id` propagation.
        //
        // Extras slots are not reference-counted by design; a slot
        // lives until the cadence-driven `reclaim_extras` mark-and-sweep
        // finds no cell referencing it (bounded drift, see
        // `ExtrasTable::should_reclaim`). Ref-counting would free slots
        // sooner but requires Clone/Drop hooks on `Square`, taxing row
        // drops and template copies even when no extras exist; the
        // sweep costs nothing unless extras are actually allocated.
        match hyperlink {
            Some(hl) => {
                let id = self.grid.alloc_extras(crate::crosswords::square::Extras {
                    hyperlink: Some(hl),
                    ..Default::default()
                });
                self.grid.cursor.template.set_extras_id(Some(id));
                self.grid
                    .cursor
                    .template
                    .insert_cell_flag(crate::crosswords::square::CellFlags::HYPERLINK);
            }
            None => {
                self.grid.cursor.template.set_extras_id(None);
                self.grid
                    .cursor
                    .template
                    .remove_cell_flag(crate::crosswords::square::CellFlags::HYPERLINK);
            }
        }
    }

    /// Set the indexed color value.
    #[inline]
    fn set_color(&mut self, index: usize, color: ColorRgb) {
        // Damage terminal if the color changed and it's not the cursor.
        let color_arr = color.to_arr();

        if index != NamedColor::Cursor as usize && self.colors[index] != Some(color_arr) {
            self.mark_fully_damaged();
        }

        self.colors[index] = Some(color_arr);
        self.event_proxy.send_event(
            RioEvent::ColorChange(self.route_id, index, Some(color)),
            self.window_id,
        );
    }

    #[inline]
    fn reset_color(&mut self, index: usize) {
        // Damage terminal if the color changed and it's not the cursor.
        if index != NamedColor::Cursor as usize && self.colors[index].is_some() {
            self.mark_fully_damaged();
        }

        self.colors[index] = None;
        self.event_proxy.send_event(
            RioEvent::ColorChange(self.route_id, index, None),
            self.window_id,
        );
    }

    #[inline]
    fn bell(&mut self) {
        // Coalesce bursts: one bell per interval still alerts the user, while
        // a stream of BEL bytes cannot flood the UI event loop.
        let now = crate::time::Instant::now();
        if !bell_due(self.last_bell, now) {
            return;
        }
        self.last_bell = Some(now);
        self.event_proxy
            .send_event(RioEvent::Bell(self.route_id), self.window_id);
    }

    #[inline]
    fn desktop_notification(&mut self, title: String, body: String) {
        self.event_proxy.send_event(
            RioEvent::DesktopNotification { title, body },
            self.window_id,
        );
    }

    #[inline]
    fn substitute(&mut self) {
        warn!("[unimplemented] Substitute");
    }

    #[inline]
    fn clipboard_load(&mut self, clipboard: u8, terminator: &str) {
        // Output never reads the clipboard, whatever the write permission says.
        // An empty answer tells the program so, where silence left it waiting.
        // The target comes from a fixed set, never from the program's bytes.
        let target = match clipboard {
            b'c' | b'p' | b'q' | b's' | b'0'..=b'7' => char::from(clipboard),
            _ => 'c',
        };
        let text = format!("\x1b]52;{target};{terminator}");
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn put_tab(&mut self, mut count: u16) {
        // A tab after the last column is the same as a linebreak.
        if self.grid.cursor.should_wrap {
            self.wrapline();
            return;
        }

        while self.grid.cursor.pos.col < self.grid.columns() && count != 0 {
            count -= 1;

            let c = self.grid.cursor.charsets[self.active_charset].map('\t');
            let cell = self.grid.cursor_square();
            if cell.c() == '\0' {
                cell.set_c(c);
                // The cell changed even if the cursor stays put, as it does
                // on the last column, so the cursor move does not mark it.
                let row = self.grid.cursor.pos.row.0 as usize;
                self.damage.damage_line(row);
            }

            loop {
                if (self.grid.cursor.pos.col + 1) == self.grid.columns() {
                    break;
                }

                self.grid.cursor.pos.col += 1;

                if self.tabs[self.grid.cursor.pos.col] {
                    break;
                }
            }
        }
    }

    #[inline]
    fn carriage_return(&mut self) {
        let new_col = 0;
        let row = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(row);
        self.grid.cursor.pos.col = Column(new_col);
        self.grid.cursor.should_wrap = false;
    }

    #[inline]
    fn move_forward_tabs(&mut self, count: u16) {
        trace!("Moving forward {} tabs", count);
        let num_cols = self.columns();
        for _ in 0..count {
            let mut col = self.grid.cursor.pos.col;

            if col == num_cols - 1 {
                break;
            }

            for i in col.0 + 1..num_cols {
                col = Column(i);
                if self.tabs[col] {
                    break;
                }
            }

            self.grid.cursor.pos.col = col;
        }

        let line = self.grid.cursor.pos.row.0 as usize;
        self.damage.damage_line(line);
    }

    #[inline]
    fn save_cursor_position(&mut self) {
        self.grid.saved_cursor = self.grid.cursor.clone();
        self.grid.saved_origin = self.mode.contains(Mode::ORIGIN);
    }

    #[inline]
    fn restore_cursor_position(&mut self) {
        trace!("Restoring cursor position");

        self.damage_cursor();
        self.grid.cursor = self.grid.saved_cursor.clone();
        // DECRC restores origin mode with the cursor (off when nothing was
        // saved), so the restored row is read in the frame it was saved in.
        // Adapted from raphamorim/rio 1653514 (MIT).
        self.mode.set(Mode::ORIGIN, self.grid.saved_origin);
        self.damage_cursor();
    }

    #[inline]
    fn clear_line(&mut self, mode: LineClearMode) {
        // PSReadLine, Readline and ZLE commonly repaint with CR + EL after a
        // resize. At narrow sizes the editable row can share a reflowed row
        // with the terminal-owned path, so an apparently line-local erase can
        // remove the entire semantic anchor. Arm repair from the last complete
        // snapshot; reconciliation is a no-op when context/path rows remain
        // complete and therefore never overwrites an ordinary editor repaint.
        let point = self.grid.cursor.pos;
        let cursor_prompt_id = self.grid[point.row].semantic_prompt_id;
        let active_prompt_id = self
            .active_semantic_prompt
            .as_ref()
            .and_then(|active| active.id);
        // EL is also used at the end of every historical row in a native
        // repaint. Only an erase of an owned prompt row may request repair;
        // an intact context (including scrollback) needs no reconstruction.
        let follows_full_erase = matches!(mode, LineClearMode::All)
            && self
                .active_semantic_prompt
                .as_ref()
                .is_some_and(|active| active.full_erase_pending);
        if matches!(mode, LineClearMode::All) {
            if let Some(active) = self.active_semantic_prompt.as_mut() {
                active.full_erase_pending = false;
            }
        }
        // ConPTY owns its repaint coordinates. Repairing an EL fragment before
        // the subsequent native text arrives would move its destination rows.
        // Explicit editor screen-clear recovery remains a separate contract.
        if (self.resize_policy != ResizePolicy::Conpty || follows_full_erase)
            && active_prompt_id.is_some()
            && (cursor_prompt_id == active_prompt_id || follows_full_erase)
        {
            let replaces_context_start = matches!(mode, LineClearMode::All)
                && (cursor_prompt_id != active_prompt_id
                    || self.grid[point.row].semantic_prompt
                        == crate::crosswords::grid::row::SemanticPrompt::Prompt);
            self.request_active_prompt_repair(replaces_context_start);
        }
        let bg = self.grid.template_style().bg;
        let blank = self.grid.blank_with_bg(bg);
        let should_wrap = self.grid.cursor.should_wrap;

        let (left, right) = match mode {
            LineClearMode::Right if should_wrap => return,
            LineClearMode::Right => (point.col, Column(self.grid.columns())),
            LineClearMode::Left => (Column(0), point.col + 1),
            LineClearMode::All => (Column(0), Column(self.grid.columns())),
        };

        self.damage.damage_line(point.row.0 as usize);
        self.erase_split_wide(point.row, left.0);
        self.erase_split_wide(point.row, right.0);

        let row = &mut self.grid[point.row];
        for cell in &mut row[left..right] {
            *cell = blank;
        }
        self.drop_stale_leading_spacer(point.row);

        let range = self.grid.cursor.pos.row..=self.grid.cursor.pos.row;
        self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
        self.clip_atlas_placements(point.row.0, point.row.0 + 1, left.0, right.0);
        if !self.graphics.kitty_placements.is_empty() {
            self.graphics.kitty_graphics_dirty = true;
        }
    }

    #[inline]
    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        // Fallback to the last line as default.
        let bottom = bottom.unwrap_or_else(|| self.grid.screen_lines());

        if top >= bottom {
            warn!("Invalid scrolling region: ({};{})", top, bottom);
            return;
        }

        // Bottom should be included in the range, but range end is not
        // usually included. One option would be to use an inclusive
        // range, but instead we just let the open range end be 1
        // higher.
        let start = Line(top as i32 - 1);
        let end = Line(bottom as i32);

        debug!("Setting scrolling region: ({};{})", start, end);

        let screen_lines = Line(self.grid.screen_lines() as i32);
        self.scroll_region.start = std::cmp::min(start, screen_lines);
        self.scroll_region.end = std::cmp::min(end, screen_lines);
        self.goto(Line(0), Column(0));
    }

    #[inline]
    fn text_area_size_pixels(&mut self) {
        debug!("text_area_size_pixels");
        self.event_proxy.send_event(
            RioEvent::TextAreaSizeRequest(
                self.route_id,
                Arc::new(move |window_size| {
                    let height = window_size.height;
                    let width = window_size.width;
                    format!("\x1b[4;{height};{width}t")
                }),
            ),
            self.window_id,
        );
    }

    #[inline]
    fn cells_size_pixels(&mut self) {
        // https://terminalguide.namepad.de/seq/csi_st-16/
        let text = format!(
            "\x1b[6;{};{}t",
            self.graphics.cell_height, self.graphics.cell_width
        );
        debug!("cells_size_pixels {:?}", text);
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn text_area_size_chars(&mut self) {
        let text = format!(
            "\x1b[8;{};{}t",
            self.grid.screen_lines(),
            self.grid.columns()
        );
        debug!("text_area_size_chars {:?}", text);
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn screen_size_chars(&mut self) {
        // There is no way to see the monitor from here, so the answer is the
        // text area, in the `CSI 9` form that tells it apart from `CSI 18 t`.
        let text = format!(
            "\x1b[9;{};{}t",
            self.grid.screen_lines(),
            self.grid.columns()
        );
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, text), self.window_id);
    }

    #[inline]
    fn checksum_rectangle(
        &mut self,
        id: u16,
        top: u16,
        left: u16,
        bottom: u16,
        right: u16,
    ) {
        if !self.checksum_reports {
            return;
        }
        let sum = self.rectangle_checksum(top, left, bottom, right);
        self.event_proxy.send_event(
            RioEvent::PtyWrite(self.route_id, crate::ansi::checksum::report(id, sum)),
            self.window_id,
        );
    }

    #[inline]
    fn set_checksum_flags(&mut self, flags: u16) {
        if self.checksum_reports {
            self.checksum_flags = crate::ansi::checksum::ChecksumFlags::from_param(flags);
        }
    }

    #[inline]
    fn graphics_attribute(&mut self, pi: u16, pa: u16) {
        // From Xterm documentation:
        //
        // CSI ? Pi ; Pa ; Pv S
        //
        // Pi = 1 -> item is number of color registers.
        // Pi = 2 -> item is Sixel graphics geometry (in pixels).
        // Pi = 3 -> item is ReGIS graphics geometry (in pixels).
        //
        // Pa = 1 -> read attribute.
        // Pa = 2 -> reset to default.
        // Pa = 3 -> set to value in Pv.
        // Pa = 4 -> read the maximum allowed value.
        //
        // Pv is ignored by xterm except when setting (Pa == 3).
        // Pv = n <- A single integer is used for color registers.
        // Pv = width ; height <- Two integers for graphics geometry.
        //
        // xterm replies with a control sequence of the same form:
        //
        // CSI ? Pi ; Ps ; Pv S
        //
        // where Ps is the status:
        // Ps = 0 <- success.
        // Ps = 1 <- error in Pi.
        // Ps = 2 <- error in Pa.
        // Ps = 3 <- failure.
        //
        // On success, Pv represents the value read or set.

        fn generate_response(pi: u16, ps: u16, pv: &[usize]) -> String {
            use std::fmt::Write;
            let mut text = format!("\x1b[?{pi};{ps}");
            for item in pv {
                let _ = write!(&mut text, ";{item}");
            }
            text.push('S');
            text
        }

        let (ps, pv) = match pi {
            1 => {
                match pa {
                    1 => (0, &[sixel::MAX_COLOR_REGISTERS][..]), // current value is always the
                    // maximum
                    2 => (3, &[][..]), // Report unsupported
                    3 => (3, &[][..]), // Report unsupported
                    4 => (0, &[sixel::MAX_COLOR_REGISTERS][..]),
                    _ => (2, &[][..]), // Report error in Pa
                }
            }

            2 => {
                match pa {
                    1 => {
                        self.event_proxy.send_event(
                            RioEvent::TextAreaSizeRequest(
                                self.route_id,
                                Arc::new(move |window_size| {
                                    let width = window_size.width;
                                    let height = window_size.height;
                                    let graphic_dimensions = [
                                        std::cmp::min(
                                            width as usize,
                                            MAX_GRAPHIC_DIMENSIONS[0],
                                        ),
                                        std::cmp::min(
                                            height as usize,
                                            MAX_GRAPHIC_DIMENSIONS[1],
                                        ),
                                    ];

                                    let (ps, pv) = (0, &graphic_dimensions[..]);
                                    generate_response(pi, ps, pv)
                                }),
                            ),
                            self.window_id,
                        );
                        return;
                    }
                    2 => (3, &[][..]), // Report unsupported
                    3 => (3, &[][..]), // Report unsupported
                    4 => (0, &MAX_GRAPHIC_DIMENSIONS[..]),
                    _ => (2, &[][..]), // Report error in Pa
                }
            }

            3 => {
                (1, &[][..]) // Report error in Pi (ReGIS unknown)
            }

            _ => {
                (1, &[][..]) // Report error in Pi
            }
        };

        self.event_proxy.send_event(
            RioEvent::PtyWrite(self.route_id, generate_response(pi, ps, pv)),
            self.window_id,
        );
    }

    #[inline]
    fn sixel_graphic_start(&mut self, params: &Params) {
        let palette = self.graphics.sixel_shared_palette.take();
        self.graphics.sixel_parser = Some(Box::new(sixel::Parser::new(params, palette)));
    }

    #[inline]
    fn is_sixel_graphic_active(&self) -> bool {
        self.graphics.sixel_parser.is_some()
    }

    #[inline]
    fn sixel_graphic_put(&mut self, byte: u8) -> Result<(), sixel::Error> {
        if let Some(parser) = &mut self.graphics.sixel_parser {
            parser.put(byte)
        } else {
            self.sixel_graphic_reset();
            Err(sixel::Error::NonExistentParser)
        }
    }

    #[inline]
    fn sixel_graphic_reset(&mut self) {
        self.graphics.sixel_parser = None;
    }

    #[inline]
    fn sixel_graphic_finish(&mut self) {
        let parser = self.graphics.sixel_parser.take();
        if let Some(parser) = parser {
            match parser.finish() {
                // Sixel uses None to indicate traditional Sixel cursor behavior
                Ok((graphic, palette)) => {
                    self.insert_graphic(graphic, Some(palette), None)
                }
                Err(err) => warn!("Failed to parse Sixel data: {}", err),
            }
        } else {
            warn!("Failed to sixel_graphic_finish");
        }
    }

    #[inline]
    fn insert_graphic(
        &mut self,
        graphic: GraphicData,
        palette: Option<Vec<ColorRgb>>,
        cursor_movement: Option<u8>,
    ) {
        debug!(
            "insert_graphic called: id={}, {}x{}, format={:?}, cursor_movement={:?}",
            graphic.id.get(),
            graphic.width,
            graphic.height,
            graphic.color_type,
            cursor_movement
        );
        let cell_width = self.graphics.cell_width as usize;
        let cell_height = self.graphics.cell_height as usize;

        // Headless embedders never report cell dimensions; without this
        // guard the row-fill loop below would `step_by(0)` and panic.
        if cell_width == 0 || cell_height == 0 {
            return;
        }

        // Store last palette if we receive a new one, and it is shared.
        if let Some(palette) = palette {
            if !self.mode.contains(Mode::SIXEL_PRIV_PALETTE) {
                self.graphics.sixel_shared_palette = Some(palette);
            }
        }

        // Compute display dimensions without CPU pixel resampling.
        // The GPU will scale the original texture to these dimensions.
        let view_width = cell_width * self.grid.columns();
        let view_height = cell_height * self.grid.screen_lines();
        let (display_w, display_h) = graphic.compute_display_dimensions(
            cell_width,
            cell_height,
            view_width,
            view_height,
        );

        if display_w > MAX_GRAPHIC_DIMENSIONS[0] || display_h > MAX_GRAPHIC_DIMENSIONS[1]
        {
            debug!(
                "insert_graphic: display dimensions too large {}x{}, max is {:?}",
                display_w, display_h, MAX_GRAPHIC_DIMENSIONS
            );
            return;
        }

        let width = display_w as u16;
        let height = display_h as u16;

        if width == 0 || height == 0 {
            debug!("insert_graphic: zero width or height, aborting");
            return;
        }

        let mut graphic = graphic;
        graphic.display_width = Some(display_w);
        graphic.display_height = Some(display_h);

        // Calculate bytes for this graphic
        let graphic_bytes = graphic.pixels.len();

        debug!(
            "insert_graphic: image needs {} bytes, current total: {}/{}",
            graphic_bytes, self.graphics.total_bytes, self.graphics.total_limit
        );

        // Only scan the grid for used IDs when eviction is actually needed
        if self.graphics.total_bytes + graphic_bytes > self.graphics.total_limit {
            let used_ids = self.collect_used_graphic_ids();
            debug!(
                "insert_graphic: {} images currently in use in grid, need eviction",
                used_ids.len()
            );

            if !self.graphics.evict_images(graphic_bytes, &used_ids) {
                warn!(
                    "Failed to evict enough images for {} bytes, image may not display",
                    graphic_bytes
                );
                // Continue anyway - let it fail gracefully rather than silently dropping
            }
        }

        let graphic_id = self.graphics.next_id();

        debug!("insert_graphic: assigned new id {}", graphic_id.0);

        // Track this graphic's memory usage
        self.graphics.track_graphic(graphic_id, graphic_bytes);

        // If SIXEL_DISPLAY is disabled, the start of the graphic is the
        // cursor position, and the grid can be scrolled if the graphic is
        // larger than the screen. The cursor is moved to the next line
        // after the graphic.
        //
        // If it is disabled, the graphic starts at (0, 0), the grid is never
        // scrolled, and the cursor position is unmodified.

        let scrolling = !self.mode.contains(Mode::SIXEL_DISPLAY);

        // For "don't move the cursor" placements, the fill loop below
        // still linefeeds through the image rows; the position is
        // restored afterwards.
        let saved_cursor = self.grid.cursor.pos;

        let leftmost = if scrolling {
            self.grid.cursor.pos.col.0
        } else {
            0
        };

        // Anchor of the image's top row in the stable absolute space,
        // captured before the fill loop scrolls anything. DECSDM
        // (no scrolling) draws from the screen's top-left instead.
        let anchor_abs_row = self.grid.lines_evicted() as i64
            + self.history_size() as i64
            + if scrolling {
                self.grid.cursor.pos.row.0 as i64
            } else {
                0
            };

        // Advance through the image's rows: damage each covered row and
        // scroll as the image grows past the bottom margin. The
        // placement below carries the pixels; cells stay untouched
        // (DEC semantics are enforced by placement clipping instead).
        for (top, offset_y) in (0..).zip((0..height).step_by(cell_height)) {
            let line = if scrolling {
                self.grid.cursor.pos.row
            } else {
                // Check if the image is beyond the screen limit.
                if top >= self.grid.screen_lines() as i32 {
                    break;
                }

                Line(top)
            };

            self.mark_line_damaged(line);

            if scrolling && offset_y < height.saturating_sub(cell_height as u16) {
                self.linefeed();
            }
        }

        // Handle cursor movement based on cursor_movement parameter:
        // - None: Sixel (traditional behavior - move to next line after image)
        // - Some(0): Kitty C=0 (cursor stays on last row of image)
        // - Some(1): Kitty C=1 (cursor doesn't move at all)
        // Display width in cells, from the size actually drawn (the
        // requested display size, not the source pixel size).
        let graphic_columns = (width as usize).div_ceil(cell_width);

        match cursor_movement {
            None => {
                // Sixel: the fill loop left the cursor on the image's
                // last row; the column follows DEC STD 070 (image start
                // column), or mode 8452 (first column right of the
                // image). This matches foot, xterm and contour.
                if scrolling {
                    let col = if self.mode.contains(Mode::SIXEL_CURSOR_TO_THE_RIGHT) {
                        (leftmost + graphic_columns).min(self.grid.columns() - 1)
                    } else {
                        leftmost
                    };
                    self.grid.cursor.pos.col = Column(col);
                    self.grid.cursor.should_wrap = false;
                }
            }
            Some(1) => {
                // Don't move the cursor at all (kitty C=1, and the
                // OSC 1337 doNotMoveCursor=1 extension). The fill
                // loop advanced through the image rows; put the
                // cursor back where the image was requested.
                self.grid.cursor.pos = saved_cursor;
            }
            Some(2) => {
                // OSC 1337 inline image: iTerm2 leaves the cursor on
                // the image's last row, in the first column after the
                // image.
                if scrolling {
                    let col = (leftmost + graphic_columns).min(self.grid.columns() - 1);
                    self.grid.cursor.pos.col = Column(col);
                    self.grid.cursor.should_wrap = false;
                }
            }
            Some(_) => {
                // Legacy/unknown values: last row, image start column.
                if scrolling {
                    self.grid.cursor.pos.col = Column(leftmost);
                    self.grid.cursor.should_wrap = false;
                }
            }
        }

        // Record the placement: the single source of truth for where
        // this image lives on the grid. Cell fills above remain only
        // until the extras-based path is removed.
        {
            let key = rio_graphics::atlas_image_key(graphic_id.get());
            let placement_columns = (width as usize).div_ceil(cell_width);
            let placement_rows = (height as usize).div_ceil(cell_height);

            // A new image overwrites what it covers, like text does:
            // clip existing placements against its rect so a fully
            // covered predecessor drops (the recount below frees its
            // texture).
            if !self.graphics.atlas_placements.is_empty() {
                let old = std::mem::take(&mut self.graphics.atlas_placements);
                let mut next = Vec::with_capacity(old.len());
                for placement in old {
                    if placement
                        .subtract_rect(
                            anchor_abs_row,
                            anchor_abs_row + placement_rows as i64,
                            leftmost,
                            leftmost + placement_columns,
                            &mut next,
                        )
                        .is_none()
                    {
                        next.push(placement);
                    }
                }
                self.graphics.atlas_placements = next;
            }

            self.graphics
                .atlas_placements
                .push(crate::ansi::graphics::AtlasPlacement {
                    image_key: key,
                    abs_row: anchor_abs_row,
                    col: leftmost,
                    columns: placement_columns,
                    rows: placement_rows,
                    src_x: 0,
                    src_y: 0,
                    src_width: width as u32,
                    src_height: height as u32,
                    total_width: width as u32,
                    total_height: height as u32,
                    insert_cell_w: cell_width as u16,
                    insert_cell_h: cell_height as u16,
                });
            self.graphics.recount_atlas_keys();
            self.graphics.kitty_graphics_dirty = true;
        }

        // Add the graphic data to the pending queue.
        debug!(
            "insert_graphic: adding to pending queue, graphic_id={}, final size={}x{}",
            graphic_id.0, width, height
        );
        self.graphics.pending.push(GraphicData {
            id: graphic_id,
            ..graphic
        });

        // Send graphics update event
        debug!("insert_graphic: sending graphics updates");
        self.send_graphics_updates();
    }

    fn mark_kitty_image_anonymous(&mut self, image_id: u32) {
        self.graphics.mark_kitty_image_anonymous(image_id);
    }

    #[inline]
    fn store_graphic(&mut self, graphic: GraphicData) {
        // a=t: Store graphic without displaying.
        // No GPU upload here — pixel data is sent to GPU when a=p placement arrives.
        let image_id = graphic.id.get() as u32;
        debug!(
            "Storing kitty graphic: id={}, {}x{}",
            image_id, graphic.width, graphic.height
        );
        // Retransmission of an id with live placements, direct or virtual
        // (placeholder cells): refresh their grid footprint against the new
        // dimensions and push the new pixels so the display updates without
        // a re-place.
        let has_placements = self
            .graphics
            .kitty_placements
            .keys()
            .chain(self.graphics.kitty_virtual_placements.keys())
            .any(|(id, _)| *id == image_id);
        let image_width = graphic.width;
        let image_height = graphic.height;
        self.graphics.store_kitty_image(image_id, None, graphic);

        if has_placements {
            self.refresh_placements_for_image(image_id, image_width, image_height);
            self.ensure_kitty_upload(image_id);
        }
    }

    fn kitty_transmit_and_display(
        &mut self,
        graphic_data: GraphicData,
        placement: crate::ansi::kitty_graphics_protocol::PlacementRequest,
    ) {
        let image_id = graphic_data.id.get() as u32;
        debug!(
            "Kitty transmit+display: id={}, {}x{}",
            image_id, graphic_data.width, graphic_data.height
        );

        // `a=T` + `U=1` is what `kitten icat --unicode-placeholder`
        // emits: combined transmit+place where the placement is virtual.
        // Route to the virtual-placement path so only metadata is
        // registered (the application emits U+10EEEE cells itself).
        // Unlike `place_kitty_overlay`, this path doesn't push to
        // `pending_images`, so we have to do that here — otherwise the
        // GPU never sees the pixel data and the placeholder cells render
        // as blank space.
        // Like the a=t path, a retransmission with live direct
        // placements of this id must refresh their grid footprint
        // against the new dimensions.
        let image_width = graphic_data.width;
        let image_height = graphic_data.height;

        if placement.virtual_placement {
            self.graphics
                .store_kitty_image(image_id, None, graphic_data);
            self.refresh_placements_for_image(image_id, image_width, image_height);
            self.ensure_kitty_upload(image_id);
            self.place_virtual_graphic(placement);
            return;
        }

        // Store takes ownership and sets transmit_time.
        self.graphics
            .store_kitty_image(image_id, None, graphic_data);
        self.refresh_placements_for_image(image_id, image_width, image_height);

        // Place as overlay — handles GPU upload internally.
        self.place_kitty_overlay(image_id, &placement);
    }

    #[inline]
    fn place_graphic(
        &mut self,
        placement: crate::ansi::kitty_graphics_protocol::PlacementRequest,
    ) -> bool {
        debug!(
            "Kitty graphics placement: image_id={}, x={}, y={}, columns={}, rows={}, virtual={}",
            placement.image_id,
            placement.x,
            placement.y,
            placement.columns,
            placement.rows,
            placement.virtual_placement,
        );

        // `a=p` references an already transmitted image. Refuse a
        // missing image before recording placement metadata so the
        // dispatcher can return ENOENT and clients may retransmit it.
        let image_id = placement.image_id;
        if self.graphics.get_kitty_image(image_id).is_none() {
            warn!("Attempted to place non-existent kitty graphic: id={image_id}");
            return false;
        }

        // `U=1` → virtual placement: store metadata, the application
        // emits U+10EEEE placeholder cells itself. The renderer scans
        // visible cells and composites the image at those positions.
        if placement.virtual_placement {
            self.place_virtual_graphic(placement);
            // `a=t` stored the pixels without sending them to the GPU, which
            // is deferred to the first placement (the `a=p,U=1` sequence image
            // plugins emit). Without this the placeholder cells stay blank.
            self.ensure_kitty_upload(image_id);
            return true;
        }

        // Direct placement: use overlay path
        self.place_kitty_overlay(image_id, &placement);
        true
    }

    #[inline]
    fn delete_graphics(
        &mut self,
        delete: crate::ansi::kitty_graphics_protocol::DeleteRequest,
    ) {
        debug!(
            "Kitty graphics delete: action={}, image_id={}, x={}, y={}, z_index={}",
            delete.action as char, delete.image_id, delete.x, delete.y, delete.z_index
        );

        let mut overlay_changed = false;

        match delete.action {
            b'a' | b'A' => {
                // Delete overlay and virtual placements. Placeholder
                // cells must not keep rendering deleted virtual images.
                self.graphics.kitty_placements.clear();
                self.graphics.kitty_virtual_placements.clear();
                overlay_changed = true;

                if delete.delete_data {
                    // Through the shared helper so the memory budget and the
                    // textures follow the images.
                    self.graphics.delete_kitty_images(|_, _| true);
                    self.graphics.kitty_image_numbers.clear();
                }
            }
            b'i' | b'I' => {
                let image_id_to_match = delete.image_id;
                let before = self.graphics.kitty_placements.len()
                    + self.graphics.kitty_virtual_placements.len();
                if delete.placement_id != 0 {
                    self.graphics
                        .kitty_placements
                        .remove(&(image_id_to_match, delete.placement_id));
                    self.graphics
                        .kitty_virtual_placements
                        .remove(&(image_id_to_match, delete.placement_id));
                } else {
                    self.graphics
                        .kitty_placements
                        .retain(|k, _| k.0 != image_id_to_match);
                    self.graphics
                        .kitty_virtual_placements
                        .retain(|k, _| k.0 != image_id_to_match);
                }
                overlay_changed = self.graphics.kitty_placements.len()
                    + self.graphics.kitty_virtual_placements.len()
                    != before;

                if delete.delete_data {
                    self.graphics
                        .delete_kitty_images(|id, _| *id == image_id_to_match);
                }
            }
            b'c' | b'C' => {
                let cursor_pos = self.grid.cursor.pos;
                // Delete overlays intersecting cursor
                let col = cursor_pos.col.0;
                let abs_row = self.grid.lines_evicted() as i64
                    + self.history_size() as i64
                    + cursor_pos.row.0 as i64;
                let before = self.graphics.kitty_placements.len();
                self.graphics.kitty_placements.retain(|_, p| {
                    !(p.dest_col <= col
                        && col < p.dest_col + p.columns as usize
                        && p.dest_row <= abs_row
                        && abs_row < p.dest_row + p.rows as i64)
                });
                overlay_changed = self.graphics.kitty_placements.len() != before;

                if delete.delete_data {
                    self.cleanup_unused_kitty_images();
                }
            }
            b'p' | b'P' => {
                if delete.x > 0 && delete.y > 0 {
                    let col = Column((delete.x - 1) as usize);
                    let row = Line((delete.y - 1) as i32);
                    // Delete overlays at position
                    let abs_row = self.grid.lines_evicted() as i64
                        + self.history_size() as i64
                        + row.0 as i64;
                    let c = col.0;
                    let before = self.graphics.kitty_placements.len();
                    self.graphics.kitty_placements.retain(|_, p| {
                        !(p.dest_col <= c
                            && c < p.dest_col + p.columns as usize
                            && p.dest_row <= abs_row
                            && abs_row < p.dest_row + p.rows as i64)
                    });
                    overlay_changed = self.graphics.kitty_placements.len() != before;
                }

                if delete.delete_data {
                    self.cleanup_unused_kitty_images();
                }
            }
            b'x' | b'X' => {
                if delete.x > 0 {
                    let col = Column((delete.x - 1) as usize);
                    let c = col.0;
                    let before = self.graphics.kitty_placements.len();
                    self.graphics.kitty_placements.retain(|_, p| {
                        !(p.dest_col <= c && c < p.dest_col + p.columns as usize)
                    });
                    overlay_changed = self.graphics.kitty_placements.len() != before;
                }

                if delete.delete_data {
                    self.cleanup_unused_kitty_images();
                }
            }
            b'y' | b'Y' => {
                if delete.y > 0 {
                    let row = Line((delete.y - 1) as i32);
                    let abs_row = self.grid.lines_evicted() as i64
                        + self.history_size() as i64
                        + row.0 as i64;
                    let before = self.graphics.kitty_placements.len();
                    self.graphics.kitty_placements.retain(|_, p| {
                        !(p.dest_row <= abs_row && abs_row < p.dest_row + p.rows as i64)
                    });
                    overlay_changed = self.graphics.kitty_placements.len() != before;
                }

                if delete.delete_data {
                    self.cleanup_unused_kitty_images();
                }
            }
            b'z' | b'Z' => {
                let z = delete.z_index;
                let before = self.graphics.kitty_placements.len();
                self.graphics.kitty_placements.retain(|_, p| p.z_index != z);
                overlay_changed = self.graphics.kitty_placements.len() != before;

                if delete.delete_data {
                    self.cleanup_unused_kitty_images();
                }
            }
            b'n' | b'N' => {
                // Delete by image number — look up image_id from the
                // number map. Prefer the canonical `I=` channel
                // (`delete.image_number`), but fall back to `image_id`
                // for older clients that shove the number into `i=`.
                let lookup_number = if delete.image_number > 0 {
                    delete.image_number
                } else {
                    delete.image_id
                };
                if let Some(&image_id) =
                    self.graphics.kitty_image_numbers.get(&lookup_number)
                {
                    let before = self.graphics.kitty_placements.len()
                        + self.graphics.kitty_virtual_placements.len();
                    if delete.placement_id != 0 {
                        self.graphics
                            .kitty_placements
                            .remove(&(image_id, delete.placement_id));
                        self.graphics
                            .kitty_virtual_placements
                            .remove(&(image_id, delete.placement_id));
                    } else {
                        self.graphics
                            .kitty_placements
                            .retain(|k, _| k.0 != image_id);
                        self.graphics
                            .kitty_virtual_placements
                            .retain(|k, _| k.0 != image_id);
                    }
                    overlay_changed = self.graphics.kitty_placements.len()
                        + self.graphics.kitty_virtual_placements.len()
                        != before;

                    if delete.delete_data {
                        self.graphics.delete_kitty_images(|id, _| *id == image_id);
                    }
                }
            }
            b'q' | b'Q' => {
                // Delete at cell position with z-index filter
                if delete.x > 0 && delete.y > 0 {
                    let col = Column((delete.x - 1) as usize);
                    let row = Line((delete.y - 1) as i32);
                    // Delete overlays at position with z-index filter
                    let z = delete.z_index;
                    let abs_row = self.grid.lines_evicted() as i64
                        + self.history_size() as i64
                        + row.0 as i64;
                    let c = col.0;
                    let before = self.graphics.kitty_placements.len();
                    self.graphics.kitty_placements.retain(|_, p| {
                        !(p.z_index == z
                            && p.dest_col <= c
                            && c < p.dest_col + p.columns as usize
                            && p.dest_row <= abs_row
                            && abs_row < p.dest_row + p.rows as i64)
                    });
                    overlay_changed = self.graphics.kitty_placements.len() != before;
                }

                if delete.delete_data {
                    self.cleanup_unused_kitty_images();
                }
            }
            b'r' | b'R' => {
                // Delete by image ID range [x..y]
                let range_start = delete.x;
                let range_end = delete.y;
                if range_start > 0 && range_end >= range_start {
                    let before = self.graphics.kitty_placements.len();
                    self.graphics
                        .kitty_placements
                        .retain(|k, _| k.0 < range_start || k.0 > range_end);
                    overlay_changed = self.graphics.kitty_placements.len() != before;

                    if delete.delete_data {
                        self.graphics.delete_kitty_images(|id, _| {
                            *id >= range_start && *id <= range_end
                        });
                    }
                }
            }
            _ => {
                debug!(
                    "Kitty graphics delete mode '{}' not implemented",
                    delete.action as char
                );
            }
        }

        if overlay_changed {
            self.graphics.kitty_graphics_dirty = true;
            // Placement-only deletes produce no cell damage, and the
            // damage event is what drives a repaint; without this a
            // deleted image stays visible until unrelated output.
            self.mark_fully_damaged();
        }
        // `d=a` and friends keep the data of named images only.
        self.graphics.drop_unplaced_anonymous_images();
        self.send_graphics_updates();
    }

    #[inline]
    fn kitty_graphics_response(&mut self, response: String) {
        // Send response back to the terminal
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, response), self.window_id);
    }

    #[inline]
    fn xtgettcap_response(&mut self, response: String) {
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, response), self.window_id);
    }

    #[inline]
    fn glyph_protocol_response(&mut self, response: String) {
        self.event_proxy
            .send_event(RioEvent::PtyWrite(self.route_id, response), self.window_id);
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    fn glyph_register(
        &mut self,
        cp: u32,
        payload: crate::ansi::glyph_protocol::GlyphPayload,
        width: u8,
    ) -> Result<(), crate::ansi::glyph_protocol::RegisterError> {
        use crate::ansi::glyph_protocol::{is_pua, GlyphPayload, RegisterError};
        use rio_graphics::glyph::glyf_decode;
        use rio_graphics::glyph::glyph_registry::{
            GlyphRegistry, RegisterRejection, StoredPayload,
        };

        // PUA check first — callers that bypass the wire parser (direct
        // API, tests) still get the rejection without accidentally
        // allocating the registry on a doomed request.
        if !is_pua(cp) {
            return Err(RegisterError::OutOfNamespace);
        }

        // Translate a glyf_decode error into the protocol's defined
        // `reason=` codes.
        fn translate(err: glyf_decode::DecodeError) -> RegisterError {
            match err {
                glyf_decode::DecodeError::Composite => {
                    RegisterError::CompositeUnsupported
                }
                glyf_decode::DecodeError::Hinted => RegisterError::HintingUnsupported,
                glyf_decode::DecodeError::Malformed => RegisterError::MalformedPayload,
                glyf_decode::DecodeError::TooLarge => RegisterError::OutlineTooLarge,
            }
        }

        // §8.2: the outlines of one colour container must together stay
        // within `MAX_DECODED_POINTS`. Each record's point count is read
        // from its header, so this allocates nothing and decodes nothing.
        fn container_budget(glyphs: &[Vec<u8>]) -> Result<(), RegisterError> {
            let mut total = 0usize;
            for glyf in glyphs {
                total += glyf_decode::peek_point_count(glyf).map_err(translate)?;
                if total > glyf_decode::MAX_DECODED_POINTS {
                    return Err(RegisterError::OutlineTooLarge);
                }
            }
            Ok(())
        }

        // Validate the monochrome `glyf` payload at register time so a
        // bad outline produces a clear error response. For COLR
        // containers, full validation stays render-time only: re-decoding
        // every carried outline (up to 1024 per registration) on the hot
        // register path costs more than it saves, and the parser already
        // catches the common-case malformation. A structurally-broken COLR
        // payload manifests as tofu at first render rather than a
        // register-time error; that's the accepted trade-off. The one
        // register-time check containers do get is the §8.2 decoded-size
        // budget, because it exists to keep hostile payloads away from the
        // decoder's allocations.
        let (stored, upm) = match payload {
            GlyphPayload::Glyf { glyf, upm } => {
                glyf_decode::decode(&glyf).map_err(translate)?;
                (StoredPayload::Glyf { glyf }, upm)
            }
            GlyphPayload::ColrV0 { container, upm } => {
                container_budget(&container.glyphs)?;
                (
                    StoredPayload::ColrV0 {
                        glyphs: container.glyphs,
                        colr: container.colr,
                        cpal: container.cpal,
                    },
                    upm,
                )
            }
            GlyphPayload::ColrV1 { container, upm } => {
                container_budget(&container.glyphs)?;
                (
                    StoredPayload::ColrV1 {
                        glyphs: container.glyphs,
                        colr: container.colr,
                        cpal: container.cpal,
                    },
                    upm,
                )
            }
        };

        // Lazily allocate the registry — idle terminals that never see
        // Glyph Protocol traffic stay at `None` and pay nothing per
        // frame. The first allocation fires `GlyphProtocolInstalled`
        // so the frontend can wire the registry into the font library
        // exactly once per session.
        let was_uninitialised = self.glyph_registry.is_none();
        let registry = self.glyph_registry.get_or_insert_with(GlyphRegistry::new);

        let result = match registry.register_with_width(cp, stored, upm, width) {
            Ok(_evicted) => Ok(()),
            Err(RegisterRejection::OutOfNamespace) => {
                // Unreachable given the is_pua check above, but the
                // registry double-checks so the defence exists.
                Err(RegisterError::OutOfNamespace)
            }
        };

        if was_uninitialised && result.is_ok() {
            let registry = registry.clone();
            self.event_proxy.send_event(
                RioEvent::GlyphProtocolInstalled {
                    route_id: self.route_id,
                    registry,
                },
                self.window_id,
            );
        }

        // §7.3: re-registering a codepoint must repaint cells already
        // showing it — partial damage can't know which rows hold the
        // codepoint, so a register is a full-screen invalidation.
        if result.is_ok() {
            self.mark_fully_damaged();
        }

        result
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    fn glyph_clear(&mut self, cp: Option<u32>) {
        // Nothing to clear if nothing was ever registered.
        let Some(registry) = self.glyph_registry.as_ref() else {
            return;
        };
        match cp {
            None => registry.clear_all(),
            Some(cp) => registry.clear_one(cp),
        }
        // §7.3: cleared codepoints fall back to font rendering on the
        // next frame — repaint everything that might show them.
        self.mark_fully_damaged();
    }

    fn glyph_query(&mut self, cp: u32) {
        // Defer to the frontend: only it has access to both the per-
        // route registry and the FontLibrary, so only it can compute
        // the System / Glossary / Both bits accurately. The frontend
        // formats the reply and writes it back to this pane's PTY
        // asynchronously.
        self.event_proxy.send_event(
            RioEvent::GlyphProtocolQuery {
                route_id: self.route_id,
                cp,
            },
            self.window_id,
        );
    }

    #[inline]
    fn kitty_chunking_state_mut(
        &mut self,
    ) -> Option<&mut crate::ansi::kitty_graphics_protocol::KittyGraphicsState> {
        Some(&mut self.graphics.kitty_chunking_state)
    }
}

struct WorkerResizeDimensions {
    columns: usize,
    rows: usize,
    metrics: (f32, f32),
}

impl Dimensions for WorkerResizeDimensions {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.columns
    }
    fn square_width(&self) -> f32 {
        self.metrics.0
    }
    fn square_height(&self) -> f32 {
        self.metrics.1
    }
}

pub struct CrosswordsSize {
    pub columns: usize,
    pub screen_lines: usize,
    pub width: u32,
    pub height: u32,
    pub square_width: u32,
    pub square_height: u32,
}

impl CrosswordsSize {
    pub fn new(columns: usize, screen_lines: usize) -> Self {
        Self {
            columns,
            screen_lines,
            width: 0,
            height: 0,
            square_width: 0,
            square_height: 0,
        }
    }

    pub fn new_with_dimensions(
        columns: usize,
        screen_lines: usize,
        width: u32,
        height: u32,
        square_width: u32,
        square_height: u32,
    ) -> Self {
        Self {
            columns,
            screen_lines,
            width,
            height,
            square_width,
            square_height,
        }
    }
}

impl Dimensions for CrosswordsSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }

    fn square_width(&self) -> f32 {
        self.square_width as f32
    }

    fn square_height(&self) -> f32 {
        self.square_height as f32
    }
}

impl<T: EventListener> Dimensions for Crosswords<T> {
    #[inline]
    fn columns(&self) -> usize {
        self.grid.columns()
    }

    #[inline]
    fn screen_lines(&self) -> usize {
        self.grid.screen_lines()
    }

    #[inline]
    fn total_lines(&self) -> usize {
        self.grid.total_lines()
    }

    fn square_width(&self) -> f32 {
        self.graphics.cell_width
    }

    fn square_height(&self) -> f32 {
        self.graphics.cell_height
    }
}

// Additional Crosswords methods (not part of Handler trait)
impl<U: EventListener> Crosswords<U> {
    /// Place a kitty image as an overlay (not in grid cells).
    /// Used for a=T (transmit+display) and a=p (place stored image).
    fn place_kitty_overlay(
        &mut self,
        image_id: u32,
        placement: &crate::ansi::kitty_graphics_protocol::PlacementRequest,
    ) {
        // Read image data from the store (clone needed: one copy for
        // metadata/dimensions, consumed by pending push for GPU upload)
        let stored = match self.graphics.get_kitty_image(image_id) {
            Some(s) => s,
            None => {
                warn!("place_kitty_overlay: image {} not found", image_id);
                return;
            }
        };
        let mut graphic_data = stored.data.clone();

        let image_width = graphic_data.width;
        let image_height = graphic_data.height;
        if image_width == 0 || image_height == 0 {
            return;
        }

        let cell_width = self.graphics.cell_width.round() as usize;
        let cell_height = self.graphics.cell_height.round() as usize;

        if cell_width == 0 || cell_height == 0 {
            return;
        }

        // Resolve the source rectangle (kitty `x=`/`y=`/`w=`/`h=`)
        // against the image. The crop is what gets displayed; it
        // never affects where the placement lands. Both crop and
        // display size are re-resolved at render time, so these
        // values only drive the grid footprint (spans and cursor
        // movement). A crop fully outside the image still stores the
        // placement — it renders nothing and occupies no cells, and
        // can become visible after a retransmission with larger
        // dimensions.
        let (display_w, display_h) = match crate::ansi::graphics::resolve_source_rect(
            placement.x,
            placement.y,
            placement.width,
            placement.height,
            image_width,
            image_height,
        ) {
            Some((_, _, source_width, source_height)) => {
                crate::ansi::graphics::kitty_display_size(
                    source_width,
                    source_height,
                    placement.columns,
                    placement.rows,
                    cell_width,
                    cell_height,
                )
            }
            None => (0, 0),
        };

        if display_w > MAX_GRAPHIC_DIMENSIONS[0] || display_h > MAX_GRAPHIC_DIMENSIONS[1]
        {
            return;
        }

        // Set display dimensions for GPU scaling
        graphic_data.display_width = Some(display_w);
        graphic_data.display_height = Some(display_h);

        // Get transmit_time from stored image for cache invalidation
        let transmit_time = self
            .graphics
            .get_kitty_image(image_id)
            .map(|s| s.transmission_time)
            .unwrap_or_else(crate::time::Instant::now);
        graphic_data.transmit_time = transmit_time;

        // Memory is managed in store_kitty_image (eviction happens there)

        // Per the kitty spec a placement always renders at the cursor
        // position; `x=`/`y=` select the source rectangle within the
        // image, never the destination cell.
        let dest_col = self.grid.cursor.pos.col.0;
        let cursor_row = self.grid.cursor.pos.row.0;
        // Absolute row in the stable space: lines ever evicted off the
        // ring + current history + screen-relative row. Stays glued to
        // content even after scrollback saturates.
        let dest_row = self.grid.lines_evicted() as i64
            + self.history_size() as i64
            + cursor_row as i64;

        // kitty spec the `X=`/`Y=` sub-cell offset must be smaller
        // than the cell size. The stored value stays raw (a later cell
        // size change re-clamps at read time without losing the
        // original); these clamped copies only drive span derivation.
        let cell_x_offset = (placement.cell_x_offset as usize).min(cell_width - 1);
        let cell_y_offset = (placement.cell_y_offset as usize).min(cell_height - 1);

        // Compute cell-based size.
        //
        // the trick is the sub-cell offset shifts the image
        // within its first cell, so it can spill into one extra
        // row/column. Include it so cursor movement and row occupation
        // cover the full image. An invisible placement (degenerate
        // crop) occupies no cells at all.
        let (columns, rows) = if display_w == 0 || display_h == 0 {
            (0, 0)
        } else {
            let columns = if placement.columns > 0 {
                placement.columns
            } else {
                (display_w + cell_x_offset).div_ceil(cell_width) as u32
            };
            let rows = if placement.rows > 0 {
                placement.rows
            } else {
                (display_h + cell_y_offset).div_ceil(cell_height) as u32
            };
            (columns, rows)
        };

        // Create overlay placement.
        //
        // Per kitty spec, when the client doesn't supply `p=` (or sends
        // p=0) the terminal must allocate a unique internal placement_id
        // so multiple placements of the same image don't collide. Without
        // this, two `kitten icat` invocations referencing the same
        // image_id would both store at key (image_id, 0) and only the
        // last one would survive.
        let placement_id = if placement.placement_id == 0 {
            self.graphics.allocate_internal_placement_id()
        } else {
            placement.placement_id
        };
        let kitty_placement = KittyPlacement {
            image_id,
            placement_id,
            source_x: placement.x,
            source_y: placement.y,
            source_width: placement.width,
            source_height: placement.height,
            dest_col,
            dest_row,
            columns,
            rows,
            requested_columns: placement.columns,
            requested_rows: placement.rows,
            pixel_width: display_w as u32,
            pixel_height: display_h as u32,
            cell_x_offset: placement.cell_x_offset,
            cell_y_offset: placement.cell_y_offset,
            z_index: placement.z_index,
            transmit_time,
        };

        // Upload only when the texture does not already hold these pixels:
        // another placement or a virtual placement of the same image may have
        // sent them, and re-placing an image must not resend them.
        let needs_upload = !self.graphics.is_kitty_uploaded(image_id);

        self.graphics
            .kitty_placements
            .insert((image_id, placement_id), kitty_placement);
        self.graphics.kitty_graphics_dirty = true;

        // Only push pixel data when image data actually changed
        if needs_upload {
            self.graphics
                .kitty_texture_contents
                .insert(image_id, transmit_time);
            self.graphics.pending_images.push((image_id, graphic_data));
            self.send_graphics_updates();
        }

        // Handle cursor movement per kitty spec
        match placement.cursor_movement {
            0 => {
                // C=0: Move cursor to after the image
                self.advance_cursor_past_placement(dest_col, columns, rows);
            }
            1 => {
                // C=1: Don't move cursor
            }
            _ => {
                // Default: treat as C=0
                self.advance_cursor_past_placement(dest_col, columns, rows);
            }
        }
    }

    /// Refresh the grid footprint of every live placement of an image
    /// after its pixel data changed dimensions.
    pub fn refresh_placements_for_image(
        &mut self,
        image_id: u32,
        image_width: usize,
        image_height: usize,
    ) {
        let cell_w = self.graphics.cell_width.round() as usize;
        let cell_h = self.graphics.cell_height.round() as usize;
        for ((id, _), p) in self.graphics.kitty_placements.iter_mut() {
            if *id == image_id {
                p.rescale(image_width, image_height, cell_w, cell_h);
            }
        }
    }

    /// Move the cursor past a placement (`C=0`): linefeed once per
    /// occupied row so the whole image scrolls into view, then land on
    /// the image's last row at the first column after it, clamped to
    /// the grid edge. An invisible placement (zero span) leaves the
    /// cursor untouched.
    fn advance_cursor_past_placement(
        &mut self,
        dest_col: usize,
        columns: u32,
        rows: u32,
    ) {
        if rows == 0 {
            return;
        }
        for _ in 0..rows {
            self.linefeed();
        }
        if self.grid.cursor.pos.row.0 > 0 {
            self.grid.cursor.pos.row -= 1;
        }
        let col = (dest_col + columns as usize).min(self.grid.columns() - 1);
        self.grid.cursor.pos.col = Column(col);
        // Any cursor repositioning discards a pending wrap, otherwise
        // the next printed character wraps a row below the intended
        // caption position.
        self.grid.cursor.should_wrap = false;
    }

    /// Queue the stored pixels of `image_id` for the GPU unless the texture
    /// already holds them. Returns whether an upload was queued.
    fn ensure_kitty_upload(&mut self, image_id: u32) -> bool {
        if self.graphics.queue_kitty_upload(image_id) {
            self.graphics.kitty_graphics_dirty = true;
            self.send_graphics_updates();
            true
        } else {
            false
        }
    }

    /// Register a virtual placement (kitty graphics `a=p,U=1`).
    ///
    /// Per the spec, this command only declares metadata — it does NOT
    /// write any cells. The application (e.g. `kitten icat
    /// --unicode-placeholder`, see kitty's `kittens/icat/transmit.go:221`)
    /// emits the U+10EEEE placeholder cells itself as ordinary text right
    /// after this APC. The renderer scans visible cells for U+10EEEE,
    /// decodes the image_id from the foreground color and the row/col
    /// indices from the combining-mark diacritics (kitty_virtual::*), and
    /// looks up the metadata stored here to know which image to composite.
    fn place_virtual_graphic(
        &mut self,
        placement: crate::ansi::kitty_graphics_protocol::PlacementRequest,
    ) {
        use crate::ansi::graphics::VirtualPlacement;

        debug!(
            "Virtual placement: image_id={}, placement_id={}, columns={}, rows={}",
            placement.image_id, placement.placement_id, placement.columns, placement.rows
        );

        let vp = VirtualPlacement {
            image_id: placement.image_id,
            placement_id: placement.placement_id,
            columns: placement.columns,
            rows: placement.rows,
            x: placement.x,
            y: placement.y,
            width: placement.width,
            height: placement.height,
        };
        let key = (placement.image_id, placement.placement_id);
        if self.graphics.kitty_virtual_placements.len()
            >= crate::ansi::graphics::MAX_VIRTUAL_PLACEMENTS
            && !self.graphics.kitty_virtual_placements.contains_key(&key)
        {
            debug!("Virtual placement table is full; ignoring {key:?}");
            return;
        }
        self.graphics.kitty_virtual_placements.insert(key, vp);
        self.graphics.kitty_graphics_dirty = true;
    }
}

#[cfg(test)]
mod backarrow_key_tests;
#[cfg(test)]
mod color_scheme_tests;

#[cfg(test)]
mod input_color_tests;

#[cfg(test)]
mod device_status_tests;

#[cfg(test)]
mod command_actions_tests;
#[cfg(test)]
mod typed_ahead_prompt_tests;

#[cfg(test)]
mod in_band_size_reports_tests;
#[cfg(test)]
mod soft_reset_tests;

#[cfg(test)]
mod cursor_style_tests;
#[cfg(test)]
mod damage_burst_tests;
#[cfg(test)]
mod delete_chars_tests;
#[cfg(test)]
mod erase_above_tests;
#[cfg(test)]
mod kitty_upload_tests;
#[cfg(test)]
mod pending_wrap_mark_tests;
#[cfg(test)]
mod pending_wrap_reset_tests;
#[cfg(test)]
mod reflow_cursor_tests;
#[cfg(test)]
mod relative_cursor_tests;
#[cfg(test)]
mod soft_wrap_tests;
#[cfg(test)]
mod wide_pair_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crosswords::pos::{Column, Line, Pos, Side};
    use crate::crosswords::CrosswordsSize;
    use crate::event::VoidListener;

    fn make_crosswords() -> Crosswords<VoidListener> {
        let size = CrosswordsSize::new(4, 4);
        let window_id = crate::event::WindowId::from(0);
        Crosswords::new(size, CursorShape::Block, VoidListener {}, window_id, 0, 10)
    }

    fn make_prompt_crosswords(columns: usize, lines: usize) -> Crosswords<VoidListener> {
        let size = CrosswordsSize::new(columns, lines);
        let window_id = crate::event::WindowId::from(0);
        Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            20_000,
        )
    }

    #[test]
    fn recovery_activity_counts_owned_commands_once_and_survives_clear() {
        let mut terminal = make_prompt_crosswords(80, 24);
        let mut parser = crate::performer::handler::Processor::default();
        parser.advance(
            &mut terminal,
            b"\x1b]133;A;aid=11\x07\x1b]133;B\x07example\r\n\x1b]133;C\x07",
        );
        assert!(terminal.semantic_command_started.is_some());
        terminal.semantic_command_started = Some((
            Some(11),
            std::time::Instant::now() - std::time::Duration::from_secs(61),
        ));
        assert!(terminal.session_activity().running_ms >= 61_000);
        parser.advance(&mut terminal, b"done\r\n\x1b]133;D;0\x07");
        let activity = terminal.session_activity();
        assert_eq!(activity.completed_commands, 1);
        assert!(activity.longest_command_ms >= 61_000);
        parser.advance(&mut terminal, b"\x1b]133;D;0\x07\x1b[2J\x1b[3J");
        assert_eq!(terminal.session_activity().completed_commands, 1);
        assert_eq!(terminal.session_activity().running_ms, 0);
        assert_eq!(
            terminal.session_activity().execution_ms,
            activity.execution_ms
        );
    }

    #[test]
    fn command_timestamp_rejects_pre_epoch_and_invalid_components() {
        let before_epoch = std::time::UNIX_EPOCH
            .checked_sub(std::time::Duration::from_millis(1))
            .unwrap();
        assert_eq!(unix_millis_from_system_time(before_epoch), None);
        assert_eq!(
            checked_semantic_command_timestamp(0, 2026, 13, 1, 0, 0, 0),
            None
        );
        assert_eq!(
            checked_semantic_command_timestamp(0, 2026, 1, 1, 24, 0, 0),
            None
        );
        assert_eq!(
            checked_semantic_command_timestamp(0, 2025, 2, 29, 0, 0, 0),
            None
        );
        assert!(checked_semantic_command_timestamp(0, 2024, 2, 29, 0, 0, 0).is_some());
    }

    #[test]
    #[cfg(all(windows, feature = "pty"))]
    fn worker_resize_defers_geometry_and_keeps_fractional_cell_metrics() {
        let mut terminal = make_prompt_crosswords(100, 24);
        terminal.set_resize_policy(ResizePolicy::Conpty);
        let mut parser = crate::performer::handler::Processor::default();
        parser.advance(&mut terminal, b"RETAINED\r\nPROMPT");
        terminal.enable_worker_resize();
        for (columns, rows) in [(16, 10), (146, 28), (60, 8)] {
            terminal.resize(WorkerResizeDimensions {
                columns,
                rows,
                metrics: (8.5, 17.25),
            });
            // Until a successful native transaction, superseded UI requests
            // must not alter the live origin, cells, cursor, or retained history.
            assert_eq!((terminal.columns(), terminal.screen_lines()), (100, 24));
            assert_eq!(terminal.grid.history_size(), 0);
            assert_eq!(terminal.grid.cursor.pos, Pos::new(Line(1), Column(6)));
            assert_eq!(terminal.grid[Line(0)][Column(0)].c(), 'R');
            assert_eq!(
                (terminal.square_width(), terminal.square_height()),
                (8.5, 17.25)
            );
        }
        terminal.commit_worker_resize(60, 8);
        assert_eq!((terminal.columns(), terminal.screen_lines()), (60, 8));
        assert_eq!(terminal.grid.history_size(), 0);
        assert_eq!(terminal.grid[Line(0)][Column(0)].c(), 'R');
        assert_eq!(
            (terminal.square_width(), terminal.square_height()),
            (8.5, 17.25)
        );
    }

    #[test]
    #[cfg(feature = "pty")]
    fn standalone_resize_remains_synchronous_without_worker_ownership() {
        let mut terminal = make_prompt_crosswords(100, 24);
        terminal.resize(CrosswordsSize::new(60, 8));
        assert_eq!((terminal.columns(), terminal.screen_lines()), (60, 8));
        terminal.commit_worker_resize(146, 28);
        assert_eq!((terminal.columns(), terminal.screen_lines()), (60, 8));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn command_timestamp_uses_one_bounded_platform_local_instant() {
        let instant =
            std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_777_575_942_321);
        let timestamp = semantic_command_timestamp_at(instant).expect(
            "desktop local-time conversion should accept a current bounded instant",
        );

        assert_eq!(timestamp.unix_ms, 1_777_575_942_321);
        assert!((1..=12).contains(&timestamp.month));
        assert!((1..=31).contains(&timestamp.day));
        assert!(timestamp.hour <= 23);
        assert!(timestamp.minute <= 59);
        assert!(timestamp.second <= 60);
    }

    #[test]
    fn conpty_win32_input_private_mode_tracks_set_and_reset() {
        use crate::performer::handler::Processor;

        let mut terminal = make_crosswords();
        let mut processor = Processor::default();
        assert!(!terminal.mode().contains(Mode::WIN32_INPUT));

        processor.advance(&mut terminal, b"\x1b[?9001h");
        assert!(terminal.mode().contains(Mode::WIN32_INPUT));

        processor.advance(&mut terminal, b"\x1b[?9001l");
        assert!(!terminal.mode().contains(Mode::WIN32_INPUT));
    }

    fn automexia_styled_path(path: &str) -> String {
        const ROOT: &str = "\x1b[38;2;98;176;255m";
        const PARENT: &str = "\x1b[38;2;72;167;255m";
        const LEAF: &str = "\x1b[38;2;45;212;191m";
        const SEPARATOR: &str = "\x1b[38;2;88;113;141m";

        let component_count = path
            .split(['/', '\\'])
            .filter(|component| !component.is_empty())
            .count();
        let mut component_index = 0;
        let mut inside_component = false;
        let mut active_color = "";
        let mut styled = String::with_capacity(path.len() + 96);

        for character in path.chars() {
            let is_separator = matches!(character, '/' | '\\');
            let color = if is_separator {
                inside_component = false;
                SEPARATOR
            } else {
                if !inside_component {
                    component_index += 1;
                    inside_component = true;
                }
                if component_index == component_count {
                    LEAF
                } else if component_index == 1 {
                    ROOT
                } else {
                    PARENT
                }
            };
            if color != active_color {
                styled.push_str(color);
                active_color = color;
            }
            styled.push(character);
        }
        styled.push_str("\x1b[0m");
        styled
    }

    fn automexia_prompt_stream(prompt_id: u64, path: &str, command: &str) -> Vec<u8> {
        let styled_path = automexia_styled_path(path);
        format!(
            "\x1b]1337;SetUserVar=automexia_prompt_active=MQ==\x07\
             \x1b]133;A;aid={prompt_id}\x07 \r\n\
             \x1b]133;P;k=c;aid={prompt_id}\x07{styled_path}\r\n\
             \x1b]133;P;k=c;aid={prompt_id}\x07\x1b[38;2;97;231;255mλ\x1b[0m \
             \x1b]133;B\x07{command}"
        )
        .into_bytes()
    }

    fn semantic_row_text(cw: &Crosswords<VoidListener>, line: Line) -> String {
        use crate::crosswords::square::Wide;

        let mut text = String::new();
        for column in 0..cw.grid.columns() {
            let position = Pos::new(line, Column(column));
            if matches!(cw.grid[position].wide(), Wide::Spacer | Wide::LeadingSpacer) {
                continue;
            }
            text.extend(cw.grid.cell_text(position));
        }
        text.trim_end_matches(['\0', ' ']).to_string()
    }

    fn semantic_prompt_text(cw: &Crosswords<VoidListener>, prompt_id: u64) -> String {
        let history = cw.grid.history_size() as i32;
        let lines = cw.grid.screen_lines() as i32;
        (-history..lines)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt_id == Some(prompt_id))
            .map(|line| semantic_row_text(cw, line))
            .collect()
    }

    #[test]
    fn semantic_path_palette_preserves_windows_and_posix_text() {
        for path in [
            "/srv/cloud project/production",
            r"D:\workspaces\cloud project\production",
            "/home/项目/automexia terminal",
        ] {
            let styled = automexia_styled_path(path);
            assert!(styled.contains("\x1b[38;2;98;176;255m"));
            assert!(styled.contains("\x1b[38;2;72;167;255m"));
            assert!(styled.contains("\x1b[38;2;45;212;191m"));
            assert!(styled.contains("\x1b[38;2;88;113;141m"));

            let mut cw = make_prompt_crosswords(160, 12);
            let mut processor = crate::performer::handler::Processor::default();
            processor.advance(&mut cw, &automexia_prompt_stream(601, path, "echo ready"));
            let visible = semantic_prompt_text(&cw, 601);
            assert!(visible.contains(path), "semantic path changed: {visible:?}");
        }
    }

    fn logical_grid_text(cw: &Crosswords<VoidListener>) -> String {
        let history = cw.grid.history_size() as i32;
        let lines = cw.grid.screen_lines() as i32;
        (-history..lines)
            .map(Line)
            .map(|line| semantic_row_text(cw, line))
            .collect()
    }

    fn assert_resize_context_invariants(
        cw: &Crosswords<VoidListener>,
        prompt_id: u64,
        path: &str,
    ) -> String {
        use crate::crosswords::grid::row::SemanticPrompt;

        assert!(cw.grid.columns() >= 1);
        assert!(cw.grid.screen_lines() >= 1);
        assert!(cw
            .grid
            .raw
            .rows()
            .all(|row| row.inner.len() == cw.grid.columns()));
        assert!(cw.grid.cursor.pos.row >= Line(0));
        assert!(cw.grid.cursor.pos.row < Line(cw.grid.screen_lines() as i32));
        assert!(cw.grid.cursor.pos.col < Column(cw.grid.columns()));

        let history = cw.grid.history_size() as i32;
        let lines = cw.grid.screen_lines() as i32;
        let prompt_rows = (-history..lines)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt_id == Some(prompt_id))
            .collect::<Vec<_>>();
        assert!(
            !prompt_rows.is_empty(),
            "active semantic prompt disappeared"
        );
        assert_eq!(
            prompt_rows
                .iter()
                .filter(|line| cw.grid[**line].semantic_prompt == SemanticPrompt::Prompt)
                .count(),
            1,
            "the active prompt must have exactly one start row"
        );
        assert!(prompt_rows.iter().skip(1).all(|line| {
            cw.grid[*line].semantic_prompt == SemanticPrompt::PromptContinuation
        }));

        let text = semantic_prompt_text(cw, prompt_id);
        assert_eq!(
            text.matches(path).count(),
            1,
            "the complete active path must exist logically exactly once: {text:?}"
        );
        text
    }

    fn assert_resize_invariants(
        cw: &Crosswords<VoidListener>,
        prompt_id: u64,
        path: &str,
    ) {
        let text = assert_resize_context_invariants(cw, prompt_id, path);
        assert_eq!(
            text.matches('λ').count(),
            1,
            "the editable prompt tail must exist exactly once: {text:?}"
        );
    }

    // Minimum-valid simple glyph: one contour, one on-curve point.
    #[cfg(feature = "graphics")]
    fn minimal_glyf_bytes() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&1i16.to_be_bytes()); // numberOfContours
        v.extend_from_slice(&[0u8; 8]); // bounding box
        v.extend_from_slice(&0u16.to_be_bytes()); // endPtsOfContours[0]
        v.extend_from_slice(&0u16.to_be_bytes()); // instructionLength
        v.push(0x01); // flags: on-curve, no shorts
        v.extend_from_slice(&0i16.to_be_bytes()); // x delta
        v.extend_from_slice(&0i16.to_be_bytes()); // y delta
        v
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    fn glyf_payload(
        bytes: Vec<u8>,
        upm: u16,
    ) -> crate::ansi::glyph_protocol::GlyphPayload {
        crate::ansi::glyph_protocol::GlyphPayload::Glyf { glyf: bytes, upm }
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    fn registry_contains(cw: &Crosswords<VoidListener>, cp: u32) -> bool {
        cw.glyph_registry.as_ref().is_some_and(|r| r.contains(cp))
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    fn registry_len(cw: &Crosswords<VoidListener>) -> usize {
        cw.glyph_registry.as_ref().map_or(0, |r| r.len())
    }

    #[test]
    fn semantic_prompt_marks_and_navigation() {
        use crate::crosswords::grid::row::SemanticPrompt;

        let mut cw = make_crosswords();
        // Three prompts, each followed by two lines of output. The
        // 4-row screen pushes earlier prompts into scrollback.
        for prompt_id in 0..3 {
            cw.set_semantic_prompt(SemanticPrompt::Prompt, Some(prompt_id), true);
            cw.linefeed();
            cw.linefeed();
            cw.linefeed();
        }
        assert_eq!(cw.grid.history_size(), 6);
        assert_eq!(cw.grid[Line(-6)].semantic_prompt, SemanticPrompt::Prompt);
        assert_eq!(cw.grid[Line(-6)].semantic_prompt_id, Some(0));
        assert_eq!(cw.grid[Line(-3)].semantic_prompt, SemanticPrompt::Prompt);
        assert_eq!(cw.grid[Line(-3)].semantic_prompt_id, Some(1));
        assert_eq!(cw.grid[Line(0)].semantic_prompt, SemanticPrompt::Prompt);
        assert_eq!(cw.grid[Line(0)].semantic_prompt_id, Some(2));

        assert!(cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 3);
        assert!(cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 6);
        // No prompt further up: stays put.
        assert!(!cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 6);

        assert!(cw.scroll_to_prompt(true));
        assert_eq!(cw.display_offset(), 3);
        assert!(cw.scroll_to_prompt(true));
        assert_eq!(cw.display_offset(), 0);
        assert!(!cw.scroll_to_prompt(true));
        assert_eq!(cw.display_offset(), 0);
    }

    #[test]
    fn semantic_prompt_run_counts_as_one() {
        use crate::crosswords::grid::row::SemanticPrompt;

        let mut cw = make_crosswords();
        for _ in 0..6 {
            cw.linefeed();
        }
        // A three-row prompt: path and editable continuations below the start.
        cw.grid[Line(-3)].semantic_prompt = SemanticPrompt::Prompt;
        cw.grid[Line(-2)].semantic_prompt = SemanticPrompt::PromptContinuation;
        cw.grid[Line(-1)].semantic_prompt = SemanticPrompt::PromptContinuation;

        assert!(cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 3);
        assert!(!cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 3);
    }

    #[test]
    fn semantic_prompt_consecutive_starts_remain_distinct_navigation_targets() {
        use crate::crosswords::grid::row::SemanticPrompt;

        let mut cw = make_crosswords();
        for _ in 0..6 {
            cw.linefeed();
        }
        // A silent command can place the next OSC 133 `A` prompt directly
        // below the previous prompt with no ordinary output row between them.
        cw.grid[Line(-3)].set_semantic_prompt(SemanticPrompt::Prompt, Some(10));
        cw.grid[Line(-2)].set_semantic_prompt(SemanticPrompt::Prompt, Some(11));
        cw.grid[Line(-1)].set_semantic_prompt(SemanticPrompt::Prompt, Some(12));

        assert!(cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 1);
        assert!(cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 2);
        assert!(cw.scroll_to_prompt(false));
        assert_eq!(cw.display_offset(), 3);
        assert!(!cw.scroll_to_prompt(false));

        assert!(cw.scroll_to_prompt(true));
        assert_eq!(cw.display_offset(), 2);
        assert!(cw.scroll_to_prompt(true));
        assert_eq!(cw.display_offset(), 1);
    }

    #[test]
    fn semantic_prompt_navigation_is_a_noop_without_command_marks() {
        let mut cw = make_crosswords();
        for _ in 0..12 {
            cw.linefeed();
        }
        let offset = cw.display_offset();

        assert!(!cw.scroll_to_prompt(false));
        assert!(!cw.scroll_to_prompt(true));
        assert_eq!(cw.display_offset(), offset);
    }

    #[test]
    fn semantic_prompt_navigation_from_output_is_directional() {
        use crate::crosswords::grid::row::SemanticPrompt;

        let mut cw = make_crosswords();
        for prompt_id in 0..4 {
            cw.set_semantic_prompt(SemanticPrompt::Prompt, Some(prompt_id), true);
            for _ in 0..4 {
                cw.linefeed();
            }
        }

        cw.scroll_display(Scroll::Delta(6));
        assert_eq!(cw.display_offset(), 6);
        assert!(cw.scroll_to_prompt(false));
        let previous = cw.display_offset();
        assert!(previous > 6);

        cw.scroll_display(Scroll::Delta(6_i32 - previous as i32));
        assert_eq!(cw.display_offset(), 6);
        assert!(cw.scroll_to_prompt(true));
        assert!(cw.display_offset() < 6);
    }

    #[test]
    fn shell_integration_oscs_dispatch_from_raw_bytes() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = Processor::default();

        // A prompt mark, a full A/B/C/D cycle with options, and a
        // user var ("hello" in base64), bell-terminated like shells
        // emit them.
        let bytes = b"]133;A;aid=1prompt]133;Bcmd
]133;Cout
]133;D;0]1337;SetUserVar=foo=aGVsbG8=";
        processor.advance(&mut cw, bytes);

        assert_eq!(cw.grid[Line(0)].semantic_prompt, SemanticPrompt::Prompt);
        assert_eq!(cw.grid[Line(0)].semantic_prompt_id, Some(1));
        assert_eq!(
            cw.grid[Line(0)]
                .semantic_command_result
                .map(|result| result.exit_code),
            Some(Some(0))
        );
        assert_eq!(cw.grid[Line(1)].semantic_prompt, SemanticPrompt::None);
        assert_eq!(cw.user_vars.get("foo").map(String::as_str), Some("hello"));
    }

    #[test]
    fn nonempty_results_publish_stable_following_prompt_boundaries() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 10);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A;aid=1\x07one> \x1b]133;B\x07echo one\r\n\
              \x1b]133;C\x07one-output\r\n\x1b]133;D;0\x07\
              \x1b]133;A;aid=2\x07two> \x1b]133;B\x07echo two\r\n\
              \x1b]133;C\x07two-output\r\n\x1b]133;D;7\x07\
              \x1b]133;A;aid=3\x07three> ",
        );

        let rows = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt == SemanticPrompt::Prompt)
            .collect::<Vec<_>>();
        let result_ids = rows
            .iter()
            .filter_map(|line| {
                cw.grid[*line]
                    .semantic_command_result
                    .map(|result| result.id)
            })
            .collect::<Vec<_>>();
        assert_eq!(result_ids, vec![1, 2]);

        let second_boundary = rows
            .iter()
            .find(|line| cw.grid[**line].semantic_prompt_id == Some(2))
            .and_then(|line| cw.grid[*line].semantic_command_boundary)
            .expect("second prompt should bound first output");
        assert_eq!(second_boundary.source_prompt_id, Some(1));
        assert_eq!(second_boundary.result.id, 1);
        assert_eq!(second_boundary.result.exit_code, Some(0));

        let third_boundary = rows
            .iter()
            .find(|line| cw.grid[**line].semantic_prompt_id == Some(3))
            .and_then(|line| cw.grid[*line].semantic_command_boundary)
            .expect("third prompt should bound second output");
        assert_eq!(third_boundary.source_prompt_id, Some(2));
        assert_eq!(third_boundary.result.id, 2);
        assert_eq!(third_boundary.result.exit_code, Some(7));

        processor.advance(&mut cw, b"\x1b]133;A;aid=3\x07three> ");
        let repainted = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt_id == Some(3))
                    .then_some(cw.grid[line].semantic_command_boundary)
                    .flatten()
            })
            .expect("same-generation repaint must preserve the prior output boundary");
        assert_eq!(repainted, third_boundary);
    }

    #[test]
    fn shared_prompt_result_and_preceding_boundary_survive_reflow_navigation() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(96, 10);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A;aid=1\x07one> \x1b]133;B\x07echo one\r\n\
              \x1b]133;C\x07first-result-abcdefghijklmnopqrstuvwxyz\r\n\
              \x1b]133;D;0\x07\x1b]133;A;aid=2\x07two> \x1b]133;B\x07echo two\r\n\
              \x1b]133;C\x07second-result-abcdefghijklmnopqrstuvwxyz\r\n\
              \x1b]133;D;7\x07\x1b]133;A;aid=3\x07three> \x1b]133;B\x07echo three\r\n\
              \x1b]133;C\x07third-result-abcdefghijklmnopqrstuvwxyz\r\n\
              \x1b]133;D;0\x07\x1b]133;A;aid=4\x07four> \x1b]133;B\x07echo four\r\n\
              \x1b]133;C\x07fourth-result-abcdefghijklmnopqrstuvwxyz\r\n\
              \x1b]133;D;0\x07\x1b]133;A;aid=5\x07five> \x1b]133;B\x07echo five\r\n\
              \x1b]133;C\x07fifth-result-abcdefghijklmnopqrstuvwxyz\r\n\
              \x1b]133;D;0\x07\x1b]133;A;aid=6\x07six> \x1b]133;B\x07echo six\r\n\
              \x1b]133;C\x07sixth-result-abcdefghijklmnopqrstuvwxyz\r\n\
              \x1b]133;D;0\x07\x1b]133;A;aid=7\x07seven> ",
        );

        let shared_row = (-(cw.grid.history_size() as i32)
            ..cw.grid.screen_lines() as i32)
            .map(Line)
            .find(|line| {
                cw.grid[*line].semantic_prompt == SemanticPrompt::Prompt
                    && cw.grid[*line].semantic_prompt_id == Some(2)
            })
            .expect("the second prompt must be retained");
        let expected_result = cw.grid[shared_row]
            .semantic_command_result
            .expect("the second prompt owns its completed command");
        let expected_boundary = cw.grid[shared_row]
            .semantic_command_boundary
            .expect("the second prompt bounds the first command");
        assert_eq!(expected_result.id, 2);
        assert_eq!(expected_result.exit_code, Some(7));
        assert_eq!(expected_boundary.result.id, 1);
        assert_eq!(expected_boundary.result.exit_code, Some(0));

        for size in [(23, 8), (96, 10), (31, 7), (72, 9)] {
            cw.resize(CrosswordsSize::new(size.0, size.1));
            let owner = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
                .map(Line)
                .find(|line| {
                    cw.grid[*line].semantic_prompt == SemanticPrompt::Prompt
                        && cw.grid[*line].semantic_prompt_id == Some(2)
                })
                .expect("reflow must retain exactly one second-prompt owner");
            assert_eq!(
                cw.grid[owner].semantic_command_result,
                Some(expected_result)
            );
            assert_eq!(
                cw.grid[owner].semantic_command_boundary,
                Some(expected_boundary)
            );

            cw.scroll_display(Scroll::Bottom);
            assert!(cw.scroll_to_prompt(false));
            assert!(cw.scroll_to_prompt(true));
            assert_eq!(
                cw.grid[owner].semantic_command_result,
                Some(expected_result)
            );
            assert_eq!(
                cw.grid[owner].semantic_command_boundary,
                Some(expected_boundary)
            );
        }
    }

    #[test]
    fn silent_completion_does_not_publish_an_empty_result_boundary() {
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A;aid=1\x07one> \x1b]133;B\x07true\r\n\
              \x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A;aid=2\x07two> ",
        );

        let next_prompt_boundary = (-(cw.grid.history_size() as i32)
            ..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt_id == Some(2))
                    .then_some(cw.grid[line].semantic_command_boundary)
            })
            .flatten();
        assert_eq!(next_prompt_boundary, None);
        assert!(
            (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
                .map(Line)
                .any(|line| cw.grid[line]
                    .semantic_command_result
                    .is_some_and(|result| result.id == 1)),
            "silent commands still retain truthful completion metadata"
        );
    }

    #[test]
    fn result_boundary_survives_source_prompt_scrollback_eviction() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = Crosswords::new(
            CrosswordsSize::new(24, 4),
            CursorShape::Block,
            VoidListener {},
            crate::event::WindowId::from(0),
            0,
            2,
        );
        let mut processor = Processor::default();
        let mut stream = b"]133;A;aid=1one> ]133;Brun
]133;C"
            .to_vec();
        for index in 0..24 {
            stream.extend_from_slice(
                format!(
                    "overflow-{index}
"
                )
                .as_bytes(),
            );
        }
        stream.extend_from_slice(b"]133;D;7]133;A;aid=2two> ");
        processor.advance(&mut cw, &stream);

        let retained = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .collect::<Vec<_>>();
        assert!(retained.iter().all(|line| {
            cw.grid[*line].semantic_prompt_id != Some(1)
                && cw.grid[*line].semantic_command_result.is_none()
        }));
        let boundary = retained
            .into_iter()
            .find(|line| {
                cw.grid[*line].semantic_prompt == SemanticPrompt::Prompt
                    && cw.grid[*line].semantic_prompt_id == Some(2)
            })
            .and_then(|line| cw.grid[line].semantic_command_boundary)
            .expect(
                "the following prompt must retain the evicted command result boundary",
            );
        assert_eq!(boundary.source_prompt_id, Some(1));
        assert_eq!(boundary.result.id, 1);
        assert_eq!(boundary.result.exit_code, Some(7));
    }

    #[test]
    fn newline_only_output_publishes_a_result_boundary() {
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"]133;A;aid=1one> ]133;Bblank
              ]133;C

]133;D;0]133;A;aid=2two> ",
        );

        let boundary = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt_id == Some(2))
                    .then_some(cw.grid[line].semantic_command_boundary)
                    .flatten()
            })
            .expect("linefeed activity after command start is visible output");
        assert_eq!(boundary.source_prompt_id, Some(1));
        assert_eq!(boundary.result.id, 1);
    }
    #[test]
    fn bare_command_end_closes_the_latest_legacy_prompt_without_guessing_status() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A\x07cmd> \x1b]133;B\x07dir\r\nlegacy-output\r\n\x1b]133;D\x07",
        );

        let completed = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt == SemanticPrompt::Prompt)
                    .then_some(cw.grid[line].semantic_command_result)
                    .flatten()
            });
        assert_eq!(
            completed.map(|result| (result.id, result.exit_code, result.elapsed_ms)),
            Some((1, None, None)),
            "bare D must close A/B neutrally without guessed status or duration"
        );
        assert!(completed.and_then(|result| result.completed_at).is_some());
    }
    #[test]
    fn bare_command_end_closes_latest_legacy_prompt_when_optional_b_is_absent() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A\x1b\\cmd> dir\r\nlegacy-output\r\n\x1b]133;D\x1b\\",
        );

        let completed = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt == SemanticPrompt::Prompt)
                    .then_some(cw.grid[line].semantic_command_result)
                    .flatten()
            });
        assert_eq!(
            completed.map(|result| (result.id, result.exit_code, result.elapsed_ms)),
            Some((1, None, None)),
            "explicit bare D must close the newest untagged prompt even without optional B"
        );
        assert!(completed.and_then(|result| result.completed_at).is_some());
    }

    #[test]
    fn cmd_st_terminated_multiline_prompt_survives_the_following_prompt() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(100, 16);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A\x1b\\ \r\n\
              \x1b]133;P;k=c\x1b\\D:\\workspace\r\n\
              \x1b]133;P;k=c\x1b\\lambda \x1b]133;B\x1b\\\
              ls fixture\r\nlegacy-output\r\n\r\n\
              \x1b]133;D\x1b\\\x1b]133;A\x1b\\ \r\n\
              \x1b]133;P;k=c\x1b\\D:\\workspace\r\n\
              \x1b]133;P;k=c\x1b\\lambda \x1b]133;B\x1b\\",
        );

        let completed = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .filter_map(|line| {
                (cw.grid[line].semantic_prompt == SemanticPrompt::Prompt)
                    .then_some(cw.grid[line].semantic_command_result)
                    .flatten()
            })
            .collect::<Vec<_>>();
        assert_eq!(completed.len(), 1);
        assert_eq!(
            (
                completed[0].id,
                completed[0].exit_code,
                completed[0].elapsed_ms
            ),
            (1, None, None),
            "real CMD D/A ordering must preserve one neutral completion"
        );
        assert!(completed[0].completed_at.is_some());
        assert!(
            cw.semantic_command_candidate.is_some(),
            "the following editable CMD prompt must remain a completion candidate"
        );
    }

    #[test]
    fn identified_prompt_can_complete_from_fish_a_c_d_without_replacing_its_prompt() {
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A;aid=31\x07fish> echo ready\r\n\x1b]133;C\x07ready\r\n\x1b]133;D;0\x07",
        );

        let completed = (-(cw.grid.history_size() as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt_id == Some(31))
                    .then_some(cw.grid[line].semantic_command_result)
                    .flatten()
            })
            .expect("Fish A/C/D lifecycle should attach to its identified prompt");
        assert_eq!(completed.exit_code, Some(0));
        assert!(completed.elapsed_ms.is_some());
        assert!(
            completed.completed_at.is_some(),
            "an accepted real shell completion must receive one terminal-owned wall-clock identity"
        );
    }

    #[test]
    fn fish_native_prompt_markers_preserve_identified_context_and_single_completion() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        // Fish 4 emits its own unnumbered A/B after the integration's spacer,
        // then native C/D in addition to the integration event callbacks.
        let prompt = b"\x1b]1337;SetUserVar=automexia_shell_name=ZmlzaA==\x07\
                       \x1b]133;A;aid=41\x07 \r\n\x1b]133;P;k=c;aid=41\x07\
                       \x1b]133;B\x07\x1b]133;A;click_events=1\x1b\\fixture> \x1b]133;B\x1b\\";
        for split in 0..=prompt.len() {
            let mut cw = make_prompt_crosswords(80, 8);
            let mut processor = Processor::default();
            processor.advance(&mut cw, &prompt[..split]);
            processor.advance(&mut cw, &prompt[split..]);
            assert_eq!(cw.active_semantic_prompt.as_ref().unwrap().id, Some(41));
            let snapshot = cw
                .active_semantic_prompt
                .as_ref()
                .unwrap()
                .snapshot
                .as_ref()
                .unwrap();
            assert_eq!(snapshot.context_rows, 1);
            assert!(snapshot.editor_prefix_text.is_empty());
            assert_eq!(cw.grid[Line(0)].semantic_prompt, SemanticPrompt::Prompt);
            assert_eq!(
                cw.grid[Line(1)].semantic_prompt,
                SemanticPrompt::PromptContinuation
            );
            assert_eq!(semantic_row_text(&cw, Line(1)), "fixture>");
            processor.advance(
                &mut cw,
                b"\x1b]133;C;cmdline_url=false\x1b\\\x1b]133;C\x07\r\n\
                output\r\n\x1b]133;D;1\x1b\\\x1b]133;D;1\x07",
            );
            let result = cw.grid[Line(0)].semantic_command_result.unwrap();
            assert_eq!(result.exit_code, Some(1));
            assert_eq!(cw.session_activity.completed_commands, 1);
            assert_eq!(semantic_row_text(&cw, Line(2)), "output");
        }
    }

    #[test]
    fn native_prompt_start_still_owns_nonfish_and_postexecution_prompts() {
        use crate::performer::handler::Processor;

        for (shell, executed) in [("bash", false), ("fish", true)] {
            let mut cw = make_prompt_crosswords(80, 8);
            cw.user_vars
                .insert("automexia_shell_name".into(), shell.into());
            let mut processor = Processor::default();
            processor.advance(&mut cw, b"\x1b]133;A;aid=41\x07> \x1b]133;B\x07");
            if executed {
                processor.advance(&mut cw, b"\x1b]133;C\x07");
            }
            processor.advance(&mut cw, b"\x1b]133;A\x1b\\");
            assert_eq!(cw.active_semantic_prompt.as_ref().unwrap().id, None);
        }
    }

    #[test]
    fn printable_output_replacing_an_old_prompt_clears_stale_result_metadata() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A;aid=41\x07prompt> \x1b]133;B\x07old\r\n\
              \x1b]133;C\x07old-output\r\n\x1b]133;D;0\x07",
        );
        assert_eq!(cw.grid[Line(0)].semantic_prompt, SemanticPrompt::Prompt);
        assert!(cw.grid[Line(0)].semantic_command_result.is_some());

        // Real output formatters and full-screen programs can address and
        // rewrite an existing row. Once the shell command is no longer in
        // its editable prompt phase, the new text owns the row and the old
        // prompt/result identity must not remain underneath it.
        processor.advance(&mut cw, b"\x1b[1;1Hreplacement-output");

        assert_eq!(
            cw.grid[Line(0)].semantic_prompt,
            SemanticPrompt::None,
            "new output must retire the overwritten prompt marker"
        );
        assert_eq!(cw.grid[Line(0)].semantic_prompt_id, None);
        assert_eq!(
            cw.grid[Line(0)].semantic_command_result,
            None,
            "new output must not inherit an old command result"
        );
    }

    #[test]
    fn coalesced_prompt_continuations_preserve_the_current_start_at_every_fragment() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        // A native console can forward OSC markers before flushing its cursor
        // repaint. Continuation markers on that same physical row must not
        // erase the explicit start of the same active prompt generation.
        let stream = b"\x1b]133;A;aid=61\x07\x1b]133;P;k=c;aid=61\x07\
                       \x1b[2;1HC:\\fixture\r\n\x1b]133;P;k=c;aid=61\x07\
                       > \x1b]133;B\x07";
        for split in 0..=stream.len() {
            let mut cw = make_prompt_crosswords(80, 8);
            let mut processor = Processor::default();
            processor.advance(&mut cw, &stream[..split]);
            processor.advance(&mut cw, &stream[split..]);
            assert_eq!(cw.grid[Line(0)].semantic_prompt, SemanticPrompt::Prompt);
            assert_eq!(cw.grid[Line(0)].semantic_prompt_id, Some(61));
            assert_eq!(
                cw.grid[Line(1)].semantic_prompt,
                SemanticPrompt::PromptContinuation
            );
            assert_eq!(
                cw.grid[Line(2)].semantic_prompt,
                SemanticPrompt::PromptContinuation
            );
            assert_eq!(semantic_row_text(&cw, Line(1)), r"C:\fixture");
        }
    }

    #[test]
    fn coalesced_prompt_continuations_do_not_preserve_a_stale_or_foreign_start() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        for next in [
            b"\x1b]133;C\x07\x1b]133;P;k=c;aid=61\x07".as_slice(),
            b"\x1b]133;P;k=c;aid=62\x07".as_slice(),
        ] {
            let mut cw = make_prompt_crosswords(80, 8);
            let mut processor = Processor::default();
            processor.advance(&mut cw, b"\x1b]133;A;aid=61\x07");
            processor.advance(&mut cw, next);
            assert_eq!(
                cw.grid[Line(0)].semantic_prompt,
                SemanticPrompt::PromptContinuation
            );
        }
    }

    #[test]
    fn active_prompt_repaint_replaces_stale_row_identity_with_current_generation() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            b"\x1b]133;A;aid=51\x07old> \x1b]133;B\x07old\r\n\
              \x1b]133;C\x07old-output\r\n\x1b]133;D;0\x07",
        );
        assert_eq!(cw.grid[Line(0)].semantic_prompt_id, Some(51));

        // A subsequent shell can repaint its current prompt over a reused
        // screen row. Its A marker establishes the new owner before the
        // printable path/context payload arrives.
        processor.advance(&mut cw, b"\x1b[1;1H\x1b]133;A;aid=52\x07new-current-prompt");

        assert_eq!(
            cw.grid[Line(0)].semantic_prompt,
            SemanticPrompt::Prompt,
            "the explicit current A marker remains the prompt start"
        );
        assert_eq!(cw.grid[Line(0)].semantic_prompt_id, Some(52));
        assert_eq!(
            cw.grid[Line(0)].semantic_command_result,
            None,
            "a current editable prompt must never inherit completion state"
        );
    }

    #[test]
    fn resize_stress_raw_prompt_stream_survives_every_fragment_boundary() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\projects\équipe-🚀\automexia-terminal\standalone";
        let stream = automexia_prompt_stream(73, path, "echo ready");

        for split in 0..=stream.len() {
            let mut cw = make_prompt_crosswords(100, 8);
            let mut processor = Processor::default();
            processor.advance(&mut cw, &stream[..split]);
            processor.advance(&mut cw, &stream[split..]);
            assert_resize_invariants(&cw, 73, path);
            let active = cw
                .active_semantic_prompt
                .as_ref()
                .expect("prompt lifecycle should remain active");
            assert_eq!(active.id, Some(73));
            assert_eq!(active.phase, ActivePromptPhase::Input);
            assert!(active.snapshot.is_some());
        }
    }

    #[test]
    fn unix_zle_startup_resize_preserves_prompt_anchor_at_every_fragment() {
        use crate::performer::handler::Processor;

        // Native Zsh first clears its transient percent prompt, emits the
        // context, then ZLE clears below the cursor before drawing its lambda.
        // That erase precedes B, so no complete input snapshot exists yet.
        let path = "/tmp/example";
        for columns in [40, 80, 120] {
            let padding = " ".repeat(columns - 1);
            let stream = format!(
                "\x1b[1m\x1b[7m%\x1b[27m\x1b[1m\x1b[0m{padding}\r \r\
                 \x1b[0m\x1b]7;file://localhost{path}\x07\x1b]133;D;0\x07\x1b]133;A;aid=1\x07 \r\n\
                 \x1b]133;P;k=c;aid=1\x07{path}\r\n\
                 \x1b]133;P;k=c;aid=1\x07\r\x1b[0m\x1b[27m\x1b[24m\
                 \x1b[J\x1b[36mλ\x1b[39m \x1b]133;B\x07\x1b[K"
            );
            for resized in [1, 20, 80, 140] {
                for split in 0..=stream.len() {
                    let mut cw = make_prompt_crosswords(columns, 24);
                    let mut processor = Processor::default();
                    processor.advance(&mut cw, &stream.as_bytes()[..split]);
                    cw.resize(CrosswordsSize::new(resized, 18));
                    processor.advance(&mut cw, &stream.as_bytes()[split..]);
                    assert!(
                        semantic_prompt_text(&cw, 1).contains(path),
                        "ZLE startup path lost: columns={columns}, resized={resized}, split={split}, history={}, cursor={:?}, text={:?}",
                        cw.grid.history_size(), cw.grid.cursor.pos, semantic_prompt_text(&cw, 1)
                    );
                    assert_resize_invariants(&cw, 1, path);
                    assert_eq!(
                        cw.visible_rows().iter()
                            .filter(|row| row.semantic_prompt
                                == crate::crosswords::grid::row::SemanticPrompt::Prompt)
                            .count(),
                        1,
                        "startup prompt moved out of an otherwise empty viewport: columns={columns}, resized={resized}, split={split}, history={}, cursor={:?}",
                        cw.grid.history_size(), cw.grid.cursor.pos
                    );
                    assert!(cw.viewport_cursor().pos.row.0 >= 0);
                    assert!(
                        cw.viewport_cursor().pos.row.0 < cw.grid.screen_lines() as i32
                    );
                    if cw.active_prompt_follow() {
                        cw.scroll_display(Scroll::Delta(1));
                        let manual = cw.display_offset();
                        processor.advance(&mut cw, b"\x1b[?25h");
                        assert_eq!(
                            cw.display_offset(),
                            manual,
                            "manual scroll must stay authoritative"
                        );
                        assert!(!cw.active_prompt_follow());
                    }
                }
            }
        }
    }

    #[test]
    fn unix_prompt_spacer_fix_preserves_explicit_input_and_output_spaces() {
        use crate::performer::handler::Processor;

        for integrated in [false, true] {
            let mut cw = make_prompt_crosswords(80, 24);
            let mut processor = Processor::default();
            if integrated {
                processor.advance(&mut cw, b"\x1b]133;A;aid=2\x07\x1b]133;B\x07");
            }
            processor.advance(&mut cw, &[b' '; 50]);
            cw.resize(CrosswordsSize::new(20, 18));
            assert_eq!(cw.grid.cursor.pos.col, Column(10));
            assert_eq!(cw.grid.history_size() as i32 + cw.grid.cursor.pos.row.0, 2);
        }
    }

    #[test]
    fn resize_stress_fragmented_startup_interleaved_with_resizes_has_one_prompt() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let stream = automexia_prompt_stream(74, path, "");
        let sizes = [(29, 13), (3, 2), (220, 70), (17, 5), (120, 30)];

        for split in 0..=stream.len() {
            let mut cw = make_prompt_crosswords(120, 30);
            let mut processor = Processor::default();
            processor.advance(&mut cw, &stream[..split]);
            for (columns, rows) in sizes {
                cw.resize(CrosswordsSize::new(columns, rows));
            }
            processor.advance(&mut cw, &stream[split..]);
            for (columns, rows) in sizes.into_iter().rev() {
                cw.resize(CrosswordsSize::new(columns, rows));
            }
            assert!(
                semantic_prompt_text(&cw, 74).contains(path),
                "fragment split {split} lost path: {:?}; snapshot={:?}",
                semantic_prompt_text(&cw, 74),
                cw.active_semantic_prompt
                    .as_ref()
                    .and_then(|active| active.snapshot.as_ref())
                    .map(|snapshot| (
                        &snapshot.context_text,
                        snapshot.context_rows,
                        snapshot.rows.len()
                    ))
            );
            assert_resize_invariants(&cw, 74, path);
        }
    }
    #[test]
    fn resize_stress_repeated_editor_repaints_never_leave_stale_prompt_fragments() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(120, 30);
        let mut processor = Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(75, path, ""));
        let sizes = [(29, 13), (3, 2), (220, 70), (17, 5), (120, 30)];

        for iteration in 0..240 {
            let (columns, rows) = sizes[iteration % sizes.len()];
            cw.resize(CrosswordsSize::new(columns, rows));
            let repaint = if iteration % 3 == 0 {
                "\x1b[2J\x1b[H\x1b[2K\x1b[38;2;97;231;255mλ\x1b[0m "
            } else {
                "\r\x1b[2K\x1b[38;2;97;231;255mλ\x1b[0m "
            };
            processor.advance(&mut cw, repaint.as_bytes());
            assert_resize_invariants(&cw, 75, path);
        }
    }
    #[test]
    fn resize_stress_fragmented_editor_repaint_interleaved_with_resize_has_one_prompt() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let repaint = "\x1b[2J\x1b[H\x1b[2K\x1b[38;2;97;231;255mλ\x1b[0m ";
        let sizes = [(29, 13), (3, 2), (220, 70), (17, 5), (120, 30)];

        for split in 0..=repaint.len() {
            if !repaint.is_char_boundary(split) {
                continue;
            }
            let mut cw = make_prompt_crosswords(120, 30);
            let mut processor = Processor::default();
            let repaint_bytes = repaint.as_bytes();
            processor.advance(&mut cw, &automexia_prompt_stream(76, path, ""));
            processor.advance(&mut cw, &repaint_bytes[..split]);
            for (columns, rows) in sizes {
                cw.resize(CrosswordsSize::new(columns, rows));
            }
            processor.advance(&mut cw, &repaint_bytes[split..]);
            for (columns, rows) in sizes.into_iter().rev() {
                cw.resize(CrosswordsSize::new(columns, rows));
            }
            let text = semantic_prompt_text(&cw, 76);
            assert_eq!(
                text.matches('λ').count(),
                1,
                "fragmented repaint split {split} duplicated the editor: {text:?}"
            );
            assert_resize_invariants(&cw, 76, path);
        }
    }
    #[test]
    fn resize_stress_repeated_active_aid_atomically_replaces_prompt_block() {
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(120, 12);
        let mut processor = Processor::default();
        let old_path = r"D:\old\path\that\must\not\survive";
        let new_path = r"D:\new\complete\path";
        processor.advance(&mut cw, &automexia_prompt_stream(91, old_path, "old"));
        processor.advance(&mut cw, &automexia_prompt_stream(91, new_path, "new"));

        let text = semantic_prompt_text(&cw, 91);
        assert!(
            !text.contains(old_path),
            "stale prompt repaint survived: {text:?}"
        );
        assert!(
            !text.contains("old"),
            "stale editable row survived: {text:?}"
        );
        assert_resize_invariants(&cw, 91, new_path);
        assert!(text.contains("new"));
    }

    #[test]
    fn resize_stress_realistic_prompt_remains_complete_through_two_thousand_resizes() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(160, 24);
        let mut processor = Processor::default();

        processor.advance(&mut cw, &automexia_prompt_stream(1, path, "echo stable"));
        processor.advance(&mut cw, b"\x1b]133;C\x07\r\nstable\r\n\x1b]133;D;0\x07");
        let completed_before = semantic_prompt_text(&cw, 1);
        processor.advance(&mut cw, &automexia_prompt_stream(2, path, "cargo check"));

        let mut seed = 0xA17E_5EED_u64;
        let mut active_id = 2_u64;
        for iteration in 0..2_000_u64 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let (columns, lines) = match iteration {
                0 => (1, 1),
                1 => (2, 2),
                2 => (960, 270),
                _ => (
                    ((seed >> 17) as usize % 240) + 1,
                    ((seed >> 41) as usize % 64) + 1,
                ),
            };
            cw.resize(CrosswordsSize::new(columns, lines));

            if iteration % 113 == 0 {
                processor.advance(&mut cw, b"x\x08y");
            }
            if iteration != 0 && iteration % 400 == 0 {
                processor.advance(
                    &mut cw,
                    b"\x1b]133;C\x07\r\ncommand output\r\n\x1b]133;D;0\x07",
                );
                active_id += 1;
                processor.advance(
                    &mut cw,
                    &automexia_prompt_stream(active_id, path, "next command"),
                );
            }

            assert_resize_invariants(&cw, active_id, path);
        }

        cw.resize(CrosswordsSize::new(160, 30));
        assert_resize_invariants(&cw, active_id, path);
        assert_eq!(semantic_prompt_text(&cw, 1), completed_before);

        let visible = (0..cw.grid.screen_lines() as i32)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt_id == Some(active_id))
            .map(|line| semantic_row_text(&cw, line))
            .collect::<String>();
        assert!(
            visible.contains(path),
            "the complete path did not return after restoring a usable size: {visible:?}"
        );
    }

    #[test]
    fn resize_stress_preserves_non_prompt_output_while_active_prompt_reflows() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(120, 10);
        let mut processor = Processor::default();
        let markers = (0..7)
            .map(|index| format!("AUTOMEXIA-LISTING-ROW-{index}"))
            .collect::<Vec<_>>();

        for marker in &markers {
            processor.advance(&mut cw, format!("{marker}\r\n").as_bytes());
        }
        processor.advance(&mut cw, &automexia_prompt_stream(702, path, "cargo check"));

        for (columns, lines) in [(31, 3), (180, 18), (17, 2), (120, 30)] {
            cw.resize(CrosswordsSize::new(columns, lines));
            // ConPTY commonly follows a resize with cursor/mode updates. A
            // harmless PTY batch must not be interpreted as a missing prompt.
            processor.advance(&mut cw, b"\x1b[?25h");
            let logical = logical_grid_text(&cw);
            for marker in &markers {
                assert_eq!(
                    logical.matches(marker).count(),
                    1,
                    "resize to {columns}x{lines} lost or duplicated {marker}: {logical:?}"
                );
            }
        }
        let visible_rows = (0..cw.grid.screen_lines() as i32)
            .map(Line)
            .collect::<Vec<_>>();
        let last_output_row = visible_rows
            .iter()
            .position(|line| semantic_row_text(&cw, *line).contains(&markers[6]))
            .expect("the last listing row should be visible after growing");
        let prompt_start_row = visible_rows
            .iter()
            .position(|line| cw.grid[*line].semantic_prompt_id == Some(702))
            .expect("the active prompt should be visible after growing");
        assert!(
            prompt_start_row.saturating_sub(last_output_row) <= 2,
            "resize inserted a blank band between stable output and the active prompt: output row {last_output_row}, prompt row {prompt_start_row}"
        );
        assert_resize_invariants(&cw, 702, path);
    }

    #[test]
    fn resize_stress_retained_hard_lines_spaces_and_styles_match_input_journal() {
        use crate::config::colors::AnsiColor;
        use crate::performer::handler::Processor;

        fn assert_journal(cw: &Crosswords<VoidListener>, expected: &[(String, u8)]) {
            // Unlike marker concatenation, this oracle preserves hard breaks,
            // intentional blank lines and spaces crossing soft-wrap seams.
            let mut logical = Vec::new();
            let mut text = String::new();
            let mut styles = Vec::new();
            for row in cw.grid.topmost_line().0..=cw.grid.bottommost_line().0 {
                for col in 0..cw.grid.columns() {
                    let point = Pos::new(Line(row), Column(col));
                    let square = &cw.grid[point];
                    if matches!(square.wide(), Wide::Spacer | Wide::LeadingSpacer) {
                        continue;
                    }
                    for character in cw.grid.cell_text(point) {
                        text.push(character);
                        if !matches!(character, ' ' | '\0') {
                            styles.push(cw.grid.style_of(square).fg);
                        }
                    }
                }
                if !cw.grid[Line(row)][cw.grid.last_column()].wrapline() {
                    logical.push((text.trim_end_matches([' ', '\0']).to_owned(), styles));
                    text = String::new();
                    styles = Vec::new();
                }
            }
            assert!(text.is_empty(), "the journal ends with a hard newline");
            assert!(
                logical.len() >= expected.len(),
                "retained hard lines disappeared"
            );
            for (index, ((text, styles), (wanted, color))) in
                logical.iter().zip(expected).enumerate()
            {
                assert_eq!(text, wanted, "hard-line journal entry {index}");
                assert!(
                    styles
                        .iter()
                        .all(|style| *style == AnsiColor::Indexed(*color)),
                    "ANSI color changed in hard-line journal entry {index}"
                );
            }
            assert!(
                logical[expected.len()..]
                    .iter()
                    .all(|(text, _)| text.is_empty()),
                "resize resurrected text beyond the input journal"
            );
        }

        let mut cw = make_prompt_crosswords(180, 12);
        let mut processor = Processor::default();
        let mut expected = Vec::new();
        for index in 0..32 {
            let text = if index % 7 == 0 {
                String::new()
            } else {
                format!(
                    "  row-{index:02} {}  界e\u{301}  {} end",
                    "a".repeat(41),
                    "b".repeat(111)
                )
            };
            let color = (index % 6 + 1) as u8;
            let bytes = format!("\x1b[38;5;{color}m{text}\x1b[0m\r\n");
            // Fragment control sequences and UTF-8 without injecting grid state.
            for chunk in bytes.as_bytes().chunks(3) {
                processor.advance(&mut cw, chunk);
            }
            expected.push((text, color));
        }
        assert_journal(&cw, &expected);

        // Test the oracle itself: faults that substring counts or color-blind
        // snapshots miss must be rejected independently of resize's internals.
        let original_grid = cw.grid.clone();
        for fault in 0..4 {
            cw.grid = original_grid.clone();
            let first = cw.grid.topmost_line();
            match fault {
                0 => cw.grid[first + 1i32][Column(2)].set_c('X'),
                1 => {
                    let last = cw.grid.last_column();
                    cw.grid[first][last].set_wrapline(true);
                }
                2 => {
                    let mut style = cw.grid.style_of(&cw.grid[first + 1i32][Column(2)]);
                    style.fg = AnsiColor::Indexed(250);
                    let id = cw.grid.style_set.intern(style);
                    cw.grid[first + 1i32][Column(2)].set_style_id(id);
                }
                _ => cw.grid[first + 1i32][Column(1)].set_c('\0'),
            }
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    assert_journal(&cw, &expected);
                }))
                .is_err(),
                "hard-line oracle accepted fault {fault}"
            );
        }
        cw.grid = original_grid;

        let sizes = [(120, 9), (80, 20), (62, 3), (40, 16), (100, 7), (180, 40)];
        for _ in 0..8 {
            for (columns, rows) in sizes.into_iter().chain(sizes.into_iter().rev()) {
                cw.resize(CrosswordsSize::new(columns, rows));
                // Assert immediately: no subsequent PTY output or key can repair it.
                assert_journal(&cw, &expected);
                cw.scroll_display(Scroll::Top);
                assert_journal(&cw, &expected);
                cw.scroll_display(Scroll::Bottom);
                assert_journal(&cw, &expected);
            }
        }
    }

    #[test]
    fn resize_stress_screen_repaint_compacts_prompt_without_blank_band() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(120, 10);
        let mut processor = Processor::default();
        let markers = (0..7)
            .map(|index| format!("AUTOMEXIA-CONPTY-ROW-{index}"))
            .collect::<Vec<_>>();

        for marker in &markers {
            processor.advance(&mut cw, format!("{marker}\r\n").as_bytes());
        }
        processor.advance(&mut cw, &automexia_prompt_stream(703, path, "git status"));

        // This is the destructive repaint family emitted by PSReadLine and
        // ConPTY while reacting to a geometry change. Automexia restores only
        // the terminal-owned prompt block; completed output stays compact.
        cw.resize(CrosswordsSize::new(31, 3));
        processor.advance(&mut cw, b"\x1b[2J\x1b[H\x1b[2K");
        cw.resize(CrosswordsSize::new(120, 30));

        let logical = logical_grid_text(&cw);
        for marker in &markers {
            assert_eq!(
                logical.matches(marker).count(),
                1,
                "screen repaint lost or duplicated {marker}: {logical:?}"
            );
        }

        let visible_rows = (0..cw.grid.screen_lines() as i32)
            .map(Line)
            .collect::<Vec<_>>();
        let last_output_row = visible_rows
            .iter()
            .position(|line| semantic_row_text(&cw, *line).contains(&markers[6]))
            .expect("the final completed output row should return after growing");
        let prompt_start_row = visible_rows
            .iter()
            .position(|line| cw.grid[*line].semantic_prompt_id == Some(703))
            .expect("the repaired prompt should return after growing");
        assert!(
            prompt_start_row.saturating_sub(last_output_row) <= 2,
            "screen repaint left a blank band between output row {last_output_row} and prompt row {prompt_start_row}"
        );
        // The stream intentionally stops after erase; Automexia owns/restores
        // context and path, while the absent shell suffix owns the lambda.
        assert_resize_context_invariants(&cw, 703, path);
    }

    #[test]
    fn resize_stress_inactive_user_variable_completes_prompt_lifecycle() {
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(80, 8);
        let mut processor = Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(12, "/workspace", ""));
        assert!(cw.active_semantic_prompt.is_some());

        processor.advance(
            &mut cw,
            b"\x1b]1337;SetUserVar=automexia_prompt_active=MA==\x07",
        );
        assert!(cw.active_semantic_prompt.is_none());
    }

    #[test]
    fn resize_stress_shell_editor_clear_restores_terminal_owned_prompt() {
        use crate::performer::handler::Processor;

        let path =
            "D:\\workspaces\\e\u{301}quipe-\u{1f680}\\automexia-terminal\\standalone";
        let mut cw = make_prompt_crosswords(120, 12);
        let mut processor = Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(44, path, "cargo test"));

        // PSReadLine uses this clear/home/erase family while repainting after
        // SIGWINCH. It owns the editable row, but not Automexia's context/path.
        processor.advance(&mut cw, b"\x1b[2J\x1b[H\x1b[2K");

        // This deliberately ends mid-repaint. The shell owns lambda/input;
        // terminal-owned context must survive without reviving stale input.
        assert_resize_context_invariants(&cw, 44, path);
        let visible = (0..cw.grid.screen_lines() as i32)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt_id == Some(44))
            .map(|line| semantic_row_text(&cw, line))
            .collect::<String>();
        assert!(visible.contains(path));
    }

    #[test]
    fn resize_stress_history_navigation_prompt_work_is_bounded_at_deep_scrollback() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\projects\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(120, 12);
        for _ in 0..15_000 {
            cw.linefeed();
        }
        assert!(cw.grid.history_size() > 10_000);

        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            &automexia_prompt_stream(501, path, "Write-Output history-marker"),
        );

        // Up Arrow and Ctrl+R cause clear-and-repaint streams. The live prompt
        // lookup must inspect only its contiguous block/viewport, never all
        // 15,000 historical rows.
        for recalled in [
            "Write-Output history-marker",
            "cargo test -p rio-vt",
            "git status --short",
        ] {
            let repaint = format!("\r\x1b[2K\u{03bb} {recalled}");
            processor.advance(&mut cw, repaint.as_bytes());
            let (rows, inspected) = cw.active_prompt_row_lookup(501, false);
            assert!(!rows.is_empty());
            assert!(
                inspected <= cw.grid.screen_lines() + rows.len() + 2,
                "history repaint inspected {inspected} rows with {} rows of scrollback",
                cw.grid.history_size()
            );
        }
        assert_resize_invariants(&cw, 501, path);

        processor.advance(
            &mut cw,
            b"\x1b]133;C\x07\r\nhistory-result\r\n\x1b]133;D;0\x07",
        );
        let result = (-((cw.grid.history_size()) as i32)..cw.grid.screen_lines() as i32)
            .map(Line)
            .find_map(|line| {
                (cw.grid[line].semantic_prompt_id == Some(501))
                    .then_some(cw.grid[line].semantic_command_result)
                    .flatten()
            });
        assert_eq!(result.and_then(|result| result.exit_code), Some(0));
    }

    #[test]
    fn resize_stress_tiny_clear_restores_full_prompt_when_space_returns() {
        use crate::performer::handler::Processor;

        let path =
            "D:\\workspaces\\e\u{301}quipe-\u{1f680}\\automexia-terminal\\standalone";
        let mut cw = make_prompt_crosswords(140, 14);
        let mut processor = Processor::default();
        processor.advance(
            &mut cw,
            &automexia_prompt_stream(45, path, "echo resilient"),
        );

        cw.resize(CrosswordsSize::new(3, 2));
        processor.advance(
            &mut cw,
            "\x1b[2J\x1b[H\x1b[2K\x1b[38;2;97;231;255mλ\x1b[0m echo resilient".as_bytes(),
        );
        cw.resize(CrosswordsSize::new(140, 14));

        assert_resize_invariants(&cw, 45, path);
        let visible = (0..cw.grid.screen_lines() as i32)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt_id == Some(45))
            .map(|line| semantic_row_text(&cw, line))
            .collect::<String>();
        assert!(
            visible.contains(path),
            "saved logical prompt was not restored after tiny repaint: {visible:?}"
        );
    }

    #[test]
    fn resize_stress_final_resize_repairs_missing_context_without_more_pty_input() {
        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(140, 14);
        let mut processor = crate::performer::handler::Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(451, path, "echo ready"));

        let prompt_rows = cw.all_prompt_rows(451);
        let context_end = cw
            .active_semantic_prompt
            .as_ref()
            .and_then(|active| active.snapshot.as_ref())
            .and_then(|snapshot| cw.prompt_context_end_row(&prompt_rows, snapshot))
            .expect("initial terminal-owned context");
        for line in prompt_rows.into_iter().take(context_end + 1) {
            cw.grid[line].reset(&Square::default());
        }
        assert!(!semantic_prompt_text(&cw, 451).contains(path));

        // No PTY bytes follow. The final effective resize must detect the lost
        // logical block and restore it from the generation-scoped snapshot.
        cw.resize(CrosswordsSize::new(29, 13));
        assert_resize_invariants(&cw, 451, path);
        cw.resize(CrosswordsSize::new(140, 14));
        assert_resize_invariants(&cw, 451, path);
    }

    #[test]
    fn resize_stress_conpty_retained_context_uses_live_viewport_follow() {
        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(140, 14);
        cw.set_resize_policy(ResizePolicy::Conpty);
        let mut processor = crate::performer::handler::Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(453, path, ""));
        cw.resize(CrosswordsSize::new(3, 2));
        cw.resize(CrosswordsSize::new(32, 15));
        let native_cursor = cw.grid.cursor.pos;
        assert_eq!(semantic_row_text(&cw, native_cursor.row), "λ");
        processor.advance(&mut cw, b"x");
        assert_eq!(cw.grid.cursor.pos.row, native_cursor.row);
        assert_eq!(cw.grid.cursor.pos.col, native_cursor.col + 1);
        assert_eq!(semantic_row_text(&cw, native_cursor.row), "λ x");
        let visible = cw
            .visible_rows()
            .iter()
            .map(|row| {
                row.inner
                    .iter()
                    .map(|cell| cell.c())
                    .collect::<String>()
                    .trim_end_matches([' ', '\0'])
                    .to_owned()
            })
            .collect::<String>();
        assert!(
            visible.contains(path),
            "retained context returns to live viewport"
        );
        assert_eq!(visible.matches(path).count(), 1);
        assert_eq!(
            cw.viewport_cursor().pos.row,
            native_cursor.row + cw.display_offset()
        );
    }

    #[test]
    fn conpty_prompt_follow_preserves_manual_scroll_and_releases_stale_generations() {
        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        for transition in [
            "manual",
            "command",
            "reset",
            "alternate",
            "clear",
            "new-prompt",
            "vi",
        ] {
            let mut cw = make_prompt_crosswords(140, 14);
            cw.set_resize_policy(ResizePolicy::Conpty);
            let mut processor = crate::performer::handler::Processor::default();
            processor.advance(&mut cw, &automexia_prompt_stream(453, path, ""));
            cw.resize(CrosswordsSize::new(3, 2));
            assert_eq!(
                cw.display_offset(),
                0,
                "oversized context must not hide cursor"
            );
            cw.resize(CrosswordsSize::new(32, 15));
            assert!(cw.active_prompt_follow());
            let raw_cursor = cw.grid.cursor.pos;
            assert_eq!(cw.cursor().pos, raw_cursor);
            assert_eq!(
                cw.viewport_cursor().pos.row,
                raw_cursor.row + cw.display_offset()
            );
            match transition {
                "manual" => {
                    cw.scroll_display(Scroll::Delta(1));
                    let offset = cw.display_offset();
                    assert!(!cw.active_prompt_follow());
                    processor.advance(&mut cw, b"\x1b[?25h");
                    assert_eq!(cw.display_offset(), offset);
                    assert_eq!(cw.viewport_cursor().content, CursorShape::Hidden);
                    cw.scroll_display(Scroll::Bottom);
                    assert!(cw.active_prompt_follow());
                    assert_eq!(cw.grid.cursor.pos, raw_cursor);
                    continue;
                }
                "command" => processor.advance(&mut cw, b"\x1b]133;C\x07"),
                "reset" => processor.advance(&mut cw, b"\x1bc"),
                "alternate" => processor.advance(&mut cw, b"\x1b[?1049h"),
                "clear" => {
                    cw.begin_shell_clear();
                    processor.advance(&mut cw, b"\x1b[2J");
                }
                "new-prompt" => processor.advance(&mut cw, b"\x1b]133;A;aid=454\x07"),
                "vi" => {
                    let offset = cw.display_offset();
                    let rows = cw.visible_rows();
                    cw.toggle_vi_mode();
                    assert!(!cw.active_prompt_follow());
                    assert_eq!(cw.display_offset(), offset);
                    assert_eq!(cw.visible_rows(), rows);
                    assert_eq!(cw.cursor().pos.row, cw.vi_mode_cursor.pos.row + offset);
                    continue;
                }
                _ => unreachable!(),
            }
            assert!(!cw.active_prompt_follow(), "{transition}");
            assert_eq!(cw.display_offset(), 0, "{transition}");
        }
    }

    #[test]
    fn conpty_prompt_follow_preserves_unicode_source_and_rejects_incomplete_context() {
        for path in [
            "/fictional/équipe/東京/terminal-project/retained-context/development/workspace",
            "/fictional/cafe\u{301}/projects/👩‍💻/retained-context/development/workspace",
        ] {
            let mut cw = make_prompt_crosswords(140, 14);
            cw.set_resize_policy(ResizePolicy::Conpty);
            let mut parser = crate::performer::handler::Processor::default();
            parser.advance(&mut cw, &automexia_prompt_stream(456, path, ""));
            cw.resize(CrosswordsSize::new(3, 2));
            cw.resize(CrosswordsSize::new(32, 15));
            assert!(cw.active_prompt_follow());
            let raw = cw.grid.cursor.pos;
            let first = Line(-(cw.display_offset() as i32));
            let lines: Vec<_> = (first.0..raw.row.0).map(Line).collect();
            assert_eq!(cw.prompt_lines_text(&lines).trim(), path);
            let original_rows: Vec<_> = lines.iter().map(|line| cw.grid[*line].clone()).collect();
            cw.scroll_display(Scroll::Bottom);
            assert_eq!(lines.iter().map(|line| cw.grid[*line].clone()).collect::<Vec<_>>(), original_rows);
            assert_eq!(cw.grid.cursor.pos, raw);
            // A stale/corrupt generation cannot borrow another prompt's view.
            cw.grid[first].semantic_prompt_id = Some(457);
            parser.advance(&mut cw, b"\x1b[?25h");
            assert!(!cw.active_prompt_follow());
            assert_eq!(cw.display_offset(), 0);
            assert_eq!(cw.grid.cursor.pos, raw);
        }
    }

    #[test]
    fn conpty_prompt_follow_zero_scroll_retires_live_reason_and_bounds_raw_context() {
        let mut cw = make_prompt_crosswords(140, 14);
        cw.set_resize_policy(ResizePolicy::Conpty);
        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut parser = crate::performer::handler::Processor::default();
        parser.advance(&mut cw, &automexia_prompt_stream(458, path, ""));
        cw.resize(CrosswordsSize::new(3, 2));
        cw.resize(CrosswordsSize::new(32, 15));
        assert!(cw.active_prompt_follow());
        let offset = cw.display_offset();
        let rows = cw.visible_rows();
        cw.reset_damage();
        // Search entry uses the existing manual-scroll owner even for an
        // already visible match, with no source-coordinate movement.
        cw.scroll_display(Scroll::Delta(0));
        assert!(!cw.active_prompt_follow());
        assert_eq!(cw.display_offset(), offset);
        assert_eq!(cw.visible_rows(), rows);
        assert_eq!(cw.peek_damage_event(), Some(TerminalDamage::Full));
        parser.advance(&mut cw, b"\x1b]133;C\x07");
        assert_eq!(
            cw.display_offset(),
            offset,
            "search retains its manual source range"
        );

        let mut cw = make_prompt_crosswords(140, 14);
        cw.set_resize_policy(ResizePolicy::Conpty);
        parser.advance(&mut cw, &automexia_prompt_stream(459, path, ""));
        let snapshot = cw
            .active_semantic_prompt
            .as_mut()
            .unwrap()
            .snapshot
            .as_mut()
            .unwrap();
        snapshot.context_text = format!("{}{path}", " ".repeat(16 * 1024));
        cw.resize(CrosswordsSize::new(3, 2));
        cw.resize(CrosswordsSize::new(32, 15));
        assert!(
            !cw.active_prompt_follow(),
            "oversized raw context is rejected before trimming"
        );
    }

    #[test]
    fn resize_stress_conpty_final_repaint_keeps_path_and_native_editor_cursor() {
        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(140, 14);
        cw.set_resize_policy(ResizePolicy::Conpty);
        let mut processor = crate::performer::handler::Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(452, path, ""));
        assert!(cw
            .active_semantic_prompt
            .as_ref()
            .and_then(|active| active.snapshot.as_ref())
            .is_some());

        cw.resize(CrosswordsSize::new(3, 2));
        cw.resize(CrosswordsSize::new(32, 15));
        let retained_history: Vec<_> = (cw.grid.topmost_line().0..0)
            .map(|row| cw.grid[Line(row)].clone())
            .collect();
        // A destructive repaint follows the final geometry. Its longer tail
        // differs from the retained source: fallback must not rewrite input.
        // The console cursor is near the top after its smaller buffer dropped
        // the leading path rows. This is not an editor-issued full clear.
        processor.advance(
            &mut cw,
            "\x1b[?25l\x1b[H\x1b[2Kterminal\\standalone\r\n\x1b[2Kλ \x1b[J\x1b[?25h"
                .as_bytes(),
        );
        let native_cursor = Pos::new(Line(1), Column(2));
        assert_eq!(cw.grid.cursor.pos, native_cursor);
        assert_eq!(semantic_row_text(&cw, native_cursor.row), "λ");
        processor.advance(&mut cw, b"x");
        assert_eq!(cw.grid.cursor.pos, Pos::new(Line(1), Column(3)));
        assert_eq!(semantic_row_text(&cw, native_cursor.row), "λ x");
        assert_eq!(
            (cw.grid.topmost_line().0..0)
                .map(|row| cw.grid[Line(row)].clone())
                .collect::<Vec<_>>(),
            retained_history,
            "unsafe reconstruction must preserve retained source history"
        );
        assert!(
            !cw.active_prompt_follow(),
            "incomplete context uses native fallback"
        );
        let viewport_cursor = cw.viewport_cursor();
        assert_eq!(viewport_cursor.pos, cw.grid.cursor.pos);
        let visible = cw.visible_rows();
        let input = visible[viewport_cursor.pos.row.0 as usize]
            .inner
            .iter()
            .map(|cell| cell.c())
            .collect::<String>();
        assert_eq!(input.trim_end_matches([' ', '\0']), "λ x");
    }

    #[test]
    fn resize_stress_line_editor_erase_restores_path_after_tiny_reflow() {
        use crate::performer::handler::Processor;

        let path = r"D:\workspaces\organizations\example-team\terminal-project\automexia-terminal\standalone";
        let mut cw = make_prompt_crosswords(140, 14);
        let mut processor = Processor::default();
        processor.advance(&mut cw, &automexia_prompt_stream(46, path, "git status"));

        // PowerShell/PSReadLine uses CR + EL during its SIGWINCH repaint. At
        // this geometry the cursor and path share a compact reflowed surface.
        cw.resize(CrosswordsSize::new(3, 2));
        processor.advance(&mut cw, b"\r\x1b[2K");
        cw.resize(CrosswordsSize::new(140, 14));
        processor.advance(&mut cw, b"\x1b[0K");

        assert_resize_invariants(&cw, 46, path);
        let visible = (0..cw.grid.screen_lines() as i32)
            .map(Line)
            .filter(|line| cw.grid[*line].semantic_prompt_id == Some(46))
            .map(|line| semantic_row_text(&cw, line))
            .collect::<String>();
        assert!(
            visible.contains(path),
            "line-editor repaint lost the terminal-owned path: {visible:?}"
        );
    }

    #[test]
    fn resize_stress_preserves_user_scrollback_follow_policy() {
        use crate::performer::handler::Processor;

        let mut cw = make_prompt_crosswords(40, 6);
        let mut processor = Processor::default();
        for line in 0..30 {
            processor.advance(&mut cw, format!("history-{line}\r\n").as_bytes());
        }
        assert!(cw.grid.history_size() > 10);

        cw.scroll_display(Scroll::Delta(8));
        assert!(cw.display_offset() > 0);
        cw.resize(CrosswordsSize::new(17, 4));
        assert!(
            cw.display_offset() > 0,
            "resize must not force a user who is reading history to the bottom"
        );

        cw.scroll_display(Scroll::Bottom);
        cw.resize(CrosswordsSize::new(80, 12));
        assert_eq!(
            cw.display_offset(),
            0,
            "a viewport already following the cursor must keep following it"
        );
    }

    #[test]
    fn semantic_prompt_metadata_invalidates_incremental_snapshot() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::event::TerminalDamage;
        use crate::performer::handler::Processor;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut visible = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        cw.snapshot_visible(
            &TerminalDamage::Full,
            40,
            &mut visible,
            &mut styles,
            &mut extras,
        );
        assert_eq!(visible[0].semantic_prompt, SemanticPrompt::None);
        assert!(!cw.grid[Line(0)].dirty);

        let mut processor = Processor::default();
        processor.advance(&mut cw, b"\x1b]133;A;aid=7\x07");
        assert!(cw.grid[Line(0)].dirty);

        cw.snapshot_visible(
            &TerminalDamage::Noop,
            40,
            &mut visible,
            &mut styles,
            &mut extras,
        );
        assert_eq!(visible[0].semantic_prompt, SemanticPrompt::Prompt);
        assert_eq!(visible[0].semantic_prompt_id, Some(7));
    }

    #[test]
    fn noop_snapshot_reuses_the_resident_style_table() {
        use crate::config::colors::{AnsiColor, NamedColor};
        use crate::crosswords::style::{Style, StyleFlags};
        use crate::event::TerminalDamage;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut visible = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        cw.snapshot_visible(
            &TerminalDamage::Full,
            40,
            &mut visible,
            &mut styles,
            &mut extras,
        );
        let resident_len = styles.len();

        // Interning a style alone changes no visible row. A UI/cursor frame
        // should therefore retain the already materialized snapshot instead
        // of copying the live style table again.
        cw.grid.style_set.intern(Style {
            fg: AnsiColor::Named(NamedColor::Red),
            bg: AnsiColor::Named(NamedColor::Background),
            underline_color: None,
            flags: StyleFlags::BOLD,
        });
        cw.snapshot_visible(
            &TerminalDamage::Noop,
            40,
            &mut visible,
            &mut styles,
            &mut extras,
        );
        assert_eq!(styles.len(), resident_len);
    }

    #[test]
    fn grid_iterator_survives_narrow_rows() {
        let mut cw = make_crosswords();
        for _ in 0..6 {
            cw.linefeed();
        }
        // History rows keep their old length across column growth;
        // simulate one narrower than the grid (#1713).
        cw.grid[Line(-2)].inner.truncate(2);
        let start = Pos::new(Line(-3), Column(0));
        // Must not panic; may end early at the narrow row.
        let _ = cw.grid.iter_from(start).count();

        // A stale position beyond the grid's history must end the
        // iteration instead of panicking.
        let stale = Pos::new(Line(-40), Column(0));
        assert_eq!(cw.grid.iter_from(stale).count(), 0);
    }

    #[test]
    fn user_vars_are_stored() {
        let mut cw = make_crosswords();
        assert!(cw.user_vars.is_empty());
        cw.set_user_var("k".to_string(), "v".to_string());
        cw.set_user_var("k".to_string(), "v2".to_string());
        assert_eq!(cw.user_vars.get("k").map(String::as_str), Some("v2"));
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_registry_is_none_until_first_register() {
        let cw = make_crosswords();
        assert!(cw.glyph_registry.is_none());
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_populates_registry() {
        let mut cw = make_crosswords();

        let glyf = minimal_glyf_bytes();
        // E0A0 is the Powerline branch codepoint — in basic PUA.
        let res = Handler::glyph_register(&mut cw, 0xE0A0, glyf_payload(glyf, 1000), 1);
        assert!(res.is_ok());
        assert!(cw.glyph_registry.is_some());
        assert!(registry_contains(&cw, 0xE0A0));
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_rejects_non_pua() {
        use crate::ansi::glyph_protocol::RegisterError;
        let mut cw = make_crosswords();

        // 0x61 is 'a' — not in PUA. Registry must refuse.
        let res = Handler::glyph_register(
            &mut cw,
            0x61,
            glyf_payload(minimal_glyf_bytes(), 1000),
            1,
        );
        assert_eq!(res, Err(RegisterError::OutOfNamespace));
        assert!(cw.glyph_registry.is_none());
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_rejects_hinted_payload() {
        use crate::ansi::glyph_protocol::RegisterError;
        let mut cw = make_crosswords();

        let mut v = Vec::new();
        v.extend_from_slice(&1i16.to_be_bytes());
        v.extend_from_slice(&[0u8; 8]);
        v.extend_from_slice(&0u16.to_be_bytes()); // endPts[0]
        v.extend_from_slice(&1u16.to_be_bytes()); // instructionLength = 1
        v.push(0x00); // the instruction
        v.push(0x01); // on-curve flag
        v.extend_from_slice(&0i16.to_be_bytes());
        v.extend_from_slice(&0i16.to_be_bytes());

        let res = Handler::glyph_register(&mut cw, 0xE0A0, glyf_payload(v, 1000), 1);
        assert_eq!(res, Err(RegisterError::HintingUnsupported));
        // Decode failed before the registry was touched, so it stays
        // uninitialised.
        assert!(cw.glyph_registry.is_none());
    }

    // A simple glyph declaring `n` points in a few wire bytes: the §8.2
    // decode-amplification payload. Runs stay at 255 points because
    // `read-fonts` keeps its repeat counter in a `u8`.
    #[cfg(feature = "graphics")]
    fn dense_glyf_bytes(n: usize) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&1i16.to_be_bytes()); // numberOfContours
        v.extend_from_slice(&[0u8; 8]); // bounding box
        v.extend_from_slice(&((n - 1) as u16).to_be_bytes()); // endPtsOfContours
        v.extend_from_slice(&0u16.to_be_bytes()); // instructionLength
        let flag = 0x01 | 0x08 | 0x10 | 0x20; // on-curve|repeat|x-same|y-same
        let mut left = n;
        while left > 0 {
            let run = left.min(255);
            v.push(flag);
            v.push((run - 1) as u8);
            left -= run;
        }
        v
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_rejects_oversized_outline() {
        use crate::ansi::glyph_protocol::RegisterError;
        use rio_graphics::glyph::glyf_decode::MAX_DECODED_POINTS;
        let mut cw = make_crosswords();

        let v = dense_glyf_bytes(MAX_DECODED_POINTS + 1);
        let res = Handler::glyph_register(&mut cw, 0xE0A0, glyf_payload(v, 1000), 1);
        assert_eq!(res, Err(RegisterError::OutlineTooLarge));
        // Rejected before the registry was touched.
        assert!(cw.glyph_registry.is_none());
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_accepts_outline_at_budget() {
        use rio_graphics::glyph::glyf_decode::MAX_DECODED_POINTS;
        let mut cw = make_crosswords();

        let v = dense_glyf_bytes(MAX_DECODED_POINTS);
        let res = Handler::glyph_register(&mut cw, 0xE0A0, glyf_payload(v, 1000), 1);
        assert!(res.is_ok());
        assert!(registry_contains(&cw, 0xE0A0));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_rejects_container_over_budget() {
        use crate::ansi::glyph_protocol::{ColrContainer, GlyphPayload, RegisterError};
        use rio_graphics::glyph::glyf_decode::MAX_DECODED_POINTS;
        let mut cw = make_crosswords();

        // Each outline is under the per-outline budget but together they
        // exceed the per-registration budget. The budget check runs before
        // any COLR parsing, so placeholder table bytes are enough here.
        let half = MAX_DECODED_POINTS / 2 + 1;
        for payload in [
            GlyphPayload::ColrV0 {
                container: ColrContainer {
                    glyphs: vec![dense_glyf_bytes(half), dense_glyf_bytes(half)],
                    colr: vec![0u8; 4],
                    cpal: Vec::new(),
                },
                upm: 1000,
            },
            GlyphPayload::ColrV1 {
                container: ColrContainer {
                    glyphs: vec![dense_glyf_bytes(half), dense_glyf_bytes(half)],
                    colr: vec![0u8; 4],
                    cpal: Vec::new(),
                },
                upm: 1000,
            },
        ] {
            let res = Handler::glyph_register(&mut cw, 0xE0A0, payload, 1);
            assert_eq!(res, Err(RegisterError::OutlineTooLarge));
            assert!(cw.glyph_registry.is_none());
        }

        // The same number of points, kept within the budget, registers.
        let container = ColrContainer {
            glyphs: vec![
                dense_glyf_bytes(MAX_DECODED_POINTS / 2),
                dense_glyf_bytes(MAX_DECODED_POINTS / 2),
            ],
            colr: vec![0u8; 4],
            cpal: Vec::new(),
        };
        let res = Handler::glyph_register(
            &mut cw,
            0xE0A0,
            GlyphPayload::ColrV0 {
                container,
                upm: 1000,
            },
            1,
        );
        assert!(res.is_ok());
        assert!(registry_contains(&cw, 0xE0A0));
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_clear_before_any_register_is_noop() {
        let mut cw = make_crosswords();
        Handler::glyph_clear(&mut cw, None);
        // No panic, registry still absent.
        assert!(cw.glyph_registry.is_none());
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_clear_all_wipes_registry() {
        let mut cw = make_crosswords();
        Handler::glyph_register(
            &mut cw,
            0xE0A0,
            glyf_payload(minimal_glyf_bytes(), 1000),
            1,
        )
        .unwrap();
        Handler::glyph_register(
            &mut cw,
            0xE0A1,
            glyf_payload(minimal_glyf_bytes(), 1000),
            1,
        )
        .unwrap();
        assert_eq!(registry_len(&cw), 2);

        Handler::glyph_clear(&mut cw, None);
        // Clear-all empties the registry but leaves the Arc in place,
        // since a program that cleared once will likely register again.
        assert_eq!(registry_len(&cw), 0);
        assert!(cw.glyph_registry.is_some());
    }

    #[cfg(feature = "graphics")]
    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_width_does_not_change_layout() {
        use crate::crosswords::square::Wide;
        let mut cw = make_crosswords();

        // A width=2 registration must NOT reserve two cells: the
        // declared width is a render-time hint only, so the logical
        // layout stays consistent with system wcwidth (PUA = 1). This
        // keeps the cursor / selection / copy in sync with width-unaware
        // consumers; the glyph overflows into the next cell in pixels at
        // render time.
        Handler::glyph_register(
            &mut cw,
            0xE0A0,
            glyf_payload(minimal_glyf_bytes(), 1000),
            2,
        )
        .unwrap();
        Handler::input(&mut cw, '\u{E0A0}');

        let row = cw.grid.cursor.pos.row;
        assert!(matches!(cw.grid[row][Column(0)].wide(), Wide::Narrow));
        assert_eq!(
            cw.grid.cursor.pos.col,
            Column(1),
            "registered glyph advances the cursor by one cell"
        );
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_register_and_clear_mark_full_damage() {
        let mut cw = make_crosswords();
        cw.reset_damage();
        assert!(!cw.is_fully_damaged());

        Handler::glyph_register(
            &mut cw,
            0xE0A0,
            glyf_payload(minimal_glyf_bytes(), 1000),
            1,
        )
        .unwrap();
        assert!(cw.is_fully_damaged(), "register must repaint (§7.3)");

        cw.reset_damage();
        Handler::glyph_clear(&mut cw, Some(0xE0A0));
        assert!(cw.is_fully_damaged(), "clear must repaint (§7.3)");
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn glyph_protocol_clear_one_leaves_others_intact() {
        let mut cw = make_crosswords();
        Handler::glyph_register(
            &mut cw,
            0xE0A0,
            glyf_payload(minimal_glyf_bytes(), 1000),
            1,
        )
        .unwrap();
        Handler::glyph_register(
            &mut cw,
            0xE0A1,
            glyf_payload(minimal_glyf_bytes(), 1000),
            1,
        )
        .unwrap();

        Handler::glyph_clear(&mut cw, Some(0xE0A0));
        assert!(!registry_contains(&cw, 0xE0A0));
        assert!(registry_contains(&cw, 0xE0A1));
    }

    #[test]
    fn scroll_up() {
        let size = CrosswordsSize::new(1, 10);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        for i in 0..10 {
            cw.grid[Line(i)][Column(0)].set_c(i as u8 as char);
        }

        cw.grid.scroll_up(&(Line(0)..Line(10)), 2);

        assert_eq!(cw.grid[Line(0)][Column(0)].c(), '\u{2}');
        assert_eq!(cw.grid[Line(0)].occ, 1);
        assert_eq!(cw.grid[Line(1)][Column(0)].c(), '\u{3}');
        assert_eq!(cw.grid[Line(1)].occ, 1);
        assert_eq!(cw.grid[Line(2)][Column(0)].c(), '\u{4}');
        assert_eq!(cw.grid[Line(2)].occ, 1);
        assert_eq!(cw.grid[Line(3)][Column(0)].c(), '\u{5}');
        assert_eq!(cw.grid[Line(3)].occ, 1);
        assert_eq!(cw.grid[Line(4)][Column(0)].c(), '\u{6}');
        assert_eq!(cw.grid[Line(4)].occ, 1);
        assert_eq!(cw.grid[Line(5)][Column(0)].c(), '\u{7}');
        assert_eq!(cw.grid[Line(5)].occ, 1);
        assert_eq!(cw.grid[Line(6)][Column(0)].c(), '\u{8}');
        assert_eq!(cw.grid[Line(6)].occ, 1);
        assert_eq!(cw.grid[Line(7)][Column(0)].c(), '\u{9}');
        assert_eq!(cw.grid[Line(7)].occ, 1);
        assert_eq!(cw.grid[Line(8)][Column(0)].c(), '\0'); // was 0.
        assert_eq!(cw.grid[Line(8)].occ, 0);
        assert_eq!(cw.grid[Line(9)][Column(0)].c(), '\0'); // was 1.
        assert_eq!(cw.grid[Line(9)].occ, 0);
    }

    #[test]
    fn test_linefeed() {
        let size = CrosswordsSize::new(1, 1);
        let window_id = crate::event::WindowId::from(0);

        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        assert_eq!(cw.grid.total_lines(), 1);

        cw.linefeed();
        assert_eq!(cw.grid.total_lines(), 2);
    }

    #[test]
    fn test_linefeed_moving_cursor() {
        let size = CrosswordsSize::new(1, 3);

        let window_id = crate::event::WindowId::from(0);

        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let cursor = cw.cursor();
        assert_eq!(cursor.pos.col, 0);
        assert_eq!(cursor.pos.row, 0);

        cw.linefeed();
        let cursor = cw.cursor();
        assert_eq!(cursor.pos.col, 0);
        assert_eq!(cursor.pos.row, 1);

        // Keep adding lines but keep cursor at max row
        for _ in 0..20 {
            cw.linefeed();
        }
        let cursor = cw.cursor();
        assert_eq!(cursor.pos.col, 0);
        assert_eq!(cursor.pos.row, 2);
        assert_eq!(cw.grid.total_lines(), 22);
    }

    #[test]
    fn test_input() {
        let size = CrosswordsSize::new(5, 10);
        let window_id = crate::event::WindowId::from(0);

        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        for i in 0..4 {
            cw.grid[Line(0)][Column(i)].set_c(i as u8 as char);
        }
        cw.grid[Line(1)][Column(3)].set_c('b');

        assert_eq!(cw.grid[Line(0)][Column(0)].c(), '\u{0}');
        assert_eq!(cw.grid[Line(0)][Column(1)].c(), '\u{1}');
        assert_eq!(cw.grid[Line(0)][Column(2)].c(), '\u{2}');
        assert_eq!(cw.grid[Line(0)][Column(3)].c(), '\u{3}');
        assert_eq!(cw.grid[Line(0)][Column(4)].c(), '\0');
        assert_eq!(cw.grid[Line(1)][Column(2)].c(), '\0');
        assert_eq!(cw.grid[Line(1)][Column(3)].c(), 'b');
        assert_eq!(cw.grid[Line(0)][Column(4)].c(), '\0');
    }

    /// Drive the parser with an OSC 8 hyperlink and assert that every
    /// cell in the link span carries the same `extras_id`, that the
    /// extras table holds the URI, and that cells outside the span
    /// have no hyperlink. Locks in the per-instance ExtrasTable wiring
    /// added in 2026-04-12 so future regressions in the cell repack
    /// path get caught at test time.
    #[test]
    fn osc8_hyperlink_basic() {
        use crate::performer::handler::Processor;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = Processor::default();

        // Plain text, then "click" wrapped in an OSC 8, then plain "."
        // The bell-terminated form is what most shells emit.
        let bytes = b"go \x1b]8;;https://example.com\x07click\x1b]8;;\x07.";
        processor.advance(&mut cw, bytes);

        // "go " — three cells, no hyperlink.
        for col in 0..3 {
            assert!(
                cw.cell_hyperlink(Line(0), Column(col)).is_none(),
                "col {} should have no hyperlink",
                col,
            );
            assert!(cw.cell_hyperlink_id(Line(0), Column(col)).is_none());
        }

        // "click" — five cells, all sharing the same extras_id and URI.
        let id = cw
            .cell_hyperlink_id(Line(0), Column(3))
            .expect("expected hyperlink id at col 3");
        for col in 3..8 {
            assert_eq!(
                cw.cell_hyperlink_id(Line(0), Column(col)),
                Some(id),
                "col {} should share the link's extras_id",
                col,
            );
            let hl = cw.cell_hyperlink(Line(0), Column(col)).expect("hyperlink");
            assert_eq!(hl.uri(), "https://example.com");
        }

        // "." — one cell after the OSC 8 reset, no hyperlink.
        assert!(cw.cell_hyperlink(Line(0), Column(8)).is_none());
        assert!(cw.cell_hyperlink_id(Line(0), Column(8)).is_none());
    }

    /// Two distinct hyperlinks back-to-back must use *different*
    /// `extras_id`s so that consumers walking cell-by-cell can detect
    /// the boundary by id comparison.
    #[test]
    fn osc8_hyperlink_two_distinct_links_use_distinct_ids() {
        use crate::performer::handler::Processor;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = Processor::default();

        let bytes = b"\x1b]8;;https://a.example\x07A\x1b]8;;\x07\
                      \x1b]8;;https://b.example\x07B\x1b]8;;\x07";
        processor.advance(&mut cw, bytes);

        let id_a = cw.cell_hyperlink_id(Line(0), Column(0));
        let id_b = cw.cell_hyperlink_id(Line(0), Column(1));
        assert!(id_a.is_some());
        assert!(id_b.is_some());
        assert_ne!(
            id_a, id_b,
            "two distinct hyperlinks must allocate distinct extras_ids",
        );

        let hl_a = cw.cell_hyperlink(Line(0), Column(0)).unwrap();
        let hl_b = cw.cell_hyperlink(Line(0), Column(1)).unwrap();
        assert_eq!(hl_a.uri(), "https://a.example");
        assert_eq!(hl_b.uri(), "https://b.example");
    }

    /// OSC 8 with no params clears the active hyperlink. Cells written
    /// after the reset must not inherit the previous link.
    #[test]
    fn osc8_hyperlink_reset_clears_template() {
        use crate::performer::handler::Processor;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = Processor::default();

        // Open a hyperlink, write 'X', close it, then write 'Y'.
        processor.advance(&mut cw, b"\x1b]8;;https://example.com\x07X\x1b]8;;\x07Y");

        // X has the link.
        assert!(cw.cell_hyperlink(Line(0), Column(0)).is_some());
        // Y does not.
        assert!(
            cw.cell_hyperlink(Line(0), Column(1)).is_none(),
            "cells after the OSC 8 reset must not inherit the previous link",
        );
    }

    /// OSC 8 hyperlinks span multiple lines when the parser writes a
    /// linefeed in the middle of the link. The cells on both lines
    /// should carry the same `extras_id` (modulo the cells before /
    /// after the link on those lines).
    #[test]
    fn osc8_hyperlink_spans_linefeed() {
        use crate::performer::handler::Processor;

        let size = CrosswordsSize::new(40, 5);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = Processor::default();

        // "AB\nCD" with the whole thing inside one OSC 8 link.
        processor.advance(
            &mut cw,
            b"\x1b]8;;https://example.com\x07AB\r\nCD\x1b]8;;\x07",
        );

        let id_a = cw.cell_hyperlink_id(Line(0), Column(0)).unwrap();
        let id_b = cw.cell_hyperlink_id(Line(0), Column(1)).unwrap();
        let id_c = cw.cell_hyperlink_id(Line(1), Column(0)).unwrap();
        let id_d = cw.cell_hyperlink_id(Line(1), Column(1)).unwrap();

        assert_eq!(id_a, id_b);
        assert_eq!(id_b, id_c);
        assert_eq!(id_c, id_d);

        let hl = cw.cell_hyperlink(Line(1), Column(1)).unwrap();
        assert_eq!(hl.uri(), "https://example.com");
    }

    #[test]
    fn test_damage_tracking_after_control_c() {
        let size = CrosswordsSize::new(80, 24);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Simulate fzf-like scenario: write some text
        let test_text = "fzf> search term";
        for ch in test_text.chars() {
            cw.input(ch);
        }

        // Check that input caused damage
        assert!(
            cw.peek_damage_event().is_some(),
            "Input should cause damage"
        );

        // Reset damage to simulate a render cycle completing
        cw.reset_damage();

        // Update last cursor position to match current (simulating that cursor position was rendered)
        cw.damage.last_cursor = cw.grid.cursor.pos;

        // Verify damage was cleared
        assert!(
            cw.peek_damage_event().is_none(),
            "Should have no damage after reset with cursor sync"
        );

        // Simulate Control+C (ETX) - this should clear the line and damage it
        // In fzf, Control+C typically clears the current line and returns to prompt
        cw.carriage_return();
        cw.clear_line(LineClearMode::Right);

        // Check that damage was registered from the clear operation
        let damage = cw.peek_damage_event();
        assert!(
            damage.is_some(),
            "Clear line operation should register damage"
        );

        // Specifically check that it's not just cursor-only damage
        match damage {
            Some(TerminalDamage::Partial) | Some(TerminalDamage::Full) => {
                // Good - line damage was registered
            }
            Some(TerminalDamage::CursorOnly) | Some(TerminalDamage::Noop) => {
                panic!(
                    "Clear line should register line damage, not just cursor movement"
                );
            }
            None => {
                panic!("Clear line should register damage");
            }
        }

        // Verify the line was actually cleared
        let cursor_line = cw.grid.cursor.pos.row;
        for col in 0..test_text.len() {
            assert_eq!(
                cw.grid[cursor_line][Column(col)].c(),
                '\0',
                "Line should be cleared after Control+C"
            );
        }
    }

    #[test]
    fn test_damage_tracking_cursor_movement() {
        let size = CrosswordsSize::new(80, 24);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Write text on multiple lines
        cw.input('A');
        cw.linefeed();
        cw.input('B');
        cw.linefeed();
        cw.input('C');

        // Reset damage
        cw.reset_damage();

        // Move cursor up - should damage both old and new cursor lines
        let old_line = cw.grid.cursor.pos.row;
        cw.move_up(1);
        let new_line = cw.grid.cursor.pos.row;

        // Check that damage was registered
        let damage = cw.peek_damage_event();
        assert!(damage.is_some(), "Cursor movement should register damage");

        // Verify both lines are marked as damaged
        assert_ne!(old_line, new_line, "Cursor should have moved");
    }

    #[test]
    fn test_damage_tracking_clear_operations() {
        let size = CrosswordsSize::new(80, 24);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Fill some lines with content
        for line in 0..5 {
            for col in 0..10 {
                cw.grid[Line(line)][Column(col)].set_c('X');
            }
        }

        // Reset damage
        cw.reset_damage();

        // Clear from cursor to end of line
        cw.grid.cursor.pos = Pos::new(Line(2), Column(5));
        cw.clear_line(LineClearMode::Right);

        // Check damage is registered
        let damage = cw.peek_damage_event();
        assert!(damage.is_some(), "Clear line should register damage");

        // Verify the clear operation
        for col in 5..10 {
            assert_eq!(
                cw.grid[Line(2)][Column(col)].c(),
                '\0',
                "Characters from cursor to end should be cleared"
            );
        }

        // Characters before cursor should remain
        for col in 0..5 {
            assert_eq!(
                cw.grid[Line(2)][Column(col)].c(),
                'X',
                "Characters before cursor should remain"
            );
        }
    }

    #[test]
    fn test_damage_tracking_prompt_redraw() {
        let size = CrosswordsSize::new(80, 24);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Simulate a shell prompt scenario
        let prompt = "$ ";
        for ch in prompt.chars() {
            cw.input(ch);
        }

        // User types a command
        let command = "ls -la";
        for ch in command.chars() {
            cw.input(ch);
        }

        // Reset damage (simulating a render)
        cw.reset_damage();

        // Simulate Control+C: clear line and redraw prompt
        cw.carriage_return();
        cw.clear_line(LineClearMode::Right);

        // Damage should be registered for the cleared line
        assert!(cw.peek_damage_event().is_some(), "Line clear should damage");

        // Write new prompt
        for ch in prompt.chars() {
            cw.input(ch);
        }

        // Verify prompt is displayed correctly
        assert_eq!(cw.grid[cw.grid.cursor.pos.row][Column(0)].c(), '$');
        assert_eq!(cw.grid[cw.grid.cursor.pos.row][Column(1)].c(), ' ');

        // Verify old command is cleared
        for col in 2..8 {
            assert_eq!(
                cw.grid[cw.grid.cursor.pos.row][Column(col)].c(),
                '\0',
                "Old command should be cleared"
            );
        }
    }

    #[test]
    fn resize_selection_preserves_parser_created_text_in_both_directions() {
        use crate::performer::handler::Processor;

        let first = format!("prefix {} suffix", "retained text  ".repeat(10));
        let second = "tail 012345界e\u{301} end";
        let expected = format!("{}\n{second}", &first[3..]);
        for reverse in [false, true] {
            let mut cw = make_prompt_crosswords(180, 12);
            let mut processor = Processor::default();
            processor.advance(&mut cw, format!("{first}\r\n{second}").as_bytes());
            let left = Pos::new(Line(0), Column(3));
            let right = Pos::new(Line(1), cw.grid.cursor.pos.col - 1);
            let (fixed, active, fixed_side, active_side) = if reverse {
                (right, left, Side::Right, Side::Left)
            } else {
                (left, right, Side::Left, Side::Right)
            };
            let mut selection = Selection::new(SelectionType::Simple, fixed, fixed_side);
            selection.update(active, active_side);
            cw.selection = Some(selection);
            assert_eq!(cw.selection_to_string().as_deref(), Some(expected.as_str()));

            // The selection is made once, before resize. Re-selecting after each
            // transition would conceal the observed highlight/copy loss.
            for _ in 0..4 {
                for (columns, rows) in
                    [(120, 9), (80, 20), (62, 3), (40, 16), (100, 7), (180, 12)]
                {
                    cw.resize(CrosswordsSize::new(columns, rows));
                    assert_eq!(
                        cw.selection_to_string().as_deref(),
                        Some(expected.as_str()),
                        "selection changed at {columns}x{rows}, reverse={reverse}"
                    );
                    assert_eq!(
                        cw.selection.as_ref().unwrap().active_anchor().side(),
                        active_side
                    );
                    cw.scroll_display(Scroll::Top);
                    assert_eq!(
                        cw.selection_to_string().as_deref(),
                        Some(expected.as_str())
                    );
                    cw.scroll_display(Scroll::Bottom);
                }
            }
        }
    }

    #[test]
    fn resize_selection_tracks_unicode_cells_across_wide_wrap_boundaries() {
        use crate::performer::handler::Processor;
        let tokens = ["a", "界", "b", "e\u{301}", "🙂", "c", "語", "d", "f", "g"];
        let fixture = || {
            let mut cw = make_prompt_crosswords(11, 8);
            Processor::default().advance(&mut cw, tokens.join("  ").as_bytes());
            cw
        };
        let original = fixture();
        for token in tokens {
            let base = token.chars().next().unwrap();
            let point = (original.grid.topmost_line().0
                ..=original.grid.bottommost_line().0)
                .flat_map(|row| {
                    (0..original.columns())
                        .map(move |col| Pos::new(Line(row), Column(col)))
                })
                .find(|point| original.grid[*point].c() == base)
                .unwrap();
            let mut cw = fixture();
            let mut selection = Selection::new(SelectionType::Simple, point, Side::Left);
            selection.update(point, Side::Right);
            cw.selection = Some(selection);
            assert_eq!(cw.selection_to_string().as_deref(), Some(token));
            let mut control = fixture();
            for _ in 0..3 {
                for (columns, rows) in
                    [(10, 3), (3, 8), (2, 4), (4, 20), (11, 3), (30, 24)]
                {
                    cw.resize(CrosswordsSize::new(columns, rows));
                    control.resize(CrosswordsSize::new(columns, rows));
                    assert_eq!(
                        cw.selection_to_string().as_deref(),
                        Some(token),
                        "lost {token:?} at {columns}x{rows}"
                    );
                    assert_eq!(cw.grid.history_size(), control.grid.history_size());
                    // Tracking must be observational: the unselected sibling
                    // takes the same parser/reflow path with identical cells.
                    for row in cw.grid.topmost_line().0..=cw.grid.bottommost_line().0 {
                        assert_eq!(cw.grid[Line(row)], control.grid[Line(row)]);
                    }
                }
            }
        }
    }

    #[test]
    fn resize_selection_preserves_semantic_lines_and_explicit_edge_sides() {
        use crate::performer::handler::Processor;
        for ty in [
            SelectionType::Semantic,
            SelectionType::Lines,
            SelectionType::Simple,
        ] {
            let mut cw = make_prompt_crosswords(40, 8);
            Processor::default()
                .advance(&mut cw, b"prefix antidisestablishmentarianism end\r\nnext");
            let mut selection =
                Selection::new(ty, Pos::new(Line(0), Column(6)), Side::Right);
            selection.update(Pos::new(Line(0), Column(35)), Side::Left);
            cw.selection = Some(selection);
            let expected = cw.selection_to_string();
            assert!(expected.is_some());
            for (columns, rows) in [(9, 5), (17, 12), (4, 20), (40, 8)] {
                cw.resize(CrosswordsSize::new(columns, rows));
                assert_eq!(
                    cw.selection_to_string(),
                    expected,
                    "{ty:?} at {columns}x{rows}"
                );
                assert_eq!(cw.selection.as_ref().unwrap().ty, ty);
                assert_eq!(
                    cw.selection.as_ref().unwrap().active_anchor().side(),
                    Side::Left
                );
            }
        }
    }

    #[test]
    fn resize_selection_rejects_evicted_cropped_invalid_and_rectangular_anchors() {
        use crate::performer::handler::Processor;
        for (start, end, retained) in [(0, 2, true), (5, 10, false)] {
            let mut cw = make_prompt_crosswords(16, 4);
            Processor::default().advance(&mut cw, b"\x1b[?1049habcdefghijk");
            let mut selection = Selection::new(
                SelectionType::Simple,
                Pos::new(Line(0), Column(start)),
                Side::Left,
            );
            selection.update(Pos::new(Line(0), Column(end)), Side::Right);
            cw.selection = Some(selection);
            cw.resize(CrosswordsSize::new(8, 4));
            assert_eq!(
                cw.selection_to_string().as_deref(),
                retained.then_some("abc")
            );
        }

        let mut cw = Crosswords::new(
            CrosswordsSize::new(40, 2),
            CursorShape::Block,
            VoidListener {},
            crate::event::WindowId::from(0),
            0,
            0,
        );
        Processor::default().advance(&mut cw, b"abcdefghijklmnopqrstuvwxyz");
        let mut selection = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Pos::new(Line(0), Column(2)), Side::Right);
        cw.selection = Some(selection);
        cw.resize(CrosswordsSize::new(2, 2));
        assert!(
            cw.selection.is_none(),
            "eviction must not attach selection to replacement rows"
        );

        for ty in [SelectionType::Simple, SelectionType::Block] {
            let mut cw = make_prompt_crosswords(16, 4);
            Processor::default().advance(&mut cw, b"stable content");
            let point = if ty == SelectionType::Simple {
                Pos::new(Line(i32::MIN), Column(usize::MAX))
            } else {
                Pos::new(Line(0), Column(1))
            };
            cw.selection = Some(Selection::new(ty, point, Side::Left));
            cw.resize(CrosswordsSize::new(12, 6));
            assert!(cw.selection.is_none());
        }

        let mut cw = make_prompt_crosswords(4, 4);
        Processor::default().advance(&mut cw, "界x".as_bytes());
        let mut selection = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Pos::new(Line(0), Column(0)), Side::Right);
        cw.selection = Some(selection);
        cw.resize(CrosswordsSize::new(1, 4));
        assert!(
            cw.selection.is_none(),
            "a destroyed wide glyph has no surviving anchor"
        );
    }

    #[test]
    fn resize_selection_keeps_vi_extension_on_the_reflowed_active_anchor() {
        use crate::performer::handler::Processor;
        let text = "0123456789".repeat(8);
        for owns_endpoint in [false, true] {
            let mut cw = make_prompt_crosswords(180, 40);
            Processor::default().advance(&mut cw, text.as_bytes());
            let mut selection = Selection::new(
                SelectionType::Simple,
                Pos::new(Line(0), Column(10)),
                Side::Left,
            );
            selection.update(Pos::new(Line(0), Column(65)), Side::Right);
            cw.mode.insert(Mode::VI);
            let unrelated = Pos::new(Line(0), Column(5));
            cw.vi_mode_cursor.pos = if owns_endpoint {
                selection.active_anchor().point
            } else {
                unrelated
            };
            cw.selection = Some(selection);
            cw.resize(CrosswordsSize::new(40, 40));
            assert_eq!(cw.selection_to_string().as_deref(), Some(&text[10..66]));
            if owns_endpoint {
                assert_eq!(
                    cw.vi_mode_cursor.pos,
                    cw.selection.as_ref().unwrap().active_anchor().point
                );
                cw.vi_motion(ViMotion::Right);
                assert_eq!(cw.selection_to_string().as_deref(), Some(&text[10..67]));
            } else {
                assert_eq!(
                    cw.vi_mode_cursor.pos, unrelated,
                    "mouse selection cannot take over an unrelated Vi cursor"
                );
            }
        }
    }

    #[test]
    fn simple_selection_works() {
        let size = CrosswordsSize::new(5, 5);
        let window_id = crate::event::WindowId::from(0);

        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let grid = &mut term.grid;
        for i in 0..4 {
            if i == 1 {
                continue;
            }

            grid[Line(i)][Column(0)].set_c('"');

            for j in 1..4 {
                grid[Line(i)][Column(j)].set_c('a');
            }

            grid[Line(i)][Column(4)].set_c('"');
        }
        grid[Line(2)][Column(0)].set_c(' ');
        grid[Line(2)][Column(4)].set_c(' ');
        grid[Line(2)][Column(4)].set_wrapline(true);
        grid[Line(3)][Column(0)].set_c(' ');

        // Multiple lines contain an empty line.
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Pos {
                row: Line(0),
                col: Column(0),
            },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(
                Pos {
                    row: Line(2),
                    col: Column(4),
                },
                Side::Right,
            );
        }
        // Trailing space on the wrapped row is preserved as a buffered blank
        // and only flushed if a non-blank cell follows on the continuation
        // row. Here the selection ends mid-wrap so the trailing space is dropped.
        assert_eq!(
            term.selection_to_string(),
            Some(String::from("\"aaa\"\n\n aaa"))
        );

        // A wrapline.
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Pos {
                row: Line(2),
                col: Column(0),
            },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(
                Pos {
                    row: Line(3),
                    col: Column(4),
                },
                Side::Right,
            );
        }
        assert_eq!(
            term.selection_to_string(),
            Some(String::from(" aaa  aaa\""))
        );
    }

    #[test]
    fn bounded_selection_serialization_rejects_before_copying_oversize_text() {
        let size = CrosswordsSize::new(5, 1);
        let window_id = crate::event::WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut grid: Grid<Square> = Grid::new(1, 5, 0);
        for column in 0..5 {
            grid[Line(0)][Column(column)].set_c('é');
        }
        term.grid = grid;
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Pos {
                row: Line(0),
                col: Column(0),
            },
            Side::Left,
        ));
        term.selection.as_mut().unwrap().update(
            Pos {
                row: Line(0),
                col: Column(4),
            },
            Side::Right,
        );

        assert_eq!(
            term.selection_to_string_bounded(9),
            Err(SelectionTextError::CapacityExceeded)
        );
        assert_eq!(
            term.selection_to_string_bounded(10),
            Ok(Some("ééééé".into()))
        );

        let mut combining = Crosswords::new(
            CrosswordsSize::new(1, 1),
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        combining.input('e');
        combining.input('\u{0301}');
        combining.selection = Some(Selection::new(
            SelectionType::Simple,
            Pos {
                row: Line(0),
                col: Column(0),
            },
            Side::Left,
        ));
        combining.selection.as_mut().unwrap().update(
            Pos {
                row: Line(0),
                col: Column(0),
            },
            Side::Right,
        );
        assert_eq!(
            combining.selection_to_string_bounded(2),
            Err(SelectionTextError::CapacityExceeded)
        );
        assert_eq!(
            combining.selection_to_string_bounded(3),
            Ok(Some("e\u{0301}".into()))
        );
    }

    #[test]
    fn line_selection_works() {
        let size = CrosswordsSize::new(5, 1);
        let window_id = crate::event::WindowId::from(0);

        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut grid: Grid<Square> = Grid::new(1, 5, 0);
        for i in 0..5 {
            grid[Line(0)][Column(i)].set_c('a');
        }
        grid[Line(0)][Column(0)].set_c('"');
        grid[Line(0)][Column(3)].set_c('"');

        mem::swap(&mut term.grid, &mut grid);

        term.selection = Some(Selection::new(
            SelectionType::Lines,
            Pos {
                row: Line(0),
                col: Column(3),
            },
            Side::Left,
        ));
        assert_eq!(term.selection_to_string(), Some(String::from("\"aa\"a\n")));
    }

    #[test]
    fn block_selection_works() {
        let size = CrosswordsSize::new(5, 5);
        let window_id = crate::event::WindowId::from(0);

        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let grid = &mut term.grid;
        for i in 1..4 {
            grid[Line(i)][Column(0)].set_c('"');

            for j in 1..4 {
                grid[Line(i)][Column(j)].set_c('a');
            }

            grid[Line(i)][Column(4)].set_c('"');
        }
        grid[Line(2)][Column(2)].set_c(' ');
        grid[Line(2)][Column(4)].set_wrapline(true);
        grid[Line(3)][Column(4)].set_c(' ');

        term.selection = Some(Selection::new(
            SelectionType::Block,
            Pos {
                row: Line(0),
                col: Column(3),
            },
            Side::Left,
        ));

        // The same column.
        if let Some(s) = term.selection.as_mut() {
            s.update(
                Pos {
                    row: Line(3),
                    col: Column(3),
                },
                Side::Right,
            );
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\na\na\na")));

        // The first column.
        if let Some(s) = term.selection.as_mut() {
            s.update(
                Pos {
                    row: Line(3),
                    col: Column(0),
                },
                Side::Left,
            );
        }
        assert_eq!(
            term.selection_to_string(),
            Some(String::from("\n\"aa\n\"a\n\"aa"))
        );

        // The last column.
        if let Some(s) = term.selection.as_mut() {
            s.update(
                Pos {
                    row: Line(3),
                    col: Column(4),
                },
                Side::Right,
            );
        }
        assert_eq!(
            term.selection_to_string(),
            Some(String::from("\na\"\na\"\na"))
        );
    }

    fn make_term_for_selection(rows: usize, cols: usize) -> Crosswords<VoidListener> {
        let size = CrosswordsSize::new(cols, rows);
        let window_id = crate::event::WindowId::from(0);
        Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        )
    }

    fn select_simple(
        term: &mut Crosswords<VoidListener>,
        start: (i32, usize),
        end: (i32, usize),
    ) {
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Pos {
                row: Line(start.0),
                col: Column(start.1),
            },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(
                Pos {
                    row: Line(end.0),
                    col: Column(end.1),
                },
                Side::Right,
            );
        }
    }

    /// `\0` cells in the middle of a run of content must be emitted as ASCII
    /// spaces, not raw NULs. This is the "TUI redrew its UI and left holes"
    /// case (e.g. fullscreen apps that paint with cursor positioning).
    #[test]
    fn null_cells_inside_run_become_spaces() {
        let mut term = make_term_for_selection(1, 7);
        let grid = &mut term.grid;
        // Row layout: a, a, \0, \0, \0, b, b
        grid[Line(0)][Column(0)].set_c('a');
        grid[Line(0)][Column(1)].set_c('a');
        grid[Line(0)][Column(5)].set_c('b');
        grid[Line(0)][Column(6)].set_c('b');

        select_simple(&mut term, (0, 0), (0, 6));
        let s = term.selection_to_string().unwrap();
        assert_eq!(s, "aa   bb");
        assert!(!s.contains('\0'), "selection must not contain raw NULs");
    }

    /// Trailing `\0` and trailing spaces on a non-wrapped row must be dropped
    /// rather than padding the copy out to column width.
    #[test]
    fn trailing_blanks_on_non_wrapped_row_are_dropped() {
        let mut term = make_term_for_selection(1, 8);
        let grid = &mut term.grid;
        grid[Line(0)][Column(0)].set_c('h');
        grid[Line(0)][Column(1)].set_c('i');
        grid[Line(0)][Column(2)].set_c(' ');
        grid[Line(0)][Column(3)].set_c(' ');
        // cols 4..=7 stay as \0

        select_simple(&mut term, (0, 0), (0, 7));
        assert_eq!(term.selection_to_string(), Some(String::from("hi")));
    }

    /// Trailing blank rows in a multi-row selection must be dropped, not
    /// emitted as a run of `\n`s.
    #[test]
    fn trailing_blank_rows_are_dropped() {
        let mut term = make_term_for_selection(5, 5);
        let grid = &mut term.grid;
        grid[Line(0)][Column(0)].set_c('x');
        grid[Line(0)][Column(1)].set_c('y');
        // Rows 1..=4 are entirely \0.

        select_simple(&mut term, (0, 0), (4, 4));
        assert_eq!(term.selection_to_string(), Some(String::from("xy")));
    }

    /// Blank rows between non-blank rows must still be emitted as `\n`s, so
    /// real visual gaps in the selection are preserved.
    #[test]
    fn blank_rows_between_content_are_preserved() {
        let mut term = make_term_for_selection(5, 5);
        let grid = &mut term.grid;
        grid[Line(0)][Column(0)].set_c('a');
        // Rows 1, 2 entirely \0.
        grid[Line(3)][Column(0)].set_c('b');
        // Row 4 entirely \0.

        select_simple(&mut term, (0, 0), (4, 4));
        assert_eq!(term.selection_to_string(), Some(String::from("a\n\n\nb")));
    }

    /// When a row wraps into the next, the trailing-space buffer must carry
    /// across so the visual gap survives the round-trip through the clipboard.
    #[test]
    fn trailing_space_carries_across_wrap_continuation() {
        let mut term = make_term_for_selection(2, 5);
        let grid = &mut term.grid;
        // Row 0: "ab " with a wrap into row 1.
        grid[Line(0)][Column(0)].set_c('a');
        grid[Line(0)][Column(1)].set_c('b');
        grid[Line(0)][Column(2)].set_c(' ');
        grid[Line(0)][Column(3)].set_c(' ');
        grid[Line(0)][Column(4)].set_c(' ');
        grid[Line(0)][Column(4)].set_wrapline(true);
        // Row 1: " cd "
        grid[Line(1)][Column(0)].set_c(' ');
        grid[Line(1)][Column(1)].set_c('c');
        grid[Line(1)][Column(2)].set_c('d');
        grid[Line(1)][Column(3)].set_c(' ');
        grid[Line(1)][Column(4)].set_c(' ');

        // Trailing spaces on row 1 dropped (no further continuation), but the
        // 4 spaces between `b` and `c` must survive across the wrap.
        select_simple(&mut term, (0, 0), (1, 4));
        assert_eq!(term.selection_to_string(), Some(String::from("ab    cd")));
    }

    #[test]
    fn parse_cargo_version() {
        assert_eq!(version_number("0.0.1-nightly"), 1);
        assert_eq!(version_number("0.1.2-nightly"), 1_02);
        assert_eq!(version_number("1.2.3-nightly"), 1_02_03);
        assert_eq!(version_number("999.99.99"), 9_99_99_99);
    }

    #[test]
    fn visible_only_clear_preserves_saved_history() {
        let mut term = make_crosswords();
        term.grid[Line(0)][Column(0)].set_c('h');
        term.grid.scroll_up(&(Line(0)..Line(4)), 2);
        let history = term.history_size();
        term.grid[Line(1)][Column(1)].set_c('v');

        term.clear_visible_screen();

        // `clear_viewport` moves the current viewport into scrollback. The
        // pre-existing history must remain present even though the total can
        // grow by the visible non-empty rows.
        assert!(term.history_size() >= history);
        assert!((-i32::try_from(term.history_size()).unwrap()..0)
            .any(|row| term.grid[Line(row)][Column(0)].c() == 'h'));
        for row in 0..4 {
            assert_eq!(term.grid[Line(row)].occ, 0);
        }
    }

    #[test]
    fn history_only_clear_preserves_visible_content() {
        let mut term = make_crosswords();
        term.grid[Line(0)][Column(0)].set_c('h');
        term.grid.scroll_up(&(Line(0)..Line(4)), 2);
        term.grid[Line(1)][Column(1)].set_c('v');
        assert!(term.history_size() > 0);

        term.clear_saved_history();

        assert_eq!(term.history_size(), 0);
        assert_eq!(term.grid[Line(1)][Column(1)].c(), 'v');
    }
    #[test]
    fn clear_screen_and_history_removes_visible_and_saved_content() {
        let mut term = make_crosswords();
        term.grid[Line(0)][Column(0)].set_c('x');
        term.grid.scroll_up(&(Line(0)..Line(4)), 2);
        term.grid[Line(1)][Column(1)].set_c('y');
        assert!(term.history_size() > 0);

        term.clear_screen_and_history();

        assert_eq!(term.history_size(), 0);
        for row in 0..4 {
            assert_eq!(term.grid[Line(row)].occ, 0);
        }
    }

    #[test]
    fn host_clear_preserves_wrapped_cmd_input_and_cursor_without_pty_input() {
        let mut term = make_prompt_crosswords(8, 6);
        term.grid[Line(0)][Column(0)].set_c('o');
        term.grid.scroll_up(&(Line(0)..Line(6)), 1);
        assert!(term.history_size() > 0);
        term.grid[Line(0)][Column(0)].set_c('x');
        term.grid[Line(2)][Column(0)].set_c('p');
        term.grid[Line(2)][Column(7)].set_c('a');
        term.grid[Line(2)][Column(7)].set_wrapline(true);
        term.grid[Line(3)][Column(0)].set_c('b');
        term.grid[Line(3)][Column(1)].set_c('c');
        term.grid[Line(5)][Column(0)].set_c('z');
        term.goto(Line(3), Column(2));
        let cursor = term.grid.cursor.pos;

        term.clear_window_preserving_input();

        assert_eq!(term.history_size(), 0);
        assert_eq!(term.grid.cursor.pos, cursor);
        assert_eq!(term.grid[Line(2)][Column(0)].c(), 'p');
        assert_eq!(term.grid[Line(2)][Column(7)].c(), 'a');
        assert!(term.grid[Line(2)][Column(7)].wrapline());
        assert_eq!(term.grid[Line(3)][Column(0)].c(), 'b');
        assert_eq!(term.grid[Line(3)][Column(1)].c(), 'c');
        for row in [0, 1, 4, 5] {
            assert_eq!(term.grid[Line(row)].occ, 0);
        }
    }

    #[test]
    fn host_clear_keeps_wrapped_text_after_an_editor_cursor_moves_left() {
        let mut term = make_prompt_crosswords(8, 6);
        term.grid[Line(2)][Column(0)].set_c('p');
        term.grid[Line(2)][Column(7)].set_c('a');
        term.grid[Line(2)][Column(7)].set_wrapline(true);
        term.grid[Line(3)][Column(0)].set_c('b');
        term.goto(Line(2), Column(1));

        term.clear_window_preserving_input();

        assert_eq!(term.grid.cursor.pos, Pos::new(Line(2), Column(1)));
        assert_eq!(term.grid[Line(2)][Column(0)].c(), 'p');
        assert_eq!(term.grid[Line(3)][Column(0)].c(), 'b');
    }

    #[test]
    fn host_clear_preserves_the_active_cmd_prompt_context() {
        use crate::performer::handler::Processor;

        let mut term = make_prompt_crosswords(40, 8);
        let mut parser = Processor::default();
        let path = r"C:\fixture\project";
        parser.advance(&mut term, b"old output\r\n");
        parser.advance(&mut term, &automexia_prompt_stream(99, path, "dir /w"));
        assert!(semantic_prompt_text(&term, 99).contains(path));
        let cursor = term.grid.cursor.pos;

        term.clear_window_preserving_input();

        assert_eq!(term.grid.cursor.pos, cursor);
        assert!(semantic_prompt_text(&term, 99).contains(path));
        assert!(semantic_prompt_text(&term, 99).contains("dir /w"));
        assert_eq!(term.grid[Line(0)].occ, 0);
    }

    #[test]
    fn host_clear_preserves_unnumbered_cmd_context_and_rejects_child_output() {
        use crate::performer::handler::Processor;

        let mut term = make_prompt_crosswords(40, 8);
        let mut parser = Processor::default();
        let path = r"C:\fixture\project";
        parser.advance(
            &mut term,
            b"old output\r\n\x1b]1337;SetUserVar=automexia_prompt_active=MQ==\x07\
              \x1b]133;A\x07 \r\n\x1b]133;P;k=c\x07C:\\fixture\\project\r\n\
              \x1b]133;P;k=c\x07> \x1b]133;B\x07dir /w",
        );
        let text = |terminal: &Crosswords<VoidListener>| {
            (0..terminal.screen_lines())
                .map(|row| semantic_row_text(terminal, Line(row as i32)))
                .collect::<String>()
        };
        assert!(text(&term).contains(path));
        assert!(term.host_clear_input_prompt_active());
        let cursor = term.grid.cursor.pos;

        term.clear_window_preserving_input();

        assert_eq!(term.grid.cursor.pos, cursor);
        assert!(text(&term).contains(path));
        assert!(text(&term).contains("dir /w"));
        assert_eq!(term.grid[Line(0)].occ, 0);

        parser.advance(&mut term, b"\r\nchild output");
        assert!(!term.host_clear_input_prompt_active());
    }

    #[test]
    fn shell_clear_intent_expires_and_a_new_prompt_cancels_it() {
        use crate::performer::handler::Processor;

        let mut term = make_prompt_crosswords(80, 8);
        let mut parser = Processor::default();
        let path = r"C:\fixture\project";
        parser.advance(&mut term, &automexia_prompt_stream(501, path, ""));
        term.begin_shell_clear();
        term.shell_clear_deadline =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(1));

        parser.advance(&mut term, b"\x1b[2J\x1b[H\x1b[2K");

        assert!(semantic_prompt_text(&term, 501).contains(path));
        assert!(term.shell_clear_deadline.is_none());

        term.begin_shell_clear();
        parser.advance(&mut term, &automexia_prompt_stream(502, path, ""));
        assert!(term.shell_clear_deadline.is_none());

        term.begin_shell_clear();
        term.swap_alt();
        assert!(term.shell_clear_deadline.is_none());
        term.swap_alt();
        term.begin_shell_clear();
        parser.advance(&mut term, b"\x1b]133;C\x07");
        assert!(term.shell_clear_deadline.is_none());
    }

    #[test]
    fn shell_clear_redraw_restores_context_above_native_input_once() {
        use crate::performer::handler::Processor;
        for policy in [ResizePolicy::Conpty, ResizePolicy::default()] {
            for fragmented in [false, true] {
                let mut term = make_prompt_crosswords(40, 8);
                term.set_resize_policy(policy);
                let mut parser = Processor::default();
                parser.advance(
                    &mut term,
                    &automexia_prompt_stream(501, "/work/project", ""),
                );
                for _ in 0..3 {
                    term.begin_shell_clear();
                    let redraw = b"\x1b[H\x1b[2J\x1b[3J\xce\xbb \x1b]133;B\x07echo draft";
                    if fragmented {
                        for byte in redraw {
                            parser.advance(&mut term, &[*byte]);
                        }
                    } else {
                        parser.advance(&mut term, redraw);
                    }
                    assert_eq!(
                        term.grid.cursor.pos,
                        Pos::new(Line(0), Column(12)),
                        "native cursor must not move"
                    );
                    let text = term
                        .visible_rows()
                        .iter()
                        .map(|r| r.inner.iter().map(|c| c.c()).collect::<String>())
                        .collect::<Vec<_>>();
                    assert!(
                        text[1].contains("/work/project"),
                        "context at top: {policy:?} {fragmented}"
                    );
                    assert_eq!(text.join("").matches('λ').count(), 1);
                    assert!(text[2].contains("λ echo draft"));
                    assert_eq!(term.viewport_cursor().pos.row, Line(2));
                }
            }
        }
    }

    #[test]
    fn fish_clear_does_not_restore_the_previous_editor() {
        use crate::performer::handler::Processor;
        for policy in [ResizePolicy::Conpty, ResizePolicy::Reflow] {
            for fragmented in [false, true] {
                let mut term = make_prompt_crosswords(40, 8);
                term.set_resize_policy(policy);
                term.user_vars
                    .insert("automexia_shell_name".into(), "fish".into());
                let mut parser = Processor::default();
                parser.advance(
                    &mut term,
                    &automexia_prompt_stream(1, "/older/shell", "echo stale"),
                );
                parser.advance(&mut term, b"\x1b]133;C\x07\r\nstale\r\n\x1b]133;D;0\x07");
                parser.advance(&mut term, b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07\x1b]133;B\x07\xce\xbb ");
                for _ in 0..3 {
                    term.begin_shell_clear();
                    let redraw = b"\x1b[H\x1b[2J\xce\xbb echo draft0123456789012345678901234567890123456789";
                    if fragmented {
                        for byte in redraw {
                            parser.advance(&mut term, &[*byte]);
                        }
                    } else {
                        parser.advance(&mut term, redraw);
                    }
                    let rows = term.visible_rows();
                    let text = rows
                        .iter()
                        .flat_map(|row| row.inner.iter().map(|cell| cell.c()))
                        .collect::<String>();
                    assert_eq!(
                        text.matches('λ').count(),
                        1,
                        "{policy:?} fragmented={fragmented}"
                    );
                    assert!(!text.contains("/older/shell"));
                    assert_eq!(term.grid.cursor.pos, Pos::new(Line(1), Column(12)));
                    assert_eq!(term.viewport_cursor().pos.row, Line(2));
                    assert!(text.contains("λ echo draft"));
                }
            }
        }
    }

    #[test]
    fn shell_local_prompt_ids_do_not_import_another_shells_context() {
        use crate::performer::handler::Processor;
        let mut term = make_prompt_crosswords(40, 16);
        let mut parser = Processor::default();
        parser.advance(&mut term, &automexia_prompt_stream(1, "/old/shell", "exit"));
        parser.advance(&mut term, b"\x1b]133;C\x07\r\noutput\r\n\x1b]133;D;0\x07\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07\x1b]133;B\x07native>");
        let snapshot = term
            .active_semantic_prompt
            .as_ref()
            .unwrap()
            .snapshot
            .as_ref()
            .unwrap();
        assert_eq!(snapshot.context_rows, 1);
        assert!(!snapshot.context_text.contains("/old/shell"));
        assert!(!snapshot.editor_prefix_text.contains("exit"));
        term.begin_shell_clear();
        parser.advance(&mut term, b"\x1b[H\x1b[2Jnative>\x1b]133;B\x07");
        assert!(
            semantic_prompt_text(&term, 1).contains("/old/shell"),
            "clear must not erase another shell's completed prompt"
        );
    }

    #[test]
    fn shell_clear_preserves_wrapped_unicode_editor_and_next_key() {
        use crate::performer::handler::Processor;
        for policy in [ResizePolicy::Conpty, ResizePolicy::Reflow] {
            let mut term = make_prompt_crosswords(12, 12);
            term.set_resize_policy(policy);
            let mut parser = Processor::default();
            parser.advance(&mut term, &automexia_prompt_stream(71, "/work", ""));
            term.begin_shell_clear();
            parser.advance(
                &mut term,
                "\x1b[H\x1b[2Jλ \x1b]133;B\x07echo 界 abcdefghijklmnop".as_bytes(),
            );
            let cursor = term.grid.cursor.pos;
            assert_eq!(cursor.row, Line(2));
            let text = term
                .visible_rows()
                .iter()
                .flat_map(|row| row.inner.iter().map(|c| c.c()))
                .collect::<String>();
            assert_eq!(text.matches('λ').count(), 1);
            assert_eq!(text.matches('界').count(), 1);
            assert_eq!(text.matches("/work").count(), 1);
            parser.advance(&mut term, b"Z");
            assert_eq!(
                term.grid[cursor].c(),
                'Z',
                "next key uses unchanged native coordinates"
            );
        }
    }

    #[test]
    fn shell_clear_with_no_history_capacity_preserves_native_edit() {
        use crate::performer::handler::Processor;
        let mut term = make_prompt_crosswords(40, 8);
        term.grid.update_history(0);
        let mut parser = Processor::default();
        parser.advance(&mut term, &automexia_prompt_stream(77, "/work", ""));
        term.begin_shell_clear();
        parser.advance(&mut term, b"\x1b[H\x1b[2J\xce\xbb \x1b]133;B\x07edit");
        assert_eq!(term.grid.cursor.pos, Pos::new(Line(0), Column(6)));
        assert_eq!(term.grid.history_size(), 0);
        assert!(semantic_row_text(&term, Line(0)).contains("edit"));
    }

    #[test]
    fn shell_clear_intent_does_not_restore_the_obsolete_prompt() {
        use crate::crosswords::grid::row::SemanticPrompt;
        use crate::performer::handler::Processor;

        let mut term = make_prompt_crosswords(80, 8);
        term.set_resize_policy(ResizePolicy::Conpty);
        let mut parser = Processor::default();
        let path = r"C:\fixture\project";
        let visible_prompt_text = |terminal: &Crosswords<VoidListener>, prompt_id| {
            (0..terminal.screen_lines())
                .map(|row| Line(row as i32))
                .filter(|row| terminal.grid[*row].semantic_prompt_id == Some(prompt_id))
                .map(|row| semantic_row_text(terminal, row))
                .collect::<String>()
        };
        parser.advance(&mut term, &automexia_prompt_stream(501, path, ""));
        assert!(semantic_prompt_text(&term, 501).contains(path));

        term.begin_shell_clear();
        parser.advance(&mut term, b"\x1b[2J\x1b[H\x1b[2K");

        assert!(!visible_prompt_text(&term, 501).contains(path));
        assert!(term.shell_clear_deadline.is_none());
        assert!(term.shell_clear_rehome_deadline.is_some());
        parser.advance(&mut term, b"\x1b[3J");
        assert!(!semantic_prompt_text(&term, 501).contains(path));
        term.goto(Line(7), Column(2));
        parser.advance(&mut term, &automexia_prompt_stream(502, path, ""));
        assert_eq!(term.grid[Line(3)].semantic_prompt, SemanticPrompt::Prompt);
        assert!(term.shell_clear_rehome_deadline.is_none());
        assert!(semantic_prompt_text(&term, 502).contains(path));
        assert!(!semantic_prompt_text(&term, 501).contains(path));

        term.begin_shell_clear();
        parser.advance(&mut term, b"\x1b[2J");
        assert!(term.shell_clear_rehome_deadline.is_some());
        term.swap_alt();
        assert!(term.shell_clear_rehome_deadline.is_none());
        term.begin_shell_clear();
        assert!(term.shell_clear_deadline.is_none());
    }

    #[test]
    fn test_cursor_damage_after_clear() {
        use crate::ansi::CursorShape;
        use crate::crosswords::CrosswordsSize;
        use crate::event::{VoidListener, WindowId};
        use crate::performer::handler::Handler;

        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Move cursor to position (1, 5) and type some text
        term.goto(Line(1), Column(5));
        for c in "hello".chars() {
            term.input(c);
        }

        // Get initial damage and reset
        {
            let _initial_damage = term.damage();
        }
        term.reset_damage();

        // Simulate `clear` command: clear screen and move cursor to home
        term.clear_screen(ClearMode::All);
        term.goto(Line(0), Column(0));

        // Verify cursor is at origin
        assert_eq!(term.grid.cursor.pos.row, Line(0));
        assert_eq!(term.grid.cursor.pos.col, Column(0));

        // Reset damage after clear
        {
            let _clear_damage = term.damage();
        }
        term.reset_damage();

        // Now type "aa" - both characters should trigger line damage
        term.input('a');

        // Check damage after first 'a' - should damage entire line 0
        let has_damage_first = {
            let damage_after_first_a = term.damage();
            match damage_after_first_a {
                TermDamage::Partial(iter) => {
                    let damaged_lines: Vec<_> = iter.collect();
                    !damaged_lines.is_empty()
                        && damaged_lines.iter().any(|line| line.line == 0)
                }
                TermDamage::Full => true,
            }
        };
        assert!(has_damage_first, "First 'a' should cause line damage");
        term.reset_damage();

        term.input('a');

        // Check damage after second 'a' - should also damage entire line 0
        let has_damage_second = {
            let damage_after_second_a = term.damage();
            match damage_after_second_a {
                TermDamage::Partial(iter) => {
                    let damaged_lines: Vec<_> = iter.collect();
                    !damaged_lines.is_empty()
                        && damaged_lines.iter().any(|line| line.line == 0)
                }
                TermDamage::Full => true,
            }
        };
        assert!(has_damage_second, "Second 'a' should cause line damage");
        term.reset_damage();

        // Verify final cursor position
        assert_eq!(term.grid.cursor.pos.row, Line(0));
        assert_eq!(term.grid.cursor.pos.col, Column(2)); // After typing "aa"
    }

    #[test]
    fn combining_mark_attachment_damages_painted_row() {
        use crate::performer::handler::Handler;

        let mut term = make_crosswords();
        term.input('e');
        term.reset_damage();

        term.input('\u{0301}');
        let extras = term.grid[Line(0)][Column(0)]
            .extras_id()
            .and_then(|id| term.grid.extras_table.get(id))
            .expect("combining mark extras");
        assert_eq!(extras.zerowidth, ['\u{0301}']);

        match term.damage() {
            TermDamage::Full => {}
            TermDamage::Partial(mut lines) => assert!(lines.any(|line| line.line == 0)),
        }
    }

    fn scrolled_back_term() -> Crosswords<VoidListener> {
        use crate::crosswords::grid::Scroll;
        use crate::performer::handler::Handler;

        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 6),
            CursorShape::Block,
            VoidListener,
            crate::event::WindowId::from(0),
            0,
            40,
        );
        for index in 0..300 {
            term.input((b'a' + (index % 26) as u8) as char);
            term.linefeed();
            term.carriage_return();
        }
        term.scroll_display(Scroll::Top);
        assert!(term.display_offset() > 0);
        term.reset_damage();
        term
    }

    #[test]
    fn sub_region_scroll_does_not_drift_history_viewport() {
        use crate::performer::handler::Handler;
        let mut term = scrolled_back_term();
        let offset = term.display_offset();

        term.grid.cursor.pos = Pos::new(Line(2), Column(0));
        term.delete_lines(2);
        assert_eq!(term.display_offset(), offset);
        term.insert_blank_lines(2);
        assert_eq!(term.display_offset(), offset);
        assert!(term.display_offset() <= term.history_size());
    }

    #[test]
    fn pinned_viewport_absorbs_top_anchored_history_scroll() {
        use crate::performer::handler::Handler;
        let mut term = new_term(10, 6);
        for _ in 0..20 {
            term.linefeed();
        }
        term.scroll_display(crate::crosswords::grid::Scroll::Delta(5));
        assert_eq!(term.display_offset(), 5);
        term.reset_damage();

        term.set_scrolling_region(1, Some(5));
        term.grid.cursor.pos = Pos::new(Line(4), Column(0));
        term.linefeed();
        assert_eq!(term.display_offset(), 6);
        assert!(term.display_offset() <= term.history_size());
        assert!(!matches!(
            term.peek_damage_event(),
            Some(TerminalDamage::Full)
        ));
    }

    #[test]
    fn pinned_viewport_slide_at_history_cap_is_full_damage() {
        use crate::performer::handler::Handler;
        let mut term = scrolled_back_term();
        let cap = term.history_size();
        assert_eq!(term.display_offset(), cap);

        term.set_scrolling_region(1, Some(5));
        term.grid.cursor.pos = Pos::new(Line(4), Column(0));
        term.linefeed();
        assert_eq!(term.history_size(), cap);
        assert_eq!(term.display_offset(), cap);
        assert!(matches!(
            term.peek_damage_event(),
            Some(TerminalDamage::Full)
        ));
    }

    #[test]
    fn resize_viewport_preserves_parser_created_content_anchor() {
        use crate::performer::handler::Processor;

        #[derive(Clone)]
        struct NoPtyInput;
        impl EventListener for NoPtyInput {
            fn send_event(&self, event: RioEvent, _id: WindowId) {
                assert!(!matches!(event, RioEvent::PtyWrite(..)));
            }
        }

        let fixture = || {
            let mut term = Crosswords::new(
                CrosswordsSize::new(180, 8),
                CursorShape::Block,
                NoPtyInput,
                WindowId::from(0),
                0,
                10_000,
            );
            let mut processor = Processor::default();
            let mut identity = 1usize;
            for row in 0..80 {
                for _ in 0..17 + (row % 9) * 13 {
                    // Identical text with unique input colors prevents a row
                    // count or substring search from acting as its own oracle.
                    let cell = format!(
                        "\x1b[38;2;{};{};{}mx",
                        identity >> 16,
                        (identity >> 8) & 255,
                        identity & 255
                    );
                    for chunk in cell.as_bytes().chunks(3) {
                        processor.advance(&mut term, chunk);
                    }
                    identity += 1;
                }
                processor.advance(&mut term, b"\x1b[0m\r\n");
            }
            term
        };
        let mut term = fixture();
        let mut control = fixture();
        term.scroll_display(Scroll::Delta(50));
        let start = Pos::new(Line(-(term.display_offset() as i32)), Column(0));
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(Pos::new(start.row, Column(4)), Side::Right);
        term.selection = Some(selection);

        let sizes = [
            (120, 9),
            (120, 5),
            (120, 12),
            (80, 20),
            (62, 3),
            (40, 16),
            (100, 7),
            (180, 40),
            (1, 8),
            (3, 7),
        ];
        for _ in 0..8 {
            for (columns, rows) in sizes.into_iter().chain(sizes.into_iter().rev()) {
                let old = term.visible_rows()[0][Column(0)];
                assert_eq!(old.c(), 'x');
                let identity = term.grid.style_of(&old);
                term.resize(CrosswordsSize::new(columns, rows));
                control.resize(CrosswordsSize::new(columns, rows));
                let visible = term.visible_rows();
                assert_eq!(visible.len(), rows);
                assert_eq!(
                    visible[0]
                        .inner
                        .iter()
                        .filter(|cell| {
                            cell.c() == 'x' && term.grid.style_of(cell) == identity
                        })
                        .count(),
                    1,
                    "scrolled content moved away from the top row at {columns}x{rows}"
                );
                assert_eq!(term.selection_to_string().as_deref(), Some("xxxxx"));
                assert_eq!(control.display_offset(), 0, "live-follow sibling moved");
                assert_eq!(term.history_size(), control.history_size());
                for row in term.grid.topmost_line().0..=term.grid.bottommost_line().0 {
                    assert_eq!(term.grid[Line(row)].inner, control.grid[Line(row)].inner);
                }
                let mut snapshot = Vec::new();
                let mut styles = Vec::new();
                let mut extras = rustc_hash::FxHashMap::default();
                term.snapshot_visible(
                    &TerminalDamage::Full,
                    columns,
                    &mut snapshot,
                    &mut styles,
                    &mut extras,
                );
                assert_eq!(snapshot[0].inner, visible[0].inner);
                assert_eq!(
                    snapshot[0]
                        .inner
                        .iter()
                        .filter(|cell| {
                            cell.c() == 'x'
                                && styles[cell.style_id() as usize] == identity
                        })
                        .count(),
                    1,
                    "renderer snapshot lost the content anchor"
                );
            }
        }
    }

    #[test]
    fn resize_viewport_preserves_inactive_normal_buffer_anchor() {
        use crate::performer::handler::Processor;
        let mut term = new_term(80, 8);
        let mut parser = Processor::default();
        for index in 0..80 {
            parser.advance(
                &mut term,
                format!(
                    "\x1b[38;5;{}m{}\x1b[0m\r\n",
                    index + 1,
                    "界e\u{301}".repeat(17)
                )
                .as_bytes(),
            );
        }
        term.scroll_display(Scroll::Delta(40));
        for (columns, rows) in [(3, 6), (2, 9), (17, 4), (80, 8)] {
            let old = term.visible_rows()[0][Column(0)];
            let identity = term.grid.style_of(&old);
            parser.advance(&mut term, b"\x1b[?1049hALT");
            assert_eq!(term.history_size(), 0);
            term.resize(CrosswordsSize::new(columns, rows));
            assert_eq!(term.display_offset(), 0);
            assert_eq!(term.history_size(), 0);
            parser.advance(&mut term, b"\x1b[?1049l");
            assert!(term.display_offset() > 0);
            assert!(
                term.visible_rows()[0].inner.iter().any(|cell| {
                    cell.c() == old.c() && term.grid.style_of(cell) == identity
                }),
                "inactive normal content drifted at {columns}x{rows}"
            );
        }
    }

    #[test]
    fn resize_viewport_keeps_blank_hard_line_anchor() {
        use crate::performer::handler::Processor;
        let mut term = new_term(80, 8);
        let mut parser = Processor::default();
        for index in 0..30 {
            parser.advance(
                &mut term,
                format!(
                    "before-{index} {}\r\n\r\n\x1b[38;5;{}mafter-{index}\x1b[0m\r\n",
                    "x".repeat(31),
                    index + 1
                )
                .as_bytes(),
            );
        }
        term.scroll_display(Scroll::Delta(term.history_size() as i32 - 31));
        let after = term.visible_rows()[1][Column(0)];
        let identity = term.grid.style_of(&after);
        for (columns, rows) in [(7, 4), (80, 12), (2, 3), (100, 8)] {
            term.resize(CrosswordsSize::new(columns, rows));
            let visible = term.visible_rows();
            assert!(visible[0]
                .inner
                .iter()
                .all(|cell| matches!(cell.c(), '\0' | ' ')));
            assert_eq!(visible[1][Column(0)].c(), 'a');
            assert_eq!(term.grid.style_of(&visible[1][Column(0)]), identity);
        }
    }

    #[test]
    fn resize_viewport_handles_eviction_and_history_absorption() {
        use crate::performer::handler::Processor;
        let mut term = Crosswords::new(
            CrosswordsSize::new(40, 4),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            8,
        );
        let mut parser = Processor::default();
        for index in 0..30 {
            parser.advance(
                &mut term,
                format!("\x1b[38;5;{}mabcdefghijklmnopqrst\x1b[0m\r\n", index + 1)
                    .as_bytes(),
            );
        }
        term.scroll_display(Scroll::Top);
        let old = term.visible_rows()[0][Column(0)];
        let identity = term.grid.style_of(&old);
        term.resize(CrosswordsSize::new(1, 4));
        assert_eq!(term.display_offset(), term.history_size());
        assert!(
            (term.grid.topmost_line().0..=term.grid.bottommost_line().0).all(|row| {
                term.grid[Line(row)]
                    .inner
                    .iter()
                    .all(|cell| term.grid.style_of(cell) != identity)
            }),
            "the small history fixture must really evict its former anchor"
        );
        term.resize(CrosswordsSize::new(40, 40));
        assert_eq!(term.history_size(), 0);
        assert_eq!(term.display_offset(), 0);
        assert_eq!(term.visible_rows().len(), 40);
    }

    #[test]
    fn resize_keeps_pinned_offset_within_available_history() {
        let mut term = scrolled_back_term();
        for size in [(10, 9), (10, 4), (7, 8), (160, 2), (2, 80), (10, 6)] {
            term.resize(CrosswordsSize::new(size.0, size.1));
            assert!(
                term.display_offset() <= term.history_size(),
                "{}x{} left offset {} beyond history {}",
                size.0,
                size.1,
                term.display_offset(),
                term.history_size()
            );
        }
    }

    #[test]
    fn consuming_damage_quiesces_cursor_only_events() {
        use crate::performer::handler::Handler;
        let mut term = new_term(10, 4);
        term.reset_damage();
        assert!(term.peek_damage_event().is_none());

        term.input('x');
        assert!(term.peek_damage_event().is_some());
        term.reset_damage();
        assert!(term.peek_damage_event().is_none());
    }

    #[test]
    fn test_line_damage_approach() {
        use crate::ansi::CursorShape;
        use crate::crosswords::CrosswordsSize;
        use crate::event::{VoidListener, WindowId};

        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Reset damage to start clean
        term.reset_damage();

        // Move cursor to line 2 and damage that line
        term.goto(Line(2), Column(3));
        term.damage_cursor_line();

        let damage_result = {
            let damage = term.damage();
            match damage {
                TermDamage::Partial(iter) => {
                    let damaged_lines: Vec<_> = iter.collect();
                    damaged_lines
                        .iter()
                        .find(|line| line.line == 2)
                        .map(|line| line.damaged)
                }
                TermDamage::Full => Some(true), // Full damage
            }
        };

        // Should damage line 2
        assert_eq!(damage_result, Some(true), "Should damage line 2");
        term.reset_damage();

        // Test the general damage_line method
        term.damage_line(5);

        let damage_result_2 = {
            let damage = term.damage();
            match damage {
                TermDamage::Partial(iter) => {
                    let damaged_lines: Vec<_> = iter.collect();
                    damaged_lines
                        .iter()
                        .find(|line| line.line == 5)
                        .map(|line| line.damaged)
                }
                TermDamage::Full => Some(true),
            }
        };

        // Should damage line 5
        assert_eq!(damage_result_2, Some(true), "Should damage line 5");
    }

    /// Unit tests for keyboard mode stack functionality
    /// These tests verify the push, pop, and set operations for the keyboard mode stack
    /// which was refactored in commit 7cfd5f73a1934f641174ed3fe335b6f37cb75316
    ///
    /// Test coverage:
    /// - test_keyboard_mode_push_pop: Basic push and pop operations
    /// - test_keyboard_mode_stack_wraparound: Stack overflow protection and wraparound
    /// - test_keyboard_mode_pop_excessive: Handling of excessive pop operations
    /// - test_keyboard_mode_set_replace: Replace behavior for keyboard modes
    /// - test_keyboard_mode_set_union: Union behavior for keyboard modes
    /// - test_keyboard_mode_set_difference: Difference behavior for keyboard modes
    /// - test_keyboard_mode_report: Current mode reporting functionality
    /// - test_keyboard_mode_reset: Terminal reset behavior on keyboard stack
    /// - test_keyboard_mode_stack_underflow_protection: Stack underflow protection

    #[test]
    fn test_keyboard_mode_push_pop() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Initial state: stack should be empty with NO_MODE
        assert_eq!(
            term.keyboard_mode_stack[term.keyboard_mode_idx],
            KeyboardModes::NO_MODE.bits()
        );
        assert_eq!(term.keyboard_mode_idx, 0);

        // Push first mode using Handler trait
        Handler::push_keyboard_mode(&mut term, KeyboardModes::DISAMBIGUATE_ESC_CODES);
        assert_eq!(term.keyboard_mode_idx, 1);
        assert_eq!(
            term.keyboard_mode_stack[1],
            KeyboardModes::DISAMBIGUATE_ESC_CODES.bits()
        );

        // Push second mode
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_EVENT_TYPES);
        assert_eq!(term.keyboard_mode_idx, 2);
        assert_eq!(
            term.keyboard_mode_stack[2],
            KeyboardModes::REPORT_EVENT_TYPES.bits()
        );

        // Pop one mode using Handler trait
        Handler::pop_keyboard_modes(&mut term, 1);
        assert_eq!(term.keyboard_mode_idx, 1);
        assert_eq!(term.keyboard_mode_stack[2], KeyboardModes::NO_MODE.bits()); // Should be cleared

        // Pop remaining mode
        Handler::pop_keyboard_modes(&mut term, 1);
        assert_eq!(term.keyboard_mode_idx, 0);
        assert_eq!(term.keyboard_mode_stack[1], KeyboardModes::NO_MODE.bits()); // Should be cleared
    }

    #[test]
    fn test_keyboard_mode_stack_wraparound() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Fill the stack to maximum depth using Handler trait
        for i in 0..KEYBOARD_MODE_STACK_MAX_DEPTH {
            Handler::push_keyboard_mode(&mut term, KeyboardModes::DISAMBIGUATE_ESC_CODES);
            assert_eq!(
                term.keyboard_mode_idx,
                (i + 1) % KEYBOARD_MODE_STACK_MAX_DEPTH
            );
        }

        // Push one more - should wrap around
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_EVENT_TYPES);
        assert_eq!(term.keyboard_mode_idx, 1); // Should wrap to 1
        assert_eq!(
            term.keyboard_mode_stack[1],
            KeyboardModes::REPORT_EVENT_TYPES.bits()
        );
    }

    #[test]
    fn test_keyboard_mode_pop_excessive() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Push a few modes using Handler trait
        Handler::push_keyboard_mode(&mut term, KeyboardModes::DISAMBIGUATE_ESC_CODES);
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_EVENT_TYPES);
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_ALTERNATE_KEYS);

        // Pop more modes than exist - should clear everything
        Handler::pop_keyboard_modes(&mut term, KEYBOARD_MODE_STACK_MAX_DEPTH as u16);

        assert_eq!(term.keyboard_mode_idx, 0);
        // All modes should be cleared to NO_MODE
        for i in 0..KEYBOARD_MODE_STACK_MAX_DEPTH {
            assert_eq!(term.keyboard_mode_stack[i], KeyboardModes::NO_MODE.bits());
        }
    }

    #[test]
    fn test_keyboard_mode_set_replace() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Set initial mode using Handler trait method
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::DISAMBIGUATE_ESC_CODES,
            KeyboardModesApplyBehavior::Replace,
        );
        assert_eq!(
            term.keyboard_mode_stack[term.keyboard_mode_idx],
            KeyboardModes::DISAMBIGUATE_ESC_CODES.bits()
        );

        // Replace with different mode
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::REPORT_EVENT_TYPES,
            KeyboardModesApplyBehavior::Replace,
        );
        assert_eq!(
            term.keyboard_mode_stack[term.keyboard_mode_idx],
            KeyboardModes::REPORT_EVENT_TYPES.bits()
        );
    }

    #[test]
    fn test_keyboard_mode_set_union() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Set initial mode using Handler trait method
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::DISAMBIGUATE_ESC_CODES,
            KeyboardModesApplyBehavior::Replace,
        );

        // Add another mode using union
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::REPORT_EVENT_TYPES,
            KeyboardModesApplyBehavior::Union,
        );

        let expected = KeyboardModes::DISAMBIGUATE_ESC_CODES.bits()
            | KeyboardModes::REPORT_EVENT_TYPES.bits();
        assert_eq!(term.keyboard_mode_stack[term.keyboard_mode_idx], expected);
    }

    #[test]
    fn test_keyboard_mode_set_difference() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Set combined mode using Handler trait method
        let combined_mode =
            KeyboardModes::DISAMBIGUATE_ESC_CODES | KeyboardModes::REPORT_EVENT_TYPES;
        Handler::set_keyboard_mode(
            &mut term,
            combined_mode,
            KeyboardModesApplyBehavior::Replace,
        );

        // Remove one mode using difference
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::REPORT_EVENT_TYPES,
            KeyboardModesApplyBehavior::Difference,
        );

        assert_eq!(
            term.keyboard_mode_stack[term.keyboard_mode_idx],
            KeyboardModes::DISAMBIGUATE_ESC_CODES.bits()
        );
    }

    #[test]
    fn test_keyboard_mode_report() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let listener = VoidListener {};
        let mut term =
            Crosswords::new(size, CursorShape::Block, listener, window_id, 0, 10_000);

        // Push a mode and test reporting using Handler trait
        Handler::push_keyboard_mode(&mut term, KeyboardModes::DISAMBIGUATE_ESC_CODES);

        // The report_keyboard_mode function sends an event through event_proxy
        // We can't easily test the exact output without mocking the event system,
        // but we can verify the current mode is correctly retrieved
        let current_mode = term.keyboard_mode_stack[term.keyboard_mode_idx];
        assert_eq!(current_mode, KeyboardModes::DISAMBIGUATE_ESC_CODES.bits());
    }

    #[test]
    fn test_keyboard_mode_reset() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Push several modes
        Handler::push_keyboard_mode(&mut term, KeyboardModes::DISAMBIGUATE_ESC_CODES);
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_EVENT_TYPES);
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_ALTERNATE_KEYS);

        // Reset terminal using Handler trait - use reset_state method
        term.reset_state();

        // Verify stack is reset
        assert_eq!(term.keyboard_mode_idx, 0);
        assert_eq!(term.inactive_keyboard_mode_idx, 0);
        for i in 0..KEYBOARD_MODE_STACK_MAX_DEPTH {
            assert_eq!(term.keyboard_mode_stack[i], 0);
            assert_eq!(term.inactive_keyboard_mode_stack[i], 0);
        }
    }

    #[test]
    fn test_keyboard_mode_stack_underflow_protection() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Start at index 0, try to pop using Handler trait - should wrap correctly
        assert_eq!(term.keyboard_mode_idx, 0);

        Handler::pop_keyboard_modes(&mut term, 1);

        // With wraparound logic, index should wrap to max-1
        let expected_idx = (0_usize.wrapping_sub(1)) % KEYBOARD_MODE_STACK_MAX_DEPTH;
        assert_eq!(term.keyboard_mode_idx, expected_idx);
        assert_eq!(term.keyboard_mode_stack[0], KeyboardModes::NO_MODE.bits()); // Should be cleared
    }

    #[test]
    fn terminal_reset_retires_unfinished_image_allocations() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(10, 10),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            10,
        );
        let mut parser = crate::performer::handler::Processor::default();
        parser.advance(&mut terminal, b"\x1b_Ga=t,m=1,i=11;AAAA\x1b\\");
        assert!(terminal
            .graphics
            .kitty_chunking_state
            .pending_deadline()
            .is_some());
        parser.advance(&mut terminal, b"\x1bc");
        assert_eq!(
            terminal.graphics.kitty_chunking_state.pending_deadline(),
            None
        );
    }

    #[test]
    fn terminal_output_cannot_acquire_clipboard_authority() {
        use std::{cell::RefCell, rc::Rc};
        #[derive(Clone)]
        struct Capture(Rc<RefCell<Vec<RioEvent>>>);
        impl EventListener for Capture {
            fn send_event(&self, event: RioEvent, _: WindowId) {
                self.0.borrow_mut().push(event);
            }
        }
        for route in [0, 42] {
            for selector in ["c", "p", "s"] {
                for terminator in ["\x07", "\x1b\\"] {
                    for payload in ["?", "c3ludGhldGlj", ""] {
                        let events = Rc::new(RefCell::new(Vec::new()));
                        let mut terminal = Crosswords::new(
                            CrosswordsSize::new(10, 10),
                            CursorShape::Block,
                            Capture(events.clone()),
                            WindowId::from(0),
                            route,
                            10,
                        );
                        let mut parser = crate::performer::handler::Processor::default();
                        parser.advance(
                            &mut terminal,
                            format!("\x1b]52;{selector};{payload}{terminator}")
                                .as_bytes(),
                        );
                        assert!(
                            events.borrow().iter().all(|event| !matches!(
                                event,
                                RioEvent::ClipboardLoad(..)
                                    | RioEvent::ClipboardStore(..)
                            )),
                            "terminal output must not emit privileged clipboard requests"
                        );
                        // Only a query is answered, with nothing in it.
                        let replies: Vec<String> = events
                            .borrow()
                            .iter()
                            .filter_map(|event| match event {
                                RioEvent::PtyWrite(_, text) => Some(text.clone()),
                                _ => None,
                            })
                            .collect();
                        let expected = (payload == "?")
                            .then(|| format!("\x1b]52;{selector};{terminator}"));
                        assert_eq!(replies, Vec::from_iter(expected));
                    }
                }
            }
        }
    }

    #[test]
    fn test_xtversion_report() {
        use std::cell::RefCell;
        use std::rc::Rc;

        // Create a custom event listener that captures PtyWrite events
        #[derive(Clone)]
        struct TestListener {
            events: Rc<RefCell<Vec<RioEvent>>>,
        }

        impl EventListener for TestListener {
            fn send_event(&self, event: RioEvent, _id: WindowId) {
                self.events.borrow_mut().push(event);
            }
        }

        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let events = Rc::new(RefCell::new(Vec::new()));
        let listener = TestListener {
            events: events.clone(),
        };
        let mut term =
            Crosswords::new(size, CursorShape::Block, listener, window_id, 0, 10_000);

        // Call report_version using Handler trait
        Handler::report_version(&mut term);

        // Verify that a PtyWrite event was sent
        let captured_events = events.borrow();
        assert_eq!(captured_events.len(), 1, "Should have sent one event");

        // Verify the event is PtyWrite with the correct format
        match &captured_events[0] {
            RioEvent::PtyWrite(_route_id, text) => {
                // Expected format: DCS > | Rio {version} ST
                // DCS = \x1bP, ST = \x1b\\
                assert!(
                    text.starts_with("\x1bP>|Rio "),
                    "Should start with DCS>|Rio"
                );
                assert!(text.ends_with("\x1b\\"), "Should end with ST");

                // Extract version from the response
                let version = env!("CARGO_PKG_VERSION");
                let expected = format!("\x1bP>|Rio {}\x1b\\", version);
                assert_eq!(
                    text, &expected,
                    "XTVERSION response should match expected format"
                );
            }
            other => panic!("Expected PtyWrite event, got {:?}", other),
        }
    }

    #[test]
    fn set_title_emits_title_event() {
        use std::cell::RefCell;
        use std::rc::Rc;

        #[derive(Clone)]
        struct TestListener {
            events: Rc<RefCell<Vec<RioEvent>>>,
        }

        impl EventListener for TestListener {
            fn send_event(&self, event: RioEvent, _id: WindowId) {
                self.events.borrow_mut().push(event);
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 10),
            CursorShape::Block,
            TestListener {
                events: events.clone(),
            },
            WindowId::from(0),
            0,
            10,
        );

        Handler::set_title(&mut term, Some("my title".to_string()));

        assert_eq!(term.title, "my title");
        assert!(
            events
                .borrow()
                .iter()
                .any(|e| matches!(e, RioEvent::Title(t) if t == "my title")),
            "set_title should emit RioEvent::Title"
        );
    }

    #[test]
    fn long_titles_are_cut_between_characters() {
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 10),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            10,
        );

        let longest = "\u{e9}".repeat(TITLE_MAX_CHARS);
        Handler::set_title(&mut term, Some(longest.clone()));
        assert_eq!(term.title, longest);

        Handler::set_title(&mut term, Some("\u{1f600}".repeat(TITLE_MAX_CHARS * 8)));
        assert_eq!(term.title, "\u{1f600}".repeat(TITLE_MAX_CHARS));
        assert!(term.title.capacity() <= TITLE_MAX_CHARS * 4);

        // The title stack keeps only what was kept as the title.
        Handler::push_title(&mut term);
        Handler::set_title(&mut term, None);
        Handler::pop_title(&mut term);
        assert_eq!(term.title.chars().count(), TITLE_MAX_CHARS);
    }

    #[test]
    fn bell_bursts_emit_one_event_per_interval() {
        use std::cell::RefCell;
        use std::rc::Rc;

        #[derive(Clone)]
        struct BellCounter {
            bells: Rc<RefCell<usize>>,
        }

        impl EventListener for BellCounter {
            fn send_event(&self, event: RioEvent, _id: WindowId) {
                if matches!(event, RioEvent::Bell(_)) {
                    *self.bells.borrow_mut() += 1;
                }
            }
        }

        let bells = Rc::new(RefCell::new(0));
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 10),
            CursorShape::Block,
            BellCounter {
                bells: bells.clone(),
            },
            WindowId::from(0),
            0,
            10,
        );
        let mut parser = crate::performer::handler::Processor::default();
        parser.advance(&mut term, &[0x07_u8; 4096]);
        assert_eq!(*bells.borrow(), 1, "a BEL burst rings once");

        // The next bell after the interval rings again.
        term.last_bell = term
            .last_bell
            .and_then(|last| last.checked_sub(MIN_BELL_INTERVAL));
        parser.advance(&mut term, b"\x07\x07");
        assert_eq!(*bells.borrow(), 2);
    }

    #[test]
    fn bell_due_respects_the_minimum_interval() {
        let now = crate::time::Instant::now();
        let later = now + MIN_BELL_INTERVAL;
        assert!(bell_due(None, now));
        assert!(!bell_due(Some(now), now));
        assert!(!bell_due(
            Some(now),
            later - crate::time::Duration::from_millis(1)
        ));
        assert!(bell_due(Some(now), later));
        // A clock that appears to step backwards never unlocks a bell.
        assert!(!bell_due(Some(later), now));
    }

    #[test]
    fn test_keyboard_mode_syncs_with_mode() {
        let size = CrosswordsSize::new(10, 10);
        let window_id = WindowId::from(0);
        let mut term = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        // Initially, no keyboard mode should be set
        assert!(!term.mode().contains(Mode::DISAMBIGUATE_ESC_CODES));
        assert!(!term.mode().contains(Mode::REPORT_ALL_KEYS_AS_ESC));

        // Push DISAMBIGUATE_ESC_CODES
        Handler::push_keyboard_mode(&mut term, KeyboardModes::DISAMBIGUATE_ESC_CODES);
        assert!(
            term.mode().contains(Mode::DISAMBIGUATE_ESC_CODES),
            "mode() should contain DISAMBIGUATE_ESC_CODES after push"
        );
        assert!(!term.mode().contains(Mode::REPORT_ALL_KEYS_AS_ESC));

        // Push REPORT_ALL_KEYS_AS_ESC (replaces previous mode at this stack level)
        Handler::push_keyboard_mode(&mut term, KeyboardModes::REPORT_ALL_KEYS_AS_ESC);
        assert!(
            term.mode().contains(Mode::REPORT_ALL_KEYS_AS_ESC),
            "mode() should contain REPORT_ALL_KEYS_AS_ESC after push"
        );
        assert!(!term.mode().contains(Mode::DISAMBIGUATE_ESC_CODES),
            "mode() should not contain DISAMBIGUATE_ESC_CODES after pushing different mode"
        );

        // Pop back to previous level
        Handler::pop_keyboard_modes(&mut term, 1);
        assert!(
            term.mode().contains(Mode::DISAMBIGUATE_ESC_CODES),
            "mode() should contain DISAMBIGUATE_ESC_CODES after pop"
        );
        assert!(
            !term.mode().contains(Mode::REPORT_ALL_KEYS_AS_ESC),
            "mode() should not contain REPORT_ALL_KEYS_AS_ESC after pop"
        );

        // Test set_keyboard_mode with Union
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::REPORT_EVENT_TYPES,
            KeyboardModesApplyBehavior::Union,
        );
        assert!(
            term.mode().contains(Mode::DISAMBIGUATE_ESC_CODES),
            "mode() should still contain DISAMBIGUATE_ESC_CODES after union"
        );
        assert!(
            term.mode().contains(Mode::REPORT_EVENT_TYPES),
            "mode() should contain REPORT_EVENT_TYPES after union"
        );

        // Test set_keyboard_mode with Replace
        Handler::set_keyboard_mode(
            &mut term,
            KeyboardModes::REPORT_ALTERNATE_KEYS,
            KeyboardModesApplyBehavior::Replace,
        );
        assert!(
            term.mode().contains(Mode::REPORT_ALTERNATE_KEYS),
            "mode() should contain REPORT_ALTERNATE_KEYS after replace"
        );
        assert!(
            !term.mode().contains(Mode::DISAMBIGUATE_ESC_CODES),
            "mode() should not contain DISAMBIGUATE_ESC_CODES after replace"
        );
        assert!(
            !term.mode().contains(Mode::REPORT_EVENT_TYPES),
            "mode() should not contain REPORT_EVENT_TYPES after replace"
        );
    }

    /// Insert a small sixel graphic and verify that every cell in the
    /// image span carries the GRAPHICS flag with a valid extras_id
    /// pointing to a GraphicCell in the extras table.
    #[test]
    fn sixel_stores_placement_spanning_cells() {
        let size = CrosswordsSize::new(20, 10);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        cw.graphics.cell_width = 10.0;
        cw.graphics.cell_height = 10.0;

        let graphic = GraphicData {
            id: rio_graphics::GraphicId::new(0),
            width: 20,
            height: 20,
            pixels: vec![0u8; 20 * 20 * 4],
            color_type: rio_graphics::ColorType::Rgba,
            is_opaque: true,
            display_width: None,
            display_height: None,
            resize: None,
            transmit_time: crate::time::Instant::now(),
        };

        cw.insert_graphic(graphic, None, None);

        // One placement spanning rows 0..2 x cols 0..2; cells stay
        // untouched (placements are the single source of truth).
        assert_eq!(cw.graphics.atlas_placements.len(), 1);
        let p = &cw.graphics.atlas_placements[0];
        assert_eq!((p.abs_row, p.col, p.columns, p.rows), (0, 0, 2, 2));
        assert!(cw.grid[Line(0)][Column(0)].extras_id().is_none());
        // The placement holds the image key alive.
        assert_eq!(cw.graphics.atlas_key_refs.len(), 1);
    }

    /// Verify that `cell_graphic()` reads the first GraphicCell back.
    #[test]
    fn insert_graphic_creates_and_replaces_placements() {
        let size = CrosswordsSize::new(20, 10);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        cw.graphics.cell_width = 10.0;
        cw.graphics.cell_height = 10.0;

        let graphic = GraphicData {
            id: rio_graphics::GraphicId::new(0),
            width: 10,
            height: 10,
            pixels: vec![0u8; 10 * 10 * 4],
            color_type: rio_graphics::ColorType::Rgba,
            is_opaque: true,
            display_width: None,
            display_height: None,
            resize: None,
            transmit_time: crate::time::Instant::now(),
        };
        cw.insert_graphic(graphic.clone(), None, Some(1));

        assert_eq!(cw.graphics.atlas_placements.len(), 1);
        let p = &cw.graphics.atlas_placements[0];
        assert_eq!((p.abs_row, p.col, p.columns, p.rows), (0, 0, 1, 1));

        // A second image fully covering the first replaces it.
        cw.grid.cursor.pos = Pos::new(Line(0), Column(0));
        cw.insert_graphic(graphic, None, Some(1));
        assert_eq!(cw.graphics.atlas_placements.len(), 1);
        assert_eq!(cw.graphics.atlas_key_refs.len(), 1);
    }

    /// Headless embedders never set `graphics.cell_width`/`cell_height`;
    /// inserting a graphic then must be a no-op instead of panicking in the
    /// row-fill loop (`step_by(0)`).
    #[test]
    fn insert_graphic_without_cell_dimensions_is_noop() {
        let size = CrosswordsSize::new(20, 10);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        let graphic = GraphicData {
            id: rio_graphics::GraphicId::new(0),
            width: 10,
            height: 10,
            pixels: vec![0u8; 10 * 10 * 4],
            color_type: rio_graphics::ColorType::Rgba,
            is_opaque: true,
            display_width: None,
            display_height: None,
            resize: None,
            transmit_time: crate::time::Instant::now(),
        };
        cw.insert_graphic(graphic, None, Some(1));
        assert!(cw.graphics.atlas_placements.is_empty());
    }

    // ------------------------------------------------------------------
    // Legacy emoji presentation variation selectors (VS15 / VS16).
    // ------------------------------------------------------------------

    fn new_term(cols: usize, rows: usize) -> Crosswords<VoidListener> {
        let size = CrosswordsSize::new(cols, rows);
        let window_id = crate::event::WindowId::from(0);
        Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        )
    }

    /// Sweeping an unused extras slot must also remove its interned lookup;
    /// otherwise allocating identical content could return a dead slot ID.
    #[test]
    fn reclaim_purges_interning_lookup() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 2);
        cw.input('e');
        cw.input('\u{301}');
        let content = cw
            .grid
            .extras_table
            .get(cw.grid[Line(0)][Column(0)].extras_id().unwrap())
            .unwrap()
            .clone();

        cw.clear_screen(ClearMode::All);
        cw.grid.reclaim_extras();
        let id = cw.grid.alloc_extras(content.clone());
        assert_ne!(id, 0);
        assert_eq!(cw.grid.extras_table.get(id), Some(&content));
    }

    #[test]
    fn legacy_text_emoji_vs16_keeps_width() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        // 🎟 (U+1F39F, EAW=N, default text presentation) then VS16.
        cw.input('\u{1F39F}');
        cw.input('\u{FE0F}');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].c(), '\u{1F39F}');
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Narrow);
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Narrow);
        assert_eq!(cw.grid.cursor.pos.col, Column(1));
        assert!(!cw.grid.cursor.should_wrap);
        // VS16 is retained as combining data without affecting layout.
        let extras_id = cw.grid[row][Column(0)].extras_id().unwrap();
        assert_eq!(
            cw.grid.extras_table.get(extras_id).unwrap().zerowidth,
            ['\u{FE0F}']
        );
    }

    #[test]
    fn legacy_variation_selector_dropped_off_emoji_base() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        cw.input('a');
        cw.input('\u{FE0F}');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].c(), 'a');
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Narrow);
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Narrow);
        assert_eq!(cw.grid.cursor.pos.col, Column(1));
        assert!(cw.grid[row][Column(0)].extras_id().is_none());

        // Ordinary combining marks continue to attach to non-emoji bases.
        cw.input('\u{0301}');
        let extras_id = cw.grid[row][Column(0)].extras_id().unwrap();
        assert_eq!(
            cw.grid.extras_table.get(extras_id).unwrap().zerowidth,
            ['\u{0301}']
        );
    }

    /// A mark on one hyperlinked cell must not spread to the rest of the link:
    /// every cell written under an OSC 8 hyperlink shares the cursor template's
    /// extras slot, so the mark has to go into a copy.
    #[test]
    fn combining_mark_keeps_the_rest_of_a_hyperlink_unmarked() {
        use crate::crosswords::square::Hyperlink;
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        cw.set_hyperlink(Some(Hyperlink::new(Some("link"), "https://example.test/")));
        cw.input('a');
        cw.input('b');
        cw.input('\u{0301}');
        // A second mark extends the marked cell's own slot, not the link's.
        cw.input('\u{0302}');
        cw.input('c');

        let extras = |col: usize| {
            cw.grid[Line(0)][Column(col)]
                .extras_id()
                .and_then(|id| cw.grid.extras_table.get(id))
                .cloned()
                .expect("a hyperlinked cell keeps its extras")
        };
        let (a, b, c) = (extras(0), extras(1), extras(2));
        assert!(a.zerowidth.is_empty());
        assert_eq!(b.zerowidth, ['\u{0301}', '\u{0302}']);
        assert!(c.zerowidth.is_empty());
        for cell in [&a, &b, &c] {
            assert_eq!(
                cell.hyperlink.as_ref().map(Hyperlink::uri),
                Some("https://example.test/")
            );
        }
    }

    /// A flood of marks on one base (`e`, U+0301 and `ESC[65535b`) keeps the
    /// first marks and drops the rest instead of growing the cell.
    #[test]
    fn combining_marks_are_capped_per_cell() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        cw.input('e');
        for _ in 0..MAX_ZEROWIDTH_PER_CELL * 4 {
            cw.input('\u{0301}');
        }

        let id = cw.grid[Line(0)][Column(0)].extras_id().unwrap();
        let marks = &cw.grid.extras_table.get(id).unwrap().zerowidth;
        assert_eq!(marks.len(), MAX_ZEROWIDTH_PER_CELL);

        // The next character still lands in the next cell, without marks.
        cw.input('x');
        assert_eq!(cw.grid[Line(0)][Column(1)].c(), 'x');
        assert!(cw.grid[Line(0)][Column(1)].extras_id().is_none());
    }

    /// Marks below the cap keep arriving in order.
    #[test]
    fn combining_marks_below_the_cap_are_all_kept() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        cw.input('a');
        cw.input('\u{0301}');
        cw.input('\u{0302}');
        cw.input('\u{0303}');

        let id = cw.grid[Line(0)][Column(0)].extras_id().unwrap();
        assert_eq!(
            cw.grid.extras_table.get(id).unwrap().zerowidth,
            ['\u{0301}', '\u{0302}', '\u{0303}']
        );
    }

    #[test]
    fn vs16_on_already_wide_emoji_is_noop() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        // 🤝 (U+1F91D, EAW=W, already wide).
        cw.input('\u{1F91D}');
        cw.input('\u{FE0F}');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Wide);
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Spacer);
        assert_eq!(cw.grid.cursor.pos.col, Column(2));
    }

    #[test]
    fn vs15_keeps_default_emoji_width() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        // 👍 (U+1F44D THUMBS UP) defaults to emoji presentation. It is
        // listed in emoji-variation-sequences.txt with a VS15 narrowing
        // sequence (unlike e.g. 🤝 U+1F91D, which has no VS entry at all).
        cw.input('\u{1F44D}');
        cw.input('\u{FE0E}');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].c(), '\u{1F44D}');
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Wide);
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Spacer);
        assert_eq!(cw.grid.cursor.pos.col, Column(2));
        assert!(!cw.grid.cursor.should_wrap);
    }

    #[test]
    fn vs15_on_non_listed_emoji_is_noop() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        // 🤝 (U+1F91D) is default-emoji but has no VS entry, so VS15
        // cannot narrow it — the grid must keep the Wide+Spacer pair.
        cw.input('\u{1F91D}');
        cw.input('\u{FE0E}');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Wide);
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Spacer);
        assert_eq!(cw.grid.cursor.pos.col, Column(2));
    }

    #[test]
    fn vs16_at_column_zero_noop() {
        use crate::performer::handler::Handler;
        let mut cw = new_term(10, 3);
        // VS16 with no preceding base must be ignored.
        cw.input('\u{FE0F}');
        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Narrow);
        assert_eq!(cw.grid.cursor.pos.col, Column(0));
    }

    #[test]
    fn vs16_at_last_column_preserves_pending_wrap() {
        use crate::performer::handler::Handler;
        // Width 3 so that a 1-cell base at col 2 has no room for a spacer.
        let mut cw = new_term(3, 3);
        cw.input('a');
        cw.input('a');
        cw.input('\u{1F39F}');
        // Cursor at col 2 with should_wrap=true after writing base in last col.
        assert!(cw.grid.cursor.should_wrap);
        cw.input('\u{FE0F}');

        // Selector attachment does not consume the pending wrap or move the
        // base; the next width-bearing character owns that transition.
        assert_eq!(cw.grid[Line(0)][Column(0)].c(), 'a');
        assert_eq!(cw.grid[Line(0)][Column(1)].c(), 'a');
        assert_eq!(cw.grid[Line(0)][Column(2)].c(), '\u{1F39F}');
        assert_eq!(cw.grid[Line(0)][Column(2)].wide(), Wide::Narrow);
        assert_eq!(cw.grid[Line(1)][Column(0)].c(), '\0');
        assert_eq!(cw.grid.cursor.pos.row, Line(0));
        assert_eq!(cw.grid.cursor.pos.col, Column(2));
        assert!(cw.grid.cursor.should_wrap);
    }

    #[test]
    fn vs16_at_last_column_preserves_and_extends_base_extras() {
        use crate::performer::handler::Handler;
        // Attach a combining mark before VS16 and confirm the existing data
        // remains on the same final-column cell while the selector joins it.
        let mut cw = new_term(3, 3);
        cw.input('a');
        cw.input('a');
        cw.input('\u{1F39F}');
        // U+200D ZERO WIDTH JOINER attaches to the base as zerowidth.
        cw.input('\u{200D}');
        let original_extras = cw.grid[Line(0)][Column(2)].extras_id();
        assert!(original_extras.is_some());

        cw.input('\u{FE0F}');

        let final_extras = cw.grid[Line(0)][Column(2)].extras_id().unwrap();
        assert_eq!(final_extras, original_extras.unwrap());
        assert_eq!(
            cw.grid.extras_table.get(final_extras).unwrap().zerowidth,
            ['\u{200D}', '\u{FE0F}']
        );
        assert_eq!(cw.grid[Line(0)][Column(2)].wide(), Wide::Narrow);
        assert_eq!(cw.grid.cursor.pos.row, Line(0));
        assert!(cw.grid.cursor.should_wrap);
    }

    #[test]
    fn sequential_selectors_leave_legacy_width_unchanged() {
        use crate::performer::handler::Handler;
        // Both selectors attach, but neither changes the width chosen for the
        // base by legacy per-codepoint wcwidth semantics.
        let mut cw = new_term(10, 3);
        cw.input('\u{1F39F}');
        cw.input('\u{FE0F}');
        cw.input('\u{FE0E}');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].wide(), Wide::Narrow);
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Narrow);
        assert_eq!(cw.grid.cursor.pos.col, Column(1));
    }

    #[test]
    fn following_char_uses_legacy_selector_width() {
        use crate::performer::handler::Handler;
        // The next character follows the width the application can predict;
        // the selector itself consumes no cell.
        let mut cw = new_term(10, 3);
        cw.input('"');
        cw.input('\u{1F39F}');
        cw.input('\u{FE0F}');
        cw.input('"');

        let row = Line(0);
        assert_eq!(cw.grid[row][Column(0)].c(), '"');
        assert_eq!(cw.grid[row][Column(1)].c(), '\u{1F39F}');
        assert_eq!(cw.grid[row][Column(1)].wide(), Wide::Narrow);
        assert_eq!(cw.grid[row][Column(2)].c(), '"');
        assert_eq!(cw.grid.cursor.pos.col, Column(3));
    }

    /// End-to-end: feed rio the exact byte sequence `kitten icat
    /// --unicode-placeholder` emits and verify the grid ends up with the
    /// expected U+10EEEE cells, fg colors, and diacritics. Reproduces
    /// the wire protocol from kitty's `kittens/icat/transmit.go:221`
    /// (`write_unicode_placeholder`) — `\e[38:2:R:G:Bm` foreground +
    /// per-cell `<U+10EEEE><row diac><col diac><high diac>` payload.
    #[test]
    fn icat_unicode_placeholder_wire_sequence_lands_in_grid() {
        use crate::ansi::kitty_virtual::{DIACRITICS, PLACEHOLDER};

        let size = CrosswordsSize::new(40, 20);
        let columns = size.columns;
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = crate::performer::handler::Processor::default();

        // 32-bit image_id with high byte non-zero (matches icat's
        // rejection-sample loop in `transmit.go:280-288`).
        let image_id: u32 = 0x0201_0203;
        let high = (image_id >> 24) & 0xFF;
        let r = (image_id >> 16) & 0xFF;
        let g = (image_id >> 8) & 0xFF;
        let b = image_id & 0xFF;

        // 1) Transmit a 1×1 RGBA pixel under the chosen image_id (we
        // don't care about the pixel data — we just need an entry in
        // `kitty_images` so the renderer's existence check passes).
        // base64("\xFF\x00\x00\xFF") = "/wAA/w==".
        let xmit = format!("\x1b_Gf=32,a=t,i={image_id},s=1,v=1;/wAA/w==\x1b\\");
        processor.advance(&mut cw, xmit.as_bytes());

        // 2) Register the virtual placement: 4 cols × 2 rows.
        let cols = 4u32;
        let rows = 2u32;
        let place = format!("\x1b_Ga=p,U=1,i={image_id},c={cols},r={rows},q=2\x1b\\");
        processor.advance(&mut cw, place.as_bytes());

        // 3) Emit the placeholder cells themselves (what icat writes
        // after the placement APC). Set fg via colon-separated SGR,
        // write `<U+10EEEE><row><col><high>` per cell.
        let id_high_diac = DIACRITICS[high as usize];
        let mut cells = format!("\x1b[38:2:{r}:{g}:{b}m");
        for (row, &row_diac) in DIACRITICS.iter().enumerate().take(rows as usize) {
            for &col_diac in DIACRITICS.iter().take(cols as usize) {
                cells.push(PLACEHOLDER);
                cells.push(row_diac);
                cells.push(col_diac);
                cells.push(id_high_diac);
            }
            if row < rows as usize - 1 {
                cells.push_str("\n\r");
            }
        }
        cells.push_str("\x1b[39m");
        processor.advance(&mut cw, cells.as_bytes());

        // Metadata stored.
        let vp = cw
            .graphics
            .kitty_virtual_placements
            .get(&(image_id, 0))
            .expect("virtual placement registered");
        assert_eq!(vp.columns, cols);
        assert_eq!(vp.rows, rows);

        // Image transmitted.
        assert!(
            cw.graphics.get_kitty_image(image_id).is_some(),
            "image was not stored under id {image_id:#X}"
        );

        // Each cell of the placement carries U+10EEEE + the right fg
        // RGB + the right two diacritics (zerowidth). The third
        // diacritic encodes image_id_high.
        let style_set = cw.grid.style_set.clone();
        let extras = cw.grid.extras_table.clone();
        let _ = columns;
        for (row, &row_diac) in DIACRITICS.iter().enumerate().take(rows as usize) {
            for (col, &col_diac) in DIACRITICS.iter().enumerate().take(cols as usize) {
                let sq = cw.grid[Line(row as i32)][Column(col)];
                assert_eq!(
                    sq.c(),
                    PLACEHOLDER,
                    "expected U+10EEEE at ({row},{col}), got {:#X}",
                    sq.c() as u32
                );
                let style = style_set.get(sq.style_id());
                match style.fg {
                    crate::config::colors::AnsiColor::Spec(rgb) => {
                        assert_eq!(rgb.r as u32, r);
                        assert_eq!(rgb.g as u32, g);
                        assert_eq!(rgb.b as u32, b);
                    }
                    other => panic!("expected RGB fg at ({row},{col}), got {other:?}"),
                }
                let zw = sq
                    .extras_id()
                    .and_then(|id| extras.get(id))
                    .map(|e| e.zerowidth.as_slice())
                    .unwrap_or(&[]);
                assert_eq!(
                    zw.len(),
                    3,
                    "expected 3 diacritics at ({row},{col}), got {}",
                    zw.len()
                );
                assert_eq!(zw[0], row_diac, "row diacritic mismatch at ({row},{col})");
                assert_eq!(zw[1], col_diac, "col diacritic mismatch at ({row},{col})");
                assert_eq!(
                    zw[2], id_high_diac,
                    "high diacritic mismatch at ({row},{col})"
                );
            }
        }

        // Per-row dirty flag: rows that received placeholder cells must
        // have it set; other rows must not. Mirrors ghostty's
        // `page.zig:1953-1958` `kitty_virtual_placeholder`.
        for row in 0..(rows as i32) {
            assert!(
                cw.grid[Line(row)].kitty_virtual_placeholder,
                "row {row} should have kitty_virtual_placeholder = true",
            );
        }
        // A row past the placement (no placeholder cells written there).
        let past = rows as i32;
        if past < cw.grid.screen_lines() as i32 {
            assert!(
                !cw.grid[Line(past)].kitty_virtual_placeholder,
                "row {past} (no placeholders) must not have the flag set",
            );
        }
    }

    /// End-to-end: yazi's kgp driver (yazi-adapter/src/drivers/kgp.rs)
    /// transmits with `a=T,C=1,U=1` and NO `c=`/`r=` grid params, sets
    /// the fg via semicolon-form RGB, and writes 2 diacritics per
    /// placeholder cell. The placement must register and the implied
    /// grid must come from the image's pixel size, not collapse to a
    /// 1×1 cell box (the 0.4.12 yazi-preview regression from #1314).
    #[test]
    #[allow(clippy::needless_range_loop)]
    fn yazi_kgp_wire_sequence_implies_grid_from_image_size() {
        use crate::ansi::kitty_virtual::{DIACRITICS, PLACEHOLDER};

        let size = CrosswordsSize::new(40, 20);
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );
        let mut processor = crate::performer::handler::Processor::default();

        // yazi: id = pid % 0xffffff → 24 bits, no high-byte diacritic.
        let image_id: u32 = 0x0A12BF;
        let r = (image_id >> 16) & 0xFF;
        let g = (image_id >> 8) & 0xFF;
        let b = image_id & 0xFF;

        // Combined transmit+display, virtual, no c=/r=. 2×2 RGBA image
        // (base64 of 16 bytes of 0xFF).
        let xmit = format!(
            "\x1b_Gq=2,a=T,C=1,U=1,f=32,s=2,v=2,i={image_id},m=0;/////////////////////w==\x1b\\"
        );
        processor.advance(&mut cw, xmit.as_bytes());

        // Placeholder grid 4 cols × 2 rows, absolute cursor moves per
        // row, semicolon-form RGB fg carrying the image id.
        let cols = 4usize;
        let rows = 2usize;
        let mut cells = format!("\x1b[38;2;{r};{g};{b}m");
        for row in 0..rows {
            cells.push_str(&format!("\x1b[{};1H", row + 1));
            for col in 0..cols {
                cells.push(PLACEHOLDER);
                cells.push(DIACRITICS[row]);
                cells.push(DIACRITICS[col]);
            }
        }
        cells.push_str("\x1b[0m");
        processor.advance(&mut cw, cells.as_bytes());

        let vp = cw
            .graphics
            .kitty_virtual_placements
            .get(&(image_id, 0))
            .expect("a=T,U=1 must register a virtual placement");
        assert_eq!((vp.columns, vp.rows), (0, 0), "c=/r= omitted on the wire");
        assert!(
            cw.graphics.get_kitty_image(image_id).is_some(),
            "image stored under id {image_id:#X}"
        );

        // Placeholder cells landed with both diacritics.
        let extras = cw.grid.extras_table.clone();
        for row in 0..rows {
            let sq = cw.grid[Line(row as i32)][Column(0)];
            assert_eq!(sq.c(), PLACEHOLDER);
            let zw = sq
                .extras_id()
                .and_then(|id| extras.get(id))
                .map(|e| e.zerowidth.as_slice())
                .unwrap_or(&[]);
            assert_eq!(zw, &[DIACRITICS[row], DIACRITICS[0]]);
        }

        // The renderer's geometry for each row's run: with the grid
        // implied from a 2×2 px image on 1×2 px cells (2 cols × 1 row),
        // row 0 is visible and drawn 1:1. Before the fix the placement
        // box collapsed to one cell and row 1 of a taller image drew
        // nothing while row 0 squeezed the whole image.
        let run = crate::ansi::kitty_virtual::PlaceholderRun {
            image_id,
            placement_id: 0,
            row: 0,
            col: 0,
            width: cols as u32,
        };
        let geom = crate::ansi::kitty_virtual::compute_run_geometry(
            &run,
            vp.columns,
            vp.rows,
            2,
            2,
            (vp.x, vp.y, vp.width, vp.height),
            1.0,
            2.0,
            0.0,
            0.0,
            0,
            0,
        )
        .expect("implied-grid run must be drawable");
        assert_eq!(geom.width, 2.0);
        assert_eq!(geom.height, 2.0);
        assert_eq!(geom.source_rect, [0.0, 0.0, 1.0, 1.0]);
    }

    /// `place_virtual_graphic` is the handler for `_Ga=p,U=1,…\e\` — the
    /// virtual-placement registration used by `kitten icat
    /// --unicode-placeholder`. Per the kitty protocol spec the command
    /// only stores metadata; the application emits the U+10EEEE
    /// placeholder cells itself as ordinary text afterwards. This test
    /// pins that contract: previously rio also auto-wrote the cells,
    /// which raced kitty's own writes and broke the rendering.
    #[test]
    fn place_virtual_graphic_stores_metadata_without_writing_cells() {
        use crate::ansi::kitty_graphics_protocol::PlacementRequest;

        let size = CrosswordsSize::new(40, 20);
        let columns = size.columns;
        let screen_lines = size.screen_lines as i32;
        let window_id = crate::event::WindowId::from(0);
        let mut cw = Crosswords::new(
            size,
            CursorShape::Block,
            VoidListener {},
            window_id,
            0,
            10_000,
        );

        cw.graphics.store_kitty_image(
            1234,
            None,
            GraphicData {
                id: rio_graphics::GraphicId::new(1234),
                width: 1,
                height: 1,
                pixels: vec![0; 4],
                color_type: rio_graphics::ColorType::Rgba,
                is_opaque: true,
                display_width: None,
                display_height: None,
                resize: None,
                transmit_time: crate::time::Instant::now(),
            },
        );

        let cursor_before = cw.grid.cursor.pos;
        let placement = PlacementRequest {
            image_id: 1234,
            placement_id: 0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            columns: 8,
            rows: 4,
            z_index: 0,
            virtual_placement: true,
            unicode_placeholder: 0,
            cursor_movement: 0,
            cell_x_offset: 0,
            cell_y_offset: 0,
        };

        assert!(cw.place_graphic(placement));

        // Metadata stored …
        let vp = cw
            .graphics
            .kitty_virtual_placements
            .get(&(1234, 0))
            .expect("virtual placement registered");
        assert_eq!(vp.image_id, 1234);
        assert_eq!(vp.columns, 8);
        assert_eq!(vp.rows, 4);

        // … but no placeholder cells written. The application is
        // responsible for emitting U+10EEEE itself; the terminal must not
        // double-write.
        for line in 0..screen_lines {
            for col in 0..columns {
                let cp = cw.grid[Line(line)][Column(col)].c();
                assert_ne!(
                    cp,
                    crate::ansi::kitty_virtual::PLACEHOLDER,
                    "unexpected U+10EEEE cell at ({line},{col})"
                );
            }
        }

        // Cursor must be untouched.
        assert_eq!(cw.grid.cursor.pos, cursor_before);

        cw.delete_graphics(crate::ansi::kitty_graphics_protocol::DeleteRequest {
            action: b'i',
            image_id: 1234,
            image_number: 0,
            placement_id: 0,
            x: 0,
            y: 0,
            z_index: 0,
            delete_data: false,
        });
        assert!(
            cw.graphics.kitty_virtual_placements.is_empty(),
            "delete-by-image must remove virtual placement metadata"
        );
    }

    #[test]
    fn delete_selectors_remove_matching_virtual_placements() {
        use crate::ansi::kitty_graphics_protocol::{DeleteRequest, PlacementRequest};

        let mut cw = new_term(20, 8);
        for (image_id, image_number) in [(11, 111), (22, 222)] {
            cw.graphics.store_kitty_image(
                image_id,
                Some(image_number),
                GraphicData {
                    id: rio_graphics::GraphicId::new(image_id as u64),
                    width: 1,
                    height: 1,
                    pixels: vec![0; 4],
                    color_type: rio_graphics::ColorType::Rgba,
                    is_opaque: true,
                    display_width: None,
                    display_height: None,
                    resize: None,
                    transmit_time: crate::time::Instant::now(),
                },
            );
        }

        let placement = |image_id, placement_id| PlacementRequest {
            image_id,
            placement_id,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            columns: 2,
            rows: 1,
            z_index: 0,
            virtual_placement: true,
            unicode_placeholder: 0,
            cursor_movement: 1,
            cell_x_offset: 0,
            cell_y_offset: 0,
        };
        assert!(cw.place_graphic(placement(11, 5)));
        assert!(cw.place_graphic(placement(11, 6)));
        assert!(cw.place_graphic(placement(22, 7)));
        assert_eq!(cw.graphics.kitty_virtual_placements.len(), 3);

        // Exact image/placement selection removes only that registration.
        cw.delete_graphics(DeleteRequest {
            action: b'i',
            image_id: 11,
            image_number: 0,
            placement_id: 5,
            x: 0,
            y: 0,
            z_index: 0,
            delete_data: false,
        });
        assert!(!cw.graphics.kitty_virtual_placements.contains_key(&(11, 5)));
        assert!(cw.graphics.kitty_virtual_placements.contains_key(&(11, 6)));
        assert!(cw.graphics.kitty_virtual_placements.contains_key(&(22, 7)));

        // Image-number selection resolves I= through the stored number map.
        cw.delete_graphics(DeleteRequest {
            action: b'n',
            image_id: 0,
            image_number: 222,
            placement_id: 7,
            x: 0,
            y: 0,
            z_index: 0,
            delete_data: false,
        });
        assert!(!cw.graphics.kitty_virtual_placements.contains_key(&(22, 7)));
        assert!(cw.graphics.kitty_virtual_placements.contains_key(&(11, 6)));

        // A zero placement id means every placement for the selected image.
        assert!(cw.place_graphic(placement(22, 7)));
        cw.delete_graphics(DeleteRequest {
            action: b'i',
            image_id: 11,
            image_number: 0,
            placement_id: 0,
            x: 0,
            y: 0,
            z_index: 0,
            delete_data: false,
        });
        assert!(!cw
            .graphics
            .kitty_virtual_placements
            .keys()
            .any(|key| key.0 == 11));
        assert!(cw.graphics.kitty_virtual_placements.contains_key(&(22, 7)));

        // Delete-all clears any remaining virtual metadata.
        cw.delete_graphics(DeleteRequest {
            action: b'a',
            image_id: 0,
            image_number: 0,
            placement_id: 0,
            x: 0,
            y: 0,
            z_index: 0,
            delete_data: false,
        });
        assert!(cw.graphics.kitty_virtual_placements.is_empty());
    }

    /// DECSTBM bounds where scrolling happens, not what is on screen. Both
    /// shapes matter: `1;N` only shrinks `end`, so a fix that just zeroed
    /// `start` would pass that case while still dropping the bottom rows.
    #[test]
    fn visible_rows_ignore_the_scroll_region() {
        use crate::performer::handler::Processor;
        fn term_with_lines(rows: usize) -> (Crosswords<VoidListener>, Processor) {
            let mut term = Crosswords::new(
                CrosswordsSize::new(20, rows),
                CursorShape::Block,
                VoidListener,
                crate::event::WindowId::from(0),
                0,
                100,
            );
            let mut parser = Processor::default();
            for i in 0..rows {
                parser
                    .advance(&mut term, format!("\x1b[{};1Hline{}", i + 1, i).as_bytes());
            }
            (term, parser)
        }

        let first_row_text = |term: &Crosswords<VoidListener>| -> String {
            let rows = term.visible_rows();
            (0..5).map(|c| rows[0][Column(c)].c()).collect()
        };

        // Region narrowed at both ends: full height, no vertical shift.
        let (mut term, mut parser) = term_with_lines(10);
        parser.advance(&mut term, b"\x1b[2;8r");
        assert_eq!(term.screen_lines(), 10);
        assert_eq!(term.visible_rows().len(), 10);
        assert_eq!(first_row_text(&term), "line0");

        // Region narrowed at the bottom only, as vim does around its status
        // line: the last row must still be reported.
        let (mut term, mut parser) = term_with_lines(10);
        parser.advance(&mut term, b"\x1b[1;9r");
        assert_eq!(term.visible_rows().len(), 10);
        assert_eq!(first_row_text(&term), "line0");

        // Same on the alternate screen.
        let (mut term, mut parser) = term_with_lines(6);
        parser.advance(&mut term, b"\x1b[?1049h\x1b[1;3r");
        assert_eq!(term.visible_rows().len(), 6);

        // Scrolled into history, the viewport still spans the screen height
        // and starts one line up per scrolled line.
        let (mut term, mut parser) = term_with_lines(4);
        for i in 0..4 {
            parser.advance(&mut term, format!("\r\nscroll{i}").as_bytes());
        }
        parser.advance(&mut term, b"\x1b[2;3r");
        term.scroll_display(crate::crosswords::grid::Scroll::Delta(2));
        assert_eq!(term.display_offset(), 2);
        assert_eq!(term.visible_rows().len(), 4);
    }

    /// The flag byte an embedder needs to encode keys is the one the terminal
    /// would report; it must survive set, push and pop.
    #[test]
    fn keyboard_mode_reports_the_active_flags() {
        use crate::performer::handler::Processor;
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 3),
            CursorShape::Block,
            VoidListener,
            crate::event::WindowId::from(0),
            0,
            10,
        );
        let mut parser = Processor::default();
        assert_eq!(term.keyboard_mode(), KeyboardModes::NO_MODE);

        // CSI = 5 ; 1 u -> disambiguate + report alternate keys.
        parser.advance(&mut term, b"\x1b[=5;1u");
        assert_eq!(
            term.keyboard_mode(),
            KeyboardModes::DISAMBIGUATE_ESC_CODES | KeyboardModes::REPORT_ALTERNATE_KEYS
        );

        // Pushing a new mode shadows it, popping restores it.
        parser.advance(&mut term, b"\x1b[>1u");
        assert_eq!(term.keyboard_mode(), KeyboardModes::DISAMBIGUATE_ESC_CODES);
        parser.advance(&mut term, b"\x1b[<1u");
        assert_eq!(
            term.keyboard_mode(),
            KeyboardModes::DISAMBIGUATE_ESC_CODES | KeyboardModes::REPORT_ALTERNATE_KEYS
        );
    }

    /// `c()` alone drops combining marks, which is the trap `cell_text`
    /// exists to close. Also covers the bg-only guard: those cells reuse the
    /// extras-id bits for colour, so an unguarded lookup reads a channel as
    /// an id.
    #[test]
    fn cell_text_includes_zero_width_marks() {
        use crate::performer::handler::Processor;
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 2),
            CursorShape::Block,
            VoidListener,
            crate::event::WindowId::from(0),
            0,
            10,
        );
        let mut parser = Processor::default();
        // "e" + U+0301 COMBINING ACUTE, then "X".
        parser.advance(&mut term, "e\u{0301}X".as_bytes());

        let cell = Pos::new(Line(0), Column(0));
        assert_eq!(term.grid[cell].c(), 'e', "base char only");
        assert_eq!(
            term.grid.cell_text(cell).collect::<String>(),
            "e\u{0301}",
            "cell_text keeps the mark"
        );
        assert_eq!(
            term.grid
                .cell_text(Pos::new(Line(0), Column(1)))
                .collect::<String>(),
            "X"
        );

        // A background-only cell has no text and must not read its colour
        // bits as an extras id.
        let bg = Pos::new(Line(1), Column(0));
        term.grid[bg].set_bg_rgb(0xAA, 0xBB, 0xCC);
        assert!(term.grid[bg].is_bg_only());
        assert_eq!(
            term.grid.cell_text(bg).collect::<String>(),
            "\0",
            "bg-only cell is blank, with no marks"
        );
    }

    #[test]
    fn packed_ansi_backgrounds_preserve_spaces_in_display_and_clipboard_text() {
        use crate::performer::handler::Processor;
        for background in ["48;2;17;29;0", "48;2;17;29;1", "48;2;17;29;255", "41"] {
            let mut term = Crosswords::new(
                CrosswordsSize::new(30, 4),
                CursorShape::Block,
                VoidListener,
                crate::event::WindowId::from(0),
                0,
                10,
            );
            let mut parser = Processor::default();
            // The first row allocates an actual mark entry. Blue channel 1
            // must not borrow that entry as the erased space's extras id.
            parser.advance(&mut term, "e\u{0301}X\r\nleft right\r\nprompt ".as_bytes());
            parser.advance(
                &mut term,
                format!("\x1b7\x1b[2;5H\x1b[{background}m\x1b[X\x1b[0m\x1b8").as_bytes(),
            );
            let blank = Pos::new(Line(1), Column(4));
            assert!(term.grid[blank].is_bg_only());
            let start = Pos::new(Line(1), Column(0));
            let end = Pos::new(Line(1), Column(9));
            assert_eq!(
                term.bounds_to_display_string_bounded(start, end, 128),
                Ok("left right".into())
            );
            assert_eq!(term.bounds_to_string(start, end), "left right");
            assert_eq!(
                term.bounds_to_string_bounded(start, end, 10),
                Ok("left right".into())
            );
            assert_eq!(
                term.bounds_to_string_bounded(start, end, 9),
                Err(SelectionTextError::CapacityExceeded)
            );
            for selection_type in [SelectionType::Simple, SelectionType::Block] {
                let mut selection = Selection::new(selection_type, start, Side::Left);
                selection.update(end, Side::Right);
                term.selection = Some(selection);
                assert_eq!(
                    term.selection_to_string_bounded(10),
                    Ok(Some("left right".into()))
                );
            }
            assert_eq!(
                term.grid
                    .cell_text(Pos::new(Line(0), Column(0)))
                    .collect::<String>(),
                "e\u{0301}"
            );
        }
    }

    /// modifyOtherKeys has no Mode bit, so without this an embedder has to
    /// sniff raw PTY bytes outside the parser to find it.
    #[test]
    fn modify_other_keys_tracks_the_level() {
        use crate::performer::handler::Processor;
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 2),
            CursorShape::Block,
            VoidListener,
            crate::event::WindowId::from(0),
            0,
            10,
        );
        let mut parser = Processor::default();
        assert_eq!(term.modify_other_keys(), None);

        parser.advance(&mut term, b"\x1b[>4;2m");
        assert_eq!(term.modify_other_keys(), Some(2));

        parser.advance(&mut term, b"\x1b[>4;1m");
        assert_eq!(term.modify_other_keys(), Some(1));

        // No level, and an explicit 0, both disable it.
        parser.advance(&mut term, b"\x1b[>4m");
        assert_eq!(term.modify_other_keys(), None);
        parser.advance(&mut term, b"\x1b[>4;2m\x1b[>4;0m");
        assert_eq!(term.modify_other_keys(), None);

        // Another resource must not be mistaken for modifyOtherKeys, and an
        // out-of-range level must not reach an embedder as a level it cannot
        // interpret.
        parser.advance(&mut term, b"\x1b[>2;2m");
        assert_eq!(term.modify_other_keys(), None);
        parser.advance(&mut term, b"\x1b[>4;7m");
        assert_eq!(term.modify_other_keys(), None);

        // RIS clears it, like the other keyboard state.
        parser.advance(&mut term, b"\x1b[>4;2m");
        assert_eq!(term.modify_other_keys(), Some(2));
        parser.advance(&mut term, b"\x1bc");
        assert_eq!(term.modify_other_keys(), None);
    }
    /// A grid one column wide cannot hold a wide pair. Every path that can
    /// place or preserve one has to cope: the per-cell write, the bulk wide
    /// run, the VS16 promotion that widens an already-written cell, and the
    /// reflow that shrinks a grid under existing wide content. Before this
    /// was handled the first two panicked out of bounds and the last looped
    /// forever, growing the new row buffer without bound.
    #[test]
    fn one_column_grid_handles_wide_glyphs() {
        use crate::performer::handler::Processor;

        let feed = |cols: usize, bytes: &[u8]| {
            let mut term = Crosswords::new(
                CrosswordsSize::new(cols, 3),
                CursorShape::Block,
                VoidListener,
                crate::event::WindowId::from(0),
                0,
                100,
            );
            Processor::default().advance(&mut term, bytes);
            term
        };

        // The reported repro: one wide char, one column. The glyph cannot be
        // represented, so it is dropped for a blank narrow cell, matching
        // ghostty on the same degenerate size.
        let term = feed(1, "你".as_bytes());
        let cell = term.grid[Pos::new(Line(0), Column(0))];
        assert!(!cell.is_wide(), "nothing to pair a wide cell with");
        assert!(!cell.is_spacer(), "and no orphaned Spacer either");
        assert_eq!(cell.c(), ' ');

        for cols in [1, 2] {
            feed(cols, "你好世界".as_bytes());
            feed(cols, "🦀".as_bytes());
            feed(cols, "\u{2764}\u{FE0F}".as_bytes());
            feed(cols, "你\u{0301}".as_bytes());
            feed(cols, "你\r\n好\r\n世".as_bytes());
            feed(cols, "\x1b[?1049h你好".as_bytes());
            feed(cols, "\x1b[1;2r你好".as_bytes());
        }

        // Shrinking under existing wide content, then writing, then growing.
        // Reflowing to one column destroys the wide chars, so no row should
        // come out of it still claiming to be wide or a Spacer.
        let mut term = feed(4, "你好".as_bytes());
        term.resize(CrosswordsSize::new(1, 3));
        for row in term.visible_rows() {
            let cell = row[Column(0)];
            assert!(!cell.is_wide() && !cell.is_spacer());
        }
        Processor::default().advance(&mut term, "世".as_bytes());
        term.resize(CrosswordsSize::new(4, 3));
    }

    /// The mouse protocols are one setting with four states, not four
    /// independent flags, so the last mode set wins and clears the rest.
    #[test]
    fn mouse_reporting_mode_changes_damage_the_owning_terminal_without_text() {
        use crate::performer::handler::Processor;
        let mut term = Crosswords::new(
            CrosswordsSize::new(40, 5),
            CursorShape::Block,
            VoidListener,
            WindowId::from(0),
            7,
            10,
        );
        let mut parser = Processor::default();
        parser.advance(&mut term, b"demo  0/1  Running  0  3m");
        let before = term.grid[Line(0)].inner.clone();
        let cursor = term.grid.cursor.pos;
        for sequence in [b"\x1b[?1000h", b"\x1b[?1000l"] {
            term.reset_damage();
            parser.advance(&mut term, sequence);
            assert_eq!(term.peek_damage_event(), Some(TerminalDamage::Full));
            assert_eq!(term.grid[Line(0)].inner, before);
            assert_eq!(term.grid.cursor.pos, cursor);
        }
        term.reset_damage();
        parser.advance(&mut term, b"\x1b[?1000l");
        assert_eq!(
            term.peek_damage_event(),
            None,
            "unchanged mode does not rebuild rows"
        );
    }

    #[test]
    fn x10_mouse_mode_displaces_the_other_protocols() {
        use crate::performer::handler::Processor;

        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 10),
            CursorShape::Block,
            VoidListener,
            WindowId::from(0),
            0,
            10,
        );
        let mut parser = Processor::default();

        parser.advance(&mut term, b"\x1b[?9h");
        assert!(term.mode().contains(Mode::MOUSE_REPORT_X10));
        assert!(term.mode().intersects(Mode::MOUSE_MODE));

        // 1000 supersedes X10.
        parser.advance(&mut term, b"\x1b[?1000h");
        assert!(!term.mode().contains(Mode::MOUSE_REPORT_X10));
        assert!(term.mode().contains(Mode::MOUSE_REPORT_CLICK));

        // And X10 displaces 1000 in turn.
        parser.advance(&mut term, b"\x1b[?9h");
        assert!(term.mode().contains(Mode::MOUSE_REPORT_X10));
        assert!(!term.mode().contains(Mode::MOUSE_REPORT_CLICK));

        parser.advance(&mut term, b"\x1b[?9l");
        assert!(!term.mode().intersects(Mode::MOUSE_MODE));
    }

    /// Resetting one protocol while another is active turns reporting off
    /// rather than leaving the active one running, because the four are one
    /// setting and a reset cannot name a protocol to fall back to.
    #[test]
    fn resetting_any_mouse_protocol_clears_reporting() {
        use crate::performer::handler::Processor;

        let sequences: [&[u8]; 4] =
            [b"\x1b[?9l", b"\x1b[?1000l", b"\x1b[?1002l", b"\x1b[?1003l"];
        for reset in sequences {
            let sets: [&[u8]; 4] =
                [b"\x1b[?9h", b"\x1b[?1000h", b"\x1b[?1002h", b"\x1b[?1003h"];
            for set in sets {
                let mut term = Crosswords::new(
                    CrosswordsSize::new(10, 10),
                    CursorShape::Block,
                    VoidListener,
                    WindowId::from(0),
                    0,
                    10,
                );
                let mut parser = Processor::default();

                parser.advance(&mut term, set);
                assert!(term.mode().intersects(Mode::MOUSE_MODE));

                parser.advance(&mut term, reset);
                assert!(
                    !term.mode().intersects(Mode::MOUSE_MODE),
                    "{:?} left reporting on after {:?}",
                    String::from_utf8_lossy(reset),
                    String::from_utf8_lossy(set),
                );
            }
        }
    }

    /// DECRQM has to answer for mode 9 now that it is tracked, otherwise
    /// programs cannot tell that their request took effect.
    #[test]
    fn x10_mouse_mode_answers_decrqm() {
        use crate::performer::handler::Processor;
        use std::cell::RefCell;
        use std::rc::Rc;

        #[derive(Clone)]
        struct TestListener {
            events: Rc<RefCell<Vec<RioEvent>>>,
        }

        impl EventListener for TestListener {
            fn send_event(&self, event: RioEvent, _id: WindowId) {
                self.events.borrow_mut().push(event);
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let mut term = Crosswords::new(
            CrosswordsSize::new(10, 10),
            CursorShape::Block,
            TestListener {
                events: events.clone(),
            },
            WindowId::from(0),
            0,
            10,
        );
        let mut parser = Processor::default();

        let replies = |events: &Rc<RefCell<Vec<RioEvent>>>| -> Vec<String> {
            events
                .borrow()
                .iter()
                .filter_map(|event| match event {
                    RioEvent::PtyWrite(_, text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };

        // Reset (2) before it is set, set (1) after.
        parser.advance(&mut term, b"\x1b[?9$p");
        assert_eq!(replies(&events), vec!["\x1b[?9;2$y".to_string()]);

        events.borrow_mut().clear();
        parser.advance(&mut term, b"\x1b[?9h\x1b[?9$p");
        assert_eq!(replies(&events), vec!["\x1b[?9;1$y".to_string()]);
    }
}

// AUTOMEXIA_INLINE_PIPELINE_V1

#[cfg(test)]
mod metadata_boolean_history_tests {
    use super::*;
    use crate::event::VoidListener;

    #[test]
    fn metadata_boolean_history_preserves_exact_previous_value_without_strings() {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(80, 8),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        assert_eq!(std::mem::size_of::<UserVarWriteStamp>(), 16);
        assert!(std::mem::size_of::<UserVarWriteRecord>() <= 24);
        for value in ["1", "0", "00", "true", "", "arbitrary"] {
            terminal.set_user_var("fixture_boolean".into(), value.into());
            terminal.set_user_var("fixture_boolean".into(), "0".into());
            assert_eq!(
                terminal.user_var_previous_was_one("fixture_boolean"),
                value == "1"
            );
        }
        terminal.set_user_var("fixture_boolean".into(), "1".into());
        terminal.set_user_var("fixture_boolean".into(), "0".into());
        let accepted = terminal.user_var_write_stamp("fixture_boolean");
        terminal.set_user_var("fixture_boolean".into(), "x".repeat(8193));
        assert_eq!(terminal.user_var_write_stamp("fixture_boolean"), accepted);
        assert!(terminal.user_var_previous_was_one("fixture_boolean"));
        assert!(terminal.last_user_var_rejection().is_some());
        terminal.user_vars.remove("fixture_boolean");
        assert!(!terminal.user_var_previous_was_one("fixture_boolean"));
        terminal.set_user_var("fixture_boolean".into(), "0".into());
        assert!(!terminal.user_var_previous_was_one("fixture_boolean"));
    }
}

#[cfg(test)]
mod checksum_tests;
#[cfg(test)]
mod emoji_data_tests;
#[cfg(test)]
mod kitty_anonymous_tests;
#[cfg(test)]
mod origin_mode_tests;
#[cfg(test)]
mod prompt_wrap_tests;
#[cfg(test)]
mod screen_erase_history_tests;
