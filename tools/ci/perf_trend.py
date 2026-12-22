#!/usr/bin/env python3
"""Same-run speedup checks and trend data for the performance fixes.

Shared hosted runners are too noisy for absolute latency gates, but a fix and
the behavior it replaced can be measured side by side in one process on one
machine. Each rule in ``tests/fixtures/performance/trend-rules-v1.json`` names
such a pair of Criterion benchmarks and the least speedup the fix must keep. A
fix that is lost or undone falls back toward 1x and fails its rule, whatever
the runner's speed; ordinary noise does not, because the thresholds sit well
below the measured speedups.

Subcommands:

* ``plan``     which benchmark runs the changed files make relevant
* ``run``      plan, execute the affected Criterion runs, judge the rules
* ``evaluate`` judge the rules against an existing Criterion output directory
* ``compare``  report the change between two trend files (informational)
* ``assess``   compare a trend file with the recorded history of earlier runs,
               flag a speedup that is drifting toward the behavior it replaced,
               and keep the history for the next run

Benchmarks are launched with a typed argument vector and a timeout, never
through a shell. Every file this tool reads is size bounded and validated.
"""
from __future__ import annotations

import argparse
import datetime
import json
import math
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
from typing import Callable, Sequence

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "tests/fixtures/performance/trend-rules-v1.json"
CRITERION_ROOT = ROOT / "target/criterion"

MAX_MANIFEST_BYTES = 64 * 1024
MAX_ESTIMATE_BYTES = 64 * 1024
MAX_TREND_BYTES = 256 * 1024
MAX_RUNS = 16
MAX_RULES = 64
MAX_PATHS_PER_RUN = 32
MAX_CHANGED_FILES = 100_000
RUN_TIMEOUT_SECONDS = 45 * 60
GIT_TIMEOUT_SECONDS = 120
SLOWER_PERCENT = 25.0

# History of earlier runs. The weekly workflow carries one history file from run
# to run, so every bound here also bounds what an artifact can feed back in.
MAX_HISTORY_BYTES = 2 * 1024 * 1024
HISTORY_LIMIT = 52          # records kept: a year of weekly runs
BASELINE_WINDOW = 8         # newest records a baseline is taken from
MIN_BASELINE = 3            # records a baseline needs before drift can be called
DRIFT_FRACTION = 0.6        # a speedup under this share of its baseline is drift
# A baseline counts for at most this many times its rule's floor. A speedup that
# far above its floor comes from a fast side so small that timer resolution moves
# it by a factor of two between runs on the same commit, so judging it against
# its own median would call noise drift. Capped, the line still catches a fast
# side that has become many times slower, which the floor alone would not.
DRIFT_CAP_FACTOR = 50.0

IDENTIFIER = re.compile(r"[a-z0-9][a-z0-9-]{0,63}")
CARGO_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")
CRITERION_ID = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,95}(/[A-Za-z0-9_][A-Za-z0-9_.-]{0,95}){0,3}")
FILTER = re.compile(r"[A-Za-z0-9_.|^$-]{1,128}")
RELATIVE_PATH = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_./-]{0,200}")
PLAIN_TEXT = re.compile(r"[^\x00-\x1f\x7f]{1,300}")
COMMIT = re.compile(r"[0-9a-f]{40}")
DATE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")


class TrendError(ValueError):
    """The manifest, a measurement or an input is outside its contract."""


# --- bounded input -----------------------------------------------------------

def read_json(path: Path, limit: int, label: str) -> object:
    try:
        if path.is_symlink() or not path.is_file():
            raise TrendError(f"{label} must be a regular file")
        with path.open("rb") as stream:
            raw = stream.read(limit + 1)
    except OSError as error:
        raise TrendError(f"{label} is unreadable") from error
    if len(raw) > limit:
        raise TrendError(f"{label} exceeds its byte limit")
    try:
        return json.loads(raw.decode("utf-8"), object_pairs_hook=_no_duplicates)
    except (UnicodeError, ValueError, RecursionError) as error:
        raise TrendError(f"{label} is not valid JSON") from error


def _no_duplicates(pairs: list[tuple[str, object]]) -> dict[str, object]:
    value: dict[str, object] = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("duplicate key")
        value[key] = item
    return value


def _exact(value: object, keys: set[str], label: str) -> dict:
    if not isinstance(value, dict) or set(value) != keys:
        raise TrendError(f"{label} has unexpected fields")
    return value


def _text(value: object, label: str) -> str:
    if not isinstance(value, str) or PLAIN_TEXT.fullmatch(value) is None:
        raise TrendError(f"{label} must be short plain text")
    return value


def _match(pattern: re.Pattern[str], value: object, label: str) -> str:
    if not isinstance(value, str) or pattern.fullmatch(value) is None:
        raise TrendError(f"{label} is malformed")
    return value


# --- manifest ----------------------------------------------------------------

def validate_manifest(value: object) -> dict:
    manifest = _exact(value, {"schema", "runs", "rules"}, "manifest")
    if type(manifest["schema"]) is not int or manifest["schema"] != 1:
        raise TrendError("unsupported manifest schema")
    runs, rules = manifest["runs"], manifest["rules"]
    if not isinstance(runs, list) or not 1 <= len(runs) <= MAX_RUNS:
        raise TrendError("run count is outside bounds")
    if not isinstance(rules, list) or not 1 <= len(rules) <= MAX_RULES:
        raise TrendError("rule count is outside bounds")
    run_ids: set[str] = set()
    for run in runs:
        _exact(run, {"id", "package", "bench", "filter", "source", "paths"}, "run")
        run_id = _match(IDENTIFIER, run["id"], "run id")
        if run_id in run_ids:
            raise TrendError("run ids must be unique")
        run_ids.add(run_id)
        _match(CARGO_NAME, run["package"], "run package")
        _match(CARGO_NAME, run["bench"], "run bench")
        _match(FILTER, run["filter"], "run filter")
        _safe_path(run["source"], "run source")
        paths = run["paths"]
        if not isinstance(paths, list) or not 1 <= len(paths) <= MAX_PATHS_PER_RUN:
            raise TrendError("run paths are outside bounds")
        for path in paths:
            _safe_path(path, "run path")
    rule_ids: set[str] = set()
    for rule in rules:
        _exact(rule, {"id", "run", "fix", "slow", "fast", "min_speedup"}, "rule")
        rule_id = _match(IDENTIFIER, rule["id"], "rule id")
        if rule_id in rule_ids:
            raise TrendError("rule ids must be unique")
        rule_ids.add(rule_id)
        if rule["run"] not in run_ids:
            raise TrendError("rule names an unknown run")
        _text(rule["fix"], "rule fix")
        slow = _match(CRITERION_ID, rule["slow"], "rule slow benchmark")
        fast = _match(CRITERION_ID, rule["fast"], "rule fast benchmark")
        if slow == fast:
            raise TrendError("a rule must compare two different benchmarks")
        minimum = rule["min_speedup"]
        if type(minimum) not in (int, float) or not 1.0 < minimum <= 1_000_000.0:
            raise TrendError("minimum speedup must be above 1 and bounded")
    return manifest


def _safe_path(value: object, label: str) -> str:
    text = _match(RELATIVE_PATH, value, label)
    if ".." in text.split("/") or text.startswith("/"):
        raise TrendError(f"{label} must stay inside the repository")
    return text


def load_manifest(path: Path = MANIFEST) -> dict:
    return validate_manifest(read_json(path, MAX_MANIFEST_BYTES, "performance trend manifest"))


# --- planning ----------------------------------------------------------------

def affected_runs(manifest: dict, changed: Sequence[str] | None) -> list[dict]:
    """Runs the changed files can influence; ``None`` means everything."""
    if changed is None:
        return list(manifest["runs"])
    selected = []
    for run in manifest["runs"]:
        if any(_covers(prefix, path) for prefix in run["paths"] for path in changed):
            selected.append(run)
    return selected


def _covers(prefix: str, path: str) -> bool:
    return path == prefix or (prefix.endswith("/") and path.startswith(prefix))


def changed_files(base: str | None, root: Path = ROOT) -> list[str] | None:
    """Files changed since ``base``; ``None`` when that cannot be established."""
    if not base or COMMIT.fullmatch(base) is None or set(base) == {"0"}:
        return None
    try:
        completed = subprocess.run(
            ["git", "diff", "--name-only", "-z", base, "HEAD", "--"],
            cwd=root, capture_output=True, timeout=GIT_TIMEOUT_SECONDS, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    if completed.returncode != 0:
        return None
    names = [name for name in completed.stdout.decode("utf-8", "replace").split("\0") if name]
    return names if len(names) <= MAX_CHANGED_FILES else None


# --- measurements ------------------------------------------------------------

def read_median_ns(criterion_root: Path, benchmark: str) -> float:
    """Median time in nanoseconds of one Criterion benchmark's latest run."""
    path = criterion_root.joinpath(*benchmark.split("/")) / "new" / "estimates.json"
    document = read_json(path, MAX_ESTIMATE_BYTES, f"estimate for {benchmark}")
    try:
        median = document["median"]["point_estimate"]  # type: ignore[index]
    except (KeyError, TypeError) as error:
        raise TrendError(f"estimate for {benchmark} has no median") from error
    if type(median) not in (int, float) or not math.isfinite(median) or median <= 0:
        raise TrendError(f"estimate for {benchmark} is not a positive time")
    return float(median)


def judge(manifest: dict, runs: Sequence[dict], criterion_root: Path) -> tuple[list[dict], dict[str, float]]:
    """Judge every rule of the given runs; missing data is a failure, never a pass."""
    run_ids = {run["id"] for run in runs}
    metrics: dict[str, float] = {}
    verdicts = []
    for rule in manifest["rules"]:
        if rule["run"] not in run_ids:
            continue
        verdict = {"id": rule["id"], "fix": rule["fix"], "slow": rule["slow"], "fast": rule["fast"],
                   "min_speedup": float(rule["min_speedup"]), "speedup": None,
                   "status": "fail", "reason": ""}
        try:
            slow = metrics[rule["slow"]] = read_median_ns(criterion_root, rule["slow"])
            fast = metrics[rule["fast"]] = read_median_ns(criterion_root, rule["fast"])
        except TrendError as error:
            verdict["reason"] = str(error)
        else:
            verdict["speedup"] = slow / fast
            if verdict["speedup"] >= verdict["min_speedup"]:
                verdict["status"] = "pass"
            else:
                verdict["reason"] = "the fix no longer outruns the behavior it replaced"
        verdicts.append(verdict)
    return verdicts, metrics


# --- reporting ---------------------------------------------------------------

def human(nanoseconds: float) -> str:
    for unit, scale in (("s", 1e9), ("ms", 1e6), ("us", 1e3)):
        if nanoseconds >= scale:
            return f"{nanoseconds / scale:.3g} {unit}"
    return f"{nanoseconds:.3g} ns"


def render_summary(document: dict) -> str:
    lines = ["## Performance trend", ""]
    if not document["runs"]:
        lines += ["No performance-sensitive file changed, so no benchmark ran.", ""]
        return "\n".join(lines)
    lines += ["Same-run speedup checks (a fix against the behavior it replaced, measured together):", "",
              "| Rule | Fix | Speedup | Required | Result |", "| --- | --- | ---: | ---: | --- |"]
    for rule in document["rules"]:
        speedup = "n/a" if rule["speedup"] is None else f"{rule['speedup']:.3g}x"
        result = "pass" if rule["status"] == "pass" else f"FAIL: {rule['reason']}"
        lines.append(f"| `{rule['id']}` | {rule['fix']} | {speedup} | {rule['min_speedup']:g}x | {result} |")
    lines += ["", "Median times, kept as trend data (shared runners; not gated):", "",
              "| Benchmark | Median |", "| --- | ---: |"]
    for name, value in sorted(document["metrics"].items()):
        lines.append(f"| `{name}` | {human(value)} |")
    lines.append("")
    return "\n".join(lines)


def render_assessment(assessment: dict, note: str, recorded: bool, reason: str, kept: int) -> str:
    lines = ["## Performance trend against recent history", ""]
    if note:
        lines += [note, ""]
    lines += [f"Baseline: the median of the newest {BASELINE_WINDOW} recorded runs, at least {MIN_BASELINE} needed. "
              f"A speedup under {DRIFT_FRACTION:.0%} of its baseline is drift and fails the run; "
              f"a baseline counts for at most {DRIFT_CAP_FACTOR:g} times the rule's floor, because a ratio "
              "that large is mostly timer noise. "
              f"A median time more than {SLOWER_PERCENT:g}% above its baseline is only listed, "
              "because shared runners are noisy.", "",
              f"Recorded runs in the baseline window: {assessment['records']}.", ""]
    lines += ["| Rule | Speedup | Baseline | Drift below | Change | Result |",
              "| --- | ---: | ---: | ---: | ---: | --- |"]
    for row in assessment["rules"]:
        speedup = "n/a" if row["speedup"] is None else f"{row['speedup']:.3g}x"
        baseline = "n/a" if row["baseline"] is None else f"{row['baseline']:.3g}x"
        limit = "n/a" if row["limit"] is None else f"{row['limit']:.3g}x"
        change = "n/a" if row["change_percent"] is None else f"{row['change_percent']:+.0f}%"
        result = {"steady": "steady", "drift": "DRIFT: well below its baseline",
                  "unmeasured": "no measurement",
                  "collecting": f"collecting ({row['samples']} of {MIN_BASELINE} runs)"}[row["status"]]
        lines.append(f"| `{row['id']}` | {speedup} | {baseline} | {limit} | {change} | {result} |")
    lines += ["", "| Benchmark | Median | Baseline | Change | |", "| --- | ---: | ---: | ---: | --- |"]
    for row in assessment["metrics"]:
        baseline = "n/a" if row["baseline_ns"] is None else human(row["baseline_ns"])
        change = "n/a" if row["change_percent"] is None else f"{row['change_percent']:+.0f}%"
        lines.append(f"| `{row['benchmark']}` | {human(row['median_ns'])} | {baseline} | {change} | "
                     f"{'SLOWER' if row['slower'] else ''} |")
    lines.append("")
    lines.append(f"Recorded this run in the history ({kept} in total)." if recorded
                 else f"This run was not recorded in the history: {reason}.")
    lines.append("")
    return "\n".join(lines)


def annotations(assessment: dict) -> list[str]:
    """GitHub workflow commands; every value was validated before it got here."""
    found = []
    for row in assessment["rules"]:
        if row["status"] == "drift":
            found.append(f"::error title=Performance drift::{row['id']} speedup {row['speedup']:.3g}x is "
                         f"under its drift line of {row['limit']:.3g}x (baseline {row['baseline']:.3g}x)")
    for row in assessment["metrics"]:
        if row["slower"]:
            found.append(f"::warning title=Slower median::{row['benchmark']} median {human(row['median_ns'])} "
                         f"against a baseline of {human(row['baseline_ns'])}")
    return found


def build_document(runs: Sequence[dict], verdicts: list[dict], metrics: dict[str, float], commit: str) -> dict:
    return {"schema": 1, "kind": "performance-trend", "commit": commit,
            "runs": [run["id"] for run in runs], "rules": verdicts,
            "metrics": {name: metrics[name] for name in sorted(metrics)}}


def compare_trends(previous: dict, current: dict) -> list[dict]:
    """Change in each benchmark present in both trend files; informational only."""
    rows = []
    for name in sorted(set(previous["metrics"]) & set(current["metrics"])):
        before, after = previous["metrics"][name], current["metrics"][name]
        change = (after - before) / before * 100.0
        rows.append({"benchmark": name, "before_ns": before, "after_ns": after,
                     "change_percent": change, "slower": change > SLOWER_PERCENT})
    return rows


def _positive_number(value: object, label: str) -> float:
    if type(value) not in (int, float) or not math.isfinite(value) or value <= 0:  # type: ignore[arg-type]
        raise TrendError(f"{label} is malformed")
    return value  # type: ignore[return-value]


def _positive_table(value: object, pattern: re.Pattern[str], limit: int, label: str) -> dict[str, float]:
    """A bounded mapping of validated names to finite, positive numbers."""
    if not isinstance(value, dict) or len(value) > limit:
        raise TrendError(f"{label} are malformed")
    for key, item in value.items():
        _match(pattern, key, f"{label} name")
        _positive_number(item, f"{label} value")
    return value


def load_trend(path: Path) -> dict:
    document = read_json(path, MAX_TREND_BYTES, "trend file")
    _exact(document, {"schema", "kind", "commit", "runs", "rules", "metrics"}, "trend file")
    if document["schema"] != 1 or document["kind"] != "performance-trend":  # type: ignore[index]
        raise TrendError("unsupported trend file")
    _match(COMMIT, document["commit"], "trend commit")  # type: ignore[index]
    runs = document["runs"]  # type: ignore[index]
    if not isinstance(runs, list) or len(runs) > MAX_RUNS or any(
            not isinstance(item, str) or IDENTIFIER.fullmatch(item) is None for item in runs):
        raise TrendError("trend runs are malformed")
    rules = document["rules"]  # type: ignore[index]
    if not isinstance(rules, list) or len(rules) > MAX_RULES:
        raise TrendError("trend rules are malformed")
    for rule in rules:
        _exact(rule, {"id", "fix", "slow", "fast", "min_speedup", "speedup", "status", "reason"}, "trend rule")
        _match(IDENTIFIER, rule["id"], "trend rule id")
        _positive_number(rule["min_speedup"], "trend rule threshold")
        if rule["speedup"] is not None:
            _positive_number(rule["speedup"], "trend rule speedup")
        if rule["status"] not in ("pass", "fail"):
            raise TrendError("trend rule status is malformed")
    _positive_table(document["metrics"], CRITERION_ID, 4 * MAX_RULES, "trend metrics")  # type: ignore[index]
    return document  # type: ignore[return-value]


# --- history -----------------------------------------------------------------

def empty_history() -> dict:
    return {"schema": 1, "kind": "performance-trend-history", "records": []}


def _calendar_date(value: object) -> str:
    text = _match(DATE, value, "history date")
    try:
        datetime.date.fromisoformat(text)
    except ValueError as error:
        raise TrendError("history date is not a calendar date") from error
    return text


def validate_history(value: object) -> dict:
    history = _exact(value, {"schema", "kind", "records"}, "history file")
    if type(history["schema"]) is not int or history["schema"] != 1 or history["kind"] != "performance-trend-history":
        raise TrendError("unsupported history file")
    records = history["records"]
    if not isinstance(records, list) or len(records) > HISTORY_LIMIT:
        raise TrendError("history record count is outside bounds")
    for record in records:
        _exact(record, {"commit", "measured_on", "speedups", "metrics"}, "history record")
        _match(COMMIT, record["commit"], "history commit")
        _calendar_date(record["measured_on"])
        _positive_table(record["speedups"], IDENTIFIER, MAX_RULES, "history speedups")
        _positive_table(record["metrics"], CRITERION_ID, 4 * MAX_RULES, "history metrics")
    return history


def load_history(path: Path) -> dict:
    return validate_history(read_json(path, MAX_HISTORY_BYTES, "history file"))


def history_record(document: dict, measured_on: str) -> dict:
    """What one passing run leaves in the history: its speedups and median times."""
    return {"commit": document["commit"], "measured_on": _calendar_date(measured_on),
            "speedups": {rule["id"]: rule["speedup"] for rule in document["rules"] if rule["status"] == "pass"},
            "metrics": dict(document["metrics"])}


def assess_trend(document: dict, history: dict) -> dict:
    """Judge a run against the median of the newest recorded runs.

    Statuses: ``collecting`` (too few earlier records for a baseline), ``steady``,
    ``drift`` (a speedup under its ``limit``: ``DRIFT_FRACTION`` of its baseline,
    the baseline counted at most ``DRIFT_CAP_FACTOR`` times the rule's floor) and
    ``unmeasured`` (the run produced no speedup for the rule). Median times
    carry the same baseline and are only reported as ``slower``.
    """
    recent = history["records"][-BASELINE_WINDOW:]
    rules = []
    for rule in document["rules"]:
        past = [item["speedups"][rule["id"]] for item in recent if rule["id"] in item["speedups"]]
        row = {"id": rule["id"], "speedup": rule["speedup"], "samples": len(past), "baseline": None,
               "limit": None, "change_percent": None,
               "status": "unmeasured" if rule["speedup"] is None else "collecting"}
        if rule["speedup"] is not None and len(past) >= MIN_BASELINE:
            row["baseline"] = statistics.median(past)
            row["limit"] = min(row["baseline"], rule["min_speedup"] * DRIFT_CAP_FACTOR) * DRIFT_FRACTION
            row["change_percent"] = (rule["speedup"] / row["baseline"] - 1.0) * 100.0
            row["status"] = "drift" if rule["speedup"] < row["limit"] else "steady"
        rules.append(row)
    metrics = []
    for name, value in sorted(document["metrics"].items()):
        past = [item["metrics"][name] for item in recent if name in item["metrics"]]
        row = {"benchmark": name, "median_ns": value, "samples": len(past), "baseline_ns": None,
               "change_percent": None, "slower": False}
        if len(past) >= MIN_BASELINE:
            row["baseline_ns"] = statistics.median(past)
            row["change_percent"] = (value / row["baseline_ns"] - 1.0) * 100.0
            row["slower"] = row["change_percent"] > SLOWER_PERCENT
        metrics.append(row)
    return {"records": len(recent), "rules": rules, "metrics": metrics}


def record_decision(document: dict, assessment: dict) -> tuple[bool, str]:
    """Whether this run may join the history, and why not when it may not.

    Only a complete, passing run with no drift is recorded, so the baseline
    keeps describing a known good state and a regression cannot become the
    new normal by repeating.
    """
    if not document["rules"]:
        return False, "no speedup rule was judged"
    if any(rule["status"] != "pass" for rule in document["rules"]):
        return False, "a speedup rule did not pass"
    if any(row["status"] == "drift" for row in assessment["rules"]):
        return False, "a speedup drifted from its baseline"
    return True, ""


# --- execution ---------------------------------------------------------------

Executor = Callable[[Sequence[str], Path, int], int]


def execute(argv: Sequence[str], cwd: Path, timeout: int) -> int:
    try:
        return subprocess.run(list(argv), cwd=cwd, timeout=timeout, check=False).returncode
    except subprocess.TimeoutExpired:
        return 124
    except OSError:
        return 127


# A rule compares two series measured by one binary, so build settings that
# only shorten the compile (the release profile links with full LTO and one
# code generation unit) leave the speedup unchanged. The absolute medians in
# the trend file come from this build, which is why they are labelled as trend
# data and not budgets.
BUILD_OVERRIDES = ('profile.bench.lto="off"', "profile.bench.debug=false", "profile.bench.codegen-units=16")


def cargo_argv(run: dict) -> list[str]:
    overrides = [part for setting in BUILD_OVERRIDES for part in ("--config", setting)]
    return ["cargo", "bench", "--locked", *overrides, "-p", run["package"], "--bench", run["bench"],
            "--", run["filter"]]


def remove_stale_results(criterion_root: Path, root: Path = ROOT) -> None:
    """Stale estimates from a restored build cache must never be read as fresh."""
    target = (root / "target").resolve()
    resolved = criterion_root.resolve()
    if resolved != target and target not in resolved.parents:
        raise TrendError("refusing to clear a directory outside the build output")
    if resolved.is_symlink():
        raise TrendError("refusing to clear a link")
    shutil.rmtree(resolved, ignore_errors=True)


def current_commit(root: Path = ROOT) -> str:
    value = os.environ.get("GITHUB_SHA", "")
    if COMMIT.fullmatch(value):
        return value
    try:
        completed = subprocess.run(["git", "rev-parse", "HEAD"], cwd=root, capture_output=True,
                                   timeout=GIT_TIMEOUT_SECONDS, check=False)
        value = completed.stdout.decode("ascii", "replace").strip()
    except (OSError, subprocess.SubprocessError):
        value = ""
    return value if COMMIT.fullmatch(value) else "0" * 40


def run_benchmarks(manifest: dict, runs: Sequence[dict], criterion_root: Path, executor: Executor = execute,
                   root: Path = ROOT) -> tuple[list[dict], dict[str, float], list[str]]:
    """Execute the runs, then judge. Returns verdicts, metrics and failed run ids."""
    failed = []
    remove_stale_results(criterion_root, root)
    for run in runs:
        if executor(cargo_argv(run), root, RUN_TIMEOUT_SECONDS) != 0:
            failed.append(run["id"])
    # A run that failed to execute still has its rules judged, so the report
    # names the missing measurement instead of silently omitting the rule.
    verdicts, metrics = judge(manifest, runs, criterion_root)
    return verdicts, metrics, failed


# --- command line ------------------------------------------------------------

def write_github_output(path: str | None, values: dict[str, str]) -> None:
    if not path:
        return
    with open(path, "a", encoding="utf-8") as stream:
        for key, value in values.items():
            stream.write(f"{key}={value}\n")


def only(runs: list[dict], names: Sequence[str] | None) -> list[dict]:
    """Restrict the planned runs to the named ones; an unknown name is an error."""
    if not names:
        return runs
    known = {run["id"] for run in runs}
    unknown = sorted(set(names) - known)
    if unknown:
        raise TrendError(f"run {unknown[0]!r} is not planned (known: {', '.join(sorted(known))})")
    return [run for run in runs if run["id"] in set(names)]


def command_plan(args: argparse.Namespace) -> int:
    manifest = load_manifest(Path(args.manifest))
    runs = only(affected_runs(manifest, changed_files(args.base)), args.only)
    print(json.dumps([run["id"] for run in runs]))
    write_github_output(args.github_output, {"run": "true" if runs else "false"})
    return 0


def command_run(args: argparse.Namespace) -> int:
    manifest = load_manifest(Path(args.manifest))
    runs = only(affected_runs(manifest, changed_files(args.base)), args.only)
    root = Path(args.criterion_root)
    if runs:
        verdicts, metrics, failed = run_benchmarks(manifest, runs, root)
    else:
        verdicts, metrics, failed = [], {}, []
    document = build_document(runs, verdicts, metrics, current_commit())
    summary = render_summary(document)
    if failed:
        summary += "\nBenchmark runs that did not finish: " + ", ".join(f"`{item}`" for item in failed) + "\n"
    print(summary)
    if args.output:
        Path(args.output).parent.mkdir(parents=True, exist_ok=True)
        Path(args.output).write_text(json.dumps(document, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    if args.summary:
        with open(args.summary, "a", encoding="utf-8") as stream:
            stream.write(summary + "\n")
    return 1 if failed or any(rule["status"] != "pass" for rule in verdicts) else 0


def command_evaluate(args: argparse.Namespace) -> int:
    manifest = load_manifest(Path(args.manifest))
    verdicts, metrics = judge(manifest, manifest["runs"], Path(args.criterion_root))
    document = build_document(manifest["runs"], verdicts, metrics, current_commit())
    print(render_summary(document))
    return 1 if any(rule["status"] != "pass" for rule in verdicts) else 0


def command_compare(args: argparse.Namespace) -> int:
    rows = compare_trends(load_trend(Path(args.previous)), load_trend(Path(args.current)))
    for row in rows:
        marker = "SLOWER" if row["slower"] else "      "
        print(f"{marker} {row['benchmark']}: {human(row['before_ns'])} -> {human(row['after_ns'])} "
              f"({row['change_percent']:+.1f}%)")
    return 0


def command_assess(args: argparse.Namespace) -> int:
    document = load_trend(Path(args.trend))
    history, note = empty_history(), ""
    if args.fresh:
        note = "A new baseline was requested, so the recorded history was not used."
    elif args.history and os.path.lexists(args.history):
        try:
            history = load_history(Path(args.history))
        except TrendError as error:
            note = f"The recorded history was ignored ({error}); this run starts a new baseline."
    measured_on = _calendar_date(args.measured_on or datetime.datetime.now(datetime.timezone.utc).date().isoformat())
    assessment = assess_trend(document, history)
    recorded, reason = record_decision(document, assessment)
    if recorded:
        records = history["records"] + [history_record(document, measured_on)]
        history = {**history, "records": records[-HISTORY_LIMIT:]}
    summary = render_assessment(assessment, note, recorded, reason, len(history["records"]))
    print(summary)
    if args.annotate:
        for line in annotations(assessment):
            print(line)
    if args.output_history:
        Path(args.output_history).parent.mkdir(parents=True, exist_ok=True)
        Path(args.output_history).write_text(json.dumps(history, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    if args.summary:
        with open(args.summary, "a", encoding="utf-8") as stream:
            stream.write(summary + "\n")
    failing = any(rule["status"] != "pass" for rule in document["rules"])
    return 1 if failing or any(row["status"] == "drift" for row in assessment["rules"]) else 0


def parser() -> argparse.ArgumentParser:
    root = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = root.add_subparsers(dest="command", required=True)
    for name, handler in (("plan", command_plan), ("run", command_run), ("evaluate", command_evaluate)):
        sub = commands.add_parser(name)
        sub.add_argument("--manifest", default=str(MANIFEST))
        if name != "plan":
            sub.add_argument("--criterion-root", default=str(CRITERION_ROOT))
        if name != "evaluate":
            sub.add_argument("--base", default="", help="commit to diff against; empty or unknown runs everything")
            sub.add_argument("--only", action="append", metavar="RUN",
                             help="run only this planned benchmark run (repeatable)")
        if name == "plan":
            sub.add_argument("--github-output", default=os.environ.get("GITHUB_OUTPUT"))
        if name == "run":
            sub.add_argument("--output")
            sub.add_argument("--summary")
        sub.set_defaults(handler=handler)
    sub = commands.add_parser("compare")
    sub.add_argument("--previous", required=True)
    sub.add_argument("--current", required=True)
    sub.set_defaults(handler=command_compare)
    sub = commands.add_parser("assess")
    sub.add_argument("--trend", required=True, help="trend file written by run")
    sub.add_argument("--history", help="history file of earlier runs; a missing file means none yet")
    sub.add_argument("--fresh", action="store_true", help="ignore the history and start a new baseline")
    sub.add_argument("--output-history", help="where to write the history for the next run")
    sub.add_argument("--measured-on", help="calendar date (YYYY-MM-DD) of this run; default today in UTC")
    sub.add_argument("--summary", help="Markdown file to append the report to")
    sub.add_argument("--annotate", action="store_true", help="also print GitHub workflow annotations")
    sub.set_defaults(handler=command_assess)
    return root


def main(argv: Sequence[str] | None = None) -> int:
    args = parser().parse_args(argv)
    try:
        return args.handler(args)
    except TrendError as error:
        print(f"performance trend check failed: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
