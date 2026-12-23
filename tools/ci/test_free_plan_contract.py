#!/usr/bin/env python3
"""Mutation coverage for the GitHub-Free/private workflow contract."""

from __future__ import annotations

import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
CHECKER = ROOT / ".github" / "scripts" / "check_free_plan_contract.py"
TEST_TEMP_PARENT = Path(ROOT.anchor) if os.name == "nt" else None
CACHE_INITIALIZER = r'''printf 'SCCACHE_GHA_VERSION=automexia-rust-%s-v2\n' "$RUSTUP_TOOLCHAIN" >> "$GITHUB_ENV"'''


class ExpressionError(AssertionError):
    """A workflow condition uses something this evaluator does not model."""


class WorkflowCondition:
    """GitHub's expression semantics for the subset the pause conditions use.

    GitHub compares two values of the same type directly (strings without regard
    to case) and any two values of different types as numbers. Null and false are
    0, an empty string is 0, a string that is not a JSON number is NaN, and NaN
    equals nothing. The point of modelling this is the repository variable that
    was never set: it is null, not a string, so `vars.X != '0'` compares 0 with 0
    and is false, which kept the scheduled performance trend from ever running.
    """

    TOKEN = re.compile(r"\s*(?:(?P<string>'(?:[^']|'')*')|(?P<op>==|!=|&&|\|\||[(),])|(?P<name>[A-Za-z_][A-Za-z0-9_.]*))")
    NUMBER = re.compile(r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?")

    def __init__(self, text: str, context: dict[str, str]):
        self.context = context
        self.tokens = []
        position = 0
        text = text.strip()
        while position < len(text):
            match = self.TOKEN.match(text, position)
            if match is None or match.end() == position:
                raise ExpressionError(f"unsupported expression syntax at {text[position:]!r}")
            position = match.end()
            self.tokens.append((match.lastgroup, match.group(match.lastgroup)))
        self.index = 0

    @classmethod
    def evaluate(cls, text: str, **context: str) -> bool:
        parser = cls(text, context)
        value = parser.parse_or()
        if parser.index != len(parser.tokens):
            raise ExpressionError(f"unexpected trailing tokens in {text!r}")
        return cls.truthy(value)

    @staticmethod
    def truthy(value) -> bool:
        return value not in (None, False, 0, "")

    @classmethod
    def number(cls, value) -> float:
        if value is None or value == "" or value is False:
            return 0.0
        if value is True:
            return 1.0
        if isinstance(value, str):
            return float(value) if cls.NUMBER.fullmatch(value.strip()) else math.nan
        return float(value)

    @classmethod
    def equal(cls, left, right) -> bool:
        if isinstance(left, str) and isinstance(right, str):
            return left.casefold() == right.casefold()
        if type(left) is type(right):
            return left == right
        return cls.number(left) == cls.number(right)

    def peek(self):
        return self.tokens[self.index] if self.index < len(self.tokens) else (None, None)

    def take(self, expected: str | None = None):
        token = self.peek()
        if token[0] is None or (expected is not None and token[1] != expected):
            raise ExpressionError(f"expected {expected!r}")
        self.index += 1
        return token

    def parse_or(self):
        value = self.parse_and()
        while self.peek() == ("op", "||"):
            self.take()
            right = self.parse_and()
            value = value if self.truthy(value) else right
        return value

    def parse_and(self):
        value = self.parse_comparison()
        while self.peek() == ("op", "&&"):
            self.take()
            right = self.parse_comparison()
            value = right if self.truthy(value) else value
        return value

    def parse_comparison(self):
        left = self.parse_primary()
        kind, text = self.peek()
        if kind == "op" and text in ("==", "!="):
            self.take()
            equal = self.equal(left, self.parse_primary())
            return equal if text == "==" else not equal
        return left

    def parse_primary(self):
        kind, text = self.take()
        if kind == "string":
            return text[1:-1].replace("''", "'")
        if kind == "op" and text == "(":
            value = self.parse_or()
            self.take(")")
            return value
        if kind != "name":
            raise ExpressionError(f"unexpected token {text!r}")
        if self.peek() == ("op", "("):
            self.take("(")
            arguments = []
            if self.peek() != ("op", ")"):
                arguments.append(self.parse_or())
                while self.peek() == ("op", ","):
                    self.take()
                    arguments.append(self.parse_or())
            self.take(")")
            if text != "format":
                raise ExpressionError(f"unsupported function {text!r}")
            return re.sub(r"\{([0-9]+)\}", lambda m: str(arguments[1 + int(m.group(1))] or ""), arguments[0])
        if text.startswith("vars."):
            return self.context.get(text)  # a variable that was never set is null
        if text in self.context:
            return self.context[text]
        raise ExpressionError(f"unsupported context {text!r}")


class FreePlanContractTests(unittest.TestCase):
    # The manual deep workflow chooses its jobs by the `scope` input. Each scope is
    # a promise to the person who dispatches it, so the exact membership is frozen
    # here: a new job must be assigned a scope on purpose.
    DEEP_SCOPE_OPTIONS = ["all", "windows-packaging", "performance"]
    DEEP_PERFORMANCE_JOBS = {
        "performance-trend",
        "benchmarks-controlled",
        "performance-controlled-windows",
        "application-windows",
    }

    @staticmethod
    def deep_job_runs_in_scope(job: dict, scope: str) -> bool:
        """Evaluate only the leading `inputs.scope` clause of a job condition.

        The clause must be a disjunction of `inputs.scope ==|!= '<name>'` terms,
        optionally parenthesized; anything else is refused instead of guessed.
        """
        import re

        condition = job.get("if")
        if condition is None:
            return True
        leading = str(condition).split(" && ", 1)[0].strip()
        results = []
        for term in leading.split("||"):
            match = re.fullmatch(r"inputs\.scope\s*(==|!=)\s*'([a-z-]+)'", term.strip(" ()"))
            if match is None:
                raise AssertionError(f"unsupported scope condition: {condition!r}")
            equal = scope == match.group(2)
            results.append(equal if match.group(1) == "==" else not equal)
        return any(results)

    def test_deep_scopes_select_exactly_their_promised_jobs(self):
        import yaml

        workflow = yaml.safe_load((ROOT / ".github/workflows/nightly.yml").read_text(encoding="utf-8"))
        trigger = workflow.get("on", workflow.get(True))
        self.assertEqual(set(trigger), {"workflow_dispatch"})
        scope = trigger["workflow_dispatch"]["inputs"]["scope"]
        self.assertEqual(scope["default"], "all")
        self.assertEqual(scope["options"], self.DEEP_SCOPE_OPTIONS)
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        jobs = workflow["jobs"]

        selected = {
            option: {name for name, job in jobs.items() if self.deep_job_runs_in_scope(job, option)}
            for option in self.DEEP_SCOPE_OPTIONS
        }
        self.assertEqual(selected["all"], set(jobs), "the default scope must keep every deep check")
        self.assertEqual(selected["windows-packaging"], {"unsigned-windows"})
        self.assertEqual(selected["performance"], self.DEEP_PERFORMANCE_JOBS)
        for forbidden in ("fuzz", "miri", "sanitizers", "unsigned-windows", "unsigned-linux", "unsigned-macos"):
            self.assertNotIn(forbidden, selected["performance"])
        self.assertEqual(
            jobs["unsigned-windows"]["strategy"]["matrix"]["target"],
            ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"],
        )
        self.assertLessEqual(jobs["unsigned-windows"]["timeout-minutes"], 90)
        for name, job in jobs.items():
            self.assertFalse(job.get("continue-on-error", False), name)

    def test_self_hosted_deep_jobs_stay_gated_on_their_runner_variables_in_every_scope(self):
        import yaml

        workflow = yaml.safe_load((ROOT / ".github/workflows/nightly.yml").read_text(encoding="utf-8"))
        gated = {
            "native-gui-resize-stress": "AUTOMEXIA_NATIVE_GUI_RUNNER",
            "native-windows-deep": "AUTOMEXIA_WINDOWS_DEEP_RUNNER",
            "native-wsl-session-clone": "AUTOMEXIA_WSL_RUNNER",
            "benchmarks-controlled": "AUTOMEXIA_BENCHMARK_RUNNER",
            "performance-controlled-windows": "AUTOMEXIA_WINDOWS_PERFORMANCE_RUNNER",
            "application-windows": "AUTOMEXIA_APPLICATION_BENCHMARK_RUNNER",
        }
        for name, variable in gated.items():
            with self.subTest(job=name):
                self.assertIn(f"vars.{variable} == '1'", workflow["jobs"][name]["if"])

    def test_the_scope_evaluator_rejects_conditions_it_cannot_prove(self):
        for condition in (
            "github.actor == 'someone'",
            "inputs.scope == 'all' || vars.X == '1'",
            "contains(inputs.scope, 'all')",
        ):
            with self.subTest(condition=condition), self.assertRaises(AssertionError):
                self.deep_job_runs_in_scope({"if": condition}, "all")
        self.assertTrue(self.deep_job_runs_in_scope({}, "performance"))
        self.assertFalse(
            self.deep_job_runs_in_scope({"if": "inputs.scope == 'all' && (vars.X == '1')"}, "performance")
        )

    def test_only_the_watch_the_trend_and_the_train_run_on_a_schedule_and_the_trend_is_weekly_and_read_only(self):
        import re
        import yaml

        scheduled = []
        for path in sorted((ROOT / ".github/workflows").glob("*.y*ml")):
            workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
            trigger = workflow.get("on", workflow.get(True))
            if "schedule" in trigger:
                scheduled.append(path.name)
        self.assertEqual(scheduled, ["dependency-watch.yml", "performance-trend.yml", "release-train.yml"])

        workflow = yaml.safe_load((ROOT / ".github/workflows/performance-trend.yml").read_text(encoding="utf-8"))
        trigger = workflow.get("on", workflow.get(True))
        self.assertEqual(set(trigger), {"schedule", "workflow_dispatch"})
        (entry,) = trigger["schedule"]
        # One run a week: a fixed minute, hour and weekday, every month.
        self.assertRegex(entry["cron"], r"^[0-9]{1,2} [0-9]{1,2} \* \* [0-6]$")
        self.assertEqual(workflow["permissions"], {"contents": "read", "actions": "read"})
        self.assertEqual(set(workflow["jobs"]), {"performance-trend"})
        job = workflow["jobs"]["performance-trend"]
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        self.assertLessEqual(job["timeout-minutes"], 60)
        self.assertFalse(job.get("continue-on-error", False))
        # A manual dispatch always runs; the schedule can be paused by a variable.
        self.assertIn("github.event_name == 'workflow_dispatch'", job["if"])
        self.assertIn("vars.AUTOMEXIA_SCHEDULED_PERFORMANCE", job["if"])
        # An unreadable history must fail the run and must never replace the kept one.
        uploads = [step for step in job["steps"] if step.get("with", {}).get("name") == "performance-trend-history"]
        self.assertEqual(len(uploads), 1)
        for state in ("fetched", "none", "fresh"):
            self.assertIn(f"steps.history.outputs.state == '{state}'", uploads[0]["if"])
        self.assertNotIn("'failed'", uploads[0]["if"])
        self.assertIn("default_branch", uploads[0]["if"])
        (failure,) = [step for step in job["steps"] if step.get("name") == "Fail when the history could not be read"]
        self.assertIn("steps.history.outputs.state == 'failed'", failure["if"])
        for step in job["steps"]:
            self.assertFalse(step.get("continue-on-error", False), step.get("name"))
            if step.get("uses", "").startswith("actions/checkout@"):
                self.assertEqual(step["with"], {"persist-credentials": False})
        source = (ROOT / ".github/workflows/performance-trend.yml").read_text(encoding="utf-8")
        live = "\n".join(line for line in source.splitlines() if not line.lstrip().startswith("#"))
        self.assertNotRegex(live, re.compile(r"secrets\.|self-hosted", re.MULTILINE))

    def test_the_scheduled_trend_runs_when_the_pause_variable_is_unset_and_stops_when_it_is_set(self):
        import yaml

        workflow = yaml.safe_load((ROOT / ".github/workflows/performance-trend.yml").read_text(encoding="utf-8"))
        condition = workflow["jobs"]["performance-trend"]["if"]
        variable = "vars.AUTOMEXIA_SCHEDULED_PERFORMANCE"

        def runs(event, **value):
            return WorkflowCondition.evaluate(condition, **{"github.event_name": event, **value})

        # The schedule runs unless the owner paused it; a missing variable is not a pause.
        self.assertTrue(runs("schedule"), "an unset variable must leave the schedule enabled")
        for enabled in ("", "1", "on", "true", "yes", "weekly"):
            with self.subTest(value=enabled):
                self.assertTrue(runs("schedule", **{variable: enabled}))
        for paused in ("off", "OFF", "Off", "0"):
            with self.subTest(value=paused):
                self.assertFalse(runs("schedule", **{variable: paused}))
        # A manual dispatch always runs, paused or not.
        for value in ("", "off", "0", "1"):
            with self.subTest(dispatch=value):
                self.assertTrue(runs("workflow_dispatch", **{variable: value}))

    def test_the_workflow_expression_model_reproduces_the_unset_variable_pitfall(self):
        # These are the facts the model encodes, so a change to it must be deliberate.
        self.assertFalse(WorkflowCondition.evaluate("vars.X != '0'"), "unset is 0, so it equals '0'")
        self.assertTrue(WorkflowCondition.evaluate("vars.X == '0'"))
        self.assertFalse(WorkflowCondition.evaluate("vars.X == '1'"))
        self.assertTrue(WorkflowCondition.evaluate("vars.X != 'off'"), "text that is not a number is NaN")
        self.assertFalse(WorkflowCondition.evaluate("vars.X == 'off'"))
        self.assertTrue(WorkflowCondition.evaluate("format('{0}x', vars.X) != '0x'"))
        self.assertFalse(WorkflowCondition.evaluate("format('{0}x', vars.X) != '0x'", **{"vars.X": "0"}))
        self.assertTrue(WorkflowCondition.evaluate("vars.X == 'off'", **{"vars.X": "OFF"}), "strings ignore case")
        self.assertTrue(WorkflowCondition.evaluate("vars.X != '0'", **{"vars.X": ""}), "a set, empty string is text")
        for unsupported in ("contains(vars.X, 'a')", "vars.X ?? 'a'", "github.actor == 'someone'", "(vars.X == 'a'"):
            with self.subTest(unsupported=unsupported), self.assertRaises(ExpressionError):
                WorkflowCondition.evaluate(unsupported)

    def test_no_workflow_condition_compares_a_variable_with_a_zero_literal(self):
        # `vars.X == '0'` is true and `vars.X != '0'` is false for an unset variable, which is
        # almost never what the author meant. Compare with a non-numeric word such as 'off'.
        hazard = re.compile(r"vars\.[A-Za-z0-9_]+\s*(?:==|!=)\s*'\s*-?0+(?:\.0+)?\s*'")
        for path in sorted((ROOT / ".github/workflows").glob("*.y*ml")):
            live = "\n".join(line for line in path.read_text(encoding="utf-8").splitlines()
                             if not line.lstrip().startswith("#"))
            with self.subTest(workflow=path.name):
                self.assertIsNone(hazard.search(live), f"{path.name} compares a variable with a zero literal")
        self.assertIsNotNone(hazard.search("if: vars.AUTOMEXIA_SCHEDULED_PERFORMANCE != '0'"))
        self.assertIsNone(hazard.search("if: vars.AUTOMEXIA_SCHEDULED_PERFORMANCE != 'off'"))
        self.assertIsNone(hazard.search("if: vars.AUTOMEXIA_BENCHMARK_RUNNER == '1'"))

    def test_the_scheduled_trend_runs_the_same_rules_as_the_manual_performance_scope(self):
        import yaml

        def commands(path, job):
            workflow = yaml.safe_load((ROOT / ".github/workflows" / path).read_text(encoding="utf-8"))
            return [step["run"] for step in workflow["jobs"][job]["steps"] if "perf_trend.py run" in step.get("run", "")]

        self.assertEqual(commands("performance-trend.yml", "performance-trend"),
                         commands("nightly.yml", "performance-trend"))
        self.assertEqual(len(commands("nightly.yml", "performance-trend")), 1)

    def test_scheduled_performance_trend_mutations_are_rejected(self) -> None:
        cron = "  - cron: '23 4 * * 1'"
        for old, new, expected in (
            (cron, "  - cron: '23 4 * * *'", "at most weekly"),
            (cron, "  - cron: '*/30 * * * 1'", "at most weekly"),
            (cron, cron + "\n  - cron: '23 4 * * 4'", "at most weekly"),
            ("  workflow_dispatch:\n    inputs:", "  push:\n  workflow_dispatch:\n    inputs:", "only on its schedule"),
            ("  schedule:\n", "  pull_request:\n  schedule:\n", "only on its schedule"),
            ("  actions: read", "  actions: write", "read-only contents and actions permissions"),
            ("  actions: read", "  actions: read\n  id-token: read", "read-only contents and actions permissions"),
            ("  contents: read\n", "  contents: write\n", "read-only contents and actions permissions"),
            ("    runs-on: ubuntu-24.04\n", "    runs-on: [self-hosted, Linux]\n", "GitHub-Free Ubuntu runner"),
            ("    timeout-minutes: 60\n", "    timeout-minutes: 360\n", "60-minute hard timeout"),
            ("    if: github.event_name == 'workflow_dispatch' || (vars.AUTOMEXIA_SCHEDULED_PERFORMANCE != 'off'"
             " && format('{0}x', vars.AUTOMEXIA_SCHEDULED_PERFORMANCE) != '0x')\n", "", "pause switch"),
            # The numeric comparison that never ran on a repository without the variable.
            ("    if: github.event_name == 'workflow_dispatch' || (vars.AUTOMEXIA_SCHEDULED_PERFORMANCE != 'off'"
             " && format('{0}x', vars.AUTOMEXIA_SCHEDULED_PERFORMANCE) != '0x')\n",
             "    if: github.event_name == 'workflow_dispatch' || vars.AUTOMEXIA_SCHEDULED_PERFORMANCE != '0'\n",
             "pause switch"),
            ("  group: performance-trend\n", "  group: other\n", "single in-flight run"),
            ("        persist-credentials: false\n", "        persist-credentials: true\n", "credential persistence"),
            ("python tools/ci/perf_trend.py assess ", "echo skipped ", "comparison with the recorded history"),
            ("steps.history.outputs.state == 'fetched'", "true", "keeps an unread history from replacing"),
            ("steps.history.outputs.state == 'failed'", "false", "when the recorded history could not be read"),
            ("    timeout-minutes: 60\n", "    timeout-minutes: 60\n    continue-on-error: true\n", "unable to ignore failures"),
            ("      shell: bash\n", "      shell: bash\n      env:\n        TOKEN: ${{ secrets.TOKEN }}\n",
             "unable to ignore failures"),
            ("\njobs:\n", "\njobs:\n  extra:\n    runs-on: ubuntu-24.04\n    steps: []\n", "exactly one job"),
        ):
            with self.subTest(old=old, new=new):
                result = self.run_checker_with_replacement(old, new, "performance-trend.yml")
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(expected, result.stderr)

    def test_a_schedule_cannot_be_added_to_another_workflow(self) -> None:
        for workflow, old in (
            ("s2-assurance.yml", "on:\n  workflow_dispatch:\n"),
            ("linux-early-access.yml", "name: Linux Early Access release\n"),
        ):
            with self.subTest(workflow=workflow):
                result = self.run_checker_with_replacement(
                    old, old + "  schedule:\n  - cron: '0 0 * * 1'\n" if old.startswith("on:") else
                    old + "on:\n  schedule:\n  - cron: '0 0 * * 1'\n", workflow)
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(f"{workflow} must not run on a schedule", result.stderr)

    def test_native_windows_process_ownership_has_real_ci_coverage(self):
        import yaml

        workflow = yaml.safe_load((ROOT / '.github/workflows/accessibility-native.yml').read_text())
        steps = [step for job in workflow['jobs'].values() for step in job.get('steps', [])]
        for command in ('windows-process-ownership-tests.ps1', '-SessionRecoveryOnly'):
            matching = [step for step in steps if command in step.get('run', '')]
            self.assertEqual(len(matching), 1, command)
            step = matching[0]
            self.assertEqual(step['shell'], 'powershell')
            self.assertIn("runner.os == 'Windows'", step['if'])
            self.assertNotIn('-ModelOnly', step['run'])
            self.assertFalse(step.get('continue-on-error', False))

    def test_published_package_diagnostic_is_explicit_read_only_and_bounded(self) -> None:
        import yaml

        workflow = yaml.safe_load((ROOT / ".github/workflows/windows-package-review.yml").read_text(encoding="utf-8"))
        trigger = workflow.get("on", workflow.get(True))
        self.assertEqual(set(trigger), {"workflow_call", "workflow_dispatch"})
        self.assertEqual(trigger["workflow_dispatch"]["inputs"]["platform"]["options"], ["unix", "windows", "all"])
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        job = workflow["jobs"]["windows-published-package-review"]
        self.assertEqual(job["permissions"], {"contents": "read"})
        self.assertLessEqual(job["timeout-minutes"], 15)
        self.assertFalse(job.get("continue-on-error", False))
        candidate = workflow["jobs"]["windows-candidate-review"]
        self.assertEqual(candidate["permissions"], {"contents": "read", "actions": "read"})
        self.assertLessEqual(candidate["timeout-minutes"], 20)
        self.assertFalse(candidate.get("continue-on-error", False))

    def test_python_policy_dependencies_are_installed_in_each_consumer_job(self) -> None:
        import shlex
        import yaml

        covered = set()
        for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
            workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
            for name, job in workflow.get("jobs", {}).items():
                steps = job.get("steps", [])
                consumers = [
                    index for index, step in enumerate(steps)
                    if any(token in step.get("run", "") for token in (
                        "cargo nextest run --workspace", "cargo test --workspace",
                        "cargo llvm-cov --workspace", "cargo xtask qa --full",
                        "tools/ci/repository_protection.py",
                        "tools/ci/validate_repository.py",
                        "tools/ci/test_free_plan_contract.py",
                    ))
                ]
                if not consumers:
                    continue
                covered.add((path.name, name))
                with self.subTest(workflow=path.name, job=name):
                    installs = []
                    for index, step in enumerate(steps[:min(consumers)]):
                        script = step.get("run", "").lstrip()
                        if not script.startswith(("python -m pip install", "python3 -m pip install")):
                            continue
                        command = shlex.split(script)
                        if command[:4] in (["python", "-m", "pip", "install"],
                                           ["python3", "-m", "pip", "install"]):
                            if "PyYAML==6.0.3" in command:
                                self.assertNotIn("if", step)
                                self.assertFalse(step.get("continue-on-error", False))
                                installs.append(index)
                    self.assertTrue(installs, "job must install pinned PyYAML before policy-dependent tests")
                    # Installing into one interpreter, then selecting another,
                    # would recreate the hosted missing-module failure.
                    selectors = [i for i, step in enumerate(steps[:min(consumers)])
                                 if step.get("uses", "").startswith("actions/setup-python@")]
                    if selectors:
                        self.assertLess(max(selectors), max(installs))
        self.assertIn(("ci.yml", "quality"), covered)
        self.assertIn(("ci.yml", "release-candidate-coverage"), covered)
        self.assertIn(("release.yml", "release-quality"), covered)
        self.assertIn(("linux-early-access.yml", "quality"), covered)

    def test_fuzz_uses_the_same_reviewed_local_dependency_patches(self) -> None:
        root = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        fuzz = tomllib.loads((ROOT / "fuzz/Cargo.toml").read_text(encoding="utf-8"))
        expected = root.get("patch", {}).get("crates-io", {})
        actual = fuzz.get("patch", {}).get("crates-io", {})
        self.assertTrue(expected)
        self.assertEqual(set(actual), set(expected))
        for name, entry in expected.items():
            self.assertEqual(
                (ROOT / entry["path"]).resolve(),
                (ROOT / "fuzz" / actual[name]["path"]).resolve(),
                name,
            )

    def test_windows_io_types_use_the_same_locked_bindings(self) -> None:
        for manifest in ("Cargo.lock", "fuzz/Cargo.lock"):
            with self.subTest(lockfile=manifest):
                packages = tomllib.loads((ROOT / manifest).read_text(encoding="utf-8"))["package"]
                bindings = []
                for owner in ("corcovado", "miow"):
                    package = next(package for package in packages if package["name"] == owner)
                    bindings.append(next(dependency for dependency in package["dependencies"]
                                         if dependency.startswith("windows-sys ")))
                self.assertEqual(bindings[0], bindings[1], "OVERLAPPED types must share one binding crate")

    def test_cargo_updates_keep_shared_manifests_and_lockfiles_together(self) -> None:
        import yaml

        config = yaml.safe_load((ROOT / ".github/dependabot.yml").read_text(encoding="utf-8"))
        cargo = [entry for entry in config["updates"] if entry["package-ecosystem"] == "cargo"]
        # Fuzz targets consume path crates with workspace-inherited dependencies.
        # Separate jobs can update the shared Cargo.toml but only one Cargo.lock.
        self.assertEqual(len(cargo), 1, "Cargo workspaces must share an update job")
        self.assertNotIn("directory", cargo[0])
        self.assertEqual(set(cargo[0]["directories"]), {"/", "/fuzz"})
        for update_type in ("version-updates", "security-updates"):
            with self.subTest(update_type=update_type):
                groups = [
                    group for group in cargo[0]["groups"].values()
                    if group.get("applies-to", "version-updates") == update_type
                ]
                self.assertEqual(len(groups), 1)
                self.assertEqual(groups[0]["patterns"], ["*"])
                self.assertNotIn("dependency-type", groups[0])

    def test_compiler_selection_matches_repository_pin(self) -> None:
        import yaml

        pin = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
        for name in ("ci.yml", "release.yml", "nightly.yml", "linux-early-access.yml", "accessibility-native.yml", "windows-editor-native.yml", "performance-trend.yml", "real-agent-sessions.yml"):
            with self.subTest(workflow=name):
                workflow = yaml.safe_load((ROOT / ".github/workflows" / name).read_text(encoding="utf-8"))
                # A global default cannot override the checkout's toolchain file.
                self.assertEqual(workflow["env"].get("RUSTUP_TOOLCHAIN"), pin)

    def test_native_accessibility_remains_manual_and_fails_closed(self) -> None:
        mutations = (
            ("  workflow_dispatch:", "  push:"),
            ("runner: [macos-26, macos-26-intel]", "runner: [macos-26]"),
            ("    timeout-minutes: 15", "    timeout-minutes: 15\n    continue-on-error: true"),
            ("  contents: read", "  contents: write"),
            ("persist-credentials: false", "persist-credentials: true"),
            ("cargo test -p accesskit_macos --lib --locked", "echo skipped"),
            ("cargo run -p accesskit_macos --example native-accessibility-smoke --locked", "echo skipped"),
            # The candidate the caller names is what gets tested, on every checkout.
            ("        type: string\n        required: false\n        default: ''", "        type: string"),
            ("ref: ${{ inputs.ref || github.sha }}", "ref: ${{ github.sha }}"),
        )
        for old, new in mutations:
            with self.subTest(mutation=old):
                result = self.run_checker_with_replacement(old, new, "accessibility-native.yml")
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn("native accessibility assurance", result.stdout + result.stderr)
        for occurrence in (1, 2):
            with self.subTest(checkout_without_the_named_commit=occurrence):
                result = self.run_checker_with_nth_replacement(
                    "          ref: ${{ inputs.ref || github.sha }}\n", "", occurrence, "accessibility-native.yml")
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn("native accessibility assurance", result.stdout + result.stderr)

    def test_native_benchmarks_have_an_independent_bounded_job(self) -> None:
        import shlex
        import yaml

        workflow = yaml.safe_load((ROOT / ".github/workflows/accessibility-native.yml").read_text(encoding="utf-8"))
        jobs = workflow["jobs"]
        benchmark_jobs = {
            name: job for name, job in jobs.items()
            if any(line.strip().startswith("cargo bench ")
                   for step in job.get("steps", [])
                   for line in step.get("run", "").splitlines())
        }
        self.assertEqual(len(benchmark_jobs), 1)
        name, job = next(iter(benchmark_jobs.items()))
        # The Intel UI scenarios consume most of their 150-minute budget.
        # Release-profile compilation must not cancel the benchmark workload.
        self.assertNotEqual(name, "controlled-visual")
        self.assertNotIn("needs", job)
        self.assertNotIn("if", job)
        self.assertFalse(job.get("continue-on-error", False))
        self.assertGreater(job["timeout-minutes"], 0)
        self.assertLessEqual(job["timeout-minutes"], 45)
        self.assertEqual(jobs["controlled-visual"]["timeout-minutes"], 150)
        self.assertEqual(set(job["strategy"]["matrix"]["runner"]), {"macos-26", "macos-26-intel"})
        commands = []
        for step in job["steps"]:
            lines = [line.strip() for line in step.get("run", "").splitlines()
                     if line.strip().startswith("cargo bench ")]
            if not lines:
                continue
            self.assertNotIn("if", step)
            self.assertFalse(step.get("continue-on-error", False))
            self.assertIn("set -euo pipefail", step["run"])
            commands.extend(shlex.split(line) for line in lines)
        prefix = "cargo bench -p "
        sampling = " --sample-size 10 --measurement-time 1 --warm-up-time 1"
        self.assertEqual(commands, [shlex.split(command) for command in (
            prefix + "automexia-renderer-benchmarks --bench text_fit --locked -- responsive_fitting" + sampling,
            prefix + "rio-vt --bench vt_input --locked -- 'prompt_(startup_resize|passthrough|native_markers)_snapshot'" + sampling,
            prefix + "rio-vt --bench vt_input --locked -- native_untrusted_output" + sampling,
            prefix + "teletypewriter --bench pty_io --locked -- --measurement-time 1 --warm-up-time 1",
            # The cold first capture runs each measurement in a fresh child process and does not use Criterion.
            prefix + "rio-vt --bench capture_cold --locked",
        )])
        uploads = [step for step in job["steps"]
                   if step.get("uses", "").startswith("actions/upload-artifact@")]
        self.assertEqual(len(uploads), 1)
        self.assertEqual(uploads[0]["if"], "always()")
        self.assertEqual(uploads[0]["with"]["if-no-files-found"], "error")
        self.assertEqual(set(uploads[0]["with"]["path"].splitlines()), {
            "target/criterion/responsive_fitting",
            "target/criterion/unix_prompt_startup_resize_snapshot",
            "target/criterion/conpty_prompt_passthrough_snapshot",
            "target/criterion/fish_prompt_native_markers_snapshot",
            "target/criterion/native_untrusted_output",
            "target/criterion/pty_process",
            "target/criterion/pty_output",
        })

    @staticmethod
    def populate_contract_root(root: Path) -> None:
        shutil.copytree(ROOT / ".github", root / ".github")
        shutil.copy2(ROOT / "rust-toolchain.toml", root / "rust-toolchain.toml")
        shutil.copy2(ROOT / "Cargo.toml", root / "Cargo.toml")
        for package in ("sugarloaf", "rio-backend"):
            (root / package).mkdir()
            shutil.copy2(
                ROOT / package / "Cargo.toml",
                root / package / "Cargo.toml",
            )

    def run_checker_with_replacement(
        self, old: str, new: str, workflow_name: str = "ci.yml"
    ) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            self.populate_contract_root(root)
            workflow = root / ".github" / "workflows" / workflow_name
            source = workflow.read_text(encoding="utf-8")
            self.assertIn(old, source)
            workflow.write_text(source.replace(old, new, 1), encoding="utf-8")
            return subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )

    def run_checker_with_nth_replacement(
        self, old: str, new: str, occurrence: int, workflow_name: str = "ci.yml"
    ) -> subprocess.CompletedProcess[str]:
        """Replace one specific copy of text that several jobs share."""
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            self.populate_contract_root(root)
            workflow = root / ".github" / "workflows" / workflow_name
            source = workflow.read_text(encoding="utf-8")
            position = -1
            for _ in range(occurrence):
                position = source.index(old, position + 1)
            workflow.write_text(source[:position] + new + source[position + len(old) :], encoding="utf-8")
            return subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )

    def run_checker_with_manifest_replacement(
        self,
        old: str,
        new: str,
        manifest_path: str = "sugarloaf/Cargo.toml",
    ) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            self.populate_contract_root(root)
            manifest = root / manifest_path
            source = manifest.read_text(encoding="utf-8")
            self.assertIn(old, source)
            manifest.write_text(source.replace(old, new, 1), encoding="utf-8")
            return subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )

    def run_checker_without_manifest(
        self, manifest_path: str = "sugarloaf/Cargo.toml"
    ) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            self.populate_contract_root(root)
            (root / manifest_path).unlink()
            return subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )

    def run_checker(self, mutation: tuple[str, str] | None = None) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            self.populate_contract_root(root)
            if mutation is not None:
                relative, addition = mutation
                path = root / ".github" / relative
                path.write_text(
                    path.read_text(encoding="utf-8") + addition,
                    encoding="utf-8",
                )
            return subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )

    def test_current_contract_passes(self) -> None:
        completed = self.run_checker()
        self.assertEqual(completed.returncode, 0, completed.stderr)

    def test_floating_workflow_compiler_is_rejected(self) -> None:
        # Installing one compiler must not leave the checkout selecting another.
        completed = self.run_checker_with_replacement(
            "RUSTUP_TOOLCHAIN: '1.96.1'",
            "RUSTUP_TOOLCHAIN: 'stable'",
        )
        self.assertNotEqual(completed.returncode, 0, completed.stderr)
        self.assertIn("compiler", completed.stderr)

    def test_every_stable_workflow_selects_the_canonical_compiler(self) -> None:
        pin = tomllib.loads(
            (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")
        )["toolchain"]["channel"]
        assignment = f"  RUSTUP_TOOLCHAIN: '{pin}'"
        # These independent mutations cover selection, scope and ambiguity; a
        # matching install command alone did not enforce the effective compiler.
        for workflow_name in (
            "ci.yml", "linux-early-access.yml", "release.yml", "nightly.yml"
        ):
            for replacement in (
                "  RUSTUP_TOOLCHAIN: '0.0.0'",
                "  RUSTUP_TOOLCHAIN: 'stable'",
                "",
                "    " + assignment,
                assignment + "\n" + assignment,
            ):
                with self.subTest(workflow=workflow_name, replacement=replacement):
                    completed = self.run_checker_with_replacement(
                        assignment, replacement, workflow_name
                    )
                    self.assertNotEqual(completed.returncode, 0)
                    self.assertIn(
                        f"{workflow_name} compiler selection", completed.stderr
                    )

    def test_compiler_authority_is_bounded_exact_and_fail_closed(self) -> None:
        source = (ROOT / "rust-toolchain.toml").read_bytes()
        limit = 16 * 1024
        at_limit = source + b"\n#" + b"p" * (limit - len(source) - 2)
        cases = (
            (None, False),
            (b"[toolchain", False),
            (b"toolchain = []", False),
            (b"[toolchain]\nchannel = 123", False),
            (b'[toolchain]\nchannel = "stable"', False),
            (b"\xff", False),
            (at_limit, True),
            (at_limit + b"p", False),
        )
        for index, (content, valid) in enumerate(cases):
            with self.subTest(case=index), tempfile.TemporaryDirectory(
                dir=TEST_TEMP_PARENT
            ) as temporary:
                root = Path(temporary)
                self.populate_contract_root(root)
                command = [sys.executable, str(CHECKER)]
                baseline = subprocess.run(
                    command, cwd=root, capture_output=True, text=True,
                    timeout=30, check=False,
                )
                self.assertEqual(baseline.returncode, 0, baseline.stderr)
                path = root / "rust-toolchain.toml"
                if content is None:
                    path.unlink()
                else:
                    path.write_bytes(content)
                completed = subprocess.run(
                    command, cwd=root, capture_output=True, text=True,
                    timeout=30, check=False,
                )
                self.assertEqual(completed.returncode == 0, valid, completed.stderr)
                if not valid:
                    self.assertIn("compiler authority", completed.stderr)
                    self.assertNotIn(str(root), completed.stderr)
                    self.assertNotIn("Traceback", completed.stderr)

    def test_legacy_override_and_global_default_mutation_are_rejected(self) -> None:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            self.populate_contract_root(root)
            # The legacy file wins over rust-toolchain.toml, even with both
            # present; a stale contributor artifact must not silently win.
            (root / "rust-toolchain").write_text("stable\n", encoding="utf-8")
            completed = subprocess.run(
                [sys.executable, str(CHECKER)], cwd=root, capture_output=True,
                text=True, timeout=30, check=False,
            )
            self.assertNotEqual(completed.returncode, 0)
            self.assertIn("shadowed by legacy rust-toolchain", completed.stderr)
        for workflow_name in ("ci.yml", "linux-early-access.yml", "release.yml"):
            completed = self.run_checker_with_replacement(
                "python tools/ci/rust_toolchain.py verify --kind development",
                'rustup default "$RUSTUP_TOOLCHAIN"', workflow_name
            )
            self.assertNotEqual(completed.returncode, 0)
            self.assertIn("without changing runner defaults", completed.stderr)

    def test_msrv_authority_is_bounded_exact_and_redacted(self) -> None:
        source = (ROOT / "Cargo.toml").read_bytes()
        limit = 256 * 1024
        at_limit = source + b"\n#" + b"p" * (limit - len(source) - 2)
        for content, valid in ((None, False), (b"\xff", False), (b"[workspace", False),
                               (b"workspace = []", False), (at_limit, True),
                               (at_limit + b"p", False)):
            with self.subTest(valid=valid, size=None if content is None else len(content)), tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
                root = Path(temporary)
                self.populate_contract_root(root)
                path = root / "Cargo.toml"
                if content is None:
                    path.unlink()
                else:
                    path.write_bytes(content)
                result = subprocess.run([sys.executable, str(CHECKER)], cwd=root,
                                        capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode == 0, valid, result.stderr)
                if not valid:
                    self.assertIn("MSRV authority", result.stderr)
                    self.assertNotIn(str(root), result.stderr)
                    self.assertNotIn("Traceback", result.stderr)

    def test_linux_release_cache_cannot_ignore_the_selected_compiler(self) -> None:
        completed = self.run_checker_with_replacement(
            "SCCACHE_GHA_VERSION=automexia-rust-%s-v2",
            "SCCACHE_GHA_VERSION: automexia-rust-stale-v1",
            "linux-early-access.yml",
        )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("compiler cache", completed.stderr)

    def test_quality_cache_is_initialized_once_before_startup(self) -> None:
        # Every job that restores the compiler cache initializes its generation
        # itself: CI has three Linux jobs, Linux Early Access has one.
        for workflow_name, cache_jobs in (("ci.yml", 3), ("linux-early-access.yml", 1)):
            source = (ROOT / ".github/workflows" / workflow_name).read_text(encoding="utf-8")
            self.assertEqual(source.count(CACHE_INITIALIZER), cache_jobs)
            self.assertEqual(source.count("id: sccache"), cache_jobs)
            self.assertLess(source.index(CACHE_INITIALIZER), source.index("id: sccache"))
            self.assertNotIn("SCCACHE_GHA_VERSION:", source)
            # GitHub rejects env-context references in job-level env. Keep the
            # runner-file handoff before sccache starts, and preserve other values.
            for replacement in (
                "",
                CACHE_INITIALIZER + "\n          " + CACHE_INITIALIZER,
                "# " + CACHE_INITIALIZER,
                CACHE_INITIALIZER.replace('"$RUSTUP_TOOLCHAIN"', '"stable"'),
                CACHE_INITIALIZER.replace(">>", ">"),
                'SCCACHE_GHA_VERSION: automexia-rust-${{ env.RUSTUP_TOOLCHAIN }}-v2',
            ):
                with self.subTest(workflow=workflow_name, replacement=replacement):
                    completed = self.run_checker_with_replacement(
                        CACHE_INITIALIZER, replacement, workflow_name
                    )
                    self.assertNotEqual(completed.returncode, 0)
                    self.assertIn("compiler cache", completed.stderr)
            moved = source.replace("          " + CACHE_INITIALIZER + "\n", "")
            moved = moved.replace("        id: sccache", "          " + CACHE_INITIALIZER + "\n        id: sccache")
            completed = self.run_checker_with_replacement(source, moved, workflow_name)
            self.assertNotEqual(completed.returncode, 0)
            self.assertIn("compiler cache", completed.stderr)

    @unittest.skipUnless(sys.platform == "linux", "native Linux Bash runner contract")
    def test_linux_runner_cache_handoff_preserves_environment_file(self) -> None:
        bash = shutil.which("bash")
        self.assertIsNotNone(bash, "native Linux workflow tests require Bash")
        for workflow_name, cache_jobs in (("ci.yml", 3), ("linux-early-access.yml", 1)):
            source = (ROOT / ".github/workflows" / workflow_name).read_text(encoding="utf-8")
            lines = [line.strip() for line in source.splitlines() if "SCCACHE_GHA_VERSION" in line]
            self.assertEqual(len(lines), cache_jobs)
            self.assertEqual(len(set(lines)), 1)
            for pin, expected in (
                ("1.96.1", "OTHER=kept\nSCCACHE_GHA_VERSION=automexia-rust-1.96.1-v2\n"),
                ("2.0.0", "OTHER=kept\nSCCACHE_GHA_VERSION=automexia-rust-2.0.0-v2\n"),
            ):
                with self.subTest(workflow=workflow_name, pin=pin), tempfile.TemporaryDirectory() as temporary:
                    root = Path(temporary)
                    script = root / "setup.sh"
                    script.write_text("set -euo pipefail\n" + lines[0] + "\n", encoding="utf-8")
                    handoff = root / "environment"
                    handoff.write_text("OTHER=kept\n", encoding="utf-8")
                    completed = subprocess.run(
                        [bash, "--noprofile", "--norc", str(script)],
                        env={**os.environ, "RUSTUP_TOOLCHAIN": pin, "GITHUB_ENV": str(handoff)},
                        capture_output=True, timeout=15, check=False,
                    )
                    self.assertEqual(completed.returncode, 0)
                    self.assertEqual(completed.stdout, b"")
                    self.assertEqual(completed.stderr, b"")
                    self.assertEqual(handoff.read_text(encoding="utf-8"), expected)

    def test_stable_release_does_not_start_for_linux_early_access(self) -> None:
        exclusion = "!startsWith(github.event.pull_request.head.ref, 'release/linux/') &&"
        source = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        # A Linux merge used to start stable authorization and fail its stricter
        # branch grammar. Skip that lane before any stable signing job can run.
        self.assertIn(exclusion, source)
        for replacement in ("", exclusion[1:], "true &&"):
            with self.subTest(replacement=replacement):
                with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
                    root = Path(temporary)
                    self.populate_contract_root(root)
                    candidate = root / ".github/workflows/release.yml"
                    candidate.write_text(source.replace(exclusion, replacement, 1), encoding="utf-8")
                    completed = subprocess.run(
                        [sys.executable, str(CHECKER)], cwd=root,
                        capture_output=True, text=True, timeout=30, check=False,
                    )
                    self.assertNotEqual(completed.returncode, 0)
                    self.assertIn("stable release must exclude Linux", completed.stderr)

    def test_ci_remains_the_automatic_free_hosted_push_and_pr_pipeline(self) -> None:
        for old, new in (
            ("  push:\n    branches: [main]\n", ""),
            (
                "  workflow_dispatch:\n",
                "  workflow_dispatch:\n  schedule:\n    - cron: '0 0 * * *'\n",
            ),
        ):
            with self.subTest(mutation=old):
                completed = self.run_checker_with_replacement(old, new)
                self.assertNotEqual(completed.returncode, 0)
                self.assertRegex(completed.stderr, r"automatic free hosted|scheduled")

    def test_a_newer_merge_cannot_cancel_the_run_of_an_older_main_commit(self) -> None:
        for old, new in (
            ("pull_request.number || github.sha }}", "pull_request.number || github.ref }}"),
            (
                "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
                "cancel-in-progress: true",
            ),
        ):
            with self.subTest(mutation=new):
                completed = self.run_checker_with_replacement(old, new)
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn("its own run", completed.stderr)

    def test_the_reviewed_scheduled_workflows_are_exactly_the_watch_the_trend_and_the_train(self) -> None:
        completed = self.run_checker(
            ("workflows/s1-assurance.yml", "\nschedule:\n  - cron: '0 0 * * *'\n")
        )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("s1-assurance.yml must not run on a schedule", completed.stderr)
        self.assertIn("dependency-watch.yml and performance-trend.yml and release-train.yml", completed.stderr)

    def test_dependency_watch_stays_daily_compile_free_and_switchable(self) -> None:
        cases = (
            ("'17 5 * * *'", "'17 * * * *'", "exactly once a day"),
            (
                "    if: ${{ vars.AUTOMEXIA_DEPENDENCY_WATCH != 'off' }}\n",
                "",
                "repository-variable off switch",
            ),
            ("          persist-credentials: false\n", "", "credential persistence"),
            ("cargo-audit audit --deny warnings", "cargo-audit audit", "warnings-denied"),
            (
                "        if: ${{ github.event_name != 'pull_request' }}\n",
                "",
                "skipped for pull requests",
            ),
            (
                "permissions:\n  contents: read\nconcurrency:",
                "permissions:\n  contents: write\nconcurrency:",
                "may only write its tracking issue",
            ),
            (
                "        id: audit\n",
                "        id: audit\n        continue-on-error: true\n",
                "must not ignore failures",
            ),
            (
                "      - name: Fail the run when the audit failed\n",
                "      - run: cargo build --locked\n      - name: Fail the run when the audit failed\n",
                "compile-free",
            ),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected):
                completed = self.run_checker_with_replacement(
                    old, new, "dependency-watch.yml"
                )
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_release_train_decides_and_reports_only_behind_a_fail_safe_switch(self) -> None:
        schedule = "    - cron: '41 14 * * 5'\n"
        only_prepare_writes = "only the release train prepare job may write through its three App token permissions"
        beyond = "may request no App permission beyond"
        cases = (
            ("'41 14 * * 5'", "'41 14 * * *'", "exactly its reviewed cron lines"),
            (schedule, schedule + "    - cron: '7 2 * * 1'\n", "exactly its reviewed cron lines"),
            ("'43 5 * * 6'", "'43 5 * * *'", "exactly its reviewed cron lines"),
            ("  workflow_dispatch:\n    inputs:\n", "  push:\n  workflow_dispatch:\n    inputs:\n", "only on its schedule"),
            ("  pull_request:\n    branches: [main]\n", "  pull_request_target:\n    branches: [main]\n", "only on its schedule"),
            ("      - tools/ci/release_train.py\n", "      - tools/ci/release_train.py\n      - tools/**\n", "limited to its own files"),
            ("&& 'rehearsal' || 'plan' }}\n  cancel-in-progress: false", "&& 'rehearsal' || 'plan' }}\n  cancel-in-progress: true",
             "never cancels"),
            ("group: release-train-${{", "group: release-train-shared-${{", "a rehearsal does not hold up a plan"),
            ("vars.AUTOMEXIA_RELEASE_TRAIN == 'plan-only' || ", "", "fail-safe repository-variable off switch"),
            ("(github.event.schedule == '41 14 * * 4' || github.event.schedule == '41 14 * * 5') && ", "",
             "fail-safe repository-variable off switch"),
            ("github.event.schedule == '41 14 * * 4' || ", "", "fail-safe repository-variable off switch"),
            ("github.event_name != 'schedule' || ", "", "fail-safe repository-variable off switch"),
            (" && (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository)",
             "", "skips fork pull requests"),
            ("permissions:\n  contents: read\nconcurrency:", "permissions:\n  contents: write\nconcurrency:", "read-only workflow permissions"),
            ("      issues: read\n", "      issues: write\n", "five read-only permissions"),
            ("      pull-requests: read\n    steps:", "      pull-requests: read\n      contents: write\n    steps:", only_prepare_writes),
            ("          persist-credentials: false\n", "", "credential persistence"),
            ("    timeout-minutes: 10\n", "    timeout-minutes: 30\n", "reviewed timeouts"),
            ("    timeout-minutes: 15\n", "    timeout-minutes: 45\n", "reviewed timeouts"),
            ("    runs-on: ubuntu-24.04\n", "    runs-on: self-hosted\n", "GitHub-Free Ubuntu runner"),
            ("      - name: Keep the plan and the facts it came from\n",
             "      - name: Ignore failures\n        continue-on-error: true\n        run: echo x\n      - name: Keep the plan and the facts it came from\n",
             "unable to ignore failures"),
            ("          permission-administration: read\n", "          permission-administration: read\n          permission-contents: write\n",
             only_prepare_writes),
            ("          permission-administration: read\n", "          permission-administration: write\n", beyond),
            ("          permission-administration: read\n", "          permission-administration: read\n          permission-issues: read\n",
             beyond),
            ("          owner: ${{ github.repository_owner }}\n          repositories: ${{ github.event.repository.name }}\n",
             "          owner: ${{ github.repository_owner }}\n", "limited to this repository"),
            ('python3 "$tool" "${args[@]}" | tee -a "$GITHUB_STEP_SUMMARY"', 'python3 "$tool" "${args[@]}"', "job summary"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:40]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_release_train_prepare_job_acts_only_on_a_prepare_decision_with_three_write_permissions(self) -> None:
        condition = " && inputs.mode == 'prepare' && inputs.now == ''"
        cases = (
            (condition, " && inputs.mode == 'prepare'", "never runs for a pull request or a simulated clock"),
            ("(github.event_name == 'schedule' && github.event.schedule == '41 14 * * 5' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on')",
             "(github.event_name == 'schedule')", "never runs for a pull request or a simulated clock"),
            ("github.event.schedule == '41 14 * * 5' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on'",
             "vars.AUTOMEXIA_RELEASE_TRAIN == 'on'", "never runs for a pull request or a simulated clock"),
            ("github.event.schedule == '41 14 * * 5' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on'",
             "github.event.schedule == '41 14 * * 5' && vars.AUTOMEXIA_RELEASE_TRAIN != 'off'",
             "never runs for a pull request or a simulated clock"),
            ("needs.plan.outputs.decision == 'prepare' && ", "", "never runs for a pull request or a simulated clock"),
            ("    needs: plan\n", "", "depending on the plan"),
            ("          permission-issues: write\n", "          permission-issues: write\n          permission-actions: write\n", beyond := "may request no App permission beyond"),
            ("          permission-issues: write\n", "          permission-issues: write\n          permission-workflows: write\n", beyond),
            ("          permission-pull-requests: write\n", "          permission-pull-requests: read\n", "Contents, Pull requests and Issues write"),
            ("          permission-contents: write\n", "", "Contents, Pull requests and Issues write"),
            ("python3 code/tools/ci/train_prepare.py publish", "python3 main/tools/ci/train_prepare.py publish",
             "run from the code checkout"),
            ("          ref: ${{ needs.plan.outputs.head }}\n", "", "commit the plan was made from"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_release_train_rehearsal_runs_only_from_main_and_only_when_asked(self) -> None:
        reason = "a rehearsal that runs only from main"
        cases = (
            ("github.ref == 'refs/heads/main' && ", "", reason),
            ("github.event.schedule == '43 5 * * 6' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on'", "github.event.schedule == '43 5 * * 6'", reason),
            ("github.event.schedule == '43 5 * * 6' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on'",
             "github.event.schedule == '43 5 * * 6' && vars.AUTOMEXIA_RELEASE_TRAIN != 'off'", reason),
            ("github.event.schedule == '43 5 * * 6' && ", "", reason),
            (" && inputs.mode == 'rehearse')", ")", reason),
            ('python3 code/tools/ci/train_rehearsal.py "${args[@]}" | tee -a "$GITHUB_STEP_SUMMARY"',
             'python3 code/tools/ci/train_rehearsal.py "${args[@]}"', "written to the job summary"),
            ("      contents: read\n      checks: read\n", "      contents: read\n      checks: write\n", "three read-only permissions"),
            ("      contents: read\n      checks: read\n", "      contents: read\n      actions: read\n      checks: read\n",
             "three read-only permissions"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_release_train_rehearsal_job_may_only_call_the_first_alpha_rehearsal_of_the_decided_commit(self) -> None:
        only = "may only call the first-alpha rehearsal of the decided commit"
        call = "    uses: ./.github/workflows/first-alpha.yml\n"
        cases = (
            ("      mode: rehearsal\n", "      mode: release\n"),
            ("      commit: ${{ needs.decide-rehearse.outputs.head }}\n", "      commit: ${{ github.sha }}\n"),
            ("      version: ${{ needs.decide-rehearse.outputs.version }}\n", "      version: ''\n"),
            (call, "    uses: ./.github/workflows/release.yml\n"),
            (call, call + "    secrets:\n      AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY: x\n"),
            (call + "    permissions:\n      contents: read\n", call + "    permissions:\n      contents: write\n"),
            (call, call + "    environment: release-prepare\n"),
            ("    if: ${{ needs.decide-rehearse.outputs.decision == 'rehearse' }}\n", "    if: ${{ always() }}\n"),
        )
        for old, new in cases:
            with self.subTest(mutation=new[:60]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(only, completed.stderr)

    def test_the_release_train_record_job_writes_one_issue_and_nothing_else(self) -> None:
        only = "only its record and report jobs may write issues"
        grants = "      actions: read\n      # The one write"
        cases = (
            ("      issues: write\n", "      issues: write\n      contents: write\n", only),
            ("      issues: write\n", "      issues: write\n      pull-requests: write\n", only),
            ("      issues: write\n", "", only),
            ("      actions: read\n      # The one write of the whole workflow", "      actions: write\n      # The one write of the whole workflow", only),
            ("    needs: [decide-rehearse, rehearse]\n", "    needs: decide-rehearse\n", "depending on the decision and the rehearsal"),
            ("    if: ${{ always() && needs.decide-rehearse.result == 'success' }}\n", "    if: ${{ always() }}\n",
             "runs after every outcome of a decided rehearsal"),
            ("          RESULT: ${{ needs.rehearse.result }}\n", "          RESULT: success\n", "told how the rehearsal ended"),
            ("python3 code/tools/ci/train_rehearsal.py record ", "python3 main/tools/ci/train_rehearsal.py record ",
             "from the code checkout"),
            ("          GH_TOKEN: ${{ github.token }}\n          RESULT",
             "          GH_TOKEN: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}\n          RESULT",
             "record job may not use an environment or a secret"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_train_report_writes_only_when_allowed_and_holds_one_write(self) -> None:
        only = "only its record and report jobs may write issues"
        block = "      issues: write\n      pull-requests: read\n"
        cases = (
            ("    if: ${{ always() && github.event_name != 'pull_request' && (needs.plan", "    if: ${{ always() && (needs.plan",
             "never for a pull request"),
            (" || needs.decide-rehearse.result == 'success') }}", ") }}", "never for a pull request"),
            (" && inputs.now == '') || (github.event_name == 'schedule'", ") || (github.event_name == 'schedule'",
             "without a simulated clock"),
            ("(github.event_name == 'schedule' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on') }}", "(github.event_name == 'schedule') }}",
             "without a simulated clock"),
            ('          if [ "$WRITE" != true ]; then\n            args+=(--dry-run)\n          fi\n', "",
             "a dry run of the report"),
            ("    needs: [plan, prepare, decide-rehearse, rehearse, record, upgrade]\n", "    needs: [plan]\n",
             "waiting for every job"),
            ("          AUTOMEXIA_UPGRADE_GATE: ${{ vars.AUTOMEXIA_UPGRADE_GATE }}\n", "", "whether the upgrade check blocks"),
            (block, block + "      contents: write\n", only),
            (block, "      issues: write\n      pull-requests: write\n", only),
            (block, "      pull-requests: read\n", only),
            ("python3 code/tools/ci/train_report.py", "python3 main/tools/ci/train_report.py", "from the code checkout"),
            ("python3 code/tools/ci/release_train.py collect ", "python3 main/tools/ci/release_train.py collect ",
             "own collection of the facts"),
            ("          WRITE: ", "          KEY: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}\n          WRITE: ",
             "report job may not use an environment or a secret"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_a_job_added_to_or_reordered_in_the_release_train_is_refused(self) -> None:
        completed = self.run_checker_with_replacement("\n  prepare:\n", "\n  extra:\n    runs-on: ubuntu-24.04\n    steps: []\n\n  prepare:\n",
                                                      "release-train.yml")
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("exactly the plan, smoke, deep-assurance, prepare, decide-rehearse, rehearse, upgrade-inputs, "
                      "upgrade, record, report jobs, in that order", completed.stderr)

    def test_the_release_train_only_starts_the_deep_assurance_workflow(self) -> None:
        only = "may only start the deep assurance workflow"
        cases = (
            (" && vars.AUTOMEXIA_TRAIN_DEEP != 'off'", "", only),
            ("github.event.schedule == '37 18 * * 4' && vars.AUTOMEXIA_RELEASE_TRAIN == 'on' && ",
             "github.event.schedule == '37 18 * * 4' && ", only),
            ("actions/workflows/nightly.yml/dispatches", "actions/workflows/release.yml/dispatches", only),
            ("-f \"ref=$BRANCH\"", "-f \"ref=${{ github.ref_name }}\"", only),
            ("      # Starting a workflow needs this. The job does nothing else.\n      actions: write\n",
             "      actions: write\n      contents: write\n", only),
            ("    timeout-minutes: 5\n", "    timeout-minutes: 30\n", "reviewed timeouts"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_release_train_upgrade_check_only_reads_and_warns_until_told_to_block(self) -> None:
        runners = "three standard hosted runners"
        only = "only the release train prepare job may write"
        permissions = "    permissions:\n      contents: read\n      actions: read\n    steps:\n"
        cases = (
            ("    name: Upgrade check inputs\n    needs: [decide-rehearse, rehearse]\n"
             "    if: ${{ needs.decide-rehearse.outputs.decision == 'rehearse' }}\n",
             "    name: Upgrade check inputs\n    needs: [decide-rehearse, rehearse]\n    if: ${{ always() }}\n",
             "only after a rehearsal that succeeded"),
            ("    needs: [decide-rehearse, upgrade-inputs]\n", "    needs: decide-rehearse\n", "verified packages"),
            ("      fail-fast: false\n", "      fail-fast: true\n", runners),
            ("            runner: windows-2025\n", "            runner: self-hosted\n", runners),
            ("            runner: macos-26\n", "            runner: macos-26-xlarge\n", runners),
            ("    runs-on: ${{ matrix.runner }}\n", "    runs-on: ${{ inputs.mode }}\n", runners),
            (permissions, "    permissions:\n      contents: write\n      actions: read\n    steps:\n", only),
            (permissions, "    permissions:\n      contents: read\n    steps:\n",
             "two read permissions of the upgrade jobs"),
            ('python3 code/tools/ci/config_roundtrip.py "${args[@]}"',
             'python3 candidate/tools/ci/config_roundtrip.py "${args[@]}"', "verified by the tool from the code checkout"),
            ("python code/tools/ci/config_roundtrip.py run ", "python candidate/tools/ci/config_roundtrip.py run ",
             "platform check run by the tool from the code checkout"),
            ("vars.AUTOMEXIA_UPGRADE_GATE == 'block' && 'block' || 'warn'", "'block'", "only warns until the owner"),
            ("          GH_TOKEN: ${{ github.token }}\n          TAG:",
             "          GH_TOKEN: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}\n          TAG:",
             "upgrade-inputs job may not use an environment or a secret"),
            ("          PLATFORM: ${{ matrix.platform }}\n",
             "          PLATFORM: ${{ matrix.platform }}\n          KEY: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}\n",
             "upgrade job may not use an environment or a secret"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_only_the_release_train_smoke_and_prepare_jobs_may_use_an_environment_and_one_secret(self) -> None:
        reason = "may use the release-prepare environment and its one App private key secret"
        cases = (
            ("    environment: release-prepare\n", "    environment: stable-release\n", reason),
            ("    environment: release-prepare\n", "", reason),
            ("    outputs:\n      decision:", "    environment: release-prepare\n    outputs:\n      decision:",
             "plan job may not use an environment or a secret"),
            ("private-key: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}", "private-key: ${{ secrets.OTHER_KEY }}", reason),
            ("          GH_TOKEN: ${{ github.token }}\n",
             "          GH_TOKEN: ${{ github.token }}\n          KEY: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}\n",
             "plan job may not use an environment or a secret"),
        )
        for old, new, expected in cases:
            with self.subTest(mutation=old[:40], expected=expected):
                completed = self.run_checker_with_replacement(old, new, "release-train.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_prepare_job_cannot_use_a_second_secret_or_a_second_environment(self) -> None:
        second = "        env:\n          GH_TOKEN: ${{ steps.app.outputs.token }}\n"
        completed = self.run_checker_with_nth_replacement(
            second, second + "          KEY: ${{ secrets.AUTOMEXIA_RELEASE_APP_PRIVATE_KEY }}\n", 2, "release-train.yml")
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("(prepare)", completed.stderr)
        completed = self.run_checker_with_nth_replacement(
            "    environment: release-prepare\n", "    environment: release-prepare\n    environment: other\n", 2,
            "release-train.yml")
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("(prepare)", completed.stderr)

    def test_the_train_pull_request_gate_judges_only_train_branches_from_a_trusted_checkout_with_read_access(self) -> None:
        condition = ("    if: ${{ github.event.pull_request.head.repo.full_name == github.repository"
                     " && startsWith(github.head_ref, 'train/') }}\n")
        cases = (
            (condition, "", "skip other branches and fork pull requests"),
            ("startsWith(github.head_ref, 'train/')", "startsWith(github.head_ref, 'release/')", "skip other branches"),
            ("  pull_request:\n    branches: [main]\n", "  pull_request_target:\n    branches: [main]\n", "run only for pull requests"),
            ("  pull_request:\n    branches: [main]\n", "  pull_request:\n    branches: [main]\n  push:\n", "run only for pull requests"),
            ("          ref: ${{ github.event.pull_request.base.sha }}\n          path: trusted\n",
             "          ref: ${{ github.event.pull_request.head.sha }}\n          path: trusted\n", "trusted checkout of the base commit"),
            ("python3 trusted/tools/ci/train_gate.py --root pr ", "python3 pr/tools/ci/train_gate.py --root pr ", "from the trusted checkout"),
            ("python3 trusted/tools/ci/release_notes.py --root pr check", "python3 pr/tools/ci/release_notes.py --root pr check",
             "may not run code from the pull request"),
            ("permissions:\n  contents: read\nconcurrency:", "permissions:\n  contents: write\nconcurrency:", "read-only permissions"),
            ("    timeout-minutes: 10\n", "    timeout-minutes: 60\n", "10-minute timeout"),
            ("          persist-credentials: false\n", "", "credential persistence"),
            ("      - name: Check that only the release preparation changed\n",
             "      - name: Use a secret\n        env:\n          K: ${{ secrets.ANYTHING }}\n        run: echo x\n"
             "      - name: Check that only the release preparation changed\n", "secret-free"),
            ("    permissions:\n      contents: read\n    steps:\n", "    environment: release-prepare\n    permissions:\n      contents: read\n    steps:\n",
             "private GitHub environments"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "train-pr-gate.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_the_release_freeze_check_stays_read_only_and_runs_only_the_base_tool(self) -> None:
        cases = (
            ("  pull_request:\n", "  pull_request_target:\n", "run only for pull requests"),
            ("  pull_request:\n", "  push:\n  pull_request:\n", "run only for pull requests"),
            ("    types: [opened, synchronize, reopened, labeled, unlabeled, ready_for_review]\n",
             "    types: [opened]\n", "a pull-request trigger on main"),
            ("      issues: read\n", "      issues: write\n", "read-only"),
            ("permissions:\n  contents: read\nconcurrency:", "permissions:\n  contents: write\nconcurrency:", "read-only"),
            ("    if: ${{ vars.AUTOMEXIA_FREEZE_MODE != 'off' }}\n", "", "its off switch"),
            ("    timeout-minutes: 5\n", "    timeout-minutes: 60\n", "its off switch"),
            ("          ref: ${{ github.event.pull_request.base.sha }}\n",
             "          ref: ${{ github.event.pull_request.head.sha }}\n", "from the base commit"),
            ("tool=trusted/tools/ci/train_freeze.py", "tool=pr/tools/ci/train_freeze.py", "run from the base commit"),
            ('--event "$GITHUB_EVENT_PATH"', '--event "$EVENT"', "reading the event file"),
            ("          GH_TOKEN: ${{ github.token }}\n", "          GH_TOKEN: ${{ secrets.TOKEN }}\n", "secret-free"),
            ("          GH_TOKEN: ${{ github.token }}\n",
             "          GH_TOKEN: ${{ github.token }}\n          BRANCH: ${{ github.head_ref }}\n", "never read the pull request"),
            ("    steps:\n", "    steps:\n      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1\n",
             "only the base commit"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, mutation=new[:48]):
                completed = self.run_checker_with_replacement(old, new, "release-freeze.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_no_other_workflow_may_use_the_release_train_exception_for_environments(self) -> None:
        completed = self.run_checker(("workflows/dependency-watch.yml", "\n    environment: release-prepare\n"))
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("private GitHub environments", completed.stderr)

    def test_main_policy_runs_for_every_main_commit_and_stays_cheap_and_read_only(self) -> None:
        group = "main-policy-${{ github.event.pull_request.number || github.sha }}"
        cases = (
            (group, "main-policy-${{ github.ref }}", "a concurrency group per commit"),
            (
                "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
                "cancel-in-progress: true",
                "a concurrency group per commit",
            ),
            ("  push:\n    branches: [main]\n", "  push:\n", "push trigger limited to main"),
            ("  workflow_dispatch:\n", "  workflow_dispatch:\n  merge_group:\n", "only on pushes to main"),
            (
                "    if: ${{ vars.AUTOMEXIA_MAIN_POLICY != 'off' }}\n",
                "",
                "repository-variable off switch",
            ),
            ("          persist-credentials: false\n", "", "credential persistence"),
            (
                "        run: python3 -m unittest discover -s tools/ci -p 'test_*.py'\n",
                "        run: echo skipped\n",
                "complete Python contract suite",
            ),
            (
                "        run: python3 tools/ci/validate_repository.py\n",
                "        run: echo skipped\n",
                "repository validator",
            ),
            (
                "permissions:\n  contents: read\nconcurrency:",
                "permissions:\n  contents: write\nconcurrency:",
                "read-only, hosted and unable to ignore failures",
            ),
            (
                "      - name: Select Python\n",
                "      - name: Compile\n        run: cargo build --locked\n      - name: Select Python\n",
                "compile-free",
            ),
            (
                "jobs:\n  policy:\n",
                "jobs:\n  extra:\n    runs-on: ubuntu-24.04\n    steps: []\n  policy:\n",
                "exactly one job",
            ),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, old=old[:40]):
                completed = self.run_checker_with_replacement(old, new, "main-policy.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_runner_capacity_retry_stays_a_narrow_compile_free_api_caller(self) -> None:
        # The workflow re-runs CI with write access to Actions, so every way it
        # could start consuming pull request code or widen its authority must
        # fail closed, and every boundary it relies on must be pinned.
        trigger = "  workflow_run: # zizmor: ignore[dangerous-triggers]"
        cases = (
            (
                "    workflows: [CI, First alpha release, Release train]\n",
                "    workflows: [CI, First alpha release, Release train, Stable release]\n",
                "a trigger limited to completed CI, first-alpha release and release train runs",
            ),
            (
                "    workflows: [CI, First alpha release, Release train]\n",
                "    workflows: [CI, First alpha release]\n",
                "a trigger limited to completed CI, first-alpha release and release train runs",
            ),
            (
                "    types: [completed]\n",
                "    types: [requested]\n",
                "a trigger limited to completed CI, first-alpha release and release train runs",
            ),
            (
                "  workflow_dispatch:\n    inputs:",
                "  pull_request_target:\n  workflow_dispatch:\n    inputs:",
                "only after a CI, first-alpha or release train run",
            ),
            ("permissions: {}\n", "permissions:\n  contents: read\n", "empty workflow-level permission set"),
            ("      actions: write\n", "      actions: read\n", "Actions write, checks read and contents read"),
            ("      checks: read\n", "      checks: write\n", "Actions write, checks read and contents read"),
            ("      contents: read\n", "      contents: write\n", "Actions write, checks read and contents read"),
            (
                "    if: ${{ vars.AUTOMEXIA_CI_CAPACITY_RETRY != 'off' && ",
                "    if: ${{ ",
                "repository-variable off switch",
            ),
            ("    timeout-minutes: 10\n", "    timeout-minutes: 60\n", "10-minute timeout"),
            ("          persist-credentials: false\n", "", "credential persistence"),
            (
                "          persist-credentials: false\n",
                "          persist-credentials: false\n          ref: ${{ github.event.workflow_run.head_sha }}\n",
                "must not check out or consume pull request code",
            ),
            (
                "          persist-credentials: false\n",
                "          persist-credentials: false\n          repository: someone/else\n",
                "must not check out or consume pull request code",
            ),
            (
                "          RUN_ID: ${{ github.event.workflow_run.id || inputs.run_id }}\n",
                "          RUN_ID: ${{ github.event.workflow_run.id || inputs.run_id }}\n"
                "          BRANCH: ${{ github.event.workflow_run.head_branch }}\n"
                "          SHA: ${{ github.event.workflow_run.head_sha }}\n",
                "must not check out or consume pull request code",
            ),
            (
                "      - name: Decide whether",
                "      - uses: actions/download-artifact@0123456789012345678901234567890123456789\n"
                "      - name: Decide whether",
                "must not check out or consume pull request code",
            ),
            (
                "          GH_TOKEN: ${{ github.token }}\n",
                "          GH_TOKEN: ${{ secrets.RELEASE_TOKEN }}\n",
                "must not check out or consume pull request code",
            ),
            (
                "    runs-on: ubuntu-24.04\n",
                "    runs-on: ubuntu-24.04\n    continue-on-error: true\n",
                "unable to ignore failures",
            ),
            (
                "          APPLY: ${{ github.event_name == 'workflow_run' || inputs.apply }}\n",
                "          APPLY: 'true'\n",
                "automatic re-runs after CI and report-only manual dispatch",
            ),
            (
                '          python3 tools/ci/retry_unacquired_jobs.py "${arguments[@]}"\n',
                "          echo skipped\n",
                "reviewed decision script",
            ),
            (
                "          python3 tools/ci/retry_unacquired_jobs.py",
                "          cargo build --locked\n          python3 tools/ci/retry_unacquired_jobs.py",
                "compile-free",
            ),
            (
                trigger,
                trigger + "\n    # second\n  workflow_dispatch: # zizmor: ignore[dangerous-triggers]",
                "single reviewed dangerous-triggers exception",
            ),
            (
                "jobs:\n  retry:\n",
                "jobs:\n  extra:\n    runs-on: ubuntu-24.04\n    steps: []\n  retry:\n",
                "exactly one job",
            ),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected, old=old[:48]):
                completed = self.run_checker_with_replacement(old, new, "runner-capacity-retry.yml")
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_runner_capacity_retry_exception_is_the_only_unreviewed_zizmor_ignore(self) -> None:
        # The CI contract fails the pull request when zizmor reports a high
        # finding, so each suppression must stay reviewed and justified in place.
        completed = self.run_checker_with_replacement(
            "  workflow_dispatch:\n    inputs:",
            "  workflow_dispatch: # zizmor: ignore[excessive-permissions]\n    inputs:",
            "runner-capacity-retry.yml",
        )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("single reviewed dangerous-triggers exception", completed.stderr)

    def test_ci_keeps_the_name_the_capacity_retry_reacts_to(self) -> None:
        completed = self.run_checker_with_replacement("name: CI\n", "name: Continuous integration\n")
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("must keep the name CI", completed.stderr)

    def test_first_alpha_keeps_the_name_the_capacity_retry_reacts_to(self) -> None:
        completed = self.run_checker_with_replacement(
            "name: First alpha release\n", "name: First alpha build\n", "first-alpha.yml"
        )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("must keep the name First alpha release", completed.stderr)

    def test_the_release_train_keeps_the_name_the_capacity_retry_reacts_to(self) -> None:
        completed = self.run_checker_with_replacement(
            "name: Release train\n", "name: Weekly train\n", "release-train.yml"
        )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("must keep the name Release train", completed.stderr)

    def test_main_policy_matches_the_policy_steps_of_ci(self) -> None:
        import yaml

        def commands(path: str, job: str) -> list[str]:
            workflow = yaml.safe_load((ROOT / ".github/workflows" / path).read_text(encoding="utf-8"))
            return [
                line.strip()
                for step in workflow["jobs"][job]["steps"]
                for line in step.get("run", "").splitlines()
                if line.strip().startswith(("python3 ", "python "))
            ]

        watched = commands("ci.yml", "policy")
        for command in commands("main-policy.yml", "policy"):
            if command.startswith("python3 -m pip"):
                continue
            with self.subTest(command=command):
                self.assertIn(command, watched)

    def test_private_environment_is_rejected(self) -> None:
        completed = self.run_checker(
            ("workflows/s2-assurance.yml", "\n  environment: stable-release\n")
        )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("private GitHub environments", completed.stderr)

    def test_paid_or_unbounded_workflows_are_rejected(self) -> None:
        cases = (
            (
                "workflows/ci.yml",
                "\n      - uses: actions/attest@0123456789012345678901234567890123456789\n",
                "private GitHub artifact attestations",
            ),
            (
                "workflows/nightly.yml",
                "\nschedule:\n  - cron: '0 0 * * *'\n",
                "manual-only",
            ),
        )
        for relative, addition, expected in cases:
            with self.subTest(expected=expected):
                completed = self.run_checker((relative, addition))
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_only_the_release_coverage_and_compile_jobs_may_use_a_hosted_native_runner(self) -> None:
        cases = (
            ("unexpected-windows", "windows-2025", "unexpected-windows uses windows-2025"),
            ("unexpected-macos", "macos-26", "unexpected-macos uses macos-26"),
            ("unexpected-intel-macos", "macos-26-intel", "unexpected-intel-macos uses macos-26-intel"),
        )
        for job, runner, expected in cases:
            with self.subTest(job=job), tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
                root = Path(temporary)
                shutil.copytree(ROOT / ".github", root / ".github")
                workflow = root / ".github" / "workflows" / "ci.yml"
                source = workflow.read_text(encoding="utf-8")
                source = source.replace(
                    "  quality:\n", f"  {job}:\n    runs-on: {runner}\n  quality:\n", 1
                )
                workflow.write_text(source, encoding="utf-8")
                completed = subprocess.run(
                    [sys.executable, str(CHECKER)],
                    cwd=root,
                    capture_output=True,
                    text=True,
                    timeout=30,
                    check=False,
                )
            self.assertNotEqual(completed.returncode, 0)
            self.assertIn("only release-candidate-coverage, windows-compile and macos-compile", completed.stderr)
            self.assertIn(expected, completed.stderr)

    def test_compile_jobs_cannot_move_to_another_native_runner(self) -> None:
        for old, new, expected in (
            ("    runs-on: windows-2025\n    timeout-minutes: 75\n",
             "    runs-on: macos-26\n    timeout-minutes: 75\n",
             "windows-compile uses macos-26"),
            ("    runs-on: macos-26\n    timeout-minutes: 75\n",
             "    runs-on: macos-26-intel\n    timeout-minutes: 75\n",
             "macos-compile uses macos-26-intel"),
        ):
            with self.subTest(expected=expected):
                completed = self.run_checker_with_replacement(old, new)
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_compile_jobs_cannot_lose_their_native_bounded_contract(self) -> None:
        for job, check, runner in (
            ("windows-compile", "Windows compile check", "windows-2025"),
            ("macos-compile", "macOS compile check", "macos-26"),
        ):
            anchor = f"    name: {check}\n    runs-on: {runner}\n    timeout-minutes: 75\n"
            cases = (
                (anchor, anchor.replace(check, check.replace(" check", "")), "required check name"),
                (anchor, anchor.replace(f"runs-on: {runner}", "runs-on: ubuntu-24.04"), "standard hosted"),
                (anchor, anchor.replace("75", "360"), "75-minute timeout"),
                (anchor, anchor + "    if: github.event_name == 'push'\n", "unconditionally"),
                (anchor, anchor + "    needs: quality\n", "independently of other jobs"),
                (anchor, anchor + "    continue-on-error: true\n", "must not ignore failure"),
            )
            for old, new, expected in cases:
                with self.subTest(job=job, expected=expected):
                    completed = self.run_checker_with_replacement(old, new)
                    self.assertNotEqual(completed.returncode, 0)
                    self.assertIn(expected, completed.stderr)
                    self.assertIn(job, completed.stderr)
        for source_fragment in (
            "          cargo check --workspace --all-targets --locked\n",
            "        run: cargo check --workspace --all-targets --locked\n",
        ):
            with self.subTest(command=source_fragment.strip()):
                completed = self.run_checker_with_replacement(
                    source_fragment,
                    source_fragment.replace(" --locked", ""),
                )
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn("a locked native workspace compile", completed.stderr)

    def test_pull_request_policy_job_cannot_lose_its_boundaries(self) -> None:
        head = (
            "    name: Pull request policy\n"
            "    if: ${{ github.event_name == 'pull_request' }}\n"
            "    runs-on: ubuntu-24.04\n"
            "    timeout-minutes: 10\n"
            "    permissions:\n"
            "      contents: read\n"
            "      pull-requests: read\n"
        )
        cases = (
            (head, head.replace("Pull request policy", "PR policy"), "required check name"),
            (head, head.replace("    if: ${{ github.event_name == 'pull_request' }}\n", ""), "pull-request-only trigger"),
            (head, head.replace("ubuntu-24.04", "ubuntu-latest"), "GitHub-Free Ubuntu runner"),
            (head, head.replace("timeout-minutes: 10", "timeout-minutes: 120"), "10-minute timeout"),
            (head, head.replace("pull-requests: read", "pull-requests: write"), "read-only contents and pull-request permissions"),
            (head, head + "    needs: quality\n", "independently of other jobs"),
            (head, head + "    continue-on-error: true\n", "must not ignore failure"),
            ("          fetch-depth: 0\n          persist-credentials: false\n\n      - name: Enforce title",
             "          persist-credentials: false\n\n      - name: Enforce title", "full history"),
            ("python3 tools/ci/check_pr_policy.py --format-approvals",
             "python3 tools/ci/check_pr_policy.py --count-approvals", "exact-head approval collection"),
            ('git show "$BASE_SHA:tools/ci/check_attribution.py"',
             'git show "$HEAD_SHA:tools/ci/check_attribution.py"', "attribution check from the base commit"),
            ('          python3 "$tool"\n', '          true\n', "attribution check run"),
            ("vars.AUTOMEXIA_PROTECTED_PATH_REVIEW || 'report'", "vars.AUTOMEXIA_PROTECTED_PATH_REVIEW || 'enforce'",
             "review-mode repository variable"),
            ("vars.AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS || '2'", "vars.AUTOMEXIA_PROTECTED_PATH_MIN_APPROVALS || '0'",
             "approval-count repository variable"),
        )
        for old, new, expected in cases:
            with self.subTest(expected=expected):
                completed = self.run_checker_with_replacement(old, new)
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(expected, completed.stderr)

    def test_required_hosted_assurance_scanners_cannot_be_removed(self) -> None:
        completed = self.run_checker(
            (
                "workflows/ci.yml",
                "\n# semgrep==1.175.0\n",
            )
        )
        # Appending a fragment must not make a complete workflow less strict.
        self.assertEqual(completed.returncode, 0, completed.stderr)
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            shutil.copytree(ROOT / ".github", root / ".github")
            workflow = root / ".github" / "workflows" / "ci.yml"
            workflow.write_text(
                workflow.read_text(encoding="utf-8").replace(
                    "GITLEAKS_VERSION: '8.30.1'", "GITLEAKS_VERSION: '0.0.0'", 1
                ),
                encoding="utf-8",
            )
            completed = subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("GitHub-Free hosted assurance", completed.stderr)
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            shutil.copytree(ROOT / ".github", root / ".github")
            workflow = root / ".github" / "workflows" / "ci.yml"
            workflow.write_text(
                workflow.read_text(encoding="utf-8").replace(
                    "SHELLCHECK_VERSION: '0.11.0'", "SHELLCHECK_VERSION: '0.0.0'", 1
                ),
                encoding="utf-8",
            )
            completed = subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("GitHub-Free hosted assurance", completed.stderr)

    def test_ordinary_ci_cannot_be_changed_back_to_all_history_scanning(self) -> None:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            shutil.copytree(ROOT / ".github", root / ".github")
            workflow = root / ".github" / "workflows" / "ci.yml"
            workflow.write_text(
                workflow.read_text(encoding="utf-8").replace(
                    '--log-opts="$log_opts"', "--log-opts=--all", 1
                ),
                encoding="utf-8",
            )
            completed = subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("legacy history", completed.stderr)

    def test_secret_scan_requires_full_history_but_quality_stays_shallow(self) -> None:
        with tempfile.TemporaryDirectory(dir=TEST_TEMP_PARENT) as temporary:
            root = Path(temporary)
            shutil.copytree(ROOT / ".github", root / ".github")
            workflow = root / ".github" / "workflows" / "ci.yml"
            source = workflow.read_text(encoding="utf-8")
            dependency = source.index("  dependency-security:\n")
            fetch = source.index("          fetch-depth: 0\n", dependency)
            workflow.write_text(
                source[:fetch] + source[fetch + len("          fetch-depth: 0\n") :],
                encoding="utf-8",
            )
            completed = subprocess.run(
                [sys.executable, str(CHECKER)],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("fetch complete history", completed.stderr)

    def test_quality_job_resource_envelope_cannot_be_weakened(self) -> None:
        # A real hosted run exhausted its free private-runner envelope while
        # linking the all-feature test graph. Each mutation must fail closed.
        sizing_step = (
            "      - name: Size build and test parallelism from the runner\n"
            "        env:\n"
            "          # Optional repository variables that replace the measured values.\n"
            "          AUTOMEXIA_CI_BUILD_JOBS: ${{ vars.AUTOMEXIA_CI_BUILD_JOBS }}\n"
            "          AUTOMEXIA_CI_TEST_THREADS: ${{ vars.AUTOMEXIA_CI_TEST_THREADS }}\n"
            '        run: python tools/ci/runner_resources.py --github-env "$GITHUB_ENV"\n'
        )
        python_dependency_step = (
            "      - name: Install pinned Python policy dependency\n"
            "        run: python -m pip install --disable-pip-version-check --no-input PyYAML==6.0.3\n"
        )
        toolchain_block = (
            "      - name: Install pinned Rust toolchain\n"
            "        shell: bash\n"
            "        run: |\n"
            "          set -euo pipefail\n"
            '          rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rustfmt --component clippy\n'
            "          python tools/ci/rust_toolchain.py verify --kind development\n"
            f"          {CACHE_INITIALIZER}\n"
        )
        job_env = "      CARGO_PROFILE_DEV_DEBUG: '0'\n"
        cases = (
            ("CARGO_PROFILE_DEV_DEBUG: '0'", "CARGO_PROFILE_DEV_DEBUG: '1'"),
            ("CARGO_PROFILE_TEST_DEBUG: '0'", "CARGO_PROFILE_TEST_DEBUG: '1'"),
            ("run: cargo clean", "run: echo skip-clean"),
            # The runner decides parallelism. Any fixed assignment, including the
            # old small-runner value, is refused so it cannot starve or waste one.
            (job_env, job_env + "      CARGO_BUILD_JOBS: '1'\n"),
            (job_env, job_env + "      CARGO_BUILD_JOBS: '4'\n"),
            (job_env, job_env + "      NEXTEST_TEST_THREADS: '1'\n"),
            (job_env, job_env + "      NEXTEST_TEST_THREADS: '8'\n"),
            # The sizing step must run exactly once, before any Rust command.
            (sizing_step, ""),
            (sizing_step, sizing_step + sizing_step),
            (
                sizing_step + python_dependency_step + toolchain_block,
                python_dependency_step + toolchain_block + sizing_step,
            ),
            (
                '        run: python tools/ci/runner_resources.py --github-env "$GITHUB_ENV"\n',
                '        run: echo "sizing skipped"\n',
            ),
        )
        for old, new in cases:
            with self.subTest(setting=old, replacement=new[:60]):
                completed = self.run_checker_with_replacement(old, new)
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn("resource envelope", completed.stderr)

        ordered_steps = (
            "      - name: Reclaim lint artifacts before the all-feature test build\n"
            "        run: cargo clean\n\n"
            "      - name: Workspace unit and integration tests\n"
            "        run: cargo nextest run --workspace --all-features --locked --profile ci\n"
        )
        reordered_steps = (
            "      - name: Workspace unit and integration tests\n"
            "        run: cargo nextest run --workspace --all-features --locked --profile ci\n\n"
            "      - name: Reclaim lint artifacts before the all-feature test build\n"
            "        run: cargo clean\n"
        )
        completed = self.run_checker_with_replacement(ordered_steps, reordered_steps)
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("resource envelope", completed.stderr)

    def test_every_linux_ci_job_keeps_the_shared_resource_envelope(self) -> None:
        # quality, native-ui and visual-baseline each measure their own runner
        # and restore their own compiler cache, so each copy is mutated alone.
        sizing = '        run: python tools/ci/runner_resources.py --github-env "$GITHUB_ENV"\n'
        labels = {1: "quality", 2: "native UI", 3: "visual baseline"}
        cases = (
            (sizing, '        run: echo "sizing skipped"\n', "resource envelope must size build and test"),
            ("      RUSTC_WRAPPER: sccache\n", "", "resource envelope must keep exactly one job-level RUSTC_WRAPPER"),
            (
                "      CARGO_PROFILE_DEV_DEBUG: '0'\n",
                "      CARGO_PROFILE_DEV_DEBUG: '0'\n      CARGO_BUILD_JOBS: '1'\n",
                "resource envelope must size CARGO_BUILD_JOBS from the runner",
            ),
            (
                "      CARGO_PROFILE_DEV_DEBUG: '0'\n",
                "      CARGO_PROFILE_DEV_DEBUG: '0'\n      NEXTEST_TEST_THREADS: '4'\n",
                "resource envelope must size NEXTEST_TEST_THREADS from the runner",
            ),
            ("        id: sccache\n", "", "compiler cache must keep exactly one compiler-cache step identity"),
            (
                "          persist-credentials: false\n\n      - name: Select Python for compiler-policy bootstrap\n",
                "          persist-credentials: false\n          fetch-depth: 0\n\n"
                "      - name: Select Python for compiler-policy bootstrap\n",
                "economical shallow checkout",
            ),
        )
        for old, new, expected in cases:
            for occurrence, label in labels.items():
                with self.subTest(job=label, expected=expected, old=old[:40]):
                    completed = self.run_checker_with_nth_replacement(old, new, occurrence)
                    self.assertNotEqual(completed.returncode, 0)
                    self.assertIn(expected, completed.stderr)
                    self.assertIn(label, completed.stderr)

    def test_the_release_gate_waits_for_every_linux_ci_job(self) -> None:
        import yaml

        workflow = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
        self.assertEqual(
            set(workflow["jobs"]["release-candidate-coverage"]["needs"]),
            {"quality", "native-ui", "visual-baseline", "release-candidate"},
        )
        # The renamed artifacts keep their reviewer-facing names.
        names = {
            step["with"]["name"]
            for job in ("native-ui", "visual-baseline")
            for step in workflow["jobs"][job]["steps"]
            if str(step.get("uses", "")).startswith("actions/upload-artifact@")
        }
        self.assertEqual(
            names,
            {"native-linux-ui-reports", "visual-regression-reports", "visual-regression-candidates"},
        )

    def test_quality_compiler_cache_is_versioned_and_non_shipping(self) -> None:
        workflow = (ROOT / ".github" / "workflows" / "ci.yml").read_text(
            encoding="utf-8"
        )
        # Each of the three Linux jobs owns the same cache contract; the first
        # one (quality) is representative and is the one the mutations below hit.
        for job, following in (
            ("quality", "native-ui"),
            ("native-ui", "visual-baseline"),
            ("visual-baseline", "dependency-security"),
        ):
            body = workflow.split(f"  {job}:\n", 1)[1].split(f"  {following}:\n", 1)[0]
            self.assertIn("SCCACHE_GHA_VERSION=automexia-rust-%s-v2", body, job)
            self.assertIn("run: sccache --show-stats", body, job)
            self.assertNotRegex(body, r"(?m)^\s+target(?:/.*)?\s*$", job)
        quality = workflow.split("  quality:\n", 1)[1].split("  native-ui:\n", 1)[0]
        required = (
            "mozilla-actions/sccache-action@fc920bf0ec8de6ee65d409111f7ec508035751ba",
            "version: v0.16.0",
            "SCCACHE_GHA_ENABLED: 'true'",
            "SCCACHE_GHA_VERSION=automexia-rust-%s-v2",
            "RUSTC_WRAPPER: sccache",
            "sccache --show-stats",
            "cargo-sources-v1-${{ runner.os }}-${{ hashFiles('Cargo.lock') }}",
        )
        for token in required:
            with self.subTest(token=token):
                self.assertEqual(quality.count(token), 1)
        self.assertNotRegex(quality, r"(?m)^\s+target(?:/.*)?\s*$")

        for old, new in (
            (
                "fc920bf0ec8de6ee65d409111f7ec508035751ba",
                "1111111111111111111111111111111111111111",
            ),
            ("version: v0.16.0", "version: v0.15.0"),
            ("SCCACHE_GHA_ENABLED: 'true'", "SCCACHE_GHA_ENABLED: 'false'"),
            (
                "SCCACHE_GHA_VERSION=automexia-rust-%s-v2",
                "SCCACHE_GHA_VERSION: unversioned",
            ),
            ("RUSTC_WRAPPER: sccache", "RUSTC_WRAPPER: rustc"),
            ("run: sccache --show-stats", "run: echo stats-skipped"),
            (
                "cargo-sources-v1-${{ runner.os }}-${{ hashFiles('Cargo.lock') }}",
                "cargo-sources-v1-static",
            ),
        ):
            with self.subTest(mutation=old):
                completed = self.run_checker_with_replacement(old, new)
                self.assertNotEqual(completed.returncode, 0)
                self.assertRegex(
                    completed.stderr.casefold(), r"cache|resource envelope"
                )

    def test_image_rendering_linux_backends_cannot_be_removed(self) -> None:
        # The hosted regression occurred only in the stand-alone Sugarloaf
        # command because the preceding workspace build had hidden this edge.
        complete = 'rio-window = { workspace = true, features = ["x11", "wayland"] }'
        for weakened in (
            'rio-window = { workspace = true, features = ["x11"] }',
            'rio-window = { workspace = true, features = ["wayland"] }',
            "",
            f"{complete}\n{complete}",
        ):
            with self.subTest(weakened=weakened):
                completed = self.run_checker_with_manifest_replacement(
                    complete, weakened
                )
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(
                    "image-rendering Linux platform contract", completed.stderr
                )

        missing = self.run_checker_without_manifest()
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("image-rendering Linux platform contract", missing.stderr)

    def test_image_rendering_backend_order_is_not_a_textual_contract(self) -> None:
        completed = self.run_checker_with_manifest_replacement(
            'features = ["x11", "wayland"]',
            'features = ["wayland", "x11"]',
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)

    def test_rio_backend_linux_features_must_reach_optional_window(self) -> None:
        cases = (
            (
                'x11 = ["rio-vt/x11", "rio-window?/x11"]',
                'x11 = ["rio-vt/x11"]',
            ),
            (
                'wayland = ["rio-vt/wayland", "rio-window?/wayland"]',
                'wayland = ["rio-vt/wayland"]',
            ),
            (
                'default = ["renderer", "wayland", "x11", "rio-window", "graphics"]',
                'default = ["renderer", "wayland", "x11", "graphics"]',
            ),
        )
        for complete, weakened in cases:
            with self.subTest(weakened=weakened):
                completed = self.run_checker_with_manifest_replacement(
                    complete,
                    weakened,
                    "rio-backend/Cargo.toml",
                )
                self.assertNotEqual(completed.returncode, 0)
                self.assertIn(
                    "image-rendering rio-backend contract", completed.stderr
                )

        missing = self.run_checker_without_manifest("rio-backend/Cargo.toml")
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("image-rendering rio-backend contract", missing.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=2)
