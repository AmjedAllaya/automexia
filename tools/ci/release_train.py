#!/usr/bin/env python3
"""Decide the weekly release train from repository facts.

Every train decision lives here, in pure functions of a recorded state, so a
workflow only calls this tool and no rule hides in YAML.

  collect       read the repository's facts through the GitHub REST API (read only)
                and write them to a state file;
  plan          decide from a state file: prepare a release or skip the week, with
                every reason that applies, not only the first;
  next-version  the version the train would release, from the state alone;
  app-smoke     check from a settings audit that the release bot's token can read
                the repository's administration settings.

The tool never reads the clock: the caller passes the time, so a test or a
simulation can pass any other. A failed collection is an error (exit status 2), not
a skip, so a broken token is loud. A rule that cannot be evaluated because its data
is missing is a skip whose reason is "unknown", never a pass. Output is JSON with a
schema number and a Markdown `summary`; untrusted text (issue titles, branch and
check names) is cleaned and shown only inside code spans in that summary.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import urllib.parse
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import github_state_audit as audit
from release_identity import assert_newer, cargo_version, is_alpha, split_version, version_from_tag, version_key

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = 1
CHANNELS = ("alpha", "stable")
DEFAULT_CHANNEL = "alpha"

PROTECTION_FILE = ".github/repository-protection.json"
# The post-merge policy job reports on every main commit; it is the one non-required check
# the train also reads, because a red main policy is a red main.
MAIN_POLICY_CHECK = "Policy tests on every main commit"
# These required checks run only on pull requests and are skipped on a main commit.
PULL_REQUEST_ONLY_CHECKS = frozenset({"Pull request policy"})
DEPENDENCY_WATCH_TITLE = "Dependency watch: the RustSec audit is failing on main"
RELEASE_BLOCKER_LABEL = "release-blocker"
TRAIN_LABEL = "release-train"
TRAIN_BRANCH_PREFIX = "train/"
TRAIN_TITLE = re.compile(r"Release train (?P<week>[0-9]{4}-W[0-9]{2})")
WEEK_LABEL = re.compile(r"(?P<year>[0-9]{4})-W(?P<week>[0-9]{2})")
SKIP_VARIABLE = "AUTOMEXIA_TRAIN_SKIP"
# Repository variables the train reads. The caller passes them through the environment,
# because the Actions `vars` context is not readable through the REST API with the
# permissions a job has.
TRAIN_VARIABLES = ("AUTOMEXIA_RELEASE_TRAIN", SKIP_VARIABLE)
# Rows of the repository settings audit that GitHub answers only to a token that holds
# the Administration read permission, which is what the release bot App is granted.
ADMINISTRATION_ROWS = ("Default GITHUB_TOKEN permissions", "Classic branch protection on main")
MAX_AUDIT_BYTES = 1024 * 1024
WORKFLOW_RUNS = {"performance_trend": "performance-trend.yml", "deep_assurance": "nightly.yml"}

TIME_FORMAT = "%Y-%m-%dT%H:%M:%SZ"
TIME_SHAPE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z")
SHA_SHAPE = re.compile(r"[0-9a-f]{40}")
MIN_YEAR, MAX_YEAR = 2000, 2999

MAX_STATE_BYTES = 2 * 1024 * 1024
MAX_LIST = 2000
MAX_TEXT = 200
MAX_SKIP_WEEKS = 20
MAX_REASONS_SHOWN = 20
PAGE_SIZE = 100
MAX_TAG_PAGES = 10
MAX_ISSUE_PAGES = 10
MAX_PULL_PAGES = 5
MAX_CHECK_PAGES = 5
MAX_KEPT = 50
GIT_TIMEOUT_SECONDS = 10

ALPHA_SUFFIX = "-alpha"


class TrainError(RuntimeError):
    """A failure that stops the command. Its message is safe to print."""


# ---------------------------------------------------------------------------------------
# Time and weeks
# ---------------------------------------------------------------------------------------


def parse_time(value: Any, label: str = "time") -> datetime.datetime:
    """Strict UTC timestamps only: YYYY-MM-DDTHH:MM:SSZ, so no offset or local time can slip in."""
    if not isinstance(value, str) or TIME_SHAPE.fullmatch(value) is None:
        raise TrainError(f"{label} must look like 2026-12-25T14:41:00Z (UTC)")
    try:
        moment = datetime.datetime.strptime(value, TIME_FORMAT).replace(tzinfo=datetime.timezone.utc)
    except ValueError:
        raise TrainError(f"{label} is not a real UTC time") from None
    if not MIN_YEAR <= moment.year <= MAX_YEAR:
        raise TrainError(f"{label} is outside the supported years {MIN_YEAR} to {MAX_YEAR}")
    return moment


def week_label(day: datetime.date) -> str:
    """The ISO week of a date, such as 2026-W52. ISO weeks run Monday to Sunday."""
    year, week, _ = day.isocalendar()
    return f"{year}-W{week:02d}"


def train_sunday(day: datetime.date) -> datetime.date:
    """The Sunday that ends the ISO week of `day`: the day a train released in that week leaves."""
    return day + datetime.timedelta(days=6 - day.weekday())


def valid_week(label: str) -> bool:
    match = WEEK_LABEL.fullmatch(label)
    if match is None:
        return False
    try:
        datetime.date.fromisocalendar(int(match["year"]), int(match["week"]), 1)
    except ValueError:  # week 00, or week 53 in a year that has only 52
        return False
    return MIN_YEAR <= int(match["year"]) <= MAX_YEAR


@dataclass(frozen=True)
class SkipMark:
    """What AUTOMEXIA_TRAIN_SKIP says: nothing, every week, or these weeks, or something unreadable."""

    kind: str  # "none", "all", "weeks" or "invalid"
    weeks: tuple[str, ...] = ()


def parse_skip_mark(value: str | None) -> SkipMark:
    """`2026-W52`, a list such as `2026-W52, 2027-W01`, or `off` to pause every train.

    Empty or unset marks nothing. Anything else is "invalid", which the plan treats as
    unknown and therefore as a skip, because a typo must never start a release.
    """
    text = (value or "").strip()
    if not text:
        return SkipMark("none")
    if text.casefold() == "off":
        return SkipMark("all")
    parts = [part for part in re.split(r"[\s,]+", text) if part]
    if not parts or len(parts) > MAX_SKIP_WEEKS or not all(valid_week(part) for part in parts):
        return SkipMark("invalid")
    return SkipMark("weeks", tuple(sorted(set(parts))))


# ---------------------------------------------------------------------------------------
# Text safety
# ---------------------------------------------------------------------------------------


def clean(value: Any, limit: int = MAX_TEXT) -> str:
    """API-supplied text as one bounded, printable line."""
    return audit.clean(value, limit)


def code_span(value: Any) -> str:
    """Untrusted text inside a Markdown code span, which neither formats nor links.

    The fence is longer than any run of backticks inside, so the text cannot close it.
    """
    text = clean(value) or "(empty)"
    longest = max((len(run) for run in re.findall(r"`+", text)), default=0)
    fence = "`" * (longest + 1)
    return f"{fence} {text} {fence}"


# ---------------------------------------------------------------------------------------
# State: validation of the recorded facts
# ---------------------------------------------------------------------------------------


def _is_int(value: Any) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


class _Checker:
    """Collects every structural problem in a state instead of stopping at the first."""

    def __init__(self) -> None:
        self.problems: list[str] = []

    def bad(self, path: str, expected: str) -> None:
        if len(self.problems) < 20:
            self.problems.append(f"{path} must be {expected}")

    def mapping(self, value: Any, path: str, *, nullable: bool = False) -> dict | None:
        if value is None and nullable:
            return None
        if not isinstance(value, dict):
            self.bad(path, "an object" + (" or null" if nullable else ""))
            return None
        return value

    def sequence(self, value: Any, path: str) -> list:
        if not isinstance(value, list) or len(value) > MAX_LIST:
            self.bad(path, f"a list of at most {MAX_LIST} items")
            return []
        return value

    def text(self, value: Any, path: str, *, nullable: bool = False, shape: re.Pattern | None = None) -> None:
        if value is None and nullable:
            return
        ok = isinstance(value, str) and len(value) <= 4 * MAX_TEXT and (shape is None or shape.fullmatch(value))
        if not ok:
            self.bad(path, "text" + (" in the expected format" if shape else "") + (" or null" if nullable else ""))

    def time(self, value: Any, path: str, *, nullable: bool = False) -> None:
        if value is None and nullable:
            return
        try:
            parse_time(value, path)
        except TrainError:
            self.bad(path, "a UTC time like 2026-12-25T14:41:00Z" + (" or null" if nullable else ""))

    def integer(self, value: Any, path: str) -> None:
        if not _is_int(value) or value < 0:
            self.bad(path, "a non-negative integer")

    def boolean(self, value: Any, path: str) -> None:
        if not isinstance(value, bool):
            self.bad(path, "true or false")


def validate_state(state: Any) -> dict:
    """Return `state` unchanged when it has the fixed schema, or raise one error naming what is wrong.

    A field that may be null means "could not be read"; the plan then treats the rules
    that need it as unknown. Anything of the wrong type is a defect in the file instead.
    """
    check = _Checker()
    root = check.mapping(state, "the state")
    if root is None:
        raise TrainError("the state must be a JSON object")
    if root.get("schema") != SCHEMA or not _is_int(root.get("schema")):
        raise TrainError(f"the state has schema {clean(root.get('schema'), 20)!r}; this tool reads schema {SCHEMA}")
    check.time(root.get("collected_at"), "collected_at")
    check.text(root.get("repository"), "repository")
    check.text(root.get("default_branch"), "default_branch")
    version = root.get("cargo_version")
    try:
        split_version(version if isinstance(version, str) else "")
    except ValueError:
        check.bad("cargo_version", "a release version such as 0.0.7-alpha")

    tags = check.mapping(root.get("tags"), "tags", nullable=True)
    if tags is not None:
        check.boolean(tags.get("truncated"), "tags.truncated")
        for index, item in enumerate(check.sequence(tags.get("items"), "tags.items")):
            entry = check.mapping(item, f"tags.items[{index}]")
            if entry is not None:
                check.text(entry.get("name"), f"tags.items[{index}].name")
                check.time(entry.get("published_at"), f"tags.items[{index}].published_at", nullable=True)

    main = check.mapping(root.get("main"), "main", nullable=True)
    if main is not None:
        check.text(main.get("sha"), "main.sha", shape=SHA_SHAPE)
        check.time(main.get("committed_at"), "main.committed_at", nullable=True)

    checks = check.mapping(root.get("checks"), "checks", nullable=True)
    if checks is not None:
        check.text(checks.get("sha"), "checks.sha", shape=SHA_SHAPE)
        check.boolean(checks.get("truncated"), "checks.truncated")
        if main is not None and checks.get("sha") != main.get("sha"):
            check.bad("checks.sha", "the same commit as main.sha")
        for index, item in enumerate(check.sequence(checks.get("required"), "checks.required")):
            entry = check.mapping(item, f"checks.required[{index}]")
            if entry is not None:
                check.text(entry.get("name"), f"checks.required[{index}].name")
                check.text(entry.get("status"), f"checks.required[{index}].status", nullable=True)
                check.text(entry.get("conclusion"), f"checks.required[{index}].conclusion", nullable=True)
                check.text(entry.get("url"), f"checks.required[{index}].url", nullable=True)

    issues = check.mapping(root.get("issues"), "issues", nullable=True)
    if issues is not None:
        check.boolean(issues.get("truncated"), "issues.truncated")
        for key in ("release_blockers", "dependency_watch", "train_issues"):
            for index, item in enumerate(check.sequence(issues.get(key), f"issues.{key}")):
                entry = check.mapping(item, f"issues.{key}[{index}]")
                if entry is not None:
                    check.integer(entry.get("number"), f"issues.{key}[{index}].number")
                    check.text(entry.get("title"), f"issues.{key}[{index}].title")

    pulls = check.mapping(root.get("pull_requests"), "pull_requests", nullable=True)
    if pulls is not None:
        check.boolean(pulls.get("truncated"), "pull_requests.truncated")
        for index, item in enumerate(check.sequence(pulls.get("train"), "pull_requests.train")):
            entry = check.mapping(item, f"pull_requests.train[{index}]")
            if entry is not None:
                check.integer(entry.get("number"), f"pull_requests.train[{index}].number")
                check.text(entry.get("head"), f"pull_requests.train[{index}].head")
                check.time(entry.get("created_at"), f"pull_requests.train[{index}].created_at")

    variables = check.mapping(root.get("variables"), "variables", nullable=True)
    if variables is not None:
        for name, value in variables.items():
            check.text(value, f"variables.{clean(name, 60)}", nullable=True)

    fragments = check.mapping(root.get("fragments"), "fragments", nullable=True)
    if fragments is not None:
        for key in ("fragments", "entries", "breaking"):
            check.integer(fragments.get(key), f"fragments.{key}")
        check.boolean(fragments.get("user_visible"), "fragments.user_visible")
        categories = check.mapping(fragments.get("categories"), "fragments.categories")
        for name, count in (categories or {}).items():
            if name not in changelog.CATEGORIES or not _is_int(count) or count < 0:
                check.bad("fragments.categories", "known category names with non-negative counts")
        for index, item in enumerate(check.sequence(fragments.get("problems"), "fragments.problems")):
            check.text(item, f"fragments.problems[{index}]")

    runs = check.mapping(root.get("runs"), "runs", nullable=True)
    if runs is not None:
        for name, entry in runs.items():
            body = check.mapping(entry, f"runs.{clean(name, 60)}", nullable=True)
            for key in ("latest", "latest_success"):
                run = check.mapping((body or {}).get(key), f"runs.{clean(name, 60)}.{key}", nullable=True)
                if run is not None:
                    check.time(run.get("created_at"), f"runs.{clean(name, 60)}.{key}.created_at")
                    check.text(run.get("conclusion"), f"runs.{clean(name, 60)}.{key}.conclusion", nullable=True)
    if check.problems:
        raise TrainError("the state is malformed: " + "; ".join(check.problems))
    return root


def digest(state: Mapping[str, Any]) -> str:
    """A fingerprint of the exact state a decision was made from."""
    canonical = json.dumps(state, sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    return "sha256:" + hashlib.sha256(canonical.encode("ascii")).hexdigest()


# ---------------------------------------------------------------------------------------
# Version rule
# ---------------------------------------------------------------------------------------


def reason(rule: str, status: str, detail: str, subject: str | None = None) -> dict[str, str]:
    """One reason to skip. `detail` is this tool's own wording; `subject` is untrusted text."""
    item = {"rule": rule, "status": status, "detail": detail}
    if subject is not None:
        item["subject"] = clean(subject)
    return item


@dataclass(frozen=True)
class VersionChoice:
    version: str | None
    bump: str | None
    flags: tuple[str, ...]
    reasons: tuple[dict[str, str], ...]


def published_versions(tags: list[str]) -> list[str]:
    """Release versions the tag list names, oldest first. Other tags are not releases."""
    found = {version for version in map(version_from_tag, tags) if version is not None}
    return sorted(found, key=version_key)


def choose_version(
    channel: str, cargo: str, tags: list[str], categories: Mapping[str, int], breaking: int
) -> VersionChoice:
    """The version the next train releases.

    A workspace version already ahead of every published release is the prepared version
    and wins. Otherwise the alpha channel adds one to the patch number, and the stable
    channel follows the semantic-version table: a breaking change or a removal bumps the
    major number, an addition or a deprecation the minor number, and anything else the patch.
    """
    flags = tuple(
        flag
        for flag, present in (("removed", categories.get("Removed", 0) > 0), ("breaking", breaking > 0))
        if present
    )

    def refuse(detail: str) -> VersionChoice:
        return VersionChoice(None, None, flags, (reason("version", "fail", detail),))

    if channel not in CHANNELS:
        return refuse(f"the channel must be one of {', '.join(CHANNELS)}")
    try:
        split_version(cargo)
    except ValueError:
        return refuse("the workspace version is not a release version")
    want_alpha = channel == "alpha"
    if is_alpha(cargo) != want_alpha:
        return refuse(f"the workspace version {cargo} is not a {channel} version")
    published = published_versions(tags)
    in_channel = [version for version in published if is_alpha(version) == want_alpha]
    newest = published[-1] if published else None
    newest_in_channel = in_channel[-1] if in_channel else None

    if newest is None or version_key(cargo) > version_key(newest):
        candidate, bump = cargo, "prepared"
    elif newest_in_channel is None:
        return refuse(
            f"no {channel} release is published to count from; set the first {channel} version in Cargo.toml"
        )
    elif cargo != newest_in_channel:
        return refuse(f"the workspace version {cargo} does not match the newest {channel} release {newest_in_channel}")
    else:
        numeric, _ = split_version(cargo)
        major, minor, patch = (int(part) for part in numeric.split("."))
        if not want_alpha and ("removed" in flags or "breaking" in flags):
            major, minor, patch, bump = major + 1, 0, 0, "major"
        elif not want_alpha and (categories.get("Added", 0) > 0 or categories.get("Deprecated", 0) > 0):
            minor, patch, bump = minor + 1, 0, "minor"
        else:
            patch, bump = patch + 1, "patch"
        candidate = f"{major}.{minor}.{patch}" + (ALPHA_SUFFIX if want_alpha else "")
    try:
        split_version(candidate)
        assert_newer(candidate, tags)
    except ValueError as error:
        return refuse(str(error))
    return VersionChoice(candidate, bump, flags, ())


# ---------------------------------------------------------------------------------------
# Plan rules. Each takes the state and returns the reasons to skip, possibly none.
# ---------------------------------------------------------------------------------------


def rule_fragments(state: Mapping[str, Any]) -> list[dict[str, str]]:
    fragments = state.get("fragments")
    if fragments is None:
        return [reason("fragments", "unknown", "the changelog fragments could not be read")]
    found: list[dict[str, str]] = []
    problems = fragments["problems"]
    if problems:
        found.append(reason("fragments", "fail", "a changelog fragment is malformed and cannot be assembled",
                            problems[0]))
    if fragments["fragments"] == 0:
        found.append(reason("fragments", "fail", "changes/ holds no fragment since the last release"))
    elif not fragments["user_visible"] and not problems:
        found.append(reason("fragments", "fail", "no fragment describes a user-visible change"))
    return found


def rule_checks(state: Mapping[str, Any]) -> list[dict[str, str]]:
    checks = state.get("checks")
    if checks is None or state.get("main") is None:
        return [reason("main-checks", "unknown", "the head commit of the default branch or its checks could not be read")]
    required = checks["required"]
    if not required:
        return [reason("main-checks", "unknown", "no required check names were read")]
    found: list[dict[str, str]] = []
    for item in required:
        name, status, conclusion = item["name"], item["status"], item["conclusion"]
        if status is None:
            if checks["truncated"]:
                found.append(reason("main-checks", "unknown",
                                    "a required check is not among the first results GitHub returned", name))
            else:
                found.append(reason("main-checks", "fail", "a required check has no run on the head commit", name))
        elif status != "completed":
            found.append(reason("main-checks", "fail", f"a required check has not finished ({clean(status, 30)})", name))
        elif conclusion == "success" or (conclusion == "skipped" and name in PULL_REQUEST_ONLY_CHECKS):
            continue
        else:
            found.append(reason("main-checks", "fail",
                                f"a required check concluded {clean(conclusion or 'without a result', 30)}", name))
    return found


def _open_issues(state: Mapping[str, Any], rule: str, key: str, noun: str) -> list[dict[str, str]]:
    issues = state.get("issues")
    if issues is None:
        return [reason(rule, "unknown", "the open issues could not be read")]
    found = [reason(rule, "fail", f"{noun} #{item['number']} is open", item["title"]) for item in issues[key]]
    if not found and issues["truncated"]:
        found.append(reason(rule, "unknown", "the open issue list was cut short, so an open issue may be missing"))
    return found


def rule_release_blockers(state: Mapping[str, Any]) -> list[dict[str, str]]:
    return _open_issues(state, "release-blockers", "release_blockers", "release-blocker issue")


def rule_dependency_watch(state: Mapping[str, Any]) -> list[dict[str, str]]:
    return _open_issues(state, "dependency-watch", "dependency_watch", "dependency-watch issue")


def rule_owner_skip(state: Mapping[str, Any], week: str) -> list[dict[str, str]]:
    variables = state.get("variables")
    if variables is None:
        return [reason("owner-skip", "unknown", "the repository variables could not be read")]
    raw = variables.get(SKIP_VARIABLE)
    mark = parse_skip_mark(raw)
    if mark.kind == "all":
        return [reason("owner-skip", "fail", f"{SKIP_VARIABLE} is off, which pauses every train until it is cleared")]
    if mark.kind == "weeks" and week in mark.weeks:
        return [reason("owner-skip", "fail", f"the owner marked {week} as no-train in {SKIP_VARIABLE}")]
    if mark.kind == "invalid":
        return [reason("owner-skip", "unknown", f"{SKIP_VARIABLE} holds neither a week label such as {week} nor off",
                       raw)]
    return []


def rule_previous_train(state: Mapping[str, Any], week: str) -> list[dict[str, str]]:
    issues, pulls = state.get("issues"), state.get("pull_requests")
    if issues is None or pulls is None:
        return [reason("previous-train", "unknown", "the open train issues and pull requests could not be read")]
    found: list[dict[str, str]] = []
    for item in issues["train_issues"]:
        match = TRAIN_TITLE.fullmatch(item["title"])
        if match is None or match["week"] != week:
            found.append(reason("previous-train", "fail",
                                f"train issue #{item['number']} from another week is still open", item["title"]))
    for item in pulls["train"]:
        created = week_label(parse_time(item["created_at"]).date())
        if created != week:
            found.append(reason("previous-train", "fail",
                                f"train pull request #{item['number']} from {created} is still open", item["head"]))
    if not found and (issues["truncated"] or pulls["truncated"]):
        found.append(reason("previous-train", "unknown", "the open issue or pull request list was cut short"))
    return found


def rule_version(state: Mapping[str, Any], channel: str) -> tuple[VersionChoice, list[dict[str, str]]]:
    tags, fragments = state.get("tags"), state.get("fragments")
    if tags is None or fragments is None:
        unknown = [reason("version", "unknown", "the published tags or the fragments could not be read")]
        return VersionChoice(None, None, (), tuple(unknown)), unknown
    if tags["truncated"]:
        unknown = [reason("version", "unknown", "the tag list was cut short, so a newer release may be missing")]
        return VersionChoice(None, None, (), tuple(unknown)), unknown
    choice = choose_version(channel, state["cargo_version"], [item["name"] for item in tags["items"]],
                            fragments["categories"], fragments["breaking"])
    return choice, list(choice.reasons)


# ---------------------------------------------------------------------------------------
# Plan
# ---------------------------------------------------------------------------------------


def previous_release(state: Mapping[str, Any]) -> dict[str, Any] | None:
    tags = state.get("tags")
    if tags is None:
        return None
    dates = {item["name"]: item["published_at"] for item in tags["items"]}
    versions = published_versions(list(dates))
    if not versions:
        return None
    newest = versions[-1]
    for name in dates:
        if version_from_tag(name) == newest:
            return {"version": newest, "tag": name, "published_at": dates[name]}
    return None


def plan(state: Mapping[str, Any], now: datetime.datetime | None = None, channel: str = DEFAULT_CHANNEL) -> dict[str, Any]:
    """Decide the week: prepare a release or skip, with every reason that applies."""
    validate_state(state)
    moment = (now if now is not None else parse_time(state["collected_at"], "collected_at")).astimezone(
        datetime.timezone.utc)
    day = moment.date()
    week, sunday = week_label(day), train_sunday(day)
    choice, version_reasons = rule_version(state, channel)
    reasons = (
        rule_fragments(state)
        + rule_checks(state)
        + rule_release_blockers(state)
        + rule_dependency_watch(state)
        + rule_owner_skip(state, week)
        + rule_previous_train(state, week)
        + version_reasons
    )
    decision = "skip" if reasons else "prepare"
    main = state.get("main")
    result: dict[str, Any] = {
        "schema": SCHEMA,
        "kind": "plan",
        "channel": channel,
        "now": moment.strftime(TIME_FORMAT),
        "train": week,
        "release_date": sunday.isoformat(),
        "decision": decision,
        "version": choice.version if decision == "prepare" else None,
        "candidate_version": choice.version,
        "bump": choice.bump,
        "flags": list(choice.flags),
        "head": main["sha"] if main is not None else None,
        "reasons": reasons,
        "facts": {
            "cargo_version": state["cargo_version"],
            "previous_release": previous_release(state),
            "fragments": state.get("fragments"),
        },
        "state_digest": digest(state),
    }
    result["summary"] = summarize(result)
    return result


def summarize(result: Mapping[str, Any]) -> str:
    """A Markdown summary. Untrusted text appears only inside code spans."""
    head = (result["head"] or "")[:7]
    train, date = result["train"], result["release_date"]
    if result["decision"] == "prepare":
        flags = f" ({', '.join(result['flags'])})" if result["flags"] else ""
        lines = [f"**Train {train}: prepare {result['version']}** ({result['bump']} bump{flags}) from "
                 f"{code_span(head)}, the head of the default branch, for Sunday {date}."]
    else:
        lines = [f"**Train {train}: skip.** Nothing is released for Sunday {date}. Reasons:"]
        for item in result["reasons"][:MAX_REASONS_SHOWN]:
            label = "unknown" if item["status"] == "unknown" else item["rule"]
            subject = f": {code_span(item['subject'])}" if "subject" in item else ""
            lines.append(f"- {label}: {item['detail']}{subject}")
        extra = len(result["reasons"]) - MAX_REASONS_SHOWN
        if extra > 0:
            lines.append(f"- and {extra} more")
        if result["candidate_version"]:
            lines.append(f"The version it would have released: {result['candidate_version']}.")
    return "\n".join(lines) + "\n"


def next_version(state: Mapping[str, Any], channel: str = DEFAULT_CHANNEL) -> dict[str, Any]:
    """The version rule alone, without the skip rules, from the same state."""
    validate_state(state)
    choice, reasons = rule_version(state, channel)
    result: dict[str, Any] = {
        "schema": SCHEMA,
        "kind": "next-version",
        "channel": channel,
        "version": choice.version,
        "bump": choice.bump,
        "flags": list(choice.flags),
        "reasons": reasons,
        "state_digest": digest(state),
    }
    if choice.version:
        result["summary"] = f"Next {channel} version: {choice.version} ({choice.bump} bump).\n"
    else:
        detail = "; ".join(item["detail"] for item in reasons)
        result["summary"] = f"No {channel} version can be chosen: {detail}.\n"
    return result


def app_smoke(report: Any) -> dict[str, Any]:
    """Whether a settings audit shows that its token could read the administration settings.

    The audit's own exit status says only whether every setting was readable, which the
    release bot's deliberately small permission set will not satisfy; this asks the one
    question the smoke test exists for.
    """
    sections = report.get("sections") if isinstance(report, dict) else None
    if not isinstance(sections, list) or len(sections) > MAX_LIST:
        raise TrainError("the audit report has no sections")
    rows: dict[str, str] = {}
    for section in sections:
        entries = section.get("rows") if isinstance(section, dict) else None
        if not isinstance(entries, list) or len(entries) > MAX_LIST:
            raise TrainError("the audit report has a section without rows")
        for row in entries:
            if isinstance(row, dict) and isinstance(row.get("setting"), str) and isinstance(row.get("status"), str):
                rows.setdefault(row["setting"], row["status"])
    checked = [{"setting": name, "status": rows.get(name, "missing")} for name in ADMINISTRATION_ROWS]
    readable = [item for item in checked if item["status"] == "read"]
    ok = len(readable) == len(checked)
    if ok:
        summary = (f"The release bot token can read the administration settings ({len(readable)} of "
                   f"{len(checked)} administration-only settings were readable).\n")
    else:
        failed = ", ".join(f"{item['setting']} ({item['status']})" for item in checked if item not in readable)
        summary = ("The release bot token cannot read the administration settings. Not readable: "
                   f"{failed}. Check that the App has the Administration read permission and is installed on "
                   "this repository.\n")
    return {"schema": SCHEMA, "kind": "app-smoke", "ok": ok, "checked": checked, "summary": summary}


# ---------------------------------------------------------------------------------------
# Collection: read-only GitHub REST calls and the checkout
# ---------------------------------------------------------------------------------------


def git_head(root: Path) -> str | None:
    """The commit the checkout is at, or None when git cannot say."""
    try:
        done = subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD"], capture_output=True, text=True,
                              timeout=GIT_TIMEOUT_SECONDS, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    value = done.stdout.strip()
    return value if done.returncode == 0 and SHA_SHAPE.fullmatch(value) else None


def _fetch(transport: Any, path: str, *, optional: bool = False) -> Any:
    response = transport.get(path)
    if response.status == 200:
        return response.body
    if optional and response.status == 404:
        return None
    hint = ""
    if response.status in (401, 403):
        hint = (" The token needs read access to contents, actions, checks, issues and pull requests"
                " and must not be rate limited.")
    raise TrainError(
        f"GitHub answered {response.status} for {path.split('?')[0]}: {clean(response.message, 120)}.{hint}"
    )


def _pages(transport: Any, path: str, key: str | None, max_pages: int) -> tuple[list, bool]:
    """Every item of a paged list, and whether the last page was full so more may exist."""
    items: list = []
    separator = "&" if "?" in path else "?"

    def read(page: int, size: int) -> list:
        body = _fetch(transport, f"{path}{separator}per_page={size}&page={page}")
        batch = body.get(key) if key is not None and isinstance(body, dict) else body
        if not isinstance(batch, list):
            raise TrainError(f"GitHub returned an unexpected body for {path.split('?')[0]}")
        return batch

    for page in range(1, max_pages + 1):
        batch = audit.whole_page(read, page, PAGE_SIZE)
        items.extend(batch)
        if len(batch) < PAGE_SIZE:
            return items, False
    return items, True


def _text(value: Any, limit: int = MAX_TEXT) -> str | None:
    return clean(value, limit) if isinstance(value, str) and value else None


def _stamp(value: Any) -> str | None:
    """A GitHub timestamp in the one format the state keeps, or None when it is not one."""
    if isinstance(value, str) and TIME_SHAPE.fullmatch(value):
        try:
            parse_time(value)
        except TrainError:
            return None
        return value
    return None


def required_check_names(root: Path) -> list[str]:
    """The required checks the repository's protection policy names, plus the main policy check."""
    try:
        policy = json.loads((root / PROTECTION_FILE).read_text(encoding="utf-8"))
        names = policy["ordinary_ci"]["required_checks"]
    except (OSError, ValueError, KeyError, TypeError):
        raise TrainError(f"could not read the required checks from {PROTECTION_FILE}") from None
    if not isinstance(names, list) or not names or not all(isinstance(name, str) and name for name in names):
        raise TrainError(f"{PROTECTION_FILE} must list the required checks as text")
    unique: list[str] = []
    for name in [*names, MAIN_POLICY_CHECK]:
        if name not in unique:
            unique.append(name)
    return unique


def fragment_summary(root: Path) -> dict[str, Any]:
    """What the fragments in changes/ say, through the changelog tool's own parser."""
    loaded, problems, warnings = changelog.load_fragments(root)
    result = changelog.scan(loaded, problems, warnings)
    shown = changelog.report(result, None, None, None)
    return {
        "fragments": shown["fragments"],
        "entries": shown["entries"],
        "categories": shown["categories"],
        "user_visible": shown["user_visible"],
        "breaking": len(shown["breaking"]),
        "problems": [clean(item, 300) for item in shown["problems"]],
    }


def _latest_run(transport: Any, repository: str, workflow: str, branch: str) -> dict[str, Any] | None:
    def read(page: int, size: int) -> list | None:
        query = urllib.parse.urlencode({"branch": branch, "status": "completed", "exclude_pull_requests": "true",
                                        "per_page": size, **({"page": page} if page > 1 else {})})
        # Only the first request may say that the repository has no such workflow.
        body = _fetch(transport, f"/repos/{repository}/actions/workflows/{workflow}/runs?{query}",
                      optional=size == PAGE_SIZE)
        if body is None:
            return None
        found = body.get("workflow_runs") if isinstance(body, dict) else None
        if not isinstance(found, list):
            raise TrainError(f"GitHub returned an unexpected body for the runs of {workflow}")
        return found

    runs = audit.whole_page(read, 1, PAGE_SIZE)
    if runs is None:
        return None

    def shape(run: Any) -> dict[str, Any] | None:
        stamp = _stamp(run.get("created_at")) if isinstance(run, dict) else None
        if stamp is None:
            return None
        return {"id": run["id"] if _is_int(run.get("id")) else 0, "conclusion": _text(run.get("conclusion"), 30),
                "created_at": stamp, "head_sha": _text(run.get("head_sha"), 40), "url": _text(run.get("html_url"), 300)}

    shaped = [item for item in map(shape, runs[:PAGE_SIZE]) if item is not None]
    success = next((item for item in shaped if item["conclusion"] == "success"), None)
    return {"workflow": workflow, "latest": shaped[0] if shaped else None, "latest_success": success}


def collect(
    transport: Any,
    repository: str,
    now: datetime.datetime,
    root: Path,
    environ: Mapping[str, str],
    checkout_head: Callable[[Path], str | None] = git_head,
) -> dict[str, Any]:
    """Read the facts the plan needs. Every failure raises; nothing is guessed."""
    base = f"/repos/{repository}"
    details = _fetch(transport, base)
    branch = details.get("default_branch") if isinstance(details, dict) else None
    if not isinstance(branch, str) or not branch:
        raise TrainError("GitHub did not name the repository's default branch")
    tip = _fetch(transport, f"{base}/branches/{urllib.parse.quote(branch, safe='')}")
    try:
        sha, committed = tip["commit"]["sha"], tip["commit"]["commit"]["committer"]["date"]
    except (KeyError, TypeError):
        raise TrainError("GitHub did not return the head commit of the default branch") from None
    if not isinstance(sha, str) or SHA_SHAPE.fullmatch(sha) is None:
        raise TrainError("GitHub returned a head commit that is not a 40-character hash")
    checked_out = checkout_head(root)
    if checked_out != sha:
        raise TrainError(
            f"the checkout is at {(checked_out or 'an unknown commit')[:12]} but {clean(branch, 60)} is at "
            f"{sha[:12]}; check out the head commit and run again"
        )
    try:
        cargo = cargo_version(root)
    except (OSError, ValueError, KeyError) as error:
        raise TrainError(f"could not read the workspace version: {clean(error, 120)}") from None

    names = required_check_names(root)
    runs, truncated = _pages(transport, f"{base}/commits/{sha}/check-runs", "check_runs", MAX_CHECK_PAGES)
    latest: dict[str, dict[str, Any]] = {}
    for run in runs:
        if isinstance(run, dict) and isinstance(run.get("name"), str) and run["name"] in names:
            order = (str(run.get("started_at") or ""), run["id"] if _is_int(run.get("id")) else 0)
            if run["name"] not in latest or order >= latest[run["name"]]["order"]:
                latest[run["name"]] = {"order": order, "run": run}
    required = []
    for name in names:
        run = latest.get(name, {}).get("run")
        required.append({
            "name": name,
            "status": _text(run.get("status"), 30) if run else None,
            "conclusion": _text(run.get("conclusion"), 30) if run else None,
            "url": _text(run.get("html_url"), 300) if run else None,
        })

    tag_names, tags_cut = _pages(transport, f"{base}/tags", None, MAX_TAG_PAGES)
    releases, releases_cut = _pages(transport, f"{base}/releases", None, MAX_TAG_PAGES)
    dates: dict[str, str | None] = {}
    for item in tag_names:
        if isinstance(item, dict) and isinstance(item.get("name"), str):
            dates.setdefault(clean(item["name"], 100), None)
    for item in releases:
        if isinstance(item, dict) and isinstance(item.get("tag_name"), str) and not item.get("draft"):
            dates[clean(item["tag_name"], 100)] = _stamp(item.get("published_at"))

    open_issues, issues_cut = _pages(transport, f"{base}/issues?state=open", None, MAX_ISSUE_PAGES)
    blockers: list[dict[str, Any]] = []
    watch: list[dict[str, Any]] = []
    train_issues: list[dict[str, Any]] = []
    for item in open_issues:
        if not isinstance(item, dict) or "pull_request" in item or not _is_int(item.get("number")):
            continue
        title = clean(item.get("title"), MAX_TEXT)
        raw_labels = item.get("labels")
        labels = {label.get("name") for label in raw_labels if isinstance(label, dict)} if isinstance(raw_labels, list) else set()
        entry = {"number": item["number"], "title": title}
        if RELEASE_BLOCKER_LABEL in labels:
            blockers.append(entry)
        if title == DEPENDENCY_WATCH_TITLE:
            watch.append(entry)
        if TRAIN_LABEL in labels:
            train_issues.append(entry)

    open_pulls, pulls_cut = _pages(transport, f"{base}/pulls?state=open", None, MAX_PULL_PAGES)
    train_pulls: list[dict[str, Any]] = []
    for item in open_pulls:
        head = item.get("head") if isinstance(item, dict) else None
        source = head.get("repo") if isinstance(head, dict) else None
        origin = source.get("full_name") if isinstance(source, dict) else None
        ref = head.get("ref") if isinstance(head, dict) else None
        stamp = _stamp(item.get("created_at")) if isinstance(item, dict) else None
        if (isinstance(ref, str) and ref.startswith(TRAIN_BRANCH_PREFIX) and origin == repository
                and _is_int(item.get("number")) and stamp is not None):
            train_pulls.append({"number": item["number"], "head": clean(ref, 100), "created_at": stamp})

    state = {
        "schema": SCHEMA,
        "collected_at": now.astimezone(datetime.timezone.utc).strftime(TIME_FORMAT),
        "repository": repository,
        "default_branch": clean(branch, 100),
        "cargo_version": cargo,
        "main": {"sha": sha, "committed_at": _stamp(committed)},
        "checks": {"sha": sha, "truncated": truncated, "required": required},
        "tags": {"truncated": tags_cut or releases_cut,
                 "items": [{"name": name, "published_at": dates[name]} for name in sorted(dates)][:MAX_LIST]},
        "issues": {"truncated": issues_cut, "release_blockers": blockers[:MAX_KEPT],
                   "dependency_watch": watch[:MAX_KEPT], "train_issues": train_issues[:MAX_KEPT]},
        "pull_requests": {"truncated": pulls_cut, "train": train_pulls[:MAX_KEPT]},
        "variables": {name: _text(environ.get(name, "").strip()) for name in TRAIN_VARIABLES},
        "fragments": fragment_summary(root),
        "runs": {key: _latest_run(transport, repository, workflow, branch) for key, workflow in WORKFLOW_RUNS.items()},
    }
    return validate_state(state)


# ---------------------------------------------------------------------------------------
# Files and command line
# ---------------------------------------------------------------------------------------


def render(value: Mapping[str, Any]) -> str:
    return json.dumps(value, indent=2, sort_keys=True, ensure_ascii=True) + "\n"


def write_atomic(path: Path, text: str) -> None:
    """Replace `path` only with a complete file, so a failure never leaves a half-written state."""
    handle, temporary = tempfile.mkstemp(prefix=path.name + ".", suffix=".tmp", dir=path.parent)
    try:
        with os.fdopen(handle, "wb") as stream:
            stream.write(text.encode("utf-8"))
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    except OSError:
        try:
            os.unlink(temporary)
        except OSError:
            pass
        raise


def read_json(path: Path, limit: int, label: str) -> Any:
    try:
        with path.open("rb") as stream:
            data = stream.read(limit + 1)
    except OSError as error:
        raise TrainError(f"could not read {label} {path.name}: {error.strerror or error}") from None
    if len(data) > limit:
        raise TrainError(f"{label} is larger than {limit // 1024} KiB")
    try:
        return json.loads(data.decode("utf-8"), object_pairs_hook=_no_duplicate_keys)
    except (UnicodeDecodeError, ValueError):
        raise TrainError(f"{label} is not valid UTF-8 JSON without duplicate keys") from None


def read_state(path: Path) -> dict:
    return validate_state(read_json(path, MAX_STATE_BYTES, "the state"))


def _no_duplicate_keys(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate key")
        result[key] = value
    return result


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)

    gather = commands.add_parser("collect", help="read the repository's facts and write the state file")
    gather.add_argument("--now", required=True, help="the current UTC time, such as 2026-12-25T14:41:00Z")
    gather.add_argument("--state-out", type=Path, required=True)
    gather.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY or the origin remote)")
    gather.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
    gather.add_argument("--root", type=Path, default=ROOT, help="a checkout at the default branch's head")

    decide = commands.add_parser("plan", help="prepare a release or skip the week, from the state")
    next_one = commands.add_parser("next-version", help="the version the train would release")
    for command in (decide, next_one):
        command.add_argument("--state", type=Path, required=True)
        command.add_argument("--channel", choices=CHANNELS, default=DEFAULT_CHANNEL)
        command.add_argument("--out", type=Path, help="also write the JSON here")
        command.add_argument("--text", action="store_true", help="print the Markdown summary, not JSON")
    decide.add_argument("--now", help="decide as if it were this UTC time (a simulation)")
    decide.add_argument("--expect-version", help="exit with status 1 unless the plan prepares exactly this version")

    smoke = commands.add_parser("app-smoke", help="check that the release bot token read the administration settings")
    smoke.add_argument("--audit", type=Path, required=True, help="the JSON report of github_state_audit.py --json")
    smoke.add_argument("--out", type=Path, help="also write the JSON here")
    smoke.add_argument("--text", action="store_true", help="print the Markdown summary, not JSON")
    return parser


def emit(result: Mapping[str, Any], out: Path | None, text: bool) -> None:
    body = render(result)
    if out is not None:
        write_atomic(out, body)
    sys.stdout.write(result["summary"] if text else body)


def run(argv: list[str] | None, environ: Mapping[str, str], transport_factory: Callable[..., Any] | None = None,
        checkout_head: Callable[[Path], str | None] = git_head) -> int:
    args = build_parser().parse_args(argv)
    if args.command == "collect":
        now = parse_time(args.now, "--now")
        api_url = args.api_url or environ.get("GITHUB_API_URL") or audit.DEFAULT_API_URL
        repository = audit.resolve_repository(args.repo, environ)
        if transport_factory is None:
            token, _ = audit.resolve_token(environ, api_url)
            transport = audit.HttpTransport(api_url, token)
        else:
            transport = transport_factory(api_url)
        state = collect(transport, repository, now, args.root, environ, checkout_head)
        write_atomic(args.state_out, render(state))
        sys.stdout.write(f"Collected the state of {clean(repository, 100)} at {state['main']['sha'][:12]} "
                         f"into {args.state_out.name}.\n")
        return 0
    if args.command == "app-smoke":
        result = app_smoke(read_json(args.audit, MAX_AUDIT_BYTES, "the audit report"))
        emit(result, args.out, args.text)
        return 0 if result["ok"] else 1
    state = read_state(args.state)
    if args.command == "plan":
        moment = parse_time(args.now, "--now") if args.now else None
        expected = args.expect_version
        if expected is not None:
            try:
                split_version(expected)
            except ValueError:
                raise TrainError("--expect-version must be a release version such as 1.4.9-alpha") from None
        result = plan(state, moment, args.channel)
        emit(result, args.out, args.text)
        if expected is not None and result["version"] != expected:
            print(f"release_train: the plan does not prepare {expected} (decision: {result['decision']}, "
                  f"version: {result['version'] or 'none'})", file=sys.stderr)
            return 1
        return 0
    result = next_version(state, args.channel)
    emit(result, args.out, args.text)
    return 0 if result["version"] else 1


def main(argv: list[str] | None = None) -> int:
    changelog.use_utf8_output()
    try:
        return run(argv, os.environ)
    except (TrainError, audit.AuditError) as error:
        print(f"release_train: error: {error}", file=sys.stderr)
        return 2
    except OSError as error:
        print(f"release_train: error: could not write the output: {clean(error.strerror or error, 120)}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
