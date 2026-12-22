#!/usr/bin/env python3
"""DORA's five delivery measures for the weekly release train, from GitHub's own records.

Read-only: releases, the commit each tag points at, merged pull requests, issues labelled
p1 or p2 with the time they got that label, the train's weekly issues, the release build
and main CI runs, and the dependency watch issue. It reports counts and durations, never
names. Nothing is measured from the product.

Definitions, over the last twelve weeks:

* deployment frequency: published releases per week since the first release in the window;
* change lead time: the median from a pull request's merge to the release that first
  contains it (a release contains what merged after the previous tagged commit and up to
  its own);
* failed deployment recovery time: the median from the moment an issue was labelled p1 or
  p2 to the release that first contains its closing;
* change fail rate: the share of releases that were withdrawn, or got a hotfix within
  seven days;
* deployment rework rate: the share of releases that were hotfixes.

Supporting measures:

* release build time: the median wall clock of the successful release build of each
  release's commit;
* re-runs and jobs without a runner: extra attempts of those builds, and their jobs that
  ended before any runner took them;
* red main: the median from a failed CI run on main to the next run that passed (cancelled
  runs say nothing, and a failure fixed by re-running the same run is not seen);
* open dependency advisory: the age of the dependency watch's open issue.

A hotfix is a release whose notes have a line that starts "Hotfix for <version>:"; a
withdrawn release says "Withdrawn, do not install" in its notes. With fewer than four weeks
that released something, every rate says "not enough data" instead of a number.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import re
import statistics
import sys
import urllib.parse
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import config_roundtrip
import github_state_audit as audit
import release_train
import train_issue
import train_prepare
from release_identity import version_from_tag
from release_train import TrainError, clean

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / ".github/scripts"))
import build_release_manifest as inventory  # noqa: E402

SCHEMA = 1
WINDOW_WEEKS = 12
MINIMUM_TRAINS = 4
SEVERITIES = ("p1", "p2")
RECOVERY_TARGET_HOURS = {"p1": 24, "p2": 72}
HOTFIX_LINE = re.compile(r"(?m)^\W{0,6}Hotfix for v?([0-9][0-9A-Za-z._-]{0,40}?):")
WITHDRAWN = "Withdrawn, do not install"
TAG_SHAPE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}")
NOT_ENOUGH = "not enough data"
# A pull request or a workflow run is a large object: a hundred of them come close to or
# exceed the client's response limit.
PULL_PAGE_SIZE = 40
MAX_PULL_PAGES = 30
RUN_PAGE_SIZE = 40
MAX_RUN_PAGES = 25
MAX_BUILD_PAGES = 5
RELEASE_WORKFLOW = "first-alpha.yml"
MAIN_WORKFLOW = "ci.yml"
FAILED_RUN = frozenset({"failure", "timed_out", "startup_failure"})
SHA = re.compile(r"[0-9a-f]{40}")
FOOTNOTE = ("A release counts as a hotfix when its notes start a line with \"Hotfix for <version>:\", and as "
            "withdrawn when they say \"Withdrawn, do not install\". Rates need four weeks that released something.")


class Client(train_prepare.Client):
    """The train's API client limited to the reads the measures need."""

    def __init__(self, api_url: str, token: str, repository: str, opener: Any = None) -> None:
        super().__init__(api_url, token, repository, opener)
        base = re.escape(f"/repos/{repository}")
        self._allowed = {"GET": re.compile(
            base + r"/(?:releases\?[A-Za-z0-9=&_]+|commits/[A-Za-z0-9._-]+|pulls\?[A-Za-z0-9=&:%._-]+"
            r"|issues\?[A-Za-z0-9=&:%._,-]+|issues/[0-9]+/events\?[A-Za-z0-9=&_]+"
            r"|actions/workflows/[a-z0-9._-]+\.yml/runs\?[A-Za-z0-9=&_%.-]+|actions/runs/[0-9]+/jobs\?[A-Za-z0-9=&_]+)")}


# ---------------------------------------------------------------------------------------
# Collecting
# ---------------------------------------------------------------------------------------


def _time(value: Any) -> datetime.datetime | None:
    if not isinstance(value, str):
        return None
    try:
        return release_train.parse_time(value, "a GitHub time")
    except TrainError:
        return None


def window_start(now: datetime.datetime) -> datetime.datetime:
    """Monday 00:00 UTC of the oldest of the last twelve ISO weeks."""
    monday = now.date() - datetime.timedelta(days=now.weekday())
    start = monday - datetime.timedelta(weeks=WINDOW_WEEKS - 1)
    return datetime.datetime.combine(start, datetime.time(), datetime.timezone.utc)


def _sizes(version: str, assets: Any) -> dict[str, int]:
    """The size of each portable package a release holds."""
    patterns = inventory._artifact_patterns(version)
    sizes = {}
    for platform, slot in config_roundtrip.PLATFORMS.items():
        for asset in assets if isinstance(assets, list) else []:
            if isinstance(asset, dict) and isinstance(asset.get("name"), str) and patterns[slot].fullmatch(asset["name"]) \
                    and isinstance(asset.get("size"), int):
                sizes[platform] = asset["size"]
    return sizes


def collect_releases(client: train_prepare.Client, now: datetime.datetime) -> list[dict[str, Any]]:
    """Published releases, oldest first; those of the window and the one before it have a cut time."""
    found = []
    for item in train_issue.pages(client, "releases", "the releases"):
        if not isinstance(item, dict) or item.get("draft"):
            continue
        tag, published = item.get("tag_name"), _time(item.get("published_at"))
        version = version_from_tag(tag) if isinstance(tag, str) and TAG_SHAPE.fullmatch(tag) else None
        if version is None or published is None or published > now:
            continue
        body = item.get("body") if isinstance(item.get("body"), str) else ""
        fixes = HOTFIX_LINE.search(body)
        found.append({"tag": tag, "version": version, "published": published, "cut": None, "sha": None,
                      "hotfix_for": fixes[1] if fixes else None, "withdrawn": WITHDRAWN in body,
                      "sizes": _sizes(version, item.get("assets"))})
    found.sort(key=lambda release: (release["published"], release["tag"]))
    start = window_start(now)
    older = [release for release in found if release["published"] < start]
    for release in older[-1:] + found[len(older):]:
        commit = train_issue.get(client, f"commits/{release['tag']}", "reading a release's commit")
        details = commit.get("commit") if isinstance(commit, dict) else None
        committer = details.get("committer") if isinstance(details, dict) else None
        release["cut"] = _time(committer.get("date")) if isinstance(committer, dict) else None
        sha = commit.get("sha") if isinstance(commit, dict) else None
        release["sha"] = sha if isinstance(sha, str) and SHA.fullmatch(sha) else None
        if release["cut"] is None:
            raise TrainError(f"GitHub did not say when the commit of {release['tag']} was made")
    return found


def collect_merged(client: train_prepare.Client, since: datetime.datetime) -> tuple[list[dict[str, Any]], bool]:
    """Pull requests merged into the default branch after `since`, and whether the list was cut short."""
    merged = []
    query = urllib.parse.urlencode({"state": "closed", "base": "main", "sort": "updated", "direction": "desc"})
    for page in range(1, MAX_PULL_PAGES + 1):
        batch = train_issue.get(client, f"pulls?{query}&per_page={PULL_PAGE_SIZE}&page={page}",
                                "listing merged pull requests")
        if not isinstance(batch, list):
            raise TrainError("GitHub returned the pull request list in an unexpected shape")
        oldest = None
        for item in batch:
            if not isinstance(item, dict):
                continue
            when = _time(item.get("merged_at"))
            if when is not None and when > since and isinstance(item.get("number"), int):
                merged.append({"number": item["number"], "merged": when})
            oldest = _time(item.get("updated_at")) or oldest
        # Sorted by update, and a merge is an update: once past `since`, nothing newer is left.
        if len(batch) < PULL_PAGE_SIZE or (oldest is not None and oldest < since):
            return merged, False
    return merged, True


def collect_incidents(client: train_prepare.Client) -> list[dict[str, Any]]:
    """Issues labelled p1 or p2, with the time they were first given that label."""
    found: dict[int, dict[str, Any]] = {}
    for severity in SEVERITIES:
        query = urllib.parse.urlencode({"state": "all", "labels": severity})
        for item in train_issue.pages(client, f"issues?{query}", f"the {severity} issues"):
            if isinstance(item, dict) and "pull_request" not in item and isinstance(item.get("number"), int):
                found.setdefault(item["number"], {"number": item["number"], "severity": severity, "issue": item})
    incidents = []
    for number, entry in sorted(found.items()):
        item = entry["issue"]
        labelled = [
            when for event in train_issue.pages(client, f"issues/{number}/events", "the events of an incident")
            if isinstance(event, dict) and event.get("event") == "labeled" and isinstance(event.get("label"), dict)
            and event["label"].get("name") in SEVERITIES and (when := _time(event.get("created_at"))) is not None
        ]
        confirmed = min(labelled) if labelled else _time(item.get("created_at"))
        if confirmed is None:
            continue
        fixed = item.get("state") == "closed" and item.get("state_reason") != "not_planned"
        incidents.append({"number": number, "severity": entry["severity"], "confirmed": confirmed,
                          "closed": _time(item.get("closed_at")) if fixed else None,
                          "open": item.get("state") == "open"})
    return incidents


def collect_train_weeks(client: train_prepare.Client) -> set[str]:
    """The ISO weeks the train kept an issue for."""
    query = urllib.parse.urlencode({"state": "all", "labels": release_train.TRAIN_LABEL})
    weeks = set()
    for item in train_issue.pages(client, f"issues?{query}", "the train issues"):
        if isinstance(item, dict) and "pull_request" not in item:
            match = release_train.TRAIN_TITLE.fullmatch(item.get("title") or "")
            user = item.get("user")
            if match and isinstance(user, dict) and user.get("login") == train_issue.BOT_LOGIN:
                weeks.add(match["week"])
    return weeks


def _listed(client: train_prepare.Client, path: str, key: str, what: str,
            max_pages: int) -> tuple[list[dict[str, Any]], bool]:
    """The entries of a list GitHub wraps in an object, and whether it was cut short."""
    items: list[dict[str, Any]] = []
    for page in range(1, max_pages + 1):
        body = train_issue.get(client, f"{path}&per_page={RUN_PAGE_SIZE}&page={page}", what)
        batch = body.get(key) if isinstance(body, dict) else None
        if not isinstance(batch, list):
            raise TrainError(f"GitHub returned {what} in an unexpected shape")
        items.extend(item for item in batch if isinstance(item, dict))
        if len(batch) < RUN_PAGE_SIZE:
            return items, False
    return items, True


def _never_ran(job: Mapping[str, Any]) -> bool:
    return job.get("conclusion") in ("cancelled", "failure") and not job.get("steps") \
        and not job.get("runner_id") and not job.get("runner_name")


def collect_builds(client: train_prepare.Client, releases: Sequence[Mapping[str, Any]]) -> list[dict[str, Any]]:
    """Every run of the release build for the commit of each of these releases."""
    builds: dict[int, dict[str, Any]] = {}
    for release in releases:
        if release["sha"] is None:
            continue
        runs, _ = _listed(client, f"actions/workflows/{RELEASE_WORKFLOW}/runs?head_sha={release['sha']}",
                          "workflow_runs", "the release build runs", MAX_BUILD_PAGES)
        for run in runs:
            number = run.get("id")
            if not isinstance(number, int) or number in builds:
                continue
            attempts = run["run_attempt"] if isinstance(run.get("run_attempt"), int) else 1
            started, ended = _time(run.get("run_started_at")), _time(run.get("updated_at"))
            succeeded = run.get("conclusion") == "success" and started is not None and ended is not None
            without_runner = 0
            # Jobs are listed only for a build that had trouble.
            if attempts > 1 or run.get("conclusion") != "success":
                jobs, _ = _listed(client, f"actions/runs/{number}/jobs?filter=all", "jobs",
                                  "the jobs of a release build", MAX_BUILD_PAGES)
                without_runner = sum(_never_ran(job) for job in jobs)
            builds[number] = {"id": number, "seconds": (ended - started).total_seconds() if succeeded else None,
                              "reruns": max(0, attempts - 1), "without_runner": without_runner}
    return [builds[number] for number in sorted(builds)]


def collect_main_runs(client: train_prepare.Client, since: datetime.datetime) -> tuple[list[dict[str, Any]], bool]:
    """The CI runs of pushes to main since `since`, and whether older ones were left out."""
    query = urllib.parse.urlencode({"branch": "main", "event": "push", "created": f">={since.date().isoformat()}"})
    runs, truncated = _listed(client, f"actions/workflows/{MAIN_WORKFLOW}/runs?{query}", "workflow_runs",
                              "the CI runs of main", MAX_RUN_PAGES)
    found = []
    for run in runs:
        created, ended = _time(run.get("created_at")), _time(run.get("updated_at"))
        if isinstance(run.get("id"), int) and created is not None and ended is not None:
            found.append({"id": run["id"], "conclusion": run.get("conclusion"), "created": created, "ended": ended})
    return found, truncated


def collect_advisory(client: train_prepare.Client) -> datetime.datetime | None:
    """When the dependency watch's open issue was opened, or None when there is none."""
    for item in train_issue.pages(client, "issues?state=open", "the open issues"):
        if isinstance(item, dict) and "pull_request" not in item \
                and item.get("title") == release_train.DEPENDENCY_WATCH_TITLE:
            return _time(item.get("created_at"))
    return None


def collect(client: train_prepare.Client, now: datetime.datetime) -> dict[str, Any]:
    releases = collect_releases(client, now)
    cuts = [release["cut"] for release in releases if release["cut"] is not None]
    merged, truncated = collect_merged(client, min(cuts)) if cuts else ([], False)
    start = window_start(now)
    main_runs, main_truncated = collect_main_runs(client, start)
    return {"releases": releases, "merged": merged, "merged_truncated": truncated,
            "incidents": collect_incidents(client), "train_weeks": collect_train_weeks(client),
            "builds": collect_builds(client, [release for release in releases if release["published"] >= start]),
            "main_runs": main_runs, "main_runs_truncated": main_truncated, "advisory_opened": collect_advisory(client)}


# ---------------------------------------------------------------------------------------
# The measures
# ---------------------------------------------------------------------------------------


def week_of(moment: datetime.datetime) -> str:
    year, week, _ = moment.astimezone(datetime.timezone.utc).isocalendar()
    return f"{year}-W{week:02d}"


def _median_days(spans: Sequence[datetime.timedelta]) -> float | None:
    return round(statistics.median(span.total_seconds() for span in spans) / 86400, 1) if spans else None


def _share(part: int, whole: int) -> dict[str, Any]:
    return {"count": part, "of": whole, "percent": round(100 * part / whole) if whole else None}


def _first_containing(releases: Sequence[Mapping[str, Any]], moment: datetime.datetime) -> int | None:
    """The index of the first release cut at or after `moment`."""
    return next((index for index, release in enumerate(releases)
                 if release["cut"] is not None and release["cut"] >= moment), None)


def _red_periods(runs: Sequence[Mapping[str, Any]]) -> tuple[list[tuple[int, datetime.timedelta]], bool]:
    """(first failed run, time to the next pass) for each time main turned red, and whether it still is."""
    periods, since = [], None
    for run in sorted(runs, key=lambda run: (run["created"], run["id"])):
        if run["conclusion"] in FAILED_RUN:
            since = since or (run["id"], run["ended"])
        elif run["conclusion"] == "success" and since is not None:
            periods.append((since[0], max(datetime.timedelta(), run["ended"] - since[1])))
            since = None
    return periods, since is not None


def _supporting(facts: Mapping[str, Any], enough: bool, now: datetime.datetime) -> dict[str, Any]:
    seconds = [build["seconds"] for build in facts["builds"] if build["seconds"] is not None]
    periods, still_red = _red_periods(facts["main_runs"])
    opened = facts["advisory_opened"]
    return {
        "final_build_minutes": round(statistics.median(seconds) / 60) if enough and seconds else None,
        "builds_measured": len(seconds),
        "build_runs": [build["id"] for build in facts["builds"]],
        "build_reruns": sum(build["reruns"] for build in facts["builds"]),
        "jobs_without_runner": sum(build["without_runner"] for build in facts["builds"]),
        "main_red_hours": round(statistics.median(span.total_seconds() for _, span in periods) / 3600, 1)
        if periods else None,
        "main_red_runs": [number for number, _ in periods],
        "main_still_red": still_red,
        "main_runs_truncated": facts["main_runs_truncated"],
        "oldest_advisory_days": None if opened is None else max(0, (now - opened).days),
    }


def compute(facts: Mapping[str, Any], now: datetime.datetime) -> dict[str, Any]:
    """Every measure from the collected facts alone."""
    releases = facts["releases"]
    start = window_start(now)
    window = [index for index, release in enumerate(releases) if release["published"] >= start]
    trains = {week_of(releases[index]["published"]) for index in window}
    enough = len(trains) >= MINIMUM_TRAINS
    report: dict[str, Any] = {
        "schema": SCHEMA, "kind": "delivery-metrics", "from": start.date().isoformat(),
        "to": now.astimezone(datetime.timezone.utc).date().isoformat(), "releasing_weeks": len(trains),
        "releases": [releases[index]["tag"] for index in window], "enough": enough,
    }

    hotfixes = [release for release in releases if release["hotfix_for"] is not None]
    failed = [
        releases[index]["tag"] for index in window
        if releases[index]["withdrawn"] or any(
            fix["hotfix_for"] == releases[index]["version"]
            and datetime.timedelta() <= fix["published"] - releases[index]["published"] <= datetime.timedelta(days=7)
            for fix in hotfixes)
    ]
    lead = []
    for change in facts["merged"]:
        index = _first_containing(releases, change["merged"])
        # Without the release before it, what a release newly contains is unknown.
        if index in window and index > 0:
            lead.append(releases[index]["published"] - change["merged"])

    recovery: dict[str, Any] = {}
    waiting = 0
    for severity in SEVERITIES:
        spans, numbers = [], []
        for incident in facts["incidents"]:
            if incident["severity"] != severity:
                continue
            index = None if incident["closed"] is None else _first_containing(releases, incident["closed"])
            if index in window:
                spans.append(releases[index]["published"] - incident["confirmed"])
                numbers.append(incident["number"])
            elif index is None and (incident["open"] or incident["closed"] is not None):
                waiting += 1
        median = _median_days(spans)
        recovery[severity] = {"median_hours": None if median is None else round(median * 24, 1), "issues": numbers}

    first = releases[window[0]]["published"] if window else None
    weeks = 0 if first is None else min(WINDOW_WEEKS, (now - first).days // 7 + 1)
    scheduled = [week for week in trains if week in facts["train_weeks"]]
    on_sunday = [week for week in scheduled if any(
        week_of(releases[index]["published"]) == week and releases[index]["published"].weekday() == 6
        for index in window)]

    report["deployment_frequency_per_week"] = round(len(window) / weeks, 2) if enough else None
    report["change_lead_time_days"] = _median_days(lead) if enough and not facts["merged_truncated"] else None
    report["changes_measured"] = len(lead)
    report["recovery"] = recovery
    report["awaiting_release"] = waiting
    report["change_fail"] = _share(len(failed), len(window)) if enough else None
    report["failed_releases"] = failed
    report["rework"] = _share(sum(releases[index]["hotfix_for"] is not None for index in window), len(window)) \
        if enough else None
    report["on_schedule"] = _share(len(on_sunday), len(scheduled)) if len(scheduled) >= MINIMUM_TRAINS else None
    sizes = {}
    if window and window[-1] > 0:
        latest, previous = releases[window[-1]], releases[window[-1] - 1]
        for platform, size in latest["sizes"].items():
            before = previous["sizes"].get(platform)
            if before:
                sizes[platform] = round(100 * (size - before) / before, 1)
    report["package_size_change_percent"] = sizes
    report["supporting"] = _supporting(facts, enough, now)
    return report


# ---------------------------------------------------------------------------------------
# Text
# ---------------------------------------------------------------------------------------


def table(report: Mapping[str, Any]) -> str:
    """The measures as a Markdown table. Only numbers and fixed words go into it."""
    short = f"{NOT_ENOUGH} ({report['releasing_weeks']} of {MINIMUM_TRAINS} weeks)"

    def share(value: Mapping[str, Any] | None) -> str:
        return short if value is None else f"{value['percent']}% ({value['count']} of {value['of']})"

    frequency = report["deployment_frequency_per_week"]
    lead = report["change_lead_time_days"]
    recovery = []
    for severity in SEVERITIES:
        entry = report["recovery"][severity]
        if entry["median_hours"] is not None:
            recovery.append(f"{severity} {entry['median_hours']} h ({len(entry['issues'])})")
    waiting = report["awaiting_release"]
    recovered = ", ".join(recovery) if recovery else "no p1 or p2 fix released"
    if waiting:
        recovered += f"; {waiting} awaiting a release"
    sizes = ", ".join(f"{platform} {change:+.1f}%" for platform, change in report["package_size_change_percent"].items())
    if report["on_schedule"] is None:
        schedule = f"{NOT_ENOUGH} (needs {MINIMUM_TRAINS} trains that released)"
    else:
        schedule = share(report["on_schedule"])
    rows = [
        ("Deployment frequency", short if frequency is None else f"{frequency} releases per week", "1 per week"),
        ("Change lead time (median)",
         short if lead is None and not report["enough"] else NOT_ENOUGH if lead is None
         else f"{lead} days ({report['changes_measured']} changes)", "5 days or less"),
        ("Failed deployment recovery time (median)", recovered, "p1 24 h, p2 72 h"),
        ("Change fail rate", share(report["change_fail"]), "10% or less"),
        ("Deployment rework rate", share(report["rework"]), "10% or less"),
        ("Trains released on a Sunday", schedule, "all"),
        ("Portable package size since the previous release", sizes or NOT_ENOUGH, "no surprise growth"),
    ]
    lines = [f"Releases from {report['from']} to {report['to']}: {len(report['releases'])}.", "",
             "| Measure | Value | Target |", "|---|---|---|"]
    lines += [f"| {name} | {value} | {target} |" for name, value, target in rows]

    extra = report["supporting"]
    if extra["final_build_minutes"] is not None:
        build = f"{extra['final_build_minutes']} min ({extra['builds_measured']} builds)"
    else:
        build = short if extra["builds_measured"] else "no release build found"
    red = "`main` did not turn red" if extra["main_red_hours"] is None \
        else f"{extra['main_red_hours']} h ({len(extra['main_red_runs'])} times)"
    if extra["main_still_red"]:
        red = "red now" if extra["main_red_hours"] is None else f"{red}; red now"
    if extra["main_runs_truncated"]:
        red += " (newest runs only)"
    days = extra["oldest_advisory_days"]
    lines += ["", "| Supporting measure | Value |", "|---|---|",
              f"| Release build time (median) | {build} |",
              f"| Release build re-runs; jobs that got no runner | {extra['build_reruns']}; "
              f"{extra['jobs_without_runner']} |",
              f"| Time for a red `main` to pass again (median) | {red} |",
              f"| Open dependency advisory | {'none' if days is None else f'open for {days} days'} |"]
    return "\n".join([*lines, "", FOOTNOTE])


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY)")
    parser.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
    parser.add_argument("--now", help="measure as of this UTC time, such as 2026-12-25T14:41:00Z")
    parser.add_argument("--json", action="store_true", help="print JSON instead of the Markdown table")
    return parser


def main(argv: list[str] | None = None, environ: Mapping[str, str] | None = None,
         client_factory: Any = Client) -> int:
    changelog.use_utf8_output()
    environ = os.environ if environ is None else environ
    args = build_parser().parse_args(argv)
    try:
        token = environ.get("GH_TOKEN", "").strip()
        if not token:
            raise TrainError("GH_TOKEN must hold a token")
        client = client_factory(args.api_url or environ.get("GITHUB_API_URL") or audit.DEFAULT_API_URL, token,
                                audit.resolve_repository(args.repo, environ))
        now = release_train.parse_time(args.now, "--now") if args.now \
            else datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0)
        report = compute(collect(client, now), now)
    except (audit.AuditError, TrainError, OSError) as error:
        print(f"release_metrics: error: {clean(error, 300)}", file=sys.stderr)
        return 2
    print(json.dumps(report, indent=2) if args.json else table(report))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
