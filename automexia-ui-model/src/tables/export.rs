//! Explicit, bounded exports of a recognized table's cells.
//!
//! An export is a derived copy. Every value is the exact terminal text of its
//! cell with only the shared column padding trimmed (the ranges recorded at
//! detection). Nothing is inferred: values are never typed, reformatted,
//! reordered or sanitized beyond what the target syntax needs to keep that text
//! intact. The source rows stay the authority, and the plain-text copy remains
//! the default everywhere.
//!
//! Column formats need a header, because a header is what establishes that
//! the detected columns are real. Output without header evidence can still be
//! copied as plain text. Rule rows (`----`, `|---|`, box borders) are layout,
//! not data, and never appear in an export.

use super::{HeaderConfidence, Table, TableRowKind};

/// Ceiling for one export. The viewer holds at most 1 MiB of source, so an
/// ordinary table expands well inside this; a table of many sparse rows can
/// repeat every JSON key past it, and then that format is simply not offered.
/// The check is the guarantee, not an expectation.
pub const MAX_EXPORT_BYTES: usize = 4 * 1024 * 1024;

/// How a table's text is placed on the clipboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFormat {
    /// The terminal's own rows, one per line. The default.
    #[default]
    Plain,
    /// One row per line, cells separated by a tab.
    Tsv,
    /// RFC 4180 fields, `\n` line ends and no trailing newline.
    Csv,
    /// A GitHub-flavored pipe table; source-right-aligned columns stay right
    /// aligned. Characters Markdown would interpret are backslash-escaped.
    Markdown,
    /// An array with one object per row, keyed by the header text. Every value
    /// is a string, exactly as printed.
    Json,
}

impl ExportFormat {
    pub const ALL: [Self; 5] = [
        Self::Plain,
        Self::Tsv,
        Self::Csv,
        Self::Markdown,
        Self::Json,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain text",
            Self::Tsv => "TSV",
            Self::Csv => "CSV",
            Self::Markdown => "Markdown",
            Self::Json => "JSON",
        }
    }

    /// The next format in `ALL`, wrapping around.
    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    /// The previous format in `ALL`, wrapping around.
    pub fn previous(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|format| *format == self)
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    /// Column formats need header evidence; the output can only be copied as
    /// plain text.
    NeedsHeader,
    /// The result would exceed [`MAX_EXPORT_BYTES`].
    Capacity,
}

/// Appends with the ceiling enforced on every write, so an export can never
/// grow past it even transiently.
struct Out {
    text: String,
    limit: usize,
}

impl Out {
    fn push(&mut self, text: &str) -> Result<(), ExportError> {
        if self.text.len().saturating_add(text.len()) > self.limit {
            return Err(ExportError::Capacity);
        }
        self.text.push_str(text);
        Ok(())
    }

    fn push_char(&mut self, c: char) -> Result<(), ExportError> {
        let mut buffer = [0; 4];
        self.push(c.encode_utf8(&mut buffer))
    }
}

impl Table {
    /// Whether `format` can represent this table. `Plain` always can.
    pub fn supports_export(&self, format: ExportFormat) -> bool {
        format == ExportFormat::Plain || self.header != HeaderConfidence::None
    }

    /// The table's cells in `format`. Plain text is the source rows joined by
    /// newlines, identical to what a selection copy produces without borders.
    pub fn export(&self, format: ExportFormat) -> Result<String, ExportError> {
        self.export_bounded(format, MAX_EXPORT_BYTES)
    }

    pub(crate) fn export_bounded(
        &self,
        format: ExportFormat,
        limit: usize,
    ) -> Result<String, ExportError> {
        let mut out = Out {
            text: String::new(),
            limit,
        };
        match format {
            ExportFormat::Plain => self.write_plain(&mut out)?,
            ExportFormat::Tsv => {
                let (header, data) = self.records()?;
                self.write_delimited(&mut out, header, &data, '\t')?;
            }
            ExportFormat::Csv => {
                let (header, data) = self.records()?;
                self.write_delimited(&mut out, header, &data, ',')?;
            }
            ExportFormat::Markdown => {
                let (header, data) = self.records()?;
                self.write_markdown(&mut out, header, &data)?;
            }
            ExportFormat::Json => {
                let (header, data) = self.records()?;
                self.write_json(&mut out, header, &data)?;
            }
        }
        Ok(out.text)
    }

    /// Like [`Table::export`], but only for `rows`, in the order given: the
    /// header (when there is header evidence) followed by those data rows.
    /// This is how a sorted, filtered or marked view is copied. Indices that
    /// are not data rows of this table (rule rows, the header, out of range)
    /// are ignored, so a stale selection can never export layout or panic.
    pub fn export_rows(
        &self,
        format: ExportFormat,
        rows: &[usize],
    ) -> Result<String, ExportError> {
        self.export_rows_bounded(format, rows, MAX_EXPORT_BYTES)
    }

    pub(crate) fn export_rows_bounded(
        &self,
        format: ExportFormat,
        rows: &[usize],
        limit: usize,
    ) -> Result<String, ExportError> {
        let data: Vec<usize> = rows
            .iter()
            .copied()
            .filter(|row| self.kinds.get(*row) == Some(&TableRowKind::Data))
            .collect();
        let mut out = Out {
            text: String::new(),
            limit,
        };
        match format {
            ExportFormat::Plain => {
                let header = self.records().ok().map(|(header, _)| header);
                for (line, row) in header.iter().chain(&data).enumerate() {
                    if line > 0 {
                        out.push("\n")?;
                    }
                    out.push(self.source.get(*row).map_or("", String::as_str))?;
                }
            }
            ExportFormat::Tsv => {
                let (header, _) = self.records()?;
                self.write_delimited(&mut out, header, &data, '\t')?;
            }
            ExportFormat::Csv => {
                let (header, _) = self.records()?;
                self.write_delimited(&mut out, header, &data, ',')?;
            }
            ExportFormat::Markdown => {
                let (header, _) = self.records()?;
                self.write_markdown(&mut out, header, &data)?;
            }
            ExportFormat::Json => {
                let (header, _) = self.records()?;
                self.write_json(&mut out, header, &data)?;
            }
        }
        Ok(out.text)
    }

    fn write_plain(&self, out: &mut Out) -> Result<(), ExportError> {
        for (index, row) in self.source.iter().enumerate() {
            if index > 0 {
                out.push("\n")?;
            }
            out.push(row)?;
        }
        Ok(())
    }

    /// The header row and the data rows, in source order, without rule rows.
    /// With header evidence the first non-rule row is the header.
    pub(super) fn records(&self) -> Result<(usize, Vec<usize>), ExportError> {
        if self.header == HeaderConfidence::None {
            return Err(ExportError::NeedsHeader);
        }
        let mut rows = self
            .kinds
            .iter()
            .enumerate()
            .filter(|(_, kind)| **kind != TableRowKind::Rule)
            .map(|(row, kind)| (row, *kind));
        match rows.next() {
            Some((header, TableRowKind::Header)) => {
                Ok((header, rows.map(|(row, _)| row).collect()))
            }
            _ => Err(ExportError::NeedsHeader),
        }
    }

    /// The exact terminal text of one cell, trimmed of shared padding only.
    pub(super) fn cell_text(&self, row: usize, column: usize) -> &str {
        self.cells
            .get(row)
            .and_then(|cells| cells.get(column))
            .and_then(|cell| self.source.get(row)?.get(cell.bytes.clone()))
            .unwrap_or("")
    }

    fn write_delimited(
        &self,
        out: &mut Out,
        header: usize,
        data: &[usize],
        delimiter: char,
    ) -> Result<(), ExportError> {
        let columns = self.starts.len();
        for (line, row) in std::iter::once(&header).chain(data).enumerate() {
            if line > 0 {
                out.push("\n")?;
            }
            for column in 0..columns {
                if column > 0 {
                    out.push_char(delimiter)?;
                }
                let text = self.cell_text(*row, column);
                if delimiter == ',' {
                    write_csv_field(out, text, columns == 1)?;
                } else {
                    out.push(text)?;
                }
            }
        }
        Ok(())
    }

    fn write_markdown(
        &self,
        out: &mut Out,
        header: usize,
        data: &[usize],
    ) -> Result<(), ExportError> {
        let columns = self.starts.len();
        let right = self.right_aligned_columns();
        for (line, row) in std::iter::once(&header).chain(data).enumerate() {
            if line > 0 {
                out.push("\n")?;
            }
            out.push("|")?;
            for column in 0..columns {
                out.push(" ")?;
                write_markdown_text(out, self.cell_text(*row, column))?;
                out.push(" |")?;
            }
            if line == 0 {
                out.push("\n|")?;
                for column in 0..columns {
                    out.push(if right.get(column).copied().unwrap_or(false) {
                        " ---: |"
                    } else {
                        " --- |"
                    })?;
                }
            }
        }
        Ok(())
    }

    fn write_json(
        &self,
        out: &mut Out,
        header: usize,
        data: &[usize],
    ) -> Result<(), ExportError> {
        let keys = self.json_keys(header);
        if data.is_empty() {
            return out.push("[]");
        }
        out.push("[")?;
        for (line, row) in data.iter().enumerate() {
            out.push(if line == 0 { "\n  {" } else { ",\n  {" })?;
            for (column, key) in keys.iter().enumerate() {
                if column > 0 {
                    out.push(", ")?;
                }
                write_json_string(out, key)?;
                out.push(": ")?;
                write_json_string(out, self.cell_text(*row, column))?;
            }
            out.push("}")?;
        }
        out.push("\n]")
    }

    /// Header text, made unique and never empty, so no column's values are lost
    /// when a header cell is blank. Real header text always keeps its own name;
    /// a blank cell takes the first free positional key, such as `column 1`.
    fn json_keys(&self, header: usize) -> Vec<String> {
        let columns = self.starts.len();
        let mut keys: Vec<Option<String>> = vec![None; columns];
        let unique = |keys: &[Option<String>], base: &str| {
            let mut key = base.to_owned();
            let mut suffix = 2usize;
            while keys.iter().flatten().any(|taken| *taken == key) {
                key = format!("{base} ({suffix})");
                suffix += 1;
            }
            key
        };
        for column in 0..columns {
            let text = self.cell_text(header, column);
            if !text.is_empty() {
                keys[column] = Some(unique(&keys, text));
            }
        }
        for column in 0..columns {
            if keys[column].is_none() {
                keys[column] = Some(unique(&keys, &format!("column {}", column + 1)));
            }
        }
        keys.into_iter().flatten().collect()
    }
}

/// RFC 4180: quote a field that holds a delimiter, a quote or a line break, and
/// double its quotes. A single-column empty field is quoted so the row is not
/// mistaken for a blank line.
fn write_csv_field(
    out: &mut Out,
    text: &str,
    single_column: bool,
) -> Result<(), ExportError> {
    if text.is_empty() {
        return if single_column {
            out.push("\"\"")
        } else {
            Ok(())
        };
    }
    if !text.contains([',', '"', '\n', '\r']) {
        return out.push(text);
    }
    out.push_char('"')?;
    for c in text.chars() {
        if c == '"' {
            out.push_char('"')?;
        }
        out.push_char(c)?;
    }
    out.push_char('"')
}

/// Escape what a pipe table or inline Markdown would otherwise interpret, so
/// the rendered cell shows the terminal's text (`<none>` must not vanish as an
/// HTML tag, and a `|` must not start a column).
fn write_markdown_text(out: &mut Out, text: &str) -> Result<(), ExportError> {
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '|' | '~') {
            out.push_char('\\')?;
        }
        out.push_char(c)?;
    }
    Ok(())
}

fn write_json_string(out: &mut Out, text: &str) -> Result<(), ExportError> {
    out.push_char('"')?;
    for c in text.chars() {
        match c {
            '"' => out.push("\\\"")?,
            '\\' => out.push("\\\\")?,
            c if (c as u32) < 0x20 => out.push(&format!("\\u{:04x}", c as u32))?,
            c => out.push_char(c)?,
        }
    }
    out.push_char('"')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(text: &str) -> usize {
        text.chars().count()
    }

    fn headed() -> Table {
        Table::detect(
            vec![
                "NAME     READY   STATUS".to_owned(),
                "api      1/1     Running".to_owned(),
                "batch    0/1     Completed".to_owned(),
            ],
            width,
        )
        .unwrap()
    }

    #[test]
    fn every_write_is_bounded_by_the_limit() {
        let table = headed();
        let full = table.export(ExportFormat::Json).unwrap();
        assert_eq!(
            table
                .export_bounded(ExportFormat::Json, full.len())
                .unwrap(),
            full
        );
        for limit in [0, 1, 7, full.len() - 1] {
            assert_eq!(
                table.export_bounded(ExportFormat::Json, limit),
                Err(ExportError::Capacity),
                "limit {limit}"
            );
        }
        for format in ExportFormat::ALL {
            let all = table.export(format).unwrap();
            assert_eq!(
                table.export_bounded(format, all.len().saturating_sub(1)),
                Err(ExportError::Capacity),
                "{format:?}"
            );
        }
    }

    #[test]
    fn the_format_cycle_visits_every_format_and_returns() {
        let mut format = ExportFormat::default();
        let mut seen = Vec::new();
        for _ in 0..ExportFormat::ALL.len() {
            seen.push(format);
            format = format.next();
        }
        assert_eq!(format, ExportFormat::Plain);
        assert_eq!(seen, ExportFormat::ALL);
        for format in ExportFormat::ALL {
            assert_eq!(format.next().previous(), format);
            assert_eq!(format.previous().next(), format);
        }
    }
}
