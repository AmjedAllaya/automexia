//! Private device status reports (DECDSR, `CSI ? Ps n`).
//!
//! Besides the plain cursor position, DEC terminals answer a handful of status
//! questions: is a printer attached, are user-defined keys locked, what keyboard
//! is this. Programs that probe a terminal (curses libraries, test suites,
//! `vttest`) send them and wait for the reply, so staying silent costs them a
//! timeout. Almost every reply is a fixed string because the question is about
//! hardware or a feature a PTY terminal does not have; this module holds those
//! strings so they are written down once and tested without a terminal.
//!
//! The replies that depend on terminal state (`CSI ? 6 n`, the extended cursor
//! position, and the colour scheme) live with the state they report.

/// A private status request whose reply never changes.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum FixedStatus {
    /// `CSI ? 15 n`: printer status.
    Printer,
    /// `CSI ? 25 n`: user-defined key status.
    UserDefinedKeys,
    /// `CSI ? 26 n`: keyboard status.
    Keyboard,
    /// `CSI ? 55 n`: locator status.
    Locator,
    /// `CSI ? 56 n`: locator type.
    LocatorType,
    /// `CSI ? 62 n`: macro space (DECMSR).
    MacroSpace,
    /// `CSI ? 75 n`: data integrity.
    DataIntegrity,
    /// `CSI ? 85 n`: multiple-session configuration.
    MultipleSessions,
}

impl FixedStatus {
    /// The request for a `CSI ? Ps n` parameter, if it is one of these.
    pub fn from_request(request: usize) -> Option<Self> {
        Some(match request {
            15 => Self::Printer,
            25 => Self::UserDefinedKeys,
            26 => Self::Keyboard,
            55 => Self::Locator,
            56 => Self::LocatorType,
            62 => Self::MacroSpace,
            75 => Self::DataIntegrity,
            85 => Self::MultipleSessions,
            _ => return None,
        })
    }

    /// The bytes to write back to the program.
    pub fn report(self) -> &'static str {
        match self {
            // No printer is attached.
            Self::Printer => "\x1b[?13n",
            // Locked: DECUDK is not supported, so keys cannot be redefined.
            Self::UserDefinedKeys => "\x1b[?21n",
            // The terminal's primary attributes claim conformance level 2, whose
            // keyboard report is a single parameter: language unknown (0).
            Self::Keyboard => "\x1b[?27;0n",
            // No locator device: DEC locator mode (DECELR) is not supported.
            Self::Locator => "\x1b[?50n",
            // Locator type unknown.
            Self::LocatorType => "\x1b[?57;0n",
            // DECMSR: zero bytes of macro space, as DECDMAC is not supported.
            Self::MacroSpace => "\x1b[0*{",
            // A PTY cannot corrupt data in transit: no communication errors.
            Self::DataIntegrity => "\x1b[?70n",
            // Not configured for multiple sessions.
            Self::MultipleSessions => "\x1b[?83n",
        }
    }
}

/// The DECCKSR reply to `CSI ? 63 ; Pid n`: a memory checksum for request `id`.
///
/// The checksum covers macro memory, which this terminal does not have, so it is
/// always zero. The id is echoed back so a program can match the reply to its
/// request.
pub fn memory_checksum_report(id: u16) -> String {
    format!("\x1bP{id}!~0000\x1b\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [FixedStatus; 8] = [
        FixedStatus::Printer,
        FixedStatus::UserDefinedKeys,
        FixedStatus::Keyboard,
        FixedStatus::Locator,
        FixedStatus::LocatorType,
        FixedStatus::MacroSpace,
        FixedStatus::DataIntegrity,
        FixedStatus::MultipleSessions,
    ];

    #[test]
    fn every_request_maps_to_its_own_status() {
        let requests = [15, 25, 26, 55, 56, 62, 75, 85];
        for (request, expected) in requests.into_iter().zip(ALL) {
            assert_eq!(FixedStatus::from_request(request), Some(expected));
        }
    }

    #[test]
    fn requests_with_state_dependent_replies_are_not_fixed() {
        // 5 and 6 are the plain reports, 6 also being DECXCPR when private,
        // 63 carries an id, and 996 is the colour scheme.
        for request in [0, 1, 5, 6, 63, 996, 997, usize::MAX] {
            assert_eq!(FixedStatus::from_request(request), None, "{request}");
        }
    }

    #[test]
    fn replies_are_complete_control_sequences() {
        for status in ALL {
            let report = status.report();
            assert!(report.starts_with("\x1b["), "{status:?}");
            // One final byte, no embedded controls beyond the introducer.
            assert!(
                report[2..].bytes().all(|b| (0x20..0x7f).contains(&b)),
                "{status:?} {report:?}"
            );
            let last = report.as_bytes()[report.len() - 1];
            assert!((0x40..=0x7e).contains(&last), "{status:?} {report:?}");
        }
    }

    #[test]
    fn replies_are_pairwise_distinct() {
        for (i, a) in ALL.iter().enumerate() {
            for b in &ALL[i + 1..] {
                assert_ne!(a.report(), b.report(), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_reports_say_nothing_is_attached() {
        assert_eq!(FixedStatus::Printer.report(), "\x1b[?13n");
        assert_eq!(FixedStatus::UserDefinedKeys.report(), "\x1b[?21n");
        assert_eq!(FixedStatus::Locator.report(), "\x1b[?50n");
        assert_eq!(FixedStatus::DataIntegrity.report(), "\x1b[?70n");
        assert_eq!(FixedStatus::MacroSpace.report(), "\x1b[0*{");
    }

    #[test]
    fn the_checksum_report_echoes_the_request_id() {
        assert_eq!(memory_checksum_report(0), "\x1bP0!~0000\x1b\\");
        assert_eq!(memory_checksum_report(7), "\x1bP7!~0000\x1b\\");
        assert_eq!(memory_checksum_report(u16::MAX), "\x1bP65535!~0000\x1b\\");
    }
}
