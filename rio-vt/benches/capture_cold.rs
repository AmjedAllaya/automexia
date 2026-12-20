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

#[path = "capture_cold/model.rs"]
mod model;

use std::hint::black_box;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use model::{
    capture, evict_caches, full_pane, median, parse_sample, percentile_90, prepare,
    Sample, Strategy, COLUMNS,
};
use rio_vt::crosswords::archive::MAX_LINES;

const CHILD_MARKER: &str = "AUTOMEXIA_CAPTURE_COLD_CHILD";
const FULL_SAMPLES: usize = 15;
/// Captures per process. The last four give the steady state.
const CAPTURES: usize = 8;
const STEADY_FROM: usize = 4;
const SMOKE_SAMPLES: usize = 1;
const CHILD_DEADLINE: Duration = Duration::from_secs(120);
const MAX_CHILD_OUTPUT: usize = 4096;

/// One fresh process: build, evict, then time a series of captures.
fn child(strategy: Strategy) {
    let source = full_pane();
    evict_caches();
    let mut times = Vec::with_capacity(CAPTURES);
    let mut last = None;
    for _ in 0..CAPTURES {
        // The recovery worker has dropped the previous capture by the next cycle.
        drop(last.take());
        // Whatever a strategy does before it takes the lock is not timed.
        let prepared = prepare(strategy, &source);
        let started = Instant::now();
        let captured = black_box(capture(strategy, &source, prepared));
        times.push(started.elapsed());
        last = Some(captured);
    }
    let last = last.expect("at least one capture ran");
    assert_eq!(
        last.verified_rows(),
        MAX_LINES,
        "the fixture must fill the budget"
    );
    let steady = median(&times[STEADY_FROM..]);
    println!(
        "first_ns={} second_ns={} steady_ns={}",
        times[0].as_nanos(),
        times[1].as_nanos(),
        steady.as_nanos()
    );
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
    let mut first: [Vec<Duration>; Strategy::ALL.len()] = Default::default();
    let mut second: [Vec<Duration>; Strategy::ALL.len()] = Default::default();
    let mut steady: [Vec<Duration>; Strategy::ALL.len()] = Default::default();
    // Interleaved, so drift on a shared machine reaches every strategy alike.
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
    let first_of = |wanted: Strategy| -> f64 {
        Strategy::ALL
            .into_iter()
            .position(|strategy| strategy == wanted)
            .map_or(0.0, |index| milliseconds(median(&first[index])))
    };
    let single = first_of(Strategy::SingleBuffer);
    let clones = first_of(Strategy::PerRowClones);
    let prefaulted = first_of(Strategy::Prefaulted);
    println!(
        "\nFirst capture under the lock: the single buffer takes {single:.2} ms, the per-row \
         clones {clones:.2} ms ({:.1}x) and the single buffer with its pages mapped beforehand \
         {prefaulted:.2} ms ({:.1}x faster than the single buffer).",
        clones / single.max(f64::MIN_POSITIVE),
        single / prefaulted.max(f64::MIN_POSITIVE),
    );
}
