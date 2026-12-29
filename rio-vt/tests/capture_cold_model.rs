//! The cold-capture benchmark compares two ways of capturing a pane and reads a
//! report from each measurement process. A comparison is only worth reading if
//! both ways capture the same pane, and a report that is cut off or malformed
//! must stop the benchmark instead of turning into a zero. These tests run the
//! benchmark's own model module, with no child process.
#[allow(dead_code, reason = "the test drives only part of the benchmark model")]
#[path = "../benches/capture_cold/model.rs"]
mod model;

use model::{capture, full_pane, median, parse_sample, percentile_90, prepare, Strategy};
use rio_vt::crosswords::archive::MAX_LINES;
use std::time::Duration;

fn nanos(values: &[u64]) -> Vec<Duration> {
    values.iter().copied().map(Duration::from_nanos).collect()
}

#[test]
fn both_strategies_capture_the_whole_line_budget_of_the_same_pane() {
    let pane = full_pane();
    for strategy in Strategy::ALL {
        assert_eq!(
            capture(strategy, &pane, prepare(strategy, &pane)).verified_rows(),
            MAX_LINES,
            "{} must capture a full pane so the strategies compare like with like",
            strategy.name()
        );
    }
}

#[test]
fn a_strategy_is_found_by_its_reported_name_and_by_nothing_else() {
    for strategy in Strategy::ALL {
        assert!(Strategy::parse(strategy.name()).is_some_and(|found| found == strategy));
    }
    for unknown in [
        "",
        "single",
        "SINGLE_BUFFER",
        "single_buffer ",
        "per_row_clones\n",
    ] {
        assert!(Strategy::parse(unknown).is_none(), "{unknown:?}");
    }
}

#[test]
fn a_complete_report_is_read_in_nanoseconds() {
    let sample =
        parse_sample("first_ns=4330000 second_ns=3510000 steady_ns=790000\n").unwrap();
    assert_eq!(sample.first, Duration::from_nanos(4_330_000));
    assert_eq!(sample.second, Duration::from_nanos(3_510_000));
    assert_eq!(sample.steady, Duration::from_nanos(790_000));
    // Other output around the report does not matter and the field order is free.
    let shuffled =
        parse_sample("warning: noise\nsteady_ns=3 first_ns=1 second_ns=2\n").unwrap();
    assert_eq!(
        (shuffled.first, shuffled.second, shuffled.steady),
        (
            Duration::from_nanos(1),
            Duration::from_nanos(2),
            Duration::from_nanos(3)
        )
    );
}

#[test]
fn a_truncated_or_malformed_report_is_an_error_naming_the_missing_field() {
    for (report, missing) in [
        ("", "first_ns="),
        ("first_ns=1 second_ns=2", "steady_ns="),
        ("second_ns=2 steady_ns=3", "first_ns="),
        ("first_ns=1 second_ns= steady_ns=3", "second_ns="),
        ("first_ns=-1 second_ns=2 steady_ns=3", "first_ns="),
        ("first_ns=1.5 second_ns=2 steady_ns=3", "first_ns="),
        ("first_ns=abc second_ns=2 steady_ns=3", "first_ns="),
        (
            "first_ns=99999999999999999999999 second_ns=2 steady_ns=3",
            "first_ns=",
        ),
    ] {
        let error = parse_sample(report)
            .err()
            .unwrap_or_else(|| panic!("{report:?} was accepted"));
        assert!(error.contains(missing), "{report:?} reported {error:?}");
    }
}

#[test]
fn the_median_and_the_ninetieth_percentile_ignore_input_order() {
    assert_eq!(median(&nanos(&[9, 1, 5, 3, 7])), Duration::from_nanos(5));
    assert_eq!(median(&nanos(&[42])), Duration::from_nanos(42));
    let fifteen = nanos(&[15, 3, 9, 1, 12, 6, 14, 2, 8, 5, 11, 4, 13, 7, 10]);
    assert_eq!(percentile_90(&fifteen), Duration::from_nanos(14));
    assert_eq!(percentile_90(&nanos(&[42])), Duration::from_nanos(42));
}
