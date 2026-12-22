#!/usr/bin/env python3
"""Tests for the go/no-go report: every row, the decision, the page and the writes."""

from __future__ import annotations

import contextlib
import copy
import datetime
import io
import json
import os
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import release_train as train
import train_fake
import train_issue
import train_report as report_tool
from test_train_rehearsal import evidence as rehearsal_evidence_record

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
FIXTURES = REPOSITORY_ROOT / "tests" / "fixtures" / "release-train"
UPDATE = os.environ.get("AUTOMEXIA_UPDATE_GOLDEN") == "1"
NOW = datetime.datetime(2026, 12, 25, 14, 41, tzinfo=datetime.timezone.utc)
MAIN = "9f3c2a1b7d5e4f60a8b9c0d1e2f3a4b5c6d7e8f9"
HEAD = "1" * 40
VERSION = "0.0.7-alpha"
RUN = "https://github.com/example/terminal/actions/runs/"


def recorded_state() -> dict:
    return json.loads((FIXTURES / "state.json").read_text(encoding="utf-8"))


def workflow_run(conclusion: str = "success", created: str = "2026-12-24T03:00:00Z", number: int = 900) -> dict:
    return {"id": number, "conclusion": conclusion, "created_at": created, "head_sha": "2" * 40, "url": f"{RUN}{number}"}


def green_state() -> dict:
    state = recorded_state()
    state["runs"]["deep_assurance"] = {"workflow": "nightly.yml", "latest": workflow_run(), "latest_success": workflow_run()}
    return state


def check(state: str = "success", url: str | None = f"{RUN}5") -> dict:
    return {"state": state, "url": url}


def candidate(gate: str = "success", notes: str = "success", head: str = HEAD, behind: int | None = 0) -> dict:
    return {"status": "found", "detail": "", "pull_request": 7, "version": VERSION, "head": head, "behind": behind,
            "gate": check(gate), "notes": check(notes, f"{RUN}6")}


NONE = {"status": "none", "detail": "no release pull request is open", "pull_request": None, "version": None,
        "head": None, "behind": None, "gate": None, "notes": None}
UPGRADE = {"state": "pass", "detail": "the previous release reads a configuration the candidate wrote"}


def passed_evidence(passed: bool = True) -> dict:
    record = rehearsal_evidence_record(passed)
    record["commit"] = HEAD
    return record


def build(state: dict | None = None, found: dict | None = None, evidence: dict | None = None,
          channel: str = "alpha", now: datetime.datetime = NOW, **extra) -> dict:
    return report_tool.build(state if state is not None else green_state(), found if found is not None else candidate(),
                             evidence, now, channel, **extra)


def rows(result: dict) -> dict[str, dict]:
    return {row["key"]: row for row in result["rows"]}


ORDER = ["main-checks", "blockers", "changes", "release-pr", "rehearsal", "performance", "deep-assurance", "upgrade",
         "signing", "controlled", "dogfooding", "highlights"]


class GoldenTests(unittest.TestCase):
    """The four reports the plan asks for, byte for byte; set AUTOMEXIA_UPDATE_GOLDEN=1 to refresh them."""

    def check_golden(self, name: str, result: dict, preview: str) -> None:
        path = FIXTURES / name
        text = report_tool.render(result, preview)
        if UPDATE:
            path.write_text(text, encoding="utf-8", newline="\n")
        self.assertEqual(path.read_text(encoding="utf-8"), text, f"{name} differs; set AUTOMEXIA_UPDATE_GOLDEN=1 to refresh")

    def preview(self) -> str:
        return "### Added\n\n- Add a thing.\n\n### Fixed\n\n- Fix another."

    def test_all_green_is_go(self) -> None:
        result = build(evidence=passed_evidence(), upgrade=UPGRADE)
        self.assertEqual((result["decision"], result["reasons"]), ("go", []))
        self.assertEqual([row["key"] for row in result["rows"]], ORDER)
        self.assertEqual({row["state"] for row in result["rows"] if row["blocks_alpha"]}, {"pass"})
        self.check_golden("report-all-green.md", result, self.preview())

    def test_one_red_blocking_row_is_no_go_and_says_how_to_fix_it(self) -> None:
        state = green_state()
        state["runs"]["performance_trend"]["latest"] = workflow_run("failure")
        result = build(state, evidence=passed_evidence(), upgrade=UPGRADE)
        self.assertEqual(result["decision"], "no-go")
        self.assertEqual(result["reasons"], ["Performance trend green within eight days: fail"])
        self.assertIn("Run the Performance trend workflow", report_tool.render(result, ""))
        self.check_golden("report-one-red.md", result, "")

    def test_unreadable_data_is_unknown_and_never_passes(self) -> None:
        state = green_state()
        for key in ("checks", "issues", "runs", "tags", "fragments"):
            state[key] = None
        absent = {**NONE, "status": "cut-short", "detail": "the open pull request list was cut short"}
        result = build(state, absent, None, upgrade=UPGRADE)
        self.assertEqual(result["decision"], "no-go")
        table = rows(result)
        for key in ("main-checks", "blockers", "changes", "release-pr", "rehearsal", "performance", "deep-assurance",
                    "signing", "highlights"):
            self.assertEqual(table[key]["state"], "unknown", key)
        self.check_golden("report-unknown.md", result, "")

    def test_the_same_data_is_judged_differently_for_stable(self) -> None:
        alpha = build(evidence=passed_evidence(), upgrade=UPGRADE)
        stable = build(evidence=passed_evidence(), upgrade=UPGRADE, channel="stable")
        self.assertEqual((alpha["decision"], stable["decision"]), ("go", "no-go"))
        self.assertEqual(rows(stable)["signing"]["state"], "not run")
        self.assertEqual(sorted(reason.split(": ")[0] for reason in stable["reasons"]), sorted([
            "Signing state matches the disclosure in the notes", "S1 and S2 controlled performance and native evidence",
            "Owner dogfooding on each platform"]))
        self.check_golden("report-stable.md", stable, "")


class MainCheckRowTests(unittest.TestCase):
    def test_pass_fail_and_unknown(self) -> None:
        self.assertEqual(rows(build())["main-checks"]["state"], "pass")
        state = green_state()
        state["checks"]["required"][0]["conclusion"] = "failure"
        row = rows(build(state))["main-checks"]
        self.assertEqual(row["state"], "fail")
        self.assertIn(train.code_span("Repository and workflow policy"), row["detail"])
        state["checks"] = None
        self.assertEqual(rows(build(state))["main-checks"]["state"], "unknown")
        state["checks"] = copy.deepcopy(green_state()["checks"])
        state["checks"]["truncated"] = True
        state["checks"]["required"][0].update(status=None, conclusion=None)
        self.assertEqual(rows(build(state))["main-checks"]["state"], "unknown")

    def test_a_row_names_only_the_first_reasons_and_counts_the_rest(self) -> None:
        state = green_state()
        for item in state["checks"]["required"]:
            item["conclusion"] = "failure"
        detail = rows(build(state))["main-checks"]["detail"]
        names = [item["name"] for item in state["checks"]["required"]]
        self.assertIn(f"and {len(names) - 3} more", detail)
        self.assertIn(train.code_span(names[2]), detail)
        self.assertNotIn(train.code_span(names[3]), detail)


class BlockerAndChangeRowTests(unittest.TestCase):
    def test_blockers_pass_fail_unknown(self) -> None:
        self.assertEqual(rows(build())["blockers"]["state"], "pass")
        for key in ("release_blockers", "dependency_watch"):
            state = green_state()
            state["issues"][key] = [{"number": 9, "title": "it `breaks` | everything"}]
            row = rows(build(state))["blockers"]
            self.assertEqual(row["state"], "fail")
            self.assertIn("#9", row["detail"])
        state = green_state()
        state["issues"]["truncated"] = True
        self.assertEqual(rows(build(state))["blockers"]["state"], "unknown")
        state["issues"] = None
        self.assertEqual(rows(build(state))["blockers"]["state"], "unknown")

    def test_changes_pass_fail_unknown(self) -> None:
        self.assertEqual(rows(build())["changes"]["state"], "pass")
        state = green_state()
        state["fragments"].update(fragments=0, entries=0, user_visible=False,
                                  categories={name: 0 for name in state["fragments"]["categories"]})
        self.assertEqual(rows(build(state))["changes"]["state"], "fail")
        state["fragments"] = None
        self.assertEqual(rows(build(state))["changes"]["state"], "unknown")


class ReleasePullRequestRowTests(unittest.TestCase):
    def row(self, found: dict, state: dict | None = None) -> dict:
        return rows(build(state, found))["release-pr"]

    def test_pass_fail_and_not_run(self) -> None:
        self.assertEqual(self.row(candidate())["state"], "pass")
        self.assertEqual(self.row(candidate(gate="failure"))["state"], "fail")
        for gate in ("pending", "missing"):
            self.assertEqual(self.row(candidate(gate=gate))["state"], "not run", gate)
        self.assertEqual(self.row(NONE)["state"], "not run")

    def test_unknown_data_is_unknown(self) -> None:
        self.assertEqual(self.row(candidate(gate="unlisted"))["state"], "unknown")
        for status in ("ambiguous", "cut-short", "bad"):
            self.assertEqual(self.row({**NONE, "status": status, "detail": "why"})["state"], "unknown", status)
        state = green_state()
        state["tags"]["truncated"] = True
        self.assertEqual(self.row(candidate(), state)["state"], "unknown")
        state["tags"] = None
        self.assertEqual(self.row(candidate(), state)["state"], "unknown")

    def test_a_version_that_is_not_newer_than_the_latest_release_fails(self) -> None:
        state = green_state()
        state["tags"]["items"].append({"name": "v0.0.7-alpha", "published_at": "2026-12-24T00:00:00Z"})
        row = self.row(candidate(), state)
        self.assertEqual(row["state"], "fail")
        self.assertIn("is not newer than the latest release", row["detail"])


class RehearsalRowTests(unittest.TestCase):
    def row(self, found: dict | None = None, record: dict | None = None) -> dict:
        return rows(build(found=found, evidence=record))["rehearsal"]

    def test_pass_needs_the_candidates_own_passing_evidence(self) -> None:
        row = self.row(record=passed_evidence())
        self.assertEqual(row["state"], "pass")
        self.assertIn("11 packages and 2 SBOMs", row["detail"])

    def test_missing_or_stale_evidence_is_not_run_and_failures_are_named(self) -> None:
        self.assertEqual(self.row()["state"], "not run")
        stale = passed_evidence()
        stale["commit"] = "3" * 40
        row = self.row(record=stale)
        self.assertEqual(row["state"], "not run")
        self.assertIn(train.code_span("3" * 12), row["detail"])
        failed = self.row(record=passed_evidence(False))
        self.assertEqual(failed["state"], "fail")
        self.assertIn(train.code_span("build"), failed["detail"])
        self.assertEqual(self.row(NONE, passed_evidence())["state"], "not run")
        self.assertEqual(self.row({**NONE, "status": "bad", "detail": "x"}, passed_evidence())["state"], "unknown")


class WorkflowRowTests(unittest.TestCase):
    def row(self, entry: dict | None, key: str = "performance_trend", channel: str = "alpha",
            now: datetime.datetime = NOW) -> dict:
        state = green_state()
        state["runs"][key] = entry
        name = "performance" if key == "performance_trend" else "deep-assurance"
        return rows(build(state, channel=channel, now=now))[name]

    def entry(self, latest: dict | None, success: dict | None) -> dict:
        return {"workflow": "w.yml", "latest": latest, "latest_success": success}

    def test_green_within_eight_days_passes_and_older_fails(self) -> None:
        edge = workflow_run(created="2026-12-17T14:41:00Z")
        self.assertEqual(self.row(self.entry(edge, edge))["state"], "pass")
        old = workflow_run(created="2026-12-17T14:40:59Z")
        row = self.row(self.entry(old, old))
        self.assertEqual(row["state"], "fail")
        self.assertIn("older than eight days", row["detail"])

    def test_a_newer_failed_run_fails_even_when_an_older_green_one_is_recent(self) -> None:
        good = workflow_run(created="2026-12-23T00:00:00Z", number=1)
        for conclusion in ("failure", "timed_out", "startup_failure"):
            bad = workflow_run(conclusion, number=2)
            self.assertEqual(self.row(self.entry(bad, good))["state"], "fail", conclusion)
        cancelled = workflow_run("cancelled", number=3)
        self.assertEqual(self.row(self.entry(cancelled, good))["state"], "pass")

    def test_no_success_no_run_and_no_data(self) -> None:
        cancelled = workflow_run("cancelled")
        self.assertEqual(self.row(self.entry(cancelled, None))["state"], "fail")
        self.assertEqual(self.row(self.entry(None, None))["state"], "not run")
        self.assertEqual(self.row(None)["state"], "unknown")

    def test_deep_assurance_warns_for_alpha_and_blocks_stable(self) -> None:
        old = workflow_run(created="2026-11-01T00:00:00Z")
        entry = self.entry(old, old)
        alpha = self.row(entry, "deep_assurance")
        self.assertEqual((alpha["state"], alpha["blocks_alpha"]), ("warn", False))
        self.assertEqual(self.row(entry, "deep_assurance", "stable")["state"], "fail")

    def test_only_an_https_link_is_shown(self) -> None:
        run = {**workflow_run(), "url": "javascript:alert(1)"}
        self.assertIsNone(self.row(self.entry(run, run))["link"])
        self.assertTrue(self.row(self.entry(workflow_run(), workflow_run()))["link"].startswith(RUN))


class OtherRowTests(unittest.TestCase):
    def test_upgrade_is_not_run_until_a_gate_reports(self) -> None:
        self.assertEqual(rows(build())["upgrade"]["state"], "not run")
        for state in ("pass", "fail", "unknown"):
            row = rows(build(upgrade={"state": state, "detail": "d"}))["upgrade"]
            self.assertEqual(row["state"], state)
            self.assertTrue(row["blocks_alpha"] and row["blocks_stable"])

    def test_upgrade_warn_mode_reports_without_stopping_a_release(self) -> None:
        broken = {"state": "fail", "detail": "linux-x64: `window.old` is not read", "mode": "warn"}
        result = build(evidence=passed_evidence(), upgrade=broken)
        row = rows(result)["upgrade"]
        self.assertEqual((row["state"], row["blocks_alpha"], row["blocks_stable"], result["decision"]),
                         ("warn", False, False, "go"))
        self.assertEqual(row["detail"], report_tool.code_span(broken["detail"]), "printed output was not quoted")
        blocking = build(evidence=passed_evidence(), upgrade={**broken, "mode": "block"})
        self.assertEqual((rows(blocking)["upgrade"]["state"], blocking["decision"]), ("fail", "no-go"))

    def test_an_upgrade_result_for_another_commit_proves_nothing(self) -> None:
        passed = {**UPGRADE, "mode": "block", "commit": HEAD}
        self.assertEqual(rows(build(upgrade=passed))["upgrade"]["state"], "pass")
        stale = rows(build(upgrade={**passed, "commit": "f" * 40}))["upgrade"]
        self.assertEqual((stale["state"], "another commit, ffffffffffff" in stale["detail"]), ("not run", True))
        unknown = rows(build(found=NONE, upgrade=passed))["upgrade"]
        self.assertEqual(unknown["state"], "pass")

    def test_signing_follows_the_gate_for_alpha(self) -> None:
        for gate, expected in (("success", "pass"), ("failure", "fail"), ("pending", "not run"), ("missing", "not run"),
                               ("unlisted", "unknown")):
            self.assertEqual(rows(build(found=candidate(gate=gate)))["signing"]["state"], expected, gate)
        self.assertEqual(rows(build(found=NONE))["signing"]["state"], "not run")
        self.assertEqual(rows(build(found={**NONE, "status": "bad", "detail": "x"}))["signing"]["state"], "unknown")

    def test_highlights_follow_the_notes_check(self) -> None:
        for notes, expected in (("success", "pass"), ("failure", "fail"), ("pending", "not run"), ("missing", "not run"),
                                ("unlisted", "unknown")):
            self.assertEqual(rows(build(found=candidate(notes=notes)))["highlights"]["state"], expected, notes)
        self.assertEqual(rows(build(found=NONE))["highlights"]["state"], "not run")
        self.assertEqual(rows(build(found={**NONE, "status": "bad", "detail": "x"}))["highlights"]["state"], "unknown")

    def test_controlled_evidence_and_dogfooding_report_without_blocking_alpha(self) -> None:
        table = rows(build())
        for key in ("controlled", "dogfooding"):
            self.assertEqual((table[key]["state"], table[key]["blocks_alpha"], table[key]["blocks_stable"]),
                             ("not run", False, True), key)
        passed = {"state": "pass", "detail": "tried on Linux"}
        table = rows(build(controlled=passed, dogfood=passed))
        self.assertEqual((table["controlled"]["state"], table["dogfooding"]["state"]), ("pass", "pass"))
        table = rows(build(controlled={"state": "fail", "detail": "x"}))
        self.assertEqual(table["controlled"]["state"], "warn")


class DecisionTests(unittest.TestCase):
    def test_the_owners_skip_mark_is_a_skip_even_with_a_candidate(self) -> None:
        state = green_state()
        state["variables"]["AUTOMEXIA_TRAIN_SKIP"] = "2026-W52"
        result = build(state, evidence=passed_evidence(), upgrade=UPGRADE)
        self.assertEqual(result["decision"], "skip")
        self.assertIn("no-train", result["reasons"][0])
        page = report_tool.render(result, "")
        self.assertIn("### Why nothing is released", page)
        self.assertNotIn("### What to do", page)

    def test_nothing_to_release_without_a_candidate_is_a_skip(self) -> None:
        state = green_state()
        state["fragments"].update(fragments=0, entries=0, user_visible=False,
                                  categories={name: 0 for name in state["fragments"]["categories"]})
        self.assertEqual(build(state, NONE)["decision"], "skip")
        self.assertEqual(build(state, candidate())["decision"], "no-go")

    def test_an_unknown_skip_mark_does_not_skip(self) -> None:
        state = green_state()
        state["variables"]["AUTOMEXIA_TRAIN_SKIP"] = "maybe"
        self.assertEqual(build(state, evidence=passed_evidence(), upgrade=UPGRADE)["decision"], "go")

    def test_every_blocking_state_other_than_pass_stops(self) -> None:
        for gate in ("failure", "pending", "unlisted"):
            result = build(found=candidate(gate=gate), evidence=passed_evidence(), upgrade=UPGRADE)
            self.assertEqual(result["decision"], "no-go", gate)

    def test_an_unknown_channel_is_refused(self) -> None:
        with self.assertRaises(train.TrainError):
            build(channel="beta")


class RenderTests(unittest.TestCase):
    def test_a_pipe_or_markup_in_an_issue_title_cannot_break_the_table(self) -> None:
        state = green_state()
        state["issues"]["release_blockers"] = [{"number": 3, "title": "a | b\n<img src=x> @someone `tick`"}]
        page = report_tool.render(build(state), "")
        line = next(line for line in page.splitlines() if line.startswith("| No open release blocker"))
        self.assertEqual(line.replace("\\|", "").count("|"), 6)
        self.assertIn("``", line)

    def test_a_preview_cannot_escape_its_block(self) -> None:
        page = report_tool.render(build(), "```\n@someone <!-- automexia-train:report:end -->\n````")
        self.assertIn("`````text\n", page)
        self.assertTrue(page.rstrip().endswith("`````"))

    def test_the_candidate_line_tells_how_far_behind_it_is(self) -> None:
        for behind, wording in ((1, "1 commit behind"), (4, "4 commits behind")):
            self.assertIn(wording, report_tool.render(build(found=candidate(behind=behind)), ""))
        self.assertNotIn("behind", report_tool.render(build(), ""))
        self.assertIn("Release pull request: no release pull request is open.", report_tool.render(build(found=NONE), ""))


class FreezeSectionTests(unittest.TestCase):
    def test_each_phase_is_said_in_words_and_only_the_release_freeze_names_overrides(self) -> None:
        for phase, wording in (("open", "No freeze: the release train is not on."), ("pipeline", "Pipeline freeze:"),
                               ("release", "Release freeze:")):
            result = build()
            result["freeze"] = {"phase": phase, "week": "2026-W52", "reason": "the release train is not on",
                                "overrides": [12, 15]}
            page = report_tool.render(result, "")
            self.assertIn(wording, page)
            self.assertEqual("(the override): #12, #15." in page, phase == "release", phase)
        result["freeze"]["overrides"] = []
        self.assertIn("(the override): none.", report_tool.render(result, ""))
        self.assertNotIn("### Freeze", report_tool.render(build(), ""))


class PreviewTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "changes").mkdir()

    def fragment(self, name: str, text: str) -> None:
        (self.root / "changes" / name).write_text(text, encoding="utf-8", newline="\n")

    def test_the_fragments_are_grouped_by_category(self) -> None:
        self.fragment("a.md", "Fixed\n\n- Fix a thing.\n")
        self.fragment("b.md", "Added\n\n- Add a thing.\n")
        text = report_tool.preview_text(self.root)
        self.assertLess(text.index("### Added"), text.index("### Fixed"))
        self.assertIn("- Add a thing.", text)

    def test_no_fragment_is_an_empty_preview_said_in_words(self) -> None:
        self.assertEqual(report_tool.preview_text(self.root), "")
        self.assertIn("No changelog fragment is waiting.", report_tool.render(build(), ""))

    def test_a_long_preview_is_cut_and_says_how_much_is_hidden(self) -> None:
        for index in range(150):
            self.fragment(f"f{index:03}.md", f"Fixed\n\n- Fix thing {index}.\n\n- And another {index}.\n")
        text = report_tool.preview_text(self.root)
        self.assertLessEqual(len(text.splitlines()), report_tool.MAX_PREVIEW_LINES + 1)
        self.assertRegex(text, r"\.\.\. and [0-9]+ more lines$")
        with mock.patch.object(report_tool, "MAX_PREVIEW_CHARS", 100):
            short = report_tool.preview_text(self.root)
        self.assertLess(len(short), 150)


class CandidateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.api = FakeApi()

    def collect(self) -> dict:
        return report_tool.collect_candidate(self.api, "main")

    def pull(self, number: int = 7, ref: str = f"train/{VERSION}", head: object = HEAD) -> dict:
        return {"number": number, "head": {"ref": ref, "sha": head, "repo": {"full_name": train_fake.REPOSITORY}}}

    def test_the_candidate_carries_both_checks_and_how_far_behind_it_is(self) -> None:
        self.api.pulls = [self.pull()]
        self.api.behind = 2
        self.api.checks = {"check_runs": [
            {"id": 1, "name": train_issue.GATE_CHECK, "status": "completed", "conclusion": "success", "html_url": f"{RUN}1"},
            {"id": 2, "name": train_issue.NOTES_CHECK, "status": "in_progress", "conclusion": None, "html_url": "x"}]}
        found = self.collect()
        self.assertEqual((found["status"], found["pull_request"], found["version"], found["head"], found["behind"]),
                         ("found", 7, VERSION, HEAD, 2))
        self.assertEqual(found["gate"], {"state": "success", "url": f"{RUN}1"})
        self.assertEqual(found["notes"], {"state": "pending", "url": None})
        self.assertEqual(self.api.writes(), [])

    def test_absent_ambiguous_cut_short_and_malformed(self) -> None:
        self.assertEqual(self.collect()["status"], "none")
        self.api.pulls = [self.pull(1), self.pull(2, "train/1.0.0-alpha")]
        found = self.collect()
        self.assertEqual(found["status"], "ambiguous")
        self.assertIn("#1, #2", found["detail"])
        self.api.pulls = [self.pull(ref="train/latest")]
        self.assertEqual(self.collect()["status"], "bad")
        self.api.pulls = [self.pull(head="main")]
        self.assertEqual(self.collect()["status"], "bad")
        self.api.pulls = [self.pull(number, f"feature/{number}") for number in range(1, train_issue.PAGE_SIZE + 1)]
        self.assertEqual(self.collect()["status"], "cut-short")

    def test_an_unreadable_distance_is_unknown_not_zero(self) -> None:
        self.api.pulls = [self.pull()]
        self.api.behind = "1"
        self.assertIsNone(self.collect()["behind"])

    def test_a_refused_read_is_an_error(self) -> None:
        self.api.pulls = [self.pull()]
        self.api.faults.append(("GET", "check-runs", 500))
        with self.assertRaisesRegex(train.TrainError, "reading the checks"):
            self.collect()


class FakeApi(train_fake.FakeRoutes, train_issue.Github):
    """The in-memory GitHub behind the report's own path allowlist."""


class PublishTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "changes").mkdir()
        (self.root / ".github").mkdir()
        shutil.copyfile(REPOSITORY_ROOT / ".github" / "release-labels.json", self.root / ".github" / "release-labels.json")
        (self.root / "changes" / "a.md").write_text("Fixed\n\n- Fix a thing.\n", encoding="utf-8", newline="\n")
        self.api = FakeApi()
        self.state = green_state()

    def publish(self, write: bool = True, evidence: dict | None = None) -> dict:
        return report_tool.publish(self.api, self.root, self.state, evidence, NOW, "alpha", write)

    def test_the_first_run_creates_labels_issue_and_report_and_the_second_changes_nothing(self) -> None:
        result = self.publish()
        self.assertEqual(result["actions"][0].split(" ")[0:3], ["created", "the", "labels"])
        self.assertIn("created the train issue", result["actions"])
        self.assertIn("updated the train report in the issue", result["actions"])
        issue = self.api.issue(result["issue"])
        self.assertEqual(issue["title"], "Release train 2026-W52")
        self.assertIn(train_issue.SECTION_START, issue["body"])
        self.assertIn("**Decision: NO-GO**", issue["body"])
        self.assertIn("- Fix a thing.", issue["body"])
        self.assertIn("rebuilt from the repository's data", issue["body"])
        self.api.log.clear()
        again = self.publish()
        self.assertEqual(again["actions"], [])
        self.assertEqual(self.api.writes(), [])
        self.assertIn("already up to date", again["summary"])

    def test_what_a_person_wrote_outside_the_markers_is_kept(self) -> None:
        number = self.publish()["issue"]
        issue = self.api.issue(number)
        issue["body"] = "My note above.\n\n" + issue["body"] + "\nMy note below.\n"
        self.state["issues"]["release_blockers"] = [{"number": 9, "title": "boom"}]
        self.publish()
        body = self.api.issue(number)["body"]
        self.assertIn("My note above.", body)
        self.assertIn("My note below.", body)
        self.assertIn("#9", body)
        self.assertEqual(body.count(train_issue.SECTION_START), 1)

    def test_broken_markers_are_an_error_and_nothing_is_overwritten(self) -> None:
        number = self.publish()["issue"]
        start, end = train_issue.SECTION_START, train_issue.SECTION_END
        for broken in (f"text\n{start}\nrest", f"text\n{end}\nrest", f"{end}\nrest\n{start}",
                       f"{start}\na\n{end}\n{start}\nb\n{end}"):
            with self.subTest(broken=broken[:40]):
                self.api.issue(number)["body"] = broken
                with self.assertRaisesRegex(train.TrainError, "broken report markers"):
                    self.publish()
                self.assertEqual(self.api.issue(number)["body"], broken)

    def test_one_comment_names_the_release_pull_request_and_is_updated_in_place(self) -> None:
        self.api.pulls = [{"number": 7, "created_at": "2026-12-25T14:45:00Z",
                           "head": {"ref": f"train/{VERSION}", "sha": HEAD,
                                    "repo": {"full_name": train_fake.REPOSITORY}}}]
        number = self.publish()["issue"]
        (comment,) = self.api.comments[number]
        self.assertTrue(comment["body"].startswith(report_tool.CUT_MARKER))
        self.assertIn("#7", comment["body"])
        self.assertIn(train.code_span(VERSION), comment["body"])
        self.api.pulls[0]["number"] = 8
        self.publish()
        (comment,) = self.api.comments[number]
        self.assertIn("#8", comment["body"])

    def test_no_comment_without_a_release_pull_request(self) -> None:
        number = self.publish()["issue"]
        self.assertNotIn(number, self.api.comments)

    def test_a_dry_run_writes_nothing_and_still_reports(self) -> None:
        result = self.publish(write=False)
        self.assertEqual((result["written"], result["issue"], result["actions"]), (False, None, []))
        self.assertEqual(self.api.writes(), [])
        self.assertIn("Nothing was written", result["summary"])
        self.assertIn("Release train report", result["summary"])

    def test_the_issues_of_finished_weeks_are_closed_and_no_other(self) -> None:
        closed = self.api.add_issue(3, "Release train 2026-W50")
        open_pr_week = self.api.add_issue(4, "Release train 2026-W51")
        later = self.api.add_issue(5, "Release train 2027-W01")
        human = self.api.add_issue(6, "Release train 2026-W49", author="someone")
        other = self.api.add_issue(8, "Release train notes")
        pull = self.api.add_issue(9, "Release train 2026-W48", pull_request={})
        self.state["pull_requests"]["train"] = [{"number": 2, "head": "train/x", "created_at": "2026-12-19T15:00:00Z"}]
        result = self.publish()
        self.assertEqual(closed["state"], "closed")
        self.assertIn("closed the finished train issue #3", result["actions"])
        for issue in (open_pr_week, later, human, other, pull):
            self.assertEqual(issue["state"], "open", issue["title"])

    def releases(self) -> None:
        for number, day in enumerate(("2026-11-29", "2026-12-06", "2026-12-13", "2026-12-20"), 1):
            self.api.releases.append({"tag_name": f"v1.4.{number}-alpha", "published_at": f"{day}T18:00:00Z",
                                      "body": "Notes", "assets": []})
            self.api.tag_dates[f"v1.4.{number}-alpha"] = f"{day}T06:00:00Z"

    def test_the_report_shows_the_delivery_measures(self) -> None:
        self.releases()
        result = self.publish()
        body = self.api.issue(result["issue"])["body"]
        self.assertIn("### Delivery metrics", body)
        self.assertIn("| Deployment frequency | 1.0 releases per week |", body)
        self.assertEqual(result["metrics"]["releasing_weeks"], 4)
        self.assertEqual(self.publish()["actions"], [])

    def test_a_closed_train_issue_keeps_its_measures(self) -> None:
        self.releases()
        old = self.api.add_issue(3, "Release train 2026-W50")
        self.publish()
        self.assertEqual(old["state"], "closed")
        (comment,) = self.api.comments[3]
        self.assertTrue(comment["body"].startswith(report_tool.METRICS_MARKER))
        block = comment["body"].split("```json\n", 1)[1].split("\n```", 1)[0]
        self.assertEqual(json.loads(block)["releasing_weeks"], 4)

    def test_measures_that_cannot_be_read_do_not_stop_the_report(self) -> None:
        self.api.faults.append(("GET", "/releases?", 500))
        old = self.api.add_issue(3, "Release train 2026-W50")
        result = self.publish()
        body = self.api.issue(result["issue"])["body"]
        self.assertIn("### Delivery metrics\n\nNot available: ", body)
        self.assertIn("**Decision: NO-GO**", body)
        self.assertEqual((old["state"], self.api.comments.get(3)), ("closed", None))

    def test_nothing_is_closed_when_the_open_pull_requests_are_not_known(self) -> None:
        old = self.api.add_issue(3, "Release train 2026-W50")
        for pulls in (None, {"train": [], "truncated": True}):
            self.state["pull_requests"] = pulls
            self.publish()
            self.assertEqual(old["state"], "open")

    def test_a_year_boundary_orders_the_weeks(self) -> None:
        old = self.api.add_issue(3, "Release train 2026-W52")
        self.state["collected_at"] = "2027-01-04T10:00:00Z"
        report_tool.publish(self.api, self.root, self.state, None,
                            datetime.datetime(2027, 1, 4, 10, tzinfo=datetime.timezone.utc), "alpha", True)
        self.assertEqual(old["state"], "closed")

    def test_the_release_freeze_and_its_overrides_are_named(self) -> None:
        self.api.add_issue(3, "Release train 2026-W52")
        self.api.pulls = [{"number": 7, "state": "open", "created_at": "2026-12-25T14:45:00Z",
                           "head": {"ref": f"train/{VERSION}", "sha": HEAD, "repo": {"full_name": train_fake.REPOSITORY}}}]
        def fix(number: int, merged: str | None) -> dict:
            return {"number": number, "title": "x", "labels": ["release-fix"], "state": "closed",
                    "pull_request": {"merged_at": merged}}
        self.api.issues += [fix(20, "2026-12-26T09:00:00Z"), fix(21, "2026-12-25T10:00:00Z"), fix(22, None),
                            {"number": 23, "title": "x", "labels": ["release-fix"], "state": "open"}]
        saturday = datetime.datetime(2026, 12, 26, 12, tzinfo=datetime.timezone.utc)
        self.state["collected_at"] = "2026-12-26T12:00:00Z"
        result = report_tool.publish(self.api, self.root, self.state, None, saturday, "alpha", True,
                                     {"AUTOMEXIA_RELEASE_TRAIN": "on"})
        self.assertEqual((result["freeze"]["phase"], result["freeze"]["overrides"]), ("release", [20]))
        self.assertIn("Release freeze: every change waits", self.api.issue(3)["body"])
        self.assertIn("#20.", self.api.issue(3)["body"])

    def test_a_train_that_is_not_on_freezes_nothing(self) -> None:
        self.state["collected_at"] = "2026-12-26T12:00:00Z"
        saturday = datetime.datetime(2026, 12, 26, 12, tzinfo=datetime.timezone.utc)
        result = report_tool.publish(self.api, self.root, self.state, None, saturday, "alpha", False, {})
        self.assertEqual(result["freeze"]["phase"], "open")

    def test_the_state_must_be_valid(self) -> None:
        self.state["schema"] = 99
        with self.assertRaisesRegex(train.TrainError, "schema"):
            self.publish()

    def test_a_body_over_the_limit_is_refused(self) -> None:
        with mock.patch.object(train_issue, "MAX_BODY_CHARS", 500):
            with self.assertRaisesRegex(train.TrainError, "size limit"):
                self.publish()


class LabelTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / ".github").mkdir()
        self.api = FakeApi()

    def write(self, data: object) -> None:
        (self.root / train_issue.LABELS_FILE).write_text(json.dumps(data), encoding="utf-8")

    def test_the_repositorys_own_file_is_valid_and_complete(self) -> None:
        names = [entry["name"] for entry in train_issue.load_labels(REPOSITORY_ROOT)]
        self.assertEqual(sorted(names), sorted(["release-train", "release-blocker", "release-fix", "regression",
                                                "rehearse", "hotfix", "p1", "p2", "p3"]))

    def test_only_missing_labels_are_created_and_existing_ones_are_left_as_they_are(self) -> None:
        self.api.labels = [{"name": "Release-Train", "color": "000000", "description": "mine"},
                           {"name": "bug", "color": "ffffff"}]
        labels = train_issue.load_labels(REPOSITORY_ROOT)
        created = train_issue.sync_labels(self.api, labels)
        self.assertNotIn("release-train", created)
        self.assertEqual(len(created), len(labels) - 1)
        self.assertEqual(self.api.labels[0]["color"], "000000")
        self.assertEqual({method for method, _ in self.api.writes()}, {"POST"})
        self.api.log.clear()
        self.assertEqual(train_issue.sync_labels(self.api, labels), [])
        self.assertEqual(self.api.writes(), [])

    def test_every_malformed_file_is_refused(self) -> None:
        good = {"name": "x", "color": "000000", "description": "y"}
        cases = (
            {}, {"schema": 2, "labels": [good]}, {"schema": 1, "labels": []}, {"schema": 1, "labels": "x"},
            {"schema": 1, "labels": [{**good, "color": "red"}]}, {"schema": 1, "labels": [{**good, "color": "ABCDEF"}]},
            {"schema": 1, "labels": [{**good, "name": "Bad!"}]}, {"schema": 1, "labels": [{**good, "description": ""}]},
            {"schema": 1, "labels": [{**good, "description": "y" * 101}]}, {"schema": 1, "labels": [{**good, "extra": 1}]},
            {"schema": 1, "labels": [good, {**good}]}, [],
        )
        for data in cases:
            with self.subTest(data=str(data)[:60]):
                self.write(data)
                with self.assertRaisesRegex(train.TrainError, "release-labels.json"):
                    train_issue.load_labels(self.root)
        (self.root / train_issue.LABELS_FILE).unlink()
        with self.assertRaisesRegex(train.TrainError, "release-labels.json"):
            train_issue.load_labels(self.root)

    def test_the_command_line_syncs_and_says_so(self) -> None:
        self.write({"schema": 1, "labels": [{"name": "x", "color": "000000", "description": "y"}]})
        environ = {"GH_TOKEN": "token-for-tests", "GITHUB_REPOSITORY": train_fake.REPOSITORY}
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            first = train_issue.main(["sync-labels", "--root", str(self.root)], environ, lambda *a, **k: self.api)
            second = train_issue.main(["sync-labels", "--root", str(self.root)], environ, lambda *a, **k: self.api)
        self.assertEqual((first, second, err.getvalue()), (0, 0, ""))
        self.assertEqual(out.getvalue(), "Created labels: x.\nEvery label already exists.\n")
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = train_issue.main(["sync-labels", "--root", str(self.root)], {"GITHUB_REPOSITORY": train_fake.REPOSITORY})
        self.assertEqual(code, 2)
        self.assertIn("GH_TOKEN", err.getvalue())


class ClientTests(unittest.TestCase):
    def test_only_the_paths_the_report_needs_are_allowed(self) -> None:
        client = train_issue.Github("https://api.example.invalid", "token-for-tests", train_fake.REPOSITORY)
        root = f"/repos/{train_fake.REPOSITORY}"
        allowed = (("GET", f"{root}/pulls?state=open&base=main&per_page=100"), ("GET", f"{root}/issues/4"),
                   ("GET", f"{root}/labels?per_page=100&page=1"), ("GET", f"{root}/compare/main...{'a' * 40}"),
                   ("POST", f"{root}/labels"), ("PATCH", f"{root}/issues/4"), ("PATCH", f"{root}/issues/comments/4"))
        for method, path in allowed:
            with self.subTest(method=method, path=path), mock.patch.object(client, "send") as send:
                client.request(method, path, {})
                send.assert_called_once()
        refused = (("DELETE", f"{root}/labels/x"), ("PATCH", f"{root}/labels/x"), ("DELETE", f"{root}/issues/4"),
                   ("PUT", f"{root}/pulls/7/merge"), ("POST", f"{root}/pulls"), ("POST", f"{root}/releases"),
                   ("POST", f"{root}/git/refs"), ("GET", f"{root}/contents/x"), ("PATCH", f"{root}/releases/1"),
                   ("GET", "/repos/other/project/issues/1"))
        for method, path in refused:
            with self.subTest(method=method, path=path), mock.patch.object(client, "send") as send:
                with self.assertRaisesRegex(train.TrainError, "may not"):
                    client.request(method, path, {})
                send.assert_not_called()


class CommandLineTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.root = self.work / "root"
        (self.root / "changes").mkdir(parents=True)
        (self.root / ".github").mkdir()
        shutil.copyfile(REPOSITORY_ROOT / ".github" / "release-labels.json", self.root / ".github" / "release-labels.json")
        self.state = self.work / "state.json"
        self.state.write_text(json.dumps(green_state()), encoding="utf-8")
        self.api = FakeApi()
        self.environ = {"GH_TOKEN": "token-for-tests", "GITHUB_REPOSITORY": train_fake.REPOSITORY}

    def run_cli(self, *arguments: str, environ: dict | None = None) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = report_tool.main(list(arguments), self.environ if environ is None else environ,
                                    lambda *a, **k: self.api)
        return code, out.getvalue(), err.getvalue()

    def arguments(self, *extra: str) -> tuple[str, ...]:
        return ("publish", "--state", str(self.state), "--now", "2026-12-25T14:41:00Z", "--root", str(self.root), *extra)

    def test_publish_prints_the_report_and_writes_the_issue_and_a_file(self) -> None:
        code, out, err = self.run_cli(*self.arguments("--out", str(self.work / "report.json")))
        self.assertEqual((code, err), (0, ""))
        written = json.loads((self.work / "report.json").read_text(encoding="utf-8"))
        self.assertEqual((written["kind"], written["written"], written["decision"]), ("train-report", True, "no-go"))
        self.assertEqual(len(self.api.issues), 1)
        code, out, _ = self.run_cli(*self.arguments("--dry-run", "--text"))
        self.assertTrue(out.startswith("## Release train report"))

    def test_an_evidence_file_is_read_or_reported_as_absent(self) -> None:
        record = self.work / "evidence.json"
        record.write_text(json.dumps(passed_evidence()), encoding="utf-8")
        code, out, _ = self.run_cli(*self.arguments("--evidence", str(record), "--dry-run"))
        self.assertEqual(code, 0)
        code, out, _ = self.run_cli(*self.arguments("--evidence", str(self.work / "none.json"), "--dry-run"))
        self.assertEqual(code, 0)
        record.write_text('{"schema": 1}', encoding="utf-8")
        code, _, err = self.run_cli(*self.arguments("--evidence", str(record), "--dry-run"))
        self.assertEqual(code, 2)
        self.assertIn("rehearsal evidence is not valid", err)

    def upgrade_row(self, folder: Path, variable: str | None) -> dict:
        out = self.work / "report.json"
        environ = self.environ if variable is None else {**self.environ, "AUTOMEXIA_UPGRADE_GATE": variable}
        code, _, err = self.run_cli(*self.arguments("--upgrade", str(folder), "--dry-run", "--out", str(out)),
                                    environ=environ)
        self.assertEqual((code, err), (0, ""))
        return rows(json.loads(out.read_text(encoding="utf-8")))["upgrade"]

    def test_the_owners_setting_decides_whether_a_missing_upgrade_result_stops(self) -> None:
        for variable, blocks in ((None, False), ("", False), ("warn", False), ("block", True)):
            row = self.upgrade_row(self.work / "no-results", variable)
            self.assertEqual((row["state"], row["detail"], row["blocks_alpha"]),
                             ("not run", "the upgrade gate gave no result", blocks), variable)

    def test_an_invalid_upgrade_result_is_an_error(self) -> None:
        folder = self.work / "results"
        folder.mkdir()
        (folder / "upgrade-linux-x64.json").write_text('{"schema": 1}', encoding="utf-8")
        code, _, err = self.run_cli(*self.arguments("--upgrade", str(folder), "--dry-run"))
        self.assertEqual(code, 2)
        self.assertIn("is not an upgrade result", err)

    def test_wrong_inputs_are_errors_with_status_2(self) -> None:
        cases = (
            (self.arguments("--dry-run"), {"GITHUB_REPOSITORY": train_fake.REPOSITORY}, "GH_TOKEN"),
            (self.arguments("--dry-run"), {**self.environ, "GITHUB_REPOSITORY": "other/project"}, "another repository"),
            (("publish", "--state", str(self.work / "none.json"), "--now", "2026-12-25T14:41:00Z"), None, "could not read"),
            (("publish", "--state", str(self.state), "--now", "soon"), None, "--now"),
        )
        for arguments, environ, wording in cases:
            with self.subTest(wording=wording):
                code, out, err = self.run_cli(*arguments, environ=environ)
                self.assertEqual((code, out), (2, ""))
                self.assertIn(wording, err)
        self.assertEqual(self.api.writes(), [])


if __name__ == "__main__":
    unittest.main()
