#!/usr/bin/env python3
"""Contract tests for the shell integration load-time measurement."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "measure_shell_startup", ROOT / "tools/ci/measure_shell_startup.py"
)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load the shell startup measurement")
TOOL = importlib.util.module_from_spec(SPEC)
# Dataclasses look their module up by name while the class is created.
sys.modules[SPEC.name] = TOOL
SPEC.loader.exec_module(TOOL)


class Clock:
    """A fake process runner: each command costs what the table says."""

    def __init__(self, costs: dict[str, float], witness: bool = True) -> None:
        self.costs = costs
        self.witness = witness
        self.calls: list[str] = []

    def __call__(self, command, environment):
        key = command[-1]
        self.calls.append(key)
        output = TOOL.WITNESS.encode("ascii") if self.witness and "witness" in key else b""
        return self.costs.get(key, 1.0), output


class StatisticsTests(unittest.TestCase):
    def test_percentile_is_a_nearest_rank_measured_value(self) -> None:
        values = [float(number) for number in range(1, 11)]
        self.assertEqual(TOOL.percentile(values, 0.10), 1.0)
        self.assertEqual(TOOL.percentile(values, 0.90), 9.0)
        self.assertEqual(TOOL.percentile(values, 1.0), 10.0)
        self.assertEqual(TOOL.percentile([7.0], 0.90), 7.0)

    def test_percentile_rejects_empty_input_and_bad_fractions(self) -> None:
        with self.assertRaises(ValueError):
            TOOL.percentile([], 0.5)
        for fraction in (0.0, -0.1, 1.1):
            with self.assertRaises(ValueError):
                TOOL.percentile([1.0], fraction)

    def test_summary_reports_median_spread_and_minimum(self) -> None:
        summary = TOOL.summarize([5.0, 1.0, 3.0, 9.0, 7.0])
        self.assertEqual(
            (summary.median, summary.minimum, summary.p10, summary.p90, summary.samples),
            (5.0, 1.0, 1.0, 9.0, 5),
        )
        with self.assertRaises(ValueError):
            TOOL.summarize([])


class QuotingTests(unittest.TestCase):
    def test_powershell_literals_never_expand(self) -> None:
        self.assertEqual(TOOL.powershell_literal(r"C:\a b\c"), r"'C:\a b\c'")
        self.assertEqual(TOOL.powershell_literal("it's $env:X"), "'it''s $env:X'")

    def test_posix_quoting_survives_embedded_quotes(self) -> None:
        self.assertEqual(TOOL._posix_quote("/a b/c"), "'/a b/c'")
        self.assertEqual(TOOL._posix_quote("it's"), "'it'\\''s'")


class EnvironmentTests(unittest.TestCase):
    def test_a_measurement_never_reads_the_callers_shell_configuration(self) -> None:
        base = {
            "PATH": "/bin",
            "BASH_ENV": "/home/someone/.bash_env",
            "ENV": "/home/someone/.shrc",
            "ZDOTDIR": "/home/someone/zsh",
            "PROMPT_COMMAND": "evil",
            "AUTOMEXIA_AMX": "0",
            "TERM_PROGRAM": "other",
        }
        home = Path("/tmp/measurement-home")
        environment = TOOL.measurement_environment(base, home)
        for name in TOOL.STRIPPED_ENVIRONMENT:
            self.assertNotIn(name, environment)
        self.assertEqual(environment["PATH"], "/bin")
        self.assertEqual(environment["HOME"], str(home))
        self.assertEqual(environment["XDG_CONFIG_HOME"], str(home / ".config"))
        self.assertEqual(environment["TERM_PROGRAM"], "Automexia")
        self.assertEqual(environment["AUTOMEXIA_SHELL_INTEGRATION"], "1")
        self.assertIn("PROMPT_COMMAND", base, "the caller's environment is not modified")


class PairedMeasurementTests(unittest.TestCase):
    def test_pairs_alternate_and_the_first_pair_is_discarded(self) -> None:
        clock = Clock({"reference": 2.0, "subject": 7.5})
        deltas = TOOL.paired_deltas(["x", "reference"], ["x", "subject"], {}, 4, clock)
        self.assertEqual(deltas, [5.5] * 4)
        self.assertEqual(clock.calls, ["reference", "subject"] * 5)

    def test_a_slow_machine_changes_neither_side_of_the_difference(self) -> None:
        # Both sides slow by the same amount, so the difference is unchanged.
        fast = TOOL.paired_deltas(["r"], ["s"], {}, 3, Clock({"r": 2.0, "s": 5.0}))
        slow = TOOL.paired_deltas(["r"], ["s"], {}, 3, Clock({"r": 22.0, "s": 25.0}))
        self.assertEqual(fast, slow)


class ShellMeasurementTests(unittest.TestCase):
    def spec(self, script: Path) -> object:
        def build(label):
            return lambda exe, path, empty: [exe, label]

        return TOOL.ShellSpec(
            "fake", ("fake",), script,
            build("reference"), build("load"), build("parse-reference"), build("parse"),
            build("witness"), lambda exe: [exe, "version"], ("linux",),
        )

    def test_a_shell_that_did_not_load_the_integration_is_not_measured(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory) / "integration"
            script.write_text("x", encoding="utf-8")
            with self.assertRaisesRegex(TOOL.MeasurementError, "did not report the integration"):
                TOOL.measure_shell(
                    self.spec(script), "fake", 3, {}, Path(directory), Clock({}, witness=False)
                )

    def test_load_and_parse_are_reported_separately(self) -> None:
        costs = {"reference": 2.0, "load": 12.0, "parse-reference": 2.0, "parse": 4.0}
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory) / "integration"
            script.write_text("12345", encoding="utf-8")
            result = TOOL.measure_shell(
                self.spec(script), "fake", 3, {}, Path(directory), Clock(costs)
            )
        self.assertEqual(result.load.median, 10.0)
        self.assertEqual(result.parse.median, 2.0)
        self.assertEqual(result.script_bytes, 5)
        self.assertEqual(result.reference_ms, 2.0)


class ReportTests(unittest.TestCase):
    def result(self, name: str, load: float) -> object:
        summary = TOOL.summarize([load])
        return TOOL.ShellResult(name, "/usr/bin/" + name, "1.0", 2048, TOOL.summarize([1.0]),
                                summary, 3.0)

    def test_ceilings_compare_the_p90_and_name_the_shell(self) -> None:
        results = [self.result("bash", 8.0), self.result("fish", 30.0)]
        self.assertEqual(TOOL.check_ceilings(results, {"bash": 10.0, "fish": 30.0}), [])
        failures = TOOL.check_ceilings(results, {"fish": 29.9})
        self.assertEqual(len(failures), 1)
        self.assertIn("fish", failures[0])
        self.assertTrue(TOOL.check_ceilings(results, {"zsh": 10.0}), "an unmeasured shell fails")

    def test_ceiling_arguments_are_validated(self) -> None:
        self.assertEqual(TOOL.parse_ceiling("fish=25.5"), ("fish", 25.5))
        for bad in ("fish", "nope=5", "fish=x", "fish=0", "fish=-1", "fish=nan", "fish=inf"):
            with self.assertRaises(Exception, msg=bad):
                TOOL.parse_ceiling(bad)

    def test_the_table_has_one_row_per_shell_and_marks_skipped_shells(self) -> None:
        skipped = TOOL.ShellResult("zsh", None, "-", 10, None, None, None, "not installed")
        table = TOOL.render_markdown([self.result("bash", 6.0), skipped], 25)
        self.assertIn("| bash | 1.0 | 2.0 |", table)
        self.assertIn("| zsh | - |", table)
        self.assertIn("not installed", table)

    def test_json_never_records_a_path_to_the_machine(self) -> None:
        record = self.result("bash", 6.0).as_json()
        self.assertEqual(record["executable"], "bash")
        self.assertNotIn("/usr", json.dumps(record))


class RegistryTests(unittest.TestCase):
    def test_every_shell_measures_a_script_that_exists(self) -> None:
        for name, spec in TOOL.SHELLS.items():
            with self.subTest(shell=name):
                self.assertTrue(spec.script.is_file(), spec.script)

    def test_every_shell_has_a_platform_default(self) -> None:
        self.assertEqual(TOOL.default_shells("linux"), ["bash", "zsh", "fish", "pwsh"])
        self.assertEqual(TOOL.default_shells("win32"), ["pwsh", "powershell"])

    def test_commands_are_typed_vectors_that_name_the_script_once(self) -> None:
        script = Path("/repo/it's here/automexia.bash")
        empty = Path("/tmp/empty")
        for name, spec in TOOL.SHELLS.items():
            for builder in (spec.reference, spec.load, spec.parse_reference, spec.parse, spec.witness):
                command = builder("exe", script, empty)
                with self.subTest(shell=name, builder=builder.__name__):
                    self.assertIsInstance(command, list)
                    self.assertTrue(all(isinstance(part, str) for part in command))
        # The quote in the directory name must not end the quoted script path.
        load = TOOL.SHELLS["bash"].load("bash", script, empty)[-1]
        self.assertIn("it'\\''s here", load)
        load = TOOL.SHELLS["pwsh"].load("pwsh", script, empty)[-1]
        self.assertIn("it''s here", load)

    def test_a_missing_shell_is_not_found(self) -> None:
        self.assertIsNone(TOOL.find_shell(TOOL.SHELLS["fish"], lambda name: None))
        self.assertEqual(TOOL.find_shell(TOOL.SHELLS["fish"], lambda name: "/x/" + name), "/x/fish")


class CommandLineTests(unittest.TestCase):
    def run_main(self, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = TOOL.main(list(arguments))
        return code, out.getvalue(), err.getvalue()

    def test_sample_count_is_bounded(self) -> None:
        for samples in ("1", "2", "201"):
            code, _, error = self.run_main("--shell", "bash", "--samples", samples)
            self.assertEqual(code, 2)
            self.assertIn("--samples must be between", error)

    def test_a_required_shell_that_is_missing_fails_and_an_optional_one_does_not(self) -> None:
        with patch.object(TOOL, "find_shell", return_value=None):
            code, table, error = self.run_main("--shell", "fish", "--samples", "3")
            self.assertEqual(code, 0)
            self.assertIn("not installed", table)
            code, _, error = self.run_main(
                "--shell", "fish", "--require", "fish", "--samples", "3"
            )
            self.assertEqual(code, 1)
            self.assertIn("fish is required but is not installed", error)

    @unittest.skipUnless(shutil.which("bash"), "needs bash")
    def test_the_real_bash_integration_is_measured_end_to_end(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory) / "report.json"
            summary = Path(directory) / "summary.md"
            code, table, error = self.run_main(
                "--shell", "bash", "--samples", "3", "--json", str(report), "--summary", str(summary)
            )
            self.assertEqual(code, 0, error)
            self.assertIn("| bash |", table)
            record = json.loads(report.read_text(encoding="utf-8"))
            self.assertEqual(record["schema"], 1)
            self.assertEqual(record["shells"][0]["shell"], "bash")
            self.assertEqual(record["shells"][0]["load"]["samples"], 3)
            self.assertIn("| bash |", summary.read_text(encoding="utf-8"))

    @unittest.skipUnless(shutil.which("bash"), "needs bash")
    def test_an_unreachable_ceiling_fails_the_run(self) -> None:
        code, _, error = self.run_main(
            "--shell", "bash", "--samples", "3", "--ceiling", "bash=0.000001"
        )
        self.assertEqual(code, 1)
        self.assertIn("over its", error)


class ProfilerScriptTests(unittest.TestCase):
    """Windows PowerShell 5.1 leaves $PSScriptRoot empty in a parameter default
    when a script runs with -File, which is how CI starts the profiler."""

    SOURCE = (ROOT / "tools/ci/profile_powershell_load.ps1").read_text(encoding="utf-8")

    def parameter_block(self) -> str:
        start = self.SOURCE.index("\nparam(")
        end = self.SOURCE.index("\n)", start)
        return self.SOURCE[start:end]

    def test_no_parameter_default_depends_on_the_script_location(self) -> None:
        block = self.parameter_block()
        self.assertIn("$ScriptPath", block)
        for variable in ("$PSScriptRoot", "$MyInvocation", "$PSCommandPath"):
            self.assertNotIn(variable, block, f"{variable} is empty in a 5.1 parameter default")

    def test_the_default_is_built_in_the_body_from_an_absolute_folder(self) -> None:
        body = self.SOURCE[self.SOURCE.index("\n)", self.SOURCE.index("\nparam(")):]
        self.assertIn("if (-not $ScriptPath)", body)
        self.assertIn("$PSScriptRoot", body.split("$clock", 1)[0])
        self.assertIn("$MyInvocation.MyCommand.Path", body.split("$clock", 1)[0])


if __name__ == "__main__":
    unittest.main()
