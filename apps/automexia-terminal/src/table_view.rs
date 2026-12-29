//! Table mode: one explicit action puts a cursor on a table where it already is
//! in the pane, to move, sort, filter, copy, insert or act on it.
//!
//! The table is a read-only snapshot drawn over the terminal's own cells. The
//! terminal's text, cursor, selection and scrollback are never changed, typing
//! is not forwarded to the program, and nothing is run or saved. Nothing is
//! scanned, retained or scheduled until the mode is opened, and closing it
//! releases everything.

mod draw;
mod place;

use crate::automexia::table_output::{Located, Scan};
use automexia_ui_model::tables::{
    CopyScope, Explorer, ExportFormat, LayoutOptions, RowContext, Table, TableError,
    MAX_FILTER_BYTES,
};
use place::{Placement, Popup, Shape, Spot};
use rio_window::{
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::{Key, ModifiersState, NamedKey},
};

pub(crate) use draw::PaintOptions;
#[cfg(test)]
pub(crate) use draw::TableCanvas;
pub(crate) use place::{Geometry, Rect, ScreenRows};

/// What table mode says when a capture is over `TableLimits::VIEWER`. The
/// numbers are checked against the limits by a test.
const CAPACITY_MESSAGE: &str =
    "That table is over 4,096 rows or 1 MiB. Select part of it and try again.";
const INVALID_MESSAGE: &str =
    "That text has control characters, so it cannot be read as a table.";
const MISSING_MESSAGE: &str =
    "No table here. Select the rows you mean, then use table mode again.";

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
    /// Open `link()` with the system's browser.
    OpenLink,
    /// Close a message and let the key go on to where it was headed.
    Dismiss,
    Close,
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

/// One entry of the actions menu, also reachable by its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    OpenLink,
    CopyCell,
    CopyRows,
    CopyColumn,
    CopyTable,
    Insert,
    FilterValue,
    Sort,
    RowActions,
}

impl Action {
    fn key(self) -> &'static str {
        match self {
            Self::OpenLink => "o",
            Self::CopyCell => "y",
            Self::CopyRows => "Y",
            Self::CopyColumn => "c",
            Self::CopyTable => "Ctrl+C",
            Self::Insert => "i",
            Self::FilterValue => "=",
            Self::Sort => "s",
            Self::RowActions => "x",
        }
    }
    /// Column operations need header evidence; see the explorer.
    fn needs_columns(self) -> bool {
        !matches!(self, Self::CopyRows | Self::CopyTable)
    }
}

/// What a pane position holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Header(Option<usize>),
    /// A data row, by position among the shown rows, and its column.
    Row(usize, Option<usize>),
    /// Inside the covered band, but not on a row.
    Band,
    /// The mode bar.
    Bar,
    Item(usize),
    /// Outside the table: clicking there leaves table mode.
    Outside,
}

#[derive(Default)]
pub(crate) struct TableView {
    content: Option<(usize, Result<Table, TableError>)>,
    /// The other tables the same scan found, to step to.
    scan: Scan,
    screen: ScreenRows,
    /// Where its rows were on screen.
    spot: Spot,
    /// Cursor, sort, filter and marks over the snapshot. Absent when there is
    /// no table or nothing in it to explore.
    explorer: Option<Explorer>,
    geometry: Geometry,
    options: LayoutOptions,
    shape: Shape,
    /// First shown row drawn below the header.
    first: usize,
    /// Cells panned, when the rows are drawn as printed.
    left: usize,
    /// The filter as it was before this edit began; Escape restores it.
    editing: Option<String>,
    /// Filter text the input method is still composing.
    composing: String,
    /// What the pending `Effect::Copy` writes. Reset by every key press.
    copy_kind: CopyKind,
    /// A short result of the last action, shown until the next key press.
    notice: Option<String>,
    /// How the table is copied. Plain text, the terminal's own rows, is the
    /// default; the other formats are explicit and per visit.
    format: ExportFormat,
    /// The formats this table can produce, decided once when it opens so
    /// neither key handling nor drawing re-runs an export.
    formats: Vec<ExportFormat>,
    /// The selected entry of the open actions menu.
    menu: Option<usize>,
    help: bool,
    pointer: (f32, f32),
    wheel: [f32; 2],
    pressed: Option<Target>,
}

impl TableView {
    /// Open over a table with no known screen position.
    pub(crate) fn open(&mut self, route: usize, table: Result<Table, TableError>) {
        *self = Self::default();
        self.set_table(route, table, Spot::default());
    }

    /// Open over a located table, drawn where its rows are on screen, with the
    /// scan's other tables a key away.
    pub(crate) fn open_located(
        &mut self,
        route: usize,
        scan: Scan,
        located: Located,
        screen: ScreenRows,
    ) {
        *self = Self::default();
        let spot = screen.spot(&located.rows);
        self.scan = scan;
        self.screen = screen;
        self.set_table(route, Ok(located.table), spot);
    }

    /// Show `table`, resetting everything that belonged to the one before it.
    fn set_table(&mut self, route: usize, table: Result<Table, TableError>, spot: Spot) {
        self.formats = table.as_ref().map_or_else(
            |_| Vec::new(),
            |table| {
                ExportFormat::ALL
                    .into_iter()
                    .filter(|format| table.export(*format).is_ok())
                    .collect()
            },
        );
        self.explorer = table.as_ref().ok().and_then(Explorer::new);
        self.content = Some((route, table));
        self.spot = spot;
        self.format = ExportFormat::default();
        (self.first, self.left) = (0, 0);
        (self.menu, self.editing, self.pressed) = (None, None, None);
        self.composing.clear();
        self.reshape();
    }

    pub(crate) fn is_open(&self) -> bool {
        self.content.is_some()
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

    fn table(&self) -> Option<&Table> {
        self.content.as_ref()?.1.as_ref().ok()
    }

    /// Why there is no table to act on.
    fn message(&self) -> &'static str {
        match self.content.as_ref().map(|(_, result)| result) {
            Some(Err(TableError::Capacity)) => CAPACITY_MESSAGE,
            Some(Err(TableError::InvalidText)) => INVALID_MESSAGE,
            _ => MISSING_MESSAGE,
        }
    }

    fn has_columns(&self) -> bool {
        self.explorer.as_ref().is_some_and(Explorer::has_columns)
    }

    fn can_copy(&self) -> bool {
        self.table().is_some()
    }

    /// Another format than plain text can be chosen for this table.
    fn can_format(&self) -> bool {
        self.formats.len() > 1
    }

    /// The exact text of the cell under the cursor, when columns are real.
    fn cell(&self) -> Option<&str> {
        self.explorer.as_ref()?.cell(self.table()?)
    }

    /// The header and the cells of the row under the cursor, for the Quick
    /// Actions that apply to this table.
    pub(crate) fn row_context(&self) -> Option<RowContext> {
        self.explorer.as_ref()?.row_context(self.table()?)
    }

    /// The cell under the cursor, when it is a web link that is safe to hand
    /// to the system's browser. Nothing else is ever opened from a table.
    pub(crate) fn link(&self) -> Option<String> {
        let cell = self.cell()?.trim();
        let url = url::Url::parse(cell).ok()?;
        (matches!(url.scheme(), "http" | "https") && crate::hints::safe_open_target(cell))
            .then(|| cell.to_owned())
    }

    /// The cell as a filter that means exactly itself.
    fn filter_value(&self) -> Option<String> {
        let cell = self.cell()?;
        (!cell.trim().is_empty()
            && !cell.starts_with('!')
            && cell.len() <= MAX_FILTER_BYTES)
            .then(|| cell.to_owned())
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

    /// The entries of the actions menu for the cursor, in menu order.
    fn actions(&self) -> Vec<Action> {
        let Some(explorer) = &self.explorer else {
            return Vec::new();
        };
        let row = explorer.cursor_row().is_some();
        let cell = self.cell().is_some_and(|cell| !cell.is_empty());
        [
            (Action::OpenLink, self.link().is_some()),
            (Action::CopyCell, cell),
            (Action::CopyRows, row),
            (Action::CopyColumn, row && self.has_columns()),
            (Action::CopyTable, self.can_copy()),
            (Action::Insert, self.insert_text().is_some()),
            (Action::FilterValue, self.filter_value().is_some()),
            (Action::Sort, self.has_columns()),
            (Action::RowActions, row && self.has_columns()),
        ]
        .into_iter()
        .filter_map(|(action, offered)| offered.then_some(action))
        .collect()
    }

    fn action_label(&self, action: Action) -> String {
        let (Some(table), Some(explorer)) = (self.table(), &self.explorer) else {
            return String::new();
        };
        let column = || explorer.column_label(table, explorer.cursor_column());
        match action {
            Action::OpenLink => "Open link".into(),
            Action::CopyCell => "Copy cell".into(),
            Action::CopyRows if explorer.marked_count() > 1 => {
                format!("Copy {} marked rows", explorer.marked_count())
            }
            Action::CopyRows => "Copy row".into(),
            Action::CopyColumn => format!("Copy column {}", column()),
            Action::CopyTable => {
                let what = match explorer.scope() {
                    CopyScope::All => "table",
                    CopyScope::Shown => "shown rows",
                    CopyScope::Marked => "marked rows",
                };
                if self.can_format() {
                    format!("Copy {what} as < {} >", self.format.label())
                } else {
                    format!("Copy {what}")
                }
            }
            Action::Insert => "Insert at prompt".into(),
            Action::FilterValue => "Only rows with this value".into(),
            Action::Sort => format!("Sort by {}", column()),
            Action::RowActions => "Quick Actions for this row".into(),
        }
    }

    /// Do what a key or a menu entry asked, or say why it cannot be done.
    fn run(&mut self, action: Action) -> Effect {
        if action.needs_columns() && !self.has_columns() {
            self.notice = Some("This table has no header, so it has no columns.".into());
            return Effect::Consumed;
        }
        match action {
            Action::OpenLink if self.link().is_some() => return Effect::OpenLink,
            Action::OpenLink => {
                self.notice = Some("This cell is not a web link.".into());
            }
            Action::CopyCell => return self.start_copy(CopyKind::Cell),
            Action::CopyRows => return self.start_copy(CopyKind::Rows),
            Action::CopyColumn => return self.start_copy(CopyKind::Column),
            Action::CopyTable => return self.start_copy(CopyKind::Table),
            Action::Insert if self.insert_text().is_some() => return Effect::Insert,
            Action::Insert => self.notice = Some("Nothing to insert.".into()),
            Action::FilterValue => match self.filter_value() {
                Some(value) => self.update(|e, t| e.set_filter(t, &value)),
                None => {
                    self.notice = Some("This value cannot be used as a filter.".into());
                }
            },
            Action::Sort => self.update(|e, t| e.toggle_sort_at_cursor(t)),
            Action::RowActions if self.row_context().is_some() => {
                return Effect::RowActions;
            }
            Action::RowActions => self.notice = Some("No row is shown.".into()),
        }
        Effect::Consumed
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

    /// Move to the next (or previous) format this table can produce, skipping
    /// the ones it cannot. Never copies.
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

    /// Show the table above (`older`) or below this one.
    fn step(&mut self, older: bool) {
        let found = self.scan.step(older);
        let route = self.content.as_ref().map(|(route, _)| *route);
        match (found, route) {
            (Some(located), Some(route)) => {
                let spot = self.screen.spot(&located.rows);
                self.set_table(route, Ok(located.table), spot);
            }
            _ => self.notice = Some("There is no other table here.".into()),
        }
    }

    /// Screen-reader summary: where the cursor is, what the view is, and the
    /// keys that matter.
    pub(crate) fn accessibility_summary(&self) -> String {
        let (Some(table), Some(explorer)) = (self.table(), &self.explorer) else {
            return format!("Table mode. {} Escape closes.", self.message());
        };
        if self.editing.is_some() {
            return format!(
                "Table mode. Filter: {}. Enter keeps it. Escape cancels.",
                explorer.filter()
            );
        }
        if let Some(selected) = self.menu {
            let actions = self.actions();
            if let Some(action) = actions.get(selected) {
                return format!(
                    "Table mode actions. {}, {} of {}. Enter runs it. Escape closes the list.",
                    self.action_label(*action),
                    selected + 1,
                    actions.len()
                );
            }
        }
        let mut text = format!("Table mode. {}", explorer.describe(table));
        if let Some(notice) = &self.notice {
            text.push_str(&format!(" {notice}."));
        }
        text.push_str(" Arrows move. Enter lists actions. Slash filters.");
        if explorer.has_columns() {
            text.push_str(" S sorts. Y copies the cell. I inserts at the prompt.");
        }
        text.push_str(&format!(
            " Space marks. Copy format {}. Question mark lists keys. Escape closes.",
            self.format.label()
        ));
        text
    }

    fn reshape(&mut self) {
        self.shape = match (self.content.as_ref(), &self.explorer) {
            (Some((_, Ok(table))), Some(explorer)) => {
                Shape::new(table, explorer, self.geometry.columns, self.options)
            }
            _ => Shape::default(),
        };
        self.follow_cursor();
    }

    /// Follow the pane. Called before drawing and before reading input, so a
    /// click never lands on a stale position.
    pub(crate) fn fit(&mut self, geometry: Geometry, options: LayoutOptions) {
        let geometry = geometry.sanitized();
        if geometry == self.geometry && options == self.options {
            return;
        }
        let relayout =
            geometry.columns != self.geometry.columns || options != self.options;
        let resized = relayout || geometry.rows != self.geometry.rows;
        (self.geometry, self.options) = (geometry, options);
        if relayout {
            self.reshape();
        } else if resized {
            self.follow_cursor();
        }
    }

    fn data_rows(&self) -> usize {
        self.explorer.as_ref().map_or(0, |explorer| {
            place::data_rows(&self.shape, explorer, &self.geometry, self.spot)
        })
    }

    fn max_left(&self) -> usize {
        self.table().map_or(0, |table| {
            self.shape
                .width(table)
                .saturating_sub(self.geometry.columns)
        })
    }

    /// Scroll just far enough that the cursor row and cell are on screen.
    fn follow_cursor(&mut self) {
        let data_rows = self.data_rows();
        let max_left = self.max_left();
        let (Some((_, Ok(table))), Some(explorer)) = (&self.content, &self.explorer)
        else {
            (self.first, self.left) = (0, 0);
            return;
        };
        self.first = place::follow(&self.shape, explorer, data_rows, self.first);
        if explorer.has_columns() {
            if let Some((start, width)) =
                self.shape.column(table, explorer.cursor_column())
            {
                let end = start + width;
                if start < self.left {
                    self.left = start;
                } else if end > self.left + self.geometry.columns {
                    // Reveal the end of the cell, but never push its start off.
                    self.left = (end - self.geometry.columns).min(start);
                }
            }
        }
        self.left = self.left.min(max_left);
    }

    fn pan(&mut self, delta: isize) {
        self.left = self.left.saturating_add_signed(delta).min(self.max_left());
    }

    fn scroll_rows(&mut self, delta: isize) {
        let data_rows = self.data_rows();
        if let Some(explorer) = &self.explorer {
            self.first = self
                .first
                .saturating_add_signed(delta)
                .min(place::last_first(&self.shape, explorer, data_rows));
        }
    }

    fn move_rows(&mut self, delta: isize) {
        if let Some(explorer) = &mut self.explorer {
            explorer.move_cursor(delta);
        }
        self.follow_cursor();
    }

    fn move_columns(&mut self, delta: isize) {
        if !self.has_columns() {
            return self.pan(delta);
        }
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

    /// Composed text for the filter being typed. It applies once committed.
    fn compose(&mut self, ime: &rio_window::event::Ime) -> Effect {
        use rio_window::event::Ime;
        match ime {
            Ime::Preedit(text, _) => {
                self.composing = crate::ime::field_composition(text, MAX_FILTER_BYTES);
            }
            Ime::Commit(text) => {
                self.composing.clear();
                self.edit_filter(|filter| {
                    filter.extend(text.chars().filter(|c| !c.is_control()))
                });
            }
            Ime::Enabled | Ime::Disabled => {}
        }
        Effect::Consumed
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
        let back = crate::bindings::menu_back_shortcut(key, mods, true);
        if self.explorer.is_none() {
            return match key {
                Key::Named(NamedKey::Escape) => Effect::Close,
                _ if back => Effect::Close,
                _ if is_modifier(key) => Effect::Consumed,
                _ => Effect::Dismiss,
            };
        }
        if is_modifier(key) {
            return Effect::Consumed;
        }
        self.notice = None;
        self.copy_kind = CopyKind::Table;
        if std::mem::take(&mut self.help) {
            return Effect::Consumed;
        }
        if let Some(selected) = self.menu {
            return self.menu_key(key, mods, selected);
        }
        // Typing a filter owns every key, Backspace included.
        if self.editing.is_some() {
            return self.edit_key(key, mods);
        }
        if back {
            return Effect::Close;
        }
        let control = mods.control_key() || mods.super_key();
        let shift = mods.shift_key();
        let page = self.data_rows().max(1) as isize;
        match key {
            Key::Named(NamedKey::Escape) => return Effect::Close,
            // Shift pans and scrolls without moving the cursor.
            Key::Named(NamedKey::ArrowLeft) if shift => self.pan(-1),
            Key::Named(NamedKey::ArrowRight) if shift => self.pan(1),
            Key::Named(NamedKey::ArrowUp) if shift => self.scroll_rows(-1),
            Key::Named(NamedKey::ArrowDown) if shift => self.scroll_rows(1),
            Key::Named(NamedKey::PageUp) if shift => self.scroll_rows(-page),
            Key::Named(NamedKey::PageDown) if shift => self.scroll_rows(page),
            Key::Named(NamedKey::ArrowLeft) => self.move_columns(-1),
            Key::Named(NamedKey::ArrowRight) => self.move_columns(1),
            Key::Named(NamedKey::ArrowUp) => self.move_rows(-1),
            Key::Named(NamedKey::ArrowDown) => self.move_rows(1),
            Key::Named(NamedKey::PageUp) => self.move_rows(-page),
            Key::Named(NamedKey::PageDown) => self.move_rows(page),
            Key::Named(named @ (NamedKey::Home | NamedKey::End)) => {
                let end = *named == NamedKey::End;
                if let Some(explorer) = &mut self.explorer {
                    explorer.move_to(if end { usize::MAX } else { 0 });
                    if control {
                        explorer.set_column(if end { usize::MAX } else { 0 });
                    }
                }
                self.follow_cursor();
            }
            Key::Named(NamedKey::Tab) => self.step(!shift),
            Key::Named(NamedKey::Space) => {
                if let Some(explorer) = &mut self.explorer {
                    explorer.toggle_mark();
                }
                self.move_rows(1);
            }
            Key::Named(NamedKey::Enter) => self.menu = Some(0),
            Key::Character(c) if control && c.eq_ignore_ascii_case("c") => {
                return self.run(Action::CopyTable);
            }
            Key::Character(c) if !control && !mods.alt_key() => {
                return self.character(c, shift);
            }
            _ => (), // Every other key stays local: no shell input, no paste.
        }
        Effect::Consumed
    }

    fn character(&mut self, character: &str, shift: bool) -> Effect {
        match character.to_ascii_lowercase().as_str() {
            "/" => {
                self.editing = self.explorer.as_ref().map(|e| e.filter().to_owned());
                self.composing.clear();
            }
            "?" => self.help = true,
            "q" => return Effect::Close,
            "h" => self.move_columns(-1),
            "l" => self.move_columns(1),
            "k" => self.move_rows(-1),
            "j" => self.move_rows(1),
            "a" => self.update(|e, _| e.toggle_all()),
            "r" => self.update(|e, t| e.reset(t)),
            "f" => {
                if self.can_format() {
                    self.cycle_format(!shift);
                    self.notice = Some(format!("Copy format: {}", self.format.label()));
                }
            }
            "y" if shift => return self.run(Action::CopyRows),
            "y" => return self.run(Action::CopyCell),
            "c" => return self.run(Action::CopyColumn),
            "i" => return self.run(Action::Insert),
            "s" => return self.run(Action::Sort),
            "=" => return self.run(Action::FilterValue),
            "o" => return self.run(Action::OpenLink),
            "x" => return self.run(Action::RowActions),
            _ => (),
        }
        Effect::Consumed
    }

    /// Keys while the actions menu is open.
    fn menu_key(&mut self, key: &Key, mods: ModifiersState, selected: usize) -> Effect {
        let actions = self.actions();
        let count = actions.len().max(1);
        let selected = selected.min(count - 1);
        let action = actions.get(selected).copied();
        let control = mods.control_key() || mods.super_key();
        match key {
            Key::Named(NamedKey::Escape | NamedKey::Backspace) => self.menu = None,
            Key::Named(NamedKey::ArrowUp) => {
                self.menu = Some((selected + count - 1) % count);
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::Tab) => {
                self.menu = Some((selected + 1) % count);
            }
            Key::Named(NamedKey::Home) => self.menu = Some(0),
            Key::Named(NamedKey::End) => self.menu = Some(count - 1),
            Key::Named(side @ (NamedKey::ArrowLeft | NamedKey::ArrowRight))
                if action == Some(Action::CopyTable) =>
            {
                self.cycle_format(*side == NamedKey::ArrowRight);
            }
            Key::Named(NamedKey::Enter | NamedKey::Space) => {
                self.menu = None;
                if let Some(action) = action {
                    return self.run(action);
                }
            }
            Key::Character(c) if control && c.eq_ignore_ascii_case("c") => {
                self.menu = None;
                return self.run(Action::CopyTable);
            }
            Key::Character(c) if !control && !mods.alt_key() => {
                match c.to_ascii_lowercase().as_str() {
                    "k" => self.menu = Some((selected + count - 1) % count),
                    "j" => self.menu = Some((selected + 1) % count),
                    "q" => self.menu = None,
                    letter => {
                        let wanted = match letter {
                            "y" if mods.shift_key() => "Y",
                            other => other,
                        };
                        if let Some(action) =
                            actions.iter().copied().find(|a| a.key() == wanted)
                        {
                            self.menu = None;
                            return self.run(action);
                        }
                    }
                }
            }
            _ => (),
        }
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
            Key::Named(NamedKey::ArrowUp) => self.move_rows(-1),
            Key::Named(NamedKey::ArrowDown) => self.move_rows(1),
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

    fn placement(&self) -> Option<Placement> {
        Some(place::place(
            &self.shape,
            self.explorer.as_ref()?,
            &self.geometry,
            self.spot,
            self.first,
        ))
    }

    /// The cursor cell in pane cells: column, row, width and height.
    fn cursor_cell(&self, placement: &Placement) -> Rect {
        let fallback = Rect {
            x: 0.0,
            y: placement.top as f32,
            w: 1.0,
            h: 1.0,
        };
        let (Some(table), Some(explorer)) = (self.table(), &self.explorer) else {
            return fallback;
        };
        let Some(line) = placement
            .lines
            .iter()
            .find(|line| line.position == Some(explorer.cursor()))
        else {
            return fallback;
        };
        let (start, width) = self
            .shape
            .column(table, explorer.cursor_column())
            .unwrap_or((0, self.shape.width(table)));
        Rect {
            x: start.saturating_sub(self.left) as f32,
            y: line.y as f32,
            w: width as f32,
            h: line.height as f32,
        }
    }

    /// The open menu's entries and where they are drawn.
    fn menu_box(&self) -> Option<(Vec<Action>, usize, Popup)> {
        let selected = self.menu?;
        let actions = self.actions();
        let selected = selected.min(actions.len().checked_sub(1)?);
        // A margin, the label, two spaces, the key and a margin.
        let width = actions
            .iter()
            .map(|action| {
                crate::automexia::table_output::cell_width(&self.action_label(*action))
                    + action.key().len()
                    + 4
            })
            .max()?;
        let cell = self.cursor_cell(&self.placement()?);
        let popup = place::popup(&self.geometry, actions.len(), width, selected, cell);
        Some((actions, selected, popup))
    }

    fn target_at(&self, x: f32, y: f32) -> Target {
        let Some((column, row)) = self.geometry.cell_at(x, y) else {
            return Target::Outside;
        };
        if let Some((actions, _, popup)) = self.menu_box() {
            if let Some(item) = popup
                .item_at(column, row)
                .filter(|item| *item < actions.len())
            {
                return Target::Item(item);
            }
        }
        if row >= self.geometry.table_area() {
            return Target::Bar;
        }
        let (Some(table), Some(placement)) = (self.table(), self.placement()) else {
            return Target::Outside;
        };
        if row < placement.top || row >= placement.band_end {
            return Target::Outside;
        }
        let cell = column + self.left;
        let column = (cell < self.shape.width(table))
            .then(|| self.shape.column_at(table, cell))
            .flatten();
        match placement
            .lines
            .iter()
            .find(|line| (line.y..line.y + line.height).contains(&row))
        {
            Some(line) => match line.position {
                Some(position) => Target::Row(position, column),
                None => Target::Header(column),
            },
            None => Target::Band,
        }
    }

    fn select(&mut self, position: usize, column: Option<usize>) {
        if let Some(explorer) = &mut self.explorer {
            explorer.move_to(position);
            if let Some(column) = column {
                explorer.set_column(column);
            }
        }
        self.follow_cursor();
    }

    /// A button went down: rows respond at once, everything that could let the
    /// release reach the terminal waits for it.
    fn mouse_down(&mut self, button: MouseButton) {
        self.pressed = None;
        self.notice = None;
        if std::mem::take(&mut self.help) {
            return;
        }
        let (x, y) = self.pointer;
        let target = self.target_at(x, y);
        let menu_was_open = self.menu.is_some();
        if !matches!(target, Target::Item(_)) {
            self.menu = None;
        }
        match (button, target) {
            (MouseButton::Left, Target::Header(Some(column))) => {
                self.update(|e, t| {
                    e.set_column(column);
                    e.toggle_sort(t, column);
                });
            }
            (MouseButton::Left, Target::Row(position, column)) => {
                // A second click on the selected cell asks what to do with it.
                let again = !menu_was_open
                    && self.explorer.as_ref().is_some_and(|e| {
                        e.cursor() == position
                            && column.is_none_or(|c| c == e.cursor_column())
                    });
                self.select(position, column);
                if again {
                    self.menu = Some(0);
                }
            }
            (MouseButton::Right, Target::Row(position, column)) => {
                self.select(position, column);
                self.menu = Some(0);
            }
            (MouseButton::Left, target) => self.pressed = Some(target),
            _ => (),
        }
    }

    fn mouse_up(&mut self) -> Effect {
        let (x, y) = self.pointer;
        let target = self.target_at(x, y);
        match self.pressed.take() {
            Some(pressed) if pressed == target => match target {
                Target::Item(item) => {
                    let action = self.actions().get(item).copied();
                    self.menu = None;
                    self.copy_kind = CopyKind::Table;
                    action.map_or(Effect::Consumed, |action| self.run(action))
                }
                Target::Bar => {
                    self.help = true;
                    Effect::Consumed
                }
                Target::Outside => Effect::Close,
                _ => Effect::Consumed,
            },
            _ => Effect::Consumed,
        }
    }

    /// Whole wheel steps out of fractional deltas; hostile values are bounded.
    fn wheel_steps(&mut self, x: f32, y: f32) -> [isize; 2] {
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
        steps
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
                if let Target::Item(item) = self.target_at(self.pointer.0, self.pointer.1)
                {
                    self.menu = Some(item);
                }
                Effect::Consumed
            }
            WindowEvent::MouseInput { state, button, .. }
                if matches!(button, MouseButton::Left | MouseButton::Right) =>
            {
                if self.explorer.is_none() {
                    return match state {
                        ElementState::Pressed => {
                            self.pressed = Some(Target::Outside);
                            Effect::Consumed
                        }
                        ElementState::Released if self.pressed.take().is_some() => {
                            Effect::Close
                        }
                        ElementState::Released => Effect::Consumed,
                    };
                }
                match state {
                    ElementState::Pressed => {
                        self.mouse_down(*button);
                        Effect::Consumed
                    }
                    ElementState::Released => self.mouse_up(),
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if matches!(phase, TouchPhase::Started | TouchPhase::Cancelled) {
                    self.wheel = [0.0; 2];
                }
                if *phase != TouchPhase::Cancelled {
                    let (mut x, mut y) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => (-*x * 3.0, -*y * 3.0),
                        MouseScrollDelta::PixelDelta(p) => (
                            -p.x as f32 / scale / self.geometry.cell[0].max(1.0),
                            -p.y as f32 / scale / self.geometry.cell[1].max(1.0),
                        ),
                    };
                    if mods.shift_key() {
                        (x, y) = (x + y, 0.0);
                    }
                    let [columns, rows] = self.wheel_steps(x, y);
                    self.menu = None;
                    self.pan(columns);
                    self.scroll_rows(rows);
                }
                Effect::Consumed
            }
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                self.pressed = None;
                self.wheel = [0.0; 2];
                Effect::Pass
            }
            // Typing a filter accepts composed text; anywhere else IME input
            // stays in table mode and never reaches the shell.
            WindowEvent::Ime(ime) if self.editing.is_some() => self.compose(ime),
            WindowEvent::MouseInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::Touch(_)
            | WindowEvent::DroppedFile(_)
            | WindowEvent::HoveredFile(_)
            | WindowEvent::HoveredFileCancelled => Effect::Consumed,
            _ => Effect::Pass,
        }
    }
}

/// A key that only modifies another never acts and never ends a message.
fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Shift
                | NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Super
                | NamedKey::Meta
                | NamedKey::Hyper
                | NamedKey::CapsLock
                | NamedKey::NumLock
                | NamedKey::Fn
                | NamedKey::FnLock
        )
    )
}

#[cfg(test)]
#[path = "table_view_tests.rs"]
mod tests;
