#!/usr/bin/env python3
"""Tests for the esctest conformance runner."""

from __future__ import annotations

import os
import stat
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import esctest_report as report  # noqa: E402

LOG_WITH_FAILURES = """\
Run test: DECSTRTests.test_DECSTR_CursorState
Passed.

*** 123 tests passed, 4 known bugs, 3 TESTS FAILED ***
Failing tests:
CUPTests.test_CUP_DefaultParams
DECSTRTests.test_DECSTR_IRM
DECSTRTests.test_DECSTR_DECOM

Logs:
noise
"""

LOG_CLEAN = "*** 10 tests passed, 0 known bugs, 0 tests failed ***\n"

# A stand-in for esctest: it asks the terminal for a cursor report the way the
# real suite does, waits for the answer, and writes a tally to its log.
FAKE_ESCTEST = textwrap.dedent(
    """\
    import sys, tty, select, os
    log = [a.split("=", 1)[1] for a in sys.argv if a.startswith("--logfile=")][0]
    tty.setraw(0)
    os.write(1, b"ping")
    ready, _, _ = select.select([0], [], [], 5)
    answer = os.read(0, 16) if ready else b""
    with open(log, "w") as out:
        if answer == b"pong":
            out.write("*** 7 tests passed, 1 known bug, 2 TESTS FAILED ***\\n")
            out.write("Failing tests:\\nAlphaTests.test_one\\nAlphaTests.test_two\\n")
        else:
            out.write("terminal never answered: %r\\n" % answer)
    """
)

FAKE_TERMINAL = textwrap.dedent(
    """\
    import sys, os
    data = os.read(0, 16)
    if data == b"ping":
        os.write(1, b"pong")
    while os.read(0, 4096):
        pass
    """
)


class ParseLogTests(unittest.TestCase):
    def test_failures_are_listed_by_name(self) -> None:
        tally = report.parse_log(LOG_WITH_FAILURES)
        self.assertEqual(tally, report.Tally(123, 4, 3, (
            "CUPTests.test_CUP_DefaultParams",
            "DECSTRTests.test_DECSTR_IRM",
            "DECSTRTests.test_DECSTR_DECOM",
        )))

    def test_a_clean_run_has_no_failing_tests(self) -> None:
        self.assertEqual(report.parse_log(LOG_CLEAN), report.Tally(10, 0, 0, ()))

    def test_singular_counts_are_read(self) -> None:
        text = "*** 1 test passed, 1 known bug, 1 TEST FAILED ***\nFailing tests:\nA.test_b\n"
        self.assertEqual(report.parse_log(text), report.Tally(1, 1, 1, ("A.test_b",)))

    def test_no_tally_is_none(self) -> None:
        self.assertIsNone(report.parse_log(""))
        self.assertIsNone(report.parse_log("Traceback (most recent call last):\n"))

    def test_the_last_tally_wins(self) -> None:
        text = LOG_CLEAN + LOG_WITH_FAILURES
        tally = report.parse_log(text)
        assert tally is not None
        self.assertEqual((tally.passed, tally.failed), (123, 3))

    def test_the_failing_list_stops_at_the_first_line_that_is_not_a_test(self) -> None:
        text = (
            "*** 1 test passed, 0 known bugs, 2 TESTS FAILED ***\n"
            "Failing tests:\nA.test_a\nB.test_b\nLogs:\nC.test_c\n"
        )
        tally = report.parse_log(text)
        assert tally is not None
        self.assertEqual(tally.failing, ("A.test_a", "B.test_b"))

    def test_hostile_log_text_is_not_a_test_name(self) -> None:
        text = (
            "*** 1 test passed, 0 known bugs, 1 TEST FAILED ***\n"
            "Failing tests:\n`; rm -rf /`\n"
        )
        tally = report.parse_log(text)
        assert tally is not None
        self.assertEqual(tally.failing, ())


class SummaryTests(unittest.TestCase):
    RESULT = report.RunResult(0, False, 10, 10)

    def test_failures_group_by_class_with_the_largest_first(self) -> None:
        grouped = report.group_failures(
            ("B.test_1", "A.test_1", "A.test_2", "A.test_3", "C.test_1", "B.test_2")
        )
        self.assertEqual(grouped, [("A", 3), ("B", 2), ("C", 1)])

    def test_the_summary_has_the_counts_and_the_classes(self) -> None:
        tally = report.parse_log(LOG_WITH_FAILURES)
        text = report.render_summary(tally, self.RESULT, "abc123")
        self.assertIn("| 123 | 4 | 3 | 130 |", text)
        self.assertIn("`abc123`", text)
        self.assertIn("| `DECSTRTests` | 2 |", text)
        self.assertIn("- `CUPTests.test_CUP_DefaultParams`", text)
        self.assertIn("never fail the build", text)

    def test_a_long_failure_list_is_cut_with_a_pointer_to_the_log(self) -> None:
        names = tuple(f"A.test_{index}" for index in range(report.SUMMARY_FAILURE_LIMIT + 5))
        text = report.render_summary(report.Tally(0, 0, len(names), names), self.RESULT)
        self.assertIn("… and 5 more in the log", text)
        self.assertNotIn(f"A.test_{report.SUMMARY_FAILURE_LIMIT}`", text)

    def test_a_missing_tally_and_a_timeout_are_said_plainly(self) -> None:
        text = report.render_summary(None, report.RunResult(None, True, 0, 0))
        self.assertIn("did not finish in time", text)
        self.assertIn("No tally was found", text)


@unittest.skipUnless(hasattr(os, "openpty"), "needs a pty")
class RelayTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = Path(tempfile.mkdtemp(prefix="esctest-report-test-"))
        self.addCleanup(self._remove)
        (self.directory / "esctest.py").write_text(FAKE_ESCTEST, encoding="utf-8")
        terminal = self.directory / "terminal"
        terminal.write_text(f"#!{sys.executable}\n{FAKE_TERMINAL}", encoding="utf-8")
        terminal.chmod(terminal.stat().st_mode | stat.S_IXUSR)
        self.terminal = terminal

    def _remove(self) -> None:
        for path in sorted(self.directory.rglob("*"), reverse=True):
            path.unlink() if path.is_file() else path.rmdir()
        self.directory.rmdir()

    def test_bytes_cross_in_both_directions(self) -> None:
        log = self.directory / "out.log"
        result = report.relay(
            [sys.executable, "esctest.py", f"--logfile={log}"],
            self.directory,
            [str(self.terminal)],
            30,
        )
        self.assertEqual(result.exit_code, 0)
        self.assertFalse(result.timed_out)
        self.assertEqual(result.to_terminal, 4)
        self.assertEqual(result.from_terminal, 4)
        self.assertIn("7 tests passed", log.read_text(encoding="utf-8"))

    def test_a_run_that_never_finishes_is_stopped(self) -> None:
        (self.directory / "esctest.py").write_text(
            "import time\ntime.sleep(60)\n", encoding="utf-8"
        )
        result = report.relay(
            [sys.executable, "esctest.py"], self.directory, [str(self.terminal)], 0.5
        )
        self.assertTrue(result.timed_out)

    def test_main_writes_the_log_and_the_summary(self) -> None:
        log = self.directory / "copied.log"
        summary = self.directory / "summary.md"
        status = report.main([
            "--esctest-directory", str(self.directory),
            "--terminal", str(self.terminal),
            "--log", str(log),
            "--summary", str(summary),
            "--commit", "deadbeef",
            "--timeout", "30",
        ])
        # Failing tests are reported, not failed on.
        self.assertEqual(status, 0)
        self.assertIn("2 TESTS FAILED", log.read_text(encoding="utf-8"))
        text = summary.read_text(encoding="utf-8")
        self.assertIn("| 7 | 1 | 2 | 10 |", text)
        self.assertIn("`AlphaTests`", text)

    def test_main_fails_when_the_run_leaves_no_tally(self) -> None:
        (self.directory / "esctest.py").write_text("print('nothing')\n", encoding="utf-8")
        status = report.main([
            "--esctest-directory", str(self.directory),
            "--terminal", str(self.terminal),
            "--log", str(self.directory / "copied.log"),
            "--timeout", "30",
        ])
        self.assertEqual(status, 1)

    def test_main_fails_when_the_inputs_are_missing(self) -> None:
        status = report.main([
            "--esctest-directory", str(self.directory / "absent"),
            "--terminal", str(self.terminal),
            "--log", str(self.directory / "copied.log"),
        ])
        self.assertEqual(status, 2)


if __name__ == "__main__":
    unittest.main()
