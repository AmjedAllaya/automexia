//! A bounded, pure view over one captured table: a row and cell cursor, a
//! type-aware column sort, a text filter and row marks.
//!
//! The explorer never owns text. It holds row numbers into the [`Table`] it
//! was built from, so the captured source rows stay the only authority and a
//! copy is always a substring of what the terminal printed. Sorting, filtering
//! and marking change which rows are *shown*, never the table.
//!
//! Column operations (sort, cell and column copy, insert) need header
//! evidence, because a header is what establishes that the detected columns
//! are real. A table without it still supports a row cursor, a row filter,
//! marks and row copy.
//!
//! Sorting is decided from the shape of a column's own values, never from its
//! header name: numbers, sizes (`4.0K`, `128Mi`, `1.2GB`), percentages,
//! durations (`3d4h`, `00:01:30`) and ratios (`1/2`) compare by value, and
//! anything else compares as text with digit runs in numeric order
//! (`node-2` before `node-10`). Unset cells (`-`, `<none>`, empty) always sort
//! last, in either direction.

use super::{ExportError, ExportFormat, Table, TableRowKind};
use std::cmp::Ordering;

/// Longest filter the explorer keeps. A longer entry is cut at a character
/// boundary, so the filter and its cost stay bounded.
pub const MAX_FILTER_BYTES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: usize,
    pub direction: SortDirection,
}

/// How a column's values compare, decided from the values alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    /// Natural text order, case-insensitive.
    Text,
    /// Plain decimal numbers.
    Number,
    /// Byte sizes with an optional unit; a bare number counts as bytes, as in
    /// `sort -h`.
    Size,
    /// A number followed by `%`.
    Percent,
    /// `3d4h`, `250ms`, `1h30m`, `[[D-]HH:]MM:SS`.
    Duration,
    /// `ready/total`, such as `1/2`.
    Ratio,
}

/// What a whole-table copy covers right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyScope {
    /// Nothing is marked and the view is the original: the table as printed.
    All,
    /// The rows currently shown, in the order shown.
    Shown,
    /// The marked rows, in the order shown.
    Marked,
}

/// One row of a table with its header, copied out of the explorer so a
/// Quick Action can be offered for it after the viewer has closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowContext {
    /// The header's cell text, one entry per column.
    pub header: Vec<String>,
    /// The row's cell text, one entry per column.
    pub cells: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Explorer {
    header: Option<usize>,
    /// Source rows that hold data, in printed order.
    data: Vec<usize>,
    /// Source rows currently shown, in display order.
    shown: Vec<usize>,
    /// Case-folded source text, by source row. Only data rows are filled.
    folded: Vec<String>,
    /// Marks by source row. Always a subset of `shown`.
    marked: Vec<bool>,
    marks: usize,
    columns: usize,
    cursor: usize,
    column: usize,
    sort: Option<Sort>,
    filter: String,
    terms: Vec<String>,
    invert: bool,
}

impl Explorer {
    /// An explorer over `table`, or `None` when it has no data rows to explore.
    pub fn new(table: &Table) -> Option<Self> {
        let data: Vec<usize> = table
            .kinds
            .iter()
            .enumerate()
            .filter(|(_, kind)| **kind == TableRowKind::Data)
            .map(|(row, _)| row)
            .collect();
        if data.is_empty() {
            return None;
        }
        let header = table.records().ok().map(|(header, _)| header);
        let mut folded = vec![String::new(); table.source.len()];
        for row in &data {
            if let (Some(slot), Some(text)) =
                (folded.get_mut(*row), table.source.get(*row))
            {
                *slot = text.to_lowercase();
            }
        }
        Some(Self {
            header,
            shown: data.clone(),
            data,
            folded,
            marked: vec![false; table.source.len()],
            marks: 0,
            columns: table.starts.len().max(1),
            cursor: 0,
            column: 0,
            sort: None,
            filter: String::new(),
            terms: Vec::new(),
            invert: false,
        })
    }

    /// Columns are real only with header evidence. Without it the explorer
    /// offers row actions only.
    pub fn has_columns(&self) -> bool {
        self.header.is_some()
    }
    pub fn header_row(&self) -> Option<usize> {
        self.header
    }
    pub fn columns(&self) -> usize {
        self.columns
    }
    /// Data rows in the table.
    pub fn total(&self) -> usize {
        self.data.len()
    }
    /// Source rows currently shown, in display order.
    pub fn shown(&self) -> &[usize] {
        &self.shown
    }
    /// Position of the cursor among the shown rows.
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    /// The source row under the cursor, if any row is shown.
    pub fn cursor_row(&self) -> Option<usize> {
        self.shown.get(self.cursor).copied()
    }
    pub fn cursor_column(&self) -> usize {
        self.column
    }
    pub fn sort(&self) -> Option<Sort> {
        self.sort
    }
    pub fn filter(&self) -> &str {
        &self.filter
    }
    pub fn is_marked(&self, row: usize) -> bool {
        self.marked.get(row).copied().unwrap_or(false)
    }
    pub fn marked_count(&self) -> usize {
        self.marks
    }
    /// No sort and no filter: the rows are the table as printed.
    pub fn is_original_view(&self) -> bool {
        self.sort.is_none() && self.terms.is_empty()
    }
    pub fn scope(&self) -> CopyScope {
        if self.marks > 0 {
            CopyScope::Marked
        } else if self.is_original_view() {
            CopyScope::All
        } else {
            CopyScope::Shown
        }
    }

    /// Move the row cursor, clamped to the shown rows.
    pub fn move_cursor(&mut self, delta: isize) {
        self.move_to(self.cursor.saturating_add_signed(delta));
    }
    pub fn move_to(&mut self, position: usize) {
        self.cursor = position.min(self.shown.len().saturating_sub(1));
    }
    /// Move the cell cursor, clamped to the columns. Without header evidence
    /// there is no cell cursor.
    pub fn move_column(&mut self, delta: isize) {
        if self.has_columns() {
            self.column = self
                .column
                .saturating_add_signed(delta)
                .min(self.columns.saturating_sub(1));
        }
    }
    pub fn set_column(&mut self, column: usize) {
        if self.has_columns() {
            self.column = column.min(self.columns.saturating_sub(1));
        }
    }

    /// Mark or unmark the row under the cursor. Returns whether a row changed.
    pub fn toggle_mark(&mut self) -> bool {
        let Some(row) = self.cursor_row() else {
            return false;
        };
        let Some(slot) = self.marked.get_mut(row) else {
            return false;
        };
        *slot = !*slot;
        if *slot {
            self.marks += 1;
        } else {
            self.marks = self.marks.saturating_sub(1);
        }
        true
    }
    /// Mark every shown row, or clear the marks when they are all marked.
    pub fn toggle_all(&mut self) {
        let all = !self.shown.is_empty() && self.shown.iter().all(|r| self.is_marked(*r));
        self.clear_marks();
        if !all {
            for row in &self.shown {
                if let Some(slot) = self.marked.get_mut(*row) {
                    *slot = true;
                    self.marks += 1;
                }
            }
        }
    }
    pub fn clear_marks(&mut self) {
        self.marked.iter_mut().for_each(|slot| *slot = false);
        self.marks = 0;
    }

    /// Replace the filter and rebuild the view. Text is whitespace-separated
    /// terms, every one of which must appear (case-insensitively) in the row.
    /// A leading `!` shows the rows that do *not* match. An empty filter, or a
    /// lone `!`, shows everything. Marks on rows the filter hides are cleared,
    /// so a copy or insert never reaches a row that is not on screen.
    pub fn set_filter(&mut self, table: &Table, text: &str) {
        let text = truncate(text, MAX_FILTER_BYTES);
        let trimmed = text.trim_start();
        self.invert = trimmed.starts_with('!');
        let body = trimmed.strip_prefix('!').unwrap_or(trimmed);
        self.terms = body.split_whitespace().map(str::to_lowercase).collect();
        self.filter = text.to_owned();
        self.rebuild(table);
    }

    /// Cycle the sort of `column`: ascending, descending, then the original
    /// order. A different column starts at ascending. Ignored without header
    /// evidence or for a column that does not exist.
    pub fn toggle_sort(&mut self, table: &Table, column: usize) {
        if !self.has_columns() || column >= self.columns {
            return;
        }
        self.sort = match self.sort {
            Some(Sort {
                column: current,
                direction: SortDirection::Ascending,
            }) if current == column => Some(Sort {
                column,
                direction: SortDirection::Descending,
            }),
            Some(Sort {
                column: current, ..
            }) if current == column => None,
            _ => Some(Sort {
                column,
                direction: SortDirection::Ascending,
            }),
        };
        self.rebuild(table);
    }
    pub fn toggle_sort_at_cursor(&mut self, table: &Table) {
        self.toggle_sort(table, self.column);
    }

    /// Back to the printed order with no filter and no marks. The cursor stays
    /// on its row.
    pub fn reset(&mut self, table: &Table) {
        self.sort = None;
        self.terms.clear();
        self.filter.clear();
        self.invert = false;
        self.clear_marks();
        self.rebuild(table);
    }

    fn rebuild(&mut self, table: &Table) {
        let focus = self.cursor_row();
        let mut rows: Vec<usize> = if self.terms.is_empty() {
            self.data.clone()
        } else {
            self.data
                .iter()
                .copied()
                .filter(|row| self.matches(*row) != self.invert)
                .collect()
        };
        if let Some(sort) = self.sort {
            self.sort_rows(table, sort, &mut rows);
        }
        self.shown = rows;
        // Marks only ever cover shown rows.
        if self.marks > 0 {
            let mut visible = vec![false; self.marked.len()];
            for row in &self.shown {
                if let Some(slot) = visible.get_mut(*row) {
                    *slot = true;
                }
            }
            for (slot, keep) in self.marked.iter_mut().zip(&visible) {
                *slot &= *keep;
            }
            self.marks = self.marked.iter().filter(|slot| **slot).count();
        }
        self.cursor = focus
            .and_then(|row| self.shown.iter().position(|shown| *shown == row))
            .unwrap_or(self.cursor)
            .min(self.shown.len().saturating_sub(1));
    }

    fn matches(&self, row: usize) -> bool {
        self.folded.get(row).is_some_and(|text| {
            self.terms.iter().all(|term| text.contains(term.as_str()))
        })
    }

    fn sort_rows(&self, table: &Table, sort: Sort, rows: &mut [usize]) {
        let kind = self.column_kind(table, sort.column);
        let mut keyed: Vec<(Key<'_>, usize)> = rows
            .iter()
            .map(|row| (Key::of(kind, table.cell_text(*row, sort.column)), *row))
            .collect();
        // `sort_by` is stable, so equal keys keep their printed order in both
        // directions: descending reverses the comparison, never the list.
        keyed.sort_by(|(a, _), (b, _)| match (a, b) {
            (Key::Missing, Key::Missing) => Ordering::Equal,
            (Key::Missing, _) => Ordering::Greater,
            (_, Key::Missing) => Ordering::Less,
            _ => {
                let order = a.compare(b);
                match sort.direction {
                    SortDirection::Ascending => order,
                    SortDirection::Descending => order.reverse(),
                }
            }
        });
        for (slot, (_, row)) in rows.iter_mut().zip(keyed) {
            *slot = row;
        }
    }

    /// How `column` compares, decided from every data row's value so the
    /// choice does not change as a filter hides rows.
    pub fn column_kind(&self, table: &Table, column: usize) -> ColumnKind {
        const ORDER: [ColumnKind; 5] = [
            ColumnKind::Number,
            ColumnKind::Size,
            ColumnKind::Percent,
            ColumnKind::Duration,
            ColumnKind::Ratio,
        ];
        let mut candidates = [true; 5];
        let mut values = 0usize;
        for row in &self.data {
            let text = table.cell_text(*row, column);
            if is_missing(text) {
                continue;
            }
            values += 1;
            for (candidate, kind) in candidates.iter_mut().zip(ORDER) {
                *candidate = *candidate && parse(kind, text).is_some();
            }
        }
        if values == 0 {
            return ColumnKind::Text;
        }
        ORDER
            .into_iter()
            .zip(candidates)
            .find_map(|(kind, ok)| ok.then_some(kind))
            .unwrap_or(ColumnKind::Text)
    }

    /// The header text of `column`, or `column N` when it is blank.
    pub fn column_label(&self, table: &Table, column: usize) -> String {
        let label = self
            .header
            .map_or("", |header| table.cell_text(header, column));
        if label.is_empty() {
            format!("column {}", column + 1)
        } else {
            label.to_owned()
        }
    }

    /// The header names and the cells of the row under the cursor, as printed,
    /// for a Quick Action that applies to the rows of this table. `None`
    /// without header evidence (its column names would be guesses) or when no
    /// row is shown.
    pub fn row_context(&self, table: &Table) -> Option<RowContext> {
        let header = self.header?;
        let row = self.cursor_row()?;
        let cells = |source: usize| {
            (0..self.columns)
                .map(|column| table.cell_text(source, column).trim().to_owned())
                .collect::<Vec<_>>()
        };
        Some(RowContext {
            header: cells(header),
            cells: cells(row),
        })
    }

    /// The exact text of the cell under the cursor.
    pub fn cell<'a>(&self, table: &'a Table) -> Option<&'a str> {
        if !self.has_columns() {
            return None;
        }
        Some(table.cell_text(self.cursor_row()?, self.column))
    }

    /// The rows an action works on: the marked rows if any, otherwise the one
    /// under the cursor. Always in display order.
    pub fn target_rows(&self) -> Vec<usize> {
        if self.marks > 0 {
            self.shown
                .iter()
                .copied()
                .filter(|row| self.is_marked(*row))
                .collect()
        } else {
            self.cursor_row().into_iter().collect()
        }
    }

    /// The source text of the target rows, one per line, exactly as printed.
    pub fn rows_text(&self, table: &Table) -> Option<String> {
        let rows = self.target_rows();
        if rows.is_empty() {
            return None;
        }
        Some(
            rows.iter()
                .filter_map(|row| table.source.get(*row).map(String::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    /// The cursor column's cells of the target rows, one per line. With no
    /// marks that is every shown row.
    pub fn column_text(&self, table: &Table) -> Option<String> {
        if !self.has_columns() {
            return None;
        }
        let rows: Vec<usize> = if self.marks > 0 {
            self.target_rows()
        } else {
            self.shown.clone()
        };
        if rows.is_empty() {
            return None;
        }
        Some(
            rows.iter()
                .map(|row| table.cell_text(*row, self.column))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    /// Text to put at the prompt: the cursor cell, or that column's cell of
    /// every marked row, separated by single spaces. Empty cells are skipped.
    /// Never ends with a newline: inserting is not running.
    pub fn insert_text(&self, table: &Table) -> Option<String> {
        if !self.has_columns() {
            return None;
        }
        let text = self
            .target_rows()
            .iter()
            .map(|row| table.cell_text(*row, self.column))
            .filter(|cell| !cell.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!text.is_empty()).then_some(text)
    }

    /// The table in `format`, covering what [`Explorer::scope`] says: the
    /// printed table, the shown rows, or the marked rows.
    pub fn export(
        &self,
        table: &Table,
        format: ExportFormat,
    ) -> Result<String, ExportError> {
        match self.scope() {
            CopyScope::All => table.export(format),
            CopyScope::Shown => table.export_rows(format, &self.shown),
            CopyScope::Marked => table.export_rows(format, &self.target_rows()),
        }
    }

    /// A one-line state summary. `long` spells the sort direction out.
    pub fn status(&self, table: &Table, long: bool) -> String {
        let mut parts = vec![if long {
            format!("{} of {} rows", self.shown.len(), self.data.len())
        } else {
            format!("{}/{}", self.shown.len(), self.data.len())
        }];
        if let Some(sort) = self.sort {
            let direction = match (sort.direction, long) {
                (SortDirection::Ascending, true) => "ascending",
                (SortDirection::Descending, true) => "descending",
                (SortDirection::Ascending, false) => "asc",
                (SortDirection::Descending, false) => "desc",
            };
            parts.push(format!(
                "sorted by {} ({direction})",
                self.column_label(table, sort.column)
            ));
        }
        if !self.terms.is_empty() {
            parts.push(format!("filter: {}", self.filter.trim()));
        }
        if self.marks > 0 {
            parts.push(format!("{} marked", self.marks));
        }
        parts.join(" · ")
    }

    /// What a screen reader should hear for the current position.
    pub fn describe(&self, table: &Table) -> String {
        let mut text = match self.cursor_row() {
            Some(_) => format!("Row {} of {}.", self.cursor + 1, self.shown.len()),
            None => "No rows match.".to_owned(),
        };
        if let Some(cell) = self.cell(table) {
            let label = self.column_label(table, self.column);
            let cell = if cell.is_empty() { "empty" } else { cell };
            text.push_str(&format!(" {label}: {cell}."));
        }
        if let Some(sort) = self.sort {
            let direction = match sort.direction {
                SortDirection::Ascending => "ascending",
                SortDirection::Descending => "descending",
            };
            text.push_str(&format!(
                " Sorted by {} {direction}.",
                self.column_label(table, sort.column)
            ));
        }
        if !self.terms.is_empty() {
            text.push_str(&format!(" Filter {}.", self.filter.trim()));
        }
        if self.marks > 0 {
            text.push_str(&format!(" {} marked.", self.marks));
        }
        if self.cursor_row().is_some_and(|row| self.is_marked(row)) {
            text.push_str(" This row is marked.");
        }
        text
    }
}

fn truncate(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("")
}

/// One cell's sort key. Borrowed from the table for the length of one sort.
#[derive(Clone, Copy, Debug)]
enum Key<'a> {
    Missing,
    Number(f64),
    Text(&'a str),
}

impl<'a> Key<'a> {
    fn of(kind: ColumnKind, text: &'a str) -> Self {
        if is_missing(text) {
            return Self::Missing;
        }
        match kind {
            ColumnKind::Text => Self::Text(text),
            kind => parse(kind, text).map_or(Self::Text(text), Self::Number),
        }
    }

    /// Both keys are present. A number never meets text within one column,
    /// because a column is classified as a whole.
    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => natural_cmp(a, b),
            (Self::Number(_), _) => Ordering::Less,
            (_, Self::Number(_)) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    }
}

/// Values that mean "nothing here" and sort after every real value. Quick
/// Actions owns the list, so a row action and a sort agree on what is empty.
fn is_missing(text: &str) -> bool {
    automexia_command_productivity::actions::is_unset_cell(text)
}

fn parse(kind: ColumnKind, text: &str) -> Option<f64> {
    match kind {
        ColumnKind::Text => None,
        ColumnKind::Number => parse_number(text),
        ColumnKind::Size => parse_size(text),
        ColumnKind::Percent => parse_percent(text),
        ColumnKind::Duration => parse_duration(text),
        ColumnKind::Ratio => parse_ratio(text),
    }
}

/// `[+-]digits[.digits]` from the start of `text`: the value and what is left.
/// No exponent, `inf`, `nan`, hex or digit grouping.
fn scan_number(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits = |from: usize| {
        bytes
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let whole = digits(end);
    if whole == 0 {
        return None;
    }
    end += whole;
    if bytes.get(end) == Some(&b'.') {
        let fraction = digits(end + 1);
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    let value: f64 = text.get(..end)?.parse().ok()?;
    value.is_finite().then_some((value, text.get(end..)?))
}

fn parse_number(text: &str) -> Option<f64> {
    scan_number(text).and_then(|(value, rest)| rest.is_empty().then_some(value))
}

fn parse_percent(text: &str) -> Option<f64> {
    scan_number(text).and_then(|(value, rest)| (rest == "%").then_some(value))
}

/// Bytes. A bare number is bytes; `K`, `M`... and `Ki`, `KiB` are powers of
/// 1024; `kB`, `KB`, `MB`... are powers of 1000, as `docker` prints them.
fn parse_size(text: &str) -> Option<f64> {
    let (value, rest) = scan_number(text)?;
    let unit = rest.strip_prefix(' ').unwrap_or(rest);
    let power = |letter: &str| -> Option<i32> {
        match letter {
            "K" | "k" => Some(1),
            "M" => Some(2),
            "G" => Some(3),
            "T" => Some(4),
            "P" => Some(5),
            "E" => Some(6),
            _ => None,
        }
    };
    let factor = if matches!(unit, "" | "B") {
        1.0
    } else if let Some(letter) =
        unit.strip_suffix("iB").or_else(|| unit.strip_suffix('i'))
    {
        1024f64.powi(power(letter)?)
    } else if let Some(letter) = unit.strip_suffix('B') {
        1000f64.powi(power(letter)?)
    } else {
        1024f64.powi(power(unit)?)
    };
    let bytes = value * factor;
    (value >= 0.0 && bytes.is_finite()).then_some(bytes)
}

/// Seconds, from `3d4h`, `1h30m`, `250ms`, `1.5s` or a clock such as
/// `00:01:30`, `1:30` or `2-03:04:05`.
fn parse_duration(text: &str) -> Option<f64> {
    parse_clock(text).or_else(|| parse_units(text))
}

fn parse_units(text: &str) -> Option<f64> {
    let mut rest = text;
    let mut total = 0.0;
    let mut parts = 0usize;
    while !rest.is_empty() {
        if !rest.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let (value, after) = scan_number(rest)?;
        let letters = after
            .bytes()
            .take_while(|byte| byte.is_ascii_alphabetic())
            .count();
        let (unit, next) = after.split_at_checked(letters)?;
        let seconds = match unit {
            "ns" => 1e-9,
            "us" => 1e-6,
            "ms" => 1e-3,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            "d" => 86_400.0,
            "w" => 604_800.0,
            "y" => 31_536_000.0,
            _ => return None,
        };
        total += value * seconds;
        rest = next;
        parts += 1;
    }
    (parts > 0 && total.is_finite()).then_some(total)
}

fn parse_clock(text: &str) -> Option<f64> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (f64::from(days.parse::<u32>().ok()?), clock),
        None => (0.0, text),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut seconds = 0.0;
    for (index, part) in parts.iter().enumerate() {
        if !part.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let value = if index + 1 == parts.len() {
            parse_number(part)?
        } else {
            f64::from(part.parse::<u32>().ok()?)
        };
        seconds = seconds * 60.0 + value;
    }
    Some(days * 86_400.0 + seconds)
}

/// `ready/total` with a positive total, as a fraction.
fn parse_ratio(text: &str) -> Option<f64> {
    let (ready, total) = text.split_once('/')?;
    let (ready, total) = (ready.parse::<u32>().ok()?, total.parse::<u32>().ok()?);
    (total > 0).then(|| f64::from(ready) / f64::from(total))
}

/// Case-insensitive text order in which a run of digits compares by value
/// (`node-2` before `node-10`). Text that is equal under that rule falls back
/// to its raw bytes so the order is total.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (full_a, full_b) = (a, b);
    let (mut a, mut b) = (a, b);
    loop {
        match (a.chars().next(), b.chars().next()) {
            (None, None) => return full_a.cmp(full_b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (digits_a, rest_a) = split_digits(a);
                let (digits_b, rest_b) = split_digits(b);
                let (value_a, value_b) = (
                    digits_a.trim_start_matches('0'),
                    digits_b.trim_start_matches('0'),
                );
                let order = value_a
                    .len()
                    .cmp(&value_b.len())
                    .then_with(|| value_a.cmp(value_b));
                if order != Ordering::Equal {
                    return order;
                }
                (a, b) = (rest_a, rest_b);
            }
            (Some(x), Some(y)) => {
                let order = fold(x).cmp(&fold(y));
                if order != Ordering::Equal {
                    return order;
                }
                a = a.get(x.len_utf8()..).unwrap_or("");
                b = b.get(y.len_utf8()..).unwrap_or("");
            }
        }
    }
}

fn split_digits(text: &str) -> (&str, &str) {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    text.split_at_checked(digits).unwrap_or((text, ""))
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_by_shape() {
        assert_eq!(parse_number("12"), Some(12.0));
        assert_eq!(parse_number("-3.5"), Some(-3.5));
        for text in ["", "1.", ".5", "1e3", "inf", "nan", "0x10", "1,000", "1 2"] {
            assert_eq!(parse_number(text), None, "{text}");
        }
        assert_eq!(parse_size("4.0K"), Some(4096.0));
        assert_eq!(parse_size("1.5 GB"), Some(1.5e9));
        assert_eq!(parse_size("128Mi"), Some(128.0 * 1024.0 * 1024.0));
        assert_eq!(parse_size("0B"), Some(0.0));
        assert_eq!(parse_size("17"), Some(17.0));
        assert_eq!(parse_size("5X"), None);
        assert_eq!(parse_percent("12.5%"), Some(12.5));
        assert_eq!(parse_percent("12"), None);
        assert_eq!(parse_duration("3d4h"), Some(3.0 * 86_400.0 + 4.0 * 3600.0));
        assert_eq!(parse_duration("250ms"), Some(0.25));
        assert_eq!(parse_duration("00:01:30"), Some(90.0));
        assert_eq!(
            parse_duration("2-03:04:05"),
            Some(2.0 * 86_400.0 + 11_045.0)
        );
        assert_eq!(parse_duration("1:30"), Some(90.0));
        for text in ["5", "5x", "h", "aa:bb:cc", "10.0.0.1:80", "-5s", "1-2"] {
            assert_eq!(parse_duration(text), None, "{text}");
        }
        assert_eq!(parse_ratio("1/2"), Some(0.5));
        assert_eq!(parse_ratio("1/0"), None);
        assert_eq!(parse_ratio("2026/12/11"), None);
    }

    #[test]
    fn natural_order_compares_digit_runs_by_value_and_ignores_case() {
        let mut names = ["node-10", "Node-2", "node-1", "node-02", "alpha"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["alpha", "node-1", "Node-2", "node-02", "node-10"]);
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "A"), "a".cmp("A"));
    }

    #[test]
    fn filters_are_cut_at_a_character_boundary() {
        let text = "é".repeat(MAX_FILTER_BYTES);
        let cut = truncate(&text, MAX_FILTER_BYTES);
        assert_eq!(cut.len(), MAX_FILTER_BYTES);
        let odd = truncate(&text, MAX_FILTER_BYTES - 1);
        assert_eq!(odd.len(), MAX_FILTER_BYTES - 2);
        assert_eq!(truncate("é", 1), "");
    }
}
