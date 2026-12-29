"""Contract tests for the same-run speedup checker and its manifest."""
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
import importlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
import zipfile
from source_map import SourceTree

TOOLS = Path(__file__).resolve().parent
ROOT = SourceTree.at(TOOLS.parents[1])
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



def trend_document(speedups, metrics=None, commit="a" * 40, status="pass"):
    """A trend file whose rules measured the given speedups (None means unmeasured)."""
    rules = [{"id": name, "fix": "a fix", "slow": "g/slow", "fast": "g/fast", "min_speedup": 2.0,
              "speedup": value, "status": status if value is not None else "fail", "reason": ""}
             for name, value in speedups.items()]
    return trend.build_document([{"id": "one"}], rules, metrics or {}, commit)


def recorded(*speedups, metric=None):
    """A history whose records carry ``rule-one`` speedups, oldest first."""
    records = [{"commit": f"{index:040x}", "measured_on": "2026-01-05",
                "speedups": {"rule-one": value}, "metrics": {"g/fast": metric or 100.0}}
               for index, value in enumerate(speedups, 1)]
    return {"schema": 1, "kind": "performance-trend-history", "records": records}


class HistoryTests(unittest.TestCase):
    def test_a_history_round_trips_and_the_empty_one_is_valid(self):
        document = recorded(10.0, 12.0)
        self.assertEqual(trend.validate_history(deepcopy(document)), document)
        self.assertEqual(trend.validate_history(trend.empty_history())["records"], [])
        with TemporaryDirectory() as directory:
            path = Path(directory) / "history.json"
            path.write_text(json.dumps(document), encoding="utf-8")
            self.assertEqual(trend.load_history(path), document)

    def test_malformed_histories_are_rejected(self):
        def mutate(change):
            document = recorded(10.0)
            change(document)
            return document
        record = lambda d: d["records"][0]
        for name, broken in {
            "unknown field": mutate(lambda d: d.update(extra=1)),
            "wrong kind": mutate(lambda d: d.update(kind="performance-trend")),
            "wrong schema": mutate(lambda d: d.update(schema=2)),
            "boolean schema": mutate(lambda d: d.update(schema=True)),
            "short commit": mutate(lambda d: record(d).update(commit="abc")),
            "upper case commit": mutate(lambda d: record(d).update(commit="A" * 40)),
            "text date": mutate(lambda d: record(d).update(measured_on="last week")),
            "impossible date": mutate(lambda d: record(d).update(measured_on="2026-13-40")),
            "zero speedup": mutate(lambda d: record(d)["speedups"].update({"rule-one": 0})),
            "negative median": mutate(lambda d: record(d)["metrics"].update({"g/fast": -1.0})),
            "boolean speedup": mutate(lambda d: record(d)["speedups"].update({"rule-one": True})),
            "traversing name": mutate(lambda d: record(d)["metrics"].update({"../x": 1.0})),
            "bad rule id": mutate(lambda d: record(d)["speedups"].update({"Rule One": 1.0})),
            "extra record field": mutate(lambda d: record(d).update(note="x")),
            "too many records": recorded(*([5.0] * (trend.HISTORY_LIMIT + 1))),
            "records not a list": mutate(lambda d: d.update(records={})),
        }.items():
            with self.subTest(name), self.assertRaises(trend.TrendError):
                trend.validate_history(broken)

    def test_history_files_must_be_small_regular_non_duplicated_json(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            big = root / "big.json"
            big.write_bytes(b" " * (trend.MAX_HISTORY_BYTES + 1))
            duplicate = root / "duplicate.json"
            duplicate.write_text('{"schema": 1, "schema": 1}', encoding="utf-8")
            real = root / "real.json"
            real.write_text(json.dumps(recorded(10.0)), encoding="utf-8")
            link = root / "link.json"
            link.symlink_to(real)
            for path in (big, duplicate, link, root / "missing.json", root):
                with self.subTest(path=path.name), self.assertRaises(trend.TrendError):
                    trend.load_history(path)

    def test_a_trend_file_with_a_malformed_rule_is_rejected(self):
        document = trend_document({"rule-one": 10.0})
        with TemporaryDirectory() as directory:
            path = Path(directory) / "trend.json"
            for mutate in (lambda d: d["rules"][0].update(speedup=0), lambda d: d["rules"][0].update(status="skip"),
                           lambda d: d["rules"][0].update(id="Bad Id"), lambda d: d["rules"][0].pop("reason"),
                           lambda d: d.update(commit="short"), lambda d: d.update(runs="one")):
                broken = deepcopy(document)
                mutate(broken)
                path.write_text(json.dumps(broken), encoding="utf-8")
                with self.assertRaises(trend.TrendError):
                    trend.load_trend(path)
            path.write_text(json.dumps(document), encoding="utf-8")
            self.assertEqual(trend.load_trend(path)["rules"][0]["id"], "rule-one")


class AssessTests(unittest.TestCase):
    def assessed(self, speedup, history, metrics=None):
        document = trend_document({"rule-one": speedup}, metrics)
        return document, trend.assess_trend(document, history)

    def test_too_few_records_only_collect(self):
        for history in (recorded(), recorded(10.0, 10.0)):
            _, assessment = self.assessed(1.0, history)
            self.assertEqual(assessment["rules"][0]["status"], "collecting")
            self.assertEqual(assessment["rules"][0]["samples"], len(history["records"]))
            self.assertIsNone(assessment["rules"][0]["baseline"])

    def test_a_speedup_near_its_baseline_is_steady(self):
        _, assessment = self.assessed(9.0, recorded(10.0, 12.0, 8.0))
        row = assessment["rules"][0]
        self.assertEqual((row["status"], row["baseline"]), ("steady", 10.0))
        self.assertAlmostEqual(row["change_percent"], -10.0)

    def test_a_speedup_that_lost_most_of_its_advantage_is_drift(self):
        _, assessment = self.assessed(5.9, recorded(10.0, 10.0, 10.0))
        self.assertEqual(assessment["rules"][0]["status"], "drift")

    def test_the_drift_boundary_is_exclusive(self):
        _, assessment = self.assessed(6.0, recorded(10.0, 10.0, 10.0))
        self.assertEqual(assessment["rules"][0]["status"], "steady")

    def test_a_faster_run_is_never_drift(self):
        _, assessment = self.assessed(500.0, recorded(10.0, 10.0, 10.0))
        self.assertEqual(assessment["rules"][0]["status"], "steady")

    def test_the_drift_line_is_a_share_of_the_baseline(self):
        _, assessment = self.assessed(9.0, recorded(10.0, 10.0, 10.0))
        self.assertAlmostEqual(assessment["rules"][0]["limit"], 6.0)
        _, assessment = self.assessed(9.0, recorded(10.0))
        self.assertIsNone(assessment["rules"][0]["limit"])

    def test_a_baseline_far_above_the_floor_is_capped_so_timer_noise_is_not_drift(self):
        # The recovery rule measured 95,600x, 171,000x and 187,000x on one commit:
        # its fast side is a few hundred nanoseconds, so the ratio swings by 2x.
        document = trend_document({"recovery": 95600.0})
        document["rules"][0]["min_speedup"] = 100.0
        assessment = trend.assess_trend(document, {"schema": 1, "kind": "performance-trend-history", "records": [
            {"commit": f"{index:040x}", "measured_on": "2026-01-05", "speedups": {"recovery": value}, "metrics": {}}
            for index, value in enumerate((95600.0, 171000.0, 187000.0), 1)]})
        row = assessment["rules"][0]
        self.assertEqual((row["status"], row["baseline"]), ("steady", 171000.0))
        self.assertAlmostEqual(row["limit"], 100.0 * trend.DRIFT_CAP_FACTOR * trend.DRIFT_FRACTION)

    def test_a_capped_baseline_still_catches_a_fast_side_that_became_much_slower(self):
        history = recorded(1.0e5, 1.0e5, 1.0e5)
        line = 2.0 * trend.DRIFT_CAP_FACTOR * trend.DRIFT_FRACTION   # the fixture rule's floor is 2x
        _, assessment = self.assessed(line - 0.001, history)
        self.assertEqual(assessment["rules"][0]["status"], "drift")
        _, assessment = self.assessed(line, history)
        self.assertEqual(assessment["rules"][0]["status"], "steady")

    def test_the_cap_follows_each_rules_own_floor(self):
        for floor, speedup, status in ((0.5, 14.0, "drift"), (0.5, 15.0, "steady"),
                                       (4.0, 119.0, "drift"), (4.0, 120.0, "steady")):
            document = trend_document({"rule-one": speedup})
            document["rules"][0]["min_speedup"] = floor
            assessment = trend.assess_trend(document, recorded(1000.0, 1000.0, 1000.0))
            self.assertEqual(assessment["rules"][0]["status"], status, (floor, speedup))

    def test_a_baseline_below_the_cap_is_not_changed_by_it(self):
        _, assessment = self.assessed(5.9, recorded(99.0, 99.0, 99.0))
        self.assertAlmostEqual(assessment["rules"][0]["limit"], 99.0 * trend.DRIFT_FRACTION)
        self.assertEqual(assessment["rules"][0]["status"], "drift")

    def test_the_baseline_is_a_median_so_one_outlier_does_not_move_it(self):
        _, assessment = self.assessed(9.0, recorded(10.0, 10.0, 1000.0, 10.0, 10.0))
        self.assertEqual(assessment["rules"][0]["baseline"], 10.0)

    def test_only_the_newest_records_form_the_baseline(self):
        old = [100.0] * 20
        _, assessment = self.assessed(9.0, recorded(*old, *([10.0] * trend.BASELINE_WINDOW)))
        self.assertEqual(assessment["rules"][0]["baseline"], 10.0)
        self.assertEqual(assessment["records"], trend.BASELINE_WINDOW)

    def test_a_rule_without_history_collects_while_others_are_judged(self):
        document = trend_document({"rule-one": 1.0, "rule-new": 50.0})
        assessment = trend.assess_trend(document, recorded(10.0, 10.0, 10.0))
        self.assertEqual([row["status"] for row in assessment["rules"]], ["drift", "collecting"])

    def test_an_unmeasured_rule_is_reported_and_never_judged_as_drift(self):
        document = trend_document({"rule-one": None})
        assessment = trend.assess_trend(document, recorded(10.0, 10.0, 10.0))
        self.assertEqual(assessment["rules"][0]["status"], "unmeasured")

    def test_median_times_are_only_flagged_not_failed(self):
        _, assessment = self.assessed(10.0, recorded(10.0, 10.0, 10.0, metric=100.0), {"g/fast": 130.0, "g/other": 1.0})
        rows = {row["benchmark"]: row for row in assessment["metrics"]}
        self.assertTrue(rows["g/fast"]["slower"])
        self.assertAlmostEqual(rows["g/fast"]["change_percent"], 30.0)
        self.assertEqual((rows["g/other"]["slower"], rows["g/other"]["baseline_ns"]), (False, None))
        _, assessment = self.assessed(10.0, recorded(10.0, 10.0, 10.0, metric=100.0), {"g/fast": 125.0})
        self.assertFalse(assessment["metrics"][0]["slower"])


class RecordingTests(unittest.TestCase):
    def decision(self, speedups, history, status="pass"):
        document = trend_document(speedups, status=status)
        return trend.record_decision(document, trend.assess_trend(document, history))

    def test_a_passing_steady_run_is_recorded(self):
        self.assertEqual(self.decision({"rule-one": 10.0}, recorded(10.0, 10.0, 10.0)), (True, ""))
        self.assertTrue(self.decision({"rule-one": 10.0}, recorded())[0])

    def test_a_failing_drifting_or_empty_run_is_not_recorded(self):
        self.assertFalse(self.decision({"rule-one": 1.5}, recorded(), status="fail")[0])
        self.assertFalse(self.decision({"rule-one": None}, recorded())[0])
        drifted = self.decision({"rule-one": 1.0}, recorded(10.0, 10.0, 10.0))
        self.assertEqual(drifted[0], False)
        self.assertIn("drift", drifted[1])
        self.assertFalse(self.decision({}, recorded())[0])

    def test_a_record_keeps_only_passing_speedups_and_validates(self):
        document = trend_document({"rule-one": 10.0, "rule-two": 4.0}, {"g/fast": 5.0})
        document["rules"][1]["status"] = "fail"
        record = trend.history_record(document, "2026-02-03")
        self.assertEqual(record, {"commit": "a" * 40, "measured_on": "2026-02-03",
                                  "speedups": {"rule-one": 10.0}, "metrics": {"g/fast": 5.0}})
        trend.validate_history({"schema": 1, "kind": "performance-trend-history", "records": [record]})
        with self.assertRaises(trend.TrendError):
            trend.history_record(document, "2026-02-30")


class AssessCommandTests(unittest.TestCase):
    def setUp(self):
        self.directory = TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.enterContext(redirect_stdout(io.StringIO()))

    def write(self, name, document):
        path = self.root / name
        path.write_text(json.dumps(document), encoding="utf-8")
        return str(path)

    def assess(self, speedup, history=None, *extra, status="pass"):
        arguments = ["assess", "--trend", self.write("trend.json", trend_document({"rule-one": speedup}, {"g/fast": 100.0}, status=status)),
                     "--output-history", str(self.root / "out" / "history.json"),
                     "--summary", str(self.root / "summary.md"), "--measured-on", "2026-03-02", *extra]
        if history is not None:
            arguments += ["--history", self.write("history.json", history)]
        return trend.main(arguments)

    def output(self):
        return json.loads((self.root / "out" / "history.json").read_text(encoding="utf-8"))

    def test_the_first_run_starts_the_history(self):
        self.assertEqual(self.assess(10.0), 0)
        records = self.output()["records"]
        self.assertEqual([item["measured_on"] for item in records], ["2026-03-02"])
        self.assertEqual(records[0]["speedups"], {"rule-one": 10.0})
        text = (self.root / "summary.md").read_text(encoding="utf-8")
        self.assertIn("collecting (0 of 3 runs)", text)
        self.assertIn("Recorded this run in the history (1 in total)", text)

    def test_a_steady_run_extends_the_history(self):
        self.assertEqual(self.assess(10.0, recorded(10.0, 11.0, 9.0)), 0)
        self.assertEqual(len(self.output()["records"]), 4)

    def test_drift_fails_names_the_rule_and_leaves_the_history_unchanged(self):
        history = recorded(10.0, 10.0, 10.0)
        with redirect_stdout(io.StringIO()) as captured:
            self.assertEqual(self.assess(2.0, history, "--annotate"), 1)
        self.assertEqual(self.output(), history)
        self.assertIn("::error title=Performance drift::rule-one speedup 2x is under its drift line of 6x (baseline 10x)",
                      captured.getvalue())
        self.assertIn("DRIFT", (self.root / "summary.md").read_text(encoding="utf-8"))
        self.assertIn("not recorded", captured.getvalue())

    def test_the_summary_shows_the_drift_line_next_to_the_baseline(self):
        self.assertEqual(self.assess(10.0, recorded(10.0, 10.0, 10.0)), 0)
        text = (self.root / "summary.md").read_text(encoding="utf-8")
        self.assertIn("| Rule | Speedup | Baseline | Drift below | Change | Result |", text)
        self.assertIn("| `rule-one` | 10x | 10x | 6x | +0% | steady |", text)
        self.assertIn("at most 50 times the rule's floor", text)

    def test_a_huge_swing_far_above_the_floor_is_recorded_and_a_collapse_is_named(self):
        history = recorded(1.0e5, 1.0e5, 1.0e5)
        self.assertEqual(self.assess(3000.0, history), 0)
        self.assertEqual(len(self.output()["records"]), 4)
        with redirect_stdout(io.StringIO()) as captured:
            self.assertEqual(self.assess(59.0, history, "--annotate"), 1)
        self.assertIn("rule-one speedup 59x is under its drift line of 60x (baseline 1e+05x)", captured.getvalue())
        self.assertEqual(self.output(), history)

    def test_a_failed_rule_fails_and_is_not_recorded(self):
        self.assertEqual(self.assess(1.5, recorded(), status="fail"), 1)
        self.assertEqual(self.output()["records"], [])

    def test_a_new_baseline_ignores_the_history_and_accepts_the_new_level(self):
        history = recorded(10.0, 10.0, 10.0)
        self.assertEqual(self.assess(2.0, history, "--fresh"), 0)
        self.assertEqual([item["speedups"] for item in self.output()["records"]], [{"rule-one": 2.0}])
        self.assertIn("new baseline was requested", (self.root / "summary.md").read_text(encoding="utf-8"))

    def test_a_broken_history_is_named_and_replaced_not_trusted(self):
        broken = recorded(10.0)
        broken["records"][0]["commit"] = "nope"
        with redirect_stdout(io.StringIO()) as captured:
            self.assertEqual(self.assess(10.0, broken), 0)
        self.assertIn("recorded history was ignored", captured.getvalue())
        self.assertEqual(len(self.output()["records"]), 1)

    def test_a_missing_history_file_is_the_normal_first_run(self):
        arguments = ["assess", "--trend", self.write("trend.json", trend_document({"rule-one": 10.0})),
                     "--history", str(self.root / "absent.json"), "--output-history", str(self.root / "history.json")]
        with redirect_stdout(io.StringIO()) as captured:
            self.assertEqual(trend.main(arguments), 0)
        self.assertNotIn("ignored", captured.getvalue())

    def test_the_history_is_bounded(self):
        history = recorded(*([10.0] * trend.HISTORY_LIMIT))
        self.assertEqual(self.assess(10.0, history), 0)
        records = self.output()["records"]
        self.assertEqual(len(records), trend.HISTORY_LIMIT)
        self.assertEqual(records[-1]["measured_on"], "2026-03-02")
        self.assertEqual(records[0]["commit"], history["records"][1]["commit"])

    def test_bad_inputs_exit_with_the_input_error_code(self):
        good = self.write("trend.json", trend_document({"rule-one": 10.0}))
        for arguments in (["assess", "--trend", str(self.root / "missing.json")],
                          ["assess", "--trend", good, "--measured-on", "yesterday"]):
            with self.subTest(arguments=arguments), redirect_stderr(io.StringIO()):
                self.assertEqual(trend.main(arguments), 2)

    def test_annotations_flag_slower_medians_without_failing(self):
        history = recorded(10.0, 10.0, 10.0, metric=50.0)
        with redirect_stdout(io.StringIO()) as captured:
            self.assertEqual(self.assess(10.0, history, "--annotate"), 0)
        self.assertIn("::warning title=Slower median::g/fast median 100 ns against a baseline of 50 ns",
                      captured.getvalue())



WORKFLOW = ROOT / ".github/workflows/performance-trend.yml"
FAKE_GH = """#!/bin/sh
# Stands in for the GitHub CLI: the endpoint decides the answer.
case "$2" in
  */actions/artifacts\\?name=*)
    [ -z "$FAKE_LIST_FAILS" ] || exit 1
    printf '%s\\n' "$FAKE_LIST"
    ;;
  */zip)
    [ -z "$FAKE_ZIP_FAILS" ] || exit 1
    cat "$FAKE_ZIP"
    ;;
  *) exit 2 ;;
esac
"""


@unittest.skipUnless(sys.platform == "linux" and shutil.which("bash") and shutil.which("unzip"),
                     "the workflow step is Bash on a hosted Linux runner and needs unzip")
class HistoryFetchStepTests(unittest.TestCase):
    """Runs the workflow's own fetch step against a stand-in for the GitHub CLI."""

    def setUp(self):
        import yaml
        job = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))["jobs"]["performance-trend"]
        (self.step,) = [step for step in job["steps"] if step.get("id") == "history"]
        self.directory = TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        bin_directory = self.root / "bin"
        bin_directory.mkdir()
        gh = bin_directory / "gh"
        gh.write_text(FAKE_GH, encoding="utf-8")
        gh.chmod(gh.stat().st_mode | stat.S_IXUSR)
        self.work = self.root / "work"
        self.work.mkdir()

    def archive(self, members):
        path = self.root / "artifact.zip"
        with zipfile.ZipFile(path, "w") as stream:
            for name, content in members.items():
                stream.writestr(name, content)
        return path

    def run_step(self, **fake):
        output = self.root / "github-output"
        output.write_text("", encoding="utf-8")
        environment = {"PATH": f"{self.root / 'bin'}{os.pathsep}{os.environ['PATH']}", "GH_TOKEN": "token",
                       "REPOSITORY": "owner/name", "NEW_BASELINE": "false", "GITHUB_OUTPUT": str(output)}
        environment.update({key: str(value) for key, value in fake.items()})
        completed = subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", self.step["run"]],
                                   cwd=self.work, env=environment, capture_output=True, text=True,
                                   timeout=60, check=False)
        return completed, output.read_text(encoding="utf-8").strip()

    def test_the_step_is_bash_and_never_fails_the_job_itself(self):
        self.assertEqual(self.step["shell"], "bash")
        completed, state = self.run_step(FAKE_LIST_FAILS="1")
        self.assertEqual((completed.returncode, state), (0, "state=failed"))

    def test_a_requested_new_baseline_fetches_nothing(self):
        completed, state = self.run_step(NEW_BASELINE="true", FAKE_LIST_FAILS="1")
        self.assertEqual((completed.returncode, state), (0, "state=fresh"))
        self.assertFalse((self.work / "target/performance/previous/history.json").exists())

    def test_no_earlier_history_is_the_normal_first_run(self):
        completed, state = self.run_step(FAKE_LIST="")
        self.assertEqual((completed.returncode, state), (0, "state=none"))
        self.assertNotIn("::warning", completed.stdout)

    def test_the_newest_history_is_extracted_without_trusting_other_members(self):
        archive = self.archive({"history.json": '{"kept": true}', "../escape.txt": "x", "other.txt": "y"})
        completed, state = self.run_step(FAKE_LIST="42", FAKE_ZIP=archive)
        self.assertEqual((completed.returncode, state), (0, "state=fetched"))
        previous = self.work / "target/performance/previous"
        self.assertEqual((previous / "history.json").read_text(encoding="utf-8"), '{"kept": true}')
        self.assertFalse((previous / "other.txt").exists())
        self.assertFalse((self.work / "escape.txt").exists())
        self.assertFalse((self.root / "escape.txt").exists())

    def test_every_way_of_not_getting_the_history_is_named_and_marked_failed(self):
        for name, fake in {
            "listing fails": {"FAKE_LIST_FAILS": "1"},
            "unexpected identifier": {"FAKE_LIST": "../../x"},
            "download fails": {"FAKE_LIST": "7", "FAKE_ZIP": "unused", "FAKE_ZIP_FAILS": "1"},
            "no history member": {"FAKE_LIST": "7", "FAKE_ZIP": None},
        }.items():
            with self.subTest(name):
                if name == "no history member":
                    fake = {"FAKE_LIST": "7", "FAKE_ZIP": self.archive({"other.txt": "y"})}
                completed, state = self.run_step(**fake)
                self.assertEqual((completed.returncode, state), (0, "state=failed"))
                self.assertIn("::warning title=History unavailable::", completed.stdout)
                self.assertFalse((self.work / "target/performance/previous/history.json").exists())


if __name__ == "__main__":
    unittest.main()
