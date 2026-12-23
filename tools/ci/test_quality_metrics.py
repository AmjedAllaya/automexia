#!/usr/bin/env python3
"""Regression tests for the code-health ratchet."""

from __future__ import annotations

import importlib.util
import io
import json
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest


MODULE_PATH = Path(__file__).with_name("quality_metrics.py")
SPEC = importlib.util.spec_from_file_location("automexia_quality_metrics", MODULE_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load the quality metrics tool")
METRICS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(METRICS)


def write(root: Path, name: str, text: str) -> None:
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def workspace(root: Path, members: list[str]) -> None:
    listed = ", ".join(f'"{member}"' for member in members)
    write(root, "Cargo.toml", f"[workspace]\nmembers = [{listed}]\n")


class SourceMeasureTests(unittest.TestCase):
    def test_comments_and_strings_never_count(self) -> None:
        source = (
            "// a.unwrap() in a comment\n"
            "/* panic!() and unsafe in a block comment */\n"
            'fn quiet() { let _ = "x.unwrap() unsafe panic!"; }\n'
        )
        measured = METRICS.measure_source(source)
        self.assertEqual(measured["unwrap"], 0)
        self.assertEqual(measured["panic"], 0)
        self.assertEqual(measured["unsafe_keywords"], 0)

    def test_test_modules_are_not_production_code(self) -> None:
        source = (
            "fn real() -> u8 { 1 }\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    #[test]\n"
            "    fn t() { Some(1).unwrap(); None::<u8>.expect(\"x\"); panic!(); }\n"
            "}\n"
        )
        measured = METRICS.measure_source(source)
        self.assertEqual(measured["unwrap"], 0)
        self.assertEqual(measured["expect"], 0)
        self.assertEqual(measured["panic"], 0)
        self.assertEqual(measured["production_lines"], 1)

    def test_debt_patterns_are_counted(self) -> None:
        source = (
            "fn a() { Some(1).unwrap(); }\n"
            "fn b() { Some(1).expect(\"why\"); }\n"
            "fn c() { panic!(\"stop\"); }\n"
            "fn d() { unsafe { core::hint::unreachable_unchecked() } }\n"
            "#[allow(dead_code)]\n"
            "fn e() { println!(\"x\"); eprintln!(\"y\"); }\n"
        )
        measured = METRICS.measure_source(source)
        self.assertEqual(measured["unwrap"], 1)
        self.assertEqual(measured["expect"], 1)
        self.assertEqual(measured["panic"], 1)
        self.assertEqual(measured["unsafe_keywords"], 1)
        self.assertEqual(measured["allow_dead_code"], 1)
        self.assertEqual(measured["print_calls"], 2)

    def test_forbid_unsafe_code_is_not_unsafe_code(self) -> None:
        measured = METRICS.measure_source("#![forbid(unsafe_code)]\nfn a() {}\n")
        self.assertEqual(measured["unsafe_keywords"], 0)

    def test_only_operating_system_cfg_is_counted(self) -> None:
        source = (
            '#[cfg(windows)]\nfn a() {}\n'
            '#[cfg(not(unix))]\nfn b() {}\n'
            '#[cfg(target_os = "macos")]\nfn c() {}\n'
            '#[cfg(feature = "extra")]\nfn d() {}\n'
            '#[cfg(test)]\nfn e() {}\n'
            'fn f() -> bool { cfg!(target_os = "linux") }\n'
        )
        self.assertEqual(METRICS.measure_source(source)["os_cfg"], 4)

    def test_long_functions_are_found_by_span(self) -> None:
        body = "\n".join("    let _ = 1;" for _ in range(100))
        long = f"fn long() {{\n{body}\n}}\n"
        short = "fn short() {\n    let _ = 1;\n}\n"
        self.assertEqual(METRICS.measure_source(long)["long_functions"], 1)
        self.assertEqual(METRICS.measure_source(short)["long_functions"], 0)

    def test_trait_methods_without_a_body_are_not_functions(self) -> None:
        source = "trait T {\n    fn declared(&self) -> u8;\n}\n"
        self.assertEqual(METRICS.function_line_counts(METRICS.strip_rust(source)), [])

    def test_lifetimes_do_not_start_character_literals(self) -> None:
        source = "fn f<'a>(x: &'a str) -> &'a str { x.trim().len(); x }\n"
        stripped = METRICS.strip_rust(source)
        self.assertIn("&'a str", stripped)


class WorkspaceMeasureTests(unittest.TestCase):
    def test_files_are_assigned_to_their_crate_and_tests_are_skipped(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            workspace(root, ["alpha", "apps/beta"])
            write(root, "alpha/src/lib.rs", "pub fn a() { Some(1).unwrap(); }\n")
            write(root, "alpha/tests/it.rs", "fn t() { Some(1).unwrap(); }\n")
            write(root, "alpha/src/thing_tests.rs", "fn t() { Some(1).unwrap(); }\n")
            write(root, "apps/beta/src/main.rs", "fn main() { println!(\"hi\"); }\n")
            write(root, "stray/src/lib.rs", "fn s() { panic!(); }\n")
            measured = METRICS.measure(root)
        rust = measured["rust"]
        self.assertEqual(rust["alpha"]["unwrap"], 1)
        self.assertEqual(rust["apps/beta"]["print_calls"], 1)
        self.assertEqual(rust[METRICS.OUTSIDE_WORKSPACE]["panic"], 1)

    def test_files_over_the_line_limit_are_counted_per_crate(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            workspace(root, ["alpha"])
            lines = "\n".join(f"const C{i}: u8 = 0;" for i in range(METRICS.LONG_FILE_LINES + 1))
            write(root, "alpha/src/lib.rs", lines + "\n")
            measured = METRICS.measure(root)
        self.assertEqual(measured["rust"]["alpha"]["long_files"], 1)

    def test_large_tracked_files_are_listed(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            workspace(root, [])
            (root / "blob.bin").write_bytes(b"\0" * (METRICS.LARGE_FILE_BYTES + 1))
            (root / "small.bin").write_bytes(b"\0" * 10)
            measured = METRICS.measure(root)
        self.assertEqual(measured["files_over_1_mib"], ["blob.bin"])


class RatchetTests(unittest.TestCase):
    def measures(self, **values: int) -> dict[str, int]:
        base = {key: 0 for key in (*METRICS.INFORMATIONAL, *METRICS.RATCHETED)}
        base.update(values)
        return base

    def test_a_higher_measure_fails_and_names_the_crate(self) -> None:
        baseline = {"schema": 1, "rust": {"alpha": {"unwrap": 2}}, "files_over_1_mib": []}
        current = {
            "rust": {"alpha": self.measures(unwrap=3)},
            "files_over_1_mib": [],
        }
        failures, notices = METRICS.compare(baseline, current)
        self.assertEqual(len(failures), 1)
        self.assertIn("alpha: unwrap rose from 2 to 3", failures[0])
        self.assertEqual(notices, [])

    def test_an_unchanged_measure_passes(self) -> None:
        baseline = {"schema": 1, "rust": {"alpha": {"unwrap": 2}}, "files_over_1_mib": []}
        current = {
            "rust": {"alpha": self.measures(unwrap=2)},
            "files_over_1_mib": [],
        }
        self.assertEqual(METRICS.compare(baseline, current), ([], []))

    def test_a_lower_measure_passes_with_a_notice(self) -> None:
        baseline = {"schema": 1, "rust": {"alpha": {"unwrap": 2}}, "files_over_1_mib": []}
        current = {
            "rust": {"alpha": self.measures(unwrap=1)},
            "files_over_1_mib": [],
        }
        failures, notices = METRICS.compare(baseline, current)
        self.assertEqual(failures, [])
        self.assertEqual(len(notices), 1)
        self.assertIn("fell from 2 to 1", notices[0])

    def test_a_new_crate_starts_from_zero(self) -> None:
        baseline = {"schema": 1, "rust": {}, "files_over_1_mib": []}
        current = {
            "rust": {"fresh": self.measures(panic=1)},
            "files_over_1_mib": [],
        }
        failures, _ = METRICS.compare(baseline, current)
        self.assertEqual(len(failures), 1)
        self.assertIn("fresh: panic rose from 0 to 1", failures[0])

    def test_informational_measures_never_fail(self) -> None:
        baseline = {"schema": 1, "rust": {"alpha": {}}, "files_over_1_mib": []}
        current = {
            "rust": {"alpha": self.measures(production_lines=999999)},
            "files_over_1_mib": [],
        }
        self.assertEqual(METRICS.compare(baseline, current), ([], []))

    def test_a_new_large_file_fails_until_it_is_allowed(self) -> None:
        baseline = {"schema": 1, "rust": {}, "files_over_1_mib": ["known.bin"]}
        current = {"rust": {}, "files_over_1_mib": ["known.bin", "new.bin"]}
        failures, _ = METRICS.compare(baseline, current)
        self.assertEqual(len(failures), 1)
        self.assertIn("new.bin", failures[0])


class CommandTests(unittest.TestCase):
    def run_main(self, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = METRICS.main(list(arguments))
        return code, out.getvalue(), err.getvalue()

    def test_write_then_check_round_trips_and_a_regression_fails(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            workspace(root, ["alpha"])
            write(root, "alpha/src/lib.rs", "pub fn a() { Some(1).unwrap(); }\n")
            code, _, _ = self.run_main("--root", str(root), "--write")
            self.assertEqual(code, 0)
            recorded = json.loads((root / METRICS.BASELINE_RELATIVE).read_text("utf-8"))
            self.assertEqual(recorded["rust"]["alpha"]["unwrap"], 1)
            self.assertNotIn("production_lines", recorded["rust"]["alpha"])
            code, out, _ = self.run_main("--root", str(root))
            self.assertEqual(code, 0)
            self.assertIn("PASS", out)
            write(
                root,
                "alpha/src/lib.rs",
                "pub fn a() { Some(1).unwrap(); Some(2).unwrap(); }\n",
            )
            code, _, err = self.run_main("--root", str(root))
            self.assertEqual(code, 1)
            self.assertIn("alpha: unwrap rose from 1 to 2", err)

    def test_a_missing_baseline_is_an_error(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            workspace(root, [])
            code, _, err = self.run_main("--root", str(root))
        self.assertEqual(code, 1)
        self.assertIn("missing", err)

    def test_report_prints_a_row_per_crate(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            workspace(root, ["alpha"])
            write(root, "alpha/src/lib.rs", "pub fn a() {}\n")
            code, out, _ = self.run_main("--root", str(root), "--report")
        self.assertEqual(code, 0)
        self.assertIn("alpha", out)


if __name__ == "__main__":
    unittest.main()
