// Cold first-capture cost of the session-recovery snapshot.
//
// The `display_capture` group in `vt_input.rs` repeats one capture on warm
// CPU caches and a warm allocator, so it shows the best a capture can do. A
// real checkpoint is different: it runs every ten seconds on a pane that has
// sat idle in between, the pane's rows are no longer in the CPU caches, and the
// buffer that the capture fills is fresh memory that the operating system has to
// map and zero as it is touched. How much of that page-fault cost comes back
// on later captures depends on the allocator, so the first capture of a
// process is the one number that holds on every platform.
//
// Each sample therefore runs in a fresh child process, which is this same
// binary started again with a marker in its environment. The child builds the
// pane, evicts the CPU caches by walking a buffer larger than any last-level
// cache, then times a series of identical captures: the first (cold), the
// second, and the steady state once the allocator has recycled the buffer.
// The parent interleaves the strategies, so one run on one machine shows them
// side by side. Nothing here gates: shared runners are too noisy for an
// absolute budget, so the table is evidence to read.
//
// `cargo bench -p rio-vt --bench capture_cold` takes the full sample count;
// `cargo test --benches` runs the same code once with a tiny sample so the
// benchmark cannot silently stop compiling or running.

use std::hint::black_box;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rio_vt::ansi::CursorShape;
use rio_vt::crosswords::archive::{DisplayCapture, MAX_CELLS, MAX_LINES};
use rio_vt::crosswords::grid::row::Row;
use rio_vt::crosswords::grid::Dimensions;
use rio_vt::crosswords::pos::Line;
use rio_vt::crosswords::square::Square;
use rio_vt::crosswords::{Crosswords, CrosswordsSize};
use rio_vt::event::{VoidListener, WindowId};
use rio_vt::performer::handler::Processor;

const COLUMNS: usize = 120;
const SCREEN_LINES: usize = 40;
const CHILD_MARKER: &str = "AUTOMEXIA_CAPTURE_COLD_CHILD";
/// Larger than the last-level cache of any hosted or desktop CPU in use.
const EVICTION_BYTES: usize = 128 * 1024 * 1024;
const CACHE_LINE: usize = 64;
const FULL_SAMPLES: usize = 15;
/// Captures per process. The last four give the steady state.
const CAPTURES: usize = 8;
const STEADY_FROM: usize = 4;
const SMOKE_SAMPLES: usize = 1;
const CHILD_DEADLINE: Duration = Duration::from_secs(120);
const MAX_CHILD_OUTPUT: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Strategy {
    /// What `Crosswords::capture_display` does: one buffer for every row.
    SingleBuffer,
    /// What it replaced: one cloned `Row` allocation per line.
    PerRowClones,
}

impl Strategy {
    const ALL: [Strategy; 2] = [Strategy::SingleBuffer, Strategy::PerRowClones];

    fn name(self) -> &'static str {
        match self {
            Strategy::SingleBuffer => "single_buffer",
            Strategy::PerRowClones => "per_row_clones",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|strategy| strategy.name() == text)
    }
}

fn full_pane() -> Crosswords<VoidListener> {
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
fn evict_caches() {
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
enum Captured {
    SingleBuffer(DisplayCapture),
    PerRowClones(Vec<Row<Square>>),
}

fn capture(strategy: Strategy, source: &Crosswords<VoidListener>) -> Captured {
    match strategy {
        Strategy::SingleBuffer => {
            Captured::SingleBuffer(source.capture_display(black_box(MAX_CELLS)))
        }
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
    fn verified_rows(self) -> usize {
        match self {
            Captured::SingleBuffer(capture) => capture.into_archive().rows.len(),
            Captured::PerRowClones(rows) => rows.len(),
        }
    }
}

/// One fresh process: build, evict, then time a series of captures.
fn child(strategy: Strategy) {
    let source = full_pane();
    evict_caches();
    let mut times = Vec::with_capacity(CAPTURES);
    let mut last = None;
    for _ in 0..CAPTURES {
        // The recovery worker has dropped the previous capture by the next cycle.
        drop(last.take());
        let started = Instant::now();
        let captured = black_box(capture(strategy, &source));
        times.push(started.elapsed());
        last = Some(captured);
    }
    let last = last.expect("at least one capture ran");
    assert_eq!(last.verified_rows(), MAX_LINES, "the fixture must fill the budget");
    let steady = median(&times[STEADY_FROM..]);
    println!(
        "first_ns={} second_ns={} steady_ns={}",
        times[0].as_nanos(),
        times[1].as_nanos(),
        steady.as_nanos()
    );
}

struct Sample {
    first: Duration,
    second: Duration,
    steady: Duration,
}

fn run_child(strategy: Strategy) -> Result<Sample, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut process = Command::new(executable)
        .env(CHILD_MARKER, strategy.name())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + CHILD_DEADLINE;
    let status = loop {
        match process.try_wait().map_err(|error| error.to_string())? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = process.kill();
                let _ = process.wait();
                return Err("a measurement process passed its deadline".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let mut output = String::new();
    if let Some(stdout) = process.stdout.take() {
        stdout
            .take(MAX_CHILD_OUTPUT as u64)
            .read_to_string(&mut output)
            .map_err(|error| error.to_string())?;
    }
    if !status.success() {
        return Err(format!("a measurement process failed with {status}"));
    }
    parse_sample(&output)
}

fn parse_sample(output: &str) -> Result<Sample, String> {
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

fn median(values: &[Duration]) -> Duration {
    let mut ordered = values.to_vec();
    ordered.sort();
    ordered[ordered.len() / 2]
}

fn percentile_90(values: &[Duration]) -> Duration {
    let mut ordered = values.to_vec();
    ordered.sort();
    ordered[(ordered.len() * 9).div_ceil(10).saturating_sub(1)]
}

fn milliseconds(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

fn main() {
    if let Some(strategy) = std::env::var(CHILD_MARKER)
        .ok()
        .and_then(|name| Strategy::parse(&name))
    {
        child(strategy);
        return;
    }
    // `cargo bench` passes `--bench`; `cargo test --benches` passes nothing.
    let full = std::env::args().any(|argument| argument == "--bench");
    let samples = if full { FULL_SAMPLES } else { SMOKE_SAMPLES };
    let mut first: [Vec<Duration>; 2] = Default::default();
    let mut second: [Vec<Duration>; 2] = Default::default();
    let mut steady: [Vec<Duration>; 2] = Default::default();
    // Interleaved, so drift on a shared machine reaches both strategies alike.
    for _ in 0..samples {
        for (index, strategy) in Strategy::ALL.into_iter().enumerate() {
            match run_child(strategy) {
                Ok(sample) => {
                    first[index].push(sample.first);
                    second[index].push(sample.second);
                    steady[index].push(sample.steady);
                }
                Err(error) => {
                    eprintln!("capture_cold: {error}");
                    std::process::exit(1);
                }
            }
        }
    }
    println!(
        "Recovery capture of a full pane ({MAX_LINES} lines, {COLUMNS} columns), time under \
         the terminal lock, {samples} fresh processes per strategy:\n"
    );
    println!(
        "| Strategy | First median ms | First p90 ms | Second median ms | Steady median ms | \
         First / steady |"
    );
    println!("| --- | ---: | ---: | ---: | ---: | ---: |");
    for (index, strategy) in Strategy::ALL.into_iter().enumerate() {
        let first_median = milliseconds(median(&first[index]));
        let steady_median = milliseconds(median(&steady[index]));
        println!(
            "| {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.1}x |",
            strategy.name(),
            first_median,
            milliseconds(percentile_90(&first[index])),
            milliseconds(median(&second[index])),
            steady_median,
            first_median / steady_median.max(f64::MIN_POSITIVE),
        );
    }
    let single = milliseconds(median(&first[0]));
    let clones = milliseconds(median(&first[1]));
    println!(
        "\nFirst capture: the single buffer takes {single:.2} ms and the per-row clones \
         {clones:.2} ms ({:.1}x).",
        clones / single.max(f64::MIN_POSITIVE),
    );
}
