#!/usr/bin/env python3
"""Contract and mutation tests for the runner-capacity retry decision."""

from __future__ import annotations

import contextlib
import io
import json
import os
import subprocess
import tempfile
import unittest
from copy import deepcopy
from pathlib import Path
from unittest import mock

import retry_unacquired_jobs as retry

REPOSITORY = "example-owner/example-repo"
CAPACITY_MESSAGE = "The job was not acquired by Runner of type hosted even after multiple attempts"
CAPACITY_NOTICE = (
    "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times."
)

# Shapes recorded from the GitHub REST API for a real run whose macOS job waited
# fifteen minutes without a runner. Identifiers and names are fictional.
RUN = {
    "id": 4001,
    "path": ".github/workflows/ci.yml",
    "status": "completed",
    "conclusion": "failure",
    "run_attempt": 1,
    "event": "pull_request",
    "head_repository": {"full_name": REPOSITORY},
    "head_branch": "feature/example",
    "head_sha": "a" * 40,
}
NEWER_SHA = "b" * 40


def job(name: str, conclusion: str, *, steps: int = 12, runner_id: int | None = 77, job_id: int = 1) -> dict:
    return {
        "id": job_id,
        "name": name,
        "status": "completed",
        "conclusion": conclusion,
        "steps": [{"name": f"step {n}"} for n in range(steps)],
        "runner_id": runner_id,
        "runner_name": "GitHub Actions 77" if runner_id else "",
    }


def unacquired(job_id: int = 9, name: str = "macOS compile check") -> dict:
    return job(name, "cancelled", steps=0, runner_id=0, job_id=job_id)


ANNOTATIONS = {
    9: [
        {"annotation_level": "failure", "message": CAPACITY_MESSAGE},
        {"annotation_level": "notice", "message": CAPACITY_NOTICE},
    ]
}


def annotations_for(item: dict) -> list[dict]:
    return ANNOTATIONS.get(item["id"], [])


class DecisionTests(unittest.TestCase):
    def decide(self, run: dict, jobs: list[dict], **overrides: object) -> retry.Decision:
        arguments = {
            "run": run,
            "jobs": jobs,
            "jobs_complete": True,
            "annotations_for": annotations_for,
            "repository": REPOSITORY,
            "head_of": lambda branch: RUN["head_sha"],
        }
        arguments.update(overrides)
        return retry.decide(**arguments)  # type: ignore[arg-type]

    def healthy(self) -> list[dict]:
        return [
            job("Repository and workflow policy", "success", job_id=2),
            job("Rust quality and tests", "success", job_id=3),
            job("Pull request policy", "skipped", steps=0, runner_id=None, job_id=4),
        ]

    def test_only_a_job_that_never_received_a_runner_is_retried(self) -> None:
        decision = self.decide(RUN, [*self.healthy(), unacquired()])
        self.assertTrue(decision.retry, decision.reason)
        self.assertEqual(decision.jobs, ["macOS compile check"])

    def test_a_real_failure_anywhere_prevents_the_retry(self) -> None:
        for conclusion in ("failure", "timed_out", "cancelled"):
            with self.subTest(conclusion=conclusion):
                real = job("Rust quality and tests", conclusion, job_id=3)
                decision = self.decide(RUN, [real, unacquired()])
                self.assertFalse(decision.retry)
                self.assertIn("Rust quality and tests", decision.reason)

    def test_a_cancelled_job_without_the_capacity_annotation_is_not_retried(self) -> None:
        # A newer push or a person cancelled it while it was still queued.
        queued = job("macOS compile check", "cancelled", steps=0, runner_id=None, job_id=10)
        self.assertFalse(self.decide(RUN, [queued]).retry)

    def test_the_capacity_notice_alone_is_not_the_failure_signature(self) -> None:
        notice_only = {10: [{"annotation_level": "notice", "message": CAPACITY_NOTICE}]}
        queued = job("macOS compile check", "cancelled", steps=0, runner_id=0, job_id=10)
        decision = self.decide(RUN, [queued], annotations_for=lambda item: notice_only.get(item["id"], []))
        self.assertFalse(decision.retry)

    def test_the_signature_must_be_a_failure_level_annotation(self) -> None:
        notice = {9: [{"annotation_level": "notice", "message": CAPACITY_MESSAGE}]}
        self.assertFalse(self.decide(RUN, [unacquired()], annotations_for=lambda item: notice.get(item["id"], [])).retry)

    def test_a_job_that_ran_any_step_or_held_a_runner_is_never_unacquired(self) -> None:
        for mutated in (
            job("macOS compile check", "cancelled", steps=1, runner_id=0, job_id=9),
            job("macOS compile check", "cancelled", steps=0, runner_id=55, job_id=9),
        ):
            with self.subTest(steps=len(mutated["steps"]), runner=mutated["runner_id"]):
                self.assertFalse(self.decide(RUN, [mutated]).retry)

    def test_a_job_that_is_not_finished_is_not_unacquired(self) -> None:
        unfinished = unacquired()
        unfinished["status"] = "in_progress"
        self.assertFalse(retry.never_acquired(unfinished, ANNOTATIONS[9]))

    def test_the_attempt_budget_bounds_the_retries(self) -> None:
        jobs = [*self.healthy(), unacquired()]
        results = [self.decide({**RUN, "run_attempt": attempt}, jobs).retry for attempt in (1, 2, 3, 4)]
        self.assertEqual(results, [True, True, False, False])
        self.assertEqual(retry.MAX_ATTEMPTS, 3)
        self.assertFalse(self.decide({**RUN, "run_attempt": 1}, jobs, max_attempts=1).retry)

    def test_unreadable_attempt_numbers_are_refused(self) -> None:
        for attempt in (None, 0, -1, "2", 1.5):
            with self.subTest(attempt=attempt):
                self.assertFalse(self.decide({**RUN, "run_attempt": attempt}, [unacquired()]).retry)

    def test_other_workflows_and_forks_are_never_re_run_automatically(self) -> None:
        for path in (
            ".github/workflows/release.yml",
            ".github/workflows/runner-capacity-retry.yml",
            ".github/workflows/first-alpha-rehearsal.yml",
            "",
            None,
        ):
            with self.subTest(path=path):
                self.assertFalse(self.decide({**RUN, "path": path}, [unacquired()]).retry)
        for head in ({"full_name": "someone-else/example-repo"}, None, {}):
            with self.subTest(head=head):
                self.assertFalse(self.decide({**RUN, "head_repository": head}, [unacquired()]).retry)

    def test_only_a_finished_failed_or_cancelled_run_is_considered(self) -> None:
        jobs = [unacquired()]
        for status, conclusion in (
            ("in_progress", None),
            ("queued", None),
            ("completed", "success"),
            ("completed", "skipped"),
            ("completed", "timed_out"),
            ("completed", "action_required"),
            ("completed", "startup_failure"),
        ):
            with self.subTest(status=status, conclusion=conclusion):
                self.assertFalse(self.decide({**RUN, "status": status, "conclusion": conclusion}, jobs).retry)
        self.assertTrue(self.decide({**RUN, "conclusion": "cancelled"}, jobs).retry)

    def test_a_truncated_job_list_is_refused_because_a_failure_could_hide_past_it(self) -> None:
        self.assertFalse(self.decide(RUN, [unacquired()], jobs_complete=False).retry)

    def test_a_run_without_any_failed_job_has_nothing_to_retry(self) -> None:
        self.assertFalse(self.decide(RUN, self.healthy()).retry)
        self.assertFalse(self.decide(RUN, []).retry)

    def test_several_unacquired_jobs_are_retried_together(self) -> None:
        second = unacquired(job_id=11, name="Windows compile check")
        annotations = {**ANNOTATIONS, 11: ANNOTATIONS[9]}
        decision = self.decide(RUN, [unacquired(), second], annotations_for=lambda item: annotations.get(item["id"], []))
        self.assertTrue(decision.retry)
        self.assertEqual(decision.jobs, ["Windows compile check", "macOS compile check"])

    def test_a_run_for_an_older_commit_is_not_re_run(self) -> None:
        # Re-running it would cancel the newer commit's run through the shared group.
        asked: list[str] = []
        for head in (NEWER_SHA, None):
            with self.subTest(head=head):
                decision = self.decide(RUN, [unacquired()], head_of=lambda branch: asked.append(branch) or head)
                self.assertFalse(decision.retry)
                self.assertIn("moved on or is gone", decision.reason)
        self.assertEqual(asked, ["feature/example", "feature/example"])

    def test_an_unreadable_branch_or_commit_is_refused(self) -> None:
        for key in ("head_branch", "head_sha"):
            for value in (None, "", 7):
                with self.subTest(key=key, value=value):
                    self.assertFalse(self.decide({**RUN, key: value}, [unacquired()]).retry)

    def test_the_decision_does_not_mutate_its_input(self) -> None:
        jobs = [*self.healthy(), unacquired()]
        before = deepcopy((RUN, jobs))
        self.decide(RUN, jobs)
        self.assertEqual((RUN, jobs), before)


FIRST_ALPHA = ".github/workflows/first-alpha.yml"
FINAL_GATE = "Require every first-alpha platform and quality gate"
EVIDENCE_JOB = "Record rehearsal evidence"
FIRST_ALPHA_RUN = {**RUN, "id": 4002, "path": FIRST_ALPHA, "event": "workflow_dispatch"}


class FirstAlphaDecisionTests(unittest.TestCase):
    """The weekly release build is the one long workflow that may be re-run automatically."""

    def decide(self, run: dict, jobs: list[dict], **overrides: object) -> retry.Decision:
        return DecisionTests().decide(run, jobs, **overrides)

    def run_with_lost_macos(self, *extra: dict) -> list[dict]:
        return [
            job("Build the release candidate", "success", job_id=2),
            unacquired(job_id=9, name="Verify ad-hoc universal DMG on Apple Silicon"),
            job(FINAL_GATE, "failure", job_id=20),
            *extra,
        ]

    def test_the_release_build_is_retried_after_the_default_branch_moved_on(self) -> None:
        decision = self.decide(FIRST_ALPHA_RUN, self.run_with_lost_macos(), head_of=lambda branch: NEWER_SHA)
        self.assertTrue(decision.retry, decision.reason)

    def test_the_release_build_is_on_the_allow_list_with_its_own_budget(self) -> None:
        self.assertIn(FIRST_ALPHA, retry.ALLOWED_WORKFLOW_PATHS)
        self.assertEqual(retry.ATTEMPT_BUDGETS[retry.CI_WORKFLOW], retry.MAX_ATTEMPTS)
        self.assertEqual(retry.ATTEMPT_BUDGETS[FIRST_ALPHA], 5)
        self.assertEqual(tuple(retry.ATTEMPT_BUDGETS), retry.ALLOWED_WORKFLOW_PATHS)

    def test_a_lost_runner_and_the_aggregate_gate_that_followed_it_are_retried_together(self) -> None:
        decision = self.decide(FIRST_ALPHA_RUN, self.run_with_lost_macos())
        self.assertTrue(decision.retry, decision.reason)
        # Only the job that never ran is named; the aggregate is re-run with it but is no cause.
        self.assertEqual(decision.jobs, ["Verify ad-hoc universal DMG on Apple Silicon"])

    def test_the_aggregate_gate_alone_is_a_real_failure(self) -> None:
        # With no job that lost its runner, a failed gate means a needed job really failed.
        decision = self.decide(FIRST_ALPHA_RUN, [job("Build the release candidate", "success"), job(FINAL_GATE, "failure", job_id=20)])
        self.assertFalse(decision.retry)
        self.assertIn(FINAL_GATE, decision.reason)

    def test_a_real_failure_next_to_a_lost_runner_is_never_retried(self) -> None:
        for conclusion in ("failure", "timed_out", "cancelled"):
            with self.subTest(conclusion=conclusion):
                real = job("Package the Windows installer", conclusion, job_id=3)
                decision = self.decide(FIRST_ALPHA_RUN, self.run_with_lost_macos(real))
                self.assertFalse(decision.retry)
                self.assertIn("Package the Windows installer", decision.reason)

    def test_only_the_named_aggregate_jobs_and_only_when_failed_are_excused(self) -> None:
        for name, conclusion in (
            ("Some other final job", "failure"),
            (FINAL_GATE, "cancelled"),
            (FINAL_GATE, "timed_out"),
        ):
            with self.subTest(name=name, conclusion=conclusion):
                jobs = [unacquired(), job(name, conclusion, job_id=20)]
                decision = self.decide(FIRST_ALPHA_RUN, jobs)
                self.assertFalse(decision.retry)
                self.assertIn(name, decision.reason)

    def test_the_rehearsal_evidence_job_is_excused_in_the_same_way(self) -> None:
        jobs = [unacquired(), job(FINAL_GATE, "failure", job_id=20), job(EVIDENCE_JOB, "failure", job_id=21)]
        self.assertTrue(self.decide(FIRST_ALPHA_RUN, jobs).retry)
        self.assertFalse(self.decide(FIRST_ALPHA_RUN, [job(EVIDENCE_JOB, "failure", job_id=21)]).retry)

    def test_an_aggregate_name_means_nothing_in_the_ci_workflow(self) -> None:
        # The same job names must not be excused outside the workflow that owns them.
        decision = self.decide(RUN, [unacquired(), job(FINAL_GATE, "failure", job_id=20)])
        self.assertFalse(decision.retry)
        self.assertIn(FINAL_GATE, decision.reason)

    def test_the_budgets_are_per_workflow(self) -> None:
        jobs = self.run_with_lost_macos()
        results = [self.decide({**FIRST_ALPHA_RUN, "run_attempt": attempt}, jobs).retry for attempt in (1, 2, 3, 4, 5, 6)]
        self.assertEqual(results, [True, True, True, True, False, False])
        ci = [self.decide({**RUN, "run_attempt": attempt}, [unacquired()]).retry for attempt in (1, 2, 3)]
        self.assertEqual(ci, [True, True, False])
        self.assertFalse(self.decide({**FIRST_ALPHA_RUN, "run_attempt": 1}, jobs, max_attempts=1).retry)

    def test_the_other_safeguards_still_hold_for_the_release_build(self) -> None:
        jobs = self.run_with_lost_macos()
        self.assertFalse(self.decide({**FIRST_ALPHA_RUN, "head_repository": {"full_name": "someone-else/example-repo"}}, jobs).retry)
        self.assertFalse(self.decide({**FIRST_ALPHA_RUN, "status": "in_progress", "conclusion": None}, jobs).retry)
        self.assertFalse(self.decide({**FIRST_ALPHA_RUN, "conclusion": "success"}, jobs).retry)
        self.assertFalse(self.decide(FIRST_ALPHA_RUN, jobs, jobs_complete=False).retry)
        no_signature = lambda item: []  # noqa: E731 - a job without the capacity annotation did not lose its runner
        self.assertFalse(self.decide(FIRST_ALPHA_RUN, jobs, annotations_for=no_signature).retry)


TRAIN = ".github/workflows/release-train.yml"
TRAIN_RUN = {**RUN, "id": 4003, "path": TRAIN, "event": "schedule"}


class ReleaseTrainDecisionTests(unittest.TestCase):
    """The Saturday rehearsal is the release build called from the train."""

    def decide(self, run: dict, jobs: list[dict], **overrides: object) -> retry.Decision:
        return DecisionTests().decide(run, jobs, **overrides)

    def lost(self, name: str) -> list[dict]:
        return [job("Train plan", "success", job_id=2), unacquired(job_id=9, name=name)]

    def test_a_rehearsal_that_lost_a_runner_is_retried_with_the_gates_that_followed(self) -> None:
        jobs = self.lost("Rehearsal / Verify ad-hoc universal DMG on Apple Silicon") + [
            job(f"Rehearsal / {FINAL_GATE}", "failure", job_id=20),
            job(f"Rehearsal / {EVIDENCE_JOB}", "failure", job_id=21),
            job("Train report", "skipped", job_id=22),
        ]
        decision = self.decide(TRAIN_RUN, jobs)
        self.assertTrue(decision.retry, decision.reason)
        self.assertEqual(decision.jobs, ["Rehearsal / Verify ad-hoc universal DMG on Apple Silicon"])

    def test_the_upgrade_check_is_retried(self) -> None:
        for name in ("Upgrade check (macos)", "Upgrade check inputs"):
            with self.subTest(name=name):
                self.assertTrue(self.decide(TRAIN_RUN, self.lost(name)).retry)

    def test_the_train_jobs_that_write_are_never_retried(self) -> None:
        for name in ("Train plan", "Open the release pull request", "Start the weekly deep assurance",
                     "Record the rehearsal on the train issue", "Train report"):
            with self.subTest(name=name):
                jobs = [unacquired(job_id=9, name=name), job("Rehearsal / Build", "success", job_id=2)]
                decision = self.decide(TRAIN_RUN, jobs)
                self.assertFalse(decision.retry)
                self.assertIn(name, decision.reason)

    def test_one_job_outside_the_rehearsal_stops_the_retry(self) -> None:
        jobs = self.lost("Rehearsal / Build") + [
            {**unacquired(job_id=9, name="Train report"), "id": 9}]
        self.assertFalse(self.decide(TRAIN_RUN, jobs).retry)

    def test_the_first_alpha_gate_names_are_not_excused_without_the_rehearsal_prefix(self) -> None:
        jobs = self.lost("Rehearsal / Build") + [job(FINAL_GATE, "failure", job_id=20)]
        self.assertFalse(self.decide(TRAIN_RUN, jobs).retry)

    def test_the_train_has_three_attempts(self) -> None:
        jobs = self.lost("Rehearsal / Build")
        results = [self.decide({**TRAIN_RUN, "run_attempt": attempt}, jobs).retry for attempt in (1, 2, 3)]
        self.assertEqual(results, [True, True, False])

    def test_the_named_jobs_exist_in_the_workflows(self) -> None:
        root = Path(__file__).resolve().parents[2]
        train = (root / TRAIN).read_text(encoding="utf-8")
        build = (root / FIRST_ALPHA).read_text(encoding="utf-8")
        self.assertIn("\n    name: Rehearsal\n", train)
        for prefix in retry.RETRYABLE_JOB_PREFIXES[TRAIN][1:]:
            self.assertIn(f"\n    name: {prefix}", train)
        for name in retry.AGGREGATE_JOBS[TRAIN]:
            self.assertIn(f"\n    name: {name.removeprefix('Rehearsal / ')}\n", build)


class FakeApi:
    def __init__(self, run: dict, jobs: list[dict], total: int | None = None, head: str = RUN["head_sha"]) -> None:
        self.run, self.jobs, self.head = run, jobs, head
        self.total = len(jobs) if total is None else total
        self.posts: list[str] = []
        self.gets: list[str] = []

    def get(self, path: str):
        self.gets.append(path)
        if path.endswith("/annotations?per_page=50"):
            job_id = int(path.split("/check-runs/")[1].split("/")[0])
            return ANNOTATIONS.get(job_id, [])
        if "/git/matching-refs/heads/" in path:
            return [
                {"ref": "refs/heads/feature/example-two", "object": {"sha": "c" * 40}},
                {"ref": "refs/heads/feature/example", "object": {"sha": self.head}},
            ]
        if "/jobs?" in path:
            return {"total_count": self.total, "jobs": self.jobs}
        return self.run

    def post(self, path: str):
        self.posts.append(path)
        return {}


class CommandTests(unittest.TestCase):
    def run_main(self, api: FakeApi | Exception, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            if isinstance(api, Exception):
                with mock.patch.object(retry, "GitHubApi", side_effect=lambda: mock.Mock(get=mock.Mock(side_effect=api))):
                    code = retry.main(["--repository", REPOSITORY, "--run-id", "4001", *arguments])
            else:
                with mock.patch.object(retry, "GitHubApi", return_value=api):
                    code = retry.main(["--repository", REPOSITORY, "--run-id", "4001", *arguments])
        return code, out.getvalue(), err.getvalue()

    def capacity_run(self) -> FakeApi:
        return FakeApi(RUN, [job("Rust quality and tests", "success", job_id=3), unacquired()])

    def test_without_apply_it_reports_the_decision_and_changes_nothing(self) -> None:
        api = self.capacity_run()
        code, out, _ = self.run_main(api)
        report = json.loads(out)
        self.assertEqual((code, report["retry"], report["applied"]), (0, True, False))
        self.assertEqual(api.posts, [])

    def test_apply_re_runs_the_failed_jobs_of_exactly_this_run(self) -> None:
        api = self.capacity_run()
        code, out, _ = self.run_main(api, "--apply")
        self.assertEqual(code, 0)
        self.assertTrue(json.loads(out)["applied"])
        self.assertEqual(api.posts, [f"repos/{REPOSITORY}/actions/runs/4001/rerun-failed-jobs"])

    def test_apply_does_nothing_once_the_branch_has_a_newer_commit(self) -> None:
        api = FakeApi(RUN, [unacquired()], head=NEWER_SHA)
        code, out, _ = self.run_main(api, "--apply")
        self.assertEqual((code, json.loads(out)["retry"]), (0, False))
        self.assertEqual(api.posts, [])

    def test_the_branch_name_is_encoded_and_matched_exactly(self) -> None:
        api = mock.Mock(get=mock.Mock(return_value=[{"ref": "refs/heads/a/b#1", "object": {"sha": NEWER_SHA}}]))
        self.assertEqual(retry.branch_head(api, REPOSITORY, "a/b#1"), NEWER_SHA)
        api.get.assert_called_once_with(f"repos/{REPOSITORY}/git/matching-refs/heads/a/b%231")
        self.assertIsNone(retry.branch_head(api, REPOSITORY, "a/b"))

    def test_apply_does_nothing_when_a_real_failure_exists(self) -> None:
        api = FakeApi(RUN, [job("Rust quality and tests", "failure", job_id=3), unacquired()])
        code, out, _ = self.run_main(api, "--apply")
        self.assertEqual((code, json.loads(out)["retry"]), (0, False))
        self.assertEqual(api.posts, [])

    def test_apply_does_nothing_when_the_job_list_is_truncated(self) -> None:
        api = FakeApi(RUN, [unacquired()], total=250)
        code, out, _ = self.run_main(api, "--apply")
        self.assertEqual((code, json.loads(out)["retry"]), (0, False))
        self.assertEqual(api.posts, [])

    def test_malformed_input_is_refused_before_any_request(self) -> None:
        for repository, run_id in (
            ("no-slash", "4001"),
            ("owner/repo/extra", "4001"),
            ("owner/re po", "4001"),
            (REPOSITORY, "4001/../../x"),
            (REPOSITORY, "abc"),
            (REPOSITORY, ""),
            (REPOSITORY, "1" * 21),
        ):
            with self.subTest(repository=repository, run_id=run_id):
                with mock.patch.object(retry, "GitHubApi") as client:
                    with contextlib.redirect_stderr(io.StringIO()):
                        code = retry.main(["--repository", repository, "--run-id", run_id, "--apply"])
                self.assertEqual(code, 2)
                client.assert_not_called()

    def test_an_api_failure_fails_the_step_visibly(self) -> None:
        code, _, err = self.run_main(retry.RetryError("the GitHub API could not be reached"), "--apply")
        self.assertEqual(code, 1)
        self.assertIn("could not be reached", err)

    def test_the_summary_is_appended_to_a_regular_file_only(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "summary"
            target.write_text("earlier\n", encoding="utf-8")
            with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(target)}):
                retry.append_summary("note")
                retry.append_summary("again")
            self.assertEqual(target.read_text(encoding="utf-8"), "earlier\nnote\nagain\n")
            with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(Path(directory))}):
                retry.append_summary("never written to a directory")
            with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(Path(directory) / "absent")}):
                retry.append_summary("never creates a file")
            self.assertFalse((Path(directory) / "absent").exists())


class ClientTests(unittest.TestCase):
    def completed(self, code: int, out: bytes = b"", err: bytes = b"") -> subprocess.CompletedProcess[bytes]:
        return subprocess.CompletedProcess(["gh"], code, out, err)

    def test_requests_use_a_fixed_argument_vector_and_a_timeout(self) -> None:
        with mock.patch.object(retry.subprocess, "run", return_value=self.completed(0, b'{"ok": true}')) as run:
            self.assertEqual(retry.GitHubApi("gh").get("repos/o/r/actions/runs/1"), {"ok": True})
        argv = run.call_args.args[0]
        self.assertEqual(argv[:2], ["gh", "api"])
        self.assertEqual(argv[-1], "repos/o/r/actions/runs/1")
        self.assertIs(run.call_args.kwargs["capture_output"], True)
        self.assertEqual(run.call_args.kwargs["timeout"], retry.API_TIMEOUT_SECONDS)
        self.assertNotIn("shell", run.call_args.kwargs)

    def test_post_uses_the_post_method_and_tolerates_an_empty_answer(self) -> None:
        with mock.patch.object(retry.subprocess, "run", return_value=self.completed(0, b"")) as run:
            self.assertEqual(retry.GitHubApi("gh").post("repos/o/r/actions/runs/1/rerun-failed-jobs"), {})
        self.assertEqual(run.call_args.args[0][-3:-1], ["-X", "POST"])

    def test_failures_become_typed_errors(self) -> None:
        cases = (
            self.completed(1, b"", b"HTTP 403: forbidden\n"),
            self.completed(0, b"not json"),
            self.completed(0, b"x" * (retry.MAX_API_BYTES + 1)),
        )
        for completed in cases:
            with self.subTest(code=completed.returncode, size=len(completed.stdout)):
                with mock.patch.object(retry.subprocess, "run", return_value=completed):
                    with self.assertRaises(retry.RetryError):
                        retry.GitHubApi("gh").get("repos/o/r")
        for failure in (OSError("missing"), subprocess.TimeoutExpired("gh", 1)):
            with self.subTest(failure=type(failure).__name__):
                with mock.patch.object(retry.subprocess, "run", side_effect=failure):
                    with self.assertRaises(retry.RetryError):
                        retry.GitHubApi("gh").get("repos/o/r")


if __name__ == "__main__":
    unittest.main()
