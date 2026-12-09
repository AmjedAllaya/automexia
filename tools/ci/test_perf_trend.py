"""Contract tests for the same-run speedup checker and its manifest."""
from copy import deepcopy
import importlib
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parents[1]
sys.path.insert(0, str(TOOLS))
trend = importlib.import_module("perf_trend")


def manifest():
    return {
        "schema": 1,
        "runs": [
            {"id": "one", "package": "pkg-one", "bench": "bench_one", "filter": "group_one",
             "source": "pkg-one/benches/bench_one.rs", "paths": ["pkg-one/", "shared/file.rs"]},
            {"id": "two", "package": "pkg-two", "bench": "bench_two", "filter": "group_two",
             "source": "pkg-two/benches/bench_two.rs", "paths": ["pkg-two/"]},
        ],
        "rules": [
            {"id": "rule-one", "run": "one", "fix": "first fix", "slow": "group_one/old",
             "fast": "group_one/new", "min_speedup": 5},
            {"id": "rule-two", "run": "two", "fix": "second fix", "slow": "group_two/old",
             "fast": "group_two/new", "min_speedup": 2.5},
        ],
    }


def write_estimate(root, benchmark, median):
    directory = Path(root).joinpath(*benchmark.split("/")) / "new"
    directory.mkdir(parents=True)
    (directory / "estimates.json").write_text(
        json.dumps({"mean": {"point_estimate": median * 1.1}, "median": {"point_estimate": median}}),
        encoding="utf-8")


class ManifestTests(unittest.TestCase):
    def test_repository_manifest_is_valid_and_every_benchmark_is_declared_in_source(self):
        document = trend.load_manifest()
        for run in document["runs"]:
            source = ROOT / run["source"]
            self.assertTrue(source.is_file(), run["source"])
            text = source.read_text(encoding="utf-8")
            self.assertEqual((ROOT / run["source"]).parent.name, "benches")
            self.assertIn(f'name = "{run["bench"]}"',
                          (ROOT / run["source"]).parents[1].joinpath("Cargo.toml").read_text(encoding="utf-8"))
            self.assertIn(run["filter"].rstrip("_"), text, run["filter"])
        by_run = {run["id"]: ROOT / run["source"] for run in document["runs"]}
        for rule in document["rules"]:
            text = by_run[rule["run"]].read_text(encoding="utf-8")
            group, function = rule["slow"].split("/"), rule["fast"].split("/")
            self.assertEqual(group[0], function[0], "a rule compares two series of one group")
            # A group id may be formatted at run time, so each fixed piece must appear.
            for piece in [part for part in re.split(r"[0-9]+", group[0]) if part]:
                self.assertIn(piece, text, f"{rule['id']}: group piece {piece!r}")
            for name in (group[1], function[1]):
                self.assertIn(f'"{name}"', text, f"{rule['id']}: benchmark {name!r}")

    def test_every_repository_path_exists(self):
        for run in trend.load_manifest()["runs"]:
            for path in run["paths"]:
                self.assertTrue((ROOT / path).exists(), path)

    def test_thresholds_leave_room_below_the_measured_speedups(self):
        # The lowest speedup observed for each fix across the runs made while
        # adding it (cloud container, release profile); a gate at or above these
        # would fail on ordinary noise.
        measured = {"hook-burst-adaptive": 17, "hook-first-call-adaptive": 2.2,
                    "audit-open-10k-checkpoint": 11.8, "audit-open-80k-checkpoint": 98,
                    "recovery-idle-checkpoint": 80_000}
        rules = {rule["id"]: rule for rule in trend.load_manifest()["rules"]}
        self.assertEqual(set(rules), set(measured))
        for name, speedup in measured.items():
            self.assertLessEqual(rules[name]["min_speedup"], speedup / 1.75, name)

    def test_malformed_manifests_are_rejected(self):
        mutations = {
            "schema": lambda m: m.update(schema=2),
            "extra field": lambda m: m.update(extra=1),
            "no runs": lambda m: m.update(runs=[]),
            "no rules": lambda m: m.update(rules=[]),
            "duplicate run": lambda m: m["runs"].append(deepcopy(m["runs"][0])),
            "duplicate rule": lambda m: m["rules"].append(deepcopy(m["rules"][0])),
            "unknown run": lambda m: m["rules"][0].update(run="three"),
            "same benchmark": lambda m: m["rules"][0].update(fast=m["rules"][0]["slow"]),
            "no speedup demanded": lambda m: m["rules"][0].update(min_speedup=1),
            "absurd speedup": lambda m: m["rules"][0].update(min_speedup=10**9),
            "boolean speedup": lambda m: m["rules"][0].update(min_speedup=True),
            "path escape": lambda m: m["runs"][0].update(paths=["../outside"]),
            "absolute path": lambda m: m["runs"][0].update(paths=["/etc"]),
            "shell metacharacters": lambda m: m["runs"][0].update(filter="a;rm -rf"),
            "bad package": lambda m: m["runs"][0].update(package="a b"),
            "control character": lambda m: m["rules"][0].update(fix="a\nb"),
            "traversing benchmark id": lambda m: m["rules"][0].update(slow="../x/y"),
        }
        for name, mutate in mutations.items():
            document = manifest()
            mutate(document)
            with self.subTest(name), self.assertRaises(trend.TrendError):
                trend.validate_manifest(document)

    def test_duplicate_keys_oversized_and_linked_files_are_rejected(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            duplicate = root / "duplicate.json"
            duplicate.write_text('{"schema": 1, "schema": 1}', encoding="utf-8")
            with self.assertRaises(trend.TrendError):
                trend.read_json(duplicate, 1000, "fixture")
            big = root / "big.json"
            big.write_text("[" + "1," * 5000 + "1]", encoding="utf-8")
            with self.assertRaises(trend.TrendError):
                trend.read_json(big, 1000, "fixture")
            link = root / "link.json"
            try:
                link.symlink_to(duplicate)
            except OSError:
                self.skipTest("symbolic links are unavailable")
            with self.assertRaises(trend.TrendError):
                trend.read_json(link, 1000, "fixture")


class PlanTests(unittest.TestCase):
    def test_changed_files_select_only_the_runs_they_can_affect(self):
        document = trend.validate_manifest(manifest())
        ids = lambda changed: [run["id"] for run in trend.affected_runs(document, changed)]
        self.assertEqual(ids(["pkg-one/src/lib.rs"]), ["one"])
        self.assertEqual(ids(["shared/file.rs"]), ["one"])
        self.assertEqual(ids(["pkg-two/benches/bench_two.rs", "README.md"]), ["two"])
        self.assertEqual(ids(["pkg-one/a.rs", "pkg-two/b.rs"]), ["one", "two"])
        self.assertEqual(ids(["README.md", "docs/x.md"]), [])
        # A directory prefix needs its separator, and a file must match exactly.
        self.assertEqual(ids(["pkg-one-extra/src/lib.rs", "shared/file.rs.bak"]), [])

    def test_unknown_base_runs_everything(self):
        document = trend.validate_manifest(manifest())
        self.assertEqual(len(trend.affected_runs(document, None)), 2)
        for base in (None, "", "main", "0" * 40, "g" * 40, "a" * 39):
            self.assertIsNone(trend.changed_files(base), base)

    def test_only_narrows_the_plan_and_rejects_unknown_runs(self):
        document = trend.validate_manifest(manifest())
        runs = document["runs"]
        self.assertEqual(trend.only(runs, None), runs)
        self.assertEqual([r["id"] for r in trend.only(runs, ["two"])], ["two"])
        self.assertEqual([r["id"] for r in trend.only(runs, ["two", "one"])], ["one", "two"])
        for names in (["three"], ["one", "nope"]):
            with self.assertRaises(trend.TrendError):
                trend.only(runs, names)
        # A run the changed files do not select cannot be forced by name.
        with self.assertRaises(trend.TrendError):
            trend.only(trend.affected_runs(document, ["pkg-one/src/lib.rs"]), ["two"])

    def test_changed_files_come_from_git(self):
        with TemporaryDirectory() as directory:
            repository = Path(directory)

            def git(*argv):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                                "-c", "commit.gpgsign=false", *argv], cwd=repository, check=True,
                               capture_output=True)
            git("init", "-q")
            (repository / "a.txt").write_text("1", encoding="utf-8")
            git("add", ".")
            git("commit", "-q", "-m", "first")
            base = subprocess.run(["git", "rev-parse", "HEAD"], cwd=repository, check=True,
                                  capture_output=True).stdout.decode().strip()
            (repository / "dir").mkdir()
            (repository / "dir" / "b file.txt").write_text("2", encoding="utf-8")
            git("add", ".")
            git("commit", "-q", "-m", "second")
            self.assertEqual(trend.changed_files(base, repository), ["dir/b file.txt"])
            self.assertIsNone(trend.changed_files("1" * 40, repository))


class JudgeTests(unittest.TestCase):
    def judged(self, medians):
        document = trend.validate_manifest(manifest())
        with TemporaryDirectory() as directory:
            for name, value in medians.items():
                write_estimate(directory, name, value)
            return trend.judge(document, document["runs"], Path(directory))

    def test_a_kept_fix_passes_and_reports_its_speedup(self):
        verdicts, metrics = self.judged({"group_one/old": 1000, "group_one/new": 100,
                                         "group_two/old": 900, "group_two/new": 300})
        self.assertEqual([v["status"] for v in verdicts], ["pass", "pass"])
        self.assertAlmostEqual(verdicts[0]["speedup"], 10.0)
        self.assertEqual(metrics["group_two/new"], 300.0)

    def test_a_lost_fix_fails_even_when_both_series_slow_down_together(self):
        verdicts, _ = self.judged({"group_one/old": 4_000_000, "group_one/new": 1_000_000,
                                   "group_two/old": 900, "group_two/new": 300})
        self.assertEqual(verdicts[0]["status"], "fail")
        self.assertAlmostEqual(verdicts[0]["speedup"], 4.0)
        self.assertEqual(verdicts[1]["status"], "pass")

    def test_the_threshold_is_inclusive(self):
        verdicts, _ = self.judged({"group_one/old": 500, "group_one/new": 100,
                                   "group_two/old": 250, "group_two/new": 100})
        self.assertEqual([v["status"] for v in verdicts], ["pass", "pass"])

    def test_a_missing_or_invalid_measurement_is_a_failure_not_a_pass(self):
        verdicts, _ = self.judged({"group_one/old": 1000, "group_two/old": 900, "group_two/new": 300})
        self.assertEqual(verdicts[0]["status"], "fail")
        self.assertIsNone(verdicts[0]["speedup"])
        self.assertIn("group_one/new", verdicts[0]["reason"])
        document = trend.validate_manifest(manifest())
        for bad in (0, -5, float("inf"), "fast", None, True):
            with TemporaryDirectory() as directory:
                write_estimate(directory, "group_one/old", 1000)
                path = Path(directory) / "group_one" / "new" / "new"
                path.mkdir(parents=True)
                (path / "estimates.json").write_text(
                    json.dumps({"median": {"point_estimate": bad}}).replace("Infinity", "1e999"),
                    encoding="utf-8")
                verdicts, _ = trend.judge(document, document["runs"][:1], Path(directory))
                self.assertEqual(verdicts[0]["status"], "fail", bad)

    def test_only_the_selected_runs_are_judged(self):
        document = trend.validate_manifest(manifest())
        with TemporaryDirectory() as directory:
            write_estimate(directory, "group_two/old", 900)
            write_estimate(directory, "group_two/new", 300)
            verdicts, metrics = trend.judge(document, document["runs"][1:], Path(directory))
        self.assertEqual([v["id"] for v in verdicts], ["rule-two"])
        self.assertEqual(set(metrics), {"group_two/old", "group_two/new"})


class RunTests(unittest.TestCase):
    def test_cargo_is_launched_with_a_typed_argument_vector(self):
        document = trend.validate_manifest(manifest())
        argv = trend.cargo_argv(document["runs"][0])
        self.assertEqual(argv[:3], ["cargo", "bench", "--locked"])
        self.assertEqual(argv[argv.index("--") + 1:], ["group_one"])
        self.assertEqual(argv[argv.index("-p") + 1], "pkg-one")
        self.assertEqual(argv[argv.index("--bench") + 1], "bench_one")
        configs = [argv[i + 1] for i, part in enumerate(argv) if part == "--config"]
        self.assertEqual(configs, list(trend.BUILD_OVERRIDES))
        self.assertTrue(all(isinstance(part, str) and "\n" not in part for part in argv))

    def test_stale_results_are_cleared_and_failures_are_named(self):
        document = trend.validate_manifest(manifest())
        with TemporaryDirectory() as directory:
            root = Path(directory)
            criterion = root / "target" / "criterion"
            write_estimate(criterion, "group_one/old", 1000)
            write_estimate(criterion, "group_one/new", 100)  # stale: no fresh run produced it
            calls = []

            def executor(argv, cwd, timeout):
                calls.append((list(argv), cwd, timeout))
                if "pkg-two" in argv:
                    write_estimate(criterion, "group_two/old", 900)
                    write_estimate(criterion, "group_two/new", 100)
                    return 0
                return 101
            verdicts, metrics, failed = trend.run_benchmarks(document, document["runs"], criterion, executor, root)
        self.assertEqual(failed, ["one"])
        self.assertEqual([c[2] for c in calls], [trend.RUN_TIMEOUT_SECONDS] * 2)
        self.assertEqual([v["status"] for v in verdicts], ["fail", "pass"])
        self.assertNotIn("group_one/old", metrics)

    def test_clearing_refuses_paths_outside_the_build_output(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "target").mkdir()
            outside = root / "keep"
            outside.mkdir()
            (outside / "file").write_text("x", encoding="utf-8")
            for path in (outside, root, root / "target" / ".." / "keep"):
                with self.subTest(path=path), self.assertRaises(trend.TrendError):
                    trend.remove_stale_results(path, root)
            self.assertTrue((outside / "file").exists())

    def test_command_line_plan_run_and_summary(self):
        document = manifest()
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "manifest.json"
            path.write_text(json.dumps(document), encoding="utf-8")
            output = root / "github-output"
            self.assertEqual(trend.main(["plan", "--manifest", str(path), "--github-output", str(output)]), 0)
            self.assertEqual(output.read_text(encoding="utf-8"), "run=true\n")
            # With every measurement present, evaluate prints and passes.
            criterion = root / "criterion"
            for name, value in (("group_one/old", 1000), ("group_one/new", 100),
                                ("group_two/old", 900), ("group_two/new", 300)):
                write_estimate(criterion, name, value)
            self.assertEqual(trend.main(["evaluate", "--manifest", str(path), "--criterion-root", str(criterion)]), 0)
            # Replace one series with a lone estimate for the wrong benchmark:
            # evaluate fails with exit 1 and names the gap, it does not crash.
            (criterion / "group_one" / "new" / "new" / "estimates.json").unlink()
            (criterion / "group_one" / "new" / "new").rmdir()
            (criterion / "group_one" / "new" / "new").parent.rmdir()
            write_estimate(criterion, "group_one/other", 100)
            self.assertEqual(trend.main(["evaluate", "--manifest", str(path), "--criterion-root", str(criterion)]), 1)
            self.assertEqual(trend.main(["evaluate", "--manifest", str(root / "missing.json")]), 2)

    def test_summary_names_failures_and_an_empty_plan(self):
        document = trend.validate_manifest(manifest())
        verdicts = [{"id": "rule-one", "fix": "first fix", "slow": "a/b", "fast": "a/c", "min_speedup": 5.0,
                     "speedup": 2.0, "status": "fail", "reason": "the fix no longer outruns the behavior it replaced"}]
        text = trend.render_summary(trend.build_document(document["runs"][:1], verdicts, {"a/b": 2e6, "a/c": 1e6}, "a" * 40))
        self.assertIn("FAIL", text)
        self.assertIn("| `a/b` | 2 ms |", text)
        self.assertIn("No performance-sensitive file changed",
                      trend.render_summary(trend.build_document([], [], {}, "a" * 40)))


class CompareTests(unittest.TestCase):
    def test_compare_flags_only_large_slowdowns_and_ignores_unshared_benchmarks(self):
        def build(metrics):
            return trend.build_document([], [], metrics, "b" * 40)
        rows = trend.compare_trends(build({"a/x": 100.0, "a/y": 100.0, "a/old": 5.0}),
                                    build({"a/x": 130.0, "a/y": 110.0, "a/new": 5.0}))
        self.assertEqual([r["benchmark"] for r in rows], ["a/x", "a/y"])
        self.assertEqual([r["slower"] for r in rows], [True, False])
        self.assertAlmostEqual(rows[0]["change_percent"], 30.0)

    def test_trend_files_round_trip_and_reject_tampering(self):
        document = trend.build_document([], [], {"a/x": 12.5}, "c" * 40)
        with TemporaryDirectory() as directory:
            path = Path(directory) / "trend.json"
            path.write_text(json.dumps(document), encoding="utf-8")
            self.assertEqual(trend.load_trend(path)["metrics"], {"a/x": 12.5})
            for mutate in (lambda d: d.update(kind="other"), lambda d: d.update(extra=1),
                           lambda d: d["metrics"].update({"../x": 1.0}),
                           lambda d: d["metrics"].update({"a/x": -1.0})):
                broken = deepcopy(document)
                mutate(broken)
                path.write_text(json.dumps(broken), encoding="utf-8")
                with self.assertRaises(trend.TrendError):
                    trend.load_trend(path)

    def test_human_units(self):
        self.assertEqual(trend.human(950), "950 ns")
        self.assertEqual(trend.human(1_500), "1.5 us")
        self.assertEqual(trend.human(24_200_000), "24.2 ms")
        self.assertEqual(trend.human(2_000_000_000), "2 s")


if __name__ == "__main__":
    unittest.main()
