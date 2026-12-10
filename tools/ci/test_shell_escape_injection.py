#!/usr/bin/env python3
"""A directory name must not inject terminal sequences through shell integration.

A cloned repository or an unpacked archive can hold a directory whose name
contains an ESC or BEL byte. Shell integration prints the working directory
into three places: the OSC 7 location report, the window title, and the prompt
path row. Printed raw, such a name ends the sequence early and the rest runs as
terminal output (an OSC 52 clipboard write, for example).

These checks run each prompt hook in the real shell, in a directory with a
hostile name, and inspect the exact bytes the terminal would receive. A shell
that is not installed is skipped, the same as the other native shell checks.
"""

from __future__ import annotations

import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from typing import Optional
import unittest
from urllib.parse import unquote_to_bytes


ROOT = Path(__file__).resolve().parents[2]
INTEGRATION = ROOT / "shell-integration"

ESC = b"\x1b"
BEL = b"\x07"

# Names a hostile repository could carry. The first two carry a complete OSC 52
# clipboard write, which is what an injection would try to run.
HOSTILE_NAMES = {
    "osc52": b"x\x1b]52;c;SGVsbG8=\x07y",
    "bel": b"a\x07b",
    "osc52-st": b"p\x1b]52;c;SGVsbG8=\x1b\\q",
    "newline": b"line\nbreak",
    # `?` and `#` end a file URL's path, `;` splits an OSC payload, and a
    # literal `%20` must not decode to a space.
    "punctuation": b"100%20;a?b#c",
    "unicode": "Zoë Ā".encode("utf-8"),
    "c1-character": "a\u0085b".encode("utf-8"),
}

# Sequences Automexia's own prompt hook is expected to emit.
EXPECTED_SEQUENCE = re.compile(
    rb"\x1b\](?:1337|133|7|2);[^\x07\x1b]*\x07"  # OSC with a known number, BEL end
    rb"|\x1b\[[0-9;]*m"  # SGR colour
)
OSC7 = re.compile(rb"\x1b\]7;file://([^\x07\x1b]*)\x07")
OSC2 = re.compile(rb"\x1b\]2;([^\x07\x1b]*)\x07")
CONTROL = re.compile(rb"[\x00-\x09\x0b-\x1f\x7f]")
TITLE_CONTROL = re.compile(rb"[\x00-\x1f\x7f]")


def make_directory(parent: Path, raw_name: bytes) -> Optional[Path]:
    """Create `parent/raw_name`, or None when this filesystem cannot hold it."""
    path = Path(os.fsdecode(os.fsencode(parent) + b"/" + raw_name))
    try:
        path.mkdir()
    except (OSError, ValueError):
        return None
    return path


def run_hook(argv: list[str], directory: Path) -> bytes:
    environment = os.environ.copy()
    environment.update(
        {
            "TERM_PROGRAM": "Automexia",
            "AUTOMEXIA_SHELL_INTEGRATION": "1",
            "AUTOMEXIA_TEST_DIRECTORY": os.fsdecode(directory),
            "LC_ALL": "C.UTF-8",
        }
    )
    environment.pop("WSL_DISTRO_NAME", None)
    completed = subprocess.run(
        argv,
        cwd=ROOT,
        env=environment,
        capture_output=True,
        timeout=60,
        start_new_session=True,
        check=False,
    )
    if completed.returncode != 0:
        raise AssertionError(
            f"{argv[0]} failed ({completed.returncode}): "
            + completed.stderr.decode("utf-8", "replace")
        )
    return completed.stdout


def assert_only_automexia_sequences(case: unittest.TestCase, output: bytes) -> None:
    leftover = EXPECTED_SEQUENCE.sub(b"", output)
    case.assertIsNone(
        CONTROL.search(leftover),
        f"unexpected control byte outside Automexia's own sequences: {leftover!r}",
    )
    # Every BEL and ESC in the output must belong to a sequence Automexia emits.
    case.assertNotIn(ESC, leftover)
    case.assertNotIn(BEL, leftover)
    # A clipboard write is never one of Automexia's own sequences.
    case.assertNotRegex(output, rb"\x1b\]52;")


def reported_path(case: unittest.TestCase, output: bytes) -> bytes:
    reports = OSC7.findall(output)
    case.assertEqual(len(reports), 1, f"expected one OSC 7 report in {output!r}")
    host_and_path = reports[0]
    # Everything in the report is plain URL text: no control byte, no `;`.
    case.assertRegex(host_and_path, rb"\A[A-Za-z0-9/._~:%-]*\Z")
    separator = host_and_path.index(b"/")
    return unquote_to_bytes(host_and_path[separator:])


def check_title(case: unittest.TestCase, output: bytes) -> None:
    titles = OSC2.findall(output)
    case.assertEqual(len(titles), 1, f"expected one title in {output!r}")
    case.assertIsNone(TITLE_CONTROL.search(titles[0]), titles[0])


class ShellEscapeInjectionTests(unittest.TestCase):
    def directories(self):
        with tempfile.TemporaryDirectory(prefix="automexia-escape-") as temporary:
            parent = Path(temporary)
            created = 0
            for label, raw_name in HOSTILE_NAMES.items():
                directory = make_directory(parent, raw_name)
                if directory is None:
                    continue
                created += 1
                yield label, directory
            if not created:
                self.skipTest("this filesystem cannot hold control characters in names")

    @unittest.skipUnless(shutil.which("bash"), "native Bash is required")
    def test_bash_prompt_hook_reports_a_hostile_directory_safely(self) -> None:
        script = (
            '. "$1"; cd -- "$AUTOMEXIA_TEST_DIRECTORY" || exit 1; '
            "__automexia_pre_prompt"
        )
        for label, directory in self.directories():
            with self.subTest(name=label):
                output = run_hook(
                    ["bash", "--noprofile", "--norc", "-c", script, "_",
                     str(INTEGRATION / "bash/automexia.bash")],
                    directory,
                )
                assert_only_automexia_sequences(self, output)
                check_title(self, output)
                self.assertEqual(reported_path(self, output), os.fsencode(directory))

    @unittest.skipUnless(shutil.which("zsh"), "native Zsh is required")
    def test_zsh_prompt_hook_reports_a_hostile_directory_safely(self) -> None:
        script = (
            'source "$1"; cd -- "$AUTOMEXIA_TEST_DIRECTORY" || exit 1; '
            "__automexia_precmd"
        )
        for label, directory in self.directories():
            with self.subTest(name=label):
                output = run_hook(
                    ["zsh", "-f", "-c", script, "_",
                     str(INTEGRATION / "zsh/automexia.zsh")],
                    directory,
                )
                assert_only_automexia_sequences(self, output)
                check_title(self, output)
                self.assertEqual(reported_path(self, output), os.fsencode(directory))

    @unittest.skipUnless(shutil.which("fish"), "native Fish is required")
    def test_fish_prompt_hook_reports_a_hostile_directory_safely(self) -> None:
        script = (
            "source $argv[1]; cd -- $AUTOMEXIA_TEST_DIRECTORY; or exit 1; "
            "__automexia_fish_prompt"
        )
        for label, directory in self.directories():
            with self.subTest(name=label):
                output = run_hook(
                    ["fish", "--no-config", "-c", script,
                     str(INTEGRATION / "fish/automexia.fish")],
                    directory,
                )
                assert_only_automexia_sequences(self, output)
                self.assertEqual(reported_path(self, output), os.fsencode(directory))

    @unittest.skipUnless(shutil.which("bash"), "native Bash is required")
    def test_bash_prompt_path_replaces_controls_without_changing_plain_paths(self) -> None:
        script = '. "$1" >/dev/null; __automexia_print_colored_path "$2"'
        plain = "/srv/cloud project/region/production"
        shown = subprocess.run(
            ["bash", "--noprofile", "--norc", "-c", script, "_",
             str(INTEGRATION / "bash/automexia.bash"), plain],
            env={**os.environ, "TERM_PROGRAM": "Automexia", "LC_ALL": "C.UTF-8"},
            capture_output=True,
            timeout=60,
            check=True,
        ).stdout
        self.assertEqual(re.sub(rb"\x1b\[[0-9;]*m", b"", shown), plain.encode())
        hostile = subprocess.run(
            ["bash", "--noprofile", "--norc", "-c", script, "_",
             str(INTEGRATION / "bash/automexia.bash"), "/a/b\x1b]52;c;x\x07/c"],
            env={**os.environ, "TERM_PROGRAM": "Automexia", "LC_ALL": "C.UTF-8"},
            capture_output=True,
            timeout=60,
            check=True,
        ).stdout
        self.assertEqual(
            re.sub(rb"\x1b\[[0-9;]*m", b"", hostile), b"/a/b?]52;c;x?/c"
        )


if __name__ == "__main__":
    unittest.main()
