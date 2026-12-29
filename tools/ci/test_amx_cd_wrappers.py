#!/usr/bin/env python3
"""`amx cd <place>` enters the folder the helper prints, in every shell function.

Only a shell can change its own directory, so each integrated shell wraps the
helper: it asks `amx cd --print <place>`, then changes directory itself. The
helper here is a stand-in script, so these checks cover the shell side alone;
the place resolution is covered by the unit tests of `places.rs`.

A shell that is not installed is skipped, the same as the other native shell
checks. Command Prompt is covered by a source test here and by the native
Windows script, because a doskey macro only exists in a real console.
"""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from source_map import SourceTree

ROOT = SourceTree.at(Path(__file__).resolve().parents[2])
INTEGRATION = ROOT / "shell-integration"

# Answers `cd --print` for two fixture places and records every call, so a test
# can tell what the shell function forwarded and what it handled itself.
HELPER = """#!/bin/sh
here=$(dirname "$0")
printf '%s\\n' "$*" >> "$here/calls.log"
if [ "$1" = cd ] && [ "$2" = --print ]; then
  case "$3" in
    desktop) printf '%s\\n' "$here/../Desktop folder" ;;
    gone) echo "that folder does not exist" >&2; exit 1 ;;
    *) exit 2 ;;
  esac
  exit 0
fi
echo "forwarded: $*"
"""

MARK = "AMXCD|"

BASH_LIKE = """. "$1"
amx cd desktop
printf '{mark}entered|%s\\n' "$PWD"
cd "$2"
amx cd gone 2>/dev/null
printf '{mark}failed|%s|%s\\n' "$?" "$PWD"
amx cd
amx cd --print desktop
amx cd -x
amx google query
"""

FISH = """source $argv[1]
amx cd desktop
printf '{mark}entered|%s\\n' $PWD
cd $argv[2]
amx cd gone 2>/dev/null
printf '{mark}failed|%s|%s\\n' $status $PWD
amx cd
amx cd --print desktop
amx cd -x
amx google query
"""

POWERSHELL = """$ErrorActionPreference = 'Stop'
. $args[0]
$env:AUTOMEXIA_CLI = $args[1]
Set-Location -LiteralPath $args[2]
amx cd desktop
Write-Output ('{mark}entered|' + (Get-Location).Path)
Set-Location -LiteralPath $args[2]
amx cd gone 2>$null
Write-Output ('{mark}failed|' + $LASTEXITCODE + '|' + (Get-Location).Path)
amx cd
amx cd --print desktop
amx cd -x
amx google query
"""


def powershell_function() -> str:
    """The `amx` function from the PowerShell integration, without the rest."""
    source = (INTEGRATION / "powershell/automexia.ps1").read_text(encoding="utf-8")
    start = source.index("function global:amx {")
    depth = 0
    for index in range(start, len(source)):
        if source[index] == "{":
            depth += 1
        elif source[index] == "}":
            depth -= 1
            if depth == 0:
                return source[start : index + 1] + "\n"
    raise AssertionError("the PowerShell amx function has unbalanced braces")


@unittest.skipIf(os.name == "nt", "the stand-in helper is a POSIX script")
class AmxCdWrapperTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory(prefix="automexia-amx-cd-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.bin = self.root / "bin"
        self.bin.mkdir()
        (self.root / "Desktop folder").mkdir()
        (self.root / "elsewhere").mkdir()
        self.helper = self.bin / "amx"
        self.helper.write_text(HELPER, encoding="utf-8")
        self.helper.chmod(0o755)
        self.calls = self.bin / "calls.log"

    def environment(self, **extra: str) -> dict[str, str]:
        environment = {
            "PATH": f"{self.bin}{os.pathsep}{os.environ['PATH']}",
            "HOME": str(self.root),
            "XDG_CONFIG_HOME": str(self.root / "config"),
            "AUTOMEXIA_CONFIG_HOME": str(self.root / "config"),
            "TERM_PROGRAM": "Automexia",
            "LANG": "C.UTF-8",
        }
        environment.update(extra)
        return environment

    def run_shell(self, command: list[str], **extra: str) -> tuple[list[str], str]:
        result = subprocess.run(
            command,
            cwd=self.root,
            env=self.environment(**extra),
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=60,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        output = result.stdout.decode(errors="replace").replace("\r", "")
        # The integration may write escape sequences just before a line, so a
        # mark is whatever follows the marker on its line.
        marks = [
            line.split(MARK, 1)[1] for line in output.split("\n") if MARK in line
        ]
        return marks, output

    def forwarded(self) -> list[str]:
        return self.calls.read_text(encoding="utf-8").splitlines()

    def check(self, marks: list[str], output: str) -> None:
        desktop = (self.root / "Desktop folder").resolve()
        entered, failed = marks
        self.assertEqual(entered.split("|")[0], "entered")
        self.assertEqual(Path(entered.split("|", 1)[1]).resolve(), desktop)
        # A refusal from the helper must leave the directory alone and say no.
        status, where = failed.split("|")[1:]
        self.assertNotEqual(status, "0")
        self.assertEqual(Path(where).resolve(), (self.root / "elsewhere").resolve())
        # Only the exact `cd <place>` shape is handled by the shell. Listing, an
        # explicit --print and an option-like word reach the helper unchanged.
        self.assertEqual(
            self.forwarded(),
            [
                "cd --print desktop",
                "cd --print gone",
                "cd",
                "cd --print desktop",
                "cd -x",
                "google query",
            ],
        )
        self.assertIn("forwarded: cd\n", output)
        self.assertIn("forwarded: google query", output)

    def test_bash_enters_the_printed_folder(self) -> None:
        if not shutil.which("bash"):
            self.skipTest("Bash is not installed")
        marks, output = self.run_shell(
            [
                "bash",
                "--noprofile",
                "--norc",
                "-c",
                BASH_LIKE.format(mark=MARK),
                "bash",
                str(INTEGRATION / "bash/automexia.bash"),
                str(self.root / "elsewhere"),
            ]
        )
        self.check(marks, output)

    def test_zsh_enters_the_printed_folder(self) -> None:
        if not shutil.which("zsh"):
            self.skipTest("Zsh is not installed")
        marks, output = self.run_shell(
            [
                "zsh",
                "-f",
                "-c",
                BASH_LIKE.format(mark=MARK),
                "zsh",
                str(INTEGRATION / "zsh/automexia.zsh"),
                str(self.root / "elsewhere"),
            ]
        )
        self.check(marks, output)

    def test_fish_enters_the_printed_folder(self) -> None:
        if not shutil.which("fish"):
            self.skipTest("Fish is not installed")
        marks, output = self.run_shell(
            [
                "fish",
                "--no-config",
                "-c",
                FISH.format(mark=MARK),
                str(INTEGRATION / "fish/automexia.fish"),
                str(self.root / "elsewhere"),
            ]
        )
        self.check(marks, output)

    def test_powershell_enters_the_printed_folder(self) -> None:
        program = shutil.which("pwsh")
        if not program:
            self.skipTest("PowerShell is not installed")
        function = self.root / "amx-function.ps1"
        function.write_text(powershell_function(), encoding="utf-8")
        script = self.root / "case.ps1"
        script.write_text(POWERSHELL.format(mark=MARK), encoding="utf-8")
        marks, output = self.run_shell(
            [
                program,
                "-NoProfile",
                "-NonInteractive",
                "-File",
                str(script),
                str(function),
                str(self.helper),
                str(self.root / "elsewhere"),
            ]
        )
        self.check(marks, output)

    def test_disabling_the_helper_or_defining_amx_first_keeps_native_behavior(self) -> None:
        if not shutil.which("bash"):
            self.skipTest("Bash is not installed")
        integration = str(INTEGRATION / "bash/automexia.bash")
        script = '. "$1"; amx cd desktop; printf \'' + MARK + 'at|%s\\n\' "$PWD"'
        # AUTOMEXIA_AMX=0 defines no function, so the plain executable runs and
        # nothing changes directory.
        marks, _ = self.run_shell(
            ["bash", "--noprofile", "--norc", "-c", script, "bash", integration],
            AUTOMEXIA_AMX="0",
        )
        self.assertEqual(Path(marks[0].split("|", 1)[1]).resolve(), self.root)
        self.assertEqual(self.forwarded(), ["cd desktop"])
        self.calls.unlink()
        # A user's own function wins, exactly as for every other amx command.
        own = (
            'amx() { echo "mine: $*"; }; . "$1"; amx cd desktop; '
            "printf '" + MARK + "at|%s\\n' \"$PWD\""
        )
        marks, output = self.run_shell(
            ["bash", "--noprofile", "--norc", "-c", own, "bash", integration]
        )
        self.assertIn("mine: cd desktop", output)
        self.assertEqual(Path(marks[0].split("|", 1)[1]).resolve(), self.root)
        self.assertFalse(self.calls.exists())


class CommandPromptMacroSourceTests(unittest.TestCase):
    """The Command Prompt macro is text that only a real console expands.

    A doskey macro exists only in an interactive console, so the Linux run pins
    its exact definition and opt-outs, and the native Windows script runs it.
    """

    @classmethod
    def setUpClass(cls) -> None:
        cls.source = (INTEGRATION / "cmd/automexia.cmd").read_bytes().decode("ascii")
        cls.lines = [line.strip() for line in cls.source.splitlines()]

    def block(self) -> list[str]:
        start = self.lines.index(
            'if "%AUTOMEXIA_AMX%"=="0" goto :automexia_amxcd_done'
        )
        end = self.lines.index(":automexia_amxcd_done")
        return self.lines[start:end]

    def test_macro_reads_the_folder_and_uses_cmds_own_cd(self) -> None:
        macro = [line for line in self.block() if "doskey amxcd=" in line]
        self.assertEqual(
            macro,
            [
                "if errorlevel 1 doskey amxcd=for /f \"usebackq delims=\" %%i in "
                "(`\"%AUTOMEXIA_CLI_CMD%\" cd --print $*`) do @cd /d \"%%i\""
            ],
        )

    def test_macro_keeps_the_same_opt_outs_as_amx(self) -> None:
        block = self.block()
        self.assertEqual(
            block[:5],
            [
                'if "%AUTOMEXIA_AMX%"=="0" goto :automexia_amxcd_done',
                "if not defined AUTOMEXIA_CLI_CMD goto :automexia_amxcd_done",
                'doskey /macros | findstr /B /I /L "amxcd=" >nul 2>nul',
                "if not errorlevel 1 goto :automexia_amxcd_done",
                "where amxcd >nul 2>nul",
            ],
        )

    def test_amx_macro_still_passes_the_line_through_once(self) -> None:
        self.assertIn(
            'if errorlevel 1 doskey amx="%AUTOMEXIA_CLI_CMD%" $*', self.lines
        )
        # No batch hop: `call` would parse every query a second time.
        amx_macros = [line for line in self.lines if "doskey amx=" in line]
        self.assertEqual(len(amx_macros), 1)
        self.assertNotIn("call", amx_macros[0])

    def test_the_helper_names_the_macro_it_points_to(self) -> None:
        places = (
            ROOT / "apps/automexia-terminal/src/automexia/places.rs"
        ).read_text(encoding="utf-8")
        self.assertIn("in Command Prompt, use amxcd <place>", places)


if __name__ == "__main__":
    unittest.main()
