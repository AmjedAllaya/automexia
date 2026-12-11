//! Content-aware inline table layout. Source strings are never rewritten:
//! every fragment addresses the original logical row, and the only generated
//! ink is a one-cell ellipsis that has no source byte and is never copied.
//!
//! The classic [`Table::wrap`] splits an over-long identifier between graphemes
//! with no regard for where a reader would break it. The default layout here
//! never hides a value: it keeps words whole, breaks an over-long word at its
//! natural separators (`/`, `:`, `,`, `=`, `.`, `-` and similar) and only then
//! between graphemes, and it picks column widths that keep the whole table as
//! short as possible, giving long values the room and shrinking short columns
//! last. The opt-in [`OverflowPolicy::Truncate`] keeps one line per cell and
//! marks clipped values with an ellipsis instead. Both are pure functions of
//! the detected table and the pane width, so they are bounded by the same row,
//! cell and fragment ceilings as the classic layout.

use super::{
    SourceCell, Table, TableRowKind, WrapError, WrappedCell, WrappedColumn,
    WrappedFragment, WrappedRow, WrappedTable, MAX_TABLE_CELLS,
    MAX_WRAPPED_TABLE_FRAGMENTS, MAX_WRAPPED_TABLE_LINES,
};
use std::collections::HashMap;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Generated overflow marker. One terminal cell wide in every supported font
/// metric; it is presentation only and never part of a selection or copy.
pub const ELLIPSIS: &str = "\u{2026}";
/// Ceiling for lines in one cell; keeps per-cell flow state on the stack. A
/// full-value layout that would need more falls back to the classic wrap, which
/// still shows every character.
pub const MAX_CELL_LINES: usize = 32;
/// Product default: the compactness target. Rows stay this short while a
/// shorter arrangement exists, and growing past it is weighted more heavily.
const DEFAULT_MAX_CELL_LINES: usize = 2;
/// Extra weight for each line a row grows beyond the compactness target, so
/// wrapping is spread across columns instead of piling onto one.
const TALL_ROW_PENALTY: usize = 2;
/// Weight for each line a cell gains by wrapping, by column priority: a long
/// list may wrap freely, while a status, an age or an identifier reads best on
/// one line, so wrapping one is a last resort even when its row is already tall.
const WRAP_NOISE: [usize; 3] = [0, 1, 2];
/// Narrowest column that is still worth clipping; below this the table falls
/// back to the classic grapheme wrap rather than showing unreadable stubs.
const MIN_CLIPPED_WIDTH: usize = 6;
/// Width every long column keeps before any more important column wraps more
/// or is clipped; narrower clipping is the last resort.
const READABLE_CLIPPED_WIDTH: usize = 16;
/// Narrowest column a full-value layout cuts inside a word. Only used when the
/// columns cannot fit with their words kept whole at a natural break.
const MIN_SPLIT_WIDTH: usize = 8;
/// Headers up to this width stay on one line while another column absorbs
/// the shortage.
const MAX_HEADER_FLOOR: usize = 12;
/// Longest value considered for typographic roles; anything longer is Plain.
const MAX_CLASSIFIED_BYTES: usize = 256;
/// Bound on allocation steps; each one narrows a column, so this is never the
/// limit in practice and only guards against a logic error.
const MAX_ALLOCATION_STEPS: usize = 1024;
/// How many successively narrower options of a column the allocation compares.
const STEP_LOOKAHEAD: usize = 3;

/// How values that do not fit their column are presented.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverflowPolicy {
    /// Show every value in full. Words stay whole, an over-long word breaks at
    /// its natural separators and then between graphemes, and column widths are
    /// chosen to keep the table short. Falls back to `Wrap` when the pane is
    /// too narrow for any readable arrangement. Never clips.
    #[default]
    Smart,
    /// Classic layout: wrap at spaces and between graphemes, never clip.
    Wrap,
    /// One line per cell; clipped values end with an ellipsis. This is the
    /// opt-in compact layout and the only one that hides part of a value.
    Truncate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutOptions {
    pub overflow: OverflowPolicy,
    /// Compactness target in presentation lines per cell (1..=32). `Smart`
    /// prefers rows no taller than this and exceeds it only when that is the
    /// way to show every value; `Wrap` ignores it, and `Truncate` always uses
    /// one line.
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
    /// Rooted, relative (`./`, `../`, `~/`), drive-letter or UNC path.
    Path,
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
    } else if is_path(text) {
        CellRole::Path
    } else {
        CellRole::Plain
    }
}

/// Path syntax only: an explicit root or relative prefix, no whitespace and no
/// characters that make it a URL, pipe or redirection. Nothing touches the
/// filesystem, and a bare `a/b` stays plain because it may be an image name.
fn is_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    let tail = if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        &text[3..]
    } else if let Some(unc) = text.strip_prefix("\\\\") {
        unc
    } else if let Some(tail) = text
        .strip_prefix("~/")
        .or_else(|| text.strip_prefix("./"))
        .or_else(|| text.strip_prefix("../"))
        .or_else(|| text.strip_prefix('/'))
    {
        tail
    } else {
        return false;
    };
    let clean = !tail.chars().any(|c| {
        c.is_whitespace() || c.is_control() || matches!(c, ':' | '|' | '<' | '>')
    });
    clean && (!tail.is_empty() || text == "/")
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

struct Flow {
    lines: [FlowLine; MAX_CELL_LINES],
    len: usize,
    truncated: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            lines: [FlowLine::default(); MAX_CELL_LINES],
            len: 0,
            truncated: false,
        }
    }
}

/// What a flow does with a word that is wider than the whole column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overlong {
    /// Keep the word whole: the line is clipped there and `truncated` is set.
    Clip,
    /// Break the word at its natural separators, then between graphemes, so
    /// every character is shown.
    Break,
}

/// How strongly a character invites a line break after it: 2 for a separator
/// that divides a value into parts (`/`, `,`, `;`, `|`, `&`, `>` …), 1 for one
/// that usually joins closely related text (`:`, `=`, `.`, `-`, `_` …), 0 for
/// anything else. A host and its port, or a key and its value, break last.
fn break_class(grapheme: &str) -> u8 {
    match grapheme.chars().next() {
        Some(
            '/' | '\\' | ',' | ';' | '|' | '&' | '?' | '#' | '@' | '>' | '\u{2192}'
            | '\u{21d2}' | '\u{00bb}',
        ) => 2,
        Some(':' | '=' | '.' | '-' | '_' | '+' | '~' | '%') => 1,
        _ => 0,
    }
}

/// Split `span` after each separator of at least `threshold` strength that is
/// not itself followed by another separator, so `://` and `->` stay together.
fn for_each_segment(
    source: &str,
    span: FlowLine,
    threshold: u8,
    cell_width: &impl Fn(&str) -> usize,
    emit: &mut impl FnMut(FlowLine),
) {
    let mut graphemes = source[span.bytes.0..span.bytes.1]
        .grapheme_indices(true)
        .peekable();
    let mut segment = FlowLine {
        bytes: (span.bytes.0, span.bytes.0),
        cells: (span.cells.0, span.cells.0),
    };
    let mut column = span.cells.0;
    while let Some((offset, grapheme)) = graphemes.next() {
        column += cell_width(grapheme);
        segment.bytes.1 = span.bytes.0 + offset + grapheme.len();
        segment.cells.1 = column;
        let breaks = break_class(grapheme) >= threshold
            && graphemes
                .peek()
                .is_some_and(|(_, next)| break_class(next) < threshold);
        if breaks {
            emit(segment);
            segment = FlowLine {
                bytes: (segment.bytes.1, segment.bytes.1),
                cells: (column, column),
            };
        }
    }
    if segment.bytes.1 > segment.bytes.0 {
        emit(segment);
    }
}

/// Cut `span` between complete graphemes into pieces of at most `width` cells.
/// A grapheme wider than `width` becomes a piece of its own.
fn hard_split(
    source: &str,
    span: FlowLine,
    width: usize,
    cell_width: &impl Fn(&str) -> usize,
    emit: &mut impl FnMut(FlowLine),
) {
    let mut piece = FlowLine {
        bytes: (span.bytes.0, span.bytes.0),
        cells: (span.cells.0, span.cells.0),
    };
    let mut column = span.cells.0;
    for (offset, grapheme) in source[span.bytes.0..span.bytes.1].grapheme_indices(true) {
        let byte = span.bytes.0 + offset;
        let glyph = cell_width(grapheme);
        if piece.bytes.1 > piece.bytes.0 && column + glyph - piece.cells.0 > width {
            emit(piece);
            piece = FlowLine {
                bytes: (byte, byte),
                cells: (column, column),
            };
        }
        column += glyph;
        piece.bytes.1 = byte + grapheme.len();
        piece.cells.1 = column;
    }
    if piece.bytes.1 > piece.bytes.0 {
        emit(piece);
    }
}

/// Break a word that is wider than the column into pieces that each fit: first
/// at strong separators, a piece that is still too wide at weak ones, and only
/// then between graphemes. Pieces are contiguous in the source and cover it.
fn split_word(
    source: &str,
    word: FlowLine,
    width: usize,
    cell_width: &impl Fn(&str) -> usize,
    emit: &mut impl FnMut(FlowLine),
) {
    for_each_segment(source, word, 2, cell_width, &mut |segment| {
        if segment.width() <= width {
            emit(segment);
            return;
        }
        for_each_segment(source, segment, 1, cell_width, &mut |piece| {
            if piece.width() <= width {
                emit(piece);
            } else {
                hard_split(source, piece, width, cell_width, emit);
            }
        });
    });
}

/// Where a cell flow stands while words are placed.
#[derive(Default)]
struct Cursor {
    line: Option<FlowLine>,
    stopped: bool,
}

/// Place one atom, a word or a piece of an over-long word, on the current line
/// or the next one. After the first clip nothing more is placed, which is what
/// the trailing ellipsis announces.
fn place(
    atom: FlowLine,
    cursor: &mut Cursor,
    flow: &mut Flow,
    width: usize,
    max_lines: usize,
) {
    if cursor.stopped {
        return;
    }
    let Some(current) = cursor.line.as_mut() else {
        if atom.width() > width {
            flow.truncated = true;
            cursor.stopped = true;
        }
        cursor.line = Some(atom);
        return;
    };
    if atom.width() > width {
        // The atom cannot fit anywhere. Give it its own line when one is
        // left; otherwise the current line is the clipped last line.
        if flow.len + 1 < max_lines {
            flow.lines[flow.len] = *current;
            flow.len += 1;
            cursor.line = Some(atom);
        }
        flow.truncated = true;
        cursor.stopped = true;
    } else if atom.cells.1 - current.cells.0 <= width {
        current.bytes.1 = atom.bytes.1;
        current.cells.1 = atom.cells.1;
    } else if flow.len + 1 < max_lines {
        flow.lines[flow.len] = *current;
        flow.len += 1;
        cursor.line = Some(atom);
    } else {
        flow.truncated = true;
        cursor.stopped = true;
    }
}

/// Greedy word flow into `flow`. With [`Overlong::Clip`] a word wider than the
/// column, or text that needs more than `max_lines`, is clipped and
/// `truncated` is set. With [`Overlong::Break`] a word wider than the column is
/// broken instead, so `truncated` is set only for a glyph wider than the column
/// or text that needs more than `max_lines`. The result is monotone for whole
/// words: a wider column never needs more lines or clips more.
fn flow_cell(
    source: &str,
    cell: &SourceCell,
    width: usize,
    max_lines: usize,
    overlong: Overlong,
    cell_width: &impl Fn(&str) -> usize,
    flow: &mut Flow,
) -> Result<(), WrapError> {
    let max_lines = max_lines.clamp(1, MAX_CELL_LINES);
    flow.len = 0;
    flow.truncated = false;
    let text = &source[cell.bytes.clone()];
    let mut cursor = Cursor::default();
    let mut word: Option<FlowLine> = None;
    let mut column = cell.cells.start;

    let finish = |word: FlowLine, cursor: &mut Cursor, flow: &mut Flow| {
        if overlong == Overlong::Break && word.width() > width && !cursor.stopped {
            split_word(source, word, width, cell_width, &mut |atom| {
                place(atom, cursor, flow, width, max_lines);
            });
        } else {
            place(word, cursor, flow, width, max_lines);
        }
    };

    // Printable ASCII is one cell per glyph in every width convention, and each
    // byte is a whole grapheme, so the common case skips segmentation and the
    // width callback.
    let ascii = text.bytes().all(|byte| (0x20..0x7f).contains(&byte));
    debug_assert!(!ascii || text.is_empty() || cell_width(&text[..1]) == 1);
    // Returns true when nothing later can matter: a full-value flow that no
    // longer fits is discarded by every caller, so reading on is wasted.
    let mut feed =
        |offset: usize, grapheme: &str, glyph: usize| -> Result<bool, WrapError> {
            let byte = cell.bytes.start + offset;
            let end = column
                .checked_add(glyph)
                .filter(|end| *end <= cell.cells.end)
                .ok_or(WrapError::Capacity)?;
            if grapheme == " " {
                if let Some(finished) = word.take() {
                    finish(finished, &mut cursor, flow);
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
            Ok(overlong == Overlong::Break && cursor.stopped)
        };
    let mut scanned = true;
    if ascii {
        for offset in 0..text.len() {
            if feed(offset, &text[offset..=offset], 1)? {
                scanned = false;
                break;
            }
        }
    } else {
        for (offset, grapheme) in text.grapheme_indices(true) {
            if feed(offset, grapheme, cell_width(grapheme))? {
                scanned = false;
                break;
            }
        }
    }
    if scanned {
        if column != cell.cells.end {
            return Err(WrapError::Capacity);
        }
        if let Some(finished) = word.take() {
            finish(finished, &mut cursor, flow);
        }
    }
    if let Some(last) = cursor.line {
        flow.lines[flow.len] = last;
        flow.len += 1;
    }
    if flow.truncated && flow.len > 0 {
        let last = flow.len - 1;
        flow.lines[last] = clip_for_ellipsis(source, flow.lines[last], width, cell_width);
    }
    Ok(())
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

/// Width of a word and of its widest piece when split after strong separators.
fn word_metrics(word: &str, cell_width: &impl Fn(&str) -> usize) -> (usize, usize) {
    let mut total = 0;
    let mut segment = 0;
    let mut widest = 0;
    let mut graphemes = word.graphemes(true).peekable();
    while let Some(grapheme) = graphemes.next() {
        let glyph = cell_width(grapheme);
        total += glyph;
        segment += glyph;
        if break_class(grapheme) >= 2
            && graphemes.peek().is_some_and(|next| break_class(next) < 2)
        {
            widest = widest.max(segment);
            segment = 0;
        }
    }
    (total, widest.max(segment))
}

struct Profile {
    desired: Vec<usize>,
    header: Vec<usize>,
    /// Widest word of the column, in terminal cells.
    token: Vec<usize>,
    /// Widest piece of any word when split after strong separators.
    segment: Vec<usize>,
    /// Widest single glyph; no column may be narrower.
    unit: Vec<usize>,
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
        let mut segment = vec![1; columns];
        let mut unit = vec![1; columns];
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
                unit[column] = unit[column].max(cell.minimum_width);
                let mut words = 0;
                for word in text.split(' ').filter(|word| !word.is_empty()) {
                    words += 1;
                    let (whole, piece) = word_metrics(word, cell_width);
                    token[column] = token[column].max(whole);
                    segment[column] = segment[column].max(piece);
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
            segment,
            unit,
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

    /// Lines `column` of `row` needs at `width`, or `cap + 1` when a glyph is
    /// wider than the column or the text needs more than `cap` lines. Rule rows
    /// and empty cells need none. Words that are too wide are broken.
    fn lines_at(
        &self,
        row: usize,
        column: usize,
        width: usize,
        cap: usize,
        cell_width: &impl Fn(&str) -> usize,
        flow: &mut Flow,
    ) -> usize {
        let cell = &self.cells[row][column];
        if self.kinds[row] == TableRowKind::Rule || cell.bytes.is_empty() {
            return 0;
        }
        if cell.cells.len() <= width {
            // The whole value fits on one line; there is nothing to flow.
            return 1;
        }
        match flow_cell(
            &self.source[row],
            cell,
            width,
            cap,
            Overlong::Break,
            cell_width,
            flow,
        ) {
            Ok(()) if !flow.truncated => flow.len,
            _ => cap + 1,
        }
    }

    /// The distinct values of every column, widest first. Equal values flow
    /// alike, so a column of repeated statuses or image names is measured once,
    /// and a value that fits on one line ends the search for the rest.
    fn distinct_cells(&self) -> Vec<DistinctCells> {
        let rows = self.source.len();
        (0..self.starts.len())
            .map(|column| {
                let mut seen: HashMap<&str, u32> = HashMap::new();
                let mut rows_of: Vec<usize> = Vec::new();
                let mut index = vec![NO_CELL; rows];
                for (row, slot) in index.iter_mut().enumerate() {
                    let cell = &self.cells[row][column];
                    if self.kinds[row] == TableRowKind::Rule || cell.bytes.is_empty() {
                        continue;
                    }
                    let text = &self.source[row][cell.bytes.clone()];
                    let next = rows_of.len() as u32;
                    *slot = *seen.entry(text).or_insert_with(|| {
                        rows_of.push(row);
                        next
                    });
                }
                // Widest first: a failing width is found at once, and a value
                // no wider than the width ends the walk for every later one.
                let mut order: Vec<u32> = (0..rows_of.len() as u32).collect();
                order.sort_by_key(|slot| {
                    std::cmp::Reverse(
                        self.cells[rows_of[*slot as usize]][column].cells.len(),
                    )
                });
                let mut rank = vec![0u32; order.len()];
                for (position, slot) in order.iter().enumerate() {
                    rank[*slot as usize] = position as u32;
                }
                for slot in &mut index {
                    if *slot != NO_CELL {
                        *slot = rank[*slot as usize];
                    }
                }
                DistinctCells {
                    rows: order.iter().map(|slot| rows_of[*slot as usize]).collect(),
                    index,
                }
            })
            .collect()
    }

    /// Lines every row of `column` needs at `width`, as a vector indexed by row.
    fn column_lines(
        &self,
        column: usize,
        distinct: &DistinctCells,
        width: usize,
        cell_width: &impl Fn(&str) -> usize,
        flow: &mut Flow,
    ) -> Vec<u8> {
        let lines: Vec<u8> = distinct
            .rows
            .iter()
            .map(|row| {
                self.lines_at(*row, column, width, MAX_CELL_LINES, cell_width, flow) as u8
            })
            .collect();
        distinct
            .index
            .iter()
            .map(|slot| lines.get(*slot as usize).copied().unwrap_or(0))
            .collect()
    }

    /// Whether every value of `column` shows in full within `lines` lines at
    /// `width`, breaking words that are too wide.
    fn column_fits_in(
        &self,
        column: usize,
        distinct: &DistinctCells,
        width: usize,
        lines: usize,
        cell_width: &impl Fn(&str) -> usize,
        flow: &mut Flow,
    ) -> bool {
        for row in &distinct.rows {
            if self.cells[*row][column].cells.len() <= width {
                return true;
            }
            if self.lines_at(*row, column, width, lines, cell_width, flow) > lines {
                return false;
            }
        }
        true
    }

    /// Whether every value of `column` shows in full at `width`.
    fn column_fits(
        &self,
        column: usize,
        width: usize,
        max_lines: usize,
        cell_width: &impl Fn(&str) -> usize,
        flow: &mut Flow,
    ) -> bool {
        self.source.iter().zip(&self.cells).zip(&self.kinds).all(
            |((source, cells), kind)| {
                *kind == TableRowKind::Rule
                    || cells[column].bytes.is_empty()
                    || flow_cell(
                        source,
                        &cells[column],
                        width,
                        max_lines,
                        Overlong::Clip,
                        cell_width,
                        flow,
                    )
                    .is_ok_and(|()| !flow.truncated)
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
        flow: &mut Flow,
    ) -> usize {
        let high = profile.desired[column];
        let mut low = profile.token[column]
            .max(profile.header[column].min(MAX_HEADER_FLOOR))
            .clamp(1, high);
        let mut high = high;
        // `column_fits` is monotone in width, so bisection finds the minimum.
        while low < high {
            let middle = low + (high - low) / 2;
            if self.column_fits(column, middle, max_lines, cell_width, flow) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        high
    }

    /// Lay out a header-bearing table according to `options`. `Wrap` is the
    /// classic layout. `Smart` shows every value, breaking over-long words at
    /// natural separators, and picks widths that keep the table short.
    /// `Truncate` keeps words whole, one line per cell, and marks clipped
    /// values. When a pane is too narrow for a readable arrangement the classic
    /// layout is used, so the table never disappears sooner than it did before.
    pub fn layout(
        &self,
        width: usize,
        options: LayoutOptions,
        cell_width: impl Fn(&str) -> usize,
    ) -> Result<WrappedTable, WrapError> {
        if self.header == super::HeaderConfidence::None {
            return Err(WrapError::UncertainHeader);
        }
        let laid_out = match options.overflow {
            OverflowPolicy::Wrap => return self.wrap(width, cell_width),
            OverflowPolicy::Smart => {
                self.full_layout(width, options.lines(), &cell_width)?
            }
            OverflowPolicy::Truncate => {
                self.clipped_layout(width, options.lines(), &cell_width)?
            }
        };
        match laid_out {
            Some(table) => Ok(table),
            None => self.wrap(width, cell_width),
        }
    }

    /// Place every cell at the given column content widths. Returns `None`
    /// when `overlong` is [`Overlong::Break`] and a value still did not fit,
    /// which only happens for a glyph wider than its column or text that needs
    /// more than [`MAX_CELL_LINES`] lines; the caller then uses another layout.
    fn build(
        &self,
        widths: &[usize],
        max_lines: usize,
        overlong: Overlong,
        cell_width: &impl Fn(&str) -> usize,
    ) -> Result<Option<WrappedTable>, WrapError> {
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
        let mut flow = Flow::default();
        for ((source, source_cells), kind) in
            self.source.iter().zip(&self.cells).zip(&self.kinds)
        {
            let mut cells = Vec::with_capacity(table_columns.len());
            let mut height = 1;
            for ((cell, column), right_aligned) in
                source_cells.iter().zip(&table_columns).zip(&right_aligned)
            {
                flow_cell(
                    source,
                    cell,
                    column.content_width,
                    max_lines,
                    overlong,
                    cell_width,
                    &mut flow,
                )?;
                if flow.truncated && overlong == Overlong::Break {
                    return Ok(None);
                }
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

    /// Show every value. Columns start at the width their longest value needs.
    /// When the pane is narrower, the allocation below takes the cheapest width
    /// available, measured in lines added to the table per cell saved, until the
    /// table fits. Whole words are kept first, then over-long words break at
    /// separators, and only a pane too narrow for that falls back to the
    /// classic wrap. Nothing is ever clipped.
    fn full_layout(
        &self,
        width: usize,
        soft_lines: usize,
        cell_width: &impl Fn(&str) -> usize,
    ) -> Result<Option<WrappedTable>, WrapError> {
        let columns = self.starts.len();
        let available = width.min(MAX_TABLE_CELLS);
        let Some(budget) = available.checked_sub(columns * 2).filter(|b| *b > 0) else {
            return Ok(None);
        };
        let profile = self.profile(cell_width);
        if profile.desired.iter().sum::<usize>() <= budget {
            return self.build(
                &profile.desired,
                MAX_CELL_LINES,
                Overlong::Break,
                cell_width,
            );
        }
        for floors in [profile.words_floor(), profile.split_floor()] {
            let Some(widths) =
                self.allocate(&profile, &floors, budget, soft_lines, cell_width)
            else {
                continue;
            };
            if let Some(table) =
                self.build(&widths, MAX_CELL_LINES, Overlong::Break, cell_width)?
            {
                return Ok(Some(table));
            }
        }
        Ok(None)
    }

    /// Choose content widths that fit `budget` with every column at or above
    /// its floor. The table starts at its natural width. Each step narrows the
    /// column that adds the least height per cell saved: a column whose values
    /// are short keeps its width because narrowing it would wrap every row,
    /// while a long value gives up width at the cost of lines in one row.
    /// Returns `None` when the floors do not fit.
    fn allocate(
        &self,
        profile: &Profile,
        floors: &[usize],
        budget: usize,
        soft_lines: usize,
        cell_width: &impl Fn(&str) -> usize,
    ) -> Option<Vec<usize>> {
        let columns = self.starts.len();
        let rows = self.source.len();
        if floors.iter().sum::<usize>() > budget {
            return None;
        }
        let soft = soft_lines.clamp(1, MAX_CELL_LINES);
        let distinct = self.distinct_cells();
        let cost =
            |height: usize| height + TALL_ROW_PENALTY * height.saturating_sub(soft);
        let mut flow = Flow::default();
        let mut widths = profile.desired.clone();
        let mut need = widths.iter().sum::<usize>().saturating_sub(budget);
        // Lines each cell needs at the current width, indexed `column * rows + row`.
        // Every cell fits on one line at its column's natural width.
        let mut current = vec![0u8; columns * rows];
        for (column, line) in current.chunks_mut(rows.max(1)).enumerate() {
            for (row, slot) in line.iter_mut().enumerate() {
                let populated = self.kinds[row] != TableRowKind::Rule
                    && !self.cells[row][column].bytes.is_empty();
                *slot = u8::from(populated);
            }
        }
        let mut steps: Vec<Option<Vec<Step>>> = vec![None; columns];
        for _ in 0..MAX_ALLOCATION_STEPS {
            if need == 0 {
                return Some(widths);
            }
            for column in 0..columns {
                if steps[column].is_none() {
                    let tallest = current[column * rows..(column + 1) * rows]
                        .iter()
                        .copied()
                        .max()
                        .map_or(1, usize::from)
                        .max(1);
                    steps[column] = Some(self.next_steps(
                        column,
                        &distinct[column],
                        ColumnBounds {
                            width: widths[column],
                            floor: floors[column],
                            tallest,
                        },
                        cell_width,
                        &mut flow,
                    ));
                }
            }
            // The two tallest cells of each row tell what a row would measure
            // without one column.
            let mut row_tallest = vec![(1usize, usize::MAX, 1usize); rows];
            for (row, entry) in row_tallest.iter_mut().enumerate() {
                for column in 0..columns {
                    let lines = usize::from(current[column * rows + row]);
                    if lines > entry.0 {
                        *entry = (lines, column, entry.0);
                    } else if lines > entry.2 {
                        entry.2 = lines;
                    }
                }
            }
            let mut best: Option<Candidate> = None;
            let mut cheapest_enough: Option<Candidate> = None;
            for column in 0..columns {
                let Some(options) = &steps[column] else {
                    continue;
                };
                for (index, step) in options.iter().enumerate() {
                    let saved = widths[column] - step.width;
                    let mut delta = 0i64;
                    for (row, (first, owner, second)) in row_tallest.iter().enumerate() {
                        let others = if *owner == column { *second } else { *first };
                        let after = others.max(usize::from(step.lines[row])).max(1);
                        let before = (*first).max(1);
                        delta += cost(after) as i64 - cost(before) as i64;
                        let gained = usize::from(step.lines[row])
                            .saturating_sub(usize::from(current[column * rows + row]));
                        delta += (gained * WRAP_NOISE[profile.priority[column] as usize])
                            as i64;
                    }
                    let candidate = Candidate {
                        column,
                        step: index,
                        saved,
                        delta,
                        priority: profile.priority[column],
                    };
                    if best.is_none_or(|best| candidate.cheaper_per_cell(&best)) {
                        best = Some(candidate);
                    }
                    if saved >= need
                        && cheapest_enough
                            .is_none_or(|chosen| candidate.cheaper_overall(&chosen))
                    {
                        cheapest_enough = Some(candidate);
                    }
                }
            }
            let chosen = match (best, cheapest_enough) {
                (Some(best), Some(enough)) if best.saved >= need => enough,
                (Some(best), _) => best,
                (None, _) => return None,
            };
            let column = chosen.column;
            let step = steps[column]
                .take()
                .and_then(|options| options.into_iter().nth(chosen.step))?;
            let take = chosen.saved.min(need);
            let mut lines = step.lines;
            let mut width = step.width;
            if take < chosen.saved {
                // Only part of the step is needed: stop above the narrowest
                // width so the column keeps as much room as the pane allows.
                let partial = widths[column] - take;
                let measured = self.column_lines(
                    column,
                    &distinct[column],
                    partial,
                    cell_width,
                    &mut flow,
                );
                if measured
                    .iter()
                    .all(|lines| usize::from(*lines) <= MAX_CELL_LINES)
                {
                    lines = measured;
                    width = partial;
                }
            }
            need = need.saturating_sub(widths[column] - width);
            widths[column] = width;
            current[column * rows..(column + 1) * rows].copy_from_slice(&lines);
        }
        None
    }

    /// The next narrower widths worth taking for `column`, widest first: for
    /// each taller cap on a cell, the narrowest width that keeps every value
    /// within it, and the lines every row would then need. Looking a few caps
    /// ahead lets the allocator prefer one deep narrowing over several shallow
    /// ones that each wrap many rows. Empty when the column cannot narrow.
    fn next_steps(
        &self,
        column: usize,
        distinct: &DistinctCells,
        bounds: ColumnBounds,
        cell_width: &impl Fn(&str) -> usize,
        flow: &mut Flow,
    ) -> Vec<Step> {
        let ColumnBounds {
            width,
            floor,
            tallest,
        } = bounds;
        let mut found: Vec<Step> = Vec::new();
        if width <= floor {
            return found;
        }
        let mut reached = width;
        for lines in tallest..=MAX_CELL_LINES {
            // One cell narrower must still fit, or this cap saves nothing.
            if !self.column_fits_in(
                column,
                distinct,
                reached - 1,
                lines,
                cell_width,
                flow,
            ) {
                continue;
            }
            let mut low = floor;
            let mut high = reached;
            // Fitting is monotone in width for the same cap, so bisect.
            while low < high {
                let middle = low + (high - low) / 2;
                if self.column_fits_in(column, distinct, middle, lines, cell_width, flow)
                {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            if high >= reached {
                continue;
            }
            let measured = self.column_lines(column, distinct, high, cell_width, flow);
            if measured
                .iter()
                .any(|lines| usize::from(*lines) > MAX_CELL_LINES)
            {
                break;
            }
            found.push(Step {
                width: high,
                lines: measured,
            });
            reached = high;
            if found.len() == STEP_LOOKAHEAD || reached <= floor {
                break;
            }
        }
        found
    }

    /// Keep words whole and truncate to one line per cell, with an ellipsis.
    /// Columns give up width in stages from the least to the most important.
    /// The opt-in compact layout; it is the only one that hides part of a value.
    fn clipped_layout(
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
            let mut flow = Flow::default();
            let comfort: Vec<usize> = (0..columns)
                .map(|column| {
                    self.comfortable_width(
                        column, &profile, max_lines, cell_width, &mut flow,
                    )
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
        self.build(&widths, max_lines, Overlong::Clip, cell_width)
    }
}

/// Where a column stands when the next narrowing is sought: its width now, the
/// narrowest it may be, and the most lines any of its cells uses.
#[derive(Clone, Copy)]
struct ColumnBounds {
    width: usize,
    floor: usize,
    tallest: usize,
}

/// Marks a row with no cell in a column.
const NO_CELL: u32 = u32::MAX;

/// One column's distinct values: a representative row for each, widest first,
/// and for every row the position of its value in that order.
struct DistinctCells {
    rows: Vec<usize>,
    index: Vec<u32>,
}

/// A column narrowing worth taking: the width it would reach and the lines
/// every row then needs, indexed by row.
#[derive(Clone)]
struct Step {
    width: usize,
    lines: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Candidate {
    column: usize,
    /// Which of the column's narrowing options this is.
    step: usize,
    saved: usize,
    /// Change in the table's weighted height if the step is taken.
    delta: i64,
    priority: ColumnPriority,
}

impl Candidate {
    /// Lower cost per cell saved wins. Ties go to the less important column,
    /// then to the rightmost one.
    fn cheaper_per_cell(&self, other: &Self) -> bool {
        let mine = i128::from(self.delta) * other.saved as i128;
        let theirs = i128::from(other.delta) * self.saved as i128;
        (mine, self.priority, std::cmp::Reverse(self.column))
            < (theirs, other.priority, std::cmp::Reverse(other.column))
    }

    /// Lower total cost wins; ties as above. Used for the step that finishes
    /// the job, where saving more than needed has no value.
    fn cheaper_overall(&self, other: &Self) -> bool {
        (self.delta, self.priority, std::cmp::Reverse(self.column))
            < (other.delta, other.priority, std::cmp::Reverse(other.column))
    }
}

impl Profile {
    /// Narrowest width of each column that keeps words whole. A long free-text
    /// column may still break at a strong separator, which keeps `host:port`,
    /// path and list pieces whole; every other column keeps its longest word.
    fn words_floor(&self) -> Vec<usize> {
        (0..self.desired.len())
            .map(|column| {
                let natural = if self.priority[column] == ColumnPriority::Low {
                    self.segment[column]
                } else {
                    self.token[column]
                };
                self.floor(column, natural)
            })
            .collect()
    }

    /// Narrowest width when words may be cut: free text and ordinary columns
    /// shrink to a stub, while identifiers, counts and times keep their words.
    fn split_floor(&self) -> Vec<usize> {
        let words = self.words_floor();
        (0..self.desired.len())
            .map(|column| {
                let natural = if self.priority[column] == ColumnPriority::High {
                    self.token[column]
                } else {
                    self.token[column].min(MIN_SPLIT_WIDTH)
                };
                self.floor(column, natural).min(words[column])
            })
            .collect()
    }

    /// A floor never drops below the widest glyph or a short header, and never
    /// exceeds the column's natural width.
    fn floor(&self, column: usize, natural: usize) -> usize {
        natural
            .max(self.unit[column])
            .max(self.header[column].min(MAX_HEADER_FLOOR))
            .clamp(1, self.desired[column])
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
