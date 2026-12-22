#!/usr/bin/env python3
"""Whether a pull request lands in the release train's freeze.

A week has three phases. From the pipeline freeze (Wednesday 23:59 UTC) until the cut,
changes to the workflows, the release tooling, the packaging and the shell integration
are frozen. From the cut (Friday 14:41 UTC) until the train closes, every change is
frozen; the release freeze ends at the approval deadline (Monday 12:00 UTC) at the latest.
A train that is off, skipped, closed or that cut no release never freezes anything. The
release pull request itself and a pull request labelled `release-fix` always pass, and the
train report names every override.

The times are repository variables with defaults that match the train's schedule, and
`AUTOMEXIA_FREEZE_MODE` chooses `off`, `report` (the default: say it, never fail) or
`enforce` (fail). The check reads metadata only; it never runs the pull request's code.
"""

from __future__ import annotations

import argparse
import datetime
import os
import re
import urllib.parse
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import github_state_audit as audit
import release_train
import train_issue
import train_prepare
from release_train import TrainError, clean, code_span

PROTECTED_PREFIXES = (".github/", "tools/ci/", "tools/xtask/", "packaging/", "shell-integration/")
RELEASE_FIX = "release-fix"
MODES = ("off", "report", "enforce")
DEFAULT_MODE = "report"
# Weekday, hour and minute in UTC. The cut matches the Friday cron of the Release train
# workflow; a contract test keeps the two together.
DEFAULT_WINDOWS = {
    "AUTOMEXIA_FREEZE_PIPELINE_START": "wed 23:59",
    "AUTOMEXIA_FREEZE_CUT": "fri 14:41",
    "AUTOMEXIA_FREEZE_DEADLINE": "mon 12:00",
}
WEEKDAYS = ("mon", "tue", "wed", "thu", "fri", "sat", "sun")
TIME_OF_WEEK = re.compile(r"(mon|tue|wed|thu|fri|sat|sun) ([01][0-9]|2[0-3]):([0-5][0-9])")
FILE_PAGES = 30
PULL_PAGES = 5
MAX_EVENT_BYTES = 4 * 1024 * 1024


@dataclass(frozen=True)
class Windows:
    """Minutes since Monday 00:00 UTC."""

    pipeline_start: int
    cut: int
    deadline: int


@dataclass(frozen=True)
class TrainFacts:
    train_on: bool
    skipped: bool
    issue: str | None  # "open", "closed" or None
    release_pr: str | None  # "open", "merged", "closed" or None


def minutes(label: str, value: str) -> int:
    match = TIME_OF_WEEK.fullmatch(value.strip().lower())
    if match is None:
        raise TrainError(f"{label} must be a weekday and a UTC time such as 'fri 14:41'")
    return WEEKDAYS.index(match[1]) * 24 * 60 + int(match[2]) * 60 + int(match[3])


def windows(environ: Mapping[str, str]) -> Windows:
    values = {}
    for name, default in DEFAULT_WINDOWS.items():
        values[name] = minutes(name, environ.get(name, "").strip() or default)
    result = Windows(*(values[name] for name in DEFAULT_WINDOWS))
    if not result.deadline < result.pipeline_start < result.cut:
        raise TrainError("the freeze times must be in order: the deadline on Monday before the pipeline freeze "
                         "and the cut after it")
    return result


def mode(environ: Mapping[str, str]) -> str:
    value = environ.get("AUTOMEXIA_FREEZE_MODE", "").strip().lower()
    if not value:
        return DEFAULT_MODE
    # An unreadable mode must not silently switch a check off.
    return value if value in MODES else DEFAULT_MODE


def phase_of(now: datetime.datetime, table: Windows) -> tuple[str, str]:
    """The phase of the moment and the ISO week of the train it belongs to."""
    moment = now.astimezone(datetime.timezone.utc)
    offset = moment.weekday() * 24 * 60 + moment.hour * 60 + moment.minute
    if offset < table.deadline:
        previous = (moment - datetime.timedelta(days=7)).date()
        return "release", release_train.week_label(previous)
    week = release_train.week_label(moment.date())
    if offset >= table.cut:
        return "release", week
    if offset >= table.pipeline_start:
        return "pipeline", week
    return "open", week


def touches_protected(paths: list[str] | None) -> bool:
    """Whether a change reaches a protected directory; an unreadable list counts as yes."""
    return paths is None or any(path.startswith(PROTECTED_PREFIXES) for path in paths)


def current_state(now: datetime.datetime, table: Windows, facts: TrainFacts) -> tuple[str, str, str]:
    """The phase that applies, the train's week and why it is open when it is."""
    phase, week = phase_of(now, table)
    if phase == "open":
        return "open", week, "it is outside the freeze windows"
    if not facts.train_on:
        return "open", week, "the release train is not on"
    if facts.skipped:
        return "open", week, f"the owner skipped {week}"
    if facts.issue == "closed":
        return "open", week, f"the {week} train is closed"
    if phase == "release" and facts.release_pr not in ("open", "merged"):
        return "open", week, f"no release was cut for {week}"
    return phase, week, ""


def cut_time(week: str, table: Windows) -> datetime.datetime:
    """The moment of the cut of a train's ISO week."""
    match = release_train.WEEK_LABEL.fullmatch(week)
    if match is None:
        raise TrainError("the week must look like 2026-W52")
    monday = datetime.date.fromisocalendar(int(match["year"]), int(match["week"]), 1)
    return (datetime.datetime.combine(monday, datetime.time(), tzinfo=datetime.timezone.utc)
            + datetime.timedelta(minutes=table.cut))


def freeze(now: datetime.datetime, table: Windows, facts: TrainFacts, paths: list[str] | None,
           labels: list[str], train_pr: bool) -> dict[str, Any]:
    """Whether this pull request may merge now, and why."""
    phase, week, why_open = current_state(now, table, facts)
    result = {"phase": phase, "week": week, "allowed": True, "override": False, "reason": why_open}
    if phase == "open":
        return result
    if train_pr:
        result["reason"] = "this is the release pull request"
        return result
    if phase == "pipeline" and not touches_protected(paths):
        result["reason"] = "the pipeline freeze covers only the workflows, release tooling, packaging and shell integration"
        return result
    if RELEASE_FIX in labels:
        result.update(override=True, reason=f"the {RELEASE_FIX} label overrides the {phase} freeze")
        return result
    if phase == "pipeline":
        detail = ("the change list could not be read completely" if paths is None
                  else "it changes a frozen path")
        result.update(allowed=False, reason=f"{detail} during the pipeline freeze of {week}")
    else:
        result.update(allowed=False, reason=f"every change is frozen until the {week} train closes")
    return result


# ---------------------------------------------------------------------------------------
# Reading GitHub
# ---------------------------------------------------------------------------------------


class Github(train_prepare.Client):
    """Read-only access to what the freeze check needs."""

    def __init__(self, api_url: str, token: str, repository: str, opener: Any = None) -> None:
        super().__init__(api_url, token, repository, opener)
        base = re.escape(f"/repos/{repository}")
        self._allowed = {
            "GET": re.compile(
                base + r"/(?:pulls\?[A-Za-z0-9=&:%._/-]+"
                r"|pulls/[0-9]+/files\?[A-Za-z0-9=&._-]+"
                r"|issues\?[A-Za-z0-9=&:%._,/+-]+)"
            )
        }


def changed_paths(client: train_prepare.Client, number: int) -> list[str] | None:
    """Every changed path, both names of a rename; None when the list is longer than GitHub gives."""
    paths: list[str] = []
    for page in range(1, FILE_PAGES + 1):
        body = train_issue.get(client, f"pulls/{number}/files?per_page=100&page={page}", "listing the changed files")
        if not isinstance(body, list):
            raise TrainError("GitHub returned the changed files in an unexpected shape")
        for item in body:
            if not isinstance(item, dict) or not isinstance(item.get("filename"), str):
                raise TrainError("GitHub returned a changed file without a name")
            paths.append(item["filename"])
            previous = item.get("previous_filename")
            if isinstance(previous, str):
                paths.append(previous)
        if len(body) < 100:
            return paths
    return None


def release_pr_state(client: train_prepare.Client, default_branch: str, week: str) -> str | None:
    """The release pull request cut in this week: open, merged, closed unmerged, or none.

    The list is newest first, so reading stops at the first pull request from an earlier
    week. A list that is still inside the week after every page is an error, never "none".
    """
    states = set()
    for page in range(1, PULL_PAGES + 1):
        query = urllib.parse.urlencode({"state": "all", "base": default_branch, "sort": "created", "direction": "desc",
                                        "per_page": 100, "page": page})
        found = train_issue.get(client, f"pulls?{query}", "listing the pull requests")
        if not isinstance(found, list):
            raise TrainError("GitHub returned the pull request list in an unexpected shape")
        older = False
        for item in found:
            head = item.get("head") if isinstance(item, dict) else None
            ref = head.get("ref") if isinstance(head, dict) else None
            repo = (head.get("repo") or {}).get("full_name") if isinstance(head, dict) else None
            created = item.get("created_at") if isinstance(item, dict) else None
            opened = release_train.week_label(release_train.parse_time(created, "created_at").date())
            older = older or opened < week
            if opened == week and isinstance(ref, str) and ref.startswith(release_train.TRAIN_BRANCH_PREFIX) \
                    and repo == client.repository:
                states.add("open" if item.get("state") == "open" else "merged" if item.get("merged_at") else "closed")
        if older or len(found) < 100:
            return next((state for state in ("open", "merged", "closed") if state in states), None)
    raise TrainError("more pull requests were opened this week than the freeze check reads")


def issue_state(client: train_prepare.Client, week: str) -> str | None:
    """The state of this week's train issue, or None when there is none."""
    title = train_issue.ISSUE_TITLE.format(week=week)
    query = urllib.parse.urlencode({"state": "all", "labels": release_train.TRAIN_LABEL})
    states = [item.get("state") for item in train_issue.pages(client, f"issues?{query}", "the train issues")
              if isinstance(item, dict) and item.get("title") == title and "pull_request" not in item]
    return "open" if "open" in states else "closed" if "closed" in states else None


def facts(client: train_prepare.Client, environ: Mapping[str, str], default_branch: str,
          week: str) -> TrainFacts:
    mark = release_train.parse_skip_mark(environ.get(release_train.SKIP_VARIABLE))
    return TrainFacts(
        train_on=environ.get("AUTOMEXIA_RELEASE_TRAIN", "") == "on",
        # An unreadable skip mark does not lift the freeze.
        skipped=mark.kind == "all" or (mark.kind == "weeks" and week in mark.weeks),
        issue=issue_state(client, week),
        release_pr=release_pr_state(client, default_branch, week),
    )


def merged_overrides(client: train_prepare.Client, since: datetime.datetime) -> list[int]:
    """The release-fix pull requests merged since a moment, which used the override."""
    query = urllib.parse.urlencode({"state": "all", "labels": RELEASE_FIX, "since": since.strftime(release_train.TIME_FORMAT)})
    numbers = []
    for item in train_issue.pages(client, f"issues?{query}", "the release-fix pull requests"):
        pull = item.get("pull_request") if isinstance(item, dict) else None
        merged = pull.get("merged_at") if isinstance(pull, dict) else None
        if isinstance(merged, str) and isinstance(item.get("number"), int) \
                and release_train.parse_time(merged, "merged_at") >= since:
            numbers.append(item["number"])
    return sorted(numbers)


def read_event(path: Path) -> dict[str, Any]:
    """The number, labels, head and base of the pull request from the event GitHub wrote."""
    event = release_train.read_json(path, MAX_EVENT_BYTES, "the event")
    pull = event.get("pull_request") if isinstance(event, dict) else None
    head = pull.get("head") if isinstance(pull, dict) else None
    base = pull.get("base") if isinstance(pull, dict) else None
    number = pull.get("number") if isinstance(pull, dict) else None
    repository = event.get("repository") if isinstance(event, dict) else None
    labels = pull.get("labels") if isinstance(pull, dict) else None
    if not (isinstance(number, int) and isinstance(head, dict) and isinstance(base, dict)
            and isinstance(head.get("ref"), str) and isinstance(labels, list) and isinstance(repository, dict)):
        raise TrainError("the event is not a pull request event")
    return {
        "number": number,
        "head_ref": head["ref"],
        "head_repository": (head.get("repo") or {}).get("full_name"),
        "base_ref": base.get("ref"),
        "default_branch": repository.get("default_branch"),
        "labels": [label.get("name") for label in labels if isinstance(label, dict)],
    }


def is_release_pull_request(event: Mapping[str, Any], repository: str) -> bool:
    return (event["head_ref"].startswith(release_train.TRAIN_BRANCH_PREFIX)
            and event["head_repository"] == repository)


def evaluate(client: train_prepare.Client, environ: Mapping[str, str], event: Mapping[str, Any],
             now: datetime.datetime) -> dict[str, Any]:
    table = windows(environ)
    phase, week = phase_of(now, table)
    release_pr = is_release_pull_request(event, client.repository)
    if phase == "open" or release_pr:
        # Nothing to read: the windows alone decide, and the release pull request passes anyway.
        state = TrainFacts(True, False, None, "open")
        return freeze(now, table, state, [], event["labels"], release_pr)
    default_branch = event["default_branch"]
    if event["base_ref"] != default_branch:
        return {"phase": "open", "week": week, "allowed": True, "override": False,
                "reason": "only changes to the default branch are frozen"}
    state = facts(client, environ, default_branch, week)
    paths = changed_paths(client, event["number"]) if phase == "pipeline" else []
    return freeze(now, table, state, paths, event["labels"], release_pr)


def message(result: Mapping[str, Any], enforced: bool) -> str:
    if result["allowed"]:
        verb = "Override used" if result["override"] else "Not frozen"
        return f"{verb}: {result['reason']}."
    ending = "This check fails." if enforced else "This check only reports."
    return f"Frozen: {result['reason']}. Add the {RELEASE_FIX} label if this is a release fix. {ending}"


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--event", type=Path, required=True, help="the pull request event file")
    parser.add_argument("--now", required=True, help="the current UTC time, such as 2026-12-25T14:41:00Z")
    parser.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY)")
    parser.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
    return parser


def run(argv: list[str] | None, environ: Mapping[str, str],
        client_factory: Callable[..., Github]) -> tuple[int, str, str]:
    """The exit status, the line for the log and the annotation level."""
    args = build_parser().parse_args(argv)
    chosen = mode(environ)
    if chosen == "off":
        return 0, "The freeze check is off.", "notice"
    try:
        api_url = args.api_url or environ.get("GITHUB_API_URL") or audit.DEFAULT_API_URL
        repository = audit.resolve_repository(args.repo, environ)
        token = environ.get("GH_TOKEN", "").strip()
        if not token:
            raise TrainError("GH_TOKEN must hold a token")
        now = release_train.parse_time(args.now, "--now")
        result = evaluate(client_factory(api_url, token, repository), environ, read_event(args.event), now)
    except (audit.AuditError, TrainError, OSError) as error:
        detail = f"the freeze could not be checked: {code_span(clean(error, 250))}"
        # Reporting never blocks a pull request; enforcing fails closed.
        return (0, detail, "warning") if chosen == "report" else (2, detail, "error")
    enforced = chosen == "enforce"
    text = message(result, enforced)
    if result["allowed"]:
        return 0, text, "notice"
    return (1, text, "error") if enforced else (0, text, "warning")


def main(argv: list[str] | None = None, environ: Mapping[str, str] | None = None,
         client_factory: Callable[..., Github] = Github) -> int:
    changelog.use_utf8_output()
    env = os.environ if environ is None else environ
    code, text, level = run(argv, env, client_factory)
    # One line: an annotation ends at the first newline, and nothing here holds one.
    line = " ".join(text.split()).replace("%", "%25")
    print(f"::{level} title=Release freeze::{line}")
    summary = env.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(f"**Release freeze**: {text}\n")
    return code


if __name__ == "__main__":
    raise SystemExit(main())
