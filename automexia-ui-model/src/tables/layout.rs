//! Content-aware inline table layout. Source strings are never rewritten:
//! every fragment addresses the original logical row, and the only generated
//! ink is a one-cell ellipsis that has no source byte and is never copied.
//!
//! The classic [`Table::wrap`] splits an over-long identifier between graphemes
//! and lets one value grow a row to many lines. This layout instead keeps a
//! token whole, caps a cell at a few lines, shrinks the least important columns
//! first and marks clipped values with an ellipsis. It is a pure function of
//! the detected table and the pane width, so it is bounded by the same row,
//! cell and fragment ceilings as the classic layout.

use super::{
    SourceCell, Table, TableRowKind, WrapError, WrappedCell, WrappedColumn,
    WrappedFragment, WrappedRow, WrappedTable, MAX_TABLE_CELLS,
    MAX_WRAPPED_TABLE_FRAGMENTS, MAX_WRAPPED_TABLE_LINES,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Generated overflow marker. One terminal cell wide in every supported font
/// metric; it is presentation only and never part of a selection or copy.
pub const ELLIPSIS: &str = "\u{2026}";
/// Ceiling for lines in one cell; keeps per-cell flow state on the stack.
pub const MAX_CELL_LINES: usize = 8;
/// Product default: rows stay compact and even instead of growing unbounded.
const DEFAULT_MAX_CELL_LINES: usize = 2;
/// Narrowest column that is still worth clipping; below this the table falls
/// back to the classic grapheme wrap rather than showing unreadable stubs.
const MIN_CLIPPED_WIDTH: usize = 6;
/// Width every long column keeps before any more important column wraps more
/// or is clipped; narrower clipping is the last resort.
const READABLE_CLIPPED_WIDTH: usize = 16;
/// Headers up to this width stay on one line while another column absorbs
/// the shortage.
const MAX_HEADER_FLOOR: usize = 12;
/// Longest value considered for typographic roles; anything longer is Plain.
const MAX_CLASSIFIED_BYTES: usize = 256;

/// How values that do not fit their column are presented.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverflowPolicy {
    /// Wrap at spaces, keep tokens whole, cap lines per cell and end clipped
    /// values with an ellipsis. Falls back to `Wrap` when a pane is too narrow.
    #[default]
    Smart,
    /// Classic layout: wrap at spaces and between graphemes, never clip.
    Wrap,
    /// One line per cell; clipped values end with an ellipsis.
    Truncate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutOptions {
    pub overflow: OverflowPolicy,
    /// Presentation lines one cell may use before it is clipped (1..=8). The
    /// `Wrap` policy ignores it, and `Truncate` always uses one line.
    pub max_cell_lines: usize,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            overflow: OverflowPolicy::Smart,
            max_cell_lines: DEFAULT_MAX_CELL_LINES,
        }
    }
}

impl LayoutOptions {
    /// The layout used before smart overflow existed.
    pub const CLASSIC: Self = Self {
        overflow: OverflowPolicy::Wrap,
        max_cell_lines: DEFAULT_MAX_CELL_LINES,
    };

    fn lines(self) -> usize {
        match self.overflow {
            OverflowPolicy::Truncate => 1,
            _ => self.max_cell_lines.clamp(1, MAX_CELL_LINES),
        }
    }
}

/// Which columns give up width first when a pane is narrower than the table.
/// Derived from the values themselves, never from a command or header name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColumnPriority {
    /// Long free text, paths, image names and lists: shrink first.
    Low,
    Normal,
    /// Short identifiers, counts, sizes, ages and right-aligned values.
    High,
}

/// Presentation-only shape of a value. It selects typography, never meaning:
/// resource health is not inferred here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellRole {
    #[default]
    Plain,
    /// Hexadecimal digest or UUID.
    Id,
    /// Count, size, percentage or ratio.
    Number,
    /// Relative age, duration, clock time or timestamp.
    Time,
    /// Port mapping, address or URL.
    Network,
}

/// Classify one table value by shape. Pure, allocation-free and bounded.
pub fn classify_cell(text: &str) -> CellRole {
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_CLASSIFIED_BYTES {
        return CellRole::Plain;
    }
    if is_identifier(text) {
        CellRole::Id
    } else if is_time(text) {
        CellRole::Time
    } else if is_network(text) {
        CellRole::Network
    } else if is_number(text) {
        CellRole::Number
    } else {
        CellRole::Plain
    }
}

fn is_identifier(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() == 36 {
        let groups = [8usize, 4, 4, 4, 12];
        let mut offset = 0;
        let mut uuid = true;
        for (index, group) in groups.iter().enumerate() {
            let end = offset + group;
            uuid &= bytes[offset..end].iter().all(u8::is_ascii_hexdigit);
            offset = end;
            if index < 4 {
                uuid &= bytes.get(offset) == Some(&b'-');
                offset += 1;
            }
        }
        if uuid {
            return true;
        }
    }
    // A digest has both letters and digits; plain words and plain counts that
    // happen to use only hexadecimal characters are not identifiers.
    (7..=64).contains(&bytes.len())
        && bytes.iter().all(u8::is_ascii_hexdigit)
        && bytes.iter().any(u8::is_ascii_digit)
        && bytes.iter().any(|b| matches!(b, b'a'..=b'f' | b'A'..=b'F'))
}

fn is_number(text: &str) -> bool {
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    let digits =
        |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if let Some((numerator, denominator)) = text.split_once('/') {
        return digits(numerator) && digits(denominator);
    }
    let bytes = text.as_bytes();
    let mut end = 0;
    let mut digit_count = 0;
    let mut points = 0;
    while end < bytes.len() {
        match bytes[end] {
            b'0'..=b'9' => digit_count += 1,
            b'.' | b',' | b'_'
                if digit_count > 0
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) =>
            {
                // A version such as `1.2.3` is not one quantity.
                points += usize::from(bytes[end] == b'.');
                if points > 1 {
                    return false;
                }
            }
            _ => break,
        }
        end += 1;
    }
    if digit_count == 0 {
        return false;
    }
    let unit = text[end..].trim_start_matches(' ');
    unit.is_empty()
        || matches!(unit, "%" | "B" | "b" | "ms" | "us" | "\u{b5}s" | "ns")
        || {
            let mut chars = unit.chars();
            matches!(chars.next(), Some('K' | 'M' | 'G' | 'T' | 'P' | 'E' | 'k'))
                && matches!(chars.as_str(), "" | "B" | "b" | "i" | "iB" | "ib")
        }
}

fn is_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    // Relative age such as `2 weeks ago` or `Less than a second ago`. Anything
    // else that merely ends in "ago", such as a status with an age, is text.
    if let Some(head) = text.strip_suffix(" ago") {
        let mut words = head.split(' ').filter(|word| !word.is_empty()).peekable();
        while words
            .next_if(|word| {
                matches!(
                    word.to_ascii_lowercase().as_str(),
                    "about" | "over" | "almost" | "less" | "than"
                )
            })
            .is_some()
        {}
        let (Some(count), Some(unit), None) = (words.next(), words.next(), words.next())
        else {
            return false;
        };
        return bytes.len() <= 40
            && (all_digits(count) || matches!(count, "a" | "an"))
            && matches!(
                unit.trim_end_matches('s'),
                "second" | "minute" | "hour" | "day" | "week" | "month" | "year"
            );
    }
    // Compact durations: `5d3h`, `10m`, `1h30m`, `250ms`.
    let mut rest = text;
    let mut pairs = 0;
    while rest.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
        let number_end = rest
            .bytes()
            .position(|b| !b.is_ascii_digit() && b != b'.')
            .unwrap_or(rest.len());
        let tail = &rest[number_end..];
        let unit = ["ms", "us", "\u{b5}s", "ns", "s", "m", "h", "d", "w", "y"]
            .into_iter()
            .find(|unit| tail.starts_with(unit));
        let Some(unit) = unit else { break };
        rest = &tail[unit.len()..];
        pairs += 1;
    }
    if pairs > 0 && rest.is_empty() {
        return true;
    }
    // ISO date or clock time with optional zone: `2026-01-31`, `12:30:05Z`.
    let field = |part: &str, maximum: u32| {
        (1..=2).contains(&part.len())
            && part.bytes().all(|b| b.is_ascii_digit())
            && part.parse::<u32>().is_ok_and(|value| value <= maximum)
    };
    let clock = |value: &str| {
        let mut parts = value.splitn(3, ':');
        let (Some(hour), Some(minute)) = (parts.next(), parts.next()) else {
            return false;
        };
        let seconds = parts.next().is_none_or(|part| {
            part.split(|c: char| !c.is_ascii_digit())
                .next()
                .is_some_and(|head| field(head, 60))
        });
        field(hour, 23) && minute.get(..2).is_some_and(|m| field(m, 59)) && seconds
    };
    let date = text.get(..10).filter(|date| {
        let b = date.as_bytes();
        b[4] == b'-'
            && b[7] == b'-'
            && b[..4].iter().all(u8::is_ascii_digit)
            && b[5..7].iter().all(u8::is_ascii_digit)
            && b[8..].iter().all(u8::is_ascii_digit)
    });
    match date {
        Some(date) if text.len() == date.len() => true,
        Some(date) => text[date.len()..]
            .strip_prefix(['T', ' '])
            .is_some_and(clock),
        None => clock(text),
    }
}

fn is_network(text: &str) -> bool {
    let mut tokens = 0;
    for token in text.split([',', ' ']).filter(|token| !token.is_empty()) {
        tokens += 1;
        if tokens > 16 || !network_token(token) {
            return false;
        }
    }
    tokens > 0
}

fn all_digits(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
}

/// `80`, `8000-8010`, optionally with `/tcp`, `/udp` or `/sctp`.
fn port_spec(part: &str, protocol_required: bool) -> bool {
    let (number, protocol) = part.split_once('/').unwrap_or((part, ""));
    let range = number.split_once('-').map_or_else(
        || all_digits(number),
        |(low, high)| all_digits(low) && all_digits(high),
    );
    range
        && if protocol_required {
            matches!(protocol, "tcp" | "udp" | "sctp")
        } else {
            protocol.is_empty() || matches!(protocol, "tcp" | "udp" | "sctp")
        }
}

fn network_token(token: &str) -> bool {
    if let Some((scheme, rest)) = token.split_once("://") {
        return !rest.is_empty()
            && !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-');
    }
    if let Some((from, to)) = token.split_once("->") {
        return endpoint(from) && port_spec(to, false);
    }
    if token.contains('/') {
        return port_spec(token, true) || cidr(token);
    }
    endpoint(token) && (token.contains(':') || ipv4(token))
}

fn ipv4(value: &str) -> bool {
    let mut count = 0;
    for part in value.split('.') {
        count += 1;
        if part.is_empty() || part.len() > 3 || !all_digits(part) {
            return false;
        }
    }
    count == 4
}

fn cidr(value: &str) -> bool {
    value.split_once('/').is_some_and(|(address, prefix)| {
        (ipv4(address) || address.contains(':'))
            && all_digits(prefix)
            && prefix.len() <= 3
    })
}

fn ipv6_digits(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b == b':' || b == b'.' || b.is_ascii_hexdigit())
}

/// `host:port`, `[v6]:port`, `:::port`, bare IPv4 or port, or bare IPv6. A
/// single-label host such as `image:16` is not an endpoint; it is an image tag.
fn endpoint(value: &str) -> bool {
    if all_digits(value) {
        return true;
    }
    if let Some(inner) = value.strip_prefix('[') {
        return inner
            .split_once("]:")
            .is_some_and(|(address, port)| address.contains(':') && all_digits(port))
            || inner
                .strip_suffix(']')
                .is_some_and(|address| address.contains(':'));
    }
    if value.starts_with(':') {
        return ipv6_digits(value);
    }
    if let Some((host, port)) = value.rsplit_once(':') {
        if host.contains(':') {
            return ipv6_digits(host) && (port.is_empty() || ipv6_digits(port));
        }
        return all_digits(port)
            && (ipv4(host)
                || host == "localhost"
                || (host.contains('.')
                    && host.bytes().any(|b| b.is_ascii_alphabetic())
                    && host.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')
                    })));
    }
    ipv4(value)
}

/// One line of one cell: source byte range and source terminal-cell range.
#[derive(Clone, Copy, Default, Debug)]
struct FlowLine {
    bytes: (usize, usize),
    cells: (usize, usize),
}

impl FlowLine {
    fn width(self) -> usize {
        self.cells.1 - self.cells.0
    }
}

#[derive(Default)]
struct Flow {
    lines: [FlowLine; MAX_CELL_LINES],
    len: usize,
    truncated: bool,
}

/// Greedy word flow with whole tokens. A token wider than the column, or text
/// that needs more than `max_lines`, is clipped and `truncated` is set. The
/// result is monotone: a wider column never needs more lines or clips more.
fn flow_cell(
    source: &str,
    cell: &SourceCell,
    width: usize,
    max_lines: usize,
    cell_width: &impl Fn(&str) -> usize,
) -> Result<Flow, WrapError> {
    let max_lines = max_lines.clamp(1, MAX_CELL_LINES);
    let text = &source[cell.bytes.clone()];
    let mut flow = Flow::default();
    let mut line: Option<FlowLine> = None;
    let mut word: Option<FlowLine> = None;
    let mut column = cell.cells.start;
    let mut stopped = false;

    // Place a finished word. Returns after the first clip: later words are not
    // shown, which is what the trailing ellipsis announces.
    let place = |word: FlowLine,
                 line: &mut Option<FlowLine>,
                 flow: &mut Flow,
                 stopped: &mut bool| {
        if *stopped {
            return;
        }
        let Some(current) = line.as_mut() else {
            if word.width() > width {
                flow.truncated = true;
                *stopped = true;
            }
            *line = Some(word);
            return;
        };
        if word.width() > width {
            // The token cannot fit anywhere. Give it its own line when one is
            // left; otherwise the current line is the clipped last line.
            if flow.len + 1 < max_lines {
                flow.lines[flow.len] = *current;
                flow.len += 1;
                *line = Some(word);
            }
            flow.truncated = true;
            *stopped = true;
        } else if word.cells.1 - current.cells.0 <= width {
            current.bytes.1 = word.bytes.1;
            current.cells.1 = word.cells.1;
        } else if flow.len + 1 < max_lines {
            flow.lines[flow.len] = *current;
            flow.len += 1;
            *line = Some(word);
        } else {
            flow.truncated = true;
            *stopped = true;
        }
    };

    for (offset, grapheme) in text.grapheme_indices(true) {
        let byte = cell.bytes.start + offset;
        let glyph = cell_width(grapheme);
        let end = column
            .checked_add(glyph)
            .filter(|end| *end <= cell.cells.end)
            .ok_or(WrapError::Capacity)?;
        if grapheme == " " {
            if let Some(finished) = word.take() {
                place(finished, &mut line, &mut flow, &mut stopped);
            }
        } else {
            let open = word.get_or_insert(FlowLine {
                bytes: (byte, byte),
                cells: (column, column),
            });
            open.bytes.1 = byte + grapheme.len();
            open.cells.1 = end;
        }
        column = end;
    }
    if column != cell.cells.end {
        return Err(WrapError::Capacity);
    }
    if let Some(finished) = word.take() {
        place(finished, &mut line, &mut flow, &mut stopped);
    }
    if let Some(last) = line {
        flow.lines[flow.len] = last;
        flow.len += 1;
    }
    if flow.truncated && flow.len > 0 {
        let last = flow.len - 1;
        flow.lines[last] = clip_for_ellipsis(source, flow.lines[last], width, cell_width);
    }
    Ok(flow)
}

/// Shorten a line so a following ellipsis fits: keep whole words when any fit,
/// otherwise cut the first token between complete graphemes.
fn clip_for_ellipsis(
    source: &str,
    line: FlowLine,
    width: usize,
    cell_width: &impl Fn(&str) -> usize,
) -> FlowLine {
    let limit = width.saturating_sub(1);
    if line.width() <= limit {
        return line;
    }
    let mut best_word: Option<(usize, usize)> = None;
    let mut best_cut = (line.bytes.0, line.cells.0);
    let mut column = line.cells.0;
    let mut graphemes = source[line.bytes.0..line.bytes.1]
        .grapheme_indices(true)
        .peekable();
    while let Some((offset, grapheme)) = graphemes.next() {
        let end = column + cell_width(grapheme);
        if end - line.cells.0 > limit {
            break;
        }
        let byte_end = line.bytes.0 + offset + grapheme.len();
        if grapheme != " " && graphemes.peek().is_none_or(|(_, next)| *next == " ") {
            best_word = Some((byte_end, end));
        }
        best_cut = (byte_end, end);
        column = end;
    }
    let (byte_end, cell_end) = best_word.unwrap_or(best_cut);
    FlowLine {
        bytes: (line.bytes.0, byte_end),
        cells: (line.cells.0, cell_end),
    }
}

fn token_width(token: &str, cell_width: &impl Fn(&str) -> usize) -> usize {
    token.graphemes(true).map(cell_width).sum()
}

struct Profile {
    desired: Vec<usize>,
    header: Vec<usize>,
    token: Vec<usize>,
    priority: Vec<ColumnPriority>,
}

impl Table {
    /// A column is right aligned when every populated cell ends on the same
    /// terminal cell while starting at different ones, as in a numeric column.
    pub(super) fn right_aligned_columns(&self) -> Vec<bool> {
        (0..self.starts.len())
            .map(|column| {
                let mut edge = None;
                let mut first_start = None;
                let mut varied = false;
                for (row, kind) in self.cells.iter().zip(&self.kinds) {
                    let cell = &row[column];
                    if *kind == TableRowKind::Rule || cell.bytes.is_empty() {
                        continue;
                    }
                    if edge.is_some_and(|end| end != cell.cells.end) {
                        return false;
                    }
                    edge = Some(cell.cells.end);
                    varied |= first_start.is_some_and(|start| start != cell.cells.start);
                    first_start.get_or_insert(cell.cells.start);
                }
                varied
            })
            .collect()
    }

    fn profile(&self, cell_width: &impl Fn(&str) -> usize) -> Profile {
        let columns = self.starts.len();
        let right_aligned = self.right_aligned_columns();
        let mut desired = vec![1; columns];
        let mut header = vec![0; columns];
        let mut token = vec![1; columns];
        let mut body_max = vec![0; columns];
        let mut multiword = vec![false; columns];
        let mut numeric = vec![true; columns];
        let mut populated = vec![false; columns];
        for ((source, cells), kind) in
            self.source.iter().zip(&self.cells).zip(&self.kinds)
        {
            if *kind == TableRowKind::Rule {
                continue;
            }
            for (column, cell) in cells.iter().enumerate() {
                if cell.bytes.is_empty() {
                    continue;
                }
                let text = &source[cell.bytes.clone()];
                desired[column] = desired[column].max(cell.cells.len());
                let mut words = 0;
                for word in text.split(' ').filter(|word| !word.is_empty()) {
                    words += 1;
                    token[column] = token[column].max(token_width(word, cell_width));
                }
                if *kind == TableRowKind::Header {
                    header[column] = cell.cells.len();
                } else {
                    populated[column] = true;
                    body_max[column] = body_max[column].max(cell.cells.len());
                    multiword[column] |= words > 1;
                    numeric[column] &=
                        matches!(classify_cell(text), CellRole::Number | CellRole::Time);
                }
            }
        }
        let priority = (0..columns)
            .map(|column| {
                let compact = body_max[column] <= super::MAX_COMPACT_ALIGNED_WIDTH;
                let priority = if right_aligned[column]
                    || (populated[column] && numeric[column])
                    || (compact && !multiword[column])
                {
                    ColumnPriority::High
                } else if body_max[column] > 24
                    && !(column == 0 && body_max[column] <= 40)
                {
                    ColumnPriority::Low
                } else {
                    ColumnPriority::Normal
                };
                // The leading column usually names the row; keep it readable.
                if column == 0 {
                    priority.max(ColumnPriority::Normal)
                } else {
                    priority
                }
            })
            .collect();
        Profile {
            desired,
            header,
            token,
            priority,
        }
    }

    /// Shrink order for each column of a detected table. Exposed so a caller
    /// can explain or test the policy; it never influences source text.
    pub fn column_priorities(
        &self,
        cell_width: impl Fn(&str) -> usize,
    ) -> Vec<ColumnPriority> {
        self.profile(&cell_width).priority
    }

    /// Whether every value of `column` shows in full at `width`.
    fn column_fits(
        &self,
        column: usize,
        width: usize,
        max_lines: usize,
        cell_width: &impl Fn(&str) -> usize,
    ) -> bool {
        self.source.iter().zip(&self.cells).zip(&self.kinds).all(
            |((source, cells), kind)| {
                *kind == TableRowKind::Rule
                    || cells[column].bytes.is_empty()
                    || flow_cell(source, &cells[column], width, max_lines, cell_width)
                        .is_ok_and(|flow| !flow.truncated)
            },
        )
    }

    /// Smallest width that shows every value of the column without clipping.
    fn comfortable_width(
        &self,
        column: usize,
        profile: &Profile,
        max_lines: usize,
        cell_width: &impl Fn(&str) -> usize,
    ) -> usize {
        let high = profile.desired[column];
        let mut low = profile.token[column]
            .max(profile.header[column].min(MAX_HEADER_FLOOR))
            .clamp(1, high);
        let mut high = high;
        // `column_fits` is monotone in width, so bisection finds the minimum.
        while low < high {
            let middle = low + (high - low) / 2;
            if self.column_fits(column, middle, max_lines, cell_width) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        high
    }

    /// Lay out a header-bearing table according to `options`. `Wrap` is the
    /// classic layout; the other policies keep tokens whole, cap cell height
    /// and mark clipped values. If a pane is too narrow for readable clipped
    /// cells, the classic layout is used so the table never disappears sooner
    /// than it did before.
    pub fn layout(
        &self,
        width: usize,
        options: LayoutOptions,
        cell_width: impl Fn(&str) -> usize,
    ) -> Result<WrappedTable, WrapError> {
        if self.header == super::HeaderConfidence::None {
            return Err(WrapError::UncertainHeader);
        }
        if options.overflow == OverflowPolicy::Wrap {
            return self.wrap(width, cell_width);
        }
        match self.smart_layout(width, options.lines(), &cell_width)? {
            Some(table) => Ok(table),
            None => self.wrap(width, cell_width),
        }
    }

    fn smart_layout(
        &self,
        width: usize,
        max_lines: usize,
        cell_width: &impl Fn(&str) -> usize,
    ) -> Result<Option<WrappedTable>, WrapError> {
        let columns = self.starts.len();
        let available = width.min(MAX_TABLE_CELLS);
        let Some(budget) = available.checked_sub(columns * 2).filter(|b| *b > 0) else {
            return Ok(None);
        };
        let profile = self.profile(cell_width);
        let mut widths = profile.desired.clone();
        let mut need = widths.iter().sum::<usize>().saturating_sub(budget);
        if need > 0 {
            let comfort: Vec<usize> = (0..columns)
                .map(|column| {
                    self.comfortable_width(column, &profile, max_lines, cell_width)
                })
                .collect();
            // A column keeps its header on one line, up to a point, at every
            // stage. `readable` clips long values to a still-useful stub;
            // `minimum` is the narrowest clipped column worth drawing.
            let floor = |previous: &[usize], target: usize| -> Vec<usize> {
                previous
                    .iter()
                    .zip(&profile.header)
                    .map(|(previous, header)| {
                        (*previous).min(target.max((*header).min(MAX_HEADER_FLOOR)))
                    })
                    .collect()
            };
            let readable = floor(&comfort, READABLE_CLIPPED_WIDTH);
            let minimum = floor(&readable, MIN_CLIPPED_WIDTH);
            // Lower priority columns give up width before more important ones,
            // down to a readable stub; only then do the others wrap or clip.
            for (priority, floors) in [
                (ColumnPriority::Low, &comfort),
                (ColumnPriority::Low, &readable),
                (ColumnPriority::Normal, &comfort),
                (ColumnPriority::High, &comfort),
                (ColumnPriority::Normal, &readable),
                (ColumnPriority::High, &readable),
                (ColumnPriority::Low, &minimum),
                (ColumnPriority::Normal, &minimum),
                (ColumnPriority::High, &minimum),
            ] {
                let members: Vec<usize> = (0..columns)
                    .filter(|column| profile.priority[*column] == priority)
                    .collect();
                need = shrink_widest(&mut widths, floors, &members, need);
                if need == 0 {
                    break;
                }
            }
            if need > 0 {
                return Ok(None);
            }
        }

        let right_aligned = self.right_aligned_columns();
        let mut x = 0;
        let table_columns: Vec<_> = widths
            .iter()
            .map(|content_width| {
                let column = WrappedColumn {
                    x,
                    width: content_width + 2,
                    content_x: x + 1,
                    content_width: *content_width,
                };
                x += column.width;
                column
            })
            .collect();
        let mut rows = Vec::with_capacity(self.source.len());
        let mut remaining_fragments = MAX_WRAPPED_TABLE_FRAGMENTS;
        let mut total_lines = 0usize;
        for ((source, source_cells), kind) in
            self.source.iter().zip(&self.cells).zip(&self.kinds)
        {
            let mut cells = Vec::with_capacity(table_columns.len());
            let mut height = 1;
            for ((cell, column), right_aligned) in
                source_cells.iter().zip(&table_columns).zip(&right_aligned)
            {
                let flow =
                    flow_cell(source, cell, column.content_width, max_lines, cell_width)?;
                let mut fragments = Vec::with_capacity(flow.len);
                for line in &flow.lines[..flow.len] {
                    remaining_fragments = remaining_fragments
                        .checked_sub(1)
                        .ok_or(WrapError::Capacity)?;
                    fragments.push(WrappedFragment {
                        bytes: Range {
                            start: line.bytes.0,
                            end: line.bytes.1,
                        },
                        source_cells: Range {
                            start: line.cells.0,
                            end: line.cells.1,
                        },
                    });
                }
                height = height.max(fragments.len());
                cells.push(WrappedCell {
                    source_bytes: cell.bytes.clone(),
                    source_cells: cell.cells.clone(),
                    leading_cells: if *right_aligned
                        && fragments.len() == 1
                        && !flow.truncated
                    {
                        column.content_width.saturating_sub(cell.cells.len())
                    } else {
                        0
                    },
                    fragments,
                    ellipsis: flow.truncated,
                    role: classify_cell(&source[cell.bytes.clone()]),
                });
            }
            total_lines = total_lines
                .checked_add(height)
                .filter(|lines| *lines <= MAX_WRAPPED_TABLE_LINES)
                .ok_or(WrapError::Capacity)?;
            rows.push(WrappedRow {
                kind: *kind,
                height,
                cells,
            });
        }
        Ok(Some(WrappedTable {
            width: x,
            columns: table_columns,
            rows,
        }))
    }
}

/// Take `need` cells from the widest members first, never below their floors,
/// so clipping is shared evenly instead of crushing one column. Ties resolve to
/// the rightmost column. Returns the shortage that remains.
fn shrink_widest(
    widths: &mut [usize],
    floors: &[usize],
    members: &[usize],
    mut need: usize,
) -> usize {
    while need > 0 {
        let top = members
            .iter()
            .filter(|column| widths[**column] > floors[**column])
            .map(|column| widths[*column])
            .max();
        let Some(top) = top else { break };
        let level: Vec<usize> = members
            .iter()
            .copied()
            .filter(|column| widths[*column] == top && top > floors[*column])
            .collect();
        // Go down to the next distinct width or the tallest floor in the level.
        let next = members
            .iter()
            .map(|column| widths[*column])
            .filter(|width| *width < top)
            .max()
            .unwrap_or(0);
        let floor = level
            .iter()
            .map(|column| floors[*column])
            .max()
            .unwrap_or(0);
        let step = top - next.max(floor);
        let count = level.len();
        if need >= step * count {
            for column in &level {
                widths[*column] -= step;
            }
            need -= step * count;
        } else {
            let each = need / count;
            for column in &level {
                widths[*column] -= each;
            }
            need -= each * count;
            for column in level.iter().rev().take(need) {
                widths[*column] -= 1;
            }
            need = 0;
        }
    }
    need
}
