#!/usr/bin/env python3
"""Decide the Saturday rehearsal of the weekly release pull request and record its result.

`decide` reads the open release pull request (a pull request of this repository whose
branch is `train/<version>`) and answers whether the candidate is ready to be rehearsed:
exactly one such pull request exists, it is not behind the default branch, and its head
commit has a passing `Train pull request gate` check. It reads only and prints JSON with a
decision, every reason, the version and the exact head commit, so the rehearsal builds what
was judged.

`record` writes the outcome into one marked comment on the train issue of the ISO week,
creating the issue when it does not exist and updating the same comment in place on every
later run, so a week's issue shows one current account of the rehearsal and never a pile of
comments. A rehearsal that was skipped says why. Every value that came from GitHub is
cleaned and bounded, and the Markdown shows it only inside code spans.
"""

from __future__ import annotations

import argparse
import datetime
import os
import re
import sys
import urllib.parse
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import github_state_audit as audit
import release_train
import rehearsal_evidence
import train_issue
from release_identity import split_version
from release_train import TrainError, clean, code_span

SCHEMA = 1
BRANCH_PREFIX = release_train.TRAIN_BRANCH_PREFIX
GATE_CHECK = train_issue.GATE_CHECK
MARKER = "<!-- automexia-train:rehearsal -->"
MAX_COMMENT_CHARS = 20000
RESULTS = ("success", "failure", "cancelled", "skipped")
SHA = release_train.SHA_SHAPE


class Github(train_issue.Github):
    """The train's client narrowed to what the rehearsal needs: it cannot edit an issue or a label."""

    def __init__(self, api_url: str, token: str, repository: str, opener: Any = None) -> None:
        super().__init__(api_url, token, repository, opener)
        base = re.escape(f"/repos/{repository}")
        self._allowed["PATCH"] = re.compile(base + r"/issues/comments/[0-9]+")
        self._allowed["POST"] = re.compile(base + r"/(?:issues|issues/[0-9]+/comments)")


# ---------------------------------------------------------------------------------------
# Deciding
# ---------------------------------------------------------------------------------------


def decide(client: Github, default_branch: str, version: str | None = None) -> dict[str, Any]:
    """Whether the release pull request is ready to rehearse, with every reason it is not."""
    if version is not None:
        split_version(version)
    candidates, cut_short = train_issue.release_pull_requests(client, default_branch)
    if version is not None:
        candidates = [item for item in candidates if item["ref"] == BRANCH_PREFIX + version]
    reasons: list[str] = []
    if cut_short and not candidates:
        reasons.append("the list of open pull requests may be cut short, so no release pull request could be ruled out")
    if not candidates and not reasons:
        reasons.append("no release pull request is open" + (f" for {version}" if version else ""))
    if len(candidates) > 1:
        reasons.append("more than one release pull request is open: " + ", ".join(f"#{item['number']}" for item in candidates))
    result: dict[str, Any] = {"schema": SCHEMA, "kind": "rehearsal-decision", "decision": "skip", "version": None,
                              "head": None, "pull_request": None, "reasons": reasons}
    if len(candidates) != 1:
        return finish(result)
    number, ref, head_sha = candidates[0]["number"], candidates[0]["ref"], candidates[0]["head"]
    candidate_version = ref[len(BRANCH_PREFIX):]
    try:
        split_version(candidate_version)
    except ValueError:
        result["reasons"].append(f"the branch {code_span(ref)} does not name a release version")
        return finish(result)
    if not isinstance(head_sha, str) or SHA.fullmatch(head_sha) is None:
        result["reasons"].append("GitHub did not report the head commit of the release pull request")
        return finish(result)
    result.update({"version": candidate_version, "head": head_sha, "pull_request": number})

    comparison = train_issue.get(client, f"compare/{urllib.parse.quote(default_branch, safe='')}...{head_sha}",
                                 "comparing the release branch with the default branch")
    behind = comparison.get("behind_by") if isinstance(comparison, dict) else None
    if not isinstance(behind, int) or isinstance(behind, bool) or behind < 0:
        result["reasons"].append("GitHub did not say whether the release branch is behind the default branch")
    elif behind:
        result["reasons"].append(f"the release branch is {behind} commit{'s' if behind != 1 else ''} behind the default branch")

    gate = train_issue.check_result(client, head_sha, GATE_CHECK)["state"]
    if gate == "unlisted":
        result["reasons"].append("GitHub did not list the checks of the release branch")
    elif gate == "missing":
        result["reasons"].append(f"the {code_span(GATE_CHECK)} check has not run on the release branch")
    elif gate == "pending":
        result["reasons"].append(f"the {code_span(GATE_CHECK)} check has not finished")
    elif gate != "success":
        result["reasons"].append(f"the {code_span(GATE_CHECK)} check did not pass")
    return finish(result)


def finish(result: dict[str, Any]) -> dict[str, Any]:
    result["decision"] = "skip" if result["reasons"] else "rehearse"
    if result["decision"] == "rehearse":
        pull = f"#{result['pull_request']}"
        result["summary"] = (f"**Rehearse {result['version']}**: release pull request {pull} at "
                             f"{code_span(result['head'][:12])} is current and passed the gate.\n")
    else:
        result["summary"] = "**No rehearsal**: " + "; ".join(result["reasons"]) + ".\n"
    return result


# ---------------------------------------------------------------------------------------
# Recording
# ---------------------------------------------------------------------------------------


MAX_REASONS = 20


def validate_decision(decision: Mapping[str, Any]) -> None:
    """The decision as `decide` writes it; anything else never reaches the issue."""
    verdict = decision.get("decision")
    reasons = decision.get("reasons")
    if verdict not in ("rehearse", "skip") or not isinstance(reasons, list) or len(reasons) > MAX_REASONS \
            or not all(isinstance(reason, str) for reason in reasons):
        raise TrainError("the decision file is not a valid rehearsal decision")
    if verdict == "skip":
        if not reasons:
            raise TrainError("a skipped rehearsal must give its reasons")
        return
    version, head, pull = decision.get("version"), decision.get("head"), decision.get("pull_request")
    try:
        if not isinstance(version, str):
            raise ValueError
        split_version(version)
    except ValueError:
        raise TrainError("the decision names no valid release version") from None
    if not isinstance(head, str) or SHA.fullmatch(head) is None or not isinstance(pull, int) or isinstance(pull, bool):
        raise TrainError("the decision names no valid commit and pull request")
    if reasons:
        raise TrainError("a rehearsal that is going ahead has no reasons against it")


def render_comment(decision: Mapping[str, Any], result: str, run_url: str | None, evidence: Mapping[str, Any] | None,
                   moment: datetime.datetime) -> str:
    stamp = moment.astimezone(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    lines = [MARKER, "## Saturday rehearsal", ""]
    version = decision.get("version")
    if decision.get("decision") != "rehearse":
        lines += ["**Not rehearsed.**", ""]
        lines += [f"- {clean(reason)}" for reason in decision.get("reasons", [])]
        lines += ["", f"Decided at {stamp}."]
        return fit("\n".join(lines) + "\n")
    outcome = {"success": "passed", "failure": "failed", "cancelled": "was cancelled", "skipped": "did not start"}[result]
    pull = decision.get("pull_request")
    lines += [f"**The rehearsal of {code_span(version)} {outcome}.**", ""]
    lines += ["| What | Value |", "|---|---|",
              f"| Release pull request | #{pull} |",
              f"| Candidate commit | {code_span(str(decision.get('head'))[:12])} |"]
    if evidence is not None:
        lines.append(f"| Tree | {code_span(str(evidence.get('tree'))[:12])} |")
        run = evidence.get("run") or {}
        lines.append(f"| Run attempt | {int(run.get('attempt', 1))} |")
    if run_url:
        lines.append(f"| Run | [{'the rehearsal run'}]({run_url}) |")
    lines.append(f"| Recorded | {stamp} |")
    if evidence is None:
        lines += ["", "No evidence record was produced: the run stopped before its evidence job."]
    else:
        lines += ["", "### Evidence", "", "| Gate | Result |", "|---|---|"]
        for name in sorted(rehearsal_evidence.REQUIRED_NEEDS):
            lines.append(f"| {code_span(name)} | {evidence['needs'][name]} |")
        bundle = evidence.get("bundle")
        if isinstance(bundle, dict):
            megabytes = bundle["total_bytes"] / (1024 * 1024)
            lines += ["", f"The bundle holds {len(bundle['packages'])} packages and {len(bundle['sboms'])} SBOMs "
                          f"({megabytes:.1f} MiB). It is a rehearsal: it carries a throwaway key and can never be published."]
        else:
            lines += ["", "No bundle: a failed rehearsal records what failed, never a partial bundle."]
    return fit("\n".join(lines) + "\n")


def fit(text: str) -> str:
    if len(text) > MAX_COMMENT_CHARS:
        raise TrainError("the rehearsal comment would exceed its size limit")
    return text


def record(client: Github, decision: Mapping[str, Any], result: str, run_url: str | None,
           evidence: Mapping[str, Any] | None, moment: datetime.datetime) -> dict[str, Any]:
    """Put the rehearsal's outcome in the one marked comment of this week's train issue."""
    validate_decision(decision)
    if result not in RESULTS:
        raise TrainError("the rehearsal result must be success, failure, cancelled or skipped")
    week = release_train.week_label(moment.astimezone(datetime.timezone.utc).date())
    actions: list[str] = []
    number, created = train_issue.ensure_issue(client, week)
    if created:
        actions.append("created the train issue")
    action = train_issue.upsert_comment(client, number, MARKER,
                                        render_comment(decision, result, run_url, evidence, moment), "rehearsal")
    if action:
        actions.append(action)
    said = ", ".join(actions) if actions else "already up to date, nothing changed"
    return {"schema": SCHEMA, "kind": "rehearsal-record", "issue": number,
            "title": train_issue.ISSUE_TITLE.format(week=week), "actions": actions,
            "summary": f"**Train issue #{number} ({week})**: {said}.\n"}


# ---------------------------------------------------------------------------------------
# Command line
# ---------------------------------------------------------------------------------------


def read_evidence(path: Path | None) -> dict[str, Any] | None:
    """The evidence record when there is a valid one; a missing file is the honest `None`."""
    if path is None or not path.is_file():
        return None
    record_ = release_train.read_json(path, rehearsal_evidence.MAX_INPUT_BYTES, "the rehearsal evidence")
    try:
        rehearsal_evidence.validate_evidence(record_)
    except ValueError as error:
        raise TrainError(f"the rehearsal evidence is not valid: {clean(error, 150)}") from None
    return record_


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, text in (("decide", "decide whether the release pull request is ready to rehearse"),
                       ("record", "write the rehearsal's outcome on the train issue")):
        command = commands.add_parser(name, help=text)
        command.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY)")
        command.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
        command.add_argument("--out", type=Path, help="also write the JSON result here")
        command.add_argument("--text", action="store_true", help="print the Markdown summary, not JSON")
    commands.choices["decide"].add_argument("--default-branch", required=True)
    commands.choices["decide"].add_argument("--version", help="rehearse this version's pull request only")
    record_command = commands.choices["record"]
    record_command.add_argument("--now", required=True, help="the current UTC time, such as 2026-12-26T05:43:00Z")
    record_command.add_argument("--decision", type=Path, required=True, help="the JSON that decide printed")
    record_command.add_argument("--result", choices=RESULTS, required=True, help="the rehearsal job's result")
    record_command.add_argument("--run-url", help="link to the run that holds the rehearsal")
    record_command.add_argument("--evidence", type=Path, help="the rehearsal evidence record, when the run wrote one")
    return parser


def run(argv: list[str] | None, environ: Mapping[str, str],
        client_factory: Callable[..., Github] = Github) -> int:
    args = build_parser().parse_args(argv)
    api_url = args.api_url or environ.get("GITHUB_API_URL") or audit.DEFAULT_API_URL
    repository = audit.resolve_repository(args.repo, environ)
    token = environ.get("GH_TOKEN", "").strip()
    if not token:
        raise TrainError("GH_TOKEN must hold a token")
    client = client_factory(api_url, token, repository)
    if args.command == "decide":
        result = decide(client, args.default_branch, args.version)
    else:
        decision = release_train.read_json(args.decision, release_train.MAX_STATE_BYTES, "the decision")
        if not isinstance(decision, dict) or decision.get("kind") != "rehearsal-decision":
            raise TrainError("the decision file is not a rehearsal decision")
        if args.run_url and re.fullmatch(r"https://[A-Za-z0-9./_-]{1,200}", args.run_url) is None:
            raise TrainError("the run link must be a plain https address")
        result = record(client, decision, args.result, args.run_url, read_evidence(args.evidence),
                        release_train.parse_time(args.now, "--now"))
    release_train.emit(result, args.out, args.text)
    return 0


def main(argv: list[str] | None = None, environ: Mapping[str, str] | None = None,
         client_factory: Callable[..., Github] = Github) -> int:
    changelog.use_utf8_output()
    try:
        return run(argv, os.environ if environ is None else environ, client_factory)
    except (TrainError, audit.AuditError) as error:
        print(f"train_rehearsal: error: {error}", file=sys.stderr)
        return 2
    except OSError as error:
        print(f"train_rehearsal: error: could not read or write a file: {clean(error.strerror or error, 120)}",
              file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
