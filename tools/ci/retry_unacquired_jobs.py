#!/usr/bin/env python3
"""Re-run a CI run whose only failures are jobs that never received a runner.

GitHub-hosted macOS (arm64) capacity is sometimes exhausted. A job that waits
about fifteen minutes without a runner is ended as `cancelled` with no steps and
the annotation "The job was not acquired by Runner of type hosted even after
multiple attempts". Nothing in the repository was tested, so the failure says
nothing about the change and the right response is to ask for a runner again.

This helper decides that conservatively and, only when asked, re-runs the failed
jobs of the run. It re-runs only when all of these hold:

* the workflow is on the reviewed allow-list and the run came from this
  repository (a fork run is never re-run automatically);
* the run has finished as `failure` or `cancelled` and has attempts left;
* a `CI` run is still for the commit its branch points at. Those runs share one
  concurrency group per pull request, so re-running an older commit's run would
  cancel the run for the newer commit;
* every job that did not succeed or skip never ran a step, never received a
  runner, and carries the capacity annotation. A job that ran any step, failed an
  assertion, was cancelled by a newer push or was cancelled by a person is a real
  outcome and is never retried.

One real failure anywhere in the run therefore prevents the re-run, so a flaky or
broken test is never hidden by a retry. The attempt budget bounds the cost.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import stat
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable
from urllib.parse import quote

# Total attempts of one run, including the first. Two automatic re-runs at most.
MAX_ATTEMPTS = 3
CI_WORKFLOW = ".github/workflows/ci.yml"
FIRST_ALPHA_WORKFLOW = ".github/workflows/first-alpha.yml"
# The reviewed allow-list, with each workflow's attempt budget. The first-alpha build
# runs six macOS jobs over several hours, so one attempt loses its runner far more
# often than a compile check does; it gets a larger budget. It builds and signs a
# bundle and never publishes, so a re-run repeats work the owner could repeat by hand.
# The release train's Saturday rehearsal is that same build, called from the train, followed
# by the upgrade check, which only reads. Only those jobs are retried there: the train's
# other jobs write to the repository on their own schedule, which covers them.
# Release publication and every other workflow stay off the list.
RELEASE_TRAIN_WORKFLOW = ".github/workflows/release-train.yml"
ATTEMPT_BUDGETS = {CI_WORKFLOW: MAX_ATTEMPTS, FIRST_ALPHA_WORKFLOW: 5, RELEASE_TRAIN_WORKFLOW: MAX_ATTEMPTS}
ALLOWED_WORKFLOW_PATHS = tuple(ATTEMPT_BUDGETS)
# Workflows whose runs stand for a branch head. The release build and train work for
# hours on a commit of the default branch, which moves on meanwhile, so they are not here.
HEAD_BOUND_WORKFLOWS = frozenset({CI_WORKFLOW})
# Jobs that only report on other jobs. When every real job passes or never got a runner,
# one of these fails only because a job it waits for did not pass, so it is not a real
# outcome of its own: a re-run recomputes it, and if it fails again that is a real failure
# that the attempt budget then stops. These jobs are re-run only together with a job that
# never received a runner, never on their own.
AGGREGATE_JOBS = {
    FIRST_ALPHA_WORKFLOW: frozenset({
        "Require every first-alpha platform and quality gate",
        "Record rehearsal evidence",
    }),
    RELEASE_TRAIN_WORKFLOW: frozenset({
        "Rehearsal / Require every first-alpha platform and quality gate",
        "Rehearsal / Record rehearsal evidence",
    }),
}
# Where only some jobs of a workflow may be retried: the beginnings of their names.
RETRYABLE_JOB_PREFIXES = {
    RELEASE_TRAIN_WORKFLOW: ("Rehearsal / ", "Upgrade check"),
}
# Substrings of a failure annotation that mean the job never received a runner.
# Every entry is reviewed: a message about a job that did run must never be added.
UNACQUIRED_SIGNATURES = (
    "The job was not acquired by Runner of type hosted even after multiple attempts",
)
RUN_CONCLUSIONS = {"failure", "cancelled"}
PASSING_CONCLUSIONS = {"success", "skipped", "neutral"}
JOB_PAGE_SIZE = 100
ANNOTATION_PAGE_SIZE = 50
MAX_API_BYTES = 4 * 1024 * 1024
API_TIMEOUT_SECONDS = 60
REPOSITORY = re.compile(r"[A-Za-z0-9_.-]{1,100}/[A-Za-z0-9_.-]{1,100}\Z")
RUN_ID = re.compile(r"[0-9]{1,20}\Z")


class RetryError(RuntimeError):
    """GitHub could not be queried or the request was malformed."""


@dataclass(frozen=True)
class Decision:
    retry: bool
    reason: str
    jobs: list[str] = field(default_factory=list)


class GitHubApi:
    """Minimal REST client over the preinstalled `gh` CLI, which owns the token."""

    def __init__(self, executable: str = "gh") -> None:
        self.executable = executable

    def call(self, arguments: list[str]) -> Any:
        argv = [self.executable, "api", "-H", "X-GitHub-Api-Version: 2022-11-28", *arguments]
        try:
            completed = subprocess.run(
                argv,
                capture_output=True,
                timeout=API_TIMEOUT_SECONDS,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            raise RetryError("the GitHub API could not be reached") from error
        if completed.returncode != 0:
            detail = completed.stderr.decode("utf-8", "replace").strip().splitlines()[:3]
            raise RetryError("the GitHub API refused the request: " + " | ".join(detail))
        if len(completed.stdout) > MAX_API_BYTES:
            raise RetryError("the GitHub API answer exceeded its byte limit")
        text = completed.stdout.decode("utf-8", "replace").strip()
        if not text:
            return {}
        try:
            return json.loads(text)
        except ValueError as error:
            raise RetryError("the GitHub API answer was not JSON") from error

    def get(self, path: str) -> Any:
        return self.call([path])

    def post(self, path: str) -> Any:
        return self.call(["-X", "POST", path])


def never_acquired(job: dict[str, Any], annotations: list[dict[str, Any]]) -> bool:
    """True only for a job proven to have ended before any runner took it."""
    if job.get("status") != "completed" or job.get("conclusion") not in {"cancelled", "failure"}:
        return False
    if job.get("steps") or job.get("runner_id") or job.get("runner_name"):
        return False
    return any(
        annotation.get("annotation_level") == "failure"
        and any(signature in str(annotation.get("message", "")) for signature in UNACQUIRED_SIGNATURES)
        for annotation in annotations
    )


def decide(
    run: dict[str, Any],
    jobs: list[dict[str, Any]],
    jobs_complete: bool,
    annotations_for: Callable[[dict[str, Any]], list[dict[str, Any]]],
    repository: str,
    head_of: Callable[[str], str | None],
    max_attempts: int | None = None,
    allowed_paths: tuple[str, ...] = ALLOWED_WORKFLOW_PATHS,
) -> Decision:
    """Pure policy: whether re-running this run is justified, and why."""
    if run.get("path") not in allowed_paths:
        return Decision(False, "the workflow is not on the automatic re-run allow-list")
    head = run.get("head_repository") or {}
    if head.get("full_name") != repository:
        return Decision(False, "the run did not come from this repository")
    if run.get("status") != "completed":
        return Decision(False, "the run is still in progress or already being re-run")
    if run.get("conclusion") not in RUN_CONCLUSIONS:
        return Decision(False, f"the run concluded {run.get('conclusion')!r}, nothing to retry")
    attempt = run.get("run_attempt")
    if not isinstance(attempt, int) or attempt < 1:
        return Decision(False, "the run attempt number is unreadable")
    budget = max_attempts if max_attempts is not None else ATTEMPT_BUDGETS.get(run.get("path"), MAX_ATTEMPTS)
    if attempt >= budget:
        return Decision(False, f"attempt {attempt} of {budget} used the whole attempt budget")
    if not jobs_complete:
        return Decision(False, "the job list was truncated, so a real failure could be missed")
    failing = [job for job in jobs if job.get("conclusion") not in PASSING_CONCLUSIONS]
    if not failing:
        return Decision(False, "no job failed in the latest attempt")
    lost = [job for job in failing if never_acquired(job, annotations_for(job))]
    aggregates = AGGREGATE_JOBS.get(run.get("path"), frozenset())
    explained = [
        job for job in failing
        if job not in lost and lost and job.get("name") in aggregates and job.get("conclusion") == "failure"
    ]
    real = [job for job in failing if job not in lost and job not in explained]
    if real:
        names = ", ".join(sorted(str(job.get("name", "?")) for job in real))
        return Decision(False, f"a job that did run did not pass ({names}); a real outcome is never retried")
    prefixes = RETRYABLE_JOB_PREFIXES.get(run.get("path"))
    outside = [job for job in lost if prefixes and not str(job.get("name", "")).startswith(prefixes)]
    if outside:
        names = ", ".join(sorted(str(job.get("name", "?")) for job in outside))
        return Decision(False, f"a job that is not retried automatically never received a runner ({names})")
    if run.get("path") in HEAD_BOUND_WORKFLOWS:
        branch, sha = run.get("head_branch"), run.get("head_sha")
        if not isinstance(branch, str) or not branch or not isinstance(sha, str) or not sha:
            return Decision(False, "the run's branch or commit is unreadable")
        if head_of(branch) != sha:
            return Decision(False, "the run's branch has moved on or is gone, and re-running it could cancel a newer run")
    names = sorted(str(job.get("name", "?")) for job in lost)
    return Decision(True, f"every failed job never received a runner (attempt {attempt} of {budget})", names)


def branch_head(api: GitHubApi, repository: str, branch: str) -> str | None:
    """The commit `branch` points at now, or None when there is no such branch."""
    refs = api.get(f"repos/{repository}/git/matching-refs/heads/{quote(branch)}")
    for ref in refs if isinstance(refs, list) else []:
        # The listing matches by prefix, so take only the exact name.
        if isinstance(ref, dict) and ref.get("ref") == f"refs/heads/{branch}":
            return (ref.get("object") or {}).get("sha")
    return None


def inspect(api: GitHubApi, repository: str, run_id: str) -> tuple[dict[str, Any], Decision]:
    run = api.get(f"repos/{repository}/actions/runs/{run_id}")
    listing = api.get(f"repos/{repository}/actions/runs/{run_id}/jobs?filter=latest&per_page={JOB_PAGE_SIZE}")
    jobs = listing.get("jobs", []) if isinstance(listing, dict) else []
    total = listing.get("total_count") if isinstance(listing, dict) else None
    complete = isinstance(total, int) and total == len(jobs)

    def annotations_for(job: dict[str, Any]) -> list[dict[str, Any]]:
        job_id = job.get("id")
        if not isinstance(job_id, int):
            return []
        result = api.get(f"repos/{repository}/check-runs/{job_id}/annotations?per_page={ANNOTATION_PAGE_SIZE}")
        return result if isinstance(result, list) else []

    def head_of(branch: str) -> str | None:
        return branch_head(api, repository, branch)

    return run, decide(run, jobs, complete, annotations_for, repository, head_of)


def append_summary(text: str) -> None:
    """Add a short note to the job summary when the runner provides one."""
    target = os.environ.get("GITHUB_STEP_SUMMARY")
    if not target:
        return
    path = Path(target)
    try:
        if stat.S_ISREG(path.lstat().st_mode):
            with path.open("a", encoding="utf-8", newline="\n") as stream:
                stream.write(text + "\n")
    except OSError:
        pass


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--repository", required=True, help="owner/name of the repository that owns the run")
    parser.add_argument("--run-id", required=True, help="numeric workflow run id to inspect")
    parser.add_argument(
        "--apply",
        action="store_true",
        help="re-run the failed jobs when the decision says to; without it only the decision is reported",
    )
    args = parser.parse_args(argv)
    if not REPOSITORY.fullmatch(args.repository) or not RUN_ID.fullmatch(args.run_id):
        print("Runner capacity retry failed: malformed repository or run id", file=sys.stderr)
        return 2
    api = GitHubApi()
    try:
        run, decision = inspect(api, args.repository, args.run_id)
        report = {
            "run_id": args.run_id,
            "attempt": run.get("run_attempt"),
            "retry": decision.retry,
            "reason": decision.reason,
            "jobs": decision.jobs,
            "applied": False,
        }
        if decision.retry and args.apply:
            api.post(f"repos/{args.repository}/actions/runs/{args.run_id}/rerun-failed-jobs")
            report["applied"] = True
    except RetryError as error:
        print(f"Runner capacity retry failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps(report, sort_keys=True))
    if report["applied"]:
        append_summary(
            f"Re-ran run {args.run_id} after attempt {report['attempt']}: "
            + ", ".join(decision.jobs)
            + " never received a runner."
        )
    else:
        append_summary(f"Run {args.run_id} was not re-run: {decision.reason}.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
