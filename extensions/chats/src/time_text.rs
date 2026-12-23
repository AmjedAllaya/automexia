//! Reading the dates in exports and writing them for people. Times are shown in
//! UTC, which needs nothing from the computer.

use std::time::{SystemTime, UNIX_EPOCH};

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// Seconds since 1970 of an RFC 3339 time such as `2026-12-01T10:00:00Z`.
pub fn parse(text: &str) -> Option<i64> {
    OffsetDateTime::parse(text, &Rfc3339)
        .ok()
        .map(OffsetDateTime::unix_timestamp)
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0))
}

/// `2026-12-01`, or `-` when there is no time.
pub fn date(seconds: Option<i64>) -> String {
    moment(seconds).map_or_else(
        || "-".to_owned(),
        |at| {
            format!(
                "{:04}-{:02}-{:02}",
                at.year(),
                u8::from(at.month()),
                at.day()
            )
        },
    )
}

/// `2026-12-01 10:00 UTC`, or nothing when there is no time.
pub fn date_time(seconds: Option<i64>) -> Option<String> {
    let at = moment(seconds)?;
    Some(format!(
        "{} {:02}:{:02} UTC",
        date(seconds),
        at.hour(),
        at.minute()
    ))
}

fn moment(seconds: Option<i64>) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(seconds?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_and_written_in_utc() {
        let at = parse("2026-12-01T12:30:05.5+02:00");
        assert_eq!(date(at), "2026-12-01");
        assert_eq!(date_time(at).as_deref(), Some("2026-12-01 10:30 UTC"));
        assert_eq!(parse("yesterday"), None);
        assert_eq!(date(None), "-");
        assert_eq!(date(Some(i64::MAX)), "-");
    }
}
