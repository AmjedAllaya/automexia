//! Damage completeness under random terminal input.
//!
//! The renderer keeps a resident copy of the visible rows and refreshes only
//! the rows the terminal marked since the last frame. That is correct only if
//! every operation that changes a visible row marks it, and wakes the renderer
//! at all. A forgotten mark shows as a stale row that stays wrong until
//! something else rewrites it, and nothing in a hand-written test of one
//! operation notices an operation that was missed.
//!
//! These tests drive seeded random bursts of control sequences, text and host
//! actions (scrolling the display, resizing) through the parser. After every
//! burst the incrementally refreshed copy must equal a copy taken from scratch,
//! every row that changed must carry its own mark (or the frame must be full),
//! and a burst that changed the screen must be announced by the damage peek,
//! which is what wakes the renderer. A failure names the seed and the last
//! bursts, so it reproduces.
//!
//! Rio checks the same property upstream (04bea19).

use super::*;
use crate::event::{TerminalDamage, VoidListener};
use crate::performer::handler::Processor;

/// xorshift64*: enough randomness for an operation mix, and a seed that
/// reproduces a failure.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

/// One random burst of terminal input, or a host action, applied to `term`.
/// Returns a description for the failure message.
fn random_burst(
    term: &mut Crosswords<VoidListener>,
    parser: &mut Processor,
    rng: &mut Rng,
) -> String {
    let cols = term.grid.columns() as u64;
    let lines = term.grid.screen_lines() as u64;
    match rng.below(40) {
        0 => {
            let delta = rng.below(7) as i32 - 3;
            term.scroll_display(Scroll::Delta(delta));
            return format!("scroll_display({delta})");
        }
        1 if rng.below(4) == 0 => {
            let columns = 6 + rng.below(20) as usize;
            let rows = 3 + rng.below(6) as usize;
            term.resize(CrosswordsSize::new(columns, rows));
            return format!("resize({columns}x{rows})");
        }
        _ => {}
    }

    let mut bytes = String::new();
    for _ in 0..1 + rng.below(6) {
        let op: String = match rng.below(30) {
            0..=5 => (0..1 + rng.below(10))
                .map(|_| {
                    rng.pick(&["a", "b", "Z", "9", " ", " ", "é", "中", "e\u{301}", "~"])
                })
                .collect(),
            6 => "\r\n".into(),
            7 => format!("\x1b[{};{}H", 1 + rng.below(lines), 1 + rng.below(cols)),
            8 => format!(
                "\x1b[{}{}",
                1 + rng.below(3),
                rng.pick(&["A", "B", "C", "D"])
            ),
            9 => format!("\x1b[{}{}", 1 + rng.below(3), rng.pick(&["L", "M"])),
            10 => format!("\x1b[{}{}", 1 + rng.below(4), rng.pick(&["@", "P", "X"])),
            11 => rng.pick(&["\x1b[K", "\x1b[1K", "\x1b[2K"]).into(),
            12 => rng
                .pick(&["\x1b[J", "\x1b[1J", "\x1b[2J", "\x1b[3J"])
                .into(),
            13 => rng.pick(&["\x1bM", "\x1bD", "\x1bE"]).into(),
            14 => {
                // Regions anchored at the top take the history path with fixed
                // rows below them, so they come up often.
                let top = if rng.below(2) == 0 {
                    1
                } else {
                    1 + rng.below(lines.max(2) - 1)
                };
                let bottom = top + 1 + rng.below(lines - top);
                if rng.below(3) == 0 {
                    "\x1b[r".into()
                } else {
                    format!("\x1b[{top};{bottom}r")
                }
            }
            15 => rng
                .pick(&[
                    "\x1b[0m",
                    "\x1b[1m",
                    "\x1b[4m",
                    "\x1b[7m",
                    "\x1b[31m",
                    "\x1b[44m",
                    "\x1b[38;2;10;20;30m",
                    "\x1b[48;5;200m",
                    "\x1b[39m",
                    "\x1b[49m",
                ])
                .into(),
            16 => rng.pick(&["\x1b[?1049h", "\x1b[?1049l"]).into(),
            17 => rng.pick(&["\x1b[?25l", "\x1b[?25h"]).into(),
            18 => format!("\x1b[{}{}", 1 + rng.below(3), rng.pick(&["S", "T"])),
            19 => format!(
                "\x1b]8;;http://example/{}\x1b\\link\x1b]8;;\x1b\\",
                rng.below(5)
            ),
            20 => rng.pick(&["\x1b[?7l", "\x1b[?7h"]).into(),
            21 => "\x1b#8".into(),
            22 => rng.pick(&["\t", "\x08", "\x08\x08"]).into(),
            23 => format!("\x1b[{}b", 1 + rng.below(5)),
            24 => rng
                .pick(&["\x1b[4h", "\x1b[4l", "\x1b[?6h", "\x1b[?6l"])
                .into(),
            25 => rng.pick(&["\x1b7", "\x1b8"]).into(),
            26 => format!("\x1b[{}{}", 1 + rng.below(3), rng.pick(&["I", "Z"])),
            27 => rng.pick(&["\x1bc", "\x1b[!p"]).into(),
            28 => rng
                .pick(&["\x1b[?47h", "\x1b[?47l", "\x1b[?1047h", "\x1b[?1047l"])
                .into(),
            _ => rng
                .pick(&["\x1b[?1048h", "\x1b[?1048l", "\x1bH", "\x1b[g", "\x1b[3g"])
                .into(),
        };
        bytes.push_str(&op);
    }
    parser.advance(term, bytes.as_bytes());
    bytes.escape_debug().to_string()
}

/// The resident copy a frontend keeps across frames.
#[derive(Default)]
struct Snapshot {
    rows: Vec<Row<Square>>,
    styles: Vec<crate::crosswords::style::Style>,
    extras: rustc_hash::FxHashMap<u16, crate::crosswords::square::Extras>,
}

impl Snapshot {
    fn take(&mut self, term: &mut Crosswords<VoidListener>, damage: &TerminalDamage) {
        let columns = term.columns();
        term.snapshot_visible(
            damage,
            columns,
            &mut self.rows,
            &mut self.styles,
            &mut self.extras,
        );
    }
}

fn cells(rows: &[Row<Square>]) -> Vec<Vec<Square>> {
    rows.iter().map(|row| row.inner.clone()).collect()
}

#[test]
fn an_incremental_snapshot_matches_a_fresh_one_after_random_bursts() {
    for seed in 1..=200u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut term = Crosswords::new(
            CrosswordsSize::new(12, 5),
            CursorShape::Block,
            VoidListener {},
            crate::event::WindowId::from(0),
            0,
            40,
        );
        let mut parser = Processor::default();
        let mut resident = Snapshot::default();
        let mut recent: std::collections::VecDeque<String> = Default::default();
        let mut previous: Vec<Vec<Square>> = Vec::new();

        for burst in 0..400 {
            recent.push_back(random_burst(&mut term, &mut parser, &mut rng));
            if recent.len() > 4 {
                recent.pop_front();
            }

            // What the burst itself marked, before anything consumes it.
            let full_before = term.is_fully_damaged();
            let offset = term.display_offset() as i32;
            let screen_lines = term.grid.screen_lines() as i32;
            let dirty_before: Vec<bool> = (0..screen_lines)
                .map(|y| term.grid[Line(y - offset)].dirty)
                .collect();

            // The frontends' order: peek, consume, copy.
            let peeked = term.peek_damage_event();
            let damage = peeked.unwrap_or(TerminalDamage::Noop);
            term.reset_damage();
            resident.take(&mut term, &damage);

            let mut fresh = Snapshot::default();
            fresh.take(&mut term, &TerminalDamage::Full);

            let context = || {
                format!(
                    "seed {seed}, burst {burst}, damage {damage:?}, last bursts {recent:?}"
                )
            };

            // A burst that changed what is on screen must be one the reader
            // announces: the copy above refreshes dirty rows even on a quiet
            // frame, but the renderer is woken only when the peek says so.
            let fresh_cells = cells(&fresh.rows);
            if fresh_cells != previous {
                assert!(
                    peeked.is_some(),
                    "the screen changed and no damage was reported: {}",
                    context()
                );
            }
            // Every row that changed carried its own mark, or the frame was
            // full.
            for (y, row) in fresh_cells.iter().enumerate() {
                if previous.get(y) != Some(row) {
                    assert!(
                        full_before || dirty_before[y],
                        "row {y} changed without a mark: {}",
                        context()
                    );
                }
            }
            previous = fresh_cells;

            assert_eq!(resident.rows.len(), fresh.rows.len(), "{}", context());
            for (y, (kept, new)) in resident.rows.iter().zip(&fresh.rows).enumerate() {
                assert_eq!(kept.inner, new.inner, "row {y} cells: {}", context());
                // The row flags are hints that let the renderer skip a scan.
                // A set flag over nothing is harmless; a clear one over a cell
                // that needs the scan is not.
                let has_extras = |row: &Row<Square>| {
                    row.inner
                        .iter()
                        .any(|cell| !cell.is_bg_only() && cell.extras_id().is_some())
                };
                let has_placeholder = |row: &Row<Square>| {
                    row.inner.iter().any(|cell| {
                        matches!(
                            cell.content_tag(),
                            crate::crosswords::square::ContentTag::Codepoint
                        ) && cell.c() == '\u{10EEEE}'
                    })
                };
                assert!(
                    kept.has_extras || !has_extras(new),
                    "row {y} lost its extras flag: {}",
                    context()
                );
                assert!(
                    kept.kitty_virtual_placeholder || !has_placeholder(new),
                    "row {y} lost its placeholder flag: {}",
                    context()
                );
            }
            // The resident extras must resolve everything the rows reference,
            // to what a fresh copy resolves it to.
            for (id, extra) in &fresh.extras {
                assert_eq!(
                    resident.extras.get(id).map(|e| format!("{e:?}")),
                    Some(format!("{extra:?}")),
                    "extras {id}: {}",
                    context()
                );
            }
        }
    }
}

/// A mark appended to a cell that already carries marks changes the cell's
/// extras slot in place and no cell word. The renderer refreshes the extras of
/// the rows the terminal marks, so the row has to be marked.
#[test]
fn a_late_combining_mark_reaches_the_resident_snapshot() {
    let mut term = Crosswords::new(
        CrosswordsSize::new(12, 3),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = Processor::default();
    parser.advance(&mut term, "e\u{301}".as_bytes());
    let mut resident = Snapshot::default();
    resident.take(&mut term, &TerminalDamage::Full);
    term.reset_damage();

    // A later burst stacks a second mark on the same cell.
    parser.advance(&mut term, "\u{323}".as_bytes());
    let damage = term.peek_damage_event();
    assert_eq!(damage, Some(TerminalDamage::Partial));
    term.reset_damage();
    resident.take(&mut term, &damage.unwrap());

    let id = resident.rows[0].inner[0]
        .extras_id()
        .expect("a marked cell");
    assert_eq!(
        resident.extras[&id].zerowidth,
        ['\u{301}', '\u{323}'],
        "the resident copy has both marks"
    );
}

/// A tab on the last column writes the tab character into an empty cell and
/// leaves the cursor where it is. The cursor move is what normally marks a row
/// for such a write, so the write has to mark it itself.
#[test]
fn a_tab_on_the_last_column_is_damage() {
    let mut term = Crosswords::new(
        CrosswordsSize::new(8, 3),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = Processor::default();
    parser.advance(&mut term, b"\x1b[1;8H");
    assert_eq!(term.grid.cursor.pos.col, Column(7));
    term.reset_damage();
    assert_eq!(term.peek_damage_event(), None);

    parser.advance(&mut term, b"\t");

    assert_eq!(
        term.grid.cursor.pos.col,
        Column(7),
        "the cursor does not move"
    );
    assert_eq!(term.grid[Line(0)][Column(7)].c(), '\t');
    assert_eq!(term.peek_damage_event(), Some(TerminalDamage::Partial));
}

fn text(rows: &[Row<Square>]) -> Vec<String> {
    rows.iter()
        .map(|row| row.inner.iter().map(|cell| cell.c()).collect::<String>())
        .map(|line| line.trim_end_matches(['\0', ' ']).to_string())
        .collect()
}

/// A scroll in a region anchored at the top goes through history, so a viewport
/// scrolled back grows its offset and keeps showing the same scrollback rows.
/// The fixed rows below the region keep their grid index and so move down the
/// screen without changing: the region's damage does not cover them, so the
/// frame must be full.
#[test]
fn a_top_anchored_region_scroll_in_a_scrolled_viewport_is_full_damage() {
    let mut term = Crosswords::new(
        CrosswordsSize::new(12, 5),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        40,
    );
    let mut parser = Processor::default();
    for i in 0..9 {
        parser.advance(&mut term, format!("L{i}\r\n").as_bytes());
    }
    parser.advance(&mut term, b"Lx");
    term.scroll_display(Scroll::Delta(1));
    assert_eq!(term.display_offset(), 1);
    term.reset_damage();
    let mut resident = Snapshot::default();
    resident.take(&mut term, &TerminalDamage::Full);
    assert_eq!(text(&resident.rows), ["L4", "L5", "L6", "L7", "L8"]);

    // Region rows 1 to 2, fixed rows 3 to 5; a linefeed at the region's bottom
    // scrolls it.
    parser.advance(&mut term, b"\x1b[1;2r\x1b[2;1H\n");
    assert_eq!(term.display_offset(), 2, "the pin absorbed the scroll");
    let peeked = term.peek_damage_event();
    assert_eq!(peeked, Some(TerminalDamage::Full));

    term.reset_damage();
    resident.take(&mut term, &peeked.unwrap());
    let mut fresh = Snapshot::default();
    fresh.take(&mut term, &TerminalDamage::Full);
    // The scrollback rows stay, the region shows its new blank row, and the
    // fixed row below it moved down by one.
    assert_eq!(text(&fresh.rows), ["L4", "L5", "L6", "", "L7"]);
    assert_eq!(
        text(&resident.rows),
        text(&fresh.rows),
        "the kept snapshot is current"
    );
}

/// A reverse index inside a scroll region moves only the region's rows, so
/// only they are damaged; the full screen still coalesces into full damage.
#[test]
fn a_region_scroll_down_damages_only_the_region() {
    let mut term = Crosswords::new(
        CrosswordsSize::new(4, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = Processor::default();
    parser.advance(&mut term, b"\x1b[2;3r\x1b[2;1H");
    term.reset_damage();
    for row in 0..term.grid.screen_lines() as i32 {
        term.grid[Line(row)].dirty = false;
    }

    parser.advance(&mut term, b"\x1bM");
    assert_eq!(term.peek_damage_event(), Some(TerminalDamage::Partial));
    assert!(!term.grid[Line(0)].dirty);
    assert!(term.grid[Line(1)].dirty);
    assert!(term.grid[Line(2)].dirty);
    assert!(!term.grid[Line(3)].dirty);

    parser.advance(&mut term, b"\x1b[r\x1b[1;1H");
    term.reset_damage();
    parser.advance(&mut term, b"\x1bM");
    assert_eq!(term.peek_damage_event(), Some(TerminalDamage::Full));
}
