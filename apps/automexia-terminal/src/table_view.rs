//! Explicit, route-owned, read-only terminal table presentation.
use crate::automexia::table_output::cell_width;
use crate::renderer::ui_theme::{self, color_u8, UiTheme};
use automexia_ui_model::tables::{
    CopyScope, Explorer, ExportFormat, RowContext, SortDirection, Table, TableError,
    TableViewport, MAX_FILTER_BYTES,
};
use rio_backend::sugarloaf::{text::DrawOpts, Sugarloaf};
use rio_window::{
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    keyboard::{Key, ModifiersState, NamedKey},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Rect {
    fn hit(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// The Copy button names what it copies ("Copy marked"), so it needs room.
const COPY_WIDTH: f32 = 120.0;
/// Back and Copy need this much card width side by side.
const COPY_MIN_CARD_WIDTH: f32 = 260.0;
/// The format button needs this much card width (Back, title room, Format, Copy).
const FORMAT_MIN_CARD_WIDTH: f32 = 520.0;
const FORMAT_WIDTH: f32 = 176.0;
/// The row actions button sits left of Format and needs a card wide enough to
/// leave the title room beside Back, Format and Copy.
const ACTIONS_MIN_CARD_WIDTH: f32 = 760.0;
const ACTIONS_WIDTH: f32 = 132.0;
/// The explorer's status line sits between the scroll track and the key hint.
const EXPLORER_FOOTER: f32 = 68.0;
const PLAIN_FOOTER: f32 = 48.0;
/// What the viewer says when a capture is over `TableLimits::VIEWER`. The
/// numbers are checked against the limits by a test.
const CAPACITY_MESSAGE: &str =
    "Table exceeds view limits (4,096 rows or 1 MiB). Select a smaller table.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Back,
    Copy,
    Format,
    Actions,
}

#[derive(Clone, Copy, Debug, Default)]
struct Layout {
    card: Rect,
    body: Rect,
    track: Rect,
    back: Rect,
    copy: Rect,
    format: Rect,
    /// The row actions button; placed by `place_actions` once it is known
    /// whether the format button takes the space beside Copy.
    actions: Rect,
    status: Rect,
    cell: f32,
    line: f32,
    columns: usize,
    rows: usize,
    font: f32,
}
impl Layout {
    fn new(width: f32, height: f32, font: f32, cell: f32, explorer: bool) -> Self {
        let finite = |value: f32| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        };
        let (width, height) = (finite(width), finite(height));
        let font = finite(font).clamp(10.0, 24.0);
        let cell = finite(cell).max(1.0);
        let line = (font * 1.55).ceil();
        let margin = 16.0_f32.min(width / 8.0).min(height / 8.0);
        let card = Rect {
            w: (width - margin * 2.0).min(1200.0),
            h: height - margin * 2.0,
            ..Rect::default()
        };
        let card = Rect {
            x: (width - card.w) * 0.5,
            y: margin,
            ..card
        };
        let padding = 16.0_f32.min(card.w / 4.0);
        let toolbar = 56.0_f32.min(card.h);
        let footer = if explorer {
            EXPLORER_FOOTER
        } else {
            PLAIN_FOOTER
        }
        .min((card.h - toolbar).max(0.0));
        let body = Rect {
            x: card.x + padding,
            y: card.y + toolbar,
            w: (card.w - padding * 2.0).max(0.0),
            h: (card.h - toolbar - footer).max(0.0),
        };
        let track = Rect {
            x: body.x,
            y: body.y + body.h + 6.0_f32.min(footer),
            w: body.w,
            h: 8.0_f32.min((footer - 6.0).max(0.0)),
        };
        let back = Rect {
            x: card.x + padding,
            y: card.y + 10.0_f32.min(card.h),
            w: 100.0_f32.min(body.w),
            h: 40.0_f32.min((card.h - 10.0).max(0.0)),
        };
        let copy = if card.w >= COPY_MIN_CARD_WIDTH {
            Rect {
                x: card.x + card.w - padding - COPY_WIDTH,
                w: COPY_WIDTH,
                ..back
            }
        } else {
            Rect::default()
        };
        // The format button sits beside Copy when the toolbar has room for it
        // without crowding Back; the title yields to it before anything else.
        let format = if card.w >= FORMAT_MIN_CARD_WIDTH && copy.w > 0.0 {
            Rect {
                x: copy.x - 8.0 - FORMAT_WIDTH,
                w: FORMAT_WIDTH,
                ..back
            }
        } else {
            Rect::default()
        };
        // Below the track and above the key hint; absent when the card is too
        // short to hold it without touching either.
        let status_height = if explorer {
            (footer - 36.0).clamp(0.0, 18.0)
        } else {
            0.0
        };
        let status = if status_height > 0.0 {
            Rect {
                x: body.x,
                y: track.y + track.h + 4.0,
                w: body.w,
                h: status_height,
            }
        } else {
            Rect::default()
        };
        Self {
            card,
            body,
            track,
            back,
            copy,
            format,
            actions: Rect::default(),
            status,
            cell,
            line,
            columns: (body.w / cell) as usize,
            rows: (body.h / line) as usize,
            font,
        }
    }
}

impl Layout {
    /// Put the row actions button left of Format, or left of Copy when the
    /// table has no other format, if the card is wide enough for it.
    fn place_actions(&mut self, format_visible: bool) {
        if self.card.w < ACTIONS_MIN_CARD_WIDTH || self.copy.w <= 0.0 {
            return;
        }
        let right = if format_visible && self.format.w > 0.0 {
            self.format.x
        } else {
            self.copy.x
        };
        self.actions = Rect {
            x: right - 8.0 - ACTIONS_WIDTH,
            w: ACTIONS_WIDTH,
            ..self.back
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Pass,
    Consumed,
    /// Write `copy_text()` to the clipboard.
    Copy,
    /// Put `insert_text()` at the prompt, never followed by Enter, then close.
    Insert,
    /// Close, then list the Quick Actions that apply to `row_context()`.
    RowActions,
    Close,
}

/// Which control owns Space and Enter. Tab moves between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Focus {
    /// The rows: Space marks the row under the cursor.
    Table,
    #[default]
    Back,
    Copy,
}

/// What the next copy writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CopyKind {
    /// The table, in the chosen format, over the marked, shown or all rows.
    #[default]
    Table,
    Cell,
    Rows,
    Column,
}

/// A display line: the source row it shows and, for a data row, its position
/// among the rows the explorer currently shows.
#[derive(Clone, Copy)]
struct Line {
    row: usize,
    position: Option<usize>,
    header: bool,
}

#[derive(Default)]
pub(crate) struct TableView {
    content: Option<(usize, Result<Table, TableError>)>,
    viewport: TableViewport,
    layout: Layout,
    pointer: (f32, f32),
    wheel: [f32; 2],
    dragging: bool,
    pressed: Option<Press>,
    focus: Focus,
    /// Cursor, sort, filter and marks over the snapshot. Absent when there is
    /// no table or nothing in it to explore.
    explorer: Option<Explorer>,
    /// The filter as it was before this edit began; Escape restores it.
    editing: Option<String>,
    /// What the pending `Effect::Copy` writes. Reset by every key press.
    copy_kind: CopyKind,
    /// A short result of the last action, shown until the next key press.
    notice: Option<String>,
    /// How Copy writes the table. Plain text, the terminal's own rows, is
    /// the default; the other formats are explicit and per viewer.
    format: ExportFormat,
    /// The formats this table can produce, decided once when it opens so
    /// neither key handling nor drawing re-runs an export.
    formats: Vec<ExportFormat>,
}

impl TableView {
    pub(crate) fn open(&mut self, route: usize, table: Result<Table, TableError>) {
        let formats = table.as_ref().map_or_else(
            |_| Vec::new(),
            |table| {
                ExportFormat::ALL
                    .into_iter()
                    .filter(|format| table.export(*format).is_ok())
                    .collect()
            },
        );
        let explorer = table.as_ref().ok().and_then(Explorer::new);
        *self = Self {
            focus: if explorer.is_some() {
                Focus::Table
            } else {
                Focus::Back
            },
            explorer,
            content: Some((route, table)),
            formats,
            ..Self::default()
        };
    }
    pub(crate) fn is_open(&self) -> bool {
        self.content.is_some()
    }
    /// Quick Actions name columns, so they apply only to a table whose header
    /// is established.
    fn can_row_actions(&self) -> bool {
        self.explorer.as_ref().is_some_and(Explorer::has_columns)
    }
    /// The header and the cells of the row under the cursor, for the Quick
    /// Actions that apply to this table.
    pub(crate) fn row_context(&self) -> Option<RowContext> {
        self.explorer.as_ref()?.row_context(self.table()?)
    }
    /// Ask for the row's Quick Actions, or say why there are none to ask for.
    fn request_row_actions(&mut self) -> Effect {
        if !self.can_row_actions() {
            self.notice = Some(
                "This table has no header, so no Quick Action can apply to its rows."
                    .into(),
            );
            return Effect::Consumed;
        }
        if self.row_context().is_none() {
            self.notice = Some("No row is shown.".into());
            return Effect::Consumed;
        }
        Effect::RowActions
    }
    fn can_copy(&self) -> bool {
        self.content
            .as_ref()
            .is_some_and(|(_, result)| result.is_ok())
    }
    pub(crate) fn close(&mut self) {
        *self = Self::default();
    }
    pub(crate) fn retain_route(&mut self, route: usize) {
        if self
            .content
            .as_ref()
            .is_some_and(|(owner, _)| *owner != route)
        {
            self.close();
        }
    }
    /// The text for a pending `Effect::Copy`. Whole-table copy follows the
    /// explorer's scope (marked rows, else the shown rows when a sort or filter
    /// is active, else the table as printed); cell, row and column copy are
    /// exact pieces of the printed rows.
    pub(crate) fn copy_text(&self) -> Option<String> {
        let table = self.table()?;
        if let Some(explorer) = &self.explorer {
            match self.copy_kind {
                CopyKind::Cell => return explorer.cell(table).map(str::to_owned),
                CopyKind::Rows => return explorer.rows_text(table),
                CopyKind::Column => return explorer.column_text(table),
                CopyKind::Table if explorer.scope() != CopyScope::All => {
                    return explorer.export(table, self.format).ok();
                }
                CopyKind::Table => (),
            }
        }
        if self.format == ExportFormat::Plain {
            return Some(crate::automexia::table_output::plain_text(table));
        }
        table.export(self.format).ok()
    }
    /// What the last `copy_text` copied, in words, for the confirmation shown
    /// after the clipboard accepted it.
    pub(crate) fn copy_summary(&self) -> String {
        let count =
            |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let Some(explorer) = &self.explorer else {
            return format!("Copied the table as {}", self.format.label());
        };
        match (self.copy_kind, explorer.scope()) {
            (CopyKind::Cell, _) => "Copied the cell".into(),
            (CopyKind::Rows, _) => {
                format!("Copied {}", count(explorer.target_rows().len(), "row"))
            }
            (CopyKind::Column, _) => {
                let label = self.table().map_or_else(String::new, |table| {
                    explorer.column_label(table, explorer.cursor_column())
                });
                format!("Copied the {label} column")
            }
            (CopyKind::Table, CopyScope::All) => {
                format!("Copied the table as {}", self.format.label())
            }
            (CopyKind::Table, CopyScope::Shown) => format!(
                "Copied {} as {}",
                count(explorer.shown().len(), "shown row"),
                self.format.label()
            ),
            (CopyKind::Table, CopyScope::Marked) => format!(
                "Copied {} as {}",
                count(explorer.marked_count(), "marked row"),
                self.format.label()
            ),
        }
    }
    /// The text to put at the prompt for a pending `Effect::Insert`.
    pub(crate) fn insert_text(&self) -> Option<String> {
        self.explorer.as_ref()?.insert_text(self.table()?)
    }
    /// Show a short result until the next key press. The caller reports what
    /// actually happened, never what was merely requested.
    pub(crate) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }
    fn table(&self) -> Option<&Table> {
        self.content.as_ref()?.1.as_ref().ok()
    }
    /// What the Copy button will copy.
    fn copy_label(&self) -> &'static str {
        match self.explorer.as_ref().map(Explorer::scope) {
            Some(CopyScope::Marked) => "Copy marked",
            Some(CopyScope::Shown) => "Copy shown",
            _ => "Copy all",
        }
    }
    /// Another format than plain text can be chosen for this table.
    fn can_format(&self) -> bool {
        self.formats.len() > 1
    }
    /// Move to the next (or previous) format this table can produce, skipping
    /// the ones it cannot. Never copies; only Copy writes the clipboard.
    fn cycle_format(&mut self, forward: bool) {
        let mut candidate = self.format;
        for _ in 0..ExportFormat::ALL.len() {
            candidate = if forward {
                candidate.next()
            } else {
                candidate.previous()
            };
            if self.formats.contains(&candidate) {
                self.format = candidate;
                return;
            }
        }
    }
    /// Screen-reader summary of the open viewer: where the cursor is, what the
    /// view is, and the keys that matter.
    pub(crate) fn accessibility_summary(&self) -> String {
        let (Some(table), Some(explorer)) = (self.table(), &self.explorer) else {
            return if self.can_format() {
                format!(
                    "Table viewer. Arrow keys navigate. Copy format {}. F changes the format. Escape closes.",
                    self.format.label()
                )
            } else {
                "Table viewer. Arrow keys navigate. Escape closes.".into()
            };
        };
        if self.editing.is_some() {
            return format!(
                "Table viewer. Filter: {}. Enter keeps it. Escape cancels.",
                explorer.filter()
            );
        }
        let mut text = format!("Table viewer. {}", explorer.describe(table));
        if let Some(notice) = &self.notice {
            text.push_str(&format!(" {notice}."));
        }
        text.push_str(" Arrows move. Slash filters.");
        if explorer.has_columns() {
            text.push_str(" S sorts. Y copies the cell. I inserts at the prompt.");
            text.push_str(" Enter lists the Quick Actions for the row.");
        }
        text.push_str(&format!(
            " Space marks. Copy format {}. Escape closes.",
            self.format.label()
        ));
        text
    }

    /// The display line count the body can hold below the sticky header.
    fn body_rows(&self) -> usize {
        self.layout.rows.saturating_sub(usize::from(
            self.explorer
                .as_ref()
                .is_some_and(|e| e.header_row().is_some()),
        ))
    }
    fn refit(&mut self) {
        let Some((_, Ok(table))) = &self.content else {
            return;
        };
        let rows = self
            .explorer
            .as_ref()
            .map_or(table.source().len(), |e| e.shown().len());
        self.viewport
            .fit(table.width(), rows, self.layout.columns, self.body_rows());
    }
    /// Scroll just far enough that the cursor row and cell are on screen.
    fn follow_cursor(&mut self) {
        let (Some((_, Ok(table))), Some(explorer)) = (&self.content, &self.explorer)
        else {
            return;
        };
        let rows = self.body_rows() as isize;
        let (cursor, top) = (explorer.cursor() as isize, self.viewport.row() as isize);
        let vertical = if rows == 0 || (top..top + rows).contains(&cursor) {
            0
        } else if cursor < top {
            cursor - top
        } else {
            cursor - (top + rows) + 1
        };
        let mut horizontal = 0;
        if explorer.has_columns() {
            let starts = table.column_starts();
            let column = explorer.cursor_column();
            let start = starts.get(column).copied().unwrap_or(0) as isize;
            let end = starts.get(column + 1).copied().unwrap_or(table.width()) as isize;
            let (left, width) = (
                self.viewport.column() as isize,
                self.layout.columns as isize,
            );
            if start < left {
                horizontal = start - left;
            } else if end > left + width {
                // Reveal the end of the cell, but never push its start off.
                horizontal = (end - (left + width)).min(start - left);
            }
        }
        self.viewport.scroll(horizontal, vertical);
    }
    fn move_rows(&mut self, delta: isize) {
        if let Some(explorer) = &mut self.explorer {
            explorer.move_cursor(delta);
        }
        self.follow_cursor();
    }
    fn move_columns(&mut self, delta: isize) {
        if let Some(explorer) = &mut self.explorer {
            explorer.move_column(delta);
        }
        self.follow_cursor();
    }
    /// Run `change` on the explorer with the table, then keep the view valid.
    fn update(&mut self, change: impl FnOnce(&mut Explorer, &Table)) {
        if let (Some((_, Ok(table))), Some(explorer)) =
            (&self.content, &mut self.explorer)
        {
            change(explorer, table);
        }
        self.refit();
        self.follow_cursor();
    }
    fn edit_filter(&mut self, change: impl FnOnce(&mut String)) {
        let Some(mut text) = self.explorer.as_ref().map(|e| e.filter().to_owned()) else {
            return;
        };
        change(&mut text);
        if text.len() <= MAX_FILTER_BYTES {
            self.update(|explorer, table| explorer.set_filter(table, &text));
        }
    }

    pub(crate) fn fit(&mut self, width: f32, height: f32, font: f32, cell: f32) {
        self.layout = Layout::new(width, height, font, cell, self.explorer.is_some());
        if self.can_row_actions() {
            self.layout.place_actions(self.can_format());
        }
        self.refit();
    }
    pub(crate) fn key(
        &mut self,
        key: &Key,
        mods: ModifiersState,
        pressed: bool,
    ) -> Effect {
        if !self.is_open() {
            return Effect::Pass;
        }
        if !pressed {
            return Effect::Consumed;
        }
        self.notice = None;
        self.copy_kind = CopyKind::Table;
        // Typing a filter owns every key, Backspace included.
        if self.editing.is_some() {
            return self.edit_key(key, mods);
        }
        if crate::bindings::menu_back_shortcut(key, mods, true) {
            return Effect::Close;
        }
        let control = mods.control_key() || mods.super_key();
        if self.explorer.is_some() {
            if let Some(effect) = self.explorer_key(key, mods, control) {
                return effect;
            }
        }
        match key {
            Key::Named(NamedKey::Escape) => return Effect::Close,
            Key::Character(c)
                if control && c.eq_ignore_ascii_case("c") && self.can_copy() =>
            {
                return Effect::Copy
            }
            Key::Character(c)
                if !control
                    && !mods.alt_key()
                    && c.eq_ignore_ascii_case("f")
                    && self.can_format() =>
            {
                self.cycle_format(!mods.shift_key());
            }
            Key::Named(NamedKey::Tab) => self.cycle_focus(!mods.shift_key()),
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                return match self.focus {
                    Focus::Copy => Effect::Copy,
                    Focus::Back => Effect::Close,
                    Focus::Table => Effect::Consumed,
                }
            }
            Key::Named(NamedKey::ArrowLeft) => {
                self.viewport.scroll(-1, 0);
            }
            Key::Named(NamedKey::ArrowRight) => {
                self.viewport.scroll(1, 0);
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.viewport.scroll(0, -1);
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.viewport.scroll(0, 1);
            }
            Key::Named(NamedKey::PageUp) => {
                self.viewport.scroll(0, -(self.layout.rows.max(1) as isize));
            }
            Key::Named(NamedKey::PageDown) => {
                self.viewport.scroll(0, self.layout.rows.max(1) as isize);
            }
            Key::Named(NamedKey::Home) => {
                self.viewport
                    .scroll(isize::MIN, if control { isize::MIN } else { 0 });
            }
            Key::Named(NamedKey::End) => {
                self.viewport
                    .scroll(isize::MAX, if control { isize::MAX } else { 0 });
            }
            _ => (), // Every other key stays local; no implicit shell input or paste.
        }
        Effect::Consumed
    }
    fn cycle_focus(&mut self, forward: bool) {
        let mut order = vec![Focus::Back];
        if self.can_copy() {
            order.push(Focus::Copy);
        }
        if self.explorer.is_some() {
            order.insert(0, Focus::Table);
        }
        let at = order.iter().position(|f| *f == self.focus).unwrap_or(0);
        self.focus = order[if forward {
            (at + 1) % order.len()
        } else {
            (at + order.len() - 1) % order.len()
        }];
    }

    /// Keys of the explorer. `None` leaves the key to the shared handling
    /// (Escape, Ctrl+C, format, Tab and the focused button).
    fn explorer_key(
        &mut self,
        key: &Key,
        mods: ModifiersState,
        control: bool,
    ) -> Option<Effect> {
        let has_columns = self.explorer.as_ref()?.has_columns();
        let shift = mods.shift_key();
        let page = self.body_rows().max(1) as isize;
        match key {
            // Shift pans the view without moving the cursor.
            Key::Named(
                named @ (NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::ArrowUp
                | NamedKey::ArrowDown),
            ) => {
                let (columns, rows) = match named {
                    NamedKey::ArrowLeft => (-1, 0),
                    NamedKey::ArrowRight => (1, 0),
                    NamedKey::ArrowUp => (0, -1),
                    _ => (0, 1),
                };
                if shift || (columns != 0 && !has_columns) {
                    self.viewport.scroll(columns, rows);
                } else if columns != 0 {
                    self.move_columns(columns);
                } else {
                    self.move_rows(rows);
                }
            }
            Key::Named(named @ (NamedKey::PageUp | NamedKey::PageDown)) => {
                let delta = if *named == NamedKey::PageUp {
                    -page
                } else {
                    page
                };
                if shift {
                    self.viewport.scroll(0, delta);
                } else {
                    self.move_rows(delta);
                }
            }
            Key::Named(named @ (NamedKey::Home | NamedKey::End)) => {
                let end = *named == NamedKey::End;
                if shift {
                    self.viewport
                        .scroll(if end { isize::MAX } else { isize::MIN }, 0);
                } else {
                    if let Some(explorer) = &mut self.explorer {
                        explorer.move_to(if end { usize::MAX } else { 0 });
                        if control {
                            explorer.set_column(if end { usize::MAX } else { 0 });
                        }
                    }
                    if control {
                        let far = if end { isize::MAX } else { isize::MIN };
                        self.viewport.scroll(far, far);
                    }
                    self.follow_cursor();
                }
            }
            Key::Named(NamedKey::Space) if self.focus == Focus::Table => {
                if let Some(explorer) = &mut self.explorer {
                    explorer.toggle_mark();
                }
                self.move_rows(1);
            }
            Key::Named(NamedKey::Enter) if self.focus == Focus::Table => {
                return Some(self.request_row_actions());
            }
            Key::Character(c) if !control && !mods.alt_key() => {
                return self.explorer_character(c, shift, has_columns);
            }
            _ => return None,
        }
        Some(Effect::Consumed)
    }

    fn explorer_character(
        &mut self,
        character: &str,
        shift: bool,
        has_columns: bool,
    ) -> Option<Effect> {
        let letter = character.to_ascii_lowercase();
        match letter.as_str() {
            "/" => {
                let before = self.explorer.as_ref()?.filter().to_owned();
                self.editing = Some(before);
            }
            "a" => self.update(|e, _| e.toggle_all()),
            "r" => self.update(|e, t| e.reset(t)),
            // Rows are copied exactly as printed, so they need no columns.
            "y" if shift => return Some(self.start_copy(CopyKind::Rows)),
            "s" | "y" | "c" | "i" if !has_columns => {
                self.notice =
                    Some("This table has no header, so it has no columns.".into());
            }
            "s" => self.update(|e, t| e.toggle_sort_at_cursor(t)),
            "y" => return Some(self.start_copy(CopyKind::Cell)),
            "c" => return Some(self.start_copy(CopyKind::Column)),
            "i" => {
                if self.insert_text().is_some() {
                    return Some(Effect::Insert);
                }
                self.notice = Some("Nothing to insert.".into());
            }
            _ => return None,
        }
        Some(Effect::Consumed)
    }

    /// Ask for a copy of `kind`, unless there is nothing to copy.
    fn start_copy(&mut self, kind: CopyKind) -> Effect {
        self.copy_kind = kind;
        if self.copy_text().is_some() {
            return Effect::Copy;
        }
        self.copy_kind = CopyKind::Table;
        self.notice = Some("Nothing to copy.".into());
        Effect::Consumed
    }

    /// Keys while a filter is being typed. The filter applies as it changes.
    fn edit_key(&mut self, key: &Key, mods: ModifiersState) -> Effect {
        let control = mods.control_key() || mods.super_key();
        match key {
            Key::Named(NamedKey::Escape) => {
                if let Some(before) = self.editing.take() {
                    self.edit_filter(|text| *text = before);
                }
            }
            Key::Named(NamedKey::Enter) => self.editing = None,
            Key::Named(NamedKey::Backspace) => self.edit_filter(|text| {
                text.pop();
            }),
            Key::Named(NamedKey::Space) => self.edit_filter(|text| text.push(' ')),
            Key::Character(c) if control && c.eq_ignore_ascii_case("u") => {
                self.edit_filter(String::clear)
            }
            // AltGr reports Control and Alt together and still types text.
            Key::Character(c)
                if !mods.super_key() && (!mods.control_key() || mods.alt_key()) =>
            {
                self.edit_filter(|text| {
                    text.extend(c.chars().filter(|c| !c.is_control()))
                })
            }
            _ => (),
        }
        Effect::Consumed
    }
    /// A press in the rows: on the header it sorts by that column, on a row it
    /// puts the cursor there.
    fn click(&mut self, x: f32, y: f32) {
        let l = self.layout;
        if !l.body.hit(x, y) {
            return;
        }
        let (Some((_, Ok(table))), Some(explorer)) = (&self.content, &mut self.explorer)
        else {
            return;
        };
        self.focus = Focus::Table;
        let line = ((y - l.body.y) / l.line) as usize;
        let cell = self.viewport.column() + ((x - l.body.x) / l.cell) as usize;
        let column = table
            .column_starts()
            .partition_point(|start| *start <= cell)
            .checked_sub(1);
        let header = explorer.header_row().is_some();
        if header && line == 0 {
            if let Some(column) = column {
                explorer.set_column(column);
                explorer.toggle_sort(table, column);
            }
        } else {
            let position = self.viewport.row() + line - usize::from(header);
            if position < explorer.shown().len() {
                explorer.move_to(position);
                if let Some(column) = column {
                    explorer.set_column(column);
                }
            }
        }
        self.refit();
        self.follow_cursor();
    }
    fn pan_track(&mut self) {
        let Some((_, thumb)) = self.viewport.horizontal_thumb(self.layout.track.w) else {
            return;
        };
        let travel = self.layout.track.w - thumb;
        if travel <= 0.0 {
            return;
        }
        let fraction = ((self.pointer.0 - self.layout.track.x - thumb / 2.0) / travel)
            .clamp(0.0, 1.0);
        let Some((_, Ok(table))) = &self.content else {
            return;
        };
        let target = (fraction * table.width().saturating_sub(self.layout.columns) as f32)
            .round() as isize;
        self.viewport
            .scroll(target - self.viewport.column() as isize, 0);
    }
    fn scroll(&mut self, x: f32, y: f32) {
        for (index, delta) in [x, y].into_iter().enumerate() {
            if delta.is_finite() {
                self.wheel[index] += delta.clamp(-64.0, 64.0);
            }
        }
        let steps = [
            self.wheel[0].trunc() as isize,
            self.wheel[1].trunc() as isize,
        ];
        self.wheel[0] -= steps[0] as f32;
        self.wheel[1] -= steps[1] as f32;
        self.viewport.scroll(steps[0], steps[1]);
    }
    pub(crate) fn event(
        &mut self,
        event: &WindowEvent,
        mods: ModifiersState,
        scale: f32,
    ) -> Effect {
        if !self.is_open() {
            return Effect::Pass;
        }
        let scale = if scale.is_finite() {
            scale.max(0.1)
        } else {
            1.0
        };
        match event {
            WindowEvent::KeyboardInput { event, .. } => self.key(
                &event.logical_key,
                mods,
                event.state == ElementState::Pressed,
            ),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x as f32 / scale, position.y as f32 / scale);
                if self.dragging {
                    self.pan_track();
                }
                Effect::Consumed
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let (x, y) = self.pointer;
                if *state == ElementState::Pressed {
                    self.notice = None;
                    self.dragging = self.layout.track.hit(x, y);
                    self.pressed = if self.layout.back.hit(x, y) {
                        Some(Press::Back)
                    } else if self.can_copy() && self.layout.copy.hit(x, y) {
                        Some(Press::Copy)
                    } else if self.can_format() && self.layout.format.hit(x, y) {
                        Some(Press::Format)
                    } else if self.can_row_actions() && self.layout.actions.hit(x, y) {
                        Some(Press::Actions)
                    } else {
                        None
                    };
                    if self.dragging {
                        self.pan_track();
                    } else if self.pressed.is_none() {
                        self.click(x, y);
                    }
                } else {
                    self.dragging = false;
                    match self.pressed.take() {
                        Some(Press::Back) if self.layout.back.hit(x, y) => {
                            return Effect::Close
                        }
                        Some(Press::Copy) if self.layout.copy.hit(x, y) => {
                            // The button copies the table, whatever piece a key
                            // asked for last.
                            self.copy_kind = CopyKind::Table;
                            return Effect::Copy;
                        }
                        Some(Press::Format) if self.layout.format.hit(x, y) => {
                            self.cycle_format(!mods.shift_key());
                        }
                        Some(Press::Actions) if self.layout.actions.hit(x, y) => {
                            return self.request_row_actions();
                        }
                        _ => (),
                    }
                }
                Effect::Consumed
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if matches!(
                    phase,
                    rio_window::event::TouchPhase::Started
                        | rio_window::event::TouchPhase::Cancelled
                ) {
                    self.wheel = [0.0; 2];
                }
                if *phase != rio_window::event::TouchPhase::Cancelled {
                    let (x, y) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => (-*x * 3.0, -*y * 3.0),
                        MouseScrollDelta::PixelDelta(p) => (
                            -p.x as f32 / scale / self.layout.cell,
                            -p.y as f32 / scale / self.layout.line,
                        ),
                    };
                    if mods.shift_key() {
                        self.scroll(x + y, 0.0);
                    } else {
                        self.scroll(x, y);
                    }
                }
                Effect::Consumed
            }
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                self.dragging = false;
                self.pressed = None;
                self.wheel = [0.0; 2];
                Effect::Pass
            }
            // Typing a filter accepts composed text; anywhere else IME input
            // stays inside the viewer and never reaches the shell.
            WindowEvent::Ime(rio_window::event::Ime::Commit(text))
                if self.editing.is_some() =>
            {
                self.edit_filter(|filter| {
                    filter.extend(text.chars().filter(|c| !c.is_control()))
                });
                Effect::Consumed
            }
            WindowEvent::MouseInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::Touch(_)
            | WindowEvent::DroppedFile(_)
            | WindowEvent::HoveredFile(_)
            | WindowEvent::HoveredFileCancelled => Effect::Consumed,
            _ => Effect::Pass,
        }
    }

    /// The lines the body shows: the sticky header, then the rows from the
    /// scroll position. Without an explorer, the source rows as printed.
    fn lines(&self, table: &Table) -> Vec<Line> {
        let capacity = self.layout.rows;
        let Some(explorer) = &self.explorer else {
            return (self.viewport.row()..table.source().len())
                .take(capacity)
                .map(|row| Line {
                    row,
                    position: None,
                    header: false,
                })
                .collect();
        };
        let mut lines = Vec::with_capacity(capacity);
        if let Some(row) = explorer.header_row().filter(|_| capacity > 0) {
            lines.push(Line {
                row,
                position: None,
                header: true,
            });
        }
        let room = capacity.saturating_sub(lines.len());
        lines.extend(
            explorer
                .shown()
                .iter()
                .enumerate()
                .skip(self.viewport.row())
                .take(room)
                .map(|(position, row)| Line {
                    row: *row,
                    position: Some(position),
                    header: false,
                }),
        );
        lines
    }

    pub(crate) fn draw(&self, sugarloaf: &mut impl TableCanvas, theme: UiTheme) {
        if !self.is_open() {
            return;
        }
        let l = self.layout;
        sugarloaf.begin_modal_layer();
        let paint = |s: &mut _, r: Rect, color| {
            if r.w > 0.0 && r.h > 0.0 {
                TableCanvas::paint_rect(s, r, color);
            }
        };
        paint(sugarloaf, l.card, theme.background);
        let format_label = format!("Format: {}", self.format.label());
        let format_rect = if self.can_format() {
            l.format
        } else {
            Rect::default()
        };
        let actions_rect = if self.can_row_actions() {
            l.actions
        } else {
            Rect::default()
        };
        for (rect, label, focused) in [
            (l.back, "← Back", self.focus == Focus::Back),
            (
                if self.can_copy() {
                    l.copy
                } else {
                    Rect::default()
                },
                self.copy_label(),
                self.focus == Focus::Copy,
            ),
            (format_rect, format_label.as_str(), false),
            (actions_rect, "Row actions", false),
        ] {
            paint(
                sugarloaf,
                rect,
                if focused { theme.raised } else { theme.surface },
            );
            if focused && rect.h >= 2.0 && rect.w > 0.0 {
                paint(
                    sugarloaf,
                    Rect {
                        y: rect.y + rect.h - 2.0,
                        h: 2.0,
                        ..rect
                    },
                    theme.outline,
                );
            }
            draw_label(sugarloaf, rect, label, l.font.min(14.0), theme.text);
        }
        if l.card.w >= 450.0 {
            draw_label(
                sugarloaf,
                Rect {
                    x: l.card.x + 132.0,
                    y: l.card.y + 10.0,
                    // Yield to the buttons, which sit left of Copy.
                    w: if actions_rect.w > 0.0 || format_rect.w > 0.0 {
                        let leftmost = if actions_rect.w > 0.0 {
                            actions_rect.x
                        } else {
                            format_rect.x
                        };
                        leftmost - 8.0 - (l.card.x + 132.0)
                    } else {
                        l.card.w - 260.0
                    }
                    .max(0.0),
                    h: 32.0,
                },
                "Table · read-only snapshot",
                14.0,
                theme.text,
            );
        }
        if let Some((_, Ok(table))) = &self.content {
            let col = self.viewport.column();
            let right = col.saturating_add(l.columns);
            let lines = self.lines(table);
            let ink = |alpha: f32, base: [f32; 4], over: [f32; 4]| {
                ui_theme::over(base, [over[0], over[1], over[2], alpha])
            };
            let mut opts = DrawOpts {
                font_size: l.font,
                color: color_u8(theme.text),
                ..DrawOpts::default()
            };
            for (visible, line) in lines.iter().enumerate() {
                let (row, y) = (line.row, l.body.y + visible as f32 * l.line);
                let band = Rect {
                    x: l.body.x,
                    y,
                    w: l.body.w,
                    h: l.line,
                };
                if line.header {
                    paint(sugarloaf, band, theme.surface);
                }
                if let (Some(explorer), Some(position)) = (&self.explorer, line.position)
                {
                    let marked = explorer.is_marked(row);
                    let current = position == explorer.cursor();
                    let mut color = theme.background;
                    if marked {
                        color = ink(0.2, color, theme.accent);
                    }
                    if current {
                        color = ink(0.22, color, theme.outline);
                    }
                    if marked || current {
                        paint(sugarloaf, band, color);
                    }
                    // A bar in the margin marks a row without relying on color.
                    if marked && l.body.x - l.card.x >= 12.0 {
                        paint(
                            sugarloaf,
                            Rect {
                                x: l.body.x - 10.0,
                                y: y + 2.0,
                                w: 4.0,
                                h: (l.line - 4.0).max(0.0),
                            },
                            theme.accent,
                        );
                    }
                    if current && explorer.has_columns() {
                        let starts = table.column_starts();
                        let column = explorer.cursor_column();
                        let start = starts.get(column).copied().unwrap_or(0).max(col);
                        let end = starts
                            .get(column + 1)
                            .copied()
                            .unwrap_or(table.width())
                            .min(right);
                        if start < end {
                            let cell = Rect {
                                x: l.body.x + (start - col) as f32 * l.cell,
                                y,
                                w: (end - start) as f32 * l.cell,
                                h: l.line,
                            };
                            paint(
                                sugarloaf,
                                cell,
                                ink(0.3, theme.background, theme.outline),
                            );
                            paint(
                                sugarloaf,
                                Rect {
                                    y: y + l.line - 3.0,
                                    h: 2.0,
                                    ..cell
                                },
                                theme.outline,
                            );
                        }
                    }
                }
                opts.bold = line.header;
                for (i, start) in table.column_starts().iter().copied().enumerate() {
                    let end = table
                        .column_starts()
                        .get(i + 1)
                        .copied()
                        .unwrap_or(table.width())
                        .min(right);
                    let start = start.max(col);
                    if start >= end {
                        continue;
                    }
                    if let Some(range) =
                        table.visible_range(row, start, end - start, cell_width)
                    {
                        let text = &table.source()[row][range.bytes];
                        let available =
                            (end - start - range.leading_cells) as f32 * l.cell;
                        let measured = sugarloaf.text_mut().measure(text, &opts);
                        opts.font_size =
                            l.font * (available / measured.max(1.0)).min(1.0);
                        sugarloaf.text_mut().draw(
                            l.body.x
                                + (start - col + range.leading_cells) as f32 * l.cell,
                            y + (l.line - l.font) / 2.0,
                            text,
                            &opts,
                        );
                        opts.font_size = l.font;
                        // The sort arrow follows the header text. The slice
                        // keeps the column's padding, so measure the text.
                        let sort = self.explorer.as_ref().and_then(Explorer::sort);
                        if let Some(sort) = sort.filter(|s| line.header && s.column == i)
                        {
                            let text_end =
                                start + range.leading_cells + cell_width(text.trim_end());
                            // One cell of air when there is room, else touching
                            // the text; never on the column separator.
                            let at = if text_end + 2 < end {
                                text_end + 1
                            } else {
                                text_end
                            };
                            if at + 1 < end {
                                opts.bold = false;
                                sugarloaf.text_mut().draw(
                                    l.body.x + (at - col) as f32 * l.cell,
                                    y + (l.line - l.font) / 2.0,
                                    match sort.direction {
                                        SortDirection::Ascending => "↑",
                                        SortDirection::Descending => "↓",
                                    },
                                    &opts,
                                );
                                opts.bold = true;
                            }
                        }
                    }
                }
                paint(
                    sugarloaf,
                    Rect {
                        x: l.body.x,
                        y: y + l.line - 1.0,
                        w: l.body.w,
                        h: 1.0,
                    },
                    ui_theme::over(
                        theme.background,
                        [theme.outline[0], theme.outline[1], theme.outline[2], 0.16],
                    ),
                );
            }
            for separator in table
                .separators()
                .iter()
                .copied()
                .filter(|s| *s >= col && *s < right)
            {
                paint(
                    sugarloaf,
                    Rect {
                        x: l.body.x + (separator - col) as f32 * l.cell,
                        y: l.body.y,
                        w: 1.0,
                        h: lines.len() as f32 * l.line,
                    },
                    ui_theme::over(
                        theme.background,
                        [theme.outline[0], theme.outline[1], theme.outline[2], 0.2],
                    ),
                );
            }
            paint(sugarloaf, l.track, theme.surface);
            if let Some((start, width)) = self.viewport.horizontal_thumb(l.track.w) {
                paint(
                    sugarloaf,
                    Rect {
                        x: l.track.x + start,
                        w: width,
                        ..l.track
                    },
                    theme.outline,
                );
            }
            self.draw_status(sugarloaf, table, theme);
            if l.card.w >= 300.0 && l.card.h >= 140.0 {
                crate::renderer::ui_theme::draw_shortcut_hint(
                    sugarloaf.text_mut(),
                    [l.body.x, l.card.y + l.card.h - 27.0, l.body.w, 24.0],
                    &self.hint(),
                    11.0,
                    theme,
                );
            }
        } else {
            let message = match self.content.as_ref().map(|(_, result)| result) {
                Some(Err(TableError::Capacity)) => CAPACITY_MESSAGE,
                Some(Err(TableError::InvalidText)) => {
                    "Unsupported control text. Return to terminal to inspect."
                }
                _ => "No aligned table found. Select table rows, then open again.",
            };
            draw_message(sugarloaf, l.body, message, theme.muted_text);
        }
        sugarloaf.end_modal_layer();
    }

    /// The key hint, most useful keys first. Parts that do not fit are cut by
    /// the hint drawing, never wrapped over the status line.
    fn hint(&self) -> String {
        let wide = self.layout.card.w >= 620.0;
        let Some(explorer) = &self.explorer else {
            return if wide && self.can_format() {
                "Arrows: pan | F: format | Ctrl+C: copy | Esc / Backspace / Alt+Left: back"
            } else if wide {
                "Arrows: pan | Ctrl+C: copy | Esc / Backspace / Alt+Left: back"
            } else {
                "Esc / Backspace / Alt+Left: back"
            }
            .into();
        };
        if self.editing.is_some() {
            return "Enter: keep | Esc: cancel | Ctrl+U: clear".into();
        }
        if !wide {
            return "Esc / Backspace / Alt+Left: back".into();
        }
        // Esc comes early so a narrow card never cuts the way out.
        let mut parts = vec!["Arrows: move", "Esc: back", "/: filter"];
        if explorer.has_columns() {
            parts.push("Enter: actions");
            parts.extend(["S: sort", "Space: mark", "Y: cell", "Shift+Y: rows"]);
            parts.extend(["C: column", "I: insert"]);
        } else {
            parts.extend(["Space: mark", "Shift+Y: rows"]);
        }
        if self.can_format() {
            parts.push("F: format");
        }
        parts.extend(["Ctrl+C: copy", "R: reset"]);
        parts.join(" | ")
    }

    /// One line under the scroll track: the filter being typed, or the notice
    /// of the last action and the state of the view.
    fn draw_status(
        &self,
        sugarloaf: &mut impl TableCanvas,
        table: &Table,
        theme: UiTheme,
    ) {
        let (l, Some(explorer)) = (self.layout, &self.explorer) else {
            return;
        };
        let rect = l.status;
        let font = l.font.min(13.0);
        if rect.h < font + 4.0 {
            return;
        }
        let opts = DrawOpts {
            font_size: font,
            color: color_u8(theme.text),
            ..DrawOpts::default()
        };
        let room = rect.w - 12.0;
        if self.editing.is_some() {
            // How many rows match, at the right; the filter keeps the rest.
            let count =
                format!("{} of {} rows", explorer.shown().len(), explorer.total());
            let count_width = sugarloaf.text_mut().measure(&count, &opts) + 12.0;
            let room = if room - count_width >= 120.0 {
                draw_label(
                    sugarloaf,
                    Rect {
                        x: rect.x + rect.w - count_width,
                        w: count_width,
                        ..rect
                    },
                    &count,
                    font,
                    theme.muted_text,
                );
                room - count_width
            } else {
                room
            };
            // Keep the end of a long filter on screen, where the typing is.
            let full = format!("Filter: {}|", explorer.filter());
            let mut start = 0;
            while sugarloaf.text_mut().measure(&full[start..], &opts) > room {
                match full[start..].chars().next() {
                    Some(c) if start + c.len_utf8() < full.len() => start += c.len_utf8(),
                    _ => break,
                }
            }
            draw_label(sugarloaf, rect, &full[start..], font, theme.text);
            return;
        }
        let notice = self.notice.as_deref();
        let mut candidates = Vec::new();
        for long in [true, false] {
            let status = explorer.status(table, long);
            candidates.push(match notice {
                Some(notice) => format!("{notice} · {status}"),
                None => status,
            });
        }
        candidates.extend(notice.map(str::to_owned));
        candidates.push(explorer.status(table, false));
        if let Some(text) = candidates
            .iter()
            .find(|text| sugarloaf.text_mut().measure(text, &opts) <= room)
        {
            let color = if notice.is_some() {
                theme.text
            } else {
                theme.muted_text
            };
            draw_label(sugarloaf, rect, text, font, color);
        }
    }
}

fn draw_label(
    sugarloaf: &mut impl TableCanvas,
    rect: Rect,
    label: &str,
    font: f32,
    color: [f32; 4],
) {
    let opts = DrawOpts {
        font_size: font,
        color: color_u8(color),
        ..DrawOpts::default()
    };
    // Tiny viewports never put partial controls or text over the terminal.
    if rect.h >= font + 4.0 && sugarloaf.text_mut().measure(label, &opts) + 12.0 <= rect.w
    {
        sugarloaf
            .text_mut()
            .draw(rect.x + 6.0, rect.y + 5.0, label, &opts);
    }
}

fn draw_message(
    surface: &mut impl TableCanvas,
    rect: Rect,
    message: &str,
    color: [f32; 4],
) {
    use crate::automexia::ui::command_info::{pack, Label};
    let mut opts = DrawOpts {
        font_size: 14.0,
        color: color_u8(color),
        ..DrawOpts::default()
    };
    let labels = [Label {
        text: message,
        leading: 0.0,
        padding: 0.0,
        align_end: false,
    }];
    if let Some(band) = pack(&labels, rect.w, 0.0, |_, text| {
        surface.text_mut().measure(text, &opts)
    }) {
        for fragment in band
            .fragments
            .iter()
            .filter(|f| (f.row + 1) as f32 * 22.0 <= rect.h)
        {
            opts.font_size = 14.0 * fragment.text_scale;
            surface.text_mut().draw(
                rect.x + fragment.x,
                rect.y + fragment.row as f32 * 22.0,
                &message[fragment.bytes.clone()],
                &opts,
            );
        }
    }
}

#[cfg(test)]
#[path = "table_view_tests.rs"]
mod tests;

/// Same text shaper and drawing stream for live rendering and controlled CPU
/// evidence. The adapter owns graphics only, never terminal data or authority.
pub(crate) trait TableCanvas {
    fn text_mut(&mut self) -> &mut rio_backend::sugarloaf::text::Text;
    fn begin_modal_layer(&mut self);
    fn end_modal_layer(&mut self);
    fn paint_rect(&mut self, rect: Rect, color: [f32; 4]);
}

impl TableCanvas for Sugarloaf<'_> {
    fn text_mut(&mut self) -> &mut rio_backend::sugarloaf::text::Text {
        Sugarloaf::text_mut(self)
    }
    fn begin_modal_layer(&mut self) {
        Sugarloaf::begin_modal_layer(self);
    }
    fn end_modal_layer(&mut self) {
        Sugarloaf::end_modal_layer(self);
    }
    fn paint_rect(&mut self, r: Rect, color: [f32; 4]) {
        self.rect(None, r.x, r.y, r.w, r.h, color, 0.0, 48);
    }
}
