#!/usr/bin/env python3
"""The train report: one page, rebuilt from data, that says whether to go and why.

The report reads what the decision tool collected (`state.json`), the open release pull
request with its two checks and the rehearsal evidence when there is one, and prints one
row for each line of the go/no-go checklist. A row is pass, fail, warn, not run or unknown,
says in one sentence why, and says how to fix it when it is not green. Missing evidence is
shown as missing: it never counts as a pass, and a blocking row that is not a pass makes
the decision no-go. Nothing here publishes or approves anything; a person decides.

`publish` also writes the report into the week's train issue between the train's markers
(a person's own text outside them is kept), creates the labels the train uses, closes the
finished issues of earlier weeks and, when a release pull request is open, keeps one comment
that names it. With `--dry-run` it writes nothing. Every value that came from GitHub is
shown only inside code spans, and the changelog preview only inside a code block.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import re
import sys
import urllib.parse
from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

import changelog_assemble as changelog
import config_roundtrip
import github_state_audit as audit
import release_train
import rehearsal_evidence
import release_metrics
import train_freeze
import train_issue
from release_identity import assert_newer, split_version
from release_train import TrainError, clean, code_span

SCHEMA = 1
PASS, FAIL, WARN, NOT_RUN, UNKNOWN = "pass", "fail", "warn", "not run", "unknown"
EVIDENCE_WINDOW = datetime.timedelta(days=8)
# A workflow run that ended this way is a problem found, not merely an absent result.
FAILED_RUNS = ("failure", "timed_out", "startup_failure")
CUT_MARKER = "<!-- automexia-train:cut -->"
METRICS_MARKER = "<!-- automexia-train:metrics -->"
MAX_PREVIEW_LINES = 200
MAX_PREVIEW_CHARS = 20000
MAX_REASONS_IN_A_ROW = 3


@dataclass(frozen=True)
class Row:
    key: str
    title: str
    state: str
    detail: str
    fix: str
    blocks_alpha: bool
    blocks_stable: bool
    link: str | None = None


# ---------------------------------------------------------------------------------------
# The candidate: the open release pull request and its two checks
# ---------------------------------------------------------------------------------------


def _absent(status: str, detail: str) -> dict[str, Any]:
    return {"status": status, "detail": detail, "pull_request": None, "version": None, "head": None,
            "behind": None, "gate": None, "notes": None}


def collect_candidate(client: train_issue.Github, default_branch: str) -> dict[str, Any]:
    """The release pull request as GitHub describes it now. A failed read is an error, not a gap."""
    found, cut_short = train_issue.release_pull_requests(client, default_branch)
    if len(found) > 1:
        return _absent("ambiguous", "more than one release pull request is open: "
                       + ", ".join(f"#{item['number']}" for item in found[:10]))
    if not found:
        if cut_short:
            return _absent("cut-short", "the open pull request list was cut short")
        return _absent("none", "no release pull request is open")
    item = found[0]
    version = item["ref"][len(release_train.TRAIN_BRANCH_PREFIX):]
    head = item["head"]
    try:
        split_version(version)
    except ValueError:
        return _absent("bad", "the release branch does not name a release version")
    if not isinstance(head, str) or release_train.SHA_SHAPE.fullmatch(head) is None:
        return _absent("bad", "GitHub did not report the head commit of the release pull request")
    comparison = train_issue.get(client, f"compare/{urllib.parse.quote(default_branch, safe='')}...{head}",
                                 "comparing the release branch with the default branch")
    behind = comparison.get("behind_by") if isinstance(comparison, dict) else None
    if not isinstance(behind, int) or isinstance(behind, bool) or behind < 0:
        behind = None
    return {
        "status": "found", "detail": "", "pull_request": item["number"], "version": version, "head": head,
        "behind": behind,
        "gate": train_issue.check_result(client, head, train_issue.GATE_CHECK),
        "notes": train_issue.check_result(client, head, train_issue.NOTES_CHECK),
    }


# ---------------------------------------------------------------------------------------
# Rows
# ---------------------------------------------------------------------------------------


def _from_reasons(reasons: list[dict[str, str]], passed: str) -> tuple[str, str]:
    """A row's state and detail from the decision tool's own reasons."""
    if not reasons:
        return PASS, passed
    state = FAIL if any(item["status"] == "fail" for item in reasons) else UNKNOWN
    parts = []
    for item in reasons[:MAX_REASONS_IN_A_ROW]:
        subject = f": {code_span(item['subject'])}" if "subject" in item else ""
        parts.append(f"{item['detail']}{subject}")
    if len(reasons) > MAX_REASONS_IN_A_ROW:
        parts.append(f"and {len(reasons) - MAX_REASONS_IN_A_ROW} more")
    return state, "; ".join(parts)


def row_main_checks(state: Mapping[str, Any]) -> Row:
    main = state.get("main")
    head = f" ({code_span(main['sha'][:7])})" if main else ""
    result, detail = _from_reasons(release_train.rule_checks(state),
                                   f"every required check passed on the head of the default branch{head}")
    return Row("main-checks", "CI and main policy on the candidate are green", result, detail,
               "Make every required check on the head of the default branch pass.", True, True)


def row_blockers(state: Mapping[str, Any]) -> Row:
    reasons = release_train.rule_release_blockers(state) + release_train.rule_dependency_watch(state)
    result, detail = _from_reasons(reasons, "no release-blocker or dependency-watch issue is open")
    return Row("blockers", "No open release blocker or dependency-watch issue", result, detail,
               "Close or downgrade every open release-blocker and dependency-watch issue.", True, True)


def row_changes(state: Mapping[str, Any]) -> Row:
    result, detail = _from_reasons(release_train.rule_fragments(state),
                                   "at least one user-visible change is waiting in changes/")
    return Row("changes", "A user-visible change since the last release", result, detail,
               "Without a user-visible change fragment the week is skipped.", True, True)


def row_release_pr(state: Mapping[str, Any], candidate: Mapping[str, Any]) -> Row:
    title = "Release pull request: version, notes and only the release preparation"
    fix = "Run the Release train workflow in mode prepare and fix what the gate reports."

    def row(result: str, detail: str, link: str | None = None) -> Row:
        return Row("release-pr", title, result, detail, fix, True, True, link)

    if candidate["status"] in ("ambiguous", "cut-short", "bad"):
        return row(UNKNOWN, candidate["detail"])
    if candidate["status"] == "none":
        return row(NOT_RUN, candidate["detail"])
    number, version, gate = candidate["pull_request"], candidate["version"], candidate["gate"]
    tags = state.get("tags")
    if tags is None or tags["truncated"]:
        return row(UNKNOWN, "the published tags could not be read completely")
    try:
        assert_newer(version, [item["name"] for item in tags["items"]])
    except ValueError:
        return row(FAIL, f"#{number} would release {code_span(version)}, which is not newer than the latest release",
                   gate["url"])
    if gate["state"] == "success":
        return row(PASS, f"#{number} prepares {code_span(version)} and passed the gate", gate["url"])
    if gate["state"] == "failure":
        return row(FAIL, f"the gate failed on #{number}", gate["url"])
    if gate["state"] == "unlisted":
        return row(UNKNOWN, "GitHub did not list the checks of the release branch")
    return row(NOT_RUN, f"the gate has not finished on #{number}", gate["url"])


def row_highlights(candidate: Mapping[str, Any]) -> Row:
    title = "Highlights in the release notes reviewed by a person"
    fix = "Rewrite the highlights in the release pull request and remove every DRAFT marker."

    def row(result: str, detail: str, link: str | None = None) -> Row:
        return Row("highlights", title, result, detail, fix, True, True, link)

    if candidate["status"] != "found":
        return row(NOT_RUN if candidate["status"] == "none" else UNKNOWN, candidate["detail"])
    notes = candidate["notes"]
    if notes["state"] == "success":
        return row(PASS, "no DRAFT marker remains and the notes pass their check", notes["url"])
    if notes["state"] == "failure":
        return row(FAIL, "the notes check failed, usually because a DRAFT marker remains", notes["url"])
    if notes["state"] == "unlisted":
        return row(UNKNOWN, "GitHub did not list the checks of the release branch")
    return row(NOT_RUN, "the notes check has not finished", notes["url"])


def row_rehearsal(candidate: Mapping[str, Any], evidence: Mapping[str, Any] | None) -> Row:
    title = "Rehearsal passed for all eleven packages, with reproducibility"
    fix = "Run the Release train workflow in mode rehearse and fix every failing gate."

    def row(result: str, detail: str) -> Row:
        return Row("rehearsal", title, result, detail, fix, True, True)

    if candidate["status"] != "found":
        return row(NOT_RUN if candidate["status"] == "none" else UNKNOWN, candidate["detail"])
    if evidence is None:
        return row(NOT_RUN, "no rehearsal evidence was given to this report")
    if evidence["commit"] != candidate["head"]:
        return row(NOT_RUN, f"the evidence is for {code_span(evidence['commit'][:12])}, not for the candidate "
                            f"{code_span(candidate['head'][:12])}")
    if evidence["outcome"] != "passed":
        failing = sorted(name for name in rehearsal_evidence.REQUIRED_NEEDS if evidence["needs"][name] != "success")
        shown = ", ".join(code_span(name) for name in failing[:MAX_REASONS_IN_A_ROW])
        more = f" and {len(failing) - MAX_REASONS_IN_A_ROW} more" if len(failing) > MAX_REASONS_IN_A_ROW else ""
        return row(FAIL, f"gates did not pass: {shown}{more}")
    return row(PASS, f"{len(evidence['bundle']['packages'])} packages and {len(evidence['bundle']['sboms'])} SBOMs "
                     f"from {code_span(candidate['head'][:12])} passed every gate, reproducibility included")


def row_workflow(state: Mapping[str, Any], now: datetime.datetime, key: str, name: str, title: str, fix: str,
                 blocks_alpha: bool, blocks_stable: bool) -> Row:
    """A scheduled assurance workflow needs a green run on the default branch within eight days."""
    def row(result: str, detail: str, link: str | None = None) -> Row:
        return Row(key, title, result, detail, fix, blocks_alpha, blocks_stable, link)

    runs = state.get("runs")
    entry = runs.get(name) if runs is not None else None
    if entry is None:
        return row(UNKNOWN, "the workflow's runs could not be read")
    latest, success = entry.get("latest"), entry.get("latest_success")
    if latest is None:
        return row(NOT_RUN, "the workflow has no completed run on the default branch")

    def stamp(run: Mapping[str, Any]) -> datetime.datetime:
        return release_train.parse_time(run["created_at"], f"runs.{name}")

    link = latest.get("url")
    link = link if isinstance(link, str) and train_issue.HTTPS_LINK.fullmatch(link) else None
    if latest.get("conclusion") in FAILED_RUNS:
        return row(FAIL, f"the newest run, on {stamp(latest).date().isoformat()}, did not pass", link)
    if success is None:
        return row(FAIL, "no run passed", link)
    day = stamp(success).date().isoformat()
    if now - stamp(success) > EVIDENCE_WINDOW:
        return row(FAIL, f"the newest green run is older than eight days (from {day})", link)
    return row(PASS, f"a run passed on {day}", link)


def row_upgrade(upgrade: Mapping[str, str] | None, candidate: Mapping[str, Any]) -> Row:
    """The upgrade gate's result. While the owner keeps it in warn mode, it does not stop a release."""
    title = "Upgrade and configuration round trip passes"
    fix = "Run the Release train workflow in mode rehearse and fix what the upgrade check reports."
    if upgrade is None:
        return Row("upgrade", title, NOT_RUN, "no upgrade result was given to this report", fix, True, True)
    # A failure quotes what a release binary printed, so it goes into a code span.
    state, detail = upgrade["state"], upgrade["detail"]
    detail = code_span(detail) if state == FAIL else detail
    blocks = upgrade.get("mode") != "warn"
    commit = upgrade.get("commit")
    if commit and candidate["status"] == "found" and commit != candidate["head"]:
        state, detail = NOT_RUN, f"the upgrade was tried for another commit, {commit[:12]}"
    return Row("upgrade", title, state, detail, fix, blocks, blocks, upgrade.get("link"))


def row_signing(candidate: Mapping[str, Any], channel: str) -> Row:
    title = "Signing state matches the disclosure in the notes"
    fix = "Keep the signing text of the release notes as the generator writes it."

    def row(result: str, detail: str) -> Row:
        return Row("signing", title, result, detail, fix, True, True)

    if channel == "stable":
        return Row("signing", title, NOT_RUN, "stable releases need signed and notarized packages, which the train "
                   "does not produce", "Set up signing and notarization before the first stable release.", True, True)
    if candidate["status"] != "found":
        return row(NOT_RUN if candidate["status"] == "none" else UNKNOWN, candidate["detail"])
    gate = candidate["gate"]["state"]
    if gate == "success":
        return row(PASS, "the gate proved the notes carry the generator's own unsigned-alpha disclosure")
    if gate == "failure":
        return row(FAIL, "the gate failed, so the disclosure is not proven")
    if gate == "unlisted":
        return row(UNKNOWN, "GitHub did not list the checks of the release branch")
    return row(NOT_RUN, "the gate has not finished")


def row_controlled(controlled: Mapping[str, str] | None) -> Row:
    title = "S1 and S2 controlled performance and native evidence"
    fix = "Needs controlled runners, which are not set up. Reported for alphas and required for stable releases."
    if controlled is None:
        return Row("controlled", title, NOT_RUN, "no controlled runner has reported evidence", fix, False, True)
    return Row("controlled", title, controlled["state"], controlled["detail"], fix, False, True, controlled.get("link"))


def row_dogfooding(dogfood: Mapping[str, str] | None) -> Row:
    title = "Owner dogfooding on each platform"
    fix = "Try the release on each platform and write what you tried in this issue."
    if dogfood is None:
        return Row("dogfooding", title, NOT_RUN, "nothing is recorded by the train", fix, False, True)
    return Row("dogfooding", title, dogfood["state"], dogfood["detail"], fix, False, True, dogfood.get("link"))


def rows_for(state: Mapping[str, Any], candidate: Mapping[str, Any], evidence: Mapping[str, Any] | None,
             now: datetime.datetime, channel: str, upgrade: Mapping[str, str] | None = None,
             controlled: Mapping[str, str] | None = None, dogfood: Mapping[str, str] | None = None) -> list[Row]:
    """Every line of the go/no-go checklist, in order. A failure that does not block the channel is a warning."""
    rows = [
        row_main_checks(state),
        row_blockers(state),
        row_changes(state),
        row_release_pr(state, candidate),
        row_rehearsal(candidate, evidence),
        row_workflow(state, now, "performance", "performance_trend", "Performance trend green within eight days",
                     "Run the Performance trend workflow on the default branch and fix the regression it reports.",
                     True, True),
        row_workflow(state, now, "deep-assurance", "deep_assurance", "Deep assurance green within eight days",
                     "Run the Deep assurance workflow (nightly.yml) on the default branch and fix what fails.",
                     False, True),
        row_upgrade(upgrade, candidate),
        row_signing(candidate, channel),
        row_controlled(controlled),
        row_dogfooding(dogfood),
        row_highlights(candidate),
    ]
    blocking = "blocks_alpha" if channel == "alpha" else "blocks_stable"
    return [Row(**{**asdict(row), "state": WARN}) if row.state == FAIL and not getattr(row, blocking) else row
            for row in rows]


# ---------------------------------------------------------------------------------------
# The report
# ---------------------------------------------------------------------------------------


def freeze_summary(client: train_issue.Github, environ: Mapping[str, str], default_branch: str,
                   now: datetime.datetime) -> dict[str, Any]:
    """Which freeze applies now, and which release-fix pull requests went through the release freeze."""
    table = train_freeze.windows(environ)
    week = train_freeze.phase_of(now, table)[1]
    facts = train_freeze.facts(client, environ, default_branch, week)
    phase, week, reason = train_freeze.current_state(now, table, facts)
    overrides = []
    if phase == "release":
        overrides = train_freeze.merged_overrides(client, train_freeze.cut_time(week, table))
    return {"phase": phase, "week": week, "reason": reason, "overrides": overrides}


def build(state: Mapping[str, Any], candidate: Mapping[str, Any], evidence: Mapping[str, Any] | None,
          now: datetime.datetime, channel: str = release_train.DEFAULT_CHANNEL, *,
          upgrade: Mapping[str, str] | None = None, controlled: Mapping[str, str] | None = None,
          dogfood: Mapping[str, str] | None = None) -> dict[str, Any]:
    """The whole report from data alone: the rows, the decision and its reasons."""
    if channel not in release_train.CHANNELS:
        raise TrainError(f"the channel must be one of {', '.join(release_train.CHANNELS)}")
    plan = release_train.plan(state, now, channel)
    rows = rows_for(state, candidate, evidence, now.astimezone(datetime.timezone.utc), channel,
                    upgrade, controlled, dogfood)
    blocking = "blocks_alpha" if channel == "alpha" else "blocks_stable"
    skipped = [item["detail"] for item in plan["reasons"] if item["rule"] == "owner-skip" and item["status"] == "fail"]
    nothing = [item["detail"] for item in plan["reasons"] if item["rule"] == "fragments" and item["status"] == "fail"
               and candidate["status"] == "none"]
    if skipped or nothing:
        decision, reasons = "skip", skipped + nothing
    else:
        stopping = [row for row in rows if getattr(row, blocking) and row.state != PASS]
        decision = "no-go" if stopping else "go"
        reasons = [f"{row.title}: {row.state}" for row in stopping]
    main = state.get("main")
    return {
        "schema": SCHEMA,
        "kind": "train-report",
        "channel": channel,
        "train": plan["train"],
        "release_date": plan["release_date"],
        "decision": decision,
        "reasons": reasons,
        "head": main["sha"] if main is not None else None,
        "candidate": dict(candidate),
        "rows": [asdict(row) for row in rows],
    }


def preview_text(root: Path) -> str:
    """What would ship next: the changelog groups of the fragments, as plain text."""
    loaded, problems, warnings = changelog.load_fragments(root)
    result = changelog.scan(loaded, problems, warnings)
    text = changelog.groups_markdown(result.entries).strip()
    lines = text.splitlines()
    kept = lines[:MAX_PREVIEW_LINES]
    body = "\n".join(kept)[:MAX_PREVIEW_CHARS]
    hidden = len(lines) - len(body.splitlines())
    if hidden > 0:
        body += f"\n... and {hidden} more lines"
    return body


def _cell(text: str) -> str:
    """Text for one table cell: one line, and no pipe that would split it, even inside a code span."""
    return " ".join(text.split()).replace("|", "\\|")


def _fenced(text: str, language: str = "text") -> str:
    """Plain text in a code block whose fence is longer than any run of backticks inside."""
    longest = max((len(run) for run in re.findall(r"`+", text)), default=0)
    fence = "`" * max(3, longest + 1)
    return f"{fence}{language}\n{text}\n{fence}"


FREEZE_LINES = {
    "open": "No freeze: {reason}.",
    "pipeline": ("Pipeline freeze: changes to the workflows, release tooling, packaging and shell integration wait "
                 "until the {week} train closes."),
    "release": "Release freeze: every change waits until the {week} train closes.",
}


def _freeze_section(freeze: Mapping[str, Any]) -> list[str]:
    lines = ["", "### Freeze", "", FREEZE_LINES[freeze["phase"]].format(week=freeze["week"], reason=freeze["reason"])]
    if freeze["phase"] == "release":
        overrides = ", ".join(f"#{number}" for number in freeze["overrides"]) or "none"
        lines.append(f"Release fixes merged during the freeze (the override): {overrides}.")
    return lines


def render(report: Mapping[str, Any], preview: str) -> str:
    """The Markdown page. Data from GitHub only ever appears inside code spans and code blocks."""
    decision = {"go": "GO", "no-go": "NO-GO", "skip": "SKIP"}[report["decision"]]
    lines = ["## Release train report", "",
             f"**Decision: {decision}** for Sunday {report['release_date']} ({report['channel']} channel). "
             "A person decides; nothing here publishes.", ""]
    head = code_span(report["head"][:7]) if report["head"] else "unknown"
    lines.append(f"Week {report['train']}. Head of the default branch: {head}.")
    candidate = report["candidate"]
    if candidate["status"] == "found":
        behind = candidate["behind"]
        stale = f", {behind} commit{'s' if behind != 1 else ''} behind the default branch" if behind else ""
        lines.append(f"Release pull request: #{candidate['pull_request']}, {code_span(candidate['version'])} at "
                     f"{code_span(candidate['head'][:12])}{stale}.")
    else:
        lines.append(f"Release pull request: {clean(candidate['detail'], 300)}.")
    lines += ["", "| Check | State | Blocks alpha | Blocks stable | Detail |", "|---|---|---|---|---|"]
    for row in report["rows"]:
        state = row["state"] if row["state"] in (PASS, NOT_RUN, WARN) else f"**{row['state']}**"
        link = f" ([details]({row['link']}))" if row["link"] else ""
        lines.append(f"| {_cell(row['title'])} | {state} | {'yes' if row['blocks_alpha'] else 'no'} | "
                     f"{'yes' if row['blocks_stable'] else 'no'} | {_cell(row['detail'])}{link} |")
    blocking = "blocks_alpha" if report["channel"] == "alpha" else "blocks_stable"
    if report["decision"] == "skip":
        lines += ["", "### Why nothing is released", ""] + [f"- {reason}" for reason in report["reasons"]]
    else:
        todo = [row for row in report["rows"] if row["state"] != PASS]
        if todo:
            lines += ["", "### What to do", ""]
            for row in sorted(todo, key=lambda item: not item[blocking]):
                lines.append(f"- **{row['title']}** ({'blocks' if row[blocking] else 'does not block'}): {row['fix']}")
    if report.get("freeze"):
        lines += _freeze_section(report["freeze"])
    lines += ["", "### What ships next", ""]
    lines.append(_fenced(preview) if preview else "No changelog fragment is waiting.")
    metrics = report.get("metrics")
    if metrics:
        lines += ["", "### Delivery metrics", ""]
        lines.append(f"Not available: {code_span(metrics['error'])}." if "error" in metrics
                     else release_metrics.table(metrics))
    return "\n".join(lines) + "\n"


def delivery_metrics(client: train_issue.Github, now: datetime.datetime) -> dict[str, Any]:
    """The delivery measures, or why they could not be read. They inform and never decide."""
    try:
        return release_metrics.compute(release_metrics.collect(client, now), now)
    except TrainError as error:
        return {"error": clean(error, 150)}


def metrics_comment(metrics: Mapping[str, Any]) -> str:
    return (f"{METRICS_MARKER}\nDelivery metrics when this train closed.\n\n"
            f"{_fenced(json.dumps(metrics, indent=1, sort_keys=True), 'json')}\n")


def cut_comment(candidate: Mapping[str, Any]) -> str:
    return (f"{CUT_MARKER}\nThe release pull request of this week is #{candidate['pull_request']} "
            f"({code_span(candidate['version'])}). Review its highlights and merge it only when the report above "
            "is green. Keep other changes out of the release until the train closes.\n")


# ---------------------------------------------------------------------------------------
# Writing
# ---------------------------------------------------------------------------------------


def open_train_weeks(state: Mapping[str, Any]) -> set[str] | None:
    """The ISO weeks that still have a release pull request open, or None when that is not known."""
    pulls = state.get("pull_requests")
    if pulls is None or pulls["truncated"]:
        return None
    return {release_train.week_label(release_train.parse_time(item["created_at"]).date()) for item in pulls["train"]}


def publish(client: train_issue.Github, root: Path, state: Mapping[str, Any], evidence: Mapping[str, Any] | None,
            now: datetime.datetime, channel: str, write: bool,
            environ: Mapping[str, str] | None = None, upgrade: Mapping[str, str] | None = None) -> dict[str, Any]:
    """Build the report and, when allowed, put it in the week's train issue."""
    release_train.validate_state(state)
    candidate = collect_candidate(client, state["default_branch"])
    report = build(state, candidate, evidence, now, channel, upgrade=upgrade)
    report["freeze"] = freeze_summary(client, environ or {}, state["default_branch"], now)
    report["metrics"] = delivery_metrics(client, now)
    markdown = render(report, preview_text(root))
    actions: list[str] = []
    number = None
    if write:
        created_labels = train_issue.sync_labels(client, train_issue.load_labels(root))
        if created_labels:
            actions.append("created the labels " + ", ".join(created_labels))
        weeks = open_train_weeks(state)
        if weeks is not None:
            for item in train_issue.close_finished(client, report["train"], weeks):
                actions.append(f"closed the finished train issue #{item}")
                # The issue keeps the history; artifacts expire.
                if "error" not in report["metrics"]:
                    train_issue.upsert_comment(client, item, METRICS_MARKER, metrics_comment(report["metrics"]),
                                               "delivery metrics")
        number, created = train_issue.ensure_issue(client, report["train"])
        if created:
            actions.append("created the train issue")
        changed = train_issue.update_section(client, number, markdown)
        if changed:
            actions.append(changed)
        if candidate["status"] == "found":
            comment = train_issue.upsert_comment(client, number, CUT_MARKER, cut_comment(candidate), "release pull request")
            if comment:
                actions.append(comment)
    if write:
        said = ", ".join(actions) if actions else "already up to date, nothing changed"
        status = f"**Train issue #{number}**: {said}.\n"
    else:
        status = "Nothing was written: this run only reports.\n"
    return {**report, "issue": number, "actions": actions, "written": write, "summary": markdown + "\n" + status}


# ---------------------------------------------------------------------------------------
# Command line
# ---------------------------------------------------------------------------------------


def read_evidence(path: Path | None) -> dict[str, Any] | None:
    """The evidence record when there is one; a missing file is the honest `None`, an invalid one an error."""
    if path is None or not path.is_file():
        return None
    record = release_train.read_json(path, rehearsal_evidence.MAX_INPUT_BYTES, "the rehearsal evidence")
    try:
        rehearsal_evidence.validate_evidence(record)
    except ValueError as error:
        raise TrainError(f"the rehearsal evidence is not valid: {clean(error, 150)}") from None
    return record


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("publish", help="build the report and write it to the week's train issue")
    command.add_argument("--repo", help="OWNER/NAME (default: GITHUB_REPOSITORY)")
    command.add_argument("--api-url", help="the API address (default: GITHUB_API_URL or the public one)")
    command.add_argument("--state", type=Path, required=True, help="the state.json the decision tool collected")
    command.add_argument("--now", required=True, help="the current UTC time, such as 2026-12-25T14:41:00Z")
    command.add_argument("--root", type=Path, default=release_train.ROOT, help="the checkout the state was read from")
    command.add_argument("--evidence", type=Path, help="the rehearsal evidence record, when one exists")
    command.add_argument("--upgrade", type=Path, help="the folder of upgrade check results, when one exists")
    command.add_argument("--channel", default=release_train.DEFAULT_CHANNEL, choices=release_train.CHANNELS)
    command.add_argument("--dry-run", action="store_true", help="report only: write nothing to GitHub")
    command.add_argument("--out", type=Path, help="also write the JSON report here")
    command.add_argument("--text", action="store_true", help="print the Markdown page, not JSON")
    return parser


def run(argv: list[str] | None, environ: Mapping[str, str],
        client_factory: Callable[..., train_issue.Github] = train_issue.Github) -> int:
    args = build_parser().parse_args(argv)
    api_url = args.api_url or environ.get("GITHUB_API_URL") or audit.DEFAULT_API_URL
    repository = audit.resolve_repository(args.repo, environ)
    token = environ.get("GH_TOKEN", "").strip()
    if not token:
        raise TrainError("GH_TOKEN must hold a token")
    state = release_train.read_state(args.state)
    if state["repository"] != repository:
        raise TrainError("the state was collected from another repository")
    now = release_train.parse_time(args.now, "--now")
    client = client_factory(api_url, token, repository)
    mode = "block" if environ.get("AUTOMEXIA_UPGRADE_GATE") == "block" else "warn"
    upgrade = None if args.upgrade is None else config_roundtrip.summarize(args.upgrade, mode)
    result = publish(client, args.root, state, read_evidence(args.evidence), now, args.channel, not args.dry_run,
                     environ, upgrade)
    release_train.emit(result, args.out, args.text)
    return 0


def main(argv: list[str] | None = None, environ: Mapping[str, str] | None = None,
         client_factory: Callable[..., train_issue.Github] = train_issue.Github) -> int:
    changelog.use_utf8_output()
    try:
        return run(argv, os.environ if environ is None else environ, client_factory)
    except (audit.AuditError, TrainError, config_roundtrip.RoundTripError, OSError) as error:
        print(f"train_report: error: {clean(error, 300)}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
