//! What the cold-capture benchmark measures and how it reads a measurement
//! process's report. It lives apart from the benchmark's process handling so
//! `tests/capture_cold_model.rs` can check that both strategies capture the same
//! pane and that a malformed report is rejected, without starting any process.

use std::hint::black_box;
use std::time::Duration;

use rio_vt::ansi::CursorShape;
use rio_vt::crosswords::archive::{CaptureBuffers, DisplayCapture, MAX_CELLS, MAX_LINES};
use rio_vt::crosswords::grid::row::Row;
use rio_vt::crosswords::grid::Dimensions;
use rio_vt::crosswords::pos::Line;
use rio_vt::crosswords::square::Square;
use rio_vt::crosswords::{Crosswords, CrosswordsSize};
use rio_vt::event::{VoidListener, WindowId};
use rio_vt::performer::handler::Processor;

pub const COLUMNS: usize = 120;
pub const SCREEN_LINES: usize = 40;
/// Larger than the last-level cache of any hosted or desktop CPU in use.
pub const EVICTION_BYTES: usize = 128 * 1024 * 1024;
const CACHE_LINE: usize = 64;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// What `Crosswords::capture_display` does: one buffer for every row.
    SingleBuffer,
    /// What it replaced: one cloned `Row` allocation per line.
    PerRowClones,
    /// What the recovery worker does: the single buffer, with its pages mapped
    /// before the terminal lock is taken, so only the copy is timed.
    Prefaulted,
}

impl Strategy {
    pub const ALL: [Strategy; 3] = [
        Strategy::SingleBuffer,
        Strategy::PerRowClones,
        Strategy::Prefaulted,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Strategy::SingleBuffer => "single_buffer",
            Strategy::PerRowClones => "per_row_clones",
            Strategy::Prefaulted => "prefaulted_buffer",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|strategy| strategy.name() == text)
    }
}

pub fn full_pane() -> Crosswords<VoidListener> {
    let mut source = Crosswords::new(
        CrosswordsSize::new(COLUMNS, SCREEN_LINES),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        MAX_LINES + SCREEN_LINES,
    );
    let mut parser = Processor::default();
    for line in 0..(MAX_LINES + 200) {
        let text = format!(
            "\x1b[3{}mline-{line:05}\x1b[0m the quick brown fox jumps over the lazy dog 0123456789 \x1b[1;4{}mlorem ipsum\x1b[0m\r\n",
            line % 8,
            line % 7
        );
        parser.advance(&mut source, text.as_bytes());
    }
    source
}

/// Touch every cache line of a buffer larger than the last-level cache, so
/// the pane's rows and the capture's code start the timed step out of cache,
/// as they do after ten idle seconds.
pub fn evict_caches() {
    let mut buffer = vec![0_u8; EVICTION_BYTES];
    let mut offset = 0;
    while offset < buffer.len() {
        buffer[offset] = buffer[offset].wrapping_add(1);
        offset += CACHE_LINE;
    }
    black_box(&buffer);
}

/// What one capture holds. The caller drops it after the clock stops: freeing
/// the buffers is the recovery worker's cost, not the lock-held copy.
pub enum Captured {
    SingleBuffer(DisplayCapture),
    PerRowClones(Vec<Row<Square>>),
}

/// Work a strategy does before it takes the lock, so the caller can keep it
/// outside the timed step.
pub fn prepare(
    strategy: Strategy,
    source: &Crosswords<VoidListener>,
) -> Option<CaptureBuffers> {
    match strategy {
        Strategy::Prefaulted => Some(CaptureBuffers::prefaulted(
            source.capture_plan(black_box(MAX_CELLS)),
        )),
        Strategy::SingleBuffer | Strategy::PerRowClones => None,
    }
}

pub fn capture(
    strategy: Strategy,
    source: &Crosswords<VoidListener>,
    prepared: Option<CaptureBuffers>,
) -> Captured {
    match strategy {
        Strategy::SingleBuffer => {
            Captured::SingleBuffer(source.capture_display(black_box(MAX_CELLS)))
        }
        Strategy::Prefaulted => Captured::SingleBuffer(
            source
                .capture_display_into(black_box(MAX_CELLS), prepared.unwrap_or_default()),
        ),
        Strategy::PerRowClones => {
            let end = source.grid.screen_lines() as i32;
            Captured::PerRowClones(
                ((end - MAX_LINES as i32)..end)
                    .map(|line| {
                        let mut row = source.grid[Line(line)].clone();
                        row.inner.truncate(COLUMNS);
                        row
                    })
                    .collect(),
            )
        }
    }
}

impl Captured {
    /// Rows the capture holds, checked after the clock has stopped.
    pub fn verified_rows(self) -> usize {
        match self {
            Captured::SingleBuffer(capture) => capture.into_archive().rows.len(),
            Captured::PerRowClones(rows) => rows.len(),
        }
    }
}

pub struct Sample {
    pub first: Duration,
    pub second: Duration,
    pub steady: Duration,
}

pub fn parse_sample(output: &str) -> Result<Sample, String> {
    let field = |name: &str| -> Result<Duration, String> {
        output
            .split_whitespace()
            .find_map(|part| part.strip_prefix(name))
            .and_then(|digits| digits.parse::<u64>().ok())
            .map(Duration::from_nanos)
            .ok_or_else(|| format!("a measurement process did not report {name}"))
    };
    Ok(Sample {
        first: field("first_ns=")?,
        second: field("second_ns=")?,
        steady: field("steady_ns=")?,
    })
}

pub fn median(values: &[Duration]) -> Duration {
    let mut ordered = values.to_vec();
    ordered.sort();
    ordered[ordered.len() / 2]
}

pub fn percentile_90(values: &[Duration]) -> Duration {
    let mut ordered = values.to_vec();
    ordered.sort();
    ordered[(ordered.len() * 9).div_ceil(10).saturating_sub(1)]
}
