#!/usr/bin/env python3
"""Run the esctest conformance suite against rio-vt and report what passed.

esctest (https://github.com/ThomasDickey/esctest2, GPL-2.0) drives a terminal
with escape sequences and checks the screen and the replies. It cannot see a
screen, so this runner gives it one without a window: esctest runs on a pty, the
bytes it writes go to ``rio-vt``'s headless ``esctest_terminal`` example, and the
example's replies (cursor position, device attributes, DECRQCRA checksums) are
written back to the pty.

The suite is fetched at a pinned commit by the workflow and is never vendored or
linked into Automexia. This runner only starts it as a separate program, reads
its log, and writes a tally.

It reports and never judges: a failing test is a known gap, not a failed run.
The exit status is nonzero only when the run itself broke, meaning esctest never
started, never finished, or left no tally.
"""

from __future__ import annotations

import argparse
import fcntl
import os
import re
import struct
import subprocess
import sys
import tempfile
import termios
import threading
from dataclasses import dataclass
from pathlib import Path

ROWS = 25
COLUMNS = 80

# esctest can only check a terminal that answers like a real one, so it is told
# to expect xterm 411's behaviour: the checksum convention and reverse wrap.
# The short timeout keeps a query the terminal never answers from stalling a
# test for a second.
ESCTEST_ARGUMENTS = (
    "--expected-terminal=xterm",
    "--xterm-checksum=411",
    "--xterm-reverse-wrap=411",
    "--timeout=0.2",
)

# At most this many failing test names are listed in the summary; the log holds
# the rest.
SUMMARY_FAILURE_LIMIT = 200

_TALLY = re.compile(
    r"\*\*\* (\d+) tests? passed, (\d+) known bugs?, (\d+) (?:TESTS?|tests?)"
    r"(?: FAILED| failed) \*\*\*"
)


@dataclass(frozen=True)
class Tally:
    passed: int
    known_bugs: int
    failed: int
    failing: tuple[str, ...]


@dataclass(frozen=True)
class RunResult:
    exit_code: int | None
    timed_out: bool
    to_terminal: int
    from_terminal: int


def parse_log(text: str) -> Tally | None:
    """Read esctest's closing line and its list of failing tests."""
    matches = list(_TALLY.finditer(text))
    if not matches:
        return None
    last = matches[-1]
    passed, known_bugs, failed = (int(group) for group in last.groups())

    failing: list[str] = []
    marker = "Failing tests:"
    start = text.find(marker, last.end())
    if start != -1:
        for line in text[start + len(marker) :].splitlines():
            name = line.strip()
            if not name:
                if failing:
                    break
                continue
            if not re.fullmatch(r"[A-Za-z0-9_]+\.test_[A-Za-z0-9_]+", name):
                break
            failing.append(name)
    return Tally(passed, known_bugs, failed, tuple(failing))


def group_failures(failing: tuple[str, ...]) -> list[tuple[str, int]]:
    """Count failing tests by the class they belong to, largest first."""
    counts: dict[str, int] = {}
    for name in failing:
        owner = name.split(".", 1)[0]
        counts[owner] = counts.get(owner, 0) + 1
    return sorted(counts.items(), key=lambda item: (-item[1], item[0]))


def render_summary(tally: Tally | None, result: RunResult, commit: str = "") -> str:
    lines = ["## esctest conformance (report only)", ""]
    if commit:
        lines.append(f"esctest2 commit `{commit}`.")
        lines.append("")
    if result.timed_out:
        lines += ["The run did not finish in time and was stopped.", ""]
    if tally is None:
        lines += ["No tally was found in the esctest log.", ""]
        return "\n".join(lines)

    total = tally.passed + tally.known_bugs + tally.failed
    lines += [
        "| Passed | Known xterm bugs | Failed | Total |",
        "| ---: | ---: | ---: | ---: |",
        f"| {tally.passed} | {tally.known_bugs} | {tally.failed} | {total} |",
        "",
        "Failures never fail the build. They are a ranked list of gaps.",
        "",
    ]
    if tally.failing:
        lines += ["### Failing tests by class", "", "| Class | Failing |", "| --- | ---: |"]
        for owner, count in group_failures(tally.failing):
            lines.append(f"| `{owner}` | {count} |")
        lines.append("")
        shown = tally.failing[:SUMMARY_FAILURE_LIMIT]
        lines += ["<details><summary>Failing tests</summary>", ""]
        lines += [f"- `{name}`" for name in shown]
        if len(tally.failing) > len(shown):
            lines.append(f"- … and {len(tally.failing) - len(shown)} more in the log")
        lines += ["", "</details>", ""]
    return "\n".join(lines)


def _set_window_size(descriptor: int) -> None:
    fcntl.ioctl(descriptor, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))


def _take_controlling_terminal() -> None:
    # Runs in the child after setsid, with the pty as standard input.
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def _pump(source: int, destination: int, counter: list[int]) -> None:
    """Copy bytes from one descriptor to the other until either end closes."""
    while True:
        try:
            data = os.read(source, 65536)
        except OSError:
            # A pty reports EIO once its far end has closed.
            return
        if not data:
            return
        try:
            view = memoryview(data)
            while view:
                view = view[os.write(destination, view) :]
        except OSError:
            return
        counter[0] += len(data)


def relay(
    esctest_command: list[str],
    esctest_directory: Path,
    terminal_command: list[str],
    timeout_seconds: float,
) -> RunResult:
    """Run esctest on a pty and connect it to the terminal process.

    Everything esctest writes goes to the terminal's standard input, and
    everything the terminal writes goes back to esctest as if typed. Each
    direction has its own thread, so a full pipe on one side cannot stall the
    other.
    """
    master, slave = os.openpty()
    _set_window_size(slave)
    terminal = subprocess.Popen(
        terminal_command, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    )
    assert terminal.stdin is not None and terminal.stdout is not None
    try:
        esctest = subprocess.Popen(
            esctest_command,
            cwd=esctest_directory,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            start_new_session=True,
            preexec_fn=_take_controlling_terminal,
        )
    except OSError:
        terminal.kill()
        terminal.wait()
        os.close(slave)
        os.close(master)
        raise
    os.close(slave)

    to_terminal = [0]
    from_terminal = [0]
    threads = [
        threading.Thread(
            target=_pump,
            args=(master, terminal.stdin.fileno(), to_terminal),
            daemon=True,
        ),
        threading.Thread(
            target=_pump,
            args=(terminal.stdout.fileno(), master, from_terminal),
            daemon=True,
        ),
    ]
    for thread in threads:
        thread.start()

    timed_out = False
    try:
        esctest.wait(timeout=timeout_seconds)
    except subprocess.TimeoutExpired:
        timed_out = True
        esctest.kill()
        esctest.wait()
    finally:
        # The pty's far end is closed now, so its pump ends; closing the
        # terminal's input ends it and the other pump.
        terminal.stdin.close()
        try:
            terminal.wait(timeout=5)
        except subprocess.TimeoutExpired:
            terminal.kill()
            terminal.wait()
        for thread in threads:
            thread.join(timeout=5)
        terminal.stdout.close()
        os.close(master)
    return RunResult(esctest.returncode, timed_out, to_terminal[0], from_terminal[0])


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--esctest-directory", type=Path, required=True,
                        help="checkout of esctest2 containing esctest.py")
    parser.add_argument("--terminal", type=Path, required=True,
                        help="the built esctest_terminal example")
    parser.add_argument("--log", type=Path, required=True,
                        help="where to copy the full esctest log")
    parser.add_argument("--summary", type=Path,
                        help="append a Markdown summary here (GITHUB_STEP_SUMMARY)")
    parser.add_argument("--commit", default="", help="esctest2 commit, for the summary")
    parser.add_argument("--timeout", type=float, default=1800.0,
                        help="seconds before the run is stopped")
    parser.add_argument("esctest_arguments", nargs="*",
                        help="extra arguments for esctest, after --")
    options = parser.parse_args(arguments)

    entry = options.esctest_directory / "esctest.py"
    if not entry.is_file() or not options.terminal.is_file():
        print("esctest.py or the terminal binary is missing", file=sys.stderr)
        return 2

    with tempfile.TemporaryDirectory(prefix="esctest-") as scratch:
        log = Path(scratch) / "esctest.log"
        command = [
            sys.executable, "esctest.py", *ESCTEST_ARGUMENTS,
            f"--logfile={log}", *options.esctest_arguments,
        ]
        result = relay(command, options.esctest_directory,
                       [str(options.terminal.resolve())], options.timeout)
        text = log.read_text(encoding="utf-8", errors="replace") if log.is_file() else ""

    options.log.parent.mkdir(parents=True, exist_ok=True)
    options.log.write_text(text, encoding="utf-8")
    tally = parse_log(text)
    summary = render_summary(tally, result, options.commit)
    print(summary)
    if options.summary is not None:
        with options.summary.open("a", encoding="utf-8") as stream:
            stream.write(summary + "\n")

    if tally is None or result.timed_out:
        print("the esctest run did not complete", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
