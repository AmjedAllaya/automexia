#!/usr/bin/env python3
"""Real Bash and Zsh sessions: the line editor counts the prompt glyph as one column.

The terminal always reads UTF-8, but Bash and Zsh measure the prompt in the
shell's own character set. A session in the C locale, or one whose locale is not
installed, used to count the lambda as two columns, so a command line long enough
to wrap was redrawn over its first row. Each case types such a line into an
interactive shell on a narrow pseudo-terminal, edits both ends of it, and reads
the rows a terminal would show.
"""
from __future__ import annotations

import codecs
import os
from pathlib import Path
import re
import select
import shutil
import signal
import struct
import subprocess
import tempfile
import time
import unittest

POSIX = os.name == "posix"
if POSIX:
    import fcntl
    import pty
    import termios

ROOT = Path(__file__).resolve().parents[2]
COLUMNS = 24
ROWS = 40
PROMPT_END = b"\x1b]133;B\x07"
GLYPH = "\u03bb"
LINE = "echo " + "-".join(["abcdefgh"] * 4)
SEQUENCE = re.compile(
    r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[()].|[^\[\]()])"
)


class Screen:
    """The subset of an xterm that Readline and ZLE use to edit a line."""

    def __init__(self) -> None:
        self.rows = [[" "] * COLUMNS for _ in range(ROWS)]
        self.row = self.column = 0
        self.wrap_pending = False
        self.decoder = codecs.getincrementaldecoder("utf-8")(errors="replace")
        self.pending = ""

    def feed(self, data: bytes) -> None:
        text = self.pending + self.decoder.decode(data)
        index = 0
        while index < len(text):
            character = text[index]
            if character == "\x1b":
                match = SEQUENCE.match(text, index)
                if not match:
                    break  # The rest of this sequence has not arrived yet.
                self.control(match.group())
                index = match.end()
                continue
            if character == "\r":
                self.column, self.wrap_pending = 0, False
            elif character == "\n":
                self.down()
            elif character == "\b":
                self.column, self.wrap_pending = max(self.column - 1, 0), False
            elif character >= " " and character != "\x7f":
                self.put(character)
            index += 1
        self.pending = text[index:]

    def down(self) -> None:
        self.wrap_pending = False
        if self.row + 1 < ROWS:
            self.row += 1
        else:
            self.rows = self.rows[1:] + [[" "] * COLUMNS]

    def put(self, character: str) -> None:
        if self.wrap_pending:
            self.column = 0
            self.down()
        self.rows[self.row][self.column] = character
        if self.column + 1 < COLUMNS:
            self.column += 1
        else:
            self.wrap_pending = True

    def control(self, sequence: str) -> None:
        if not sequence.startswith("\x1b[") or sequence[2:3] == "?":
            return
        final = sequence[-1]
        if final in "mhlnt":
            return
        numbers = [int(value or 0) for value in sequence[2:-1].split(";") if value.isdigit() or not value]
        first = numbers[0] if numbers else 0
        count = max(first, 1)
        line = self.rows[self.row]
        if final == "A":
            self.row = max(self.row - count, 0)
        elif final == "B":
            self.row = min(self.row + count, ROWS - 1)
        elif final == "C":
            self.column = min(self.column + count, COLUMNS - 1)
        elif final == "D":
            self.column = max(self.column - count, 0)
        elif final == "G":
            self.column = min(count, COLUMNS) - 1
        elif final in "Hf":
            column = numbers[1] if len(numbers) > 1 else 1
            self.row, self.column = min(count, ROWS) - 1, min(max(column, 1), COLUMNS) - 1
        elif final == "K":
            start, end = {0: (self.column, COLUMNS), 1: (0, self.column + 1), 2: (0, COLUMNS)}[first]
            line[start:end] = [" "] * (end - start)
        elif final == "J":
            if first >= 2:
                self.rows = [[" "] * COLUMNS for _ in range(ROWS)]
            elif first == 0:
                line[self.column:] = [" "] * (COLUMNS - self.column)
                for below in range(self.row + 1, ROWS):
                    self.rows[below] = [" "] * COLUMNS
        elif final == "P":
            del line[self.column:self.column + count]
            line.extend([" "] * (COLUMNS - len(line)))
        elif final == "@":
            line[self.column:self.column] = [" "] * count
            del line[COLUMNS:]
        self.wrap_pending = False

    def text(self) -> list[str]:
        return ["".join(line).rstrip() for line in self.rows]


class Session:
    def __init__(
        self,
        shell: str,
        locale: str,
        directory: Path,
        profile: str | None = None,
        environment: dict[str, str] | None = None,
    ) -> None:
        integration = ROOT / "shell-integration" / shell / f"automexia.{shell}"
        rc = directory / (".zshrc" if shell == "zsh" else "rc")
        rc.write_text(profile or f"source '{integration}'\n", encoding="utf-8")
        argv = (
            [shutil.which("zsh"), "--no-globalrcs", "-i"]
            if shell == "zsh"
            else [shutil.which("bash"), "--noprofile", "--rcfile", str(rc), "-i"]
        )
        environment = {
            **(environment or {}),
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(directory),
            "ZDOTDIR": str(directory),
            "AUTOMEXIA_CONFIG_HOME": str(directory / "config"),
            "AUTOMEXIA_PLAIN_LS": "1",
            "BASH_SILENCE_DEPRECATION_WARNING": "1",
            "INPUTRC": os.devnull,
            "HISTFILE": os.devnull,
            "TERM": "xterm",
            "TERM_PROGRAM": "Automexia",
            "LC_ALL": locale,
        }
        self.screen = Screen()
        self.output = bytearray()
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        self.process = subprocess.Popen(
            argv,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            env=environment,
            cwd=directory,
            start_new_session=True,
            preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0),
        )
        os.close(slave)

    def read_until(self, condition, timeout: float = 10.0) -> bool:
        deadline = time.monotonic() + timeout
        while not condition():
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([self.master], [], [], remaining)[0]:
                return False
            try:
                data = os.read(self.master, 65536)
            except OSError:
                return False
            if not data:
                return False
            self.output.extend(data)
            self.screen.feed(data)
        return True

    def prompt(self) -> None:
        seen = self.output.count(PROMPT_END)
        if not self.read_until(lambda: self.output.count(PROMPT_END) > seen):
            raise AssertionError(f"no prompt: {bytes(self.output)[-400:]!r}")

    def send(self, keys: str) -> None:
        os.write(self.master, keys.encode("ascii"))

    def close(self) -> None:
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        self.process.wait(timeout=10)
        os.close(self.master)


def wrapped(line: str) -> list[str]:
    text = f"{GLYPH} {line}"
    return [text[start:start + COLUMNS].rstrip() for start in range(0, len(text), COLUMNS)]


def utf8_locale() -> str | None:
    listed = subprocess.run(
        ["locale", "-a"], capture_output=True, text=True, errors="replace", check=False
    ).stdout.split()
    for wanted in ("c.utf8", "en_us.utf8"):
        for name in listed:
            if name.lower().replace("-", "") == wanted:
                return name
    return None


@unittest.skipUnless(POSIX, "needs a POSIX pseudo-terminal")
class PromptWidthTests(unittest.TestCase):
    def check(self, shell: str, locale: str, switch_to: str | None = None) -> None:
        with tempfile.TemporaryDirectory(prefix="automexia-prompt-width-") as temporary:
            session = Session(shell, locale, Path(temporary))
            try:
                session.prompt()
                if switch_to:
                    session.send(f"export LC_ALL={switch_to}\r")
                    session.prompt()
                # Typing wraps the line; Ctrl+A and Ctrl+E make the editor move
                # across the wrap using its own idea of the prompt's width.
                self.expect(session, LINE, LINE)
                self.expect(session, "\x01X", "X" + LINE)
                self.expect(session, "\x05Z", "X" + LINE + "Z")
            finally:
                session.close()

    def expect(self, session: Session, keys: str, line: str) -> None:
        rows = wrapped(line)

        def shown() -> bool:
            screen = session.screen.text()
            starts = [index for index, row in enumerate(screen) if row.startswith(GLYPH)]
            return bool(starts) and screen[starts[-1]:starts[-1] + len(rows)] == rows

        session.send(keys)
        if not session.read_until(shown, timeout=5.0):
            visible = "\n".join(session.screen.text()).rstrip()
            self.fail(f"expected the rows {rows!r}; the terminal shows:\n{visible}")

    def run_shell(self, shell: str) -> None:
        if not shutil.which(shell):
            self.skipTest(f"{shell} is not installed")
        utf8 = utf8_locale()
        cases: list[tuple[str, str | None]] = [
            ("C", None),
            # Named like UTF-8 but not installed, so the shell falls back to C.
            ("xx_XX.UTF-8", None),
        ]
        if utf8:
            cases += [(utf8, None), (utf8, "C"), ("C", utf8)]
        for locale, switch_to in cases:
            with self.subTest(shell=shell, locale=locale, switch_to=switch_to):
                self.check(shell, locale, switch_to)

    def test_bash(self) -> None:
        self.run_shell("bash")

    def test_zsh(self) -> None:
        self.run_shell("zsh")


if __name__ == "__main__":
    unittest.main()
